use super::files::{Directory, Staged, read_full};
use super::references::{PREFIX, valid_digest};
use super::transfer::{check_pending_budget, enabled, enqueue_download, enqueue_upload};
use super::{ImageError, ImageMime, PreparedImage, image_references, prepare_image};
use crate::*;
use rusqlite::TransactionBehavior::Immediate;
use sha2::{Digest, Sha256};
use std::io::Read;

const MAX_INPUT: usize = 64 * 1024 * 1024;
const MAX_OUTPUT: usize = 3 * 1024 * 1024;
// Allows a 2560×1440 clipboard screenshot while retaining a hard working-set ceiling.
const DECODER_BUDGET: u64 = 160 * 1024 * 1024;
const MAX_NODES: usize = 100;

#[derive(Debug)]
struct Insertion {
    request: String,
    profile: String,
    selection: u64,
    note: Option<(String, i64)>,
    source: String,
    start: usize,
    end: usize,
}

fn invalid() -> AppError {
    AppError::new("INVALID_REQUEST", "图片编辑参数或位置无效")
}

fn conflict() -> AppError {
    AppError::new(
        "LOCAL_GENERATION_CONFLICT",
        "笔记已有新代次，请保留编辑内容",
    )
}

fn missing() -> AppError {
    AppError::new("ATTACHMENT_UNAVAILABLE", "图片在本机不可用")
}

fn classify(error: ImageError) -> AppError {
    let (code, message) = match error {
        ImageError::UnsupportedFormat | ImageError::UnsupportedColor => (
            "ATTACHMENT_UNSUPPORTED_FORMAT",
            "请选择支持的静态 JPEG 或 PNG 图片",
        ),
        ImageError::AnimatedUnsupported => (
            "ATTACHMENT_ANIMATED_UNSUPPORTED",
            "不支持动图，请转换为静态图片",
        ),
        ImageError::InputTooLarge => ("ATTACHMENT_INPUT_TOO_LARGE", "图片超过 64 MiB"),
        ImageError::DecodeBudgetExceeded => {
            ("ATTACHMENT_DECODE_BUDGET_EXCEEDED", "请缩小图片后重试")
        }
        ImageError::DecodeFailed => ("ATTACHMENT_DECODE_FAILED", "无法解码图片，请检查文件"),
        ImageError::OutputTooLarge => ("ATTACHMENT_OUTPUT_TOO_LARGE", "图片压缩后仍超过上限"),
        ImageError::EncodeFailed => ("ATTACHMENT_ENCODE_FAILED", "无法编码图片"),
    };
    AppError::new(code, message)
}

impl Insertion {
    fn parse(request: &Value) -> Result<Self> {
        let request_id = text(request, "request_id")?;
        let profile = text(request, "profile_id")?;
        let source = text(request, "source")?;
        let selection = text(request, "selection_revision")?
            .parse()
            .map_err(|_| invalid())?;
        let note_id = request["id"].as_str();
        let generation = request["expected_generation"].as_str();
        let note = match (note_id, generation) {
            (None, None) => None,
            (Some(id), Some(generation)) if valid_id(id) => {
                Some((id.to_owned(), counter(generation)?))
            }
            _ => return Err(invalid()),
        };
        let start = request["start"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        let end = request["end"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(invalid)?;
        if !valid_id(&request_id)
            || source.contains('\r')
            || source.len() > MAX_CONTENT
            || source.get(start..end).is_none()
        {
            return Err(invalid());
        }
        Ok(Self {
            request: request_id,
            profile,
            selection,
            note,
            source,
            start,
            end,
        })
    }

    fn with_image(&self, prepared: &PreparedImage) -> Result<String> {
        let node = format!(
            "![]({PREFIX}{}?h={}&w={})",
            prepared.digest, prepared.height, prepared.width
        );
        let start = self.start + if self.start == 0 { 0 } else { 2 };
        let end = start + node.len();
        let before = &self.source[..self.start];
        let after = &self.source[self.end..];
        let mut value = String::new();
        value.push_str(before);
        if !before.is_empty() {
            value.push_str("\n\n");
        }
        value.push_str(&node);
        if !after.is_empty() {
            value.push_str("\n\n");
        }
        value.push_str(after);
        let value = content(value)?;
        let refs = image_references(&value).map_err(|_| {
            AppError::new("ATTACHMENT_REFERENCE_LIMIT", "图片引用过多或正文过于复杂")
        })?;
        if refs.len() > MAX_NODES {
            return Err(AppError::new(
                "ATTACHMENT_REFERENCE_LIMIT",
                "每篇笔记最多可插入 100 处图片",
            ));
        }
        if !refs
            .iter()
            .any(|r| r.source == (start..end) && r.digest == prepared.digest)
        {
            return Err(AppError::new(
                "ATTACHMENT_INVALID_POSITION",
                "当前位置不能插入图片，请选择普通正文",
            ));
        }
        Ok(value)
    }
}

struct Receipt {
    fingerprint: String,
    note_id: String,
    generation: i64,
    may_shift_color: bool,
}

impl Receipt {
    fn find(db: &Connection, request: &str) -> Result<Option<Self>> {
        Ok(db.query_row(
            "SELECT fingerprint,note_id,generation,may_shift_color FROM attachment_insert_receipts WHERE request_id=?",
            [request],
            |r| Ok(Self { fingerprint: r.get(0)?, note_id: r.get(1)?, generation: r.get(2)?, may_shift_color: r.get(3)? }),
        ).optional()?)
    }

    fn current_note(&self, db: &Connection, account: bool) -> Result<Option<Value>> {
        match db::note(db, &self.note_id) {
            Ok(n) if n.generation == self.generation && !n.deleted && n.purge_state == "none" => {
                Ok(Some(n.view(account, db::blocked(db, &n.id))))
            }
            Ok(_) => Ok(None),
            Err(e) if e.code == "NOT_FOUND" => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug)]
pub(super) struct Object {
    pub(super) generation: String,
    pub(super) mime: String,
    pub(super) size: u32,
    pub(super) width: u32,
    pub(super) height: u32,
}

pub(super) fn object(db: &Connection, digest: &str) -> Result<Option<Object>> {
    Ok(db
        .query_row(
            "SELECT generation,mime,size,width,height FROM attachment_objects WHERE digest=?",
            [digest],
            |r| {
                Ok(Object {
                    generation: r.get(0)?,
                    mime: r.get(1)?,
                    size: r.get(2)?,
                    width: r.get(3)?,
                    height: r.get(4)?,
                })
            },
        )
        .optional()?)
}

impl Object {
    pub(super) fn publish(&self, db: &Connection, digest: &str) -> Result<()> {
        db.execute(
            "INSERT INTO attachment_objects VALUES(?1,?2,?3,?4,?5,?6)
             ON CONFLICT(digest) DO UPDATE SET generation=excluded.generation,mime=excluded.mime,
                  size=excluded.size,width=excluded.width,height=excluded.height",
            params![
                digest,
                self.generation,
                self.mime,
                self.size,
                self.width,
                self.height
            ],
        )?;
        Ok(())
    }

    pub(super) fn read(&self, root: &std::path::Path, digest: &str) -> Result<Vec<u8>> {
        let size = self.size as usize;
        if !valid_id(&self.generation) || !(1..=MAX_OUTPUT).contains(&size) {
            return Err(missing());
        }
        let dir = Directory::open(root, false).map_err(|_| missing())?;
        let file = dir
            .read(&format!("blob-{}", self.generation))
            .map_err(|_| missing())?;
        let bytes = read_full(file, size).map_err(|_| missing())?;
        if bytes.len() != size || format!("{:x}", Sha256::digest(&bytes)) != digest {
            return Err(missing());
        }
        Ok(bytes)
    }
}

/// Copies registered, verified generations into an unpublished recovery space.
pub(crate) fn preserve_space_files(
    db: &Connection,
    source: &std::path::Path,
    destination: &std::path::Path,
) -> Result<()> {
    let mut statement = db.prepare("SELECT digest FROM attachment_objects ORDER BY digest")?;
    let digests = statement.query_map([], |row| row.get::<_, String>(0))?;
    let directory = Directory::open(destination.parent().ok_or_else(missing)?, false)?;
    for digest in digests {
        let digest = digest?;
        let Some(meta) = object(db, &digest)? else {
            continue;
        };
        // A missing or corrupt object stays absent in the copy. The original
        // database and files remain available as evidence.
        let Ok(bytes) = meta.read(source, &digest) else {
            continue;
        };
        let mut file = directory.create(&format!("blob-{}", meta.generation))?;
        file.write_all(&bytes)?;
        file.sync_all()?;
    }
    directory.sync_names()?;
    Ok(())
}

/// Verified bytes from a saved local note's attachment reference.
#[derive(Debug, PartialEq, Eq, uniffi::Record)]
pub struct LocalImage {
    /// Encoded JPEG or PNG bytes, at most 3 MiB.
    pub bytes: Vec<u8>,
    /// Validated `image/jpeg` or `image/png`.
    pub mime: String,
    /// Encoded width in pixels.
    pub width: u32,
    /// Encoded height in pixels.
    pub height: u32,
}

/// One parser-authorized occurrence in the saved note, using UTF-16 offsets
/// for platform editors. A missing object still yields a placeholder node.
#[derive(uniffi::Record)]
pub struct LocalPreviewNode {
    /// Start offset, inclusive.
    pub start: u32,
    /// End offset, exclusive.
    pub end: u32,
    /// Plain-text alternative label.
    pub alt: String,
    /// Validated intrinsic width and height; zero while unpublished locally.
    pub width: u32,
    /// Pixel height, not an untrusted Markdown size hint.
    pub height: u32,
    /// Exact file generation and authorized snapshot, if bytes are registered.
    pub object: Option<std::sync::Arc<LocalPreviewObject>>,
}

/// Opaque native image authority. Platform code must further scope it to its
/// own active window and preview revision, never serializing it to Markdown.
#[derive(Clone, uniffi::Object)]
pub struct LocalPreviewObject {
    profile: String,
    selection: u64,
    note_id: String,
    note_generation: i64,
    digest: String,
    file_generation: Option<String>,
    width: u32,
    height: u32,
}

impl LocalPreviewObject {
    /// Bounded layout dimensions (not authorization and not decoded pixels).
    pub fn dimensions(&self) -> (u32, u32) {
        (self.width, self.height)
    }
}

/// Reasons a native frontend cannot obtain an image for the saved snapshot.
#[derive(Debug, uniffi::Error)]
pub enum AttachmentPreviewError {
    /// An image processing slot is active.
    Busy,
    /// The request is stale, does not refer to a current note image, or the bytes cannot be read.
    Unavailable,
}

impl std::fmt::Display for AttachmentPreviewError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Busy => "ATTACHMENT_BUSY",
            Self::Unavailable => "ATTACHMENT_UNAVAILABLE",
        })
    }
}
impl std::error::Error for AttachmentPreviewError {}

fn envelope(result: Result<Value>) -> String {
    match result {
        Ok(data) => json!({"ok":true,"data":data}).to_string(),
        Err(error) => json!({"ok":false,"error":error}).to_string(),
    }
}

/// Raw input from a trusted native adapter. Implementations must not call back
/// into the app while reading and may return at most the requested length.
#[uniffi::export(callback_interface)]
pub trait AttachmentInput: Send + Sync {
    /// Read up to `maximum` bytes. Empty means EOF; `None` means the read failed.
    fn read_chunk(&self, maximum: u32) -> Option<Vec<u8>>;
}

struct ChunkedInput(Box<dyn AttachmentInput>);
impl Read for ChunkedInput {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        let maximum = buf.len().min(64 * 1024);
        if maximum == 0 {
            return Ok(0);
        }
        let next = self
            .0
            .read_chunk(maximum as u32)
            .filter(|v| v.len() <= maximum)
            .ok_or_else(|| std::io::Error::from(std::io::ErrorKind::InvalidData))?;
        buf[..next.len()].copy_from_slice(&next);
        Ok(next.len())
    }
}

#[uniffi::export]
impl MemoApp {
    /// Inserts a bounded static image into the anchored local note/draft.
    /// `request` is the `insert_local_image` bridge payload without binary data.
    /// The returned JSON envelope contains the committed note and color warning.
    pub fn insert_local_image(&self, request: String, input: Box<dyn AttachmentInput>) -> String {
        self.insert_local_image_from(&request, ChunkedInput(input))
    }

    /// Reads binary bytes only for a valid reference in a saved local note at
    /// the supplied profile-selection and note generations. Does not fetch.
    pub fn read_local_image(
        &self,
        request: String,
    ) -> std::result::Result<LocalImage, AttachmentPreviewError> {
        if request.len() > 4096 {
            return Err(AttachmentPreviewError::Unavailable);
        }
        let request =
            serde_json::from_str(&request).map_err(|_| AttachmentPreviewError::Unavailable)?;
        self.inner
            .read_local_image(&request)
            .map_err(|e| match e.code.as_str() {
                "ATTACHMENT_BUSY" => AttachmentPreviewError::Busy,
                _ => AttachmentPreviewError::Unavailable,
            })
    }
}

#[uniffi::export]
impl MemoApp {
    /// Read bytes for the exact native grant, without accepting a platform path.
    pub fn read_local_preview_object(
        &self,
        grant: std::sync::Arc<LocalPreviewObject>,
    ) -> std::result::Result<LocalImage, AttachmentPreviewError> {
        self.read_preview_object(&grant)
    }

    /// Calculate authorized positions for a saved note without loading images.
    pub fn local_preview_nodes(
        &self,
        request: String,
    ) -> std::result::Result<Vec<LocalPreviewNode>, AttachmentPreviewError> {
        self.prepare_local_preview(&request)
    }
}

impl MemoApp {
    /// Native desktop equivalent of `insert_local_image`; input reads take
    /// place inside the core's update barrier and image working-set slot.
    pub fn insert_local_image_from(&self, request: &str, input: impl Read) -> String {
        envelope(self.inner.insert_image(request, input))
    }

    /// Native file-picker entry; the adapter must supply only the selected
    /// file, never a path provided by Markdown or a WebView request.
    pub fn insert_local_image_from_path(&self, request: &str, path: &std::path::Path) -> String {
        match super::files::open_input(path) {
            Ok(file) => self.insert_local_image_from(request, file),
            Err(_) => envelope(Err(AppError::new(
                "ATTACHMENT_READ_FAILED",
                "无法读取所选图片",
            ))),
        }
    }

    /// Prepare image occurrences in the current, saved local note. Does not
    /// load bytes. `request` carries profile, selection, note and generation.
    pub fn prepare_local_preview(
        &self,
        request: &str,
    ) -> std::result::Result<Vec<LocalPreviewNode>, AttachmentPreviewError> {
        if request.len() > 4096 {
            return Err(AttachmentPreviewError::Unavailable);
        }
        let request =
            serde_json::from_str(request).map_err(|_| AttachmentPreviewError::Unavailable)?;
        self.inner
            .prepare_local_preview(&request)
            .map_err(preview_error)
    }

    /// Read the exact generation in an opaque grant, fenced again by the
    /// current selection and saved note generation. Replacement revokes it.
    pub fn read_preview_object(
        &self,
        grant: &LocalPreviewObject,
    ) -> std::result::Result<LocalImage, AttachmentPreviewError> {
        let request = json!({"profile_id":grant.profile, "selection_revision":grant.selection.to_string(), "id":grant.note_id,
            "expected_generation":grant.note_generation.to_string(), "digest":grant.digest});
        self.inner
            .read_local_image_at_generation(&request, grant.file_generation.as_deref())
            .map_err(preview_error)
    }
}

fn preview_error(err: AppError) -> AttachmentPreviewError {
    match err.code.as_str() {
        "ATTACHMENT_BUSY" | "UPDATE_BUSY" => AttachmentPreviewError::Busy,
        _ => AttachmentPreviewError::Unavailable,
    }
}

impl Engine {
    pub(crate) fn local_image_usage(&self, profile: &Profile, selection: u64) -> Result<Value> {
        if (profile.kind != "local" && !(self.cli_mode && profile.kind == "account"))
            || profile.read_only
        {
            return Err(missing());
        }
        let db = self.open_db(profile)?;
        let mut stmt = db.prepare("SELECT generation,size FROM attachment_objects")?;
        let mut rows = stmt.query([])?;
        let mut dir = None;
        let mut bytes = 0u64;
        while let Some(row) = rows.next()? {
            let gen_id: String = row.get(0)?;
            let size = u64::try_from(row.get::<_, i64>(1)?).map_err(|_| missing())?;
            if !valid_id(&gen_id) {
                return Err(missing());
            }
            if dir.is_none() {
                dir = Some(
                    Directory::open(&self.dataset.space_dir(profile), false)
                        .map_err(|_| missing())?,
                )
            }
            let f = dir
                .as_ref()
                .ok_or_else(missing)?
                .read(&format!("blob-{gen_id}"))
                .map_err(|_| missing())?;
            if f.metadata().map_err(|_| missing())?.len() != size {
                return Err(missing());
            };
            bytes = bytes.checked_add(size).ok_or_else(missing)?;
        }
        if self.selection_revision.load(Ordering::Acquire) != selection {
            return Err(missing());
        };
        Ok(json!({"local_bytes":bytes}))
    }
    pub(crate) fn attachment_editor_anchor(&self, request: &Value) -> Result<Value> {
        let profile = text(request, "profile_id")?;
        let selection = self.selection_revision.load(Ordering::SeqCst);
        let _guard = self.check_image_selection(&profile, selection)?;
        Ok(json!({"selection_revision":selection.to_string()}))
    }

    pub(crate) fn local_image_receipt(&self, request: &Value) -> Result<Value> {
        let profile = text(request, "profile_id")?;
        let selection = text(request, "selection_revision")?
            .parse()
            .map_err(|_| invalid())?;
        let (_selection, profile) = self.check_image_selection(&profile, selection)?;
        let request_id = text(request, "request_id")?;
        if !valid_id(&request_id) {
            return Err(invalid());
        }
        let db = self.open_db(&profile)?;
        let tx = db.unchecked_transaction()?;
        let out = if let Some(receipt) = Receipt::find(&tx, &request_id)? {
            json!({"committed":true,"note":receipt.current_note(&tx, profile.kind=="account")?,"note_id":receipt.note_id,"generation":receipt.generation.to_string(),"may_shift_color":receipt.may_shift_color})
        } else {
            json!({"committed":false})
        };
        tx.commit()?;
        Ok(out)
    }

    pub(crate) fn retry_attachment_downloads(&self, request: &Value) -> Result<Value> {
        let profile = text(request, "profile_id")?;
        let selection = self.selection_revision.load(Ordering::Acquire);
        let (_guard, profile) = self.check_image_selection(&profile, selection)?;
        let db = self.open_db(&profile)?;
        if profile.kind != "account" || !enabled(&db)? {
            return Err(AppError::new(
                "ATTACHMENTS_NOT_AVAILABLE",
                "当前空间未启用图片传输",
            ));
        }
        super::resume_attachment_downloads(&db)?;
        self.wake_attachments();
        Ok(json!({"scheduled":true}))
    }

    fn check_image_selection(
        &self,
        profile: &str,
        selection: u64,
    ) -> Result<(MutexGuard<'_, Registry>, Profile)> {
        let registry = lock(&self.registry)?;
        if registry.selected != self.profile_key(profile)
            || self.selection_revision.load(Ordering::SeqCst) != selection
        {
            return Err(AppError::new("PROFILE_CHANGED", "空间已切换，未修改笔记"));
        }
        let selected = registry
            .profiles
            .iter()
            .find(|p| p.id == self.profile_key(profile))
            .cloned()
            .ok_or_else(invalid)?;
        if selected.kind == "account" && bootstrap::pending(&self.open_db(&selected)?)? {
            return Err(bootstrap::not_ready());
        }
        Ok((registry, selected))
    }

    fn insert_image(&self, request: &str, reader: impl Read) -> Result<Value> {
        let _activity = self.activity.enter()?;
        // Request JSON contains at most one note plus JSON string escaping.
        if request.len() > 6 * MAX_CONTENT + 4096 {
            return Err(invalid());
        }
        let edit = Insertion::parse(&serde_json::from_str(request)?)?;
        let profile = {
            let (_guard, profile) = self.check_image_selection(&edit.profile, edit.selection)?;
            self.require_image_write(&profile, &self.open_db(&profile)?)?;
            profile
        };
        let _slot = self
            .attachment_work
            .try_lock()
            .map_err(|_| AppError::new("ATTACHMENT_BUSY", "正在处理其他图片，请稍后重试"))?;
        let bytes = read_full(reader, MAX_INPUT).map_err(|e| {
            if e.kind() == std::io::ErrorKind::FileTooLarge {
                classify(ImageError::InputTooLarge)
            } else {
                AppError::new("ATTACHMENT_READ_FAILED", "无法读取所选图片")
            }
        })?;
        let prepared = prepare_image(&bytes, MAX_OUTPUT, DECODER_BUDGET).map_err(classify)?;
        drop(bytes);
        let new_content = edit.with_image(&prepared)?;
        let fingerprint = format!(
            "{:x}",
            Sha256::digest(serde_json::to_vec(&json!([
                "local-image-v1",
                edit.note,
                edit.source,
                edit.start,
                edit.end,
                prepared.digest
            ]))?)
        );

        let mut db = self.open_db(&profile)?;
        let current = object(&db, &prepared.digest)?;
        let mut staged = if current.is_some_and(|o| {
            o.read(&self.dataset.space_dir(&profile), &prepared.digest)
                .is_ok()
        }) {
            None
        } else {
            let generation = id();
            let stage = Staged::prepare(
                &self.dataset.space_dir(&profile),
                &generation,
                &prepared.bytes,
            )?;
            let mime = match prepared.mime {
                ImageMime::Jpeg => "image/jpeg",
                ImageMime::Png => "image/png",
            };
            Some((
                stage,
                Object {
                    generation,
                    mime: mime.into(),
                    size: prepared.bytes.len() as u32,
                    width: prepared.width,
                    height: prepared.height,
                },
            ))
        };
        let (guard, profile) = self.check_image_selection(&edit.profile, edit.selection)?;
        let tx = db.transaction_with_behavior(Immediate)?;
        self.require_image_write(&profile, &tx)?;
        let account = profile.kind == "account";
        if let Some(receipt) = Receipt::find(&tx, &edit.request)? {
            if receipt.fingerprint != fingerprint {
                return Err(AppError::new(
                    "ATTACHMENT_REQUEST_CONFLICT",
                    "图片操作标识已用于另一项编辑",
                ));
            }
            let saved = receipt.current_note(&tx, account)?.ok_or_else(conflict)?;
            return Ok(
                json!({"note":saved,"digest":prepared.digest,"may_shift_color":receipt.may_shift_color}),
            );
        }
        let note = if let Some((note_id, expected)) = &edit.note {
            let mut n = db::note(&tx, note_id)?;
            if n.generation != *expected || n.deleted || n.purge_state != "none" {
                return Err(conflict());
            }
            if n.generation == n.acknowledged
                && let Some(shadow) = db::shadow(&tx, &n.id)?
            {
                n.base_rev = counter(&shadow.rev)?;
            }
            n.generation += 1;
            if !account {
                n.acknowledged = n.generation;
            }
            n.updated_at = now();
            n.content = new_content;
            db::put(&tx, &n)?;
            n
        } else {
            // Disjoint operation ID namespace from the ordinary draft create.
            db::create(&tx, new_content, &id(), account)?
        };

        if let Some((_, meta)) = &staged {
            meta.publish(&tx, &prepared.digest)?;
        }
        if account {
            crate::cli_operations::mark(&tx, &note, self.cli_mode)?;
            check_pending_budget(&tx, &prepared.digest, prepared.bytes.len() as i64)?;
            enqueue_upload(&tx, &prepared.digest)?;
        }
        tx.execute(
            "INSERT INTO attachment_insert_receipts VALUES(?1,?2,?3,?4,?5)",
            params![
                edit.request,
                fingerprint,
                note.id,
                note.generation,
                prepared.may_shift_color
            ],
        )?;
        if let Some((stage, _)) = &mut staged {
            // A commit I/O error may have an ambiguous outcome, so only
            // remove a file if commit has definitely not been attempted.
            stage.keep_on_commit_attempt();
        }
        tx.commit()?;
        drop(guard);
        self.changed(&profile);
        Ok(
            json!({"note":note.view(account, false),"digest":prepared.digest,"may_shift_color":prepared.may_shift_color}),
        )
    }

    fn require_image_write(&self, profile: &Profile, db: &Connection) -> Result<()> {
        if profile.read_only
            || profile.kind == "recovery"
            || profile.kind == "account" && !enabled(db)?
        {
            return Err(AppError::new(
                "ATTACHMENTS_NOT_AVAILABLE",
                "当前空间未启用图片写入",
            ));
        }
        Ok(())
    }

    fn prepare_local_preview(&self, request: &Value) -> Result<Vec<LocalPreviewNode>> {
        let _activity = self.activity.enter()?;
        let profile = text(request, "profile_id")?;
        let selection = text(request, "selection_revision")?
            .parse()
            .map_err(|_| invalid())?;
        let (_active, profile) = self.check_image_selection(&profile, selection)?;
        let note_id = text(request, "id")?;
        let generation = counter(&text(request, "expected_generation")?)?;
        if !valid_id(&note_id) {
            return Err(invalid());
        }
        let db = self.open_db(&profile)?;
        let tx = db.unchecked_transaction()?;
        let note = db::note(&tx, &note_id)?;
        if note.generation != generation || note.purge_state == "purged" {
            return Err(missing());
        }
        let mut bytes = 0;
        let mut utf16 = 0;
        let mut nodes = Vec::new();
        for r in image_references(&note.content).map_err(|_| missing())? {
            let gap = note
                .content
                .get(bytes..r.source.start)
                .ok_or_else(missing)?;
            let raw = note.content.get(r.source.clone()).ok_or_else(missing)?;
            let start = utf16 + gap.encode_utf16().count();
            let end = start + raw.encode_utf16().count();
            bytes = r.source.end;
            utf16 = end;
            let metadata = object(&tx, &r.digest)?;
            let object =
                (metadata.is_some() || profile.kind == "account" && enabled(&tx)?).then(|| {
                    std::sync::Arc::new(LocalPreviewObject {
                        profile: profile.id.clone(),
                        selection,
                        note_id: note_id.clone(),
                        note_generation: generation,
                        digest: r.digest,
                        file_generation: metadata.as_ref().map(|file| file.generation.clone()),
                        width: metadata.as_ref().map_or(0, |file| file.width),
                        height: metadata.as_ref().map_or(0, |file| file.height),
                    })
                });
            nodes.push(LocalPreviewNode {
                start: u32::try_from(start).map_err(|_| missing())?,
                end: u32::try_from(end).map_err(|_| missing())?,
                alt: r.alt,
                width: metadata.as_ref().map_or(0, |o| o.width),
                height: metadata.as_ref().map_or(0, |o| o.height),
                object,
            });
        }
        tx.commit()?;
        Ok(nodes)
    }

    fn read_local_image(&self, request: &Value) -> Result<LocalImage> {
        self.read_local_image_at_generation(request, None)
    }

    fn read_local_image_at_generation(
        &self,
        request: &Value,
        file_generation: Option<&str>,
    ) -> Result<LocalImage> {
        let _activity = self.activity.enter()?;
        let profile = text(request, "profile_id")?;
        let selection = text(request, "selection_revision")?
            .parse()
            .map_err(|_| invalid())?;
        let (guard, profile) = self.check_image_selection(&profile, selection)?;
        let _slot = self
            .attachment_work
            .try_lock()
            .map_err(|_| AppError::new("ATTACHMENT_BUSY", "正在处理其他图片，请稍后重试"))?;
        let note = text(request, "id")?;
        let digest = text(request, "digest")?;
        let expected = counter(&text(request, "expected_generation")?)?;
        if !valid_id(&note) || !valid_digest(&digest) {
            return Err(invalid());
        }
        let db = self.open_db(&profile)?;
        let n = db::note(&db, &note)?;
        if n.generation != expected || n.purge_state == "purged" {
            return Err(missing());
        }
        let refs = image_references(&n.content).map_err(|_| missing())?;
        if !refs.iter().any(|r| r.digest == digest) {
            return Err(missing());
        }
        let local = object(&db, &digest)?;
        let (o, bytes) = match local {
            Some(o) if file_generation.is_none_or(|expected| o.generation == expected) => {
                match o.read(&self.dataset.space_dir(&profile), &digest) {
                    Ok(bytes) => (o, bytes),
                    Err(e) => {
                        if profile.kind == "account"
                            && enabled(&db)?
                            && enqueue_download(&db, &digest)?
                        {
                            self.event.fetch_add(1, Ordering::Release);
                            self.wake_attachments();
                        }
                        return Err(e);
                    }
                }
            }
            _ => {
                if profile.kind == "account" && enabled(&db)? && enqueue_download(&db, &digest)? {
                    self.event.fetch_add(1, Ordering::Release);
                    self.wake_attachments();
                }
                return Err(missing());
            }
        };
        drop(guard);
        Ok(LocalImage {
            bytes,
            mime: o.mime,
            width: o.width,
            height: o.height,
        })
    }
}

mod export;
mod import;
pub use export::{LocalExport, LocalExportError, LocalExportJob};

#[cfg(test)]
mod tests;
