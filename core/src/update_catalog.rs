//! Anonymous, signed application distribution. Never shares account HTTP state.
use crate::native_preferences;
use crate::storage_paths::{
    APPLICATION_ID, Context, ReplayAnchor, StoragePaths, file_exists, private_directory, read_json,
    write_json,
};
use base64::{Engine as _, prelude::BASE64_STANDARD};
use chrono::{DateTime, Utc};
use minisign_verify::{PublicKey, Signature};
use semver::Version;
use serde::{Deserialize, Serialize};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

pub mod cli;
mod coordination;
#[cfg(test)]
mod coordination_tests;
mod schedule;
use schedule::{Action, Schedule};

/// Maximum size of the v1 signed catalog envelope, before decoding its payload.
pub const MAX_CATALOG_BYTES: u64 = 1_048_576;
const MAX_PACKAGE: u64 = 512 * 1_048_576;
const TRUST: &str = include_str!("../../config/update-trust.json");
mod deb_cache;
pub(crate) mod linux_deb;
use linux_deb::LINUX_DEB;
#[cfg(test)]
mod source_tests;
type Result<T> = std::result::Result<T, &'static str>;

#[derive(Clone, Deserialize)]
#[serde(deny_unknown_fields)]
struct Trust {
    feed: String,
    catalog_keys: BTreeMap<String, String>,
    package_keys: BTreeMap<String, String>,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    envelope_version: u32,
    key_id: String,
    payload_base64: String,
    signature: String,
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Catalog {
    schema_version: u32,
    application_id: String,
    channel: String,
    sequence: String,
    issued_at: String,
    expires_at: String,
    #[serde(deserialize_with = "unique_targets")]
    targets: BTreeMap<String, Release>,
    #[serde(default)]
    withdrawn: Vec<String>,
}

impl Catalog {
    fn active_release(&self, target: &str) -> Option<&Release> {
        self.targets.get(target).filter(|release| {
            !self
                .withdrawn
                .contains(&format!("{target}@{}", release.version))
        })
    }
}

// serde rejects duplicate struct fields; map keys need the same explicit rule.
fn unique_targets<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<String, Release>, D::Error> {
    struct Unique;
    impl<'de> serde::de::Visitor<'de> for Unique {
        type Value = BTreeMap<String, Release>;
        fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
            f.write_str("unique platform targets")
        }
        fn visit_map<A: serde::de::MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut values = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, Release>()? {
                if values.insert(key, value).is_some() {
                    return Err(serde::de::Error::custom("duplicate target"));
                }
            }
            Ok(values)
        }
    }
    d.deserialize_map(Unique)
}

/// Verifies a proposed ordinary state copy against the fixed replay anchor.
pub(crate) fn verify_moved_state(
    state: &Path,
    bootstrap: &Path,
    context: &Context,
) -> std::io::Result<()> {
    let anchor: ReplayAnchor = read_json(&bootstrap.join("replay-anchor.json"))?;
    let last = anchor.sequence(context)?;
    let copy = state.join("update-state.json");
    if file_exists(&copy)? {
        let state =
            OrdinaryState::load(&copy, context).map_err(|_| crate::storage_paths::invalid())?;
        let sequence =
            decimal(&state.accepted_sequence).ok_or_else(crate::storage_paths::invalid)?;
        if sequence > last || sequence == last && state.accepted_digest != anchor.digest {
            return Err(crate::storage_paths::invalid());
        }
    }
    Ok(())
}

/// Immutable asset identity, returned only to trusted native platform adapters.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Release {
    /// Stable SemVer without a leading v.
    pub version: String,
    /// Immutable Git tag, v followed by version.
    pub tag: String,
    /// Full source commit ID.
    pub commit: String,
    /// Plain-text release notes.
    pub notes: String,
    /// Immutable HTTPS GitHub asset URL.
    pub url: String,
    /// Exact number of artifact bytes.
    pub size: u64,
    /// Lower-case hex SHA-256 of the artifact.
    pub sha256: String,
    /// Desktop signature in Tauri's .sig encoding.
    pub signature: Option<String>,
    /// Locally pinned package signing key ID.
    pub package_key_id: Option<String>,
    /// Supported sync protocol versions.
    pub protocols: Vec<u32>,
    /// Minimum readable/writable local database schema.
    pub schema_min: u32,
    /// Maximum readable/writable local database schema.
    pub schema_max: u32,
    /// Updater format generation, currently 1.
    pub min_updater: u32,
    /// Android package ID; absent on desktop.
    pub android: Option<AndroidRelease>,
}
/// APK identity prechecked by PackageManager and finally by the system installer.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct AndroidRelease {
    /// Must match the running installation.
    pub application_id: String,
    /// Strictly larger than the installed version code.
    pub version_code: u64,
    /// Minimum Android SDK level.
    pub min_sdk: u32,
    /// SHA-256 of the unchanged release certificate.
    pub certificate_sha256: String,
    /// Supported native ABIs in the universal APK.
    pub abis: Vec<String>,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Saved {
    sequence: u64,
    digest: String,
    last_checked: i64,
    #[serde(default = "enabled")]
    auto_check: bool,
    #[serde(default = "default_download")]
    download_policy: String,
    deferred: String,
    attempted: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct OrdinaryState {
    document_type: String,
    format_version: u32,
    context_id: uuid::Uuid,
    revision: String,
    accepted_sequence: String,
    accepted_digest: Option<String>,
    last_checked_at: Option<String>,
    deferred_version: Option<String>,
    attempted_version: Option<String>,
    installer: Option<()>,
}

impl OrdinaryState {
    fn load(path: &Path, context: &Context) -> Result<Self> {
        let value: Self = read_json(path).map_err(|_| "UPDATE_STORAGE")?;
        let valid_date = value.last_checked_at.as_deref().is_none_or(|s| {
            DateTime::parse_from_rfc3339(s).is_ok_and(|time| {
                time.with_timezone(&Utc)
                    .to_rfc3339_opts(chrono::SecondsFormat::Millis, true)
                    == s
            })
        });
        if value.document_type != "update_state"
            || value.format_version != 1
            || value.context_id != context.context_id
            || value.installer.is_some()
            || decimal(&value.revision).is_none()
            || decimal(&value.accepted_sequence).is_none()
            || !valid_date
            || value
                .deferred_version
                .iter()
                .chain(value.attempted_version.iter())
                .any(|s| s.len() > 80 || Version::parse(s).is_err())
            || match &value.accepted_digest {
                Some(s) => {
                    value.accepted_sequence == "0"
                        || s.len() != 64
                        || !s
                            .bytes()
                            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
                }
                None => value.accepted_sequence != "0",
            }
        {
            return Err("UPDATE_STORAGE");
        }
        Ok(value)
    }
}

fn decimal(s: &str) -> Option<u64> {
    let n: u64 = s.parse().ok()?;
    (n.to_string() == s).then_some(n)
}
fn enabled() -> bool {
    true
}
fn default_download() -> String {
    "unmetered".into()
}
struct Runtime {
    saved: Saved,
    schedule: Schedule,
    cached: bool,
    phase: &'static str,
    candidate: Option<Release>,
    downloaded: u64,
    error: Option<&'static str>,
    source: DownloadSource,
    source_error: Option<&'static str>,
    downloaded_from: Option<DownloadSource>,
    custom_base_url: Option<String>,
    observed_package_url: Option<String>,
    catalog_verified: bool,
    catalog_expires_at: i64,
    linux_release_version: Option<String>,
    deb_block: Option<&'static str>,
    source_generation: u64,
    deb_checked: Option<String>,
    deb_probe: Option<uuid::Uuid>,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum DownloadSource {
    #[default]
    Memo,
    Github,
    Custom,
}
impl DownloadSource {
    fn as_str(self) -> &'static str {
        match self {
            Self::Memo => "memo",
            Self::Github => "github",
            Self::Custom => "custom",
        }
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct PackageReceipt {
    application_id: String,
    target: String,
    version: String,
    sha256: String,
    source: DownloadSource,
    selected_url: String,
    redirect_url: Option<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct TransportPreferences {
    version: u32,
    source: DownloadSource,
}

fn load_source(root: &Path) -> (DownloadSource, Option<&'static str>) {
    let path = root.join("transport-preferences.json");
    if !path.exists() {
        return (DownloadSource::Memo, None);
    }
    let result = (|| {
        let bytes = fs::read(path).ok()?;
        if bytes.len() > 1024 {
            return None;
        }
        let saved: TransportPreferences = serde_json::from_slice(&bytes).ok()?;
        (saved.version == 1).then_some(saved.source)
    })();
    result.map_or((DownloadSource::Memo, Some("UPDATE_SOURCE")), |source| {
        (source, None)
    })
}

/// Per-device updater, isolated from notes, accounts and synchronization.
#[derive(uniffi::Object)]
pub struct UpdateService {
    root: PathBuf,
    config_root: PathBuf,
    state_root: PathBuf,
    bootstrap: Option<(PathBuf, Context)>,
    target: String,
    version: String,
    version_code: u64,
    application_id: String,
    trust: Trust,
    state: Mutex<Runtime>,
    operation: Mutex<()>,
    canceled: AtomicBool,
    source_changing: AtomicBool,
}

#[uniffi::export]
impl UpdateService {
    /// Imports portable preferences while deferring changes during downloads or installation.
    pub fn import_preferences(
        &self,
        bytes: Vec<u8>,
    ) -> std::result::Result<crate::PresentationPreferences, crate::CoreError> {
        self.import_reviewed_preferences(bytes, None)
    }

    /// Commit the selected bytes only if the local file still matches the native preview.
    /// A missing revision is reserved for callers with their own confirmation flow.
    pub fn import_reviewed_preferences(
        &self,
        bytes: Vec<u8>,
        expected: Option<String>,
    ) -> std::result::Result<crate::PresentationPreferences, crate::CoreError> {
        let _operation = self
            .operation
            .try_lock()
            .map_err(|_| crate::CoreError::PreferencesBusy)?;
        let mut state = self.state.lock().map_err(|_| crate::CoreError::Storage)?;
        if state.phase == "preparing"
            || state.schedule.changing
            || self.source_changing.load(Ordering::Acquire)
        {
            return Err(crate::CoreError::PreferencesBusy);
        }
        if self.bootstrap.is_none() {
            return Err(crate::CoreError::Storage);
        }
        let presentation = crate::NativePreferences::for_config(&self.config_root)
            .import_checked(bytes, expected.as_deref())?;
        let prefs = native_preferences::updates(&self.config_root)
            .map_err(|_| crate::CoreError::Storage)?;
        state.apply_preferences(prefs.auto_check, prefs.download_policy);
        let selected = match prefs.source.as_str() {
            "memo" => Some(DownloadSource::Memo),
            "github" => Some(DownloadSource::Github),
            "custom" => Some(DownloadSource::Custom),
            _ => None,
        };
        if let Some(source) = selected {
            self.discard_changed_pending(&mut state, source, &prefs.custom_base_url)
                .map_err(|_| crate::CoreError::Storage)?;
            state.set_transport(source, prefs.custom_base_url);
            state.source_error = None;
        } else {
            state.source_error = Some("UPDATE_SOURCE");
        }
        let recheck = state.phase == "ready";
        drop(state);
        if recheck && let Err(code) = self.restore_package() {
            self.fail(code);
        }
        Ok(presentation)
    }

    /// Opens updater state; corrupt state disables updates without affecting notes.
    #[uniffi::constructor]
    pub fn new(
        paths: StoragePaths,
        target: String,
        version: String,
        version_code: u64,
        application_id: String,
    ) -> Arc<Self> {
        let trust = serde_json::from_str(TRUST).expect("embedded update trust must be valid");
        let context = paths.read_context(&application_id);
        let registered = context
            .as_ref()
            .ok()
            .and_then(|context| paths.read_locations(context).ok());
        let initialized = registered.is_some();
        let bootstrap = context.ok().map(|context| (paths.bootstrap(), context));
        let paths = registered.map_or(paths, |locations| locations.paths());
        Arc::new(Self::open_paths(
            Path::new(&paths.cache).join("updates"),
            paths.config.into(),
            paths.state.into(),
            bootstrap,
            initialized,
            target,
            version,
            version_code,
            application_id,
            trust,
        ))
    }

    /// Returns a native-only status. A cache hit never authorizes installation
    /// unless the current online catalog is valid and the operation has ended.
    pub fn snapshot(&self) -> String {
        self.status(None)
    }

    /// Supplies foreground and network changes even while a worker is busy.
    /// The monotonic millisecond clock must include time spent suspended.
    pub fn observe_environment(&self, active: bool, network: String, elapsed_ms: u64) -> String {
        if let Ok(mut state) = self.state.lock() {
            state.schedule.observe(active, &network, elapsed_ms);
            let plan = &state.schedule;
            let interrupt = match plan.task {
                Some(Action::Download) => {
                    !plan.active
                        || !plan.manual && !plan.allows_network(&state.saved.download_policy)
                }
                Some(Action::Check) => !plan.manual && (!plan.active || plan.network == "offline"),
                _ => false,
            };
            if interrupt {
                state.schedule.interrupted = true;
                self.canceled.store(true, Ordering::Release);
            }
        }
        self.snapshot()
    }

    /// Performs at most one due action. Refresh the network observation before
    /// the next step; a successful check does not itself start a transfer.
    pub fn automatic_step(&self) -> String {
        self.execute(None)
    }

    /// A manual request takes priority over an automatic check in this round.
    pub fn check(&self, manual: bool) -> String {
        self.execute(Some((Action::Check, manual)))
    }

    /// Starts a bounded transfer. Automatic calls use the latest native network
    /// observation, never an untrusted per-command override.
    pub fn download(&self, manual: bool, unmetered: bool) -> String {
        let _ = unmetered;
        self.execute(Some((Action::Download, manual)))
    }

    /// User cancellation suppresses this version until explicit retry or restart.
    pub fn cancel(&self) {
        if let Ok(mut state) = self.state.lock()
            && state.schedule.task == Some(Action::Download)
            && !matches!(state.phase, "ready" | "pending_verification")
        {
            state.block_download("canceled");
            self.canceled.store(true, Ordering::Release);
        }
    }

    /// Cancels a transfer before selecting a built-in download source.
    pub fn set_download_source(&self, source: String) -> String {
        match source.as_str() {
            "memo" => self.change_transport(DownloadSource::Memo, None),
            "github" => self.change_transport(DownloadSource::Github, None),
            _ => self.invalid_source(),
        }
    }

    /// Uses the confirmed HTTPS base only for package transport. Catalog and package trust stay fixed.
    pub fn set_custom_download_base(&self, base_url: String) -> String {
        if self.bootstrap.is_none() || !native_preferences::valid_mirror(&base_url) {
            return self.invalid_source();
        }
        match reqwest::Url::parse(&base_url) {
            Ok(url) => self.change_transport(DownloadSource::Custom, Some(url.into())),
            Err(_) => self.invalid_source(),
        }
    }

    /// Fixed browser-only Linux entry. It never produces an installable candidate.
    pub fn manual_download_url(&self) -> String {
        self.state
            .lock()
            .ok()
            .and_then(|state| browser_url(&state))
            .unwrap_or_default()
    }

    /// Signals tighter policy before waiting for an in-flight automatic job.
    /// Manual transfers are unaffected. The returned outcome reports persistence.
    pub fn preferences(&self, auto_check: bool, download_policy: String) -> String {
        self.change_policy(auto_check, download_policy)
    }

    /// Suppresses background downloading for the offered version, retaining manual access.
    pub fn defer(&self) -> String {
        let result = (|| {
            let _op = self.operation.try_lock().map_err(|_| "busy")?;
            let mut state = self.state.lock().map_err(|_| "failed")?;
            if state.phase == "preparing"
                || state.schedule.changing
                || self.source_changing.load(Ordering::Acquire)
            {
                return Err("busy");
            }
            state.ensure_live()?;
            let mut saved = state.saved.clone();
            saved.deferred = state.candidate.as_ref().ok_or("failed")?.version.clone();
            if self.persist(&saved).is_err() {
                state.fail("UPDATE_STORAGE");
                return Err("failed");
            }
            state.saved = saved;
            Ok(())
        })();
        self.status(Some(match result {
            Ok(()) => "completed",
            Err("busy") => "busy",
            Err(_) => "failed",
        }))
    }

    /// Native-only legacy handoff. Never expose file paths or public keys to UI IPC.
    pub fn prepare_install(&self) -> String {
        self.prepare(None)
    }

    /// Rechecks the exact version and digest the user approved, both before
    /// the online refresh and immediately before authorizing a native installer.
    pub fn prepare_install_for(&self, version: String, sha256: String) -> String {
        self.prepare(Some((&version, &sha256)))
    }

    /// Consume an attempt only after platform-specific recovery has determined
    /// its outcome. A matching running version alone is not a successful update.
    /// A missing or already consumed attempt yields `merged`, never fresh success.
    pub fn finish_installation(&self, version: String, successful: bool) -> String {
        let result = (|| {
            let _op = self.operation.try_lock().map_err(|_| "busy")?;
            let mut state = self.state.lock().map_err(|_| "failed")?;
            if state.error == Some("UPDATE_STORAGE") {
                return Err("failed");
            }
            let Some(pending) = &state.saved.attempted else {
                return Err("merged");
            };
            if pending != &version || successful && version != self.version {
                return Err("failed");
            }
            let mut saved = state.saved.clone();
            saved.attempted = None;
            if self.persist(&saved).is_err() {
                state.fail("UPDATE_STORAGE");
                return Err("failed");
            }
            state.saved = saved;
            if successful {
                state.phase = "completed";
                state.error = None;
            } else {
                state.fail("UPDATE_INSTALL");
            }
            Ok(())
        })();
        self.status(Some(result.err().unwrap_or("completed")))
    }

    /// Copies the currently verified package to a new platform-authorized file.
    /// This method is native-only and does not install or expose the cached file path.
    pub fn save_verified_package(&self, destination: String) -> String {
        match self.export_package(Path::new(&destination)) {
            Ok(()) => "OK",
            Err(code) => code,
        }
        .into()
    }

    /// Clears only the updater's own files while the operation gate is idle.
    /// The replay anchor and accepted catalog state are outside the cache.
    pub fn clear_package_cache(&self) -> String {
        let result = (|| {
            let _operation = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if self.source_changing.load(Ordering::Acquire)
                || state.phase == "preparing"
                || state.schedule.changing
            {
                return Err("UPDATE_BUSY");
            }
            self.remove_owned_package(true)?;
            self.remove_pending()?;
            clean_staging(&self.root)?;
            state.block_download("canceled");
            state.cached = false;
            state.source_generation = state.source_generation.wrapping_add(1);
            if state.phase == "pending_verification" && state.candidate.is_none() {
                state.phase = "idle";
            } else if matches!(state.phase, "ready" | "pending_verification") {
                state.phase = "available";
            }
            state.downloaded = 0;
            state.downloaded_from = None;
            state.observed_package_url = None;
            Ok(())
        })();
        result.err().unwrap_or("OK").into()
    }

    /// Marks a canceled/failed handoff; successful installs are confirmed on next startup.
    pub fn installation_failed(&self) {
        self.fail("UPDATE_INSTALL");
    }
}

/// Validates a signed publishing artifact using the same pinned roots and platform rules as clients.
/// Returns a decimal catalog sequence or a fixed, non-sensitive error code.
pub fn validate_published_catalog(envelope: &[u8]) -> std::result::Result<String, String> {
    let trust: Trust = serde_json::from_str(TRUST).map_err(|_| "UPDATE_CATALOG")?;
    let (catalog, _, sequence) =
        decode(envelope, &trust, Utc::now().timestamp(), APPLICATION_ID).map_err(str::to_owned)?;
    for (target, release) in &catalog.targets {
        validate_release(release, target, APPLICATION_ID, &trust).map_err(str::to_owned)?;
    }
    Ok(sequence.to_string())
}

/// Checks a publishing asset against signed size/hash, the pinned Windows package key,
/// or the DEB control metadata from system dpkg-deb on Linux.
/// APK certificate/manifest identity additionally requires native Android/build-tools verification.
pub fn validate_published_asset(
    envelope: &[u8],
    target: &str,
    path: &Path,
) -> std::result::Result<(), String> {
    let trust: Trust = serde_json::from_str(TRUST).map_err(|_| "UPDATE_CATALOG")?;
    let (catalog, _, _) =
        decode(envelope, &trust, Utc::now().timestamp(), APPLICATION_ID).map_err(str::to_owned)?;
    // Publishers may retain the signed metadata and bytes of a withdrawn target.
    // Client and helper candidate selection independently consult active_release.
    let release = catalog.targets.get(target).ok_or("UPDATE_UNAVAILABLE")?;
    validate_release(release, target, APPLICATION_ID, &trust).map_err(str::to_owned)?;
    let mut file = File::open(path).map_err(|_| "UPDATE_STORAGE")?;
    copy_verified(
        &mut file,
        &mut std::io::sink(),
        release,
        &AtomicBool::new(false),
        |_| Ok(()),
    )
    .map_err(str::to_owned)?;
    verify_package_signature(path, release, target, &trust).map_err(str::to_owned)
}

impl Runtime {
    fn set_transport(&mut self, source: DownloadSource, base: Option<String>) {
        if self.source != source || self.custom_base_url != base {
            self.source_generation = self.source_generation.wrapping_add(1);
            // Built-in origins can be re-derived independently from the signed
            // release. A custom origin needs its still-confirmed base URL.
            if self.downloaded_from == Some(DownloadSource::Custom) && self.custom_base_url != base
            {
                self.downloaded_from = None;
                self.observed_package_url = None;
                self.downloaded = 0;
                self.phase = "available";
            }
            if self.phase != "ready" {
                self.schedule.manual_hold = true;
            }
        }
        self.source = source;
        self.custom_base_url = base;
    }
}

fn browser_url(state: &Runtime) -> Option<String> {
    if state.source_error == Some("UPDATE_SOURCE") {
        return None;
    }
    Some(match (state.source, cfg!(target_arch = "x86_64")) {
        (DownloadSource::Memo, true) => "https://memo.djhx.site/downloads/latest/djhx-memo-linux-amd64.deb",
        (DownloadSource::Github, true) => "https://github.com/Koril33/djhx-memo/releases/latest/download/djhx-memo-linux-amd64.deb",
        (DownloadSource::Memo, false) => "https://memo.djhx.site/",
        (DownloadSource::Github, false) => "https://github.com/Koril33/djhx-memo/releases/latest",
        (DownloadSource::Custom, true) => {
            let version = state.linux_release_version.as_ref()?;
            let base = state.custom_base_url.as_deref()?;
            let file = format!("djhx-memo-{version}-linux-amd64.deb");
            return format_mirror(base, &format!("v{version}"), &file).ok();
        }
        (DownloadSource::Custom, false) => return None,
    }.into())
}

impl UpdateService {
    fn invalid_source(&self) -> String {
        if let Ok(mut state) = self.state.lock() {
            state.source_error = Some("UPDATE_SOURCE");
        }
        self.status(Some("failed"))
    }

    fn change_transport(&self, source: DownloadSource, base: Option<String>) -> String {
        {
            let Ok(s) = self.state.lock() else {
                return self.status(Some("failed"));
            };
            if s.phase == "preparing"
                || s.error == Some("UPDATE_STORAGE")
                || s.schedule.task == Some(Action::Prepare)
                || s.schedule.changing
                || self.source_changing.swap(true, Ordering::AcqRel)
            {
                drop(s);
                // Contention is a command result, not a corrupted source.
                return self.status(Some("busy"));
            }
            // This is not a user cancellation. The old transport must drain
            // before credentials-free source preferences change.
            self.canceled.store(true, Ordering::Release);
        }
        let result = (|| {
            let _op = self.operation.lock().map_err(|_| "failed")?;
            let mut s = self.state.lock().map_err(|_| "failed")?;
            if s.error == Some("UPDATE_STORAGE") {
                return Err("failed");
            }
            let saved = if self.bootstrap.is_some() {
                native_preferences::change_updates(&self.config_root, |prefs| {
                    prefs.set_source(source.as_str(), base.clone());
                })
            } else {
                write_json(
                    &self.config_root.join("transport-preferences.json"),
                    &TransportPreferences { version: 1, source },
                )
            };
            if saved.is_err() {
                s.source_error = Some("UPDATE_SOURCE");
                return Err("failed");
            }
            if let Err(code) = self.discard_changed_pending(&mut s, source, &base) {
                s.fail(code);
                return Err("failed");
            }
            s.set_transport(source, base);
            s.source_error = None;
            if s.error == Some("UPDATE_CANCELED") {
                s.error = None;
                s.phase = if s.candidate.is_some() {
                    "available"
                } else {
                    "idle"
                };
            }
            let recheck = s.phase == "ready";
            drop(s);
            if recheck && let Err(code) = self.restore_package() {
                self.fail(code);
                return Err("failed");
            }
            Ok(())
        })();
        self.source_changing.store(false, Ordering::Release);
        self.status(Some(result.err().unwrap_or("completed")))
    }
    #[cfg(test)]
    fn open(
        root: PathBuf,
        target: String,
        version: String,
        version_code: u64,
        application_id: String,
        trust: Trust,
    ) -> Self {
        Self::open_paths(
            root.clone(),
            root.clone(),
            root,
            None,
            true,
            target,
            version,
            version_code,
            application_id,
            trust,
        )
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "single platform adapter construction boundary"
    )]
    fn open_paths(
        root: PathBuf,
        config_root: PathBuf,
        state_root: PathBuf,
        bootstrap: Option<(PathBuf, Context)>,
        initialized: bool,
        target: String,
        version: String,
        version_code: u64,
        application_id: String,
        trust: Trust,
    ) -> Self {
        let loaded: Result<Saved> = (|| {
            if !initialized {
                return Err("UPDATE_STORAGE");
            }
            if bootstrap.is_some() {
                private_directory(&root).map_err(|_| "UPDATE_STORAGE")?;
            } else {
                fs::create_dir_all(&root).map_err(|_| "UPDATE_STORAGE")?;
            }
            clean_staging(&root)?;
            let saved_path = state_root.join(if bootstrap.is_some() {
                "update-state.json"
            } else {
                "state.json"
            });
            let mut saved = Saved {
                auto_check: true,
                download_policy: default_download(),
                ..Saved::default()
            };
            if let Some((directory, context)) = &bootstrap {
                let prefs =
                    native_preferences::updates(&config_root).map_err(|_| "UPDATE_STORAGE")?;
                saved.auto_check = prefs.auto_check;
                saved.download_policy = prefs.download_policy;
                if file_exists(&saved_path).map_err(|_| "UPDATE_STORAGE")? {
                    let state = OrdinaryState::load(&saved_path, context)?;
                    saved.sequence = decimal(&state.accepted_sequence).ok_or("UPDATE_STORAGE")?;
                    saved.digest = state.accepted_digest.unwrap_or_default();
                    saved.last_checked = state
                        .last_checked_at
                        .as_deref()
                        .and_then(|s| DateTime::parse_from_rfc3339(s).ok())
                        .map_or(0, |t| t.timestamp());
                    saved.deferred = state.deferred_version.unwrap_or_default();
                    saved.attempted = state.attempted_version;
                }
                let anchor: ReplayAnchor = read_json(&directory.join("replay-anchor.json"))
                    .map_err(|_| "UPDATE_STORAGE")?;
                let sequence = anchor.sequence(context).map_err(|_| "UPDATE_STORAGE")?;
                let digest = anchor.digest.unwrap_or_default();
                if saved.sequence > sequence || saved.sequence == sequence && saved.digest != digest
                {
                    return Err("UPDATE_STORAGE");
                }
                saved.sequence = sequence;
                saved.digest = digest;
            } else if file_exists(&saved_path).map_err(|_| "UPDATE_STORAGE")? {
                saved = read_json(&saved_path).map_err(|_| "UPDATE_STORAGE")?;
            }
            Ok(saved)
        })();
        let error = loaded.as_ref().err().copied();
        let (source, custom_base_url, source_error) = if bootstrap.is_some() {
            match native_preferences::updates(&config_root) {
                Ok(prefs) => match prefs.source.as_str() {
                    "memo" => (DownloadSource::Memo, None, None),
                    "github" => (DownloadSource::Github, None, None),
                    "custom" => (DownloadSource::Custom, prefs.custom_base_url, None),
                    _ => (DownloadSource::Memo, None, Some("UPDATE_SOURCE")),
                },
                Err(_) => (DownloadSource::Memo, None, Some("UPDATE_SOURCE")),
            }
        } else {
            let (source, error) = load_source(&config_root);
            (source, None, error)
        };
        let saved = loaded.unwrap_or_default();
        let pair = |files: [&str; 2]| {
            files
                .into_iter()
                .all(|name| file_exists(&root.join(name)).unwrap_or(false))
        };
        let cached = error.is_none()
            && (pair(["package.bin", "package-receipt.json"])
                || (target == LINUX_DEB && pair(["package-pending.bin", "package-pending.json"])));
        let phase = if error.is_some() {
            "failed"
        } else if cached {
            "pending_verification"
        } else {
            "idle"
        };
        Self {
            root,
            config_root,
            state_root,
            bootstrap,
            target,
            version,
            version_code,
            application_id,
            trust,
            state: Mutex::new(Runtime {
                saved,
                schedule: Schedule::new(),
                cached,
                phase,
                candidate: None,
                downloaded: 0,
                error,
                source,
                source_error,
                downloaded_from: None,
                custom_base_url,
                observed_package_url: None,
                catalog_verified: false,
                catalog_expires_at: 0,
                linux_release_version: None,
                deb_block: Some("checking"),
                source_generation: 0,
                deb_checked: None,
                deb_probe: None,
            }),
            operation: Mutex::new(()),
            canceled: AtomicBool::new(false),
            source_changing: AtomicBool::new(false),
        }
    }
    fn candidate(&self) -> Result<Release> {
        self.state
            .lock()
            .map_err(|_| "UPDATE_STORAGE")?
            .candidate
            .clone()
            .ok_or("UPDATE_UNAVAILABLE")
    }
    fn package_path(&self) -> PathBuf {
        self.root.join("package.bin")
    }
    fn remove_owned_package(&self, explicit: bool) -> Result<()> {
        crate::storage_paths::check_private_directory(&self.root).map_err(|_| "UPDATE_STORAGE")?;
        let receipt = self.root.join("package-receipt.json");
        let present = file_exists(&receipt).map_err(|_| "UPDATE_STORAGE")?;
        // Explicit cache cleanup can also recover from a crash between the
        // two replacements. Automatic cleanup always requires a matching owner.
        if present {
            match read_json::<PackageReceipt>(&receipt) {
                Ok(meta)
                    if meta.application_id == self.application_id && meta.target == self.target => {
                }
                Err(_) if explicit => (),
                _ => return Err("UPDATE_STORAGE"),
            }
        }
        if (present || explicit)
            && file_exists(&self.package_path()).map_err(|_| "UPDATE_STORAGE")?
        {
            fs::remove_file(self.package_path()).map_err(|_| "UPDATE_STORAGE")?;
        }
        if present {
            fs::remove_file(receipt).map_err(|_| "UPDATE_STORAGE")?;
        }
        Ok(())
    }
    fn persist(&self, saved: &Saved) -> Result<()> {
        let Some((_, context)) = &self.bootstrap else {
            return write_json(&self.state_root.join("state.json"), saved)
                .map_err(|_| "UPDATE_STORAGE");
        };
        let path = self.state_root.join("update-state.json");
        let revision = if file_exists(&path).map_err(|_| "UPDATE_STORAGE")? {
            let old = OrdinaryState::load(&path, context)?;
            decimal(&old.revision)
                .and_then(|n| n.checked_add(1))
                .ok_or("UPDATE_STORAGE")?
        } else {
            1
        };
        let next = OrdinaryState {
            document_type: "update_state".into(),
            format_version: 1,
            context_id: context.context_id,
            revision: revision.to_string(),
            accepted_sequence: saved.sequence.to_string(),
            accepted_digest: (saved.sequence > 0).then(|| saved.digest.clone()),
            last_checked_at: (saved.last_checked != 0)
                .then(|| {
                    DateTime::from_timestamp(saved.last_checked, 0)
                        .map(|t| t.to_rfc3339_opts(chrono::SecondsFormat::Millis, true))
                })
                .flatten(),
            deferred_version: (!saved.deferred.is_empty()).then(|| saved.deferred.clone()),
            attempted_version: saved.attempted.clone(),
            installer: None,
        };
        write_json(&path, &next).map_err(|_| "UPDATE_STORAGE")
    }
    fn fail(&self, code: &'static str) {
        if let Ok(mut s) = self.state.lock() {
            s.fail(code);
        }
    }
    fn client(&self) -> Result<reqwest::blocking::Client> {
        self.transport_client(false)
    }
    fn transport_client(&self, mirror: bool) -> Result<reqwest::blocking::Client> {
        update_client(mirror, &self.version)
    }
}

fn update_client(mirror: bool, version: &str) -> Result<reqwest::blocking::Client> {
    let tls = rustls::ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| "UPDATE_NETWORK")?
    .with_root_certificates(rustls::RootCertStore::from_iter(
        webpki_roots::TLS_SERVER_ROOTS.iter().cloned(),
    ))
    .with_no_client_auth();
    reqwest::blocking::Client::builder()
        .use_preconfigured_tls(tls)
        .connect_timeout(Duration::from_secs(10))
        .timeout(Duration::from_secs(600))
        .user_agent(format!("djhx-memo-updater/{version}"))
        .redirect(reqwest::redirect::Policy::custom(move |attempt| {
            if mirror || attempt.previous().len() >= 5 || !allowed_url(attempt.url()) {
                attempt.error("untrusted update redirect")
            } else {
                attempt.follow()
            }
        }))
        .build()
        .map_err(|_| "UPDATE_NETWORK")
}
impl UpdateService {
    fn fetch_catalog(&self) -> Result<Vec<u8>> {
        self.check_cancellation()?;
        if self.trust.catalog_keys.is_empty() {
            return Err("UPDATE_NOT_CONFIGURED");
        }
        let url = reqwest::Url::parse(&self.trust.feed).map_err(|_| "UPDATE_CATALOG")?;
        if !allowed_url(&url) {
            return Err("UPDATE_CATALOG");
        }
        let response = self
            .client()?
            .get(url)
            .timeout(Duration::from_secs(30))
            .send()
            .map_err(|_| "UPDATE_NETWORK")?;
        if !response.status().is_success() {
            return Err("UPDATE_NETWORK");
        }
        let mut bytes = Vec::new();
        let mut response = response.take(MAX_CATALOG_BYTES + 1);
        let mut chunk = [0; 16 * 1024];
        loop {
            self.check_cancellation()?;
            let n = response.read(&mut chunk).map_err(|_| "UPDATE_NETWORK")?;
            if n == 0 {
                break;
            }
            bytes.extend_from_slice(&chunk[..n]);
        }
        self.accept_catalog(&bytes, Utc::now().timestamp())?;
        Ok(bytes)
    }
    fn check_cancellation(&self) -> Result<()> {
        if self.canceled.load(Ordering::Acquire) {
            return Err("UPDATE_CANCELED");
        }
        Ok(())
    }
    fn accept_catalog(&self, bytes: &[u8], now: i64) -> Result<()> {
        let (catalog, digest, sequence) = decode(bytes, &self.trust, now, APPLICATION_ID)?;
        let mut s = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        if s.error == Some("UPDATE_STORAGE") {
            return Err("UPDATE_STORAGE");
        }
        self.check_cancellation()?;
        check_replay(&s.saved, sequence, &digest)?;
        // The legacy browser adapter can discover a version but cannot install it.
        let browser = self.target == "linux-browser-deb";
        let signed_target = if browser {
            "windows-x86_64-nsis"
        } else {
            self.target.as_str()
        };
        let release = catalog.active_release(signed_target).cloned();
        if let Some(r) = &release {
            validate_release(r, signed_target, &self.application_id, &self.trust)?;
            // Reject a wrong platform filename before advertising a candidate,
            // even when the publisher signed an otherwise well-formed URL.
            download_url_for(r, signed_target, DownloadSource::Github, None)?;
            if Version::parse(&r.version).ok() > Version::parse(&self.version).ok()
                && r.android
                    .as_ref()
                    .is_some_and(|a| a.version_code <= self.version_code)
            {
                return Err("UPDATE_INCOMPATIBLE");
            }
        }
        let unavailable = release.is_none();
        let browser_version = if browser || self.target == LINUX_DEB {
            release.as_ref().map(|r| r.version.clone())
        } else {
            None
        };
        let release = release.filter(|r| {
            !browser && Version::parse(&r.version).ok() > Version::parse(&self.version).ok()
        });
        if let Some((directory, context)) = &self.bootstrap {
            ReplayAnchor::advance(
                &directory.join("replay-anchor.json"),
                context,
                sequence,
                &digest,
            )
            .map_err(|_| "UPDATE_STORAGE")?;
        }
        s.saved.sequence = sequence;
        s.saved.digest = digest;
        let mut next = s.saved.clone();
        next.last_checked = now;
        self.persist(&next)?;
        s.saved = next;
        s.invalidate();
        s.catalog_verified = true;
        s.catalog_expires_at = DateTime::parse_from_rfc3339(&catalog.expires_at)
            .map_err(|_| "UPDATE_CATALOG")?
            .timestamp();
        s.linux_release_version = browser_version;
        s.candidate = release;
        s.phase = if s.candidate.is_some() {
            "available"
        } else if unavailable {
            "unavailable"
        } else {
            "up_to_date"
        };
        s.error = None;
        drop(s);
        if self.target == LINUX_DEB && self.candidate().is_err() {
            self.remove_pending()?;
            self.remove_owned_package(false)?;
            self.state.lock().map_err(|_| "UPDATE_STORAGE")?.cached = false;
        }
        self.restore_package()
    }

    fn restore_package(&self) -> Result<()> {
        let Ok(release) = self.candidate() else {
            return Ok(());
        };
        let path = self.root.join("package-receipt.json");
        let previous: Option<PackageReceipt> = read_json(&path).ok();
        if self.target == LINUX_DEB && self.restore_pending(&release, previous.as_ref())? {
            return Ok(());
        }
        let present = file_exists(&self.package_path()).map_err(|_| "UPDATE_STORAGE")?
            || file_exists(&path).map_err(|_| "UPDATE_STORAGE")?;
        if !present
            || previous.as_ref().is_some_and(|old| {
                old.application_id == self.application_id
                    && old.target == self.target
                    && old.version != release.version
            })
        {
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            state.cached = self.cache_pair_present()?;
            state.phase = "available";
            state.downloaded_from = None;
            state.observed_package_url = None;
            return Ok(());
        }
        let result = self.verify_cached_package(&release);
        let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        state.ensure_live()?;
        if state.schedule.task == Some(Action::Check) {
            self.check_cancellation()?;
        }
        state.cached = self.cache_pair_present()?;
        match result {
            Ok(receipt) => {
                state.error = None;
                state.phase = "ready";
                state.downloaded = release.size;
                state.downloaded_from = Some(receipt.source);
                state.observed_package_url = receipt.redirect_url.or(Some(receipt.selected_url));
            }
            Err("UPDATE_STORAGE") => return Err("UPDATE_STORAGE"),
            Err("UPDATE_UNSUPPORTED") if self.target == LINUX_DEB => {
                state.phase = "pending_verification";
                if let Some(receipt) = previous {
                    state.downloaded_from = Some(receipt.source);
                    state.observed_package_url =
                        receipt.redirect_url.or(Some(receipt.selected_url));
                }
                state.downloaded = release.size;
                state.error = None;
            }
            Err(code) => {
                state.phase = "available";
                state.downloaded_from = None;
                state.observed_package_url = None;
                state.downloaded = 0;
                state.error = Some(code);
                state.block_download("verification");
            }
        }
        Ok(())
    }
    fn download_inner(&self) -> Result<()> {
        self.check_cached_catalog()?;
        self.check_cancellation()?;
        let release = self.candidate()?;
        let (source, base) = {
            let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            (state.source, state.custom_base_url.clone())
        };
        let url = download_url_for(&release, &self.target, source, base.as_deref())?;
        let partial = self
            .root
            .join(format!("package-{}.part", uuid::Uuid::new_v4()));
        let result = (|| {
            self.check_cancellation()?;
            let mut response = self
                .transport_client(source != DownloadSource::Github)?
                .get(&url)
                .send()
                .map_err(|_| "UPDATE_NETWORK")?;
            if !response.status().is_success() {
                return Err("UPDATE_NETWORK");
            }
            if response.content_length().is_some_and(|n| n != release.size) {
                return Err("UPDATE_PACKAGE");
            }
            let mut file = private_file(&partial)?;
            copy_verified(
                &mut response,
                &mut file,
                &release,
                &self.canceled,
                |total| {
                    let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
                    state.ensure_live()?;
                    state.downloaded = total;
                    Ok(())
                },
            )?;
            file.sync_all().map_err(|_| "UPDATE_STORAGE")?;
            drop(file);
            let verified = self.verify_platform_asset(&partial, &release);
            let mut observed = response.url().clone();
            // Download redirects may carry signed query parameters.
            observed.set_query(None);
            observed.set_fragment(None);
            let redirected = (observed.as_str() != url).then(|| observed.to_string());
            let receipt = PackageReceipt {
                application_id: self.application_id.clone(),
                target: self.target.clone(),
                version: release.version.clone(),
                sha256: release.sha256.clone(),
                source,
                selected_url: url,
                redirect_url: redirected,
            };
            match verified {
                Err("UPDATE_UNSUPPORTED") if self.target == LINUX_DEB => {
                    self.commit_received(&partial, &release, receipt, true)
                }
                Err(code) => Err(code),
                Ok(()) => self.commit_package(&partial, &release, receipt),
            }
        })();
        let _ = fs::remove_file(partial);
        result
    }

    fn commit_package(
        &self,
        partial: &Path,
        release: &Release,
        receipt: PackageReceipt,
    ) -> Result<()> {
        self.commit_received(partial, release, receipt, false)
    }

    fn commit_received(
        &self,
        partial: &Path,
        release: &Release,
        receipt: PackageReceipt,
        pending: bool,
    ) -> Result<()> {
        // Order both file replacements and the visible receipt against the
        // same cancellation point. Validation and all network waits precede it.
        let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        self.check_cancellation()?;
        state.ensure_live()?;
        if state.schedule.task != Some(Action::Download)
            || state.candidate.as_ref() != Some(release)
            || state.source != receipt.source
            || self.source_changing.load(Ordering::Acquire)
        {
            return Err("UPDATE_CHANGED");
        }
        if !state.schedule.manual
            && (!state.schedule.active
                || !state.saved.auto_check
                || state.transfer_wait().is_some())
        {
            return Err("UPDATE_CANCELED");
        }
        self.publish_received(&mut state, partial, release, receipt, pending)
    }

    fn publish_received(
        &self,
        state: &mut Runtime,
        partial: &Path,
        release: &Release,
        receipt: PackageReceipt,
        pending: bool,
    ) -> Result<()> {
        crate::storage_paths::check_private_directory(&self.root).map_err(|_| "UPDATE_STORAGE")?;
        let (package, path) = if pending {
            self.pending_paths()
        } else {
            (self.package_path(), self.root.join("package-receipt.json"))
        };
        file_exists(&package).map_err(|_| "UPDATE_STORAGE")?;
        if file_exists(&path).map_err(|_| "UPDATE_STORAGE")? {
            let old: PackageReceipt = read_json(&path).map_err(|_| "UPDATE_PACKAGE")?;
            if old.application_id != self.application_id || old.target != self.target {
                return Err("UPDATE_PACKAGE");
            }
        }
        fs::rename(partial, package).map_err(|_| "UPDATE_STORAGE")?;
        state.cached = true;
        write_json(&path, &receipt).map_err(|_| "UPDATE_STORAGE")?;
        state.ensure_live()?;
        state.error = None;
        state.phase = if pending {
            "pending_verification"
        } else {
            "ready"
        };
        state.downloaded = release.size;
        state.downloaded_from = Some(receipt.source);
        state.observed_package_url = receipt.redirect_url.or(Some(receipt.selected_url));
        Ok(())
    }
    fn export_package(&self, target: &Path) -> Result<()> {
        self.export_selected(target, None, |_| Ok(()))
    }

    fn export_selected<G>(
        &self,
        target: &Path,
        stamp: Option<&str>,
        authorize: impl FnOnce(&File) -> Result<G>,
    ) -> Result<G> {
        let _operation = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
        if self.target == "system-managed"
            || !target.is_absolute()
            || self.source_changing.load(Ordering::Acquire)
        {
            return Err("UPDATE_UNSUPPORTED");
        }
        {
            let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            self.check_export(&state, stamp)?;
        }
        let package = self.candidate()?;
        self.check_cached_catalog()?;
        if let Err(code) = self.verify_cached_package(&package) {
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if self.target == LINUX_DEB && code == "UPDATE_UNSUPPORTED" {
                state.phase = "pending_verification";
                state.error = None;
            } else {
                state.cached = self.cache_pair_present()?;
                state.block_download("verification");
                state.fail(code);
            }
            return Err(code);
        }
        if file_exists(target).map_err(|_| "UPDATE_STORAGE")? {
            return Err("UPDATE_STORAGE");
        }
        let parent = target.parent().ok_or("UPDATE_STORAGE")?;
        if self.target == LINUX_DEB
            && parent
                .canonicalize()
                .map_err(|_| "UPDATE_STORAGE")?
                .starts_with(self.root.canonicalize().map_err(|_| "UPDATE_STORAGE")?)
        {
            return Err("UPDATE_STORAGE");
        }
        let mut temp = tempfile::NamedTempFile::new_in(parent).map_err(|_| "UPDATE_STORAGE")?;
        let mut file =
            crate::attachments::open_input(&self.package_path()).map_err(|_| "UPDATE_PACKAGE")?;
        copy_verified(
            &mut file,
            &mut temp,
            &package,
            &AtomicBool::new(false),
            |_| Ok(()),
        )?;
        temp.as_file().sync_all().map_err(|_| "UPDATE_STORAGE")?;
        self.check_cached_catalog()?;
        let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        self.check_export(&state, stamp)?;
        let guard = authorize(temp.as_file())?;
        temp.persist_noclobber(target)
            .map_err(|_| "UPDATE_STORAGE")?;
        #[cfg(unix)]
        File::open(parent)
            .and_then(|folder| folder.sync_all())
            .map_err(|_| "UPDATE_STORAGE")?;
        Ok(guard)
    }

    fn verify_cached_package(&self, release: &Release) -> Result<PackageReceipt> {
        let receipt: PackageReceipt =
            read_json(&self.root.join("package-receipt.json")).map_err(|_| "UPDATE_PACKAGE")?;
        self.verify_receipt(release, &receipt)?;
        if let Err(code) = self.verify_file(release) {
            if self.target == LINUX_DEB && code == "UPDATE_PACKAGE" {
                self.remove_owned_package(false)?;
            }
            return Err(code);
        }
        self.check_cached_catalog()?;
        Ok(receipt)
    }

    fn verify_receipt(&self, release: &Release, receipt: &PackageReceipt) -> Result<()> {
        let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        let expected = download_url_for(
            release,
            &self.target,
            receipt.source,
            state.custom_base_url.as_deref(),
        )?;
        if receipt.application_id != self.application_id
            || receipt.target != self.target
            || receipt.version != release.version
            || receipt.sha256 != release.sha256
            || receipt.selected_url != expected
            || receipt.redirect_url.as_deref().is_some_and(|url| {
                receipt.source != DownloadSource::Github
                    || reqwest::Url::parse(url).map_or(true, |url| {
                        !allowed_url(&url) || url.query().is_some() || url.fragment().is_some()
                    })
            })
        {
            return Err("UPDATE_PACKAGE");
        }
        Ok(())
    }

    fn verify_file(&self, release: &Release) -> Result<()> {
        self.verify_file_at(self.package_path(), release)
    }

    fn verify_file_at(&self, path: PathBuf, release: &Release) -> Result<()> {
        let metadata = fs::symlink_metadata(&path).map_err(|_| "UPDATE_PACKAGE")?;
        if !metadata.is_file()
            || crate::storage_paths::linked(&metadata)
            || metadata.len() != release.size
        {
            return Err("UPDATE_PACKAGE");
        }
        let mut file = crate::attachments::open_input(&path).map_err(|_| "UPDATE_PACKAGE")?;
        copy_verified(
            &mut file,
            &mut std::io::sink(),
            release,
            &AtomicBool::new(false),
            |_| Ok(()),
        )
        .map_err(|_| "UPDATE_PACKAGE")?;
        self.verify_platform_asset(&path, release)
    }
    fn verify_platform_asset(&self, path: &Path, release: &Release) -> Result<()> {
        if self.target == LINUX_DEB {
            self.check_cached_catalog()?;
            // Installed package ownership and hold status apply only to installation.
        }
        verify_package_signature(path, release, &self.target, &self.trust)
    }
    fn check_cached_catalog(&self) -> Result<()> {
        self.state
            .lock()
            .map_err(|_| "UPDATE_STORAGE")?
            .ensure_live()
    }
}

#[cfg(test)]
fn download_url(release: &Release, target: &str, source: DownloadSource) -> Result<String> {
    download_url_for(release, target, source, None)
}

fn download_url_for(
    release: &Release,
    target: &str,
    source: DownloadSource,
    custom_base_url: Option<&str>,
) -> Result<String> {
    let suffix = match target {
        "windows-x86_64-nsis" => "windows-x64-setup.exe",
        "android-universal-apk" => "android.apk",
        LINUX_DEB => "linux-amd64.deb",
        _ => return Err("UPDATE_UNSUPPORTED"),
    };
    let filename = format!("djhx-memo-{}-{suffix}", release.version);
    let tag = format!("v{}", release.version);
    if release.tag != tag
        || release.url
            != format!("https://github.com/Koril33/djhx-memo/releases/download/{tag}/{filename}")
    {
        return Err("UPDATE_CATALOG");
    }
    Ok(match source {
        DownloadSource::Github => release.url.clone(),
        DownloadSource::Memo => {
            format!("https://memo.djhx.site/downloads/releases/{tag}/{filename}")
        }
        DownloadSource::Custom => {
            format_mirror(custom_base_url.ok_or("UPDATE_SOURCE")?, &tag, &filename)?
        }
    })
}

fn format_mirror(base: &str, tag: &str, filename: &str) -> Result<String> {
    if !native_preferences::valid_mirror(base) {
        return Err("UPDATE_SOURCE");
    }
    let mut url = reqwest::Url::parse(base).map_err(|_| "UPDATE_SOURCE")?;
    url.path_segments_mut()
        .map_err(|_| "UPDATE_SOURCE")?
        .pop_if_empty()
        .push(tag)
        .push(filename);
    Ok(url.into())
}

fn verify_package_signature(
    path: &Path,
    release: &Release,
    target: &str,
    trust: &Trust,
) -> Result<()> {
    if target == LINUX_DEB {
        return linux_deb::package_identity(path, &release.version);
    }
    if !matches!(target, "windows-x86_64-nsis" | cli::WINDOWS | cli::LINUX) {
        return Ok(());
    }
    let key = release
        .package_key_id
        .as_ref()
        .and_then(|k| trust.package_keys.get(k))
        .ok_or("UPDATE_SIGNATURE")?;
    let signature = release.signature.as_ref().ok_or("UPDATE_SIGNATURE")?;
    let decoded = BASE64_STANDARD
        .decode(signature.trim())
        .map_err(|_| "UPDATE_SIGNATURE")?;
    let text = std::str::from_utf8(&decoded).map_err(|_| "UPDATE_SIGNATURE")?;
    let sig = Signature::decode(text).map_err(|_| "UPDATE_SIGNATURE")?;
    // Tauri's version binding is checked again by restore_update/install.
    if target == "windows-x86_64-nsis"
        && !sig
            .trusted_comment()
            .split('\t')
            .any(|part| part == format!("version:{}", release.version))
    {
        return Err("UPDATE_SIGNATURE");
    }
    let bytes = fs::read(path).map_err(|_| "UPDATE_STORAGE")?;
    public_key(key)?
        .verify(&bytes, &sig, false)
        .map_err(|_| "UPDATE_SIGNATURE")
}

fn check_replay(saved: &Saved, sequence: u64, digest: &str) -> Result<()> {
    if sequence < saved.sequence
        || sequence == saved.sequence && !saved.digest.is_empty() && saved.digest != digest
    {
        Err("UPDATE_REPLAY")
    } else {
        Ok(())
    }
}
fn copy_verified(
    reader: &mut impl Read,
    writer: &mut impl Write,
    release: &Release,
    canceled: &AtomicBool,
    progress: impl Fn(u64) -> Result<()>,
) -> Result<()> {
    let mut buffer = [0u8; 65536];
    let mut total = 0;
    let mut hash = Sha256::new();
    loop {
        if canceled.load(Ordering::Acquire) {
            return Err("UPDATE_CANCELED");
        }
        let n = reader.read(&mut buffer).map_err(|_| "UPDATE_NETWORK")?;
        if n == 0 {
            break;
        }
        total += n as u64;
        if total > release.size || total > MAX_PACKAGE {
            return Err("UPDATE_PACKAGE");
        }
        writer
            .write_all(&buffer[..n])
            .map_err(|_| "UPDATE_STORAGE")?;
        hash.update(&buffer[..n]);
        progress(total)?;
    }
    if total != release.size || format!("{:x}", hash.finalize()) != release.sha256 {
        return Err("UPDATE_PACKAGE");
    }
    Ok(())
}

fn public_key(encoded: &str) -> Result<PublicKey> {
    let bytes = BASE64_STANDARD
        .decode(encoded.trim())
        .map_err(|_| "UPDATE_SIGNATURE")?;
    PublicKey::decode(std::str::from_utf8(&bytes).map_err(|_| "UPDATE_SIGNATURE")?)
        .map_err(|_| "UPDATE_SIGNATURE")
}
fn decode(
    bytes: &[u8],
    trust: &Trust,
    now: i64,
    application_id: &str,
) -> Result<(Catalog, String, u64)> {
    if bytes.len() as u64 > MAX_CATALOG_BYTES {
        return Err("UPDATE_CATALOG");
    }
    let env: Envelope = serde_json::from_slice(bytes).map_err(|_| "UPDATE_CATALOG")?;
    if env.envelope_version != 1 {
        return Err("UPDATE_CATALOG");
    }
    let key = trust
        .catalog_keys
        .get(&env.key_id)
        .ok_or("UPDATE_SIGNATURE")?;
    let payload = BASE64_STANDARD
        .decode(&env.payload_base64)
        .map_err(|_| "UPDATE_CATALOG")?;
    let signature = Signature::decode(&env.signature).map_err(|_| "UPDATE_SIGNATURE")?;
    public_key(key)?
        .verify(&payload, &signature, false)
        .map_err(|_| "UPDATE_SIGNATURE")?;
    let catalog: Catalog = serde_json::from_slice(&payload).map_err(|_| "UPDATE_CATALOG")?;
    let sequence = catalog
        .sequence
        .parse::<u64>()
        .map_err(|_| "UPDATE_CATALOG")?;
    if catalog.schema_version != 1
        || catalog.application_id != application_id
        || catalog.channel != "stable"
        || sequence == 0
        || sequence.to_string() != catalog.sequence
    {
        return Err("UPDATE_CATALOG");
    }
    let issued = DateTime::parse_from_rfc3339(&catalog.issued_at)
        .map_err(|_| "UPDATE_CATALOG")?
        .timestamp();
    let expires = DateTime::parse_from_rfc3339(&catalog.expires_at)
        .map_err(|_| "UPDATE_CATALOG")?
        .timestamp();
    if issued > now + 300 || expires <= now || expires <= issued || expires - issued > 90 * 86400 {
        return Err("UPDATE_EXPIRED");
    }
    Ok((catalog, format!("{:x}", Sha256::digest(&payload)), sequence))
}
fn validate_release(r: &Release, target: &str, application_id: &str, trust: &Trust) -> Result<()> {
    let version = Version::parse(&r.version).map_err(|_| "UPDATE_CATALOG")?;
    let url = reqwest::Url::parse(&r.url).map_err(|_| "UPDATE_CATALOG")?;
    if !version.pre.is_empty()
        || !version.build.is_empty()
        || r.tag != format!("v{}", r.version)
        || r.commit.len() != 40
        || !r.commit.bytes().all(|b| b.is_ascii_hexdigit())
        || r.notes.len() > 32768
        || r.size == 0
        || r.size > MAX_PACKAGE
        || r.sha256.len() != 64
        || !r.sha256.bytes().all(|b| b.is_ascii_hexdigit())
        || !allowed_url(&url)
        || url.host_str() != Some("github.com")
        || !url
            .path()
            .starts_with(&format!("/Koril33/djhx-memo/releases/download/{}/", r.tag))
        || url.path_segments().is_none_or(|p| p.count() != 6)
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err("UPDATE_CATALOG");
    }
    // First implementation deliberately refuses cross-protocol/schema upgrades.
    if r.protocols != [2] || r.schema_min != 3 || r.schema_max != 3 || r.min_updater != 1 {
        return Err("UPDATE_INCOMPATIBLE");
    }
    match target {
        LINUX_DEB => {
            if application_id != APPLICATION_ID
                || r.android.is_some()
                || r.signature.is_some()
                || r.package_key_id.is_some()
                || r.sha256.bytes().any(|b| b.is_ascii_uppercase())
            {
                return Err("UPDATE_CATALOG");
            }
            download_url_for(r, target, DownloadSource::Github, None)?;
        }
        cli::WINDOWS | cli::LINUX if application_id == cli::APP => {
            let file = cli::asset_name(target, &r.version);
            if r.android.is_some()
                || url.path_segments().and_then(|mut p| p.next_back()) != Some(file.as_str())
                || r.signature.is_none()
                || !r
                    .package_key_id
                    .as_ref()
                    .is_some_and(|k| trust.package_keys.contains_key(k))
            {
                return Err("UPDATE_INCOMPATIBLE");
            }
        }
        "windows-x86_64-nsis" if r.android.is_none() && url.path().ends_with(".exe") => {
            if r.signature.is_none()
                || !r
                    .package_key_id
                    .as_ref()
                    .is_some_and(|k| trust.package_keys.contains_key(k))
            {
                return Err("UPDATE_SIGNATURE");
            }
        }
        "android-universal-apk" if url.path().ends_with(".apk") => {
            let a = r.android.as_ref().ok_or("UPDATE_CATALOG")?;
            if a.application_id != application_id
                || a.version_code == 0
                || a.min_sdk < 29
                || a.certificate_sha256.len() != 64
                || !a.certificate_sha256.bytes().all(|b| b.is_ascii_hexdigit())
                || !a.abis.contains(&"arm64-v8a".into())
                || !a.abis.contains(&"x86_64".into())
            {
                return Err("UPDATE_INCOMPATIBLE");
            }
        }
        _ => return Err("UPDATE_UNSUPPORTED"),
    }
    Ok(())
}
fn allowed_url(url: &reqwest::Url) -> bool {
    url.scheme() == "https"
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && matches!(
            url.host_str(),
            Some(
                "memo.djhx.site"
                    | "github.com"
                    | "release-assets.githubusercontent.com"
                    | "objects.githubusercontent.com"
            )
        )
}
fn private_file(path: &Path) -> Result<File> {
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    options.open(path).map_err(|_| "UPDATE_STORAGE")
}

fn clean_staging(root: &Path) -> Result<()> {
    for entry in fs::read_dir(root).map_err(|_| "UPDATE_STORAGE")? {
        let entry = entry.map_err(|_| "UPDATE_STORAGE")?;
        if !entry.file_type().map_err(|_| "UPDATE_STORAGE")?.is_file() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let id = name
            .strip_prefix("package-")
            .and_then(|n| n.strip_suffix(".part"))
            .or_else(|| {
                name.strip_prefix("state-")
                    .and_then(|n| n.strip_suffix(".tmp"))
            });
        if id.is_some_and(|id| uuid::Uuid::parse_str(id).is_ok()) {
            fs::remove_file(entry.path()).map_err(|_| "UPDATE_STORAGE")?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
