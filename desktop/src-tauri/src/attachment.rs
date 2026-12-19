//! Native picker plus one resource namespace for the active main-window preview.
use crate::Backend;
use djhx_memo_core::attachments::{
    AttachmentPreviewError, LocalPreviewObject, MAX_IMAGE_BATCH, open_local_image_input,
};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::http::{Method, Response};
use tauri::{AppHandle, Manager, State, UriSchemeContext, UriSchemeResponder, WebviewWindow, Wry};
use tauri_plugin_dialog::{DialogExt, FilePath};
use uuid::Uuid;

mod actions;
mod clipboard;

const ORIGIN: &str = if cfg!(windows) {
    "http://djhx-image.localhost/"
} else {
    "djhx-image://localhost/"
};

#[derive(Default)]
pub(super) struct Preview(Mutex<Frame>, Mutex<()>);

#[derive(Default)]
struct Frame {
    page: Uuid,
    request: u32,
    // Never reset this counter: clipboard and dialog tasks can outlive a page.
    serial: u64,
    objects: HashMap<String, std::sync::Arc<LocalPreviewObject>>,
}

impl Frame {
    fn new_page(&mut self) {
        self.page = Uuid::new_v4();
        self.request = 0;
        self.serial += 1;
        self.objects.clear();
    }

    fn begin(&mut self, page: &str, request: u32) -> Result<u64, &'static str> {
        if self.page.is_nil() || self.page.to_string() != page || request <= self.request {
            return Err("ATTACHMENT_STALE");
        }
        self.request = request;
        self.serial += 1;
        self.objects.clear();
        Ok(self.serial)
    }
}

impl Preview {
    // Only the native navigation hook rotates the namespace. A delayed IPC
    // from a previous page cannot reset the ordering of the current page.
    pub(super) fn new_page(&self) {
        if let Ok(mut frame) = self.0.lock() {
            frame.new_page();
        }
    }
}

#[tauri::command]
pub(super) fn preview_page(
    window: WebviewWindow,
    state: State<'_, Preview>,
) -> Result<String, &'static str> {
    if window.label() != "main" {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    let page = state.0.lock().map_err(|_| "ATTACHMENT_UNAVAILABLE")?.page;
    if page.is_nil() {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    Ok(page.to_string())
}

#[derive(serde::Serialize)]
pub(super) struct Node {
    start: u32,
    end: u32,
    alt: String,
    url: Option<String>,
    width: Option<u32>,
    height: Option<u32>,
}

#[tauri::command]
pub(super) async fn pick_local_image(
    app: AppHandle,
    window: WebviewWindow,
    state: State<'_, Backend>,
    request_json: String,
) -> Result<Option<String>, &'static str> {
    if window.label() != "main" {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    let core = state.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let files = app
            .dialog()
            .file()
            .add_filter("JPEG / PNG", &["jpg", "jpeg", "png", "JPG", "JPEG", "PNG"])
            .blocking_pick_files();
        Ok(open_selection(files)?
            .map(|inputs| core.insert_local_images_from(&request_json, inputs)))
    })
    .await
    .map_err(|_| "ATTACHMENT_READ_FAILED")?
}

// Only open paths supplied by the native dialog. Keep the handles in
// selection order so a failed open cannot commit part of the batch.
fn open_selection(
    files: Option<Vec<FilePath>>,
) -> Result<Option<Vec<std::fs::File>>, &'static str> {
    let Some(files) = files.filter(|files| !files.is_empty()) else {
        return Ok(None);
    };
    if files.len() > MAX_IMAGE_BATCH {
        return Err("ATTACHMENT_BATCH_LIMIT");
    }
    files
        .into_iter()
        .map(|file| {
            let path = file.into_path().map_err(|_| "ATTACHMENT_READ_FAILED")?;
            open_local_image_input(&path).map_err(|_| "ATTACHMENT_READ_FAILED")
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

#[tauri::command]
pub(super) async fn prepare_local_images(
    window: WebviewWindow,
    app: AppHandle,
    page: String,
    serial: u32,
    request_json: Option<String>,
) -> Result<Vec<Node>, &'static str> {
    if window.label() != "main" {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    let operation = {
        let state = app.state::<Preview>();
        let mut frame = state.0.lock().map_err(|_| "ATTACHMENT_UNAVAILABLE")?;
        frame.begin(&page, serial)?
    };
    let Some(request_json) = request_json else {
        return Ok(Vec::new());
    };
    let core = app.state::<Backend>().core.clone();
    let nodes =
        tauri::async_runtime::spawn_blocking(move || core.prepare_local_preview(&request_json))
            .await
            .map_err(|_| "ATTACHMENT_UNAVAILABLE")?
            .map_err(|_| "ATTACHMENT_UNAVAILABLE")?;
    let state = app.state::<Preview>();
    let mut frame = state.0.lock().map_err(|_| "ATTACHMENT_UNAVAILABLE")?;
    if frame.serial != operation {
        return Err("ATTACHMENT_STALE");
    }
    Ok(nodes
        .into_iter()
        .map(|node| {
            let (url, width, height) = match node.object {
                Some(grant) => {
                    let key = Uuid::new_v4().to_string();
                    let (width, height) = grant.dimensions();
                    frame.objects.insert(key.clone(), grant);
                    (Some(format!("{ORIGIN}{key}")), Some(width), Some(height))
                }
                None => (None, None, None),
            };
            Node {
                start: node.start,
                end: node.end,
                alt: node.alt,
                url,
                width,
                height,
            }
        })
        .collect())
}

/// Resolve only a live main-window preview capability. Bytes and destination
/// paths never cross the JS boundary, including on cancellation or failure.
#[tauri::command]
pub(super) async fn attachment_action(
    window: WebviewWindow,
    url: String,
    action: actions::Action,
) -> Result<actions::Receipt, &'static str> {
    if window.label() != "main" {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    tauri::async_runtime::spawn_blocking(move || actions::run(window, &url, action))
        .await
        .map_err(|_| "ATTACHMENT_UNAVAILABLE")?
}

pub(super) fn respond(
    ctx: UriSchemeContext<'_, Wry>,
    request: tauri::http::Request<Vec<u8>>,
    responder: UriSchemeResponder,
) {
    if ctx.webview_label() != "main"
        || *request.method() != Method::GET
        || request.uri().query().is_some()
    {
        responder.respond(empty(404));
        return;
    }
    let Some(key) = request
        .uri()
        .path()
        .strip_prefix('/')
        .filter(|v| v.len() == 36)
    else {
        responder.respond(empty(404));
        return;
    };
    let app = ctx.app_handle().clone();
    let current = app.state::<Preview>().0.lock().ok().and_then(|frame| {
        frame
            .objects
            .get(key)
            .cloned()
            .map(|obj| (frame.serial, obj))
    });
    let Some((serial, object)) = current else {
        responder.respond(empty(404));
        return;
    };
    tauri::async_runtime::spawn_blocking(move || {
        let result = app.state::<Backend>().core.read_preview_object(&object);
        let preview = app.state::<Preview>();
        let Ok(frame) = preview.0.lock() else {
            responder.respond(empty(404));
            return;
        };
        if frame.serial != serial {
            responder.respond(empty(404));
            return;
        }
        let response = match result {
            Ok(image) => Response::builder()
                .status(200)
                .header("Cache-Control", "no-store")
                .header("X-Content-Type-Options", "nosniff")
                .header("Content-Type", image.mime)
                .body(image.bytes)
                .unwrap_or_else(|_| empty(500)),
            Err(AttachmentPreviewError::Busy) => empty(429),
            _ => empty(404),
        };
        responder.respond(response);
    });
}

fn empty(status: u16) -> Response<Vec<u8>> {
    Response::builder()
        .status(status)
        .header("Cache-Control", "no-store")
        .body(Vec::new())
        .expect("fixed HTTP response values")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn new_page_restarts_request_order_but_revokes_old_operations() {
        let preview = Preview::default();
        preview.new_page();
        let mut frame = preview.0.lock().unwrap();
        let first = frame.page.to_string();
        let pending = frame.begin(&first, 10).unwrap();
        assert_eq!(frame.begin(&first, 10), Err("ATTACHMENT_STALE"));
        assert_eq!(frame.begin(&first, 8), Err("ATTACHMENT_STALE"));
        frame.new_page();
        let second = frame.page.to_string();
        assert_ne!(first, second);
        let current = frame.begin(&second, 1).unwrap();
        assert!(current > pending);
        assert_eq!(frame.begin(&first, 11), Err("ATTACHMENT_STALE"));
        assert_eq!(frame.serial, current);
        drop(frame);
        assert!(actions::check(&preview, pending).is_err());
        assert!(actions::check(&preview, current).is_ok());
    }

    #[test]
    fn picker_keeps_dialog_order_and_never_accepts_a_partial_selection() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a.png");
        let b = dir.path().join("b.jpg");
        std::fs::write(&a, b"1").unwrap();
        std::fs::write(&b, b"2").unwrap();
        let a = FilePath::Path(a);
        let b = FilePath::Path(b);
        assert!(open_selection(None).unwrap().is_none());
        assert!(open_selection(Some(Vec::new())).unwrap().is_none());
        assert_eq!(
            open_selection(Some(vec![b.clone(); 10])).unwrap_err(),
            "ATTACHMENT_BATCH_LIMIT"
        );
        let missing = FilePath::Path(dir.path().join("missing.png"));
        assert_eq!(
            open_selection(Some(vec![a.clone(), missing])).unwrap_err(),
            "ATTACHMENT_READ_FAILED"
        );
        let files = open_selection(Some(vec![b.clone(), a, b]))
            .unwrap()
            .unwrap();
        let mut contents = Vec::new();
        for mut file in files {
            file.read_to_end(&mut contents).unwrap();
        }
        assert_eq!(contents, b"212");
    }
}
