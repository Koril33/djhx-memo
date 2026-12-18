#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use base64::{Engine, prelude::BASE64_STANDARD};
use djhx_memo_core::{CredentialStore, MemoApp};
use serde::Serialize;
use serde_json::{Value, json};
use std::{
    fs::{self, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use tauri::{
    Emitter, Manager, State,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};
use tauri_plugin_opener::OpenerExt;
mod attachment;
mod brand;
#[cfg(target_os = "linux")]
mod image_drop;
mod note_copy;
mod paste;
mod scheduled_backup;
mod storage;
mod storage_backup;
mod tray_brand;
mod update;
#[cfg(any(windows, target_os = "linux"))]
mod window_background;

struct SystemCredentials(String);
impl CredentialStore for SystemCredentials {
    fn load(&self, profile_id: String) -> Option<String> {
        keyring::Entry::new(&self.0, &profile_id)
            .ok()?
            .get_password()
            .ok()
    }
    fn save(&self, profile_id: String, token: String) -> bool {
        keyring::Entry::new(&self.0, &profile_id)
            .and_then(|entry| entry.set_password(&token))
            .is_ok()
    }
    fn remove(&self, profile_id: String) {
        if let Ok(entry) = keyring::Entry::new(&self.0, &profile_id) {
            let _ = entry.delete_credential();
        }
    }
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
enum Lifecycle {
    Hide,
    Quit,
}
struct Backend {
    last_left_click: Mutex<Option<std::time::Instant>>,
    core: Arc<MemoApp>,
    tray_available: bool,
    next_lifecycle: AtomicU64,
    pending_lifecycle: Mutex<Option<(u64, Lifecycle)>>,
    sync_item: MenuItem<tauri::Wry>,
    open_item: MenuItem<tauri::Wry>,
    create_item: MenuItem<tauri::Wry>,
    quit_item: MenuItem<tauri::Wry>,
    chinese: AtomicBool,
    account_active: AtomicBool,
    frontend_ready: AtomicBool,
}

#[tauri::command]
async fn core_invoke(
    app: tauri::AppHandle,
    state: State<'_, Backend>,
    request_json: String,
) -> Result<String, String> {
    let core = state.core.clone();
    let result = tauri::async_runtime::spawn_blocking(move || core.invoke(request_json))
        .await
        .map_err(|_| "核心任务未完成，请保留编辑内容并重试。".to_string())?;
    // Menu state is derived only from core's active profile, never from user-supplied Markdown.
    if let Ok(value) = serde_json::from_str::<Value>(&result)
        && let Some(kind) = value.pointer("/data/profile/kind").and_then(Value::as_str)
    {
        let backend = app.state::<Backend>();
        let account = kind == "account";
        backend.account_active.store(account, Ordering::Release);
        let _ = backend.sync_item.set_enabled(account);
        update_sync_label(&backend);
    }
    Ok(result)
}

fn update_sync_label(state: &Backend) {
    let chinese = state.chinese.load(Ordering::Acquire);
    let account = state.account_active.load(Ordering::Acquire);
    let _ = state.sync_item.set_text(match (chinese, account) {
        (true, true) => "立即同步",
        (true, false) => "立即同步（仅本机）",
        (false, true) => "Sync now",
        (false, false) => "Sync now (local only)",
    });
}

/// Presentation preferences never enter core profiles, credentials or synchronized data.
#[tauri::command]
fn set_presentation(
    app: tauri::AppHandle,
    state: State<'_, Backend>,
    language: String,
    theme: String,
    active_theme: String,
    system_dark: Option<bool>,
) -> Result<(), String> {
    if !matches!(language.as_str(), "zh-CN" | "en")
        || !matches!(theme.as_str(), "system" | "light" | "dark")
        || !matches!(active_theme.as_str(), "light" | "dark")
        || (theme != "system" && theme != active_theme)
    {
        return Err("INVALID_REQUEST".into());
    }
    let chinese = language == "zh-CN";
    state.chinese.store(chinese, Ordering::Release);
    if let Some(tray) = app.tray_by_id("memo") {
        let _ = tray.set_tooltip(Some(brand::name(chinese)));
    }
    let _ = state.open_item.set_text(if chinese {
        "打开主窗口"
    } else {
        "Open main window"
    });
    let _ = state
        .create_item
        .set_text(if chinese { "新建笔记" } else { "New note" });
    let _ = state
        .quit_item
        .set_text(if chinese { "退出" } else { "Quit" });
    update_sync_label(&state);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.set_title(brand::name(chinese));
        let _ = window.set_theme(match theme.as_str() {
            "dark" => Some(tauri::Theme::Dark),
            "light" => Some(tauri::Theme::Light),
            _ if cfg!(target_os = "linux") => system_dark.map(|dark| {
                if dark {
                    tauri::Theme::Dark
                } else {
                    tauri::Theme::Light
                }
            }),
            _ => None,
        });
        // Resizing can expose both the host and the webview before the next
        // document paint. Update both on theme changes, never per frame.
        #[cfg(any(windows, target_os = "linux"))]
        window
            .set_background_color(Some(window_background::palette(active_theme == "dark")))
            .map_err(|_| "WINDOW_BACKGROUND_FAILED".to_string())?;
    }
    Ok(())
}

#[derive(Serialize)]
struct RuntimeInfo {
    tray_available: bool,
    debug_http: bool,
    linux: bool,
    version: &'static str,
}
#[tauri::command]
fn runtime_info(state: State<'_, Backend>) -> RuntimeInfo {
    RuntimeInfo {
        tray_available: state.tray_available,
        debug_http: cfg!(debug_assertions),
        linux: cfg!(target_os = "linux"),
        version: env!("CARGO_PKG_VERSION"),
    }
}

#[derive(serde::Deserialize)]
#[serde(rename_all = "snake_case")]
enum SettingsRemoval {
    BackupSchedule,
    RevokedDevice,
}

// A tray action can hide and reopen the main window while a GTK prompt
// is still open. Never hold the lifecycle mutex across a native UI call.
fn removal_context(window: &tauri::WebviewWindow) -> Option<u64> {
    if !storage::trusted(window) || !window.is_visible().ok()? {
        return None;
    }
    let state = window.state::<Backend>();
    let pending = state.pending_lifecycle.lock().ok()?;
    pending
        .is_none()
        .then(|| state.next_lifecycle.load(Ordering::Relaxed))
}

// The dialog plugin replaces window.confirm with an async function. Keep
// confirmation in the trusted host and expose only these fixed prompts.
#[tauri::command]
async fn confirm_settings_removal(window: tauri::WebviewWindow, action: SettingsRemoval) -> bool {
    let Some(context) = removal_context(&window) else {
        return false;
    };
    let chinese = window.state::<Backend>().chinese.load(Ordering::Acquire);
    let message = match (action, chinese) {
        (SettingsRemoval::BackupSchedule, true) => "停止这个备份计划？现有归档会保留。",
        (SettingsRemoval::BackupSchedule, false) => {
            "Remove this schedule and keep its existing archives?"
        }
        (SettingsRemoval::RevokedDevice, true) => {
            "删除这条已吊销设备记录？设备上的笔记仍会保留，重新登录后记录会再次出现。"
        }
        (SettingsRemoval::RevokedDevice, false) => {
            "Remove this revoked device record? Notes on the device remain. Signing in again makes the record visible."
        }
    };
    tauri::async_runtime::spawn_blocking(move || {
        window
            .dialog()
            .message(message)
            .parent(&window)
            .buttons(MessageDialogButtons::OkCancel)
            .blocking_show()
            && removal_context(&window) == Some(context)
    })
    .await
    .unwrap_or(false)
}

fn reveal_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
    }
}

fn show_window(app: &tauri::AppHandle) {
    reveal_window(app);
    // Defer moving focus into the webview until activation settles. Moving focus
    // synchronously during show/unminimize is the trigger behind WebView2's
    // "IME composition window detaches to the screen origin" on window restore.
    let handle = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(80));
        if let Some(window) = handle.get_webview_window("main") {
            let _ = window.set_focus();
        }
    });
}

static NEXT_TRAY_DRAFT: AtomicU64 = AtomicU64::new(1);
static PENDING_TRAY_DRAFT: AtomicU64 = AtomicU64::new(0);

/// The frontend asks for native activation only while its originating tray
/// command still owns focus. Discard acknowledgements after blur or replacement.
#[tauri::command]
fn activate_draft_window(window: tauri::WebviewWindow, activation: u64) -> bool {
    window.label() == "main"
        && activation != 0
        && PENDING_TRAY_DRAFT
            .compare_exchange(activation, 0, Ordering::AcqRel, Ordering::Acquire)
            .is_ok()
        && window.is_visible().unwrap_or(false)
        && !window.is_minimized().unwrap_or(true)
        && window.set_focus().is_ok()
}

fn request_lifecycle(app: &tauri::AppHandle, desired: Lifecycle) {
    if app
        .try_state::<Arc<update::Updates>>()
        .is_some_and(|u| u.installing.load(Ordering::Acquire))
    {
        return;
    }
    let state = app.state::<Backend>();
    if !state.frontend_ready.load(Ordering::Acquire) {
        show_window(app);
        return;
    }
    let Ok(mut pending) = state.pending_lifecycle.lock() else {
        return;
    };
    // Serialize this check with installation reservation, not only the initial UI guard.
    if app
        .state::<Arc<update::Updates>>()
        .installing
        .load(Ordering::Acquire)
    {
        return;
    }
    if let Some((id, kind)) = *pending {
        let _ = app.emit_to("main", "memo-lifecycle", json!({ "id": id, "kind": kind }));
        show_window(app);
        return;
    }
    let id = state.next_lifecycle.fetch_add(1, Ordering::Relaxed);
    let lifecycle = if !state.tray_available {
        Lifecycle::Quit
    } else {
        desired
    };
    *pending = Some((id, lifecycle));
    if app
        .emit_to(
            "main",
            "memo-lifecycle",
            json!({ "id": id, "kind": lifecycle }),
        )
        .is_err()
    {
        *pending = None;
    }
}

#[tauri::command]
fn frontend_ready(state: State<'_, Backend>) {
    state.frontend_ready.store(true, Ordering::Release);
}

/// Keyboard equivalent of clicking the window close button: reuse the exact
/// `CloseRequested` lifecycle path without widening the frontend's window permissions.
#[tauri::command]
fn request_hide(app: tauri::AppHandle) {
    request_lifecycle(&app, Lifecycle::Hide);
}

#[tauri::command]
fn finish_lifecycle(
    app: tauri::AppHandle,
    state: State<'_, Backend>,
    id: u64,
    saved: bool,
) -> Result<(), String> {
    let mut pending = state
        .pending_lifecycle
        .lock()
        .map_err(|_| "窗口操作未完成。")?;
    let Some((expected, action)) = *pending else {
        return Ok(());
    };
    if expected != id {
        return Err("窗口操作已过期。".into());
    }
    *pending = None;
    if !saved {
        drop(pending);
        show_window(&app);
        return Ok(());
    }
    // The frontend has acknowledged the latest buffer's actual database commit.
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.invoke(json!({ "action": "foreground", "active": false }).to_string());
    });
    match action {
        Lifecycle::Hide => {
            if let Some(window) = app.get_webview_window("main") {
                window.hide().map_err(|_| "窗口隐藏失败。")?;
            }
        }
        Lifecycle::Quit => app.exit(0),
    }
    Ok(())
}

#[tauri::command]
fn open_external(app: tauri::AppHandle, url: String) -> Result<(), String> {
    if !(url.starts_with("https://") || url.starts_with("http://"))
        || url.chars().any(char::is_control)
        || url.contains(' ')
    {
        return Err("仅允许打开 HTTP 或 HTTPS 链接。".into());
    }
    app.opener()
        .open_url(url, None::<&str>)
        .map_err(|_| "无法打开系统浏览器。".into())
}

/// Same-directory hard-link publishes an already-synced file atomically without overwriting.
fn publish_new_file(target: &Path, bytes: &[u8]) -> Result<(), String> {
    publish_new_file_from(target, |output| output.write_all(bytes))
}

fn publish_new_file_from(
    target: &Path,
    write: impl FnOnce(&mut fs::File) -> std::io::Result<()>,
) -> Result<(), String> {
    let parent = target.parent().ok_or("请选择有效的导出目录。")?;
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|_| "无法创建导出文件。")?
        .as_nanos();
    let temporary = parent.join(format!(
        ".djhx-export-{}-{stamp}-{}",
        std::process::id(),
        COUNTER.fetch_add(1, Ordering::Relaxed)
    ));
    let mut created = false;
    let operation = || -> std::io::Result<()> {
        let mut options = OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temporary)?;
        created = true;
        write(&mut file)?;
        file.sync_all()?;
        drop(file);
        fs::hard_link(&temporary, target)?;
        Ok(())
    };
    let result = operation();
    if created {
        let _ = fs::remove_file(temporary);
    }
    result.map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => {
            "目标文件已存在，请使用新的文件名；已有文件未改动。".into()
        }
        std::io::ErrorKind::PermissionDenied => "没有权限写入所选目录，请重新选择。".into(),
        _ => "导出文件写入失败，请检查磁盘空间及目录是否支持原子创建。".into(),
    })
}

fn choose_and_save(
    app: &tauri::AppHandle,
    name: &str,
    extension: &str,
    bytes: &[u8],
) -> Result<Option<String>, String> {
    let Some(path) = choose_export_path(app, name, extension)? else {
        return Ok(None);
    };
    publish_new_file(&path, bytes)?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

fn choose_export_path(
    app: &tauri::AppHandle,
    name: &str,
    extension: &str,
) -> Result<Option<PathBuf>, String> {
    let chosen = app
        .dialog()
        .file()
        .set_title(if app.state::<Backend>().chinese.load(Ordering::Acquire) {
            brand::NAME_ZH
        } else {
            brand::NAME_EN
        })
        .set_file_name(name)
        .add_filter(extension, &[extension])
        .blocking_save_file();
    chosen
        .map(|file| file.into_path().map_err(|_| "请选择本地文件路径。".into()))
        .transpose()
}

#[tauri::command]
async fn export_notes(
    app: tauri::AppHandle,
    state: State<'_, Backend>,
    profile_id: String,
    include_deleted: bool,
    deleted_only: bool,
) -> Result<Option<String>, String> {
    let core = state.core.clone();
    let chinese = state.chinese.load(Ordering::Acquire);
    tauri::async_runtime::spawn_blocking(move || {
        let response = core.invoke(json!({ "action": "attachment_editor_anchor", "profile_id": profile_id }).to_string());
        let anchor: Value = serde_json::from_str(&response).map_err(|_| "EXPORT_INVALID")?;
        let request = json!({"profile_id":profile_id,"selection_revision":anchor["data"]["selection_revision"],
            "include_deleted":include_deleted,"deleted_only":deleted_only});
        export_attachment_job(&app, &core, request, chinese, true)
    }).await.map_err(|_| "EXPORT_FAILED".to_string())?
}

/// Reads only a user-selected local file, with a raw bound before JSON/base64 allocation.
#[tauri::command]
async fn pick_markdown(app: tauri::AppHandle) -> Result<Option<Value>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let Some(chosen) = app.dialog().file().add_filter("Markdown", &["md", "MD", "Md", "mD"]).blocking_pick_file() else { return Ok(None); };
        let path = chosen.into_path().map_err(|_| "IMPORT_READ_FAILED")?;
        let mut bytes = Vec::new();
        fs::File::open(&path).map_err(|_| "IMPORT_READ_FAILED")?.take(2 * 1_048_576 + 4).read_to_end(&mut bytes).map_err(|_| "IMPORT_READ_FAILED")?;
        if bytes.len() > 2 * 1_048_576 + 3 { return Err("NOTE_TOO_LARGE".into()); }
        Ok(Some(json!({"filename":path.file_name().and_then(|n|n.to_str()).unwrap_or(""),"bytes_base64":BASE64_STANDARD.encode(bytes)})))
    }).await.map_err(|_| "IMPORT_READ_FAILED".to_owned())?
}

#[tauri::command]
async fn rescue_text(app: tauri::AppHandle, content: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        choose_and_save(&app, "memo-rescue.md", "md", content.as_bytes())
    })
    .await
    .map_err(|_| "救援导出未完成。".to_string())?
}

/// Packages one editor snapshot. No byte payload enters the WebView.
#[tauri::command]
async fn export_local_note(
    app: tauri::AppHandle,
    state: State<'_, Backend>,
    request_json: String,
) -> Result<Option<String>, String> {
    let core = state.core.clone();
    let chinese = state.chinese.load(Ordering::Acquire);
    tauri::async_runtime::spawn_blocking(move || {
        let request: Value = serde_json::from_str(&request_json).map_err(|_| "EXPORT_INVALID")?;
        export_attachment_job(&app, &core, request, chinese, false)
    })
    .await
    .map_err(|_| "EXPORT_FAILED".to_string())?
}

fn export_attachment_job(
    app: &tauri::AppHandle,
    core: &MemoApp,
    mut request: Value,
    chinese: bool,
    note_set: bool,
) -> Result<Option<String>, String> {
    request
        .as_object_mut()
        .ok_or("EXPORT_INVALID")?
        .insert("text_only".into(), false.into());
    let prepare = |request: &Value| {
        if note_set {
            core.prepare_note_set_export(request.to_string())
        } else {
            core.prepare_local_note_export(request.to_string())
        }
        .map_err(|_| {
            if chinese {
                "无法导出所选笔记。"
            } else {
                "The selected notes could not be exported."
            }
        })
    };
    let mut result = prepare(&request)?;
    if result.job.is_none() {
        let count = result.missing.len();
        let message = if result.over_budget {
            if chinese {
                "图片总大小超过 128 MiB。可以取消，或仅导出文字和附件清单。".to_owned()
            } else {
                "Images exceed 128 MiB. Cancel, or export text with an attachment manifest."
                    .to_owned()
            }
        } else if chinese {
            format!("有 {count} 张图片不可用。可以取消并重试，或仅导出文字和附件清单。")
        } else {
            format!(
                "{count} images are unavailable. Cancel to retry, or export text with an attachment manifest."
            )
        };
        let (export, cancel) = if chinese {
            ("仅导出文字", "取消")
        } else {
            ("Export text only", "Cancel")
        };
        if !app
            .dialog()
            .message(message)
            .buttons(MessageDialogButtons::OkCancelCustom(
                export.into(),
                cancel.into(),
            ))
            .blocking_show()
        {
            return Ok(None);
        }
        request["text_only"] = true.into();
        result = prepare(&request)?;
    }
    let job = result.job.ok_or("EXPORT_FAILED")?;
    let Some(path) =
        choose_export_path(app, &result.filename, if result.zip { "zip" } else { "md" })?
    else {
        return Ok(None);
    };
    publish_new_file_from(&path, |output| {
        loop {
            let bytes = job.read_chunk().map_err(std::io::Error::other)?;
            if bytes.is_empty() {
                return Ok(());
            }
            output.write_all(&bytes)?;
        }
    })?;
    Ok(Some(path.to_string_lossy().into_owned()))
}

/// Saves the captured Markdown bytes through the existing new-file safety boundary.
#[tauri::command]
async fn export_note(app: tauri::AppHandle, content: String) -> Result<Option<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let filename = djhx_memo_core::markdown_export_filename(content.clone());
        choose_and_save(&app, &filename, "md", content.as_bytes())
    })
    .await
    .map_err(|_| "导出任务未完成。".to_string())?
}

/// Read the desktop's preference, independently of our explicitly themed GTK/WebKit window.
/// GTK3 matchMedia may stay light on GNOME even when the portal reports prefer-dark.
#[cfg(target_os = "linux")]
fn parse_portal_color_scheme(value: &str) -> Option<bool> {
    let tokens: Vec<_> = value
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|token| !token.is_empty())
        .collect();
    let pair = tokens.windows(2).find(|pair| pair[0] == "uint32")?;
    match pair[1] {
        "1" => Some(true),
        "2" => Some(false),
        _ => None,
    }
}
#[cfg(target_os = "linux")]
fn read_system_appearance() -> Option<bool> {
    let portal = std::process::Command::new("gdbus")
        .args([
            "call",
            "--timeout",
            "1",
            "--session",
            "--dest",
            "org.freedesktop.portal.Desktop",
            "--object-path",
            "/org/freedesktop/portal/desktop",
            "--method",
            "org.freedesktop.portal.Settings.Read",
            "org.freedesktop.appearance",
            "color-scheme",
        ])
        .output()
        .ok();
    if let Some(output) = portal.filter(|output| output.status.success())
        && let Some(dark) = parse_portal_color_scheme(&String::from_utf8_lossy(&output.stdout))
    {
        return Some(dark);
    }
    let output = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "color-scheme"])
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    match String::from_utf8_lossy(&output.stdout).trim() {
        "'prefer-dark'" => Some(true),
        "'default'" | "'prefer-light'" => Some(false),
        _ => None,
    }
}
#[cfg(not(target_os = "linux"))]
fn read_system_appearance() -> Option<bool> {
    None
}
#[tauri::command]
async fn system_appearance() -> Option<bool> {
    tauri::async_runtime::spawn_blocking(read_system_appearance)
        .await
        .ok()
        .flatten()
}

#[cfg(target_os = "linux")]
fn tray_host_available() -> bool {
    // gdbus is supplied by libglib2.0-bin. Missing/unknown hosts mean normal window mode.
    std::process::Command::new("gdbus")
        .args([
            "call",
            "--timeout",
            "1",
            "--session",
            "--dest",
            "org.kde.StatusNotifierWatcher",
            "--object-path",
            "/StatusNotifierWatcher",
            "--method",
            "org.freedesktop.DBus.Properties.Get",
            "org.kde.StatusNotifierWatcher",
            "IsStatusNotifierHostRegistered",
        ])
        .output()
        .map(|result| {
            result.status.success() && String::from_utf8_lossy(&result.stdout).contains("true")
        })
        .unwrap_or(false)
}
#[cfg(not(target_os = "linux"))]
fn tray_host_available() -> bool {
    true
}

fn report_startup_error(app: &tauri::AppHandle) {
    let handle = app.clone();
    app.dialog()
        .message("无法打开本机存储。请检查目录权限、原磁盘和引导文件。\n\nCould not open local storage. Check directory permissions, the original drive, and bootstrap files.")
        .show(move |_| handle.exit(1));
}

fn open_native_window(
    app: &tauri::AppHandle,
    paths: djhx_memo_core::StoragePaths,
    id: String,
    window_config: tauri::utils::config::WindowConfig,
    launch: Option<uuid::Uuid>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(target_os = "linux")]
    if !update::linux::may_open(app, &paths, &id) {
        return Ok(());
    }
    djhx_memo_core::prepare_storage(paths.clone(), id.clone())?;
    let effective =
        djhx_memo_core::storage_locations::effective_storage_paths(paths.clone(), id.clone())?;
    let webview_data = Path::new(&effective.cache).join("webview");
    djhx_memo_core::private_directory(&webview_data)?;
    let core = MemoApp::open_native(
        paths.clone(),
        id.clone(),
        Box::new(SystemCredentials(id.clone())),
        cfg!(debug_assertions),
    )?;
    app.manage(storage::BootstrapPaths(paths.clone()));
    app.manage(effective.clone());
    let preferences = djhx_memo_core::NativePreferences::new(effective);
    #[cfg(any(windows, target_os = "linux"))]
    let window_config = {
        let mut config = window_config;
        let display = preferences.presentation().ok();
        let theme = display.as_ref().map_or("system", |p| p.theme.as_str());
        config.background_color = Some(window_background::initial(theme));
        #[cfg(windows)]
        {
            // Seed WebView2's preferred colour scheme before the document's
            // color-scheme meta tag and matchMedia can observe the host default.
            config.theme = match theme {
                "dark" => Some(tauri::Theme::Dark),
                "light" => Some(tauri::Theme::Light),
                _ => None,
            };
        }
        config
    };
    app.manage(preferences);
    let target = update::target(&id);
    let supports_updates = matches!(target, "windows-x86_64-nsis" | "linux-x86_64-deb");
    let updates = djhx_memo_core::UpdateService::new(
        paths,
        target.into(),
        env!("CARGO_PKG_VERSION").into(),
        0,
        id.clone(),
    );
    let navigation = djhx_memo_core::desktop_handoff::recover(
        &app.state::<storage::BootstrapPaths>().0,
        &id,
        env!("CARGO_PKG_VERSION"),
        launch,
    )
    .and_then(|recovery| {
        let matched = recovery.version == env!("CARGO_PKG_VERSION");
        let status: Value =
            serde_json::from_str(&updates.finish_installation(recovery.version, matched)).ok()?;
        (matched && status["phase"] == "completed")
            .then_some(recovery.navigation)
            .flatten()
    });
    let updates = Arc::new(update::Updates::new(updates, navigation));
    app.manage(updates.clone());
    let open = MenuItem::with_id(app, "open", "Open main window", true, None::<&str>)?;
    let create = MenuItem::with_id(app, "new", "New note", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sync now (local only)", false, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &create, &sync, &quit])?;
    let mut tray = TrayIconBuilder::with_id("memo")
        .menu(&menu)
        .tooltip(
            app.config()
                .product_name
                .as_deref()
                .unwrap_or(brand::NAME_EN),
        )
        .show_menu_on_left_click(false)
        .on_tray_icon_event(|tray, event| {
            let app = tray.app_handle();
            let Some(state) = app.try_state::<Backend>() else {
                return;
            };
            let Some(window) = app.get_webview_window("main") else {
                return;
            };
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                if state.pending_lifecycle.lock().map_or(true, |p| p.is_some()) {
                    return;
                }
                let now = std::time::Instant::now();
                let Ok(mut last) = state.last_left_click.lock() else {
                    return;
                };
                // One physical double-click must not hide then immediately reopen.
                if last
                    .is_some_and(|v| now.duration_since(v) < std::time::Duration::from_millis(600))
                {
                    return;
                }
                *last = Some(now);
                drop(last);
                if window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true) {
                    request_lifecycle(app, Lifecycle::Hide);
                } else {
                    show_window(app);
                }
            }
        })
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "new" => {
                reveal_window(app);
                let id = NEXT_TRAY_DRAFT.fetch_add(1, Ordering::Relaxed);
                PENDING_TRAY_DRAFT.store(id, Ordering::Release);
                let _ = app.emit_to("main", "memo-new", id);
            }
            "sync" => {
                let _ = app.emit_to("main", "memo-sync", ());
            }
            "quit" => request_lifecycle(app, Lifecycle::Quit),
            _ => {}
        });
    if let Some(icon) = tray_brand::image(app) {
        tray = tray.icon(icon);
    }
    let tray_available = tray.build(app).is_ok() && tray_host_available();
    if tray_available {
        tray_brand::watch(app.clone());
    }
    app.manage(attachment::Preview::default());
    app.manage(note_copy::Copies::default());
    app.manage(paste::Paste::default());
    app.manage(Backend {
        last_left_click: Mutex::new(None),
        core,
        tray_available,
        next_lifecycle: AtomicU64::new(1),
        pending_lifecycle: Mutex::new(None),
        sync_item: sync,
        open_item: open,
        create_item: create,
        quit_item: quit,
        chinese: AtomicBool::new(false),
        account_active: AtomicBool::new(false),
        frontend_ready: AtomicBool::new(false),
    });
    updates.start(app.clone(), supports_updates);
    let window = tauri::WebviewWindowBuilder::from_config(app, &window_config)?
        .data_directory(webview_data)
        .on_page_load(|window, payload| {
            if matches!(payload.event(), tauri::webview::PageLoadEvent::Started) {
                window.state::<attachment::Preview>().new_page();
            }
        })
        .build()?;
    #[cfg(target_os = "linux")]
    image_drop::install(&window)?;
    #[cfg(not(target_os = "linux"))]
    drop(window);
    Ok(())
}

fn main() {
    let args: Vec<_> = std::env::args_os()
        .skip(1)
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    let launch = update::handoff::launch_id(&args);
    #[cfg(target_os = "linux")]
    if let Some(id) = launch
        && !update::linux::wait_for_exit(id)
    {
        // Never race the previous instance for its data locks.
        return;
    }
    let mut context = tauri::generate_context!();
    let config = context.config_mut();
    if cfg!(debug_assertions) && config.identifier == djhx_memo_core::APPLICATION_ID {
        config.identifier.push_str(".debug");
    }
    let id = config.identifier.clone();
    let mut window_config = config.app.windows[0].clone();
    config.app.windows[0].create = false;
    window_config.create = true;
    tauri::Builder::default()
        .register_asynchronous_uri_scheme_protocol("djhx-image", attachment::respond)
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            show_window(app)
        }))
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .setup(move |app| {
            let handle = app.handle().clone();
            let paths = match storage::resolve(&handle, &id) {
                Ok(paths) => paths,
                Err(_) => {
                    report_startup_error(&handle);
                    return Ok(());
                }
            };
            let bootstrap = Path::new(&paths.state).join("bootstrap/context.json");
            let has_context = match bootstrap.symlink_metadata() {
                Ok(_) => true,
                Err(error) if error.kind() == std::io::ErrorKind::NotFound => false,
                Err(_) => {
                    report_startup_error(&handle);
                    return Ok(());
                }
            };
            let open = move |handle: tauri::AppHandle| {
                if open_native_window(&handle, paths.clone(), id.clone(), window_config,launch).is_err() {
                    tauri::async_runtime::spawn_blocking(move || {
                        let report = storage::inspection_message(paths, id, false);
                        let handle_for_exit = handle.clone();
                        handle.dialog().message(format!(
                            "无法打开本机存储。请保全原文件。\nCould not open local storage. Preserve the original files.\n\n{report}"
                        )).show(move |_| handle_for_exit.exit(1));
                    });
                }
            };
            if has_context {
                open(handle);
            } else {
                let resume = handle.clone();
                handle.dialog()
                    .message("创建本机数据目录？请先保全旧客户端的数据。此位置若无既有引导记录，将建立新的更新安全基线。\n\nCreate local storage? Keep your previous app data first. Without an existing context this starts a new update security baseline.")
                    .buttons(MessageDialogButtons::OkCancel)
                    .show(move |confirmed| {
                        if confirmed {
                            let on_main = resume.clone();
                            let _ = resume.run_on_main_thread(move || open(on_main));
                        } else {
                            resume.exit(0);
                        }
                    });
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            #[cfg(target_os="linux")]
            if window.label()=="main" && matches!(event,tauri::WindowEvent::Destroyed)
                && let Some(updates)=window.try_state::<Arc<update::Updates>>() {
                updates.release_export(None);
            }
            if window.label() == "main" && matches!(event, tauri::WindowEvent::Focused(false)) {
                PENDING_TRAY_DRAFT.store(0, Ordering::Release);
            }
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                api.prevent_close();
                request_lifecycle(window.app_handle(), Lifecycle::Hide);
            }
        })
        .invoke_handler(tauri::generate_handler![
            core_invoke,
            runtime_info,
            confirm_settings_removal,
            finish_lifecycle,
            open_external,
            export_notes,
            rescue_text,
            export_note,
            export_local_note,
            note_copy::copy_begin,
            note_copy::copy_append,
            note_copy::copy_read,
            note_copy::copy_finish,
            pick_markdown,
            attachment::pick_local_image,
            attachment::attachment_action,
            #[cfg(target_os = "linux")]
            image_drop::insert_dropped_image,
            paste::begin_image_paste, paste::image_paste_chunk, paste::finish_image_paste, paste::abandon_image_paste,
            attachment::preview_page,
            attachment::prepare_local_images,
            frontend_ready,
            activate_draft_window,
            request_hide,
            set_presentation,
            storage::read_presentation,
            storage::write_presentation,
            storage::export_preferences,
            storage::import_preferences,
            storage::inspect_native_storage,
            storage::storage_overview,
            storage::open_storage_directory,
            storage::export_storage_manifest,
            storage::change_storage_directory,
            scheduled_backup::backup_schedule_status,
            scheduled_backup::configure_backup_schedule,
            scheduled_backup::delete_backup_schedule,
            scheduled_backup::scheduled_backup_ready,
            scheduled_backup::run_next_backup_schedule,
            storage_backup::write_dataset_backup,
            storage_backup::check_dataset_backup,
            storage_backup::cancel_dataset_backup,
            system_appearance
            ,update::update_invoke, update::handoff::begin_update_install,update::handoff::abandon_update_install,
            update::handoff::install_update, update::handoff::take_update_return,update::export_verified_update
        ])
        .run(context)
        .expect("DJHX Memo could not start. Check data-directory permissions and the system WebView. / 应用启动失败，请检查数据目录权限与 WebView。");
}

#[cfg(test)]
mod tests {
    #[cfg(target_os = "linux")]
    use super::parse_portal_color_scheme;
    use super::publish_new_file;
    use std::fs;

    #[cfg(target_os = "linux")]
    #[test]
    fn portal_settings_parse_nested_variants_without_using_the_current_window_theme() {
        assert_eq!(parse_portal_color_scheme("(<<uint32 1>>,)"), Some(true));
        assert_eq!(parse_portal_color_scheme("(<uint32 2>,)"), Some(false));
        assert_eq!(parse_portal_color_scheme("(<<uint32 0>>,)"), None);
        assert_eq!(parse_portal_color_scheme("(<<uint32 10>>,)"), None);
        assert_eq!(parse_portal_color_scheme("unavailable"), None);
    }

    #[test]
    fn exports_preserve_existing_files_and_leave_no_partial_temporary_file() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("memo-export-test-{}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let target = root.join("notes.zip");
        publish_new_file(&target, b"first committed archive").unwrap();
        assert!(publish_new_file(&target, b"replacement must not win").is_err());
        assert_eq!(fs::read(&target).unwrap(), b"first committed archive");
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        assert!(publish_new_file(&root.join("missing").join("notes.zip"), b"data").is_err());
        assert_eq!(fs::read_dir(&root).unwrap().count(), 1);
        fs::remove_dir_all(root).unwrap();
    }
}
