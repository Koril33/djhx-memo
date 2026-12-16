use crate::{
    Result,
    credentials::{Callback, Credentials},
};
use djhx_memo_core::{MemoApp, StoragePaths, native_dataset_choices, private_directory};
use serde_json::{Value, json};
use std::{
    fs::{File, OpenOptions},
    path::{Path, PathBuf},
    sync::Arc,
};

pub const APP_ID: &str = "site.djhx.memo.cli";

#[cfg(windows)]
fn default_roots() -> Result<[PathBuf; 4]> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt, ptr, slice};
    use windows_sys::Win32::{
        System::Com::CoTaskMemFree,
        UI::Shell::{FOLDERID_LocalAppData, FOLDERID_RoamingAppData, SHGetKnownFolderPath},
    };
    fn known(id: &windows_sys::core::GUID) -> Result<PathBuf> {
        let mut raw = ptr::null_mut();
        // The shell owns the NUL-terminated result until we free its COM allocation.
        unsafe {
            if SHGetKnownFolderPath(id, 0, ptr::null_mut(), &mut raw) < 0 {
                return Err("KNOWN_FOLDER_UNAVAILABLE".into());
            }
            let mut len = 0;
            while *raw.add(len) != 0 {
                len += 1;
            }
            let path = OsString::from_wide(slice::from_raw_parts(raw, len));
            CoTaskMemFree(raw.cast());
            Ok(PathBuf::from(path).join(APP_ID))
        }
    }
    let local = known(&FOLDERID_LocalAppData)?;
    Ok([
        local.join("data"),
        known(&FOLDERID_RoamingAppData)?.join("config"),
        local.join("state"),
        local.join("cache"),
    ])
}

#[cfg(not(windows))]
fn default_roots() -> Result<[PathBuf; 4]> {
    let home = std::env::home_dir().ok_or("HOME_UNAVAILABLE")?;
    Ok([
        ("XDG_DATA_HOME", ".local/share"),
        ("XDG_CONFIG_HOME", ".config"),
        ("XDG_STATE_HOME", ".local/state"),
        ("XDG_CACHE_HOME", ".cache"),
    ]
    .map(|(var, fallback)| {
        std::env::var_os(var)
            .map(PathBuf::from)
            .filter(|p| {
                p.is_absolute() && !p.components().any(|c| c == std::path::Component::ParentDir)
            })
            .unwrap_or_else(|| home.join(fallback))
            .join(APP_ID)
    }))
}

pub fn paths(root: Option<&Path>) -> Result<StoragePaths> {
    let dirs = match root {
        Some(p)
            if p.is_absolute() && !p.components().any(|c| c == std::path::Component::ParentDir) =>
        {
            ["data", "config", "state", "cache"].map(|s| p.join(APP_ID).join(s))
        }
        Some(_) => return Err("ROOT_MUST_BE_ABSOLUTE".into()),
        None => default_roots()?,
    };
    let [data, config, state, cache] = dirs.map(|p| p.into_os_string().into_string());
    let valid = |_| "PATH_ENCODING";
    Ok(StoragePaths {
        data: data.map_err(valid)?,
        config: config.map_err(valid)?,
        state: state.map_err(valid)?,
        cache: cache.map_err(valid)?,
    })
}

pub struct Session {
    pub app: Arc<MemoApp>,
    pub space: String,
    pub dataset: String,
    pub location: String,
    pub info: Value,
    pub access: Arc<Credentials>,
    pub allow_http: bool,
    pub scoped: bool,
    pub session_id: Option<String>,
    observation: PathBuf,
    pub selection_id: String,
    _lock: File,
}

// Two first-use processes may both see a missing directory before either creates it.
fn ensure_private(path: &Path) -> std::io::Result<()> {
    match private_directory(path) {
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => private_directory(path),
        result => result,
    }
}

pub(crate) fn ensure_parent(dir: &Path) -> Result<()> {
    let parent = dir.parent().ok_or("INVALID_ROOT")?;
    // An XDG root may itself be the app directory. Never harden shared ancestors.
    if parent.file_name().is_some_and(|name| name == APP_ID) {
        std::fs::create_dir_all(parent.parent().ok_or("INVALID_ROOT")?)
            .map_err(|_| "ROOT_UNAVAILABLE")?;
        ensure_private(parent).map_err(|_| "ROOT_UNAVAILABLE")?;
    } else {
        std::fs::create_dir_all(parent).map_err(|_| "ROOT_UNAVAILABLE")?;
    }
    Ok(())
}

impl Session {
    pub fn open(
        paths: &StoragePaths,
        requested: Option<&str>,
        access: Arc<Credentials>,
        allow_http: bool,
    ) -> Result<Self> {
        let guard = Self::lock_installation(paths)?;
        Self::open_locked(paths, requested, access, allow_http, guard)
    }
    pub fn lock_installation(paths: &StoragePaths) -> Result<File> {
        for dir in [&paths.data, &paths.config, &paths.state, &paths.cache] {
            ensure_parent(Path::new(dir))?;
        }
        let state = Path::new(&paths.state);
        ensure_private(state).map_err(|_| "STATE_UNAVAILABLE")?;
        // Serialize bootstrap initialization as well as the subsequent dataset open.
        let guard = OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(state.join("mxm.lock"))
            .map_err(|_| "STATE_UNAVAILABLE")?;
        guard.try_lock().map_err(|err| match err {
            std::fs::TryLockError::WouldBlock => "DATASET_BUSY",
            _ => "STORAGE_LOCK_FAILED",
        })?;
        Ok(guard)
    }
    pub fn open_locked(
        paths: &StoragePaths,
        requested: Option<&str>,
        access: Arc<Credentials>,
        allow_http: bool,
        guard: File,
    ) -> Result<Self> {
        let state = Path::new(&paths.state);
        if !state
            .join("bootstrap/context.json")
            .try_exists()
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")?
            && [
                state.join("device-state.json"),
                state.join("mxm-bindings.json"),
                state.join("credentials"),
                Path::new(&paths.data).join("storage.json"),
                Path::new(&paths.data).join("profiles.json"),
            ]
            .iter()
            .any(|file| file.try_exists().unwrap_or(true))
        {
            return Err("CLI_DEVICE_STATE_INVALID".into());
        }
        let app = MemoApp::open_cli(
            paths.clone(),
            Box::new(Callback(access.clone())),
            requested,
            allow_http,
        )
        .map_err(str::to_owned)?;
        let dataset = native_dataset_choices(paths.clone(), APP_ID.into())
            .map_err(|_| "REGISTRY_UNAVAILABLE")?
            .into_iter()
            .find(|d| d.active)
            .ok_or("NO_ACTIVE_DATASET")?;
        let info = invoke(&app, json!({"action":"state"}))?;
        let profile = &info["profile"];
        let space = profile["id"].as_str().ok_or("INVALID_PROFILE")?.to_owned();
        let metadata = app.cli_binding(&space)?;
        let observation = Path::new(&paths.state).join(format!(
            "mxm-credential-{}-{}.json",
            dataset.dataset_id, space
        ));
        Ok(Self {
            app,
            space,
            dataset: dataset.dataset_id,
            location: dataset.display_path,
            info,
            access,
            allow_http,
            scoped: requested.is_some(),
            session_id: metadata.session_id,
            observation,
            selection_id: metadata.selection_id,
            _lock: guard,
        })
    }
    pub fn validate_remote(&self) -> Result<()> {
        self.access.validate(&self.app.cli_binding(&self.space)?)
    }

    // Observations never authorize access. Once a session changes they are
    // ignored, even if an old backend still has the same physical key.
    pub fn credential_status(&self) -> (&'static str, Option<&'static str>) {
        let fallback = if self.session_id.is_some() {
            ("saved", None)
        } else {
            ("none", None)
        };
        if !self.account() {
            return fallback;
        }
        let Ok(file) = File::open(&self.observation) else {
            return fallback;
        };
        let Ok(row) = serde_json::from_reader::<_, Value>(std::io::Read::take(file, 4096)) else {
            return ("unknown", None);
        };
        if row["version"] != 1 || row["session"] != json!(self.session_id) {
            return fallback;
        }
        match row["code"].as_str() {
            Some("CREDENTIAL_MISSING") if self.session_id.is_none() => {
                ("missing", Some("CREDENTIAL_MISSING"))
            }
            Some("CREDENTIAL_LOCKED") => ("locked", Some("CREDENTIAL_LOCKED")),
            Some("SECRET_SERVICE_UNAVAILABLE") => {
                ("unavailable", Some("SECRET_SERVICE_UNAVAILABLE"))
            }
            Some("KEYRING_READ_FAILED") => ("unavailable", Some("KEYRING_READ_FAILED")),
            Some("CREDENTIAL_FILE_INVALID") => ("unknown", Some("CREDENTIAL_FILE_INVALID")),
            _ => fallback,
        }
    }

    // Login selects its resulting account, which can differ from the space
    // that was selected when this command opened the installation.
    pub fn clear_login_observation(&self, id: &str) {
        if let Ok(profile) = uuid::Uuid::parse_str(id) {
            let path = self
                .observation
                .with_file_name(format!("mxm-credential-{}-{profile}.json", self.dataset));
            if let Err(error) = std::fs::remove_file(path)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                eprintln!("无法清理旧凭据状态，请检查本地目录权限。");
            }
        }
    }

    fn observe(&self, code: Option<&str>) -> Result<()> {
        let Some(code) = code else {
            if let Err(error) = std::fs::remove_file(&self.observation)
                && error.kind() != std::io::ErrorKind::NotFound
            {
                return Err("CLI_DEVICE_STATE_INVALID".into());
            }
            return Ok(());
        };
        if !matches!(
            code,
            "CREDENTIAL_MISSING"
                | "CREDENTIAL_LOCKED"
                | "SECRET_SERVICE_UNAVAILABLE"
                | "KEYRING_READ_FAILED"
                | "CREDENTIAL_FILE_INVALID"
        ) {
            return Ok(());
        }
        let session = if code == "CREDENTIAL_MISSING" {
            None
        } else {
            self.session_id.as_deref()
        };
        let mut temp = tempfile::NamedTempFile::new_in(
            self.observation
                .parent()
                .ok_or("CLI_DEVICE_STATE_INVALID")?,
        )
        .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        serde_json::to_writer(
            &mut temp,
            &json!({"version":1,"session":session,"code":code}),
        )
        .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        temp.persist(&self.observation)
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        Ok(())
    }

    pub fn ensure_remote(&self) -> Result<()> {
        let result = self.load_remote();
        if let Err(code) = &result {
            if code == "CREDENTIAL_MISSING" {
                self.app
                    .cli_missing_credential(&self.app.cli_binding(&self.space)?)?;
            }
            self.observe(Some(code))?;
        } else {
            self.observe(None)?;
        }
        result
    }

    pub fn load_remote(&self) -> Result<()> {
        let binding = self.app.cli_binding(&self.space)?;
        if binding.reference.is_none() {
            return Err("AUTH_REQUIRED".into());
        }
        let provider = self.access.prepare(&binding, None)?;
        self.app
            .cli_provider(&binding, provider.label())
            .map_err(|e| self.access.error().unwrap_or_else(|| e.into()))
    }

    pub fn prepare_login(&self, server: &str, username: &str, piped: bool) -> Result<()> {
        let mut binding = self.app.cli_login_binding(server, username)?;
        let provider = match self.access.prepare(&binding, Some(piped)) {
            Err(e) if e == "CREDENTIAL_MISSING" => {
                self.app.cli_missing_credential(&binding)?;
                binding = self.app.cli_login_binding(server, username)?;
                self.access.prepare(&binding, Some(piped))?
            }
            result => result?,
        };
        self.app
            .cli_provider(&binding, provider.label())
            .map_err(|e| self.access.error().unwrap_or_else(|| e.into()))
    }

    pub fn device_action(&self, request: Value) -> Result<Value> {
        let revoke = request["action"] == "revoke_device"
            && request["id"] == self.info["profile"]["device_id"];
        if self.session_id.is_none()
            && (request["action"] == "logout" || revoke)
            && let Some(retired) = self.app.cli_cleanup(&self.space, false)?
        {
            self.access.validate(&retired)?;
            // A retry can remove only the previously retired local key. It must
            // not replay logout or attempt to validate this token against the server.
            let cleared = self.access.cleanup(&retired).is_ok()
                && self.app.cli_cleanup(&self.space, true).is_ok();
            let mut stages = vec!["remote_unconfirmed"];
            if !cleared {
                stages.push("credential_cleanup");
            }
            let mut result = json!({"ok":false,"remote_revoked":false,"local_cleared":cleared,"failure_stages":stages});
            if revoke {
                result["revoked"] = json!(false);
            }
            return Ok(result);
        }
        let mut result = self.call(request)?;
        if result["local_cleared"] == true
            && (self.access.error().is_some() || self.app.cli_cleanup(&self.space, true).is_err())
        {
            result["ok"] = json!(false);
            result["local_cleared"] = json!(false);
            result["failure_stages"]
                .as_array_mut()
                .ok_or("INVALID_CORE_RESPONSE")?
                .push(json!("credential_cleanup"));
        }
        Ok(result)
    }

    pub fn call(&self, request: Value) -> Result<Value> {
        self.call_for(&self.space, request)
    }

    /// A login can change the selected account. Bind subsequent calls to the
    /// resulting ID, letting core reject a mismatch without changing selection.
    pub fn call_for(&self, profile: &str, mut request: Value) -> Result<Value> {
        request["profile_id"] = json!(profile);
        invoke(&self.app, request)
    }
    pub fn switch(&self, id: &str) -> Result<Value> {
        invoke(&self.app, json!({"action":"switch","profile_id":id}))
    }
    pub fn account(&self) -> bool {
        self.info["profile"]["kind"] == "account"
    }
    pub fn note(&self, id: &str) -> Result<Value> {
        self.call(json!({"action":"get","id":id}))
    }
}

fn invoke(app: &MemoApp, request: Value) -> Result<Value> {
    decode(&app.invoke(request.to_string()))
}
pub fn decode(raw: &str) -> Result<Value> {
    let mut response: Value = serde_json::from_str(raw).map_err(|_| "INVALID_CORE_RESPONSE")?;
    if response["ok"] == true {
        Ok(response["data"].take())
    } else {
        Err(response["error"]["code"]
            .as_str()
            .filter(|code| {
                code.len() <= 80
                    && !code.is_empty()
                    && code
                        .bytes()
                        .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
            })
            .unwrap_or("INVALID_CORE_RESPONSE")
            .into())
    }
}
