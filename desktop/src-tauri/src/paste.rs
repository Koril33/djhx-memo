//! Paste and drop deliver a WebView File. Stream only its bytes to a single
//! anonymous file without accepting filesystem paths from the frontend.
use crate::Backend;
use std::{
    fs::File,
    io::{Seek, Write},
    sync::Mutex,
};
use tauri::{
    State, WebviewWindow,
    ipc::{InvokeBody, Request},
};
use uuid::Uuid;
const MAX: u64 = 64 << 20;
const FAILED: &str = "ATTACHMENT_READ_FAILED";
struct Stage {
    id: String,
    file: File,
    size: u64,
    written: u64,
}
#[derive(Default)]
pub(super) struct Paste(Mutex<Option<Stage>>);

#[tauri::command]
pub(super) fn begin_image_paste(
    window: WebviewWindow,
    state: State<Paste>,
    size: u64,
    dropped: Option<bool>,
) -> Result<String, &'static str> {
    if window.label() != "main" {
        return Err(FAILED);
    }
    // A trusted DOM drop can land on a visible editor while the file manager
    // still owns focus. No clipboard or local path is read by this command.
    let available = if dropped == Some(true) {
        window.is_visible().unwrap_or(false) && !window.is_minimized().unwrap_or(true)
    } else {
        window.is_focused().unwrap_or(false)
    };
    if !available {
        return Err(FAILED);
    }
    if !(1..=MAX).contains(&size) {
        return Err("ATTACHMENT_INPUT_TOO_LARGE");
    }
    let id = Uuid::new_v4().to_string();
    *state.0.lock().map_err(|_| FAILED)? = Some(Stage {
        id: id.clone(),
        file: tempfile::tempfile().map_err(|_| FAILED)?,
        size,
        written: 0,
    });
    Ok(id)
}
#[tauri::command]
pub(super) fn image_paste_chunk(
    window: WebviewWindow,
    state: State<Paste>,
    request: Request<'_>,
) -> Result<(), &'static str> {
    let InvokeBody::Raw(data) = request.body() else {
        return Err(FAILED);
    };
    if window.label() != "main" || data.is_empty() || data.len() > 65536 {
        return Err(FAILED);
    }
    let id = request
        .headers()
        .get("x-paste-id")
        .and_then(|v| v.to_str().ok())
        .ok_or(FAILED)?;
    let mut lock = state.0.lock().map_err(|_| FAILED)?;
    let s = lock.as_mut().filter(|s| s.id == id).ok_or(FAILED)?;
    if s.written + data.len() as u64 > s.size {
        return Err(FAILED);
    };
    s.file.write_all(data).map_err(|_| FAILED)?;
    s.written += data.len() as u64;
    Ok(())
}
#[tauri::command]
pub(super) fn abandon_image_paste(window: WebviewWindow, state: State<Paste>, id: String) {
    if window.label() == "main"
        && let Ok(mut lock) = state.0.lock()
        && lock.as_ref().is_some_and(|s| s.id == id)
    {
        *lock = None;
    }
}
#[tauri::command]
pub(super) async fn finish_image_paste(
    window: WebviewWindow,
    state: State<'_, Paste>,
    backend: State<'_, Backend>,
    id: String,
    request_json: String,
) -> Result<String, &'static str> {
    if window.label() != "main" {
        return Err(FAILED);
    };
    let mut s = {
        let mut lock = state.0.lock().map_err(|_| FAILED)?;
        if lock
            .as_ref()
            .is_none_or(|s| s.id != id || s.size != s.written)
        {
            return Err(FAILED);
        };
        lock.take().ok_or(FAILED)?
    };
    let core = backend.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        s.file.rewind().map_err(|_| FAILED)?;
        Ok(core.insert_local_image_from(&request_json, s.file))
    })
    .await
    .map_err(|_| FAILED)?
}
