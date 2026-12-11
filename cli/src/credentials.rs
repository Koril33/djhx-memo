use crate::{Result, storage::APP_ID};
use clap::ValueEnum;
use djhx_memo_core::CredentialStore;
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

#[derive(Clone, Copy, ValueEnum)]
pub enum Store {
    System,
    #[cfg(target_os = "linux")]
    Encrypted,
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
    #[cfg(target_os = "linux")]
    file: Option<encrypted::Vault>,
    error: Mutex<Option<String>>,
}
pub struct Callback(pub Arc<Credentials>);

impl Credentials {
    pub fn open(
        state: &Path,
        store: Option<Store>,
        fd: Option<u32>,
        interactive: bool,
    ) -> Result<Arc<Self>> {
        #[cfg(target_os = "linux")]
        let file = {
            let desktop = ["DISPLAY", "WAYLAND_DISPLAY"]
                .iter()
                .any(|k| std::env::var_os(k).is_some_and(|v| !v.is_empty()));
            let encrypted = match store {
                Some(Store::System) => false,
                Some(Store::Encrypted) => true,
                None => fd.is_some() || !desktop,
            };
            if !encrypted && fd.is_some() {
                return Err("UNLOCK_FD_REQUIRES_ENCRYPTED_STORE".into());
            }
            encrypted
                .then(|| encrypted::Vault::new(state, fd, interactive))
                .transpose()?
        };
        #[cfg(windows)]
        {
            let _ = (state, store, interactive);
            if fd.is_some() {
                return Err("UNLOCK_FD_LINUX_ONLY".into());
            }
        }
        Ok(Arc::new(Self {
            #[cfg(target_os = "linux")]
            file,
            error: Mutex::default(),
        }))
    }
    pub fn preflight(&self, target: Option<String>) -> Result<()> {
        #[cfg(target_os = "linux")]
        if let Some(file) = &self.file {
            file.check_key()?;
        }
        self.perform(target.unwrap_or_else(|| "backend-check".into()), Op::Load);
        if let Some(error) = self.error() {
            return Err(error);
        }
        Ok(())
    }
    pub fn error(&self) -> Option<String> {
        self.error.lock().ok()?.clone()
    }
    fn perform(&self, key: String, op: Op<'_>) -> Option<String> {
        let name = format!("{APP_ID}/{:x}", Sha256::digest(key.as_bytes()));
        #[cfg(target_os = "linux")]
        let result = match &self.file {
            Some(v) => v.perform(&name, op),
            None => system::perform(&name, op),
        };
        #[cfg(windows)]
        let result = system::perform(&name, op);
        match result {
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
        self.0.perform(key, Op::Remove);
    }
}
