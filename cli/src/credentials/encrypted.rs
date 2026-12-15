use super::*;
use age::secrecy::SecretString;
use serde_json::json;
use std::io;
use std::{
    fs::{self, File},
    io::{BufReader, Write},
    path::PathBuf,
    sync::OnceLock,
};

pub(super) struct Vault {
    dir: PathBuf,
    key: OnceLock<Result<SecretString>>,
    interactive: bool,
    fd: Option<u32>,
}
impl Vault {
    pub(super) fn new(state: &Path, fd: Option<u32>, interactive: bool) -> Self {
        Self {
            dir: state.join("credentials"),
            key: OnceLock::new(),
            interactive,
            fd,
        }
    }
    fn secret(&self, first: bool) -> Result<SecretString> {
        self.key
            .get_or_init(|| {
                if let Some(fd) = self.fd {
                    use std::os::fd::FromRawFd;
                    let raw = i32::try_from(fd).map_err(|_| "INVALID_UNLOCK_FD")?;
                    // The caller owns this descriptor. Duplicate it rather than reopening /proc,
                    // which can reset a regular file's offset and reject otherwise valid pipes.
                    let duplicate = unsafe { libc::fcntl(raw, libc::F_DUPFD_CLOEXEC, 3) };
                    if duplicate < 0 {
                        return Err("INVALID_UNLOCK_FD".into());
                    }
                    let input = unsafe { File::from_raw_fd(duplicate) };
                    let mut reader = BufReader::with_capacity(1, input);
                    let flags = unsafe { libc::fcntl(raw, libc::F_GETFL) };
                    if flags < 0
                        || flags & libc::O_ACCMODE == libc::O_WRONLY
                        || flags & libc::O_PATH != 0
                    {
                        return Err("INVALID_UNLOCK_FD".into());
                    }
                    return Ok(secret_line(&mut reader)?.into());
                }
                if let Some(dir) = std::env::var_os("CREDENTIALS_DIRECTORY") {
                    let path = Path::new(&dir).join("mxm-unlock");
                    if !path.is_absolute() || !path.is_file() {
                        return Err("SYSTEMD_CREDENTIAL_UNAVAILABLE".into());
                    }
                    let file = File::open(path).map_err(|_| "SYSTEMD_CREDENTIAL_UNAVAILABLE")?;
                    return Ok(secret_line(&mut BufReader::new(file))?.into());
                }
                if !self.interactive {
                    return Err("CREDENTIAL_LOCKED".into());
                }
                if !first {
                    return hidden("解锁已有凭据").map(Into::into).map_err(|e| {
                        if e == "TERMINAL_REQUIRED" {
                            "CREDENTIAL_LOCKED".into()
                        } else {
                            e
                        }
                    });
                }
                eprintln!("本机设置在账号认证前生效，即使登录失败，下次仍需此解锁口令。");
                let secret = hidden("设置本机凭据解锁口令")?;
                if secret != hidden("再次输入本机凭据解锁口令")? {
                    return Err("CREDENTIAL_PASSPHRASE_MISMATCH".into());
                }
                Ok(secret.into())
            })
            .clone()
    }
    pub(super) fn contains(&self, binding: &str) -> Result<bool> {
        match fs::symlink_metadata(&self.dir) {
            Ok(meta) if meta.is_dir() => (),
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(false),
            _ => return Err("CREDENTIAL_DIRECTORY_INVALID".into()),
        }
        let file = self.dir.join(format!("{:x}.age", Sha256::digest(binding)));
        match fs::symlink_metadata(file) {
            Ok(meta) if meta.is_file() => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            _ => Err("CREDENTIAL_FILE_INVALID".into()),
        }
    }
    fn read(&self, path: &Path, binding: &str) -> Result<Option<String>> {
        let meta = match fs::symlink_metadata(path) {
            Ok(meta) => meta,
            Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
            Err(_) => return Err("CREDENTIAL_READ_FAILED".into()),
        };
        use std::os::unix::fs::PermissionsExt;
        if !meta.is_file() || meta.len() > 65536 || meta.permissions().mode() & 0o077 != 0 {
            return Err("CREDENTIAL_FILE_INVALID".into());
        }
        let bytes = fs::read(path).map_err(|_| "CREDENTIAL_READ_FAILED")?;
        let mut identity = age::scrypt::Identity::new(self.secret(false)?);
        identity.set_max_work_factor(16);
        let decryptor =
            age::Decryptor::new(bytes.as_slice()).map_err(|_| "CREDENTIAL_DECRYPT_FAILED")?;
        let mut reader = decryptor
            .decrypt(std::iter::once(&identity as &dyn age::Identity))
            .map_err(|_| "CREDENTIAL_DECRYPT_FAILED")?;
        let mut plain = Vec::new();
        reader
            .read_to_end(&mut plain)
            .map_err(|_| "CREDENTIAL_DECRYPT_FAILED")?;
        let record: serde_json::Value =
            serde_json::from_slice(&plain).map_err(|_| "CREDENTIAL_FILE_INVALID")?;
        if record["binding"] != binding {
            return Err("CREDENTIAL_BINDING_MISMATCH".into());
        }
        Ok(Some(
            record["value"]
                .as_str()
                .ok_or("CREDENTIAL_FILE_INVALID")?
                .to_owned(),
        ))
    }
    fn save(&self, path: &Path, binding: &str, value: &str) -> Result<()> {
        let mut recipient = age::scrypt::Recipient::new(self.secret(false)?);
        recipient.set_work_factor(16);
        let encryptor =
            age::Encryptor::with_recipients(std::iter::once(&recipient as &dyn age::Recipient))
                .map_err(|_| "CREDENTIAL_ENCRYPT_FAILED")?;
        let mut temp =
            tempfile::NamedTempFile::new_in(&self.dir).map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        let mut writer = encryptor
            .wrap_output(temp.as_file_mut())
            .map_err(|_| "CREDENTIAL_ENCRYPT_FAILED")?;
        writer
            .write_all(
                &serde_json::to_vec(&json!({"binding":binding,"value":value}))
                    .map_err(|_| "CREDENTIAL_ENCRYPT_FAILED")?,
            )
            .map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        writer.finish().map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        temp.as_file()
            .sync_all()
            .map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        if binding == "mxm-key-check" {
            temp.persist_noclobber(path)
                .map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        } else {
            temp.persist(path).map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        }
        self.sync_dir()
    }
    fn sync_dir(&self) -> Result<()> {
        File::open(&self.dir)
            .and_then(|d| d.sync_all())
            .map_err(|_| "CREDENTIAL_WRITE_FAILED".into())
    }
    // Check the unlock key before authentication can rotate the server-side token.
    pub(super) fn check_key(&self, may_initialize: bool) -> Result<()> {
        if !may_initialize && !self.dir.is_dir() {
            return Err("CREDENTIAL_FILE_INVALID".into());
        }
        djhx_memo_core::private_directory(&self.dir).map_err(|_| "CREDENTIAL_DIRECTORY_INVALID")?;
        let path = self.dir.join("key-check.age");
        let empty = || -> Result<bool> {
            Ok(fs::read_dir(&self.dir)
                .map_err(|_| "CREDENTIAL_READ_FAILED")?
                .next()
                .is_none())
        };
        match self.read(&path, "mxm-key-check")? {
            Some(value) if value == "1" => return Ok(()),
            None if may_initialize && empty()? => (),
            _ => return Err("CREDENTIAL_FILE_INVALID".into()),
        }
        self.secret(true)?;
        if !empty()? {
            return Err("CREDENTIAL_FILE_INVALID".into());
        }
        self.save(&path, "mxm-key-check", "1")?;
        if self.read(&path, "mxm-key-check")?.as_deref() != Some("1") {
            return Err("CREDENTIAL_FILE_INVALID".into());
        }
        Ok(())
    }
    pub(super) fn perform(&self, binding: &str, op: Op<'_>) -> Result<Option<String>> {
        djhx_memo_core::private_directory(&self.dir).map_err(|_| "CREDENTIAL_DIRECTORY_INVALID")?;
        let file = self.dir.join(format!("{:x}.age", Sha256::digest(binding)));
        let current = self.read(&file, binding)?;
        match op {
            Op::Load => Ok(current),
            Op::Save(value) => {
                self.save(&file, binding, value)?;
                Ok(Some(String::new()))
            }
            Op::Remove => {
                if current.is_some() {
                    fs::remove_file(file).map_err(|_| "CREDENTIAL_DELETE_FAILED")?;
                    self.sync_dir()?
                }
                Ok(None)
            }
        }
    }
}
