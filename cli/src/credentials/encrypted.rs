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
}
impl Vault {
    pub(super) fn new(state: &Path, fd: Option<u32>, interactive: bool) -> Result<Self> {
        let key = OnceLock::new();
        if let Some(fd) = fd {
            if fd < 3 {
                return Err("INVALID_UNLOCK_FD".into());
            }
            // Prevent external editors and Secret Service helpers from inheriting the caller's secret channel.
            let raw = i32::try_from(fd).map_err(|_| "INVALID_UNLOCK_FD")?;
            unsafe {
                let flags = libc::fcntl(raw, libc::F_GETFD);
                if flags < 0 || libc::fcntl(raw, libc::F_SETFD, flags | libc::FD_CLOEXEC) < 0 {
                    return Err("INVALID_UNLOCK_FD".into());
                }
            }
            let input =
                File::open(format!("/proc/self/fd/{fd}")).map_err(|_| "INVALID_UNLOCK_FD")?;
            let _ = key.set(Ok(secret_line(&mut BufReader::new(input))?.into()));
        }
        Ok(Self {
            dir: state.join("credentials"),
            key,
            interactive,
        })
    }
    fn secret(&self) -> Result<SecretString> {
        self.key
            .get_or_init(|| {
                if let Some(dir) = std::env::var_os("CREDENTIALS_DIRECTORY") {
                    let file = File::open(Path::new(&dir).join("mxm-unlock"))
                        .map_err(|_| "SYSTEMD_CREDENTIAL_UNAVAILABLE")?;
                    return Ok(secret_line(&mut BufReader::new(file))?.into());
                }
                if self.interactive && std::io::IsTerminal::is_terminal(&io::stderr()) {
                    return Ok(hidden("mxm 凭据解锁口令")?.into());
                }
                Err("CREDENTIAL_LOCKED".into())
            })
            .clone()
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
        let mut identity = age::scrypt::Identity::new(self.secret()?);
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
        let mut recipient = age::scrypt::Recipient::new(self.secret()?);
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
        temp.persist(path).map_err(|_| "CREDENTIAL_WRITE_FAILED")?;
        self.sync_dir()
    }
    fn sync_dir(&self) -> Result<()> {
        File::open(&self.dir)
            .and_then(|d| d.sync_all())
            .map_err(|_| "CREDENTIAL_WRITE_FAILED".into())
    }
    // Check the unlock key before authentication can rotate the server-side token.
    pub(super) fn check_key(&self) -> Result<()> {
        djhx_memo_core::private_directory(&self.dir).map_err(|_| "CREDENTIAL_DIRECTORY_INVALID")?;
        let path = self.dir.join("key-check.age");
        if self.read(&path, "mxm-key-check")?.is_none() {
            if fs::read_dir(&self.dir)
                .map_err(|_| "CREDENTIAL_READ_FAILED")?
                .next()
                .is_some()
            {
                return Err("CREDENTIAL_FILE_INVALID".into());
            }
            self.save(&path, "mxm-key-check", "1")?;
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
