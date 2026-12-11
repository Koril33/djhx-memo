use super::*;
use crate::attachments::ImageReference;
use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io::{Seek, Write};
use std::sync::{Arc, atomic::AtomicBool};
use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};

const PAYLOAD_LIMIT: u64 = 128 * 1024 * 1024;
const EXPORT_CHUNK: usize = 64 * 1024;

/// Export metadata and an optional unlinked file. A full export with missing
/// bytes returns only its report; it never issues an incomplete artifact.
#[derive(uniffi::Record)]
pub struct LocalExport {
    /// Suggested, non-authoritative file name.
    pub filename: String,
    /// Attachment mode (ZIP) or legacy Markdown file.
    pub zip: bool,
    /// Distinct objects known missing in the fixed snapshot.
    pub missing: Vec<String>,
    /// The referenced objects explicitly omitted in text-only mode.
    pub omitted: Vec<String>,
    /// Set when a complete ZIP would exceed its declared budget.
    pub over_budget: bool,
    /// Single-consumer native reader, if export was successful.
    pub job: Option<Arc<LocalExportJob>>,
}

/// Reasons an export job could not be prepared or read.
#[derive(Debug, uniffi::Error)]
pub enum LocalExportError {
    /// The scope or Markdown snapshot was stale or invalid.
    Invalid,
    /// Another export job is unresolved.
    Busy,
    /// Storage or archive generation failed.
    Failed,
}

impl std::fmt::Display for LocalExportError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Invalid => "EXPORT_INVALID",
            Self::Busy => "EXPORT_BUSY",
            Self::Failed => "EXPORT_FAILED",
        })
    }
}
impl std::error::Error for LocalExportError {}

struct ExportSlot(Arc<AtomicBool>);
impl Drop for ExportSlot {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}

/// Sequential, bounded reader for one native destination. The private
/// temporary file is released at EOF, `discard` or handle drop.
#[derive(uniffi::Object)]
pub struct LocalExportJob {
    reader: Mutex<Option<(File, ExportSlot)>>,
}

#[uniffi::export]
impl LocalExportJob {
    /// Read the next chunk; an empty result marks end of the stream.
    pub fn read_chunk(&self) -> std::result::Result<Vec<u8>, LocalExportError> {
        let mut reader = self.reader.lock().map_err(|_| LocalExportError::Failed)?;
        let Some((file, _)) = reader.as_mut() else {
            return Ok(Vec::new());
        };
        let mut bytes = vec![0; EXPORT_CHUNK];
        match file.read(&mut bytes) {
            Ok(n) => {
                bytes.truncate(n);
                if n == 0 {
                    reader.take();
                }
                Ok(bytes)
            }
            Err(_) => {
                reader.take();
                Err(LocalExportError::Failed)
            }
        }
    }

    /// Close a canceled or failed job and discard pending bytes.
    pub fn discard(&self) {
        if let Ok(mut reader) = self.reader.lock() {
            reader.take();
        }
    }
}

#[uniffi::export]
impl MemoApp {
    /// Prepare a copy of the editor buffer with the selected profile's
    /// verified objects. Existing notes must carry their saved generation;
    /// the buffer itself need not be saved. No path is taken from this payload.
    pub fn prepare_local_note_export(
        &self,
        request: String,
    ) -> std::result::Result<LocalExport, LocalExportError> {
        self.inner.prepare_note_export(&request)
    }

    /// Prepare the selected space's note set or trash as a native ZIP job.
    pub fn prepare_note_set_export(
        &self,
        request: String,
    ) -> std::result::Result<LocalExport, LocalExportError> {
        self.inner.prepare_note_set_export(&request)
    }
}

type ExportResult<T> = std::result::Result<T, LocalExportError>;

struct ExportNote {
    file: String,
    content: String,
    metadata: Value,
    refs: Vec<ImageReference>,
}

impl Engine {
    fn prepare_note_export(&self, request: &str) -> ExportResult<LocalExport> {
        use LocalExportError::{Busy, Failed, Invalid};
        let _active = self.activity.enter().map_err(|_| Busy)?;
        if request.len() > MAX_CONTENT * 6 + 4096 {
            return Err(Invalid);
        }
        let request: Value = serde_json::from_str(request).map_err(|_| Invalid)?;
        let value = |name: &str| request[name].as_str().ok_or(Invalid);
        let profile = value("profile_id")?;
        let selection = value("selection_revision")?.parse().map_err(|_| Invalid)?;
        let source = value("content")?;
        if source.len() > MAX_CONTENT {
            return Err(Invalid);
        }
        let text_only = request["text_only"].as_bool().ok_or(Invalid)?;
        let requested_note = match (
            request["id"].as_str(),
            request["expected_generation"].as_str(),
        ) {
            (None, None) => None,
            (Some(note), Some(generation)) if valid_id(note) => {
                Some((note, counter(generation).map_err(|_| Invalid)?))
            }
            _ => return Err(Invalid),
        };
        self.image_export_work
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| Busy)?;
        let slot = ExportSlot(self.image_export_work.clone());
        let refs = image_references(source).map_err(|_| Invalid)?;
        let mut planned = BTreeMap::new();
        let mut deleted = false;
        let mut conflict_record = None;
        let note_id;
        let source_kind;
        {
            let (_selection, source_profile) = self
                .check_image_selection(profile, selection)
                .map_err(|_| Invalid)?;
            source_kind = source_profile.kind.clone();
            let db = self.open_db(&source_profile).map_err(|_| Failed)?;
            let tx = db.unchecked_transaction().map_err(|_| Failed)?;
            if let Some((note, generation)) = requested_note {
                let n = db::note(&tx, note).map_err(|_| Invalid)?;
                if n.generation != generation
                    || matches!(n.purge_state.as_str(), "pending" | "purged")
                {
                    return Err(Invalid);
                }
                deleted = n.deleted;
                conflict_record = n.conflict;
                note_id = note.to_owned();
            } else {
                note_id = id();
            }
            for digest in refs
                .iter()
                .map(|r| r.digest.as_str())
                .collect::<BTreeSet<_>>()
            {
                planned.insert(digest.to_owned(), object(&tx, digest).map_err(|_| Failed)?);
            }
            // Exact file-generation leases are logical: this branch never
            // deletes or rewrites a published generation. Revisit before GC.
            tx.commit().map_err(|_| Failed)?;
        }
        let zip = !refs.is_empty();
        let filename = if zip {
            "djhx-memo-note.zip".into()
        } else {
            markdown_export_filename(source.into())
        };
        let note = ExportNote {
            file: "note.md".into(),
            content: source.into(),
            metadata: json!({"id":note_id,"file":"note.md","title":title(source),"deleted":deleted,"conflict":conflict_record}),
            refs,
        };
        self.write_export(
            profile,
            selection,
            &source_kind,
            vec![note],
            planned,
            text_only,
            LocalExport {
                filename,
                zip,
                missing: Vec::new(),
                omitted: Vec::new(),
                over_budget: false,
                job: None,
            },
            slot,
        )
    }

    fn prepare_note_set_export(&self, request: &str) -> ExportResult<LocalExport> {
        use LocalExportError::{Busy, Failed, Invalid};
        let _active = self.activity.enter().map_err(|_| Busy)?;
        if request.len() > 4096 {
            return Err(Invalid);
        }
        let request: Value = serde_json::from_str(request).map_err(|_| Invalid)?;
        let profile = request["profile_id"].as_str().ok_or(Invalid)?;
        let selection = request["selection_revision"]
            .as_str()
            .and_then(|s| s.parse().ok())
            .ok_or(Invalid)?;
        let text_only = request["text_only"].as_bool().ok_or(Invalid)?;
        let include_deleted = request["include_deleted"].as_bool().ok_or(Invalid)?;
        let deleted_only = request["deleted_only"].as_bool().ok_or(Invalid)?;
        self.image_export_work
            .compare_exchange(false, true, Ordering::Acquire, Ordering::Relaxed)
            .map_err(|_| Busy)?;
        let slot = ExportSlot(self.image_export_work.clone());
        let (guard, source_profile) = self
            .check_image_selection(profile, selection)
            .map_err(|_| Invalid)?;
        drop(guard);
        let db = self.open_db(&source_profile).map_err(|_| Failed)?;
        let tx = db.unchecked_transaction().map_err(|_| Failed)?;
        let mut rows = export_note_rows(&tx, include_deleted, deleted_only).map_err(|_| Failed)?;
        let mut planned = BTreeMap::new();
        let mut notes = Vec::new();
        for note in rows.drain(..) {
            let file = format!("{}.md", note.id);
            let refs = image_references(&note.content).map_err(|_| Invalid)?;
            for r in &refs {
                if let std::collections::btree_map::Entry::Vacant(entry) =
                    planned.entry(r.digest.clone())
                {
                    entry.insert(object(&tx, &r.digest).map_err(|_| Failed)?);
                }
            }
            let metadata = json!({"id":note.id,"file":file,"title":title(&note.content),"deleted":note.deleted,"conflict":note.conflict});
            notes.push(ExportNote {
                file,
                content: note.content,
                metadata,
                refs,
            });
        }
        tx.commit().map_err(|_| Failed)?;
        let filename = format!(
            "djhx-memo-{}.zip",
            chrono::Utc::now().format("%Y%m%d-%H%M%S")
        );
        self.write_export(
            profile,
            selection,
            &source_profile.kind,
            notes,
            planned,
            text_only,
            LocalExport {
                filename,
                zip: true,
                missing: Vec::new(),
                omitted: Vec::new(),
                over_budget: false,
                job: None,
            },
            slot,
        )
    }

    #[allow(clippy::too_many_arguments)]
    fn write_export(
        &self,
        profile: &str,
        selection: u64,
        source_kind: &str,
        notes: Vec<ExportNote>,
        planned: BTreeMap<String, Option<Object>>,
        text_only: bool,
        mut outcome: LocalExport,
        slot: ExportSlot,
    ) -> ExportResult<LocalExport> {
        use LocalExportError::{Failed, Invalid};
        let file = tempfile::tempfile_in(&self.root).map_err(|_| Failed)?;
        let mut file = if !outcome.zip {
            let mut file = file;
            file.write_all(notes[0].content.as_bytes())
                .map_err(|_| Failed)?;
            file
        } else {
            let total = planned
                .values()
                .flatten()
                .map(|o| u64::from(o.size))
                .sum::<u64>();
            if total > PAYLOAD_LIMIT && !text_only {
                outcome.over_budget = true;
                return Ok(outcome);
            }
            let mut archive = ZipWriter::new(file);
            let options =
                SimpleFileOptions::default().compression_method(CompressionMethod::Stored);
            let mut included = BTreeMap::new();
            let mut entries = Vec::new();
            let mut remaining = PAYLOAD_LIMIT;
            let has_refs = !planned.is_empty();
            for (digest, storage) in &planned {
                let Some(storage) = storage else {
                    outcome.missing.push(format!("sha256:{digest}"));
                    continue;
                };
                let extension = match storage.mime.as_str() {
                    "image/jpeg" => "jpg",
                    "image/png" => "png",
                    _ => return Err(Failed),
                };
                // Only verified absences are 'missing'; anything not inspected
                // once the text-only scan exhausts its budget is 'omitted'.
                if u64::from(storage.size) > remaining {
                    outcome.omitted.push(format!("sha256:{digest}"));
                    continue;
                }
                remaining -= u64::from(storage.size);
                let Ok(bytes) = storage.read(
                    &self
                        .dataset
                        .space_dir_for(source_kind, self.profile_key(profile)),
                    digest,
                ) else {
                    outcome.missing.push(format!("sha256:{digest}"));
                    continue;
                };
                if text_only {
                    outcome.omitted.push(format!("sha256:{digest}"));
                    continue;
                }
                let path = format!("attachments/{digest}.{extension}");
                archive.start_file(&path, options).map_err(|_| Failed)?;
                archive.write_all(&bytes).map_err(|_| Failed)?;
                entries.push(json!({"digest":format!("sha256:{digest}"),"file":path,"mime":storage.mime,"size":storage.size}));
                included.insert(digest.as_str(), path);
            }
            if !text_only && !outcome.missing.is_empty() {
                if source_kind == "account" {
                    let (_guard, selected) = self
                        .check_image_selection(profile, selection)
                        .map_err(|_| Invalid)?;
                    let mut db = self.open_db(&selected).map_err(|_| Failed)?;
                    let tx = db
                        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                        .map_err(|_| Failed)?;
                    if super::enabled(&tx).map_err(|_| Failed)? {
                        let mut queued = 0;
                        for digest in &outcome.missing {
                            if super::enqueue_download(&tx, digest.trim_start_matches("sha256:"))
                                .map_err(|_| Failed)?
                            {
                                queued += 1;
                                if queued == 64 {
                                    break;
                                }
                            }
                        }
                        tx.commit().map_err(|_| Failed)?;
                        self.wake_attachments();
                    }
                }
                return Ok(outcome);
            }
            let mut metadata = Vec::with_capacity(notes.len());
            let mut origins: BTreeMap<&str, BTreeSet<&str>> = BTreeMap::new();
            for note in &notes {
                let markdown = rewrite(&note.content, &note.refs, &included)?;
                archive
                    .start_file(&note.file, options)
                    .map_err(|_| Failed)?;
                archive.write_all(markdown.as_bytes()).map_err(|_| Failed)?;
                for r in &note.refs {
                    origins.entry(&r.digest).or_default().insert(&note.file);
                }
                metadata.push(&note.metadata);
            }
            let report = |digests: &[String]| {
                digests
                    .iter()
                    .map(|d| json!({"digest":d,"note_files":origins[d.trim_start_matches("sha256:")]}))
                    .collect::<Vec<_>>()
            };
            let mut manifest = json!({"format_version":1,"exported_at":now(),"source_kind":source_kind,"notes":metadata});
            if has_refs {
                manifest["format_version"] = 2.into();
                manifest["attachments"] = entries.into();
                manifest["missing_attachments"] = report(&outcome.missing).into();
                manifest["omitted_attachments"] = report(&outcome.omitted).into();
            }
            archive
                .start_file("manifest.json", options)
                .map_err(|_| Failed)?;
            serde_json::to_writer_pretty(&mut archive, &manifest).map_err(|_| Failed)?;
            archive.finish().map_err(|_| Failed)?
        };
        file.rewind().map_err(|_| Failed)?;
        let _selected = self
            .check_image_selection(profile, selection)
            .map_err(|_| Invalid)?;
        outcome.job = Some(Arc::new(LocalExportJob {
            reader: Mutex::new(Some((file, slot))),
        }));
        Ok(outcome)
    }
}

fn rewrite(
    source: &str,
    refs: &[ImageReference],
    included: &BTreeMap<&str, String>,
) -> ExportResult<String> {
    let mut copy = String::with_capacity(source.len());
    let mut cursor = 0;
    for r in refs {
        let Some(destination) = included.get(r.digest.as_str()) else {
            continue;
        };
        copy.push_str(
            source
                .get(cursor..r.source.start)
                .ok_or(LocalExportError::Failed)?,
        );
        // Rewrite this occurrence, not its reference definition: a regular
        // link can share that definition and must not acquire a new target.
        let original = source
            .get(r.source.clone())
            .ok_or(LocalExportError::Failed)?;
        if let Some(label) = proven_label(original, r) {
            copy.push_str(label);
        } else {
            copy.push_str("![");
            escape_label(&mut copy, &r.alt);
            copy.push(']');
        }
        copy.push('(');
        copy.push_str(destination);
        if !r.title.is_empty() {
            copy.push_str(" \"");
            escape_label(&mut copy, &r.title);
            copy.push('"');
        }
        copy.push(')');
        cursor = r.source.end;
    }
    copy.push_str(source.get(cursor..).ok_or(LocalExportError::Failed)?);
    Ok(copy)
}

// Keep original formatting when we can prove the span is a complete label;
// otherwise use the parser's visible label, not a guess at a destination offset.
fn proven_label<'a>(node: &'a str, reference: &ImageReference) -> Option<&'a str> {
    let tail = node.strip_prefix("![")?;
    let mut depth = 1;
    let mut escaped = false;
    for (i, byte) in tail.bytes().enumerate() {
        if escaped {
            escaped = false;
            continue;
        }
        match byte {
            b'\\' => escaped = true,
            b'[' => depth += 1,
            b']' => {
                depth -= 1;
                if depth == 0 {
                    let label = &node[..i + 3];
                    let synthetic = format!("{label}({PREFIX}{})", reference.digest);
                    let proof = image_references(&synthetic).ok()?;
                    return (proof.len() == 1
                        && proof[0].source == (0..synthetic.len())
                        && proof[0].alt == reference.alt)
                        .then_some(label);
                }
            }
            _ => {}
        }
    }
    None
}

fn escape_label(output: &mut String, value: &str) {
    for c in value.chars() {
        if c.is_ascii_punctuation() {
            output.push('\\');
        }
        output.push(if matches!(c, '\r' | '\n') { ' ' } else { c });
    }
}
