//! Native picker plus one resource namespace for the active main-window preview.
use crate::Backend;
use djhx_memo_core::attachments::{AttachmentPreviewError, LocalPreviewObject};
use std::collections::HashMap;
use std::sync::Mutex;
use tauri::http::{Method, Response};
use tauri::{AppHandle, Manager, State, UriSchemeContext, UriSchemeResponder, WebviewWindow, Wry};
use tauri_plugin_dialog::DialogExt;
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
    serial: u32,
    objects: HashMap<String, std::sync::Arc<LocalPreviewObject>>,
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
        let Some(file) = app
            .dialog()
            .file()
            .add_filter("JPEG / PNG", &["jpg", "jpeg", "png", "JPG", "JPEG", "PNG"])
            .blocking_pick_file()
        else {
            return Ok(None);
        };
        let path = file.into_path().map_err(|_| "ATTACHMENT_READ_FAILED")?;
        Ok(Some(
            core.insert_local_image_from_path(&request_json, &path),
        ))
    })
    .await
    .map_err(|_| "ATTACHMENT_READ_FAILED")?
}

#[tauri::command]
pub(super) async fn prepare_local_images(
    window: WebviewWindow,
    app: AppHandle,
    serial: u32,
    request_json: Option<String>,
) -> Result<Vec<Node>, &'static str> {
    if window.label() != "main" {
        return Err("ATTACHMENT_UNAVAILABLE");
    }
    {
        let state = app.state::<Preview>();
        let mut frame = state.0.lock().map_err(|_| "ATTACHMENT_UNAVAILABLE")?;
        if serial <= frame.serial {
            return Ok(Vec::new());
        }
        frame.serial = serial;
        frame.objects.clear();
    }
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
    if frame.serial != serial {
        return Ok(Vec::new());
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
