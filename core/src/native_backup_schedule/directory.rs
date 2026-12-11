//! Stable desktop output handles for the scheduled backup publisher.
use super::{ScheduledBackupTarget, ScheduledDocument};
use crate::{BackupCancellation, attachments::AttachmentInput, backup::BackupError};
use serde::{Deserialize, Serialize};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, Mutex, atomic::Ordering},
};
use uuid::Uuid;

/// Owns the verified native directory while a backup is being published.
pub struct NativeScheduledDirectory {
    root: PathBuf,
    handle: DirectoryHandle,
    pending: Mutex<Option<(String, File)>>,
    cancel: Arc<BackupCancellation>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Location {
    kind: String,
    path: PathBuf,
}

impl NativeScheduledDirectory {
    /// Opens the exact approved directory without following a substituted entry.
    pub fn open(
        path: &Path,
        expected_identity: &str,
        cancel: Arc<BackupCancellation>,
    ) -> Result<Self, BackupError> {
        if !path.is_absolute() || path.canonicalize()? != path {
            return Err(BackupError::Path);
        }
        let handle = DirectoryHandle::open(path)?;
        if identity(handle.directory())? != expected_identity {
            return Err(BackupError::Permission);
        }
        Ok(Self {
            root: path.into(),
            handle,
            pending: Mutex::new(None),
            cancel,
        })
    }

    fn child<'a>(&self, location: &'a Location) -> Option<&'a str> {
        let path = &location.path;
        if location.kind != "native" || path.parent()? != self.root {
            return None;
        }
        let name = path.file_name()?.to_str()?;
        let name_id = name.strip_prefix("memo-")?.split_once(".djhx-backup.zip")?;
        (valid_id(name_id.0) && matches!(name_id.1, "" | ".age")).then_some(name)
    }
}

fn valid_id(id: &str) -> bool {
    Uuid::parse_str(id).is_ok_and(|uuid| uuid.get_version_num() == 4 && uuid.to_string() == id)
}

impl ScheduledBackupTarget for NativeScheduledDirectory {
    fn reserve(&self, backup_id: String, encrypted: bool) -> Option<ScheduledDocument> {
        if !valid_id(&backup_id) || self.cancel.0.load(Ordering::Acquire) {
            return None;
        }
        let mut slot = self.pending.lock().ok()?;
        if slot.is_some() {
            return None;
        }
        let suffix = if encrypted {
            ".djhx-backup.zip.age"
        } else {
            ".djhx-backup.zip"
        };
        let name = format!("memo-{backup_id}{suffix}");
        let file = self.handle.create(&name).ok()?;
        let provider_identity = identity(&file).ok()?;
        let location_json = serde_json::to_string(&Location {
            kind: "native".into(),
            path: self.root.join(name),
        })
        .ok()?;
        *slot = Some((provider_identity.clone(), file));
        Some(ScheduledDocument {
            location_json,
            provider_identity,
        })
    }

    fn publish(&self, output: ScheduledDocument, private_path: String) -> bool {
        let result = (|| {
            let (identity, mut reserved) = self.pending.lock().ok()?.take()?;
            if identity != output.provider_identity || reserved.metadata().ok()?.len() != 0 {
                return None;
            }
            let mut source = crate::attachments::open_input(Path::new(&private_path)).ok()?;
            let mut buffer = [0; 64 * 1024];
            while !self.cancel.0.load(Ordering::Acquire) {
                let len = source.read(&mut buffer).ok()?;
                if len == 0 {
                    reserved.sync_all().ok()?;
                    self.handle.sync_names().ok()?;
                    return Some(());
                }
                reserved.write_all(&buffer[..len]).ok()?;
            }
            None
        })();
        result.is_some()
    }

    fn reopen(&self, output: ScheduledDocument) -> Option<Box<dyn AttachmentInput>> {
        let location: Location = serde_json::from_str(&output.location_json).ok()?;
        let file = self.handle.read(self.child(&location)?).ok()?;
        if identity(&file).ok()? != output.provider_identity {
            return None;
        }
        Some(Box::new(FileReader(Mutex::new(file))))
    }
}

struct FileReader(Mutex<File>);
impl AttachmentInput for FileReader {
    fn read_chunk(&self, maximum: u32) -> Option<Vec<u8>> {
        let mut limit = vec![0; maximum.min(64 * 1024) as usize];
        let used = self.0.lock().ok()?.read(&mut limit).ok()?;
        limit.truncate(used);
        Some(limit)
    }
}

#[cfg(unix)]
struct DirectoryHandle(File);

#[cfg(unix)]
impl DirectoryHandle {
    fn open(path: &Path) -> Result<Self, BackupError> {
        use rustix::fs::{Mode, OFlags, open};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC;
        Ok(Self(
            open(path, flags, Mode::empty())
                .map_err(std::io::Error::from)?
                .into(),
        ))
    }
    fn directory(&self) -> &File {
        &self.0
    }
    fn create(&self, name: &str) -> std::io::Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        let flags =
            OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(openat(&self.0, name, flags, Mode::from_raw_mode(0o600))?.into())
    }
    fn read(&self, name: &str) -> std::io::Result<File> {
        use rustix::fs::{Mode, OFlags, openat};
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::NONBLOCK | OFlags::CLOEXEC;
        let fd: File = openat(&self.0, name, flags, Mode::empty())?.into();
        if !fd.metadata()?.is_file() {
            return Err(crate::storage_paths::invalid());
        }
        Ok(fd)
    }
    fn sync_names(&self) -> std::io::Result<()> {
        self.0.sync_all()
    }
}

#[cfg(unix)]
fn identity(fd: &File) -> std::io::Result<String> {
    use std::os::unix::fs::MetadataExt;
    let meta = fd.metadata()?;
    Ok(format!("unix:{}:{}", meta.dev(), meta.ino()))
}

#[cfg(windows)]
struct DirectoryHandle {
    root: PathBuf,
    directory: File,
    _parents: Vec<File>,
}

#[cfg(windows)]
impl DirectoryHandle {
    fn open(path: &Path) -> Result<Self, BackupError> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
            FILE_SHARE_WRITE,
        };
        let ancestors: Vec<_> = path.ancestors().filter(|p| p.has_root()).collect();
        let mut parents = Vec::with_capacity(ancestors.len());
        // Open from the root down without delete sharing. Holding all ancestor
        // handles prevents substitutions when opening the selected path's children.
        for parent in ancestors.into_iter().rev() {
            let handle = std::fs::OpenOptions::new()
                .read(true)
                .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
                .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
                .open(parent)?;
            let meta = handle.metadata()?;
            if !meta.is_dir() || crate::storage_paths::linked(&meta) {
                return Err(BackupError::Path);
            }
            parents.push(handle);
        }
        let directory = parents.pop().ok_or(BackupError::Path)?;
        Ok(Self {
            root: path.into(),
            directory,
            _parents: parents,
        })
    }
    fn directory(&self) -> &File {
        &self.directory
    }
    fn create(&self, name: &str) -> std::io::Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_FLAG_WRITE_THROUGH,
        };
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .share_mode(0)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_WRITE_THROUGH)
            .open(self.root.join(name))
    }
    fn read(&self, name: &str) -> std::io::Result<File> {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::Storage::FileSystem::{
            FILE_FLAG_OPEN_REPARSE_POINT, FILE_SHARE_READ,
        };
        let file = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(self.root.join(name))?;
        let meta = file.metadata()?;
        if !meta.is_file() || crate::storage_paths::linked(&meta) {
            return Err(crate::storage_paths::invalid());
        }
        Ok(file)
    }
    fn sync_names(&self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(windows)]
fn identity(fd: &File) -> std::io::Result<String> {
    use std::{mem::MaybeUninit, os::windows::io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The opened handle is live and Windows initializes the output on success.
    if unsafe { GetFileInformationByHandle(fd.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    let info = unsafe { info.assume_init() };
    Ok(format!(
        "windows:{:08x}:{:08x}{:08x}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow
    ))
}
