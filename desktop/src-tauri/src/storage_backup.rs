use super::{
    Backend,
    storage::{BootstrapPaths, trusted},
    update::Updates,
};
use djhx_memo_core::{
    BackupCancellation, NativePreferences, RestoreDestination, StoragePaths,
    backup::BackupError,
    private_directory,
    storage_locations::{external_backup_directory, locations_revision},
    verify_native_backup,
};
use serde::Deserialize;
use std::{
    path::Path,
    sync::{Arc, Mutex, atomic::Ordering},
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

pub(super) mod password;

static PICKER_JOB: Mutex<()> = Mutex::new(());
static RUNNING: Mutex<Option<Arc<BackupCancellation>>> = Mutex::new(None);

struct Running(Arc<BackupCancellation>);
impl Running {
    fn start() -> Result<Self, &'static str> {
        let cancel = BackupCancellation::new();
        *RUNNING.lock().map_err(|_| "STORAGE_BUSY")? = Some(cancel.clone());
        Ok(Self(cancel))
    }
}
impl Drop for Running {
    fn drop(&mut self) {
        if let Ok(mut state) = RUNNING.lock() {
            state.take();
        }
    }
}

#[tauri::command]
pub(crate) fn cancel_dataset_backup(window: WebviewWindow) -> Result<bool, &'static str> {
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let running = RUNNING.lock().map_err(|_| "STORAGE_BUSY")?;
    if let Some(cancel) = running.as_ref() {
        cancel.request();
    }
    Ok(running.is_some())
}

type Reply<T> = Result<Option<T>, &'static str>;

#[derive(Deserialize)]
pub(crate) struct BackupSelection {
    encrypted: bool,
    preferences: bool,
    allow_incomplete: bool,
}

fn choose_language(window: &WebviewWindow) -> bool {
    window.state::<Backend>().chinese.load(Ordering::Acquire)
}

fn work_root(window: &WebviewWindow) -> Result<String, &'static str> {
    let effective = window.state::<StoragePaths>();
    let path = Path::new(&effective.cache).join("backup-work");
    private_directory(&path).map_err(|_| "STORAGE_PATH_UNSAFE")?;
    path.into_os_string()
        .into_string()
        .map_err(|_| "STORAGE_PATH_UNSAFE")
}

fn confirm(window: &WebviewWindow, message: &str) -> bool {
    window
        .dialog()
        .message(message)
        .parent(window)
        .buttons(MessageDialogButtons::OkCancel)
        .blocking_show()
}

#[tauri::command]
pub(crate) async fn write_dataset_backup(
    window: WebviewWindow,
    options: BackupSelection,
) -> Reply<String> {
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    tauri::async_runtime::spawn_blocking(move || {
        let updates = window.state::<Arc<Updates>>();
        let _roots = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
        let _job = PICKER_JOB.try_lock().map_err(|_| "STORAGE_BUSY")?;
        let name = if options.encrypted {
            "memo.djhx-backup.zip.age"
        } else {
            "memo.djhx-backup.zip"
        };
        let Some(target) = window
            .dialog()
            .file()
            .set_parent(&window)
            .set_file_name(name)
            .blocking_save_file()
        else {
            return Ok(None);
        };
        let destination = target.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let name = destination.file_name().ok_or("STORAGE_PATH_UNSAFE")?;
        let parent = destination.parent().ok_or("STORAGE_PATH_UNSAFE")?;
        let defaults = window.state::<BootstrapPaths>();
        let destination = external_backup_directory(
            &defaults.0,
            &window.app_handle().config().identifier,
            parent,
        )
        .map_err(|_| "STORAGE_PATH_UNSAFE")?
        .join(name)
        .into_os_string()
        .into_string()
        .map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let passphrase = if options.encrypted {
            let Some(value) = password::prompt(&window, choose_language(&window), true)? else {
                return Ok(None);
            };
            Some(value)
        } else {
            None
        };
        let preferences = options
            .preferences
            .then(|| window.state::<Arc<NativePreferences>>().inner().clone());
        let running = Running::start()?;
        window
            .state::<Backend>()
            .core
            .write_native_backup(
                preferences,
                work_root(&window)?,
                destination,
                options.allow_incomplete,
                passphrase,
                running.0.clone(),
            )
            .map(Some)
            .map_err(BackupError::code)
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[derive(Deserialize)]
pub(crate) struct RestoreSelection {
    restore: bool,
    activate: bool,
    preferences: bool,
}

#[tauri::command]
pub(crate) async fn check_dataset_backup(
    window: WebviewWindow,
    options: RestoreSelection,
) -> Reply<String> {
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    tauri::async_runtime::spawn_blocking(move || {
        let updates=window.state::<Arc<Updates>>();
        let _roots=updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
        let _job = PICKER_JOB.try_lock().map_err(|_| "STORAGE_BUSY")?;
        let Some(source) = window.dialog().file().set_parent(&window)
            .add_filter("Memo Backup", &["zip", "age"]).blocking_pick_file() else {
            return Ok(None);
        };
        let source = source.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?
            .into_os_string().into_string().map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let staging = work_root(&window)?;
        let chinese = choose_language(&window);
        let running = Running::start()?;
        let cancel = running.0.clone();
        let verified = match verify_native_backup(source.clone(), staging.clone(), None, cancel.clone()) {
            Err(BackupError::Secret) => {
                let Some(secret) = password::prompt(&window, chinese, false)? else { return Ok(None) };
                verify_native_backup(source, staging, Some(secret), cancel.clone())
            }
            result => result,
        }.map_err(BackupError::code)?;
        let report = verified.report_json().map_err(BackupError::code)?;
        if !options.restore {
            return Ok(Some(report));
        }
        let Some(parent) = window.dialog().file().set_parent(&window).blocking_pick_folder() else {
            return Ok(None);
        };
        let parent = parent.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?
            .into_os_string().into_string().map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let app = window.app_handle();
        let defaults = app.state::<BootstrapPaths>().0.clone();
        let application_id = app.config().identifier.clone();
        let expected_revision = locations_revision(&defaults, &application_id)
            .map_err(|_| "STORAGE_RECOVERY_REQUIRED")?;
        let value: serde_json::Value = serde_json::from_str(&report)
            .map_err(|_| "STORAGE_CORRUPT_ARCHIVE")?;
        let spaces = value["profiles"].as_array().map_or(0, Vec::len);
        let missing = value["missing_count"].as_str().unwrap_or("0");
        let summary = if chinese {
            let restart = if options.activate { "\n恢复成功后重启并切换到新数据集。" } else { "" };
            format!("归档核验完成 · {spaces} 个空间 · {missing} 个缺失或损坏的附件\n\n将在所选目录创建独立的数据集：\n{parent}\n\n账号空间以离线只读方式恢复。{restart}")
        } else {
            let restart = if options.activate { "\nThe app will restart into the new dataset after restoring it." } else { "" };
            let space_label = if spaces == 1 { "space" } else { "spaces" };
            let file_label = if missing == "1" { "attachment" } else { "attachments" };
            format!("Verified backup · {spaces} {space_label} · {missing} missing or corrupt {file_label}\n\nCreate a separate dataset in:\n{parent}\n\nAccount spaces will open offline and read-only.{restart}")
        };
        if !confirm(&window, &summary) {
            return Ok(None);
        }
        let preferences = if options.preferences {
            verified.preferences_document().map_err(BackupError::code)?
        } else {
            None
        };
        let restored = app.state::<Backend>().core.restore_native_backup(
            verified,
            RestoreDestination {
                defaults, application_id, parent, expected_revision,
                activate: options.activate,
                allow_incomplete: missing != "0",
                allow_insecure_http: cfg!(debug_assertions),
            },
            cancel,
        );
        let import_failed = restored.is_ok() && preferences.is_some_and(|bytes| {
            updates.service.import_preferences(bytes).is_err()
        });
        if import_failed {
            let message = if chinese {
                "已恢复数据集。偏好暂未应用，可通过偏好导入重试。"
            } else {
                "Dataset restored. Imported preferences are pending. Retry through the preferences settings."
            };
            window.dialog().message(message).parent(&window).blocking_show();
        }
        if options.activate && (restored.is_ok() || matches!(restored, Err(BackupError::Unknown))) {
            app.request_restart();
        }
        restored.map(Some).map_err(BackupError::code)
    }).await.map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}
