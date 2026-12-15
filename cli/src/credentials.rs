pub use crate::input::stdin_secrets;
use crate::{Result, storage::APP_ID};
use clap::ValueEnum;
use djhx_memo_core::{CliBinding, CredentialStore};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, Read},
    path::Path,
    sync::{Arc, Mutex},
};

#[cfg(target_os = "linux")]
mod encrypted;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;
#[cfg(target_os = "linux")]
use linux as system;
#[cfg(windows)]
use windows as system;

#[derive(Clone, Copy, ValueEnum, PartialEq, Eq)]
pub enum Store {
    System,
    #[cfg(target_os = "linux")]
    Encrypted,
}

impl Store {
    pub fn label(self) -> &'static str {
        match self {
            Self::System => "system",
            #[cfg(target_os = "linux")]
            Self::Encrypted => "encrypted",
        }
    }
}

pub fn protect_fd(store: Option<Store>, fd: Option<u32>) -> Result<()> {
    if let Some(fd) = fd {
        if store == Some(Store::System) {
            return Err("UNLOCK_FD_REQUIRES_ENCRYPTED_STORE".into());
        }
        #[cfg(target_os = "linux")]
        linux::protect_fd(fd)?;
        #[cfg(windows)]
        {
            let _ = fd;
            return Err("UNLOCK_FD_LINUX_ONLY".into());
        }
    }
    Ok(())
}

fn bound_store(
    binding: &CliBinding,
    store: Option<Store>,
    fd: Option<u32>,
) -> Result<Option<Store>> {
    let bound = match binding.backend.as_deref() {
        Some("system") => Some(Store::System),
        #[cfg(target_os = "linux")]
        Some("encrypted") => Some(Store::Encrypted),
        Some(_) => return Err("CLI_DEVICE_STATE_INVALID".into()),
        None => None,
    };
    if store.is_some() && bound.is_some() && store != bound {
        return Err("CREDENTIAL_STORE_CONFLICT".into());
    }
    if bound.or(store) == Some(Store::System) && fd.is_some() {
        return Err("UNLOCK_FD_REQUIRES_ENCRYPTED_STORE".into());
    }
    Ok(bound)
}

pub fn diagnose(
    binding: &CliBinding,
    store: Option<Store>,
    fd: Option<u32>,
) -> Result<serde_json::Value> {
    let pinned = bound_store(binding, store, fd)?.or(store);
    #[cfg(target_os = "linux")]
    {
        linux::diagnose(binding, pinned, fd)
    }
    #[cfg(windows)]
    {
        let _ = pinned;
        Ok(
            serde_json::json!({"backend":"system","available":true,"prompt_available":windows::prompt_available(),
            "unlock_source":null,"error":null,"reason":null}),
        )
    }
}

pub fn hidden(label: &str) -> Result<String> {
    system::hidden(label)
}
pub fn secret_line(input: &mut impl BufRead) -> Result<String> {
    let mut line = String::new();
    let n = input
        .take(8193)
        .read_line(&mut line)
        .map_err(|_| "SECRET_INPUT_FAILED")?;
    if n == 0 || n > 8192 {
        return Err("INVALID_SECRET_INPUT".into());
    }
    if line.ends_with('\n') {
        line.pop();
        if line.ends_with('\r') {
            line.pop();
        }
    }
    if line.is_empty() {
        return Err("EMPTY_SECRET".into());
    }
    Ok(line)
}
pub struct Credentials {
    store: Option<Store>,
    fd: Option<u32>,
    selected: std::sync::OnceLock<Store>,
    prepared: Mutex<Option<(String, String)>>,
    #[cfg(target_os = "linux")]
    file: encrypted::Vault,
    error: Mutex<Option<String>>,
}
pub struct Callback(pub Arc<Credentials>);

fn name(key: &str) -> String {
    format!("{APP_ID}/{:x}", Sha256::digest(key.as_bytes()))
}

impl Credentials {
    pub fn open(
        state: &Path,
        store: Option<Store>,
        fd: Option<u32>,
        interactive: bool,
    ) -> Result<Arc<Self>> {
        #[cfg(windows)]
        let _ = (state, interactive);
        Ok(Arc::new(Self {
            store,
            fd,
            selected: std::sync::OnceLock::new(),
            prepared: Mutex::default(),
            #[cfg(target_os = "linux")]
            file: encrypted::Vault::new(state, fd, interactive),
            error: Mutex::default(),
        }))
    }

    pub fn validate(&self, binding: &CliBinding) -> Result<()> {
        bound_store(binding, self.store, self.fd)?;
        Ok(())
    }

    // Select and validate only when a concrete account operation actually needs a secret.
    pub fn prepare(&self, binding: &CliBinding, auth: Option<bool>) -> Result<Store> {
        let pinned = bound_store(binding, self.store, self.fd)?;
        if let Some(provider) = self.selected.get() {
            return Ok(*provider);
        }
        #[cfg(windows)]
        let provider = {
            let _ = (pinned, auth);
            Store::System
        };
        #[cfg(target_os = "linux")]
        let provider = {
            let selected = if let Some(key) = &binding.reference {
                if let Some(pinned) = pinned {
                    pinned
                } else {
                    linux::legacy(&self.file, &name(key), self.store)?
                }
            } else {
                linux::first_store(self.store, self.fd, auth.unwrap_or(true))?
            };
            match selected {
                Store::System => {
                    if self.fd.is_some() {
                        return Err("UNLOCK_FD_REQUIRES_ENCRYPTED_STORE".into());
                    }
                    linux::require_service()?;
                }
                Store::Encrypted => self
                    .file
                    .check_key(auth.is_some() && !binding.vault_in_use)?,
            }
            selected
        };
        if let Some(key) = &binding.reference {
            let Some(token) = self.invoke(provider, key, Op::Load)? else {
                #[cfg(target_os = "linux")]
                if binding.backend.is_none() && self.store.is_some() {
                    return Err("CREDENTIAL_STORE_AMBIGUOUS".into());
                }
                return Err("CREDENTIAL_MISSING".into());
            };
            if token.is_empty() {
                return Err("CREDENTIAL_FILE_INVALID".into());
            }
            // Avoid a second keyring prompt or expensive decryption between provider
            // verification and the core's first lookup. Never cache across a write.
            *self.prepared.lock().map_err(|_| "CREDENTIAL_READ_FAILED")? =
                Some((key.clone(), token));
        }
        self.selected
            .set(provider)
            .map_err(|_| "CREDENTIAL_STORE_CONFLICT")?;
        Ok(provider)
    }

    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }
    pub fn cleanup(&self, retired: &CliBinding) -> Result<()> {
        let key = retired
            .reference
            .as_deref()
            .ok_or("CLI_DEVICE_STATE_INVALID")?;
        let provider = match self.prepare(retired, None) {
            Err(e) if e == "CREDENTIAL_MISSING" => return Ok(()),
            other => other?,
        };
        self.invoke(provider, key, Op::Remove)?;
        Ok(())
    }
    fn invoke(&self, provider: Store, key: &str, op: Op<'_>) -> Result<Option<String>> {
        let target = name(key);
        match provider {
            Store::System => system::perform(&target, op),
            #[cfg(target_os = "linux")]
            Store::Encrypted => self.file.perform(&target, op),
        }
    }
    fn perform(&self, key: String, op: Op<'_>) -> Option<String> {
        let provider = *self.selected.get()?;
        let prepared = self.prepared.lock().ok()?.take();
        if let Some((checked, token)) = prepared
            && checked == key
            && matches!(op, Op::Load)
        {
            return Some(token);
        }
        match self.invoke(provider, &key, op) {
            Ok(value) => value,
            Err(e) => {
                *self.error.lock().ok()? = Some(e);
                None
            }
        }
    }
}
#[derive(Copy, Clone)]
enum Op<'a> {
    Load,
    Save(&'a str),
    Remove,
}
impl CredentialStore for Callback {
    fn load(&self, key: String) -> Option<String> {
        self.0.perform(key, Op::Load)
    }
    fn save(&self, key: String, token: String) -> bool {
        self.0.perform(key, Op::Save(&token)).is_some()
    }
    fn remove(&self, key: String) {
        self.0.perform(key.clone(), Op::Remove);
        if self.0.error().is_none()
            && self.0.perform(key, Op::Load).is_some()
            && let Ok(mut error) = self.0.error.lock()
        {
            *error = Some("CREDENTIAL_DELETE_FAILED".into());
        }
    }
}
