use djhx_memo_core::UpdateService;
use serde_json::Value;
#[cfg(windows)]
use serde_json::json;
use std::sync::{
    Arc,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tauri::{Manager, State};

#[cfg(target_os = "linux")]
pub(crate) mod linux;

pub(crate) fn target(id: &str) -> &'static str {
    if cfg!(all(windows, target_arch = "x86_64")) && id == djhx_memo_core::APPLICATION_ID {
        return "windows-x86_64-nsis";
    }
    #[cfg(target_os = "linux")]
    if linux::supported(id) {
        return "linux-x86_64-deb";
    }
    if cfg!(all(target_os = "linux", target_arch = "x86_64")) {
        "linux-browser-deb"
    } else {
        "system-managed"
    }
}

pub(crate) struct Updates {
    pub service: Arc<UpdateService>,
    pub installing: AtomicBool,
    pub operation: OperationGate,
}

const UPDATE_OPERATION: usize = 1;
const RELOCATION: usize = 2;
const RESTART_REQUIRED: usize = 4;
// Multiples of this value count callers that can coexist with an update transfer.
const ROOT_ACCESS: usize = 8;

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
            UPDATE_OPERATION | RELOCATION | RESTART_REQUIRED,
        )
    }

    /// Protects a preference or cache operation without blocking source changes
    /// that must cancel and wait for an ongoing update transfer.
    pub(crate) fn use_roots(&self) -> Option<OperationGuard<'_>> {
        self.acquire(ROOT_ACCESS, RELOCATION | RESTART_REQUIRED)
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
    pub fn snapshot(&self) -> String {
        let mut snapshot: Value = serde_json::from_str(&self.service.snapshot())
            .unwrap_or_else(|_| serde_json::json!({"phase":"failed","error":"UPDATE_STORAGE"}));
        snapshot["operation_pending"] =
            (self.operation.is_busy() || self.installing.load(Ordering::Acquire)).into();
        snapshot.to_string()
    }
}

#[tauri::command]
pub(crate) async fn export_verified_update(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
) -> Result<bool, String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    let state = state.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        if state.installing.load(Ordering::Acquire) {
            return Err("UPDATE_BUSY".into());
        }
        let _guard = state.operation.enter().ok_or("UPDATE_BUSY")?;
        let (filename, extension) = if cfg!(target_os = "linux") {
            let snapshot: Value =
                serde_json::from_str(&state.service.snapshot()).map_err(|_| "UPDATE_STORAGE")?;
            let version = snapshot["candidate"]["version"]
                .as_str()
                .ok_or("UPDATE_UNAVAILABLE")?;
            (format!("djhx-memo-{version}-linux-amd64.deb"), "deb")
        } else {
            ("djhx-memo-update.exe".to_owned(), "exe")
        };
        let Some(path) = super::choose_export_path(window.app_handle(), &filename, extension)
            .map_err(|_| "UPDATE_STORAGE".to_string())?
        else {
            return Ok(false);
        };
        let outcome = state.service.save_verified_package(
            path.into_os_string()
                .into_string()
                .map_err(|_| "UPDATE_STORAGE".to_string())?,
        );
        if outcome == "OK" {
            Ok(true)
        } else {
            Err(outcome)
        }
    })
    .await
    .map_err(|_| "UPDATE_STORAGE".to_string())?
}

#[tauri::command]
pub(crate) async fn update_invoke(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    action: String,
    auto_check: Option<bool>,
    download_policy: Option<String>,
    download_source: Option<String>,
    custom_base_url: Option<String>,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    if state.installing.load(Ordering::Acquire) && action != "snapshot" {
        return Ok(state.snapshot());
    }
    let state = state.inner().clone();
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
        let root_access = if matches!(action.as_str(), "clear_cache" | "source") {
            let Some(access) = state.operation.use_roots() else {
                let mut value: Value = serde_json::from_str(&state.snapshot()).unwrap_or_default();
                value["error"] = "UPDATE_BUSY".into();
                return value.to_string();
            };
            Some(access)
        } else {
            None
        };
        if action == "clear_cache" {
            let status = state.service.clear_package_cache();
            drop(root_access);
            if status != "OK" {
                let mut value: Value = serde_json::from_str(&state.snapshot()).unwrap_or_default();
                value["error"] = Value::String(status);
                return value.to_string();
            }
            return state.snapshot();
        }
        if action == "source" {
            return if let Some(base) = custom_base_url {
                state.service.set_custom_download_base(base)
            } else {
                state
                    .service
                    .set_download_source(download_source.unwrap_or_default())
            };
        }
        let Some(operation) = state.operation.enter() else {
            return state.snapshot();
        };
        let service = &state.service;
        match action.as_str() {
            "check" => {
                service.check(true);
            }
            "automatic" => {
                service.check(false);
                service.download(false, false);
            }
            "download" => {
                service.download(true, false);
            }
            "defer" => {
                service.defer();
            }
            "preferences" => {
                service.preferences(
                    auto_check.unwrap_or(true),
                    download_policy.unwrap_or_else(|| "unmetered".into()),
                );
            }
            _ => {}
        }
        drop(operation);
        state.snapshot()
    })
    .await
    .map_err(|_| "UPDATE_STORAGE".into())
}

#[tauri::command]
pub(crate) async fn install_update(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    version: String,
    sha256: String,
) -> Result<(), String> {
    if window.label() != "main"
        || !matches!(
            target(&app.config().identifier),
            "windows-x86_64-nsis" | "linux-x86_64-deb"
        )
    {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    if state.installing.swap(true, Ordering::AcqRel) {
        return Err("UPDATE_BUSY".into());
    }
    let Some(_operation) = state.operation.enter() else {
        state.installing.store(false, Ordering::Release);
        return Err("UPDATE_BUSY".into());
    };
    let service = state.service.clone();
    let core = app.state::<super::Backend>().core.clone();
    #[cfg(not(target_os = "linux"))]
    let reset_service = service.clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let result: Value =
            serde_json::from_str(&service.prepare_install()).map_err(|_| "UPDATE_STORAGE")?;
        if result["ok"] != true {
            return Err(result["error"]
                .as_str()
                .unwrap_or("UPDATE_INSTALL")
                .to_string());
        }
        let prepared = &result["data"];
        // An automatic check may have replaced the card the user actually confirmed.
        if prepared["release"]["version"].as_str() != Some(version.as_str())
            || prepared["release"]["sha256"].as_str() != Some(sha256.as_str())
        {
            #[cfg(target_os = "linux")]
            linux::restore_ready(&service, prepared);
            return Err("UPDATE_CHANGED".to_owned());
        }
        if core.pause_for_update().is_err() {
            #[cfg(target_os = "linux")]
            linux::restore_ready(&service, prepared);
            return Err("UPDATE_SAVE".to_string());
        }
        let installed = install(&app, prepared);
        if installed.is_err() {
            core.resume_after_update();
            #[cfg(target_os = "linux")]
            linux::restore_ready(&service, prepared);
        }
        installed
    })
    .await
    .unwrap_or_else(|_| Err("UPDATE_INSTALL".into()));
    // Native restart/recovery keeps all work paused until the old process exits.
    #[cfg(target_os = "linux")]
    if result.is_ok() {
        return Ok(());
    }
    #[cfg(not(target_os = "linux"))]
    reset_service.installation_failed();
    state.installing.store(false, Ordering::Release);
    result
}

#[cfg(windows)]
fn install(app: &tauri::AppHandle, prepared: &Value) -> Result<(), String> {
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
        .restart_after_install(true)
        .build()
        .map_err(|_| "UPDATE_INSTALL")?;
    let update = updater
        .restore_update(json!({"version":r["version"],"notes":r["notes"],
        "url":r["url"],"signature":r["signature"]}))
        .map_err(|_| "UPDATE_SIGNATURE")?
        .ok_or("UPDATE_CHANGED")?;
    let bytes = std::fs::read(prepared["path"].as_str().ok_or("UPDATE_PACKAGE")?)
        .map_err(|_| "UPDATE_PACKAGE")?;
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
fn install(_: &tauri::AppHandle, _: &Value) -> Result<(), String> {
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
        let updates = Updates {
            service: UpdateService::new(paths, "windows-x86_64-nsis".into(), "0.1.8".into(), 0, id),
            installing: AtomicBool::new(false),
            operation: OperationGate::default(),
        };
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
