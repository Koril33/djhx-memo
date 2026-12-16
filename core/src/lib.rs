//! Shared durable note storage and synchronization for all djhx-memo clients.
//! The behavioral contract is in spec/core-api.md and spec/sync-protocol.md.
#![warn(missing_docs)]

pub mod attachments;
pub mod backup;
pub mod backup_jobs;
mod bootstrap;
mod cli_operations;
mod cli_sync;
mod dataset;
mod db;
pub mod desktop_handoff;
mod highlight;
mod list_actions;
mod markdown_export;
mod model;
mod native_backup;
mod native_backup_schedule;
mod native_preferences;
mod purge;
mod search;
mod share;
mod storage_inventory;
pub mod storage_locations;
mod storage_paths;
mod sync;
mod update_barrier;
mod update_catalog;
pub use dataset::cli_bindings::{CliBinding, inspect_cli_binding};
pub use dataset::{
    AccountQueueInspection, StorageInspection, inspect_account_queues, inspect_storage,
};
pub use markdown_export::markdown_export_filename;
pub use native_backup::{
    BackupCancellation, DatasetChoice, NativeVerifiedBackup, RestoreDestination,
    native_dataset_choices, native_locations_revision, private_backup_staging,
    verify_native_backup,
};
#[cfg(any(windows, target_os = "linux"))]
pub use native_backup_schedule::NativeScheduledDirectory;
pub use native_backup_schedule::{
    NativeBackupSchedule, ScheduledAuthority, ScheduledBackupTarget, ScheduledDocument,
};
pub use native_preferences::{NativePreferences, PresentationPreferences};
pub use storage_inventory::{NativeStorageOverview, native_storage_overview, storage_manifest};
pub use storage_paths::{
    APPLICATION_ID, StoragePaths, prepare_storage, private_directory, valid_app_id,
};
pub use update_catalog::cli as cli_update;
pub use update_catalog::linux_deb::{verify_linux_deb_catalog, verify_linux_deb_identity};
pub use update_catalog::{
    AndroidRelease, MAX_CATALOG_BYTES, Release, UpdateService, validate_published_asset,
    validate_published_catalog,
};

use base64::Engine as _;
use dataset::Dataset;
use model::*;
use rusqlite::{Connection, OptionalExtension, params};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::io::{Cursor, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};

uniffi::setup_scaffolding!();

/// Platform credentials remain in the native backend; tokens never enter UI JSON.
#[uniffi::export(callback_interface)]
pub trait CredentialStore: Send + Sync {
    /// Loads the token for an opaque context/dataset/space/device key.
    fn load(&self, profile_id: String) -> Option<String>;
    /// Stores a token securely; false selects process-memory-only credentials.
    fn save(&self, profile_id: String, token: String) -> bool;
    /// Removes the account token from the platform credential service.
    fn remove(&self, profile_id: String);
}

/// Construction errors do not expose database paths or confidential input.
#[derive(Debug, uniffi::Error)]
pub enum CoreError {
    /// The application data directory or schema could not be opened safely.
    Storage,
    /// The portable preferences document has invalid fields or syntax.
    PreferencesFormat,
    /// The portable preferences version is unknown.
    PreferencesVersion,
    /// The portable preferences document exceeds the byte limit.
    PreferencesLimit,
    /// A concurrent update operation is holding the preferences gate.
    PreferencesBusy,
}
impl std::fmt::Display for CoreError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Storage => "无法安全打开应用本地存储，请检查目录权限或应用版本",
            Self::PreferencesFormat => "偏好文件的格式无效",
            Self::PreferencesVersion => "偏好文件的格式版本不受支持",
            Self::PreferencesLimit => "偏好文件超过 64 KiB",
            Self::PreferencesBusy => "请等待当前更新操作完成",
        })
    }
}
impl std::error::Error for CoreError {}

/// Native application handle, shared by foreground and background work.
#[derive(uniffi::Object)]
pub struct MemoApp {
    inner: Arc<Engine>,
}

#[uniffi::export]
impl MemoApp {
    /// Opens isolated profiles and starts a single background sync coordinator.
    #[uniffi::constructor]
    pub fn new(
        root: String,
        credentials: Box<dyn CredentialStore>,
        allow_insecure_http: bool,
    ) -> std::result::Result<Arc<Self>, CoreError> {
        let engine = Engine::open(
            PathBuf::from(root),
            Arc::from(credentials),
            allow_insecure_http,
        )
        .map_err(|_| CoreError::Storage)?;
        Self::start_engine(engine)
    }

    /// Opens the native bootstrap-selected dataset before enabling synchronization.
    #[uniffi::constructor]
    pub fn open_native(
        paths: StoragePaths,
        application_id: String,
        credentials: Box<dyn CredentialStore>,
        allow_insecure_http: bool,
    ) -> std::result::Result<Arc<Self>, CoreError> {
        let engine = Engine::open_native(
            &paths,
            &application_id,
            Arc::from(credentials),
            allow_insecure_http,
        )
        .map_err(|_| CoreError::Storage)?;
        Self::start_engine(engine)
    }

    /// Executes the documented JSON bridge and returns a safe result envelope.
    pub fn invoke(&self, request_json: String) -> String {
        let result = serde_json::from_str::<Value>(&request_json)
            .map_err(AppError::from)
            .and_then(|request| self.inner.dispatch(&request));
        match result {
            Ok(data) => json!({"ok":true,"data":data}).to_string(),
            Err(error) => json!({"ok":false,"error":error}).to_string(),
        }
    }
}

impl MemoApp {
    /// Opens an independent command-line session without automatic network workers.
    /// A single-command space selection applies to this process only. Storage errors
    /// or an unknown space fail closed. Only debug builds may opt into HTTP fixtures.
    pub fn open_cli(
        paths: StoragePaths,
        credentials: Box<dyn CredentialStore>,
        space: Option<&str>,
        allow_http: bool,
    ) -> std::result::Result<Arc<Self>, &'static str> {
        let mut engine = Engine::open_native(
            &paths,
            "site.djhx.memo.cli",
            Arc::from(credentials),
            cfg!(debug_assertions) && allow_http,
        )
        .map_err(|e| {
            if e.code == "CLI_DEVICE_STATE_INVALID" {
                "CLI_DEVICE_STATE_INVALID"
            } else {
                "STORAGE_OPEN_FAILED"
            }
        })?;
        engine.cli_mode = true;
        if let Some(space) = space {
            let target = engine
                .fixed_profile(space)
                .map_err(|_| "SPACE_UNAVAILABLE")?;
            let registry = engine
                .registry
                .get_mut()
                .map_err(|_| "STORAGE_OPEN_FAILED")?;
            engine.cli_default = Some(registry.selected.clone());
            registry.selected = target.id;
        }
        let engine = Arc::new(engine);
        *lock(&engine.backfill_worker).map_err(|_| "STORAGE_OPEN_FAILED")? =
            Some(db::backfill::start(&engine));
        Ok(Arc::new(Self { inner: engine }))
    }

    /// Resolve the exact login candidate without loading secrets or considering the current default.
    pub fn cli_login_binding(
        &self,
        server: &str,
        username: &str,
    ) -> std::result::Result<CliBinding, &'static str> {
        let server = self
            .inner
            .normalized_server(server)
            .map_err(|_| "INVALID_SERVER_URL")?;
        let registry = self
            .inner
            .registry
            .lock()
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        let profile = registry.profiles.iter().find(|p| {
            p.kind == "account"
                && p.server_url.as_deref() == Some(&server)
                && p.username.as_deref() == Some(username)
        });
        self.inner
            .dataset
            .cli_binding(profile)
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")
    }

    /// Read only CLI target registration, never a credential value.
    pub fn cli_binding(&self, space: &str) -> std::result::Result<CliBinding, &'static str> {
        let profile = self
            .inner
            .fixed_profile(space)
            .map_err(|_| "SPACE_UNAVAILABLE")?;
        self.inner
            .dataset
            .cli_binding(Some(&profile))
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")
    }

    /// Pin this command to its verified provider. Legacy entries may be adopted only after
    /// the matching credential has actually loaded. New grants still require a successful POST.
    pub fn cli_provider(
        &self,
        binding: &CliBinding,
        provider: &str,
    ) -> std::result::Result<(), &'static str> {
        if !self.inner.cli_mode || !matches!(provider, "system" | "encrypted") {
            return Err("CLI_DEVICE_STATE_INVALID");
        }
        if let Some(reference) = &binding.reference {
            let profile = {
                let reg = self
                    .inner
                    .registry
                    .lock()
                    .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
                reg.profiles
                    .iter()
                    .find(|p| {
                        self.inner.dataset.credential_key(p).as_ref() == Some(reference)
                            && reg.persistent_bindings.contains(&p.id)
                            && !reg.logged_out.contains(&p.id)
                    })
                    .cloned()
                    .ok_or("CLI_DEVICE_STATE_INVALID")?
            };
            let actual = self.cli_binding(&profile.id)?;
            if binding.session_id != actual.session_id || binding.backend != actual.backend {
                return Err("CLI_DEVICE_STATE_INVALID");
            }
            self.inner.token(&profile).map_err(|_| "AUTH_REQUIRED")?;
            self.inner
                .dataset
                .cli_adopt(&profile, provider)
                .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        }
        *self
            .inner
            .cli_backend
            .lock()
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")? = Some(provider.into());
        Ok(())
    }

    /// Retire a binding only after the provider(s) positively reported the credential absent.
    pub fn cli_missing_credential(
        &self,
        binding: &CliBinding,
    ) -> std::result::Result<(), &'static str> {
        let Some(reference) = &binding.reference else {
            return Err("CLI_DEVICE_STATE_INVALID");
        };
        let mut reg = self
            .inner
            .registry
            .lock()
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        let profile = reg
            .profiles
            .iter()
            .find(|p| self.inner.dataset.credential_key(p).as_ref() == Some(reference))
            .cloned()
            .ok_or("CLI_DEVICE_STATE_INVALID")?;
        let actual = self
            .inner
            .dataset
            .cli_binding(Some(&profile))
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")?;
        if !self.inner.cli_mode
            || actual.session_id != binding.session_id
            || actual.reference != binding.reference
        {
            return Err("CLI_DEVICE_STATE_INVALID");
        }
        reg.persistent_bindings.remove(&profile.id);
        reg.logged_out.insert(profile.id.clone());
        self.inner
            .persist_cli(&reg, true, None)
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")
    }

    /// Return a retired reference only for explicit cleanup. It cannot be used to
    /// establish a session. A newer grant discards the retirement under the same lock.
    pub fn cli_cleanup(
        &self,
        space: &str,
        finish: bool,
    ) -> std::result::Result<Option<CliBinding>, &'static str> {
        if !self.inner.cli_mode {
            return Err("CLI_DEVICE_STATE_INVALID");
        }
        let profile = self
            .inner
            .fixed_profile(space)
            .map_err(|_| "SPACE_UNAVAILABLE")?;
        self.inner
            .dataset
            .cli_retirement(&profile, finish)
            .map_err(|_| "CLI_DEVICE_STATE_INVALID")
    }

    /// Only recovery spaces originating from a backup require online copy verification.
    pub fn cli_copy_requires_token(&self, source: &str) -> bool {
        self.inner.cli_mode
            && self.inner.registry.lock().ok().is_some_and(|reg| {
                reg.origins
                    .get(source)
                    .is_some_and(|origin| origin.reason == "archive_restore")
            })
    }

    fn start_engine(engine: Engine) -> std::result::Result<Arc<Self>, CoreError> {
        let engine = Arc::new(engine);
        Engine::start(&engine);
        *lock(&engine.backfill_worker).map_err(|_| CoreError::Storage)? =
            Some(db::backfill::start(&engine));
        *lock(&engine.attachment_worker).map_err(|_| CoreError::Storage)? =
            Some(attachments::worker(&engine));
        Ok(Arc::new(Self { inner: engine }))
    }
}

impl Drop for MemoApp {
    fn drop(&mut self) {
        let worker = self
            .inner
            .attachment_worker
            .lock()
            .ok()
            .and_then(|mut w| w.take());
        drop(worker);
        // A retiring projection worker must not hold the data-directory lock
        // when the platform immediately opens the app again.
        let retiring = self
            .inner
            .backfill_worker
            .lock()
            .ok()
            .and_then(|mut worker| worker.take());
        drop(retiring);
    }
}

pub(crate) struct Engine {
    cli_mode: bool,
    cli_receipts: Mutex<Vec<Value>>,
    cli_default: Option<String>,
    cli_backend: Mutex<Option<String>>,
    activity: Arc<update_barrier::ActivityGate>,
    backfill_worker: Mutex<Option<db::backfill::Worker>>,
    attachment_worker: Mutex<Option<attachments::TransferWorker>>,
    attachment_wake: AtomicBool,
    attachment_revision: AtomicU64,
    attachment_work: Mutex<()>,
    image_export_work: Arc<AtomicBool>,
    root: PathBuf,
    dataset: Dataset,
    _root_lock: std::fs::File,
    registry: Mutex<Registry>,
    credentials: Arc<dyn CredentialStore>,
    tokens: Mutex<HashMap<String, String>>,
    credentials_loaded: Mutex<HashSet<String>>,
    persistent: Mutex<HashMap<String, bool>>,
    statuses: Mutex<HashMap<String, SyncInfo>>,
    retry_after: Mutex<HashMap<String, Instant>>,
    share: Mutex<Option<share::ShareSession>>,
    auto_blocked: Mutex<HashSet<String>>,
    requested: Mutex<HashSet<String>>,
    manual_requested: Mutex<HashSet<String>>,
    running: Mutex<HashMap<String, sync::Followers>>,
    finished: Condvar,
    redirects_seen: Mutex<HashMap<String, Value>>,
    http: reqwest::blocking::Client,
    allow_http: bool,
    foreground: AtomicBool,
    event: AtomicU64,
    selection_revision: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    m.lock().map_err(|_| {
        AppError::new(
            "LOCAL_STORAGE_FAILED",
            "本地状态暂时不可用，请重启应用并保留编辑内容",
        )
    })
}

impl Engine {
    fn open(
        root: PathBuf,
        credentials: Arc<dyn CredentialStore>,
        allow_http: bool,
    ) -> Result<Self> {
        std::fs::create_dir_all(&root)?;
        let root = std::fs::canonicalize(root)?;
        let child = |name| {
            root.join(name)
                .into_os_string()
                .into_string()
                .map_err(|_| AppError::new("LOCAL_STORAGE_FAILED", "本机存储路径不是 Unicode"))
        };
        // Unlike Android's Context cacheDir, a standalone caller's cache
        // has no framework owner to create it before opening the dataset.
        let cache = child("cache")?;
        private_directory(std::path::Path::new(&cache))?;
        Self::open_native(
            &StoragePaths {
                data: child("data")?,
                config: child("config")?,
                state: child("state")?,
                cache,
            },
            APPLICATION_ID,
            credentials,
            allow_http,
        )
    }

    fn open_native(
        paths: &StoragePaths,
        application_id: &str,
        credentials: Arc<dyn CredentialStore>,
        allow_http: bool,
    ) -> Result<Self> {
        let (dataset, registry, root_lock) = Dataset::open(paths, application_id, allow_http)?;
        let root = dataset.data().to_path_buf();
        let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
            rustls::crypto::ring::default_provider(),
        ))
        .with_safe_default_protocol_versions()
        .map_err(|_| AppError::network())?
        .with_root_certificates(rustls::RootCertStore::from_iter(
            webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
        ))
        .with_no_client_auth();
        let http = reqwest::blocking::Client::builder()
            .use_preconfigured_tls(tls)
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(35))
            .redirect(reqwest::redirect::Policy::none())
            .user_agent(concat!("djhx-memo/", env!("CARGO_PKG_VERSION")))
            .build()
            .map_err(|_| AppError::network())?;
        let this = Self {
            cli_mode: false,
            cli_receipts: Mutex::default(),
            cli_default: None,
            cli_backend: Mutex::default(),
            activity: Arc::default(),
            backfill_worker: Mutex::new(None),
            attachment_worker: Mutex::new(None),
            attachment_wake: AtomicBool::new(false),
            attachment_revision: AtomicU64::new(0),
            attachment_work: Mutex::new(()),
            image_export_work: Arc::default(),
            root,
            dataset,
            _root_lock: root_lock,
            registry: Mutex::new(registry),
            credentials,
            tokens: Mutex::new(HashMap::new()),
            credentials_loaded: Mutex::new(HashSet::new()),
            persistent: Mutex::new(HashMap::new()),
            statuses: Mutex::new(HashMap::new()),
            retry_after: Mutex::new(HashMap::new()),
            share: Mutex::new(None),
            auto_blocked: Mutex::new(HashSet::new()),
            requested: Mutex::new(HashSet::new()),
            manual_requested: Mutex::new(HashSet::new()),
            running: Mutex::new(HashMap::new()),
            finished: Condvar::new(),
            redirects_seen: Mutex::new(HashMap::new()),
            http,
            allow_http,
            foreground: AtomicBool::new(true),
            event: AtomicU64::new(1),
            selection_revision: AtomicU64::new(0),
        };
        Ok(this)
    }

    fn cli_session_id(&self, profile: &Profile) -> Result<Option<String>> {
        Ok(self.dataset.cli_binding(Some(profile))?.session_id)
    }

    fn persist_cli(
        &self,
        registry: &Registry,
        protect: bool,
        grant: Option<(&Profile, &str, String)>,
    ) -> Result<()> {
        if let Some(selected) = &self.cli_default {
            let mut saved = registry.clone();
            saved.selected.clone_from(selected);
            return self.dataset.cli_save_device(&saved, protect, grant);
        }
        self.dataset.cli_save_device(registry, protect, grant)
    }

    fn persist_device(&self, registry: &Registry) -> Result<()> {
        if self.cli_mode {
            return self.persist_cli(registry, false, None);
        }
        self.dataset.save_device(registry)
    }

    fn open_db(&self, profile: &Profile) -> Result<Connection> {
        self.dataset.open_db(profile)
    }

    #[cfg(test)]
    fn path(&self, profile: &Profile) -> PathBuf {
        self.dataset.path(profile)
    }

    fn local_profile(&self) -> Profile {
        let mut local = Profile::local();
        local.id.clone_from(&self.dataset.local_id);
        local
    }

    fn profile_key<'a>(&'a self, id: &'a str) -> &'a str {
        if id == "local" {
            &self.dataset.local_id
        } else {
            id
        }
    }
    fn profile(&self, request: &Value) -> Result<Profile> {
        let registry = lock(&self.registry)?;
        if request
            .get("profile_id")
            .and_then(Value::as_str)
            .is_some_and(|p| self.profile_key(p) != registry.selected)
        {
            return Err(AppError::new(
                "PROFILE_CHANGED",
                "当前空间已变化，原编辑内容请复制保存",
            ));
        }
        registry
            .profiles
            .iter()
            .find(|p| p.id == registry.selected)
            .cloned()
            .ok_or_else(|| AppError::new("NOT_FOUND", "空间不存在"))
    }
    fn fixed_profile(&self, id: &str) -> Result<Profile> {
        lock(&self.registry)?
            .profiles
            .iter()
            .find(|p| p.id == self.profile_key(id))
            .cloned()
            .ok_or_else(|| AppError::new("NOT_FOUND", "空间不存在"))
    }
    fn search_notes(&self, request: &Value) -> Result<Value> {
        let query = request["query"].as_str().unwrap_or("");
        let include_deleted = request["scope"]["include_deleted"]
            .as_bool()
            .unwrap_or(false);
        let registry = lock(&self.registry)?.clone();
        let kind = request["scope"]["kind"].as_str().unwrap_or("current");
        let mut targets: Vec<Profile> = Vec::new();
        let mut scope = Vec::new();
        if kind == "cli_logged_in" {
            if !self.cli_mode || request["scope"].get("space_ids").is_some() {
                return Err(AppError::new(
                    "INVALID_REQUEST",
                    "该范围仅用于 CLI 固定集合",
                ));
            }
            let root = text(request, "profile_id")?;
            if self.profile_key(&root) != registry.selected {
                return Err(AppError::new(
                    "PROFILE_CHANGED",
                    "当前空间已变化，请重新搜索",
                ));
            }
            scope = self.cli_search_scope(&registry)?;
            targets.extend(
                registry
                    .profiles
                    .iter()
                    .filter(|p| scope.iter().any(|(id, _)| *id == p.id))
                    .cloned(),
            );
        } else if kind == "local_and_current_account" {
            // 0.1.13 fixed scope: all local spaces plus the selected account when
            // the selection is an account, resolved from one registry snapshot.
            if !request["scope"]["space_ids"].is_null() {
                return Err(AppError::new(
                    "INVALID_REQUEST",
                    "固定范围搜索不接受显式空间列表",
                ));
            }
            let selected_id = request["profile_id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or_else(|| AppError::new("INVALID_REQUEST", "固定范围搜索需要 profile_id"))?;
            if self.profile_key(selected_id) != registry.selected {
                return Err(AppError::new(
                    "PROFILE_CHANGED",
                    "当前空间已变化，请重新搜索",
                ));
            }
            targets.extend(
                registry
                    .profiles
                    .iter()
                    .filter(|p| p.kind == "local")
                    .cloned(),
            );
            if let Some(profile) = registry
                .profiles
                .iter()
                .find(|p| p.id == registry.selected)
                .filter(|p| p.kind == "account")
            {
                targets.push(profile.clone());
            }
        } else if let Some(ids) = request["scope"]["space_ids"].as_array() {
            for id in ids.iter().filter_map(Value::as_str) {
                if let Some(profile) = registry
                    .profiles
                    .iter()
                    .find(|p| p.id == self.profile_key(id))
                {
                    targets.push(profile.clone());
                }
            }
        } else {
            let selected = registry.profiles.iter().find(|p| p.id == registry.selected);
            match kind {
                "all_local" => targets.extend(
                    registry
                        .profiles
                        .iter()
                        .filter(|p| p.kind == "local")
                        .cloned(),
                ),
                "account" => {
                    if let Some(profile) = selected.filter(|p| p.kind == "account") {
                        targets.push(profile.clone());
                    }
                }
                _ => {
                    if let Some(profile) = selected.filter(|p| p.kind != "recovery") {
                        targets.push(profile.clone());
                    }
                }
            }
        }
        // Recovery spaces are read-only archives outside the v1 search scope.
        targets.retain(|p| p.kind != "recovery");
        let mut hits: Vec<crate::search::SearchHit> = Vec::new();
        let mut initializing = Vec::new();
        for profile in targets {
            let database = self.open_db(&profile)?;
            if profile.kind == "account" && bootstrap::pending(&database)? {
                initializing.push(profile.id);
                continue;
            }
            for mut hit in db::search_notes(&database, query, include_deleted)? {
                hit.profile_id = profile.id.clone();
                hit.space_kind = profile.kind.clone();
                hits.push(hit);
            }
        }
        hits.sort_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| b.updated_at.cmp(&a.updated_at))
                .then_with(|| a.note_id.cmp(&b.note_id))
                .then_with(|| a.profile_id.cmp(&b.profile_id))
        });
        let truncated = hits.len() > 50;
        hits.truncate(50);
        let mut result = json!({"hits": hits, "truncated": truncated});
        if kind == "cli_logged_in" {
            let current = lock(&self.registry)?;
            if current.selected != registry.selected || self.cli_search_scope(&current)? != scope {
                return Err(AppError::new("PROFILE_CHANGED", "授权已变化，请重新搜索"));
            }
        }
        if kind == "cli_logged_in" || !initializing.is_empty() {
            result["initializing_profile_ids"] = json!(initializing);
        }
        Ok(result)
    }
    fn changed(&self, profile: &Profile) {
        self.event.fetch_add(1, Ordering::SeqCst);
        if profile.kind == "account"
            && let Ok(mut wanted) = self.requested.lock()
        {
            wanted.insert(profile.id.clone());
        }
    }
    fn token(&self, profile: &Profile) -> Result<String> {
        // Serialize credential loading with login/logout and recovery. In
        // particular, a slow platform load cannot resurrect an old session.
        let registry = lock(&self.registry)?;
        if profile.kind != "account"
            || registry.logged_out.contains(&profile.id)
            || registry.profiles.iter().all(|p| {
                p.id != profile.id || p.kind != "account" || p.device_id != profile.device_id
            })
        {
            return Err(AppError::new(
                "AUTH_REQUIRED",
                "请重新登录，当前笔记仍可离线使用",
            ));
        }
        self.dataset.verify_session(profile)?;
        if let Some(token) = lock(&self.tokens)?.get(&profile.id).cloned() {
            return Ok(token);
        }
        if !registry.persistent_bindings.contains(&profile.id) {
            return Err(AppError::new(
                "AUTH_REQUIRED",
                "请重新登录，当前笔记仍可离线使用",
            ));
        }
        if !lock(&self.credentials_loaded)?.insert(profile.id.clone()) {
            return Err(AppError::new(
                "AUTH_REQUIRED",
                "请重新登录，当前笔记仍可离线使用",
            ));
        }
        if let Some(token) = self
            .dataset
            .credential_key(profile)
            .and_then(|key| self.credentials.load(key))
        {
            lock(&self.tokens)?.insert(profile.id.clone(), token.clone());
            lock(&self.persistent)?.insert(profile.id.clone(), true);
            return Ok(token);
        }
        Err(AppError::new(
            "AUTH_REQUIRED",
            "请重新登录，当前笔记仍可离线使用",
        ))
    }
    fn writable(&self, profile: &Profile) -> Result<MutexGuard<'_, Registry>> {
        let registry = lock(&self.registry)?;
        if registry.selected != profile.id {
            return Err(AppError::new(
                "PROFILE_CHANGED",
                "空间已变化，请保留原编辑内容",
            ));
        }
        if registry
            .profiles
            .iter()
            .find(|p| p.id == profile.id)
            .is_none_or(|p| p.read_only)
        {
            return Err(AppError::new(
                "RECOVERY_REQUIRED",
                "恢复空间为只读，请选择复制到账号空间",
            ));
        }
        if profile.kind == "account" && bootstrap::pending(&self.open_db(profile)?)? {
            return Err(bootstrap::not_ready());
        }
        Ok(registry)
    }

    fn dispatch(&self, request: &Value) -> Result<Value> {
        let _activity = self.activity.enter()?;
        let action = text(request, "action")?;
        if action == "highlight_code" {
            return Ok(json!(highlight::highlight_markdown(&text(
                request, "source"
            )?)));
        }
        if action == "login" || action == "register" {
            return self.authenticate(request, action == "register");
        }
        if action == "switch" {
            let requested = text(request, "profile_id")?;
            let target = self.profile_key(&requested).to_owned();
            let mut registry = lock(&self.registry)?;
            let target_profile = registry
                .profiles
                .iter()
                .find(|p| p.id == target)
                .cloned()
                .ok_or_else(|| AppError::new("NOT_FOUND", "空间不存在"))?;
            self.open_db(&target_profile)?;
            if registry.selected != target {
                self.selection_revision.fetch_add(1, Ordering::SeqCst);
                registry.selected = target;
                *lock(&self.share)? = None;
            }
            self.persist_device(&registry)?;
            drop(registry);
            self.changed(&target_profile);
            return Ok(json!(target_profile));
        }
        if action == "foreground" {
            let active = request["active"].as_bool().unwrap_or(true);
            let previously_active = self.foreground.swap(active, Ordering::SeqCst);
            let profile = self.profile(&json!({}))?;
            if active {
                if !previously_active && profile.kind == "account" && !profile.read_only {
                    let db = self.open_db(&profile)?;
                    attachments::resume_attachment_downloads(&db)?;
                }
                self.wake_attachments();
                self.changed(&profile);
            }
            return Ok(json!({"active":active}));
        }
        if action == "search_notes" {
            return self.search_notes(request);
        }
        if matches!(action.as_str(), "attachment_usage" | "local_image_usage") {
            let selection = self.selection_revision.load(Ordering::Acquire);
            let profile = self.profile(request)?;
            if request["profile_id"]
                .as_str()
                .map(|id| self.profile_key(id))
                != Some(profile.id.as_str())
            {
                return Err(AppError::new("INVALID_REQUEST", "需要当前账号空间"));
            }
            if action == "local_image_usage" {
                return self.local_image_usage(&profile, selection);
            }
            drop(_activity);
            return self.attachment_usage(profile, selection);
        }
        let profile = self.profile(request)?;
        if action == "state" {
            return self.state(&profile);
        }
        if self.cli_mode && action == "cli_share_session" {
            return self.cli_share_session(&profile);
        }
        if self.cli_mode && action == "cli_transfer" {
            drop(_activity);
            return self.cli_transfer(&profile, request["digest"].as_str());
        }
        if self.cli_mode && action == "cli_image_list" {
            return self.cli_image_list(&profile, &text(request, "id")?);
        }
        if action == "attachment_editor_anchor" {
            return self.attachment_editor_anchor(request);
        }
        if action == "local_image_receipt" {
            return self.local_image_receipt(request);
        }
        if action == "attachment_retry_downloads" {
            return self.retry_attachment_downloads(request);
        }
        if matches!(action.as_str(), "share_get" | "share_list" | "share_write") {
            return self.share_dispatch(&profile, &action, request);
        }
        if matches!(action.as_str(), "cancel_bootstrap" | "resume_bootstrap") {
            if request["profile_id"].as_str() != Some(profile.id.as_str()) {
                return Err(AppError::new("INVALID_REQUEST", "首次同步操作需要空间标识"));
            }
            return self.control_bootstrap(&profile, action == "cancel_bootstrap");
        }
        if self.cli_mode && matches!(action.as_str(), "write_receipt" | "confirm_observed_purge") {
            return self.write_receipt(&profile, request);
        }
        if self.cli_mode && action == "resolve_conflict" {
            return self.resolve_conflict(&profile, request);
        }
        if self.cli_mode && action == "sync" && request["wait"] == true {
            if request["bootstrap_only"] == true {
                // CLI holds the exclusive dataset lock and has no background sync
                // worker. Never let a login turn into a push of an existing outbox.
                if profile.kind != "account" || request["profile_id"].as_str() != Some(&profile.id)
                {
                    return Err(AppError::new("PROFILE_CHANGED", "需要当前账号空间"));
                }
                let db = self.open_db(&profile)?;
                if !bootstrap::pending(&db)?
                    || bootstrap::inactive(&db)?
                    || !bootstrap::pristine(&db)?
                {
                    return Err(bootstrap::not_ready());
                }
            }
            return self.cli_round(&profile);
        }
        if action == "sync" {
            let join_running = !self.cli_mode && request["join_running"] == true;
            let selection = self.selection_revision.load(Ordering::SeqCst);
            if join_running {
                if request["wait"] != true
                    || profile.kind != "account"
                    || profile.read_only
                    || request["profile_id"].as_str() != Some(profile.id.as_str())
                {
                    return Err(AppError::new("INVALID_REQUEST", "下拉刷新需要当前账号空间"));
                }
                self.profile(request)?;
            } else {
                lock(&self.auto_blocked)?.remove(&profile.id);
            }
            if request["wait"].as_bool().unwrap_or(false) {
                // Return a superseded call's outcome to its caller without writing
                // the old error into the replacement session's shared SyncInfo.
                let result = self.synchronize_or_join(&profile, join_running);
                let mut info = self.sync_info(&profile)?;
                if join_running && self.selection_revision.load(Ordering::SeqCst) != selection {
                    return Err(AppError::new("PROFILE_CHANGED", "当前空间已变化"));
                }
                if let Err(error) = result {
                    if join_running {
                        // A later round can already have replaced the shared status.
                        info.state = self.sync_error_state(&error).into();
                        info.error = Some(error);
                    } else if error.code == "SESSION_CHANGED" {
                        info.error = Some(error);
                    }
                }
                return Ok(json!(info));
            } else {
                lock(&self.manual_requested)?.insert(profile.id.clone());
                self.changed(&profile);
            }
            return Ok(json!(self.sync_info(&profile)?));
        }
        if action == "logout" {
            return self.logout(&profile);
        }
        if action == "devices" {
            return Ok(self.api(&profile, "GET", "/v1/devices", None)?["devices"].clone());
        }
        if action == "forget_device" {
            let target = text(request, "id")?;
            if !valid_id(&target) {
                return Err(AppError::new("INVALID_REQUEST", "设备标识无效"));
            }
            self.api(
                &profile,
                "DELETE",
                &format!("/v1/devices/{target}/record"),
                None,
            )?;
            return Ok(json!({"forgotten":true}));
        }
        if action == "revoke_device" {
            let target = text(request, "id")?;
            if !valid_id(&target) {
                return Err(AppError::new("INVALID_REQUEST", "设备标识无效"));
            }
            if self.cli_mode && profile.device_id.as_deref() == Some(&target) {
                let mut result = self.logout(&profile)?;
                result["revoked"] = result["remote_revoked"].clone();
                return Ok(result);
            }
            let token = self.token(&profile)?;
            self.api_with_token(
                &profile,
                &token,
                "DELETE",
                &format!("/v1/devices/{target}"),
                None,
            )?;
            if profile.device_id.as_deref() == Some(&target) {
                self.forget_token_if_current(&profile, Some(&token))?;
            }
            return Ok(json!({"revoked":true}));
        }
        if action == "import" {
            return self.import(request, &profile);
        }
        if action == "batch_set_deleted" {
            return self.batch_deleted(request, &profile);
        }
        if action == "batch_purge" {
            return self.batch_purge(request, &profile);
        }
        if action == "import_markdown" {
            return self.import_markdown(request, &profile);
        }
        let mut database = self.open_db(&profile)?;
        if profile.kind == "account" && bootstrap::pending(&database)? {
            return Err(bootstrap::not_ready());
        }
        match action.as_str() {
            "list" => {
                let query = request["query"].as_str().unwrap_or("");
                let deleted = request["deleted"].as_bool().unwrap_or(false);
                Ok(json!(
                    db::list(&database, query, deleted)?
                        .iter()
                        .map(|n| n.view(profile.kind == "account", db::blocked(&database, &n.id)))
                        .collect::<Vec<_>>()
                ))
            }
            "get" => {
                let n = db::note(&database, &text(request, "id")?)?;
                Ok(n.view(profile.kind == "account", db::blocked(&database, &n.id)))
            }
            "create" => {
                let _guard = self.writable(&profile)?;
                let tx =
                    database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let n = db::create(
                    &tx,
                    content(text(request, "content")?)?,
                    &text(request, "request_id")?,
                    profile.kind == "account",
                )?;
                cli_operations::mark(&tx, &n, self.cli_mode && profile.kind == "account")?;
                tx.commit()?;
                self.changed(&profile);
                Ok(n.view(profile.kind == "account", false))
            }
            "purge" => {
                let _guard = self.writable(&profile)?;
                let n = purge::request(
                    &mut database,
                    &text(request, "id")?,
                    counter(&text(request, "expected_generation")?)?,
                    profile.kind == "account",
                )?;
                self.changed(&profile);
                Ok(n.view(profile.kind == "account", false))
            }
            "save" | "set_deleted" | "toggle_task" => {
                let _guard = self.writable(&profile)?;
                let tx =
                    database.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                let requested_id = text(request, "id")?;
                let expected = counter(&text(request, "expected_generation")?)?;
                let mut n = db::note(&tx, &requested_id)?;
                if n.purge_state == "purged" {
                    return Err(AppError::new(
                        "NOTE_PURGED",
                        "笔记已被彻底删除，可将未保存文字另存新笔记",
                    ));
                }
                if n.purge_state == "pending" {
                    return Err(AppError::new("PURGE_PENDING", "笔记正在等待彻底删除"));
                }
                if n.purge_state == "rejected" {
                    n.purge_state = "none".into();
                }
                let mut redirected = false;
                if n.generation != expected {
                    let alias:Option<(String,i64)>=tx.query_row("SELECT target_id,target_generation FROM redirects WHERE source_id=?1 AND source_generation=?2",params![requested_id,expected],|r|Ok((r.get(0)?,r.get(1)?))).optional()?;
                    if let Some((target, generation)) = alias {
                        let candidate = db::note(&tx, &target)?;
                        // The alias only redirects identity and generation; it
                        // must not bypass the destination's deletion barrier.
                        if candidate.purge_state == "purged" {
                            return Err(AppError::new(
                                "NOTE_PURGED",
                                "笔记已被彻底删除，可将未保存文字另存新笔记",
                            ));
                        }
                        if candidate.purge_state == "pending" {
                            return Err(AppError::new("PURGE_PENDING", "笔记正在等待彻底删除"));
                        }
                        if candidate.generation == generation {
                            n = candidate;
                            redirected = true;
                        } else {
                            return Err(AppError::new(
                                "LOCAL_GENERATION_CONFLICT",
                                "冲突副本已有新代次，请保留当前缓冲并重新读取",
                            ));
                        }
                    } else {
                        return Err(AppError::new(
                            "LOCAL_GENERATION_CONFLICT",
                            "笔记已有新代次，请保留当前缓冲并重新读取",
                        ));
                    }
                }
                if n.generation == n.acknowledged
                    && let Some(shadow) = db::shadow(&tx, &n.id)?
                {
                    n.base_rev = counter(&shadow.rev)?;
                }
                match action.as_str() {
                    "save" => n.content = content(text(request, "content")?)?,
                    "set_deleted" => {
                        n.deleted = request["deleted"]
                            .as_bool()
                            .ok_or_else(|| AppError::new("INVALID_REQUEST", "缺少删除状态"))?
                    }
                    _ => {
                        n.content = toggle_task(
                            &n.content,
                            request["line"]
                                .as_u64()
                                .ok_or_else(|| AppError::new("INVALID_REQUEST", "任务行无效"))?
                                as usize,
                        )?
                    }
                }
                n.generation += 1;
                n.updated_at = now();
                if profile.kind != "account" {
                    n.acknowledged = n.generation;
                }
                db::put(&tx, &n)?;
                cli_operations::mark(&tx, &n, self.cli_mode && profile.kind == "account")?;
                tx.commit()?;
                self.changed(&profile);
                let mut view = n.view(profile.kind == "account", db::blocked(&database, &n.id));
                if redirected {
                    view["redirected_from"] = json!(requested_id);
                }
                Ok(view)
            }
            "export" => export(
                &database,
                &profile,
                request["include_deleted"].as_bool().unwrap_or(false),
                request["deleted_only"].as_bool().unwrap_or(false),
            ),
            _ => Err(AppError::new("INVALID_REQUEST", "不支持的核心操作")),
        }
    }

    fn sync_info(&self, profile: &Profile) -> Result<SyncInfo> {
        // Recovery can change this profile's kind while a sync call waits.
        let profile = self.fixed_profile(&profile.id)?;
        let db = self.open_db(&profile)?;
        let mut status = lock(&self.statuses)?
            .get(&profile.id)
            .cloned()
            .unwrap_or_else(|| {
                SyncInfo::new(if profile.kind == "local" {
                    "local"
                } else if profile.kind == "recovery" {
                    "recovery_required"
                } else {
                    "pending"
                })
            });
        status.pending = if profile.kind == "account" {
            db::pending(&db)?
        } else {
            0
        };
        if status.last_success.is_none() {
            status.last_success = db::get_state(&db, "last_success")?;
        }
        if profile.kind == "account"
            && !self.cli_mode
            && let Err(error) = self.token(&profile)
        {
            // Reading the registry can fail before the cached session is checked.
            if error.code != "AUTH_REQUIRED" {
                return Err(error);
            }
            status.state = "auth_required".into();
        } else if status.state == "synced" && status.pending > 0 {
            status.state = "pending".into();
        }
        if profile.kind == "account" {
            status.bootstrap = bootstrap::status(&db, &status)?;
            if status.bootstrap.is_some() && status.state == "synced" {
                status.state = "pending".into();
            }
        }
        Ok(status)
    }
    fn state(&self, profile: &Profile) -> Result<Value> {
        let registry = lock(&self.registry)?.clone();
        let db = self.open_db(profile)?;
        let local_profile = self.local_profile();
        let local = self.open_db(&local_profile)?;
        let import_count = if profile.kind == "account" && !bootstrap::pending(&db)? {
            self.import_count(&local, &db, &local_profile.id)?
        } else {
            0
        };
        let redirects = db::redirects(&db)?;
        lock(&self.redirects_seen)?.insert(profile.id.clone(), redirects.clone());
        let (sync, persistent) = if self.cli_mode {
            let session = self.cli_active_session(&registry, profile)?;
            (
                self.cli_status(profile, session.as_deref())?,
                session.is_some(),
            )
        } else {
            (
                json!(self.sync_info(profile)?),
                lock(&self.persistent)?
                    .get(&profile.id)
                    .copied()
                    .unwrap_or(false),
            )
        };
        Ok(
            json!({"profile":profile,"profiles":registry.profiles,"event_seq":self.event.load(Ordering::SeqCst).to_string(),"sync":sync,"share_session":self.share_availability(profile)?,"attachments":self.attachment_state(profile)?,"credential_persistent":persistent,"local_import_count":import_count,"redirects":redirects}),
        )
    }
    fn import_count(
        &self,
        source: &Connection,
        target: &Connection,
        source_id: &str,
    ) -> Result<usize> {
        let mut count = 0;
        for n in db::list(source, "", false)? {
            let exists:bool=target.query_row("SELECT EXISTS(SELECT 1 FROM imports WHERE source_profile_id=?1 AND source_note_id=?2 AND source_generation=?3)",params![source_id,n.id,n.generation],|r|r.get(0))?;
            if !exists {
                count += 1;
            }
        }
        Ok(count)
    }
}

fn export(
    db: &Connection,
    profile: &Profile,
    include_deleted: bool,
    deleted_only: bool,
) -> Result<Value> {
    let tx = db.unchecked_transaction()?;
    let notes = export_note_rows(&tx, include_deleted, deleted_only)?;
    let mut archive = zip::ZipWriter::new(Cursor::new(Vec::new()));
    let options =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let mut manifest = Vec::new();
    for n in notes {
        let file = format!("{}.md", n.id);
        archive
            .start_file(&file, options)
            .map_err(|_| AppError::new("EXPORT_FAILED", "无法建立导出文件"))?;
        archive
            .write_all(n.content.as_bytes())
            .map_err(|_| AppError::new("EXPORT_FAILED", "导出内容未完整写入"))?;
        manifest.push(json!({"id":n.id,"file":file,"title":title(&n.content),"deleted":n.deleted,"conflict":n.conflict}));
    }
    archive
        .start_file("manifest.json", options)
        .map_err(|_| AppError::new("EXPORT_FAILED", "无法建立导出清单"))?;
    archive.write_all(&serde_json::to_vec_pretty(&json!({"format_version":1,"exported_at":now(),"source_kind":profile.kind,"notes":manifest}))?)?;
    let bytes = archive
        .finish()
        .map_err(|_| AppError::new("EXPORT_FAILED", "导出文件未完成"))?
        .into_inner();
    tx.commit()?;
    Ok(
        json!({"filename":format!("djhx-memo-{}.zip",chrono::Utc::now().format("%Y%m%d-%H%M%S")),"bytes_base64":base64::engine::general_purpose::STANDARD.encode(bytes)}),
    )
}

fn export_note_rows(
    db: &Connection,
    include_deleted: bool,
    deleted_only: bool,
) -> Result<Vec<LocalNote>> {
    let mut notes = if deleted_only {
        Vec::new()
    } else {
        db::list(db, "", false)?
    };
    if include_deleted || deleted_only {
        notes.extend(db::list(db, "", true)?);
    }
    notes.retain(|n| !matches!(n.purge_state.as_str(), "pending" | "purged"));
    if notes.iter().any(|n| !valid_id(&n.id)) {
        return Err(AppError::new("EXPORT_FAILED", "笔记标识无效，导出已停止"));
    }
    notes.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(notes)
}

fn toggle_task(source: &str, line: usize) -> Result<String> {
    use pulldown_cmark::{Event, Options, Parser};
    for (event, range) in Parser::new_ext(source, Options::ENABLE_TASKLISTS).into_offset_iter() {
        if let Event::TaskListMarker(checked) = event {
            let source_line = source[..range.start]
                .bytes()
                .filter(|c| *c == b'\n')
                .count();
            if source_line == line {
                let mut text = source.to_owned();
                let marker = &source[range.clone()];
                if let Some(offset) = marker.find('[') {
                    let start = range.start + offset + 1;
                    text.replace_range(start..start + 1, if checked { " " } else { "x" });
                    return Ok(text);
                }
            }
        }
    }
    Err(AppError::new(
        "INVALID_REQUEST",
        "当前行不是可勾选的 Markdown 任务",
    ))
}

#[cfg(test)]
mod tests;
