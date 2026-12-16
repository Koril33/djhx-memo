//! Stream WebView Files into anonymous files in delivery order. Never accept
//! a filesystem path from the frontend or buffer the batch in memory.
use crate::Backend;
use djhx_memo_core::attachments::MAX_IMAGE_BATCH;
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
    pending: std::vec::IntoIter<u64>,
    remaining: u64,
    files: Vec<File>,
}

impl Stage {
    fn new(sizes: Vec<u64>, dropped: bool) -> Result<Self, &'static str> {
        if sizes.len() > MAX_IMAGE_BATCH {
            return Err("ATTACHMENT_BATCH_LIMIT");
        }
        if sizes.is_empty() || (!dropped && sizes.len() != 1) {
            return Err(FAILED);
        }
        if sizes.iter().any(|size| !(1..=MAX).contains(size)) {
            return Err("ATTACHMENT_INPUT_TOO_LARGE");
        }
        Ok(Self {
            id: Uuid::new_v4().to_string(),
            pending: sizes.into_iter(),
            remaining: 0,
            files: Vec::new(),
        })
    }

    // The WebView sends one file at a time. A chunk never straddles a file
    // boundary, so a short read cannot silently shift the next input.
    fn append(&mut self, data: &[u8]) -> Result<(), &'static str> {
        if data.is_empty() || data.len() > 65536 {
            return Err(FAILED);
        }
        if self.remaining == 0 {
            self.remaining = self.pending.next().ok_or(FAILED)?;
            self.files.push(tempfile::tempfile().map_err(|_| FAILED)?);
        }
        if data.len() as u64 > self.remaining {
            return Err(FAILED);
        }
        self.files
            .last_mut()
            .ok_or(FAILED)?
            .write_all(data)
            .map_err(|_| FAILED)?;
        self.remaining -= data.len() as u64;
        Ok(())
    }

    fn into_inputs(mut self) -> Result<Vec<File>, &'static str> {
        if self.remaining != 0 || self.pending.len() != 0 {
            return Err(FAILED);
        }
        for file in &mut self.files {
            file.rewind().map_err(|_| FAILED)?;
        }
        Ok(self.files)
    }
}

#[derive(Default)]
pub(super) struct Paste(Mutex<Option<Stage>>);

impl Paste {
    fn begin(&self, sizes: Vec<u64>, dropped: bool) -> Result<String, &'static str> {
        let stage = Stage::new(sizes, dropped)?;
        let id = stage.id.clone();
        *self.0.lock().map_err(|_| FAILED)? = Some(stage);
        Ok(id)
    }

    fn append(&self, id: &str, data: &[u8]) -> Result<(), &'static str> {
        let mut slot = self.0.lock().map_err(|_| FAILED)?;
        let stage = slot.as_mut().filter(|s| s.id == id).ok_or(FAILED)?;
        let result = stage.append(data);
        if result.is_err() {
            // A failed write may be partial. Revoke the whole grant so no
            // retry or delayed finish can commit stale or truncated files.
            *slot = None;
        }
        result
    }

    fn take(&self, id: &str) -> Result<Stage, &'static str> {
        self.0
            .lock()
            .map_err(|_| FAILED)?
            .take_if(|s| s.id == id)
            .ok_or(FAILED)
    }
}

#[tauri::command]
pub(super) fn begin_image_paste(
    window: WebviewWindow,
    state: State<Paste>,
    sizes: Vec<u64>,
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
    state.begin(sizes, dropped == Some(true))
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
    if window.label() != "main" {
        return Err(FAILED);
    }
    let id = request
        .headers()
        .get("x-paste-id")
        .and_then(|v| v.to_str().ok())
        .ok_or(FAILED)?;
    state.append(id, data)
}

#[tauri::command]
pub(super) fn abandon_image_paste(window: WebviewWindow, state: State<Paste>, id: String) {
    if window.label() == "main" {
        let _ = state.take(&id);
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
    let stage = state.take(&id)?;
    let core = backend.core.clone();
    tauri::async_runtime::spawn_blocking(move || {
        Ok(core.insert_local_images_from(&request_json, stage.into_inputs()?))
    })
    .await
    .map_err(|_| FAILED)?
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Read;

    #[test]
    fn drop_streams_ordered_chunks_and_rewinds_each_input() {
        let paste = Paste::default();
        let id = paste.begin(vec![65537, 2, 1], true).unwrap();
        paste.append(&id, &vec![1; 65536]).unwrap();
        for bytes in [b"a", b"b", b"c", b"d"] {
            paste.append(&id, bytes).unwrap();
        }
        let files = paste.take(&id).unwrap().into_inputs().unwrap();
        assert!(paste.take(&id).is_err());
        let contents: Vec<Vec<u8>> = files
            .into_iter()
            .map(|mut file| {
                let mut bytes = Vec::new();
                file.read_to_end(&mut bytes).unwrap();
                bytes
            })
            .collect();
        assert_eq!(
            contents,
            [
                [&vec![1; 65536][..], b"a"].concat(),
                b"bc".to_vec(),
                b"d".to_vec()
            ]
        );
    }

    #[test]
    fn count_and_size_limits_apply_before_any_file_is_created() {
        assert!(Stage::new(vec![MAX], false).is_ok());
        assert!(Stage::new(vec![1, 1], false).is_err());
        assert!(Stage::new(vec![], true).is_err());
        assert!(Stage::new(vec![1, 0], true).is_err());
        assert!(Stage::new(vec![MAX, MAX + 1], true).is_err());
        assert!(Stage::new(vec![MAX; 9], true).unwrap().files.is_empty());
        assert_eq!(
            Stage::new(vec![1; 10], true).err(),
            Some("ATTACHMENT_BATCH_LIMIT")
        );
    }

    #[test]
    fn stale_chunks_and_abandon_do_not_affect_a_later_transfer() {
        let paste = Paste::default();
        let first = paste.begin(vec![2, 1], true).unwrap();
        paste.append(&first, b"a").unwrap();
        let next = paste.begin(vec![1], false).unwrap();
        assert!(paste.append(&first, b"b").is_err());
        assert!(paste.take(&first).is_err());
        paste.append(&next, b"c").unwrap();
        assert_eq!(paste.take(&next).unwrap().into_inputs().unwrap().len(), 1);
    }

    #[test]
    fn invalid_or_incomplete_batch_cannot_yield_even_its_first_file() {
        let paste = Paste::default();
        for bytes in [vec![], vec![0; 65537], vec![1; 3]] {
            let id = paste.begin(vec![1, 2, 2], true).unwrap();
            paste.append(&id, b"a").unwrap();
            assert!(paste.append(&id, &bytes).is_err());
            assert!(paste.take(&id).is_err());
        }
        for sizes in [vec![1, 2], vec![2]] {
            let id = paste.begin(sizes, true).unwrap();
            paste.append(&id, b"a").unwrap();
            assert!(paste.take(&id).unwrap().into_inputs().is_err());
        }
        let id = paste.begin(vec![1], true).unwrap();
        paste.append(&id, b"a").unwrap();
        assert!(paste.append(&id, b"b").is_err());
        assert!(paste.take(&id).is_err());
    }
}
