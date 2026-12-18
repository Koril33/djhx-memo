//! One private, bounded job per main window. Only a native picker supplies
//! the output path. The WebView can neither select a path nor reopen a file.
use super::{Backend, choose_export_path, publish_new_file_from};
use djhx_memo_core::attachments::LocalExportJob;
use std::{
    fs::File,
    io::{Seek, Write},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tauri::{AppHandle, Manager, State, WebviewWindow};
use uuid::Uuid;
type Fallible<T> = Result<T, &'static str>;
const FAILED: &str = "EXPORT_FAILED";
const STALE: &str = "EXPORT_INVALID";
const LIMIT: u64 = 144 * 1024 * 1024;
#[derive(Default)]
pub(super) struct Copies(Mutex<Option<Job>>);
struct Job {
    id: String,
    ownership: (String, String),
    created: Instant,
    file: File,
    reader: Option<Arc<LocalExportJob>>,
}
fn current(app: &AppHandle, owner: &(String, String)) -> Fallible<()> {
    let result: serde_json::Value = serde_json::from_str(&app.state::<Backend>().core.invoke(
        serde_json::json!({"action":"attachment_editor_anchor","profile_id":owner.0}).to_string(),
    ))
    .map_err(|_| STALE)?;
    if result["data"]["selection_revision"] != owner.1 {
        return Err(STALE);
    }
    Ok(())
}
fn check(job: &Job, id: &str) -> Fallible<()> {
    if job.id != id || job.created.elapsed() > Duration::from_secs(600) {
        Err(STALE)
    } else {
        Ok(())
    }
}
#[tauri::command]
pub(super) async fn copy_begin(
    window: WebviewWindow,
    app: AppHandle,
    profile_id: String,
    selection_revision: String,
    with_images: bool,
    request_json: String,
) -> Fallible<String> {
    if window.label() != "main" {
        return Err(STALE);
    }
    tauri::async_runtime::spawn_blocking(move || {
        let ownership = (profile_id, selection_revision);
        current(&app, &ownership)?;
        let reader = if with_images {
            let v: serde_json::Value = serde_json::from_str(&request_json).map_err(|_| STALE)?;
            if v["profile_id"] != ownership.0 || v["selection_revision"] != ownership.1 {
                return Err(STALE);
            }
            let export = app
                .state::<Backend>()
                .core
                .prepare_local_note_export(request_json)
                .map_err(|_| FAILED)?;
            if export.zip {
                Some(export.job.ok_or("COPY_MISSING")?)
            } else {
                None
            }
        } else {
            None
        };
        let file = tempfile::tempfile().map_err(|_| FAILED)?;
        let id = Uuid::new_v4().to_string();
        current(&app, &ownership)?;
        *app.state::<Copies>().0.lock().map_err(|_| FAILED)? = Some(Job {
            id: id.clone(),
            created: Instant::now(),
            ownership,
            file,
            reader,
        });
        Ok(id)
    })
    .await
    .map_err(|_| FAILED)?
}
#[tauri::command]
pub(super) fn copy_read(
    app: AppHandle,
    id: String,
    jobs: State<Copies>,
) -> Fallible<tauri::ipc::Response> {
    let mut locked = jobs.0.lock().map_err(|_| FAILED)?;
    let job = locked.as_mut().ok_or(STALE)?;
    check(job, &id)?;
    current(&app, &job.ownership)?;
    let data = if let Some(reader) = &job.reader {
        reader.read_chunk().map_err(|_| FAILED)?
    } else {
        Vec::new()
    };
    if data.is_empty() {
        job.reader = None
    }
    Ok(tauri::ipc::Response::new(data))
}
#[tauri::command]
pub(super) fn copy_append(
    app: AppHandle,
    request: tauri::ipc::Request<'_>,
    jobs: State<Copies>,
) -> Fallible<()> {
    let id = request
        .headers()
        .get("x-copy-id")
        .and_then(|v| v.to_str().ok())
        .ok_or(STALE)?;
    let tauri::ipc::InvokeBody::Raw(bytes) = request.body() else {
        return Err(STALE);
    };
    let mut locked = jobs.0.lock().map_err(|_| FAILED)?;
    let job = locked.as_mut().ok_or(STALE)?;
    check(job, id)?;
    current(&app, &job.ownership)?;
    if bytes.len() > 65536
        || job.file.stream_position().map_err(|_| FAILED)? + bytes.len() as u64 > LIMIT
    {
        return Err(FAILED);
    }
    job.file.write_all(bytes).map_err(|_| FAILED)
}
#[tauri::command]
pub(super) async fn copy_finish(
    app: AppHandle,
    id: String,
    extension: Option<String>,
) -> Fallible<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        // Keep the job cancellable while a native dialog is open. A later
        // export or closing the panel invalidates it before any publication.
        let jobs = app.state::<Copies>();
        {
            let mut slot = jobs.0.lock().map_err(|_| FAILED)?;
            let job = slot.as_ref().filter(|j| j.id == id).ok_or(STALE)?;
            if extension.is_none() {
                *slot = None;
                return Ok(false);
            }
            check(job, &id)?;
            current(&app, &job.ownership)?;
        }
        let ext = extension.ok_or(STALE)?;
        if !matches!(ext.as_str(), "txt" | "md" | "zip" | "png" | "pdf") {
            return Err(STALE);
        }
        let picked = choose_export_path(&app, &format!("note.{ext}"), &ext);
        let mut job = {
            let mut slot = jobs.0.lock().map_err(|_| FAILED)?;
            if slot.as_ref().is_none_or(|j| j.id != id) {
                return Err(STALE);
            }
            slot.take().ok_or(STALE)?
        };
        let Some(path) = picked.map_err(|_| FAILED)? else {
            return Ok(false);
        };
        check(&job, &id)?;
        current(&app, &job.ownership)?;
        job.file.rewind().map_err(|_| FAILED)?;
        publish_new_file_from(&path, |out| {
            std::io::copy(&mut job.file, out)?;
            current(&app, &job.ownership).map_err(std::io::Error::other)
        })
        .map_err(|_| FAILED)?;
        Ok(true)
    })
    .await
    .map_err(|_| FAILED)?
}
