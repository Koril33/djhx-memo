//! Private filesystem access for exact attachment generations.
use std::io::{self, Read};
use std::path::Path;

pub(super) use platform::{Directory, open_input};

fn directory_name(profile: &str) -> io::Result<String> {
    if profile != "local" && !crate::model::valid_id(profile) {
        return Err(io::Error::from(io::ErrorKind::InvalidInput));
    }
    Ok(format!("{profile}.blobs"))
}

pub(super) fn read_full(mut reader: impl Read, maximum: usize) -> io::Result<Vec<u8>> {
    let mut result = Vec::new();
    (&mut reader)
        .take(maximum as u64 + 1)
        .read_to_end(&mut result)?;
    if result.len() > maximum {
        return Err(io::Error::new(
            io::ErrorKind::FileTooLarge,
            "bounded file too large",
        ));
    }
    Ok(result)
}

pub(super) struct Staged {
    dir: Directory,
    stage: String,
    final_name: String,
    staged: bool,
    installed: bool,
    keep: bool,
}

impl Staged {
    pub(super) fn prepare(
        root: &Path,
        profile: &str,
        generation: &str,
        bytes: &[u8],
    ) -> io::Result<Self> {
        let mut install = Self {
            dir: Directory::open(root, profile, true)?,
            stage: format!("stage-{generation}"),
            final_name: format!("blob-{generation}"),
            staged: false,
            installed: false,
            keep: false,
        };
        let mut file = install.dir.create(&install.stage)?;
        install.staged = true;
        use std::io::Write;
        file.write_all(bytes)?;
        file.sync_all()?;
        drop(file);
        install.dir.install(&install.stage, &install.final_name)?;
        install.installed = true;
        match install.dir.remove(&install.stage) {
            Ok(()) => install.staged = false,
            Err(e) if e.kind() == io::ErrorKind::NotFound => install.staged = false,
            Err(_) => {}
        }
        install.dir.sync_names()?;
        Ok(install)
    }

    pub(super) fn keep_on_commit_attempt(&mut self) {
        self.keep = true;
    }
}

impl Drop for Staged {
    fn drop(&mut self) {
        if self.staged {
            let _ = self.dir.remove(&self.stage);
        }
        if self.installed && !self.keep {
            let _ = self.dir.remove(&self.final_name);
        }
    }
}

#[cfg(unix)]
mod platform {
    use rustix::fs::{self, AtFlags, Mode, OFlags};
    use std::fs::File;
    use std::io;
    use std::path::Path;

    pub(crate) fn open_input(path: &Path) -> io::Result<File> {
        let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
        let file: File = fs::open(path, flags, Mode::empty())?.into();
        if !file.metadata()?.is_file() {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(file)
    }

    pub(crate) struct Directory {
        root: File,
        dir: File,
    }

    impl Directory {
        pub(crate) fn open(root: &Path, profile: &str, create: bool) -> io::Result<Self> {
            let name = super::directory_name(profile)?;
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::DIRECTORY | OFlags::CLOEXEC;
            let r = fs::open(root, flags, Mode::empty())?;
            if create {
                match fs::mkdirat(&r, name.as_str(), Mode::from_raw_mode(0o700)) {
                    Ok(()) => {}
                    Err(rustix::io::Errno::EXIST) => {}
                    Err(e) => return Err(e.into()),
                }
            }
            let d = fs::openat(&r, name.as_str(), flags, Mode::empty())?;
            if fs::fstat(&d)?.st_mode & 0o777 != 0o700 {
                return Err(io::Error::from(io::ErrorKind::PermissionDenied));
            }
            Ok(Self {
                root: r.into(),
                dir: d.into(),
            })
        }

        pub(crate) fn create(&self, name: &str) -> io::Result<File> {
            let flags =
                OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::NOFOLLOW | OFlags::CLOEXEC;
            Ok(fs::openat(&self.dir, name, flags, Mode::from_raw_mode(0o600))?.into())
        }

        pub(crate) fn read(&self, name: &str) -> io::Result<File> {
            // NONBLOCK prevents an unexpected FIFO from blocking before fstat.
            let flags = OFlags::RDONLY | OFlags::NOFOLLOW | OFlags::CLOEXEC | OFlags::NONBLOCK;
            let file: File = fs::openat(&self.dir, name, flags, Mode::empty())?.into();
            if !file.metadata()?.is_file() || fs::fstat(&file)?.st_mode & 0o777 != 0o600 {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            Ok(file)
        }

        pub(crate) fn install(&self, stage: &str, dest: &str) -> io::Result<()> {
            // Android SELinux can deny hard links even in a writable
            // directory. Linux/Android support a same-directory, no-replace
            // rename; don't fall back to a replacing rename after an error.
            #[cfg(any(target_os = "linux", target_os = "android"))]
            fs::renameat_with(
                &self.dir,
                stage,
                &self.dir,
                dest,
                fs::RenameFlags::NOREPLACE,
            )?;
            #[cfg(not(any(target_os = "linux", target_os = "android")))]
            fs::linkat(&self.dir, stage, &self.dir, dest, AtFlags::empty())?;
            Ok(())
        }

        pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
            Ok(fs::unlinkat(&self.dir, name, AtFlags::empty())?)
        }

        pub(crate) fn sync_names(&self) -> io::Result<()> {
            self.dir.sync_all()?;
            // Persist the directory itself even if an earlier attempt made
            // it but failed before syncing its new name in the parent.
            self.root.sync_all()
        }
    }
}

#[cfg(windows)]
mod platform {
    use std::fs::{self, File, OpenOptions};
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::os::windows::fs::{MetadataExt, OpenOptionsExt};
    use std::path::{Path, PathBuf};
    use windows_sys::Win32::Storage::FileSystem::{
        FILE_ATTRIBUTE_REPARSE_POINT, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE, MOVEFILE_WRITE_THROUGH, MoveFileExW,
    };

    pub(crate) fn open_input(path: &Path) -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let m = file.metadata()?;
        if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::from(io::ErrorKind::InvalidData));
        }
        Ok(file)
    }

    pub(crate) struct Directory {
        path: PathBuf,
        _root: File,
        _dir: File,
    }

    fn checked_dir(path: &Path) -> io::Result<File> {
        // Open the reparse point itself (if any) and disallow delete-sharing
        // while using the directory. Privacy is inherited from the app root.
        let d = OpenOptions::new()
            .read(true)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
            .open(path)?;
        let m = d.metadata()?;
        if !m.is_dir() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
            return Err(io::Error::from(io::ErrorKind::PermissionDenied));
        }
        Ok(d)
    }

    impl Directory {
        pub(crate) fn open(root: &Path, profile: &str, create: bool) -> io::Result<Self> {
            let root_handle = checked_dir(root)?;
            let path = root.join(super::directory_name(profile)?);
            if create {
                match fs::create_dir(&path) {
                    Ok(()) => {}
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e),
                }
            }
            let dir_handle = checked_dir(&path)?;
            Ok(Self {
                path,
                _root: root_handle,
                _dir: dir_handle,
            })
        }

        pub(crate) fn create(&self, name: &str) -> io::Result<File> {
            OpenOptions::new()
                .write(true)
                .create_new(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.path.join(name))
        }

        pub(crate) fn read(&self, name: &str) -> io::Result<File> {
            let f = OpenOptions::new()
                .read(true)
                .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
                .open(self.path.join(name))?;
            let m = f.metadata()?;
            if !m.is_file() || m.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                return Err(io::Error::from(io::ErrorKind::InvalidData));
            }
            Ok(f)
        }

        pub(crate) fn install(&self, stage: &str, dest: &str) -> io::Result<()> {
            let wide = |name| {
                self.path
                    .join(name)
                    .as_os_str()
                    .encode_wide()
                    .chain(Some(0))
                    .collect::<Vec<_>>()
            };
            let source = wide(stage);
            let target = wide(dest);
            // Both buffers are NUL-terminated and alive during the call. Do
            // not request replace or copy-across-volume behavior.
            if unsafe { MoveFileExW(source.as_ptr(), target.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        }

        pub(crate) fn remove(&self, name: &str) -> io::Result<()> {
            fs::remove_file(self.path.join(name))
        }

        pub(crate) fn sync_names(&self) -> io::Result<()> {
            // The native install call above requests write-through semantics.
            // Lasting behavior under NTFS power loss remains a validation gate.
            Ok(())
        }
    }
}
