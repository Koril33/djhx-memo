//! Resolve OS roots before any native or WebView store is opened.

use djhx_memo_core::{CoreError, StoragePaths};
use djhx_memo_core::{NativePreferences, PresentationPreferences};
#[cfg(target_os = "linux")]
use std::env;
use std::path::PathBuf;
use std::sync::Arc;
use std::{io, path::Path};
use tauri::{AppHandle, Manager};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

fn preference_error(error: CoreError) -> &'static str {
    match error {
        CoreError::PreferencesFormat => "STORAGE_FORMAT_INVALID",
        CoreError::PreferencesVersion => "STORAGE_VERSION_UNSUPPORTED",
        CoreError::PreferencesLimit => "STORAGE_LIMIT_EXCEEDED",
        CoreError::PreferencesBusy => "STORAGE_BUSY",
        CoreError::Storage => "PREFERENCES_STORAGE",
    }
}

#[tauri::command]
pub(crate) async fn export_preferences(
    window: tauri::WebviewWindow,
    app: AppHandle,
    store: tauri::State<'_, Arc<NativePreferences>>,
) -> Result<bool, &'static str> {
    if window.label() != "main" {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let store = store.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let bytes = store.export_document().map_err(preference_error)?;
        let Some(path) = super::choose_export_path(&app, "djhx-memo-preferences.json", "json")
            .map_err(|_| "PREFERENCES_STORAGE")?
        else {
            return Ok(false);
        };
        if path.symlink_metadata().is_ok() {
            return Err("STORAGE_TARGET_EXISTS");
        }
        super::publish_new_file(&path, &bytes).map_err(|_| "PREFERENCES_STORAGE")?;
        Ok(true)
    })
    .await
    .map_err(|_| "PREFERENCES_STORAGE")?
}

#[tauri::command]
pub(crate) async fn import_preferences(
    window: tauri::WebviewWindow,
    app: AppHandle,
    store: tauri::State<'_, Arc<NativePreferences>>,
    updates: tauri::State<'_, Arc<super::update::Updates>>,
) -> Result<Option<PresentationPreferences>, &'static str> {
    if window.label() != "main" {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let store = store.inner().clone();
    let updates = updates.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _access = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
        let Some(chosen) = app
            .dialog()
            .file()
            .add_filter("JSON", &["json"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = chosen.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let bytes = NativePreferences::read_selected_file(&path).map_err(preference_error)?;
        let chinese = app
            .state::<super::Backend>()
            .chinese
            .load(std::sync::atomic::Ordering::Acquire);
        let (revision, summary) = store
            .review_import(&bytes, chinese)
            .map_err(preference_error)?;
        let question = if chinese {
            "导入此文件会替换显示、编辑和软件更新偏好。继续吗？"
        } else {
            "Importing this file replaces display, editor, and update preferences. Continue?"
        };
        if !app
            .dialog()
            .message(format!("{summary}\n\n{question}"))
            .buttons(MessageDialogButtons::OkCancel)
            .blocking_show()
        {
            return Ok(None);
        }
        updates
            .service
            .import_reviewed_preferences(bytes, Some(revision))
            .map(Some)
            .map_err(preference_error)
    })
    .await
    .map_err(|_| "PREFERENCES_STORAGE")?
}

pub(crate) fn inspection_message(paths: StoragePaths, id: String, chinese: bool) -> String {
    let report = djhx_memo_core::inspect_storage(paths, id, cfg!(debug_assertions));
    let mut lines = if chinese {
        vec![
            format!(
                "空间登记有效：{}",
                if report.registry_valid { "是" } else { "否" }
            ),
            format!(
                "有上一份登记：{}",
                if report.previous_registry_available {
                    "是"
                } else {
                    "否"
                }
            ),
            format!(
                "有待处理的提交：{}",
                if report.transaction_pending {
                    "是"
                } else {
                    "否"
                }
            ),
            format!(
                "无法验证的空间：{}，待核验的未登记数据库：{}",
                report.unavailable_spaces.len(),
                report.unregistered_spaces.len()
            ),
        ]
    } else {
        vec![
            format!("Registry valid: {}", report.registry_valid),
            format!(
                "Previous registry available: {}",
                report.previous_registry_available
            ),
            format!(
                "Pending storage transaction: {}",
                report.transaction_pending
            ),
            format!(
                "Unavailable spaces: {}. Unregistered database candidates: {}.",
                report.unavailable_spaces.len(),
                report.unregistered_spaces.len()
            ),
        ]
    };
    lines.extend(
        report
            .unavailable_spaces
            .into_iter()
            .chain(report.unregistered_spaces)
            .take(12),
    );
    lines.join("\n")
}

#[tauri::command]
pub(crate) async fn inspect_native_storage(
    window: tauri::WebviewWindow,
    defaults: tauri::State<'_, BootstrapPaths>,
) -> Result<(), &'static str> {
    if window.label() != "main" {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let paths = defaults.inner().0.clone();
    let app = window.app_handle().clone();
    tauri::async_runtime::spawn_blocking(move || {
        let chinese = app
            .state::<super::Backend>()
            .chinese
            .load(std::sync::atomic::Ordering::Acquire);
        let message = inspection_message(paths, app.config().identifier.clone(), chinese);
        app.dialog().message(message).show(|_| {});
    })
    .await
    .map_err(|_| "PREFERENCES_STORAGE")
}

#[tauri::command]
pub(crate) fn read_presentation(
    store: tauri::State<'_, Arc<NativePreferences>>,
) -> Result<PresentationPreferences, &'static str> {
    store.presentation().map_err(|_| "PREFERENCES_STORAGE")
}

#[tauri::command]
pub(crate) fn write_presentation(
    store: tauri::State<'_, Arc<NativePreferences>>,
    updates: tauri::State<'_, Arc<super::update::Updates>>,
    display: PresentationPreferences,
) -> Result<(), &'static str> {
    let _access = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
    store
        .set_presentation(display)
        .map_err(|_| "PREFERENCES_STORAGE")
}

pub(crate) fn resolve(
    app: &AppHandle,
    id: &str,
) -> Result<StoragePaths, Box<dyn std::error::Error>> {
    if !djhx_memo_core::valid_app_id(id) {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "invalid application identity").into(),
        );
    }
    #[cfg(target_os = "linux")]
    let roots = {
        let home = app.path().home_dir()?;
        let base = |var, relative| xdg(env::var_os(var).map(PathBuf::from), &home, relative);
        [
            base("XDG_DATA_HOME", ".local/share").join(id),
            base("XDG_CONFIG_HOME", ".config").join(id),
            base("XDG_STATE_HOME", ".local/state").join(id),
            base("XDG_CACHE_HOME", ".cache").join(id),
        ]
    };
    #[cfg(not(target_os = "linux"))]
    let roots = {
        // Tauri resolves data/local data through OS Known Folders on Windows.
        let local = app.path().local_data_dir()?.join(id);
        let roaming = app.path().data_dir()?.join(id);
        for parent in [&local, &roaming] {
            create_namespace(parent)?;
        }
        [
            local.join("data"),
            roaming.join("config"),
            local.join("state"),
            local.join("cache"),
        ]
    };
    #[cfg(target_os = "linux")]
    for path in &roots {
        // The core must inspect registered roots before creating a managed leaf.
        let parent = path
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        std::fs::create_dir_all(parent)?;
    }
    let [data, config, state, cache] = roots.map(|path| path.into_os_string().into_string());
    let encoding = |_| io::Error::new(io::ErrorKind::InvalidInput, "storage path is not Unicode");
    Ok(StoragePaths {
        data: data.map_err(encoding)?,
        config: config.map_err(encoding)?,
        state: state.map_err(encoding)?,
        cache: cache.map_err(encoding)?,
    })
}

#[cfg(not(target_os = "linux"))]
fn create_namespace(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    djhx_memo_core::private_directory(path)
}

#[cfg(any(target_os = "linux", test))]
fn xdg(setting: Option<PathBuf>, home: &Path, suffix: &str) -> PathBuf {
    setting
        .filter(|path| {
            path.is_absolute()
                && !path
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
        })
        .unwrap_or_else(|| home.join(suffix))
}

#[cfg(test)]
mod tests {
    use super::xdg;
    use std::path::{Path, PathBuf};

    #[test]
    fn xdg_rejects_missing_empty_and_relative_values() {
        let home = std::env::temp_dir().join("example-home");
        for value in [
            None,
            Some(PathBuf::new()),
            Some("relative".into()),
            Some(home.join("../alias")),
        ] {
            assert_eq!(xdg(value, &home, ".local/state"), home.join(".local/state"));
        }
        let explicit = home.join("custom-state");
        assert_eq!(
            xdg(Some(explicit.clone()), &home, ".local/state"),
            Path::new(&explicit)
        );
    }
}

/// Platform defaults remain available independently of the effective data/config/state/cache.
pub(crate) struct BootstrapPaths(pub djhx_memo_core::StoragePaths);

pub(crate) fn trusted(window: &tauri::WebviewWindow) -> bool {
    if window.label() != "main" {
        return false;
    }
    let Ok(location) = window.url() else {
        return false;
    };
    let local = matches!(location.scheme(), "http" | "https")
        && location.host_str() == Some("tauri.localhost");
    let linux = location.scheme() == "tauri" && location.host_str() == Some("localhost");
    local
        || linux
        || (cfg!(debug_assertions)
            && window
                .app_handle()
                .config()
                .build
                .dev_url
                .as_ref()
                .is_some_and(|dev| dev.origin() == location.origin()))
}

#[tauri::command]
pub(crate) async fn storage_overview(
    window: tauri::WebviewWindow,
    defaults: tauri::State<'_, BootstrapPaths>,
) -> Result<djhx_memo_core::NativeStorageOverview, &'static str> {
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let defaults = defaults.inner().0.clone();
    let identity = window.app_handle().config().identifier.clone();
    tauri::async_runtime::spawn_blocking(move || {
        djhx_memo_core::native_storage_overview(defaults, identity)
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")
}

#[tauri::command]
pub(crate) async fn open_storage_directory(
    window: tauri::WebviewWindow,
    app: AppHandle,
    paths: tauri::State<'_, StoragePaths>,
    defaults: tauri::State<'_, BootstrapPaths>,
    category: String,
) -> Result<(), &'static str> {
    use tauri_plugin_opener::OpenerExt;
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let path = match category.as_str() {
        "data" => PathBuf::from(&paths.data),
        "config" => PathBuf::from(&paths.config),
        "state" => PathBuf::from(&paths.state),
        "cache" => PathBuf::from(&paths.cache),
        "bootstrap" => Path::new(&defaults.inner().0.state).join("bootstrap"),
        "updates" => Path::new(&paths.cache).join("updates"),
        "framework" => Path::new(&paths.cache).join("webview"),
        _ => return Err("STORAGE_PATH_UNSAFE"),
    };
    if !path.is_dir() {
        return Err("STORAGE_TARGET_UNAVAILABLE");
    }
    app.opener()
        .open_path(path.to_string_lossy().into_owned(), None::<&str>)
        .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")
}

#[tauri::command]
pub(crate) async fn export_storage_manifest(
    window: tauri::WebviewWindow,
    app: AppHandle,
    defaults: tauri::State<'_, BootstrapPaths>,
    include_paths: bool,
) -> Result<bool, &'static str> {
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let paths = defaults.inner().0.clone();
    let identity = app.config().identifier.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let survey = djhx_memo_core::native_storage_overview(paths, identity);
        if include_paths {
            let chinese = app
                .state::<super::Backend>()
                .chinese
                .load(std::sync::atomic::Ordering::Acquire);
            let heading = if chinese {
                "允许导出文件包含以下实际位置？"
            } else {
                "Include these actual locations in the exported file?"
            };
            let mut lines = vec![heading.to_owned()];
            lines.extend(
                survey
                    .categories
                    .iter()
                    .filter_map(|item| item.path.clone()),
            );
            if !app
                .dialog()
                .message(lines.join("\n"))
                .buttons(MessageDialogButtons::OkCancel)
                .blocking_show()
            {
                return Ok(false);
            }
        }
        let document = djhx_memo_core::storage_manifest(survey, include_paths)
            .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?;
        let Some(path) = super::choose_export_path(&app, "djhx-memo-storage.json", "json")
            .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
        else {
            return Ok(false);
        };
        match super::publish_new_file(&path, document.as_bytes()) {
            Ok(()) => Ok(true),
            Err(_) if path.symlink_metadata().is_ok() => Err("STORAGE_TARGET_EXISTS"),
            Err(_) => Err("STORAGE_TARGET_UNAVAILABLE"),
        }
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[tauri::command]
pub(crate) async fn change_storage_directory(
    window: tauri::WebviewWindow,
    app: AppHandle,
    defaults: tauri::State<'_, BootstrapPaths>,
    change: djhx_memo_core::storage_locations::DirectoryChange,
    expected_revision: String,
) -> Result<bool, &'static str> {
    use djhx_memo_core::storage_locations::{ChangeError, DirectoryChange, DirectorySelection};
    use std::sync::atomic::Ordering;
    if !trusted(&window) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    let defaults = defaults.inner().0.clone();
    let identity = app.config().identifier.clone();
    let backend = app.state::<super::Backend>();
    let core = backend.core.clone();
    let chinese = backend.chinese.load(Ordering::Acquire);
    let handle = app.clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let updates = handle.state::<Arc<super::update::Updates>>();
        let relocation = updates.operation.begin_relocation().ok_or("STORAGE_BUSY")?;
        if updates.installing.load(Ordering::Acquire) {
            return Err("STORAGE_BUSY");
        }
        let chosen = handle.dialog().file().blocking_pick_folder();
        let Some(chosen) = chosen else {
            return Ok(false);
        };
        let selected = chosen.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let plan = DirectorySelection::preview(change, &selected).map_err(ChangeError::code)?;
        let message = match (chinese, change) {
            (true, DirectoryChange::OpenData) => "打开本机已登记的数据集？应用将重启。陌生或退役副本请使用备份恢复流程。",
            (true, DirectoryChange::MoveCache) => "切换可重建缓存？应用将重启并重建缓存，原文件保留。",
            (true, _) => "使用下列新目录？应用将验证新目录后重启，原文件保留。请确认目录不参与文件同步。",
            (false, DirectoryChange::OpenData) => "Open a dataset registered on this device? The app will restart. Use backup and restore for untrusted or retired copies.",
            (false, DirectoryChange::MoveCache) => "Switch the cache directory? The app will restart and rebuild its cache. Original files are retained.",
            (false, _) => "Use this new directory? The app will validate it and restart. Original files are retained. Confirm the directory is excluded from file synchronization.",
        };
        if !handle.dialog().message(format!("{message}\n\n{}", plan.destination().display()))
            .buttons(MessageDialogButtons::OkCancel)
            .blocking_show()
        {
            return Ok(false);
        }
        let result = core.change_storage_directory(&defaults, &identity, &expected_revision, plan, cfg!(debug_assertions));
        if matches!(result, Ok(()) | Err(ChangeError::RecoveryRequired)) {
            relocation.require_restart();
        }
        result.map(|()| true).map_err(ChangeError::code)
    })
    .await
    .unwrap_or(Err("STORAGE_RECOVERY_REQUIRED"));
    if outcome == Ok(true) || outcome == Err("STORAGE_RECOVERY_REQUIRED") {
        if outcome.is_err() {
            app.dialog()
                .message(if chinese {
                    "需要重新验证目录切换结果。应用将重启并保全原目录与新目录。"
                } else {
                    "The location change needs revalidation. The app will restart, retaining both directories."
                })
                .show(move |_| app.request_restart());
        } else {
            app.request_restart();
        }
    }
    outcome
}
