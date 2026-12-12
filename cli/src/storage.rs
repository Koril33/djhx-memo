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
        Ok(Self {
            app,
            space,
            dataset: dataset.dataset_id,
            location: dataset.display_path,
            info,
            access,
            allow_http,
            scoped: requested.is_some(),
            _lock: guard,
        })
    }
    pub fn call(&self, mut request: Value) -> Result<Value> {
        request["profile_id"] = json!(self.space);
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
