use crate::{Result, storage::Session, writing::read_bytes};
use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};
use std::{fs::File, io::Write, path::Path};
use uuid::Uuid;

pub fn import(session: &Session, path: &Path) -> Result<Value> {
    let bytes = read_bytes(File::open(path).map_err(|_| "IMPORT_OPEN_FAILED")?)?;
    session.call(
        json!({"action":"import_markdown","request_id":Uuid::new_v4().to_string(),
        "filename":path.file_name().and_then(|n|n.to_str()).ok_or("INVALID_FILENAME")?,
        "bytes_base64":BASE64_STANDARD.encode(bytes)}),
    )
}

pub fn export(
    session: &Session,
    id: Option<&str>,
    path: &Path,
    include_deleted: bool,
    deleted_only: bool,
    text_only: bool,
) -> Result<Value> {
    let anchor = session.call(json!({"action":"attachment_editor_anchor"}))?;
    let mut req = json!({"profile_id":session.space,"selection_revision":anchor["selection_revision"],"text_only":text_only,
        "include_deleted":include_deleted,"deleted_only":deleted_only});
    let prepared = if let Some(id) = id {
        let note = session.note(id)?;
        req["id"] = json!(id);
        req["expected_generation"] = note["generation"].clone();
        req["content"] = note["content"].clone();
        session.app.prepare_local_note_export(req.to_string())
    } else {
        session.app.prepare_note_set_export(req.to_string())
    }
    .map_err(|e| e.to_string())?;
    let Some(job) = prepared.job else {
        return Ok(json!({"ok":false, "error":{"code":"EXPORT_INCOMPLETE"},
            "missing":prepared.missing, "over_budget":prepared.over_budget,
            "hint":"完整导出未生成文件。补齐图片后重试，或显式传 --text-only 仅导出文字。"}));
    };
    let parent = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut file = tempfile::NamedTempFile::new_in(parent).map_err(|_| "EXPORT_CREATE_FAILED")?;
    loop {
        let bytes = job.read_chunk().map_err(|_| "EXPORT_READ_FAILED")?;
        if bytes.is_empty() {
            break;
        }
        file.write_all(&bytes).map_err(|_| "EXPORT_WRITE_FAILED")?;
    }
    file.as_file()
        .sync_all()
        .map_err(|_| "EXPORT_WRITE_FAILED")?;
    file.persist_noclobber(path).map_err(|e| {
        if e.error.kind() == std::io::ErrorKind::AlreadyExists {
            "OUTPUT_EXISTS"
        } else {
            "EXPORT_WRITE_FAILED"
        }
    })?;
    Ok(
        json!({"output":path,"format":if prepared.zip{"zip"}else{"markdown"},"omitted":prepared.omitted,"missing":prepared.missing}),
    )
}
