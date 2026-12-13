use djhx_memo_core::UpdateService;
use serde_json::Value;
#[cfg(windows)]
use serde_json::json;
use std::sync::Mutex;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use std::time::Duration;
use tauri::{Emitter, Manager, State};
use uuid::Uuid;
#[cfg(target_os = "linux")]
mod export;
pub(crate) mod handoff;
mod network;

#[cfg(target_os = "linux")]
pub(crate) mod linux;

pub(crate) fn target(id: &str) -> &'static str {
    if cfg!(all(windows, target_arch = "x86_64")) && id == djhx_memo_core::APPLICATION_ID {
        return "windows-x86_64-nsis";
    }
    #[cfg(target_os = "linux")]
    {
        linux::target(id)
    }
    #[cfg(not(target_os = "linux"))]
    {
        "system-managed"
    }
}

pub(crate) struct Updates {
    pub service: Arc<UpdateService>,
    pub installing: AtomicBool,
    pub operation: OperationGate,
    intent: Mutex<Option<handoff::Intent>>,
    navigation: Mutex<Option<(String, String)>>,
    revision: Mutex<u64>,
    #[cfg(target_os = "linux")]
    probing: AtomicBool,
    #[cfg(target_os = "linux")]
    export: Mutex<export::Export>,
}

const UPDATE_OPERATION: usize = 1;
const RELOCATION: usize = 2;
const RESTART_REQUIRED: usize = 4;
// Multiples of this value count callers that can coexist with an update transfer.
const INSTALL: usize = 8;
const ROOT_ACCESS: usize = 16;

#[derive(Default)]
pub(crate) struct OperationGate(AtomicUsize);
pub(crate) struct OperationGuard<'a> {
    state: &'a AtomicUsize,
    lease: usize,
}
impl OperationGate {
    pub fn enter(&self) -> Option<OperationGuard<'_>> {
        self.acquire(
            UPDATE_OPERATION,
            UPDATE_OPERATION | RELOCATION | RESTART_REQUIRED | INSTALL,
        )
    }

    /// Protects a preference or cache operation without blocking source changes
    /// that must cancel and wait for an ongoing update transfer.
    pub(crate) fn use_roots(&self) -> Option<OperationGuard<'_>> {
        self.acquire(ROOT_ACCESS, RELOCATION | RESTART_REQUIRED | INSTALL)
    }

    // The lease spans two IPC calls while the webview commits its current editor.
    fn reserve_install(&self) -> bool {
        self.0
            .compare_exchange(0, INSTALL, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
    }
    fn release_install(&self) {
        let prior = self
            .0
            .compare_exchange(INSTALL, 0, Ordering::AcqRel, Ordering::Acquire);
        debug_assert!(prior.is_ok());
    }

    pub(crate) fn begin_relocation(&self) -> Option<OperationGuard<'_>> {
        self.acquire(RELOCATION, usize::MAX)
    }

    fn acquire(&self, lease: usize, blocked: usize) -> Option<OperationGuard<'_>> {
        self.0
            .try_update(Ordering::AcqRel, Ordering::Acquire, |state| {
                if state & blocked != 0 {
                    None
                } else {
                    state.checked_add(lease)
                }
            })
            .ok()
            .map(|_| OperationGuard {
                state: &self.0,
                lease,
            })
    }

    fn is_busy(&self) -> bool {
        self.0.load(Ordering::Acquire) != 0
    }
}
impl OperationGuard<'_> {
    /// A committed or uncertain relocation leaves this process attached to stale roots.
    pub(crate) fn require_restart(&self) {
        debug_assert_eq!(self.lease, RELOCATION);
        self.state.fetch_or(RESTART_REQUIRED, Ordering::Release);
    }
}
impl Drop for OperationGuard<'_> {
    fn drop(&mut self) {
        if self.lease == RELOCATION && std::thread::panicking() {
            self.require_restart();
        }
        self.state.fetch_sub(self.lease, Ordering::Release);
    }
}
impl Updates {
    pub(crate) fn new(service: Arc<UpdateService>, navigation: Option<(String, String)>) -> Self {
        Self {
            service,
            operation: OperationGate::default(),
            installing: AtomicBool::new(false),
            intent: Mutex::default(),
            navigation: Mutex::new(navigation),
            revision: Mutex::default(),
            #[cfg(target_os = "linux")]
            probing: AtomicBool::new(false),
            #[cfg(target_os = "linux")]
            export: Mutex::default(),
        }
    }
    fn status(&self, reply: Option<&str>) -> Value {
        // The gate can change without a new core revision. Sequence both under
        // one read lock, and never reuse an old command response as live state.
        let mut sequence = self.revision.lock().unwrap_or_else(|e| e.into_inner());
        let mut v: Value = serde_json::from_str(&self.service.snapshot())
            .unwrap_or_else(|_| serde_json::json!({"phase":"failed","error":"UPDATE_STORAGE"}));
        *sequence += 1;
        v["revision"] = (*sequence).into();
        v["service_id"] = v["instance_id"].clone();
        v["operation_pending"] =
            (self.operation.is_busy() || self.installing.load(Ordering::Acquire)).into();
        if v["operation_pending"] == true {
            v["can_install"] = false.into();
            v["can_export"] = false.into();
            v["can_download"] = false.into();
        }
        #[cfg(target_os = "linux")]
        {
            let valid = self
                .export
                .lock()
                .is_ok_and(|mut grant| grant.available(v["export_stamp"].as_str()));
            v["can_reveal_export"] = (valid && v["can_export"] == true).into();
            if let Some(fields) = v.as_object_mut() {
                fields.remove("export_stamp");
            }
        }
        if let Some(reply) = reply {
            if reply.starts_with("UPDATE_") {
                v["error"] = reply.into();
                v["outcome"] = "failed".into();
            } else if let Ok(result) = serde_json::from_str::<Value>(reply) {
                for field in ["error", "source_error", "outcome"] {
                    if !result[field].is_null() {
                        v[field] = result[field].clone();
                    }
                }
                if result["outcome"] == "busy" {
                    v["error"] = "UPDATE_BUSY".into();
                }
            }
        }
        v
    }
    pub fn snapshot(&self) -> String {
        self.status(None).to_string()
    }

    #[cfg(target_os = "linux")]
    fn probe_installer(&self) {
        if self.probing.swap(true, Ordering::AcqRel) {
            return;
        }
        if let Some(key) = self.service.begin_linux_probe() {
            let result = linux::installation_limit();
            if !self.installing.load(Ordering::Acquire) {
                self.service.finish_linux_probe(&key, result);
            }
        }
        self.probing.store(false, Ordering::Release);
    }

    /// One process scheduler, independent of settings and webview lifetime.
    pub(crate) fn start(self: &Arc<Self>, app: tauri::AppHandle, supported: bool) {
        let updates = self.clone();
        std::thread::spawn(move || {
            let mut last = Value::Null;
            let mut next_probe = 0;
            let mut network = "unknown";
            let mut transfer_requested = None;
            let mut sampled_at = None;
            let mut worker: Option<std::thread::JoinHandle<()>> = None;
            let mut probe: Option<(u64, std::thread::JoinHandle<&'static str>)> = None;
            loop {
                if !app
                    .state::<super::Backend>()
                    .frontend_ready
                    .load(Ordering::Acquire)
                {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                }
                updates.expire_intent(&app);
                let now = network::elapsed_ms();
                if worker.as_ref().is_some_and(|w| w.is_finished()) {
                    let _ = worker.take().unwrap().join();
                    next_probe = 0;
                }
                if supported && !updates.installing.load(Ordering::Acquire) {
                    if probe.as_ref().is_some_and(|(_, job)| job.is_finished()) {
                        let (start, job) = probe.take().unwrap();
                        sampled_at = Some(start);
                        network = if now.saturating_sub(start) <= 2500 {
                            job.join().unwrap_or("unknown")
                        } else {
                            "unknown"
                        };
                        next_probe = now + if worker.is_some() { 1000 } else { 10000 };
                    }
                    if probe.is_none() && now >= next_probe {
                        probe = Some((now, std::thread::spawn(network::probe)));
                    }
                    if probe
                        .as_ref()
                        .is_some_and(|(t, _)| now.saturating_sub(*t) > 2500)
                    {
                        network = "unknown";
                    }
                    updates
                        .service
                        .observe_environment(true, network.into(), now);
                }
                let snapshot = updates.status(None);
                #[cfg(target_os = "linux")]
                if supported
                    && !updates.installing.load(Ordering::Acquire)
                    && snapshot["target"] == "linux-x86_64-deb"
                    && snapshot["install_method"] == "checking"
                    && !updates.probing.load(Ordering::Acquire)
                {
                    let next = updates.clone();
                    std::thread::spawn(move || next.probe_installer());
                }
                // A previous probe can complete in the same tick as a catalog
                // read. Require a sample begun *after* a transfer becomes eligible.
                let wants_download = snapshot["automatic_action"] == "download"
                    && snapshot["operation_pending"] != true;
                if !wants_download {
                    transfer_requested = None;
                } else if transfer_requested.is_none() {
                    transfer_requested = Some(now);
                    next_probe = 0;
                }
                let fresh = transfer_requested.is_none_or(|request| {
                    sampled_at.is_some_and(|t| t >= request && now.saturating_sub(t) <= 2500)
                });
                if wants_download && !fresh {
                    next_probe = 0;
                }
                if supported
                    && worker.is_none()
                    && snapshot["automatic_action"].is_string()
                    && snapshot["operation_pending"] != true
                    && (fresh
                        || (network == "unknown"
                            && snapshot["download_policy"] == "any"
                            && probe
                                .as_ref()
                                .is_some_and(|(t, _)| now.saturating_sub(*t) > 2500)))
                {
                    transfer_requested = None;
                    next_probe = 0;
                    let target = updates.clone();
                    worker = Some(std::thread::spawn(move || {
                        if let Some(_guard) = target.operation.enter() {
                            target.service.automatic_step();
                        }
                    }));
                }
                let mut visible = snapshot.clone();
                if let Some(fields) = visible.as_object_mut() {
                    for key in ["revision", "next_check_ms"] {
                        fields.remove(key);
                    }
                }
                if visible != last
                    && app
                        .emit_to("main", "memo-update", snapshot.to_string())
                        .is_ok()
                {
                    last = visible;
                }
                std::thread::sleep(Duration::from_millis(
                    if worker.is_some() || probe.is_some() || snapshot["operation_pending"] == true
                    {
                        200
                    } else {
                        750
                    },
                ));
            }
        });
    }
}

#[tauri::command]
pub(crate) async fn export_verified_update(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    page_id: Option<Uuid>,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    let state = state.inner().clone();
    if state.installing.load(Ordering::Acquire) {
        return Err("UPDATE_BUSY".into());
    }
    let lease = state.operation.enter().ok_or("UPDATE_BUSY")?;
    #[cfg(target_os = "linux")]
    let (page, stamp, filename, extension) = {
        let page = page_id.ok_or("UPDATE_UNSUPPORTED")?;
        let snapshot: Value =
            serde_json::from_str(&state.service.snapshot()).map_err(|_| "UPDATE_STORAGE")?;
        if snapshot["can_export"] != true {
            return Err("UPDATE_UNAVAILABLE".into());
        }
        let version = snapshot["candidate"]["version"]
            .as_str()
            .ok_or("UPDATE_UNAVAILABLE")?;
        let stamp = snapshot["export_stamp"]
            .as_str()
            .ok_or("UPDATE_UNAVAILABLE")?
            .to_owned();
        state.select_export(page, &stamp)?;
        (
            page,
            stamp,
            format!("djhx-memo-{version}-linux-amd64.deb"),
            "deb",
        )
    };
    #[cfg(not(target_os = "linux"))]
    let (filename, extension) = {
        let _ = page_id;
        ("djhx-memo-update.exe".to_owned(), "exe")
    };
    let worker = state.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let Some(path) = super::choose_export_path(window.app_handle(), &filename, extension)
            .map_err(|_| "UPDATE_STORAGE".to_string())?
        else {
            return Ok(false);
        };
        #[cfg(target_os = "linux")]
        {
            worker.save_deb(page, &stamp, &path)
        }
        #[cfg(not(target_os = "linux"))]
        {
            let outcome = worker.service.save_verified_package(
                path.into_os_string()
                    .into_string()
                    .map_err(|_| "UPDATE_STORAGE".to_string())?,
            );
            if outcome == "OK" {
                Ok(true)
            } else {
                Err(outcome)
            }
        }
    })
    .await
    .map_err(|_| "UPDATE_STORAGE".to_string())?;
    drop(lease);
    result
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Explicit Tauri IPC arguments, never a caller-supplied path.
pub(crate) async fn update_invoke(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    action: String,
    auto_check: Option<bool>,
    download_policy: Option<String>,
    download_source: Option<String>,
    custom_base_url: Option<String>,
    page_id: Option<Uuid>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    #[cfg(not(target_os = "linux"))]
    let _ = page_id;
    #[cfg(target_os = "linux")]
    if action == "release_export" {
        state.release_export(Some(page_id.ok_or("UPDATE_UNSUPPORTED")?));
        return Ok(state.snapshot());
    }
    if state.installing.load(Ordering::Acquire) && action != "snapshot" {
        return Err("UPDATE_BUSY".into());
    }
    let state = state.inner().clone();
    #[cfg(target_os = "linux")]
    if action == "reveal_export" {
        state.reveal_export(window.app_handle(), page_id.ok_or("UPDATE_UNSUPPORTED")?)?;
        return Ok(state.snapshot());
    }
    if action == "download_page" || action == "release_page" {
        let url = if action == "download_page" {
            state.service.manual_download_url()
        } else {
            "https://github.com/Koril33/djhx-memo/releases/latest".into()
        };
        if url.is_empty() {
            return Err("UPDATE_SOURCE".into());
        }
        super::open_external(window.app_handle().clone(), url)
            .map_err(|_| "UPDATE_BROWSER".to_string())?;
        return Ok(state.snapshot());
    }
    tauri::async_runtime::spawn_blocking(move || {
        if action == "snapshot" {
            return state.snapshot();
        }
        if action == "cancel" {
            state.service.cancel();
            return state.snapshot();
        }
        #[cfg(target_os = "linux")]
        if action == "recheck_install" && state.status(None)["target"] == "linux-x86_64-deb" {
            if state.installing.load(Ordering::Acquire) {
                return state.status(Some("UPDATE_BUSY")).to_string();
            }
            state.probe_installer();
            if state.status(None)["wait_reason"] != "package_identity" {
                return state.snapshot();
            }
        }
        let access = match action.as_str() {
            "source" | "preferences" | "check" => state.operation.use_roots(),
            _ => state.operation.enter(),
        };
        let Some(access) = access else {
            return state.status(Some("UPDATE_BUSY")).to_string();
        };
        let service = &state.service;
        let result = match action.as_str() {
            #[cfg(target_os = "linux")]
            "recheck_install" => service.recheck_deb(),
            "clear_cache" => service.clear_package_cache(),
            "source" => {
                if let Some(base) = custom_base_url {
                    service.set_custom_download_base(base)
                } else {
                    service.set_download_source(download_source.unwrap_or_default())
                }
            }
            "check" => service.check(true),
            "download" => service.download(true, false),
            "defer" => service.defer(),
            "preferences" => match (auto_check, download_policy) {
                (Some(enabled), Some(policy)) => service.preferences(enabled, policy),
                _ => "UPDATE_POLICY".into(),
            },
            _ => "UPDATE_UNSUPPORTED".into(),
        };
        drop(access);
        state.status(Some(&result)).to_string()
    })
    .await
    .map_err(|_| "UPDATE_STORAGE".into())
}

#[cfg(windows)]
fn install(app: &tauri::AppHandle, prepared: &Value, attempt: Uuid) -> Result<(), String> {
    use tauri_plugin_updater::UpdaterExt;
    let r = &prepared["release"];
    check_installer_version(
        prepared["path"].as_str().ok_or("UPDATE_PACKAGE")?,
        r["version"].as_str().ok_or("UPDATE_PACKAGE")?,
    )?;
    let updater = app
        .updater_builder()
        .pubkey(
            prepared["package_public_key"]
                .as_str()
                .ok_or("UPDATE_SIGNATURE")?,
        )
        // Tauri otherwise forwards arbitrary original arguments, including
        // a previous restart. Supply only our new token to the passive NSIS hook.
        .restart_after_install(false)
        .clear_installer_args()
        .installer_args([
            "/R".to_owned(),
            "/ARGS".to_owned(),
            format!("--memo-update={attempt}"),
        ])
        .build()
        .map_err(|_| "UPDATE_INSTALL")?;
    let update = updater
        .restore_update(json!({"version":r["version"],"notes":r["notes"],
        "url":r["url"],"signature":r["signature"]}))
        .map_err(|_| "UPDATE_SIGNATURE")?
        .ok_or("UPDATE_CHANGED")?;
    let bytes = std::fs::read(prepared["path"].as_str().ok_or("UPDATE_PACKAGE")?)
        .map_err(|_| "UPDATE_PACKAGE")?;
    handoff::check_prepared(&app.state::<Arc<Updates>>().service, prepared)?;
    update.install(&bytes).map_err(|_| "UPDATE_INSTALL".into())
}

#[cfg(windows)]
fn check_installer_version(path: &str, expected: &str) -> Result<(), String> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "version")]
    unsafe extern "system" {
        fn GetFileVersionInfoSizeW(path: *const u16, handle: *mut u32) -> u32;
        fn GetFileVersionInfoW(
            path: *const u16,
            handle: u32,
            length: u32,
            data: *mut std::ffi::c_void,
        ) -> i32;
        fn VerQueryValueW(
            data: *const std::ffi::c_void,
            sub: *const u16,
            result: *mut *mut std::ffi::c_void,
            length: *mut u32,
        ) -> i32;
    }
    let path: Vec<u16> = std::ffi::OsStr::new(path)
        .encode_wide()
        .chain(Some(0))
        .collect();
    let mut ignored = 0;
    // Windows parses the PE resource; neither this call nor the updater executes it before verification.
    let size = unsafe { GetFileVersionInfoSizeW(path.as_ptr(), &mut ignored) };
    if !(52..=1_048_576).contains(&size) {
        return Err("UPDATE_PACKAGE".into());
    }
    let mut data = vec![0u8; size as usize];
    let mut info = std::ptr::null_mut();
    let mut length = 0;
    let root = [b'\\' as u16, 0];
    let ok = unsafe {
        GetFileVersionInfoW(path.as_ptr(), 0, size, data.as_mut_ptr().cast()) != 0
            && VerQueryValueW(data.as_ptr().cast(), root.as_ptr(), &mut info, &mut length) != 0
    };
    if !ok || info.is_null() || length < 52 {
        return Err("UPDATE_PACKAGE".into());
    }
    // VS_FIXEDFILEINFO starts with signature, structure version, file-version MS and LS.
    let words: [u32; 4] = unsafe { std::ptr::read_unaligned(info.cast()) };
    let actual = format!(
        "{}.{}.{}",
        words[2] >> 16,
        words[2] & 0xffff,
        words[3] >> 16
    );
    if words[0] != 0xFEEF04BD || words[3] & 0xffff != 0 || actual != expected {
        return Err("UPDATE_PACKAGE".into());
    }
    Ok(())
}
#[cfg(target_os = "linux")]
use linux::install;
#[cfg(not(any(windows, target_os = "linux")))]
fn install(_: &tauri::AppHandle, _: &Value, _: Uuid) -> Result<(), String> {
    Err("UPDATE_UNSUPPORTED".into())
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;
    use tauri_plugin_updater::UpdaterExt;

    #[test]
    #[ignore = "requires DJHX_TEST_INSTALLER pointing to an actually signed NSIS build"]
    fn signed_nsis_matches_native_version_and_tauri_restore_verification() {
        let path = std::env::var("DJHX_TEST_INSTALLER").unwrap();
        check_installer_version(&path, env!("CARGO_PKG_VERSION")).unwrap();
        assert!(check_installer_version(&path, "9.9.9").is_err());
        let trust: Value =
            serde_json::from_str(include_str!("../../../config/update-trust.json")).unwrap();
        let key = trust["package_keys"]
            .as_object()
            .unwrap()
            .values()
            .next()
            .unwrap()
            .as_str()
            .unwrap();
        let mut context = tauri::test::mock_context(tauri::test::noop_assets());
        context.config_mut().plugins.0.insert(
            "updater".into(),
            json!({"pubkey":key,"requireSignedVersion":true,"endpoints":["https://memo.djhx.site/updates/stable/current.json"]}),
        );
        let app = tauri::test::mock_builder()
            .plugin(tauri_plugin_updater::Builder::new().pubkey(key).build())
            .build(context)
            .unwrap();
        let updater = app.updater_builder().pubkey(key).build().unwrap();
        let signature = std::fs::read_to_string(format!("{path}.sig")).unwrap();
        let update = updater.restore_update(json!({"version":env!("CARGO_PKG_VERSION"),
            "url":"https://github.com/Koril33/djhx-memo/releases/download/v0.1.5/test.exe","signature":signature})).unwrap().unwrap();
        let bytes = std::fs::read(path).unwrap();
        update.verify(&bytes).unwrap();
        assert!(update.verify(b"corrupted installer").is_err());
        let wrong_version = updater
            .restore_update(
                json!({"version":"9.9.9", "url":update.download_url, "signature":update.signature}),
            )
            .unwrap()
            .unwrap();
        assert!(wrong_version.verify(&bytes).is_err());
    }
}

#[cfg(test)]
mod operation_tests {
    use super::*;

    #[test]
    fn snapshots_expose_background_work_independently_of_phase() {
        let root = tempfile::tempdir().unwrap();
        let child = |name: &str| root.path().join(name).to_str().unwrap().to_owned();
        let paths = djhx_memo_core::StoragePaths {
            data: child("data"),
            config: child("config"),
            state: child("state"),
            cache: child("cache"),
        };
        let id = djhx_memo_core::APPLICATION_ID.to_owned();
        djhx_memo_core::prepare_storage(paths.clone(), id.clone()).unwrap();
        let updates = Updates::new(
            UpdateService::new(paths, "windows-x86_64-nsis".into(), "0.1.8".into(), 0, id),
            None,
        );
        let guard = updates.operation.enter().unwrap();
        let read = || serde_json::from_str::<Value>(&updates.snapshot()).unwrap();
        assert_eq!(read()["operation_pending"], true);
        assert_eq!(read()["phase"], "idle");
        drop(guard);
        assert_eq!(read()["operation_pending"], false);
        updates.installing.store(true, Ordering::Release);
        assert_eq!(read()["operation_pending"], true);
    }

    #[test]
    fn background_task_blocks_manual_operation_until_its_receipt() {
        let gate = Arc::new(OperationGate::default());
        let background = gate.clone();
        let (started, receiving) = std::sync::mpsc::channel();
        let (finish, finished) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            let _guard = background.enter().unwrap();
            started.send(()).unwrap();
            finished.recv().unwrap();
        });
        receiving.recv().unwrap();
        assert!(gate.is_busy());
        assert!(
            gate.enter().is_none(),
            "manual commands cannot overtake a scheduler task"
        );
        finish.send(()).unwrap();
        worker.join().unwrap();
        assert!(!gate.is_busy());
        assert!(gate.enter().is_some());
    }

    #[test]
    fn source_changes_can_cancel_transfers_but_keep_relocation_out() {
        let gate = OperationGate::default();
        let transfer = gate.enter().unwrap();
        let source_change = gate
            .use_roots()
            .expect("source changes can cancel a transfer");
        let presentation = gate.use_roots().unwrap();
        assert!(gate.begin_relocation().is_none());
        drop(transfer);
        assert!(gate.begin_relocation().is_none());
        drop(source_change);
        assert!(gate.begin_relocation().is_none());
        drop(presentation);
        assert!(gate.begin_relocation().is_some());
    }

    #[test]
    fn relocation_blocks_writes_until_cancel_or_process_restart() {
        let gate = OperationGate::default();
        let relocation = gate.begin_relocation().unwrap();
        assert!(gate.use_roots().is_none());
        assert!(gate.enter().is_none());
        drop(relocation);
        assert!(gate.use_roots().is_some());
        let relocation = gate.begin_relocation().unwrap();
        relocation.require_restart();
        drop(relocation);
        assert!(gate.use_roots().is_none());
        assert!(gate.enter().is_none());
        assert!(gate.begin_relocation().is_none());
    }

    #[test]
    fn error_return_releases_the_shared_gate() {
        let gate = OperationGate::default();
        let failing = || -> Result<(), ()> {
            let _guard = gate.enter().unwrap();
            Err(())
        };
        assert!(failing().is_err());
        assert!(gate.enter().is_some());
    }
}
