//! Reserve before frontend save, verify again before platform handoff.
use super::{Updates, network};
use crate::{Backend, storage::BootstrapPaths};
use djhx_memo_core::desktop_handoff;
use serde_json::{Value, json};
use std::sync::{Arc, atomic::Ordering};
use tauri::{Manager, State};
use uuid::Uuid;

pub(super) struct Intent {
    id: Uuid,
    version: String,
    sha256: String,
    expires: u64,
}

impl Updates {
    fn unlock_install(&self, _app: &tauri::AppHandle) {
        #[cfg(target_os = "linux")]
        if !super::linux::guard_recovery(_app) {
            self.service.linux_install_limit(Some("transaction"));
            return;
        }
        self.installing.store(false, Ordering::Release);
        self.operation.release_install();
    }
    pub(super) fn expire_intent(&self, app: &tauri::AppHandle) {
        if let Ok(mut current) = self.intent.lock()
            && current
                .as_ref()
                .is_some_and(|intent| intent.expires <= network::elapsed_ms())
        {
            current.take();
            self.unlock_install(app);
        }
    }
}

/// Only one argument emitted by the supported restart path is meaningful.
pub(crate) fn launch_id(args: &[String]) -> Option<Uuid> {
    let [arg] = args else {
        return None;
    };
    let token = arg.strip_prefix("--memo-update=")?;
    let id = Uuid::parse_str(token).ok()?;
    (id.to_string() == token).then_some(id)
}

/// Check again after checkpointing, which can take long enough for the
/// previously verified catalog to expire. The snapshot expires stale candidates.
pub(super) fn check_prepared(
    service: &djhx_memo_core::UpdateService,
    prepared: &Value,
) -> Result<(), String> {
    let state: Value = serde_json::from_str(&service.snapshot()).map_err(|_| "UPDATE_STORAGE")?;
    if state["phase"] != "preparing"
        || state["catalog_verified"] != true
        || state["candidate"]["version"] != prepared["release"]["version"]
        || state["candidate"]["sha256"] != prepared["release"]["sha256"]
    {
        return Err(state["error"]
            .as_str()
            .unwrap_or("UPDATE_CHANGED")
            .to_string());
    }
    Ok(())
}

#[tauri::command]
pub(crate) fn take_update_return(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
) -> Option<Value> {
    if window.label() != "main" {
        return None;
    }
    let (profile_id, note_id) = state.navigation.lock().ok()?.take()?;
    Some(json!({"profile_id":profile_id,"note_id":note_id}))
}

#[tauri::command]
pub(crate) fn begin_update_install(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    backend: State<'_, Backend>,
    version: String,
    sha256: String,
) -> Result<String, String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    let lifecycle = backend
        .pending_lifecycle
        .try_lock()
        .map_err(|_| "UPDATE_BUSY")?;
    if lifecycle.is_some() {
        return Err("UPDATE_BUSY".into());
    }
    let mut current = state.intent.lock().map_err(|_| "UPDATE_BUSY")?;
    let snapshot = state.status(None);
    if snapshot["can_install"] != true
        || snapshot["candidate"]["version"] != version
        || snapshot["candidate"]["sha256"] != sha256
    {
        return Err("UPDATE_CHANGED".into());
    }
    if !state.operation.reserve_install() {
        return Err("UPDATE_BUSY".into());
    }
    state.installing.store(true, Ordering::Release);
    let id = Uuid::new_v4();
    *current = Some(Intent {
        id,
        version,
        sha256,
        expires: network::elapsed_ms() + 120_000,
    });
    Ok(id.to_string())
}

#[tauri::command]
pub(crate) fn abandon_update_install(
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    attempt_id: String,
) {
    if window.label() == "main"
        && let Ok(mut current) = state.intent.lock()
        && current
            .as_ref()
            .is_some_and(|i| i.id.to_string() == attempt_id)
    {
        current.take();
        state.unlock_install(window.app_handle());
    }
}

#[tauri::command]
#[allow(clippy::too_many_arguments)] // Named IPC arguments preserve the native command contract.
pub(crate) async fn install_update(
    app: tauri::AppHandle,
    window: tauri::WebviewWindow,
    state: State<'_, Arc<Updates>>,
    version: String,
    sha256: String,
    attempt_id: String,
    profile_id: Option<String>,
    note_id: Option<String>,
) -> Result<(), String> {
    if window.label() != "main" {
        return Err("UPDATE_UNSUPPORTED".into());
    }
    let intent = {
        let mut current = state.intent.lock().map_err(|_| "UPDATE_BUSY")?;
        if !current.as_ref().is_some_and(|i| {
            i.id.to_string() == attempt_id
                && i.version == version
                && i.sha256 == sha256
                && i.expires > network::elapsed_ms()
        }) {
            return Err("UPDATE_CHANGED".into());
        }
        current.take().ok_or("UPDATE_BUSY")?
    };
    let handle = app.clone();
    let updates = state.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let service = &updates.service;
        let id = app.config().identifier.clone();
        if !matches!(
            super::target(&id),
            "windows-x86_64-nsis" | "linux-x86_64-deb"
        ) {
            return Err("UPDATE_UNSUPPORTED".into());
        }
        let result: Value = serde_json::from_str(
            &service.prepare_install_for(intent.version.clone(), intent.sha256.clone()),
        )
        .map_err(|_| "UPDATE_STORAGE")?;
        if result["ok"] != true {
            return Err(result["error"]
                .as_str()
                .unwrap_or("UPDATE_INSTALL")
                .to_owned());
        }
        let prepared = &result["data"];
        let core = app.state::<Backend>().core.clone();
        let paths = app.state::<BootstrapPaths>();
        let handoff = if core.pause_for_update().is_err() {
            Err("UPDATE_SAVE".into())
        } else {
            let outcome = desktop_handoff::record(
                &paths.0,
                &id,
                intent.id,
                &intent.version,
                &intent.sha256,
                profile_id.as_deref().zip(note_id.as_deref()),
            )
            .map_err(|_| "UPDATE_STORAGE".to_owned())
            .and_then(|_| check_prepared(service, prepared))
            .and_then(|_| super::install(&app, prepared, intent.id));
            if outcome.is_err() {
                desktop_handoff::discard(&paths.0);
                #[cfg(target_os = "linux")]
                if !super::linux::guard_recovery(&app) {
                    return Ok(());
                }
                core.resume_after_update();
            }
            outcome
        };
        if handoff.is_err() {
            #[cfg(target_os = "linux")]
            super::linux::restore_ready(service, prepared);
            #[cfg(not(target_os = "linux"))]
            service.finish_installation(intent.version, false);
        }
        handoff
    })
    .await
    .unwrap_or_else(|_| Err("UPDATE_INSTALL".into()));
    // An uncertain Linux transaction also retains the gate until exit.
    if result.is_err() {
        state.unlock_install(&handle);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_single_canonical_token_is_an_update_launch() {
        let id = Uuid::new_v4();
        let arg = format!("--memo-update={id}");
        assert_eq!(launch_id(std::slice::from_ref(&arg)), Some(id));
        assert_eq!(launch_id(&[arg, "ignored".into()]), None);
        assert_eq!(launch_id(&["--memo-update=bad".into()]), None);
        assert_eq!(launch_id(&[]), None);
    }
    #[test]
    fn installation_excludes_backup_relocation_and_network_work_in_both_orders() {
        let gate = super::super::OperationGate::default();
        let backup = gate.use_roots().unwrap();
        assert!(!gate.reserve_install());
        drop(backup);
        let transfer = gate.enter().unwrap();
        assert!(!gate.reserve_install());
        drop(transfer);
        assert!(gate.reserve_install());
        assert!(
            gate.use_roots().is_none()
                && gate.enter().is_none()
                && gate.begin_relocation().is_none()
        );
        assert!(!gate.reserve_install());
        gate.release_install();
        assert!(gate.use_roots().is_some());
    }
}
