use super::codec::validate_received_image;
use super::files::{Staged, read_full};
use super::local::{Object, object};
use super::references::valid_digest;
use crate::*;
use reqwest::blocking::Response;
use rusqlite::TransactionBehavior::Immediate;
use sha2::{Digest, Sha256};

const LIMIT: usize = 3 * 1024 * 1024;
pub(super) const PENDING_LIMIT: i64 = 100 * 1024 * 1024;

pub(super) fn enabled(db: &Connection) -> Result<bool> {
    let bound = db::get_state(db, "attachment_epoch")?;
    Ok(bound.is_some()
        && bound == db::get_state(db, "epoch")?
        && db::get_state(db, "attachment_enabled")?.as_deref() == Some("1"))
}

pub(super) fn enqueue_upload(db: &Connection, digest: &str) -> Result<()> {
    db.execute(
        "INSERT INTO attachment_transfers(digest,direction,demand) VALUES(?1,'upload',1)
         ON CONFLICT(digest,direction) DO UPDATE SET demand=demand+1, attempts=0,retry_at=0,blocked=0",
        [digest],
    )?;
    Ok(())
}

pub(super) fn enqueue_download(db: &Connection, digest: &str) -> Result<bool> {
    Ok(db.execute(
        "INSERT INTO attachment_transfers(digest,direction,demand)
         VALUES(?1,'download',1) ON CONFLICT(digest,direction) DO NOTHING",
        [digest],
    )? != 0)
}

pub(crate) fn resume_attachment_downloads(db: &Connection) -> Result<()> {
    db.execute(
        "UPDATE attachment_transfers SET demand=demand+1,attempts=0,retry_at=0,blocked=0
         WHERE direction='download' AND blocked=2
         AND EXISTS(SELECT 1 FROM note_attachment_refs r WHERE r.digest=attachment_transfers.digest)",
        [],
    )?;
    Ok(())
}

pub(super) fn check_pending_budget(db: &Connection, digest: &str, bytes: i64) -> Result<()> {
    let queued: i64 = db.query_row(
        "SELECT COALESCE(SUM(o.size),0) FROM active_attachment_uploads t
         JOIN attachment_objects o ON o.digest=t.digest
         WHERE t.digest<>?1",
        [digest],
        |r| r.get(0),
    )?;
    if queued.saturating_add(bytes) > PENDING_LIMIT {
        return Err(AppError::new(
            "ATTACHMENT_PENDING_LIMIT",
            "待上传图片已达本机上限",
        ));
    }
    Ok(())
}

fn pending_bytes(db: &Connection) -> Result<i64> {
    Ok(db.query_row(
        "SELECT COALESCE(SUM(o.size),0) FROM active_attachment_uploads t
         JOIN attachment_objects o ON o.digest=t.digest",
        [],
        |r| r.get(0),
    )?)
}

pub(super) fn can_queue_uploads(
    db: &Connection,
    objects: impl Iterator<Item = (String, u32)>,
) -> Result<bool> {
    let mut bytes = pending_bytes(db)?;
    let mut query =
        db.prepare("SELECT EXISTS(SELECT 1 FROM active_attachment_uploads WHERE digest=?1)")?;
    for (digest, size) in objects {
        if !query.query_row([digest], |r| r.get::<_, bool>(0))? {
            bytes += i64::from(size);
        }
    }
    Ok(bytes <= PENDING_LIMIT)
}

pub(crate) fn observe_authoritative_refs(
    db: &Connection,
    old: Option<&WireNote>,
    note: &WireNote,
) -> Result<()> {
    if note.purged
        || old.is_some_and(|prior| prior.rev == note.rev || prior.content == note.content)
        || db::get_state(db, "attachment_epoch")?.is_none()
    {
        return Ok(());
    }
    db.execute(
        "INSERT INTO attachment_transfers(digest,direction,demand)
         SELECT new.value,'upload',1
         FROM json_each(memo_note_projection_v1(?1),'$.digests') new
         JOIN attachment_objects o ON o.digest=new.value
         WHERE new.value NOT IN (SELECT value FROM json_each(memo_note_projection_v1(?2),'$.digests'))
         ON CONFLICT(digest,direction) DO UPDATE SET demand=demand+1,attempts=0,retry_at=0,blocked=0",
        params![note.content, old.map_or("", |n| n.content.as_str())],
    )?;
    Ok(())
}

pub(crate) struct TransferWorker {
    stop: Arc<AtomicBool>,
    handle: Option<std::thread::JoinHandle<()>>,
}

impl Drop for TransferWorker {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(thread) = self.handle.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

impl TransferWorker {
    fn wake(&self) {
        if let Some(thread) = &self.handle {
            thread.thread().unpark();
        }
    }
}

pub(crate) fn worker(engine: &Arc<Engine>) -> TransferWorker {
    let weak = Arc::downgrade(engine);
    let stop = Arc::new(AtomicBool::new(false));
    let stopped = stop.clone();
    let handle = std::thread::spawn(move || {
        while !stopped.load(Ordering::Acquire) {
            if let Some(engine) = weak.upgrade() {
                let requested = engine.attachment_wake.swap(false, Ordering::AcqRel);
                if engine.foreground.load(Ordering::Acquire) || requested {
                    let _ = engine.attachment_step(None);
                }
            } else {
                break;
            }
            std::thread::park_timeout(Duration::from_millis(500));
        }
    });
    TransferWorker {
        stop,
        handle: Some(handle),
    }
}

#[derive(Debug)]
struct Task {
    digest: String,
    direction: String,
    demand: i64,
    attempts: u32,
}

struct BoundSession {
    profile: Profile,
    token: String,
    epoch: String,
    selection: u64,
}

enum TransferResult {
    Verified,
    Downloaded(Vec<u8>, Object),
    QuotaExceeded(u64),
    UploadsPaused(u64),
    Wait(u64),
    Missing(u64),
    Reject,
    Unauthorized,
    EpochChanged,
}

fn fetch_task(db: &Connection, target: Option<&str>) -> Result<Option<Task>> {
    Ok(db.query_row(
        "SELECT digest,direction,demand,attempts FROM attachment_transfers t
         WHERE blocked=0 AND retry_at<=?1 AND (?2 IS NULL OR digest=?2) AND
           ((direction='upload' AND EXISTS(SELECT 1 FROM active_attachment_uploads u WHERE u.digest=t.digest))
            OR (direction='download' AND EXISTS(SELECT 1 FROM note_attachment_refs r WHERE r.digest=t.digest)))
         ORDER BY retry_at,direction,digest LIMIT 1",
        params![chrono::Utc::now().timestamp(), target],
        |r| Ok(Task { digest:r.get(0)?, direction:r.get(1)?, demand:r.get(2)?, attempts:r.get(3)? }),
    ).optional()?)
}

fn cloud_state(db: &Connection, digest: &str) -> Result<&'static str> {
    if !enabled(db)? {
        return Ok("unavailable");
    }
    let pending: bool = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM active_attachment_uploads WHERE digest=?)",
        [digest],
        |r| r.get(0),
    )?;
    if pending {
        return Ok("pending");
    }
    let present = db
        .query_row(
            "SELECT present FROM attachment_observations WHERE digest=? AND
        epoch=(SELECT value FROM sync_state WHERE key='epoch')",
            [digest],
            |r| r.get::<_, bool>(0),
        )
        .optional()?;
    Ok(match present {
        Some(true) => "verified",
        Some(false) => "missing",
        None => "unknown",
    })
}

impl Engine {
    // Respect retry_at and the same fenced transfer path as GUI workers. A bounded
    // invocation leaves any unprocessed demand durable for the next CLI process.
    pub(crate) fn cli_transfer(&self, profile: &Profile, target: Option<&str>) -> Result<Value> {
        if !self.cli_mode
            || profile.id != self.profile(&json!({}))?.id
            || profile.kind != "account"
            || target.is_some_and(|d| !valid_digest(d))
        {
            return Err(AppError::new("INVALID_REQUEST", "附件任务目标无效"));
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        let mut reason = None;
        for _ in 0..100 {
            if Instant::now() >= deadline {
                break;
            }
            match self.attachment_step(target)? {
                None => break,
                Some("processed") => (),
                Some(code) => {
                    reason = Some(code);
                }
            }
        }
        if let Some(digest) = target {
            let db = self.open_db(profile)?;
            return Ok(json!({"digest":digest,"state":cloud_state(&db,digest)?,"reason":reason}));
        }
        self.attachment_state(profile)
    }

    pub(crate) fn cli_image_list(&self, profile: &Profile, id: &str) -> Result<Value> {
        let db = self.open_db(profile)?;
        let tx = db.unchecked_transaction()?;
        if profile.kind == "account" && bootstrap::pending(&tx)? {
            return Err(bootstrap::not_ready());
        }
        let note = db::note(&tx, id)?;
        let refs = super::image_references(&note.content)
            .map_err(|_| AppError::new("ATTACHMENT_REFERENCE_LIMIT", "图片引用解析超出限制"))?;
        let mut objects = std::collections::BTreeMap::new();
        let mut rows = Vec::with_capacity(refs.len());
        for r in refs {
            let state = match objects.entry(r.digest.clone()) {
                std::collections::btree_map::Entry::Occupied(e) => e.into_mut(),
                std::collections::btree_map::Entry::Vacant(e) => {
                    let present = object(&tx, &r.digest)?.is_some_and(|meta| {
                        meta.read(&self.dataset.space_dir(profile), &r.digest)
                            .is_ok()
                    });
                    e.insert((
                        present,
                        if profile.kind == "account" {
                            cloud_state(&tx, &r.digest)?
                        } else {
                            "local_only"
                        },
                    ))
                }
            };
            rows.push(
                json!({"digest":r.digest,"alt":r.alt,"start":r.source.start,"end":r.source.end,
                "local":if state.0 {"available"} else {"missing"},"cloud":state.1}),
            );
        }
        Ok(json!({"note_id":id,"generation":note.generation.to_string(),"images":rows}))
    }

    pub(crate) fn wake_attachments(&self) {
        self.attachment_wake.store(true, Ordering::Release);
        if let Ok(worker) = self.attachment_worker.lock()
            && let Some(worker) = worker.as_ref()
        {
            worker.wake();
        }
    }

    pub(crate) fn observe_attachment_capability(
        &self,
        db: &Connection,
        profile: &Profile,
        token: &str,
        epoch: &str,
        selection: u64,
        status: &Value,
    ) -> Result<()> {
        let registry = lock(&self.registry)?;
        if registry.selected != profile.id
            || self.selection_revision.load(Ordering::Acquire) != selection
            || lock(&self.tokens)?.get(&profile.id).map(String::as_str) != Some(token)
        {
            return Ok(());
        }
        let available = match status.get("capabilities") {
            None => false,
            Some(Value::Array(values)) if values.iter().all(Value::is_string) => {
                values.iter().any(|value| value == "attachments_v1")
            }
            Some(_) => return Ok(()),
        };
        if available {
            db::set_state(db, "attachment_epoch", epoch)?;
        }
        db::set_state(db, "attachment_enabled", if available { "1" } else { "0" })
    }

    pub(crate) fn attachment_state(&self, profile: &Profile) -> Result<Value> {
        if profile.kind != "account" || profile.read_only {
            return Ok(
                json!({"insert": profile.kind == "local", "selection_revision":self.selection_revision.load(Ordering::Acquire).to_string(), "revision": self.attachment_revision.load(Ordering::Acquire).to_string()}),
            );
        }
        let db = self.open_db(profile)?;
        let ready = !bootstrap::pending(&db)? && enabled(&db)?;
        let (uploads, downloads, stalled): (i64, i64, i64) = db.query_row(
            "SELECT count(*) FILTER(WHERE direction='upload'),count(*) FILTER(WHERE direction='download'),
              count(*) FILTER(WHERE blocked<>0 OR attempts>0)
             FROM (SELECT * FROM active_attachment_uploads UNION ALL
                   SELECT * FROM attachment_transfers t WHERE direction='download'
                   AND EXISTS(SELECT 1 FROM note_attachment_refs r WHERE r.digest=t.digest))",
            [], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))
        )?;
        let local_only: i64 = db.query_row(
            "SELECT count(*) FROM active_attachment_uploads t
             JOIN attachment_objects a ON a.digest=t.digest
             WHERE NOT EXISTS(SELECT 1 FROM attachment_observations r WHERE r.digest=t.digest
              AND r.present=1 AND r.epoch=(SELECT value FROM sync_state WHERE key='epoch'))",
            [],
            |r| r.get(0),
        )?;
        Ok(
            json!({"insert": ready, "uploads": uploads, "downloads": downloads, "stalled":stalled,
                "local_only":local_only,
                "selection_revision":self.selection_revision.load(Ordering::Acquire).to_string(),
            "revision":self.attachment_revision.load(Ordering::Acquire).to_string()}),
        )
    }

    pub(crate) fn attachment_usage(&self, profile: Profile, selection: u64) -> Result<Value> {
        let session = {
            let _lease = self.activity.enter()?;
            if profile.kind != "account" || profile.read_only {
                return Err(AppError::new(
                    "ATTACHMENTS_NOT_AVAILABLE",
                    "此空间无账号图片配额",
                ));
            }
            let db = self.open_db(&profile)?;
            if !enabled(&db)? || bootstrap::pending(&db)? {
                return Err(AppError::new(
                    "ATTACHMENTS_NOT_AVAILABLE",
                    "账号附件尚未就绪",
                ));
            }
            BoundSession {
                token: self.token(&profile)?,
                epoch: db::get_state(&db, "epoch")?.unwrap_or_default(),
                selection,
                profile,
            }
        };
        let cloud = self
            .attachment_http(&session, "GET", "/v1/attachments/limits", None)
            .ok()
            .filter(|r| r.status().as_u16() == 200 && epoch_matches(r, &session.epoch))
            .and_then(|r| read_full(r, 4096).ok())
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .and_then(cloud_usage);
        let _lease = self.activity.enter()?;
        let _guard = self.attachment_fence(&session)?;
        let db = self.open_db(&session.profile)?;
        if !enabled(&db)?
            || bootstrap::pending(&db)?
            || db::get_state(&db, "epoch")?.as_deref() != Some(&session.epoch)
        {
            return Err(AppError::new("SESSION_CHANGED", "空间已变化"));
        }
        Ok(
            json!({"cloud":cloud,"pending_bytes":pending_bytes(&db)?,"pending_limit_bytes":PENDING_LIMIT}),
        )
    }

    fn attachment_fence(&self, s: &BoundSession) -> Result<MutexGuard<'_, Registry>> {
        let registry = lock(&self.registry)?;
        let current = registry.profiles.iter().find(|p| p.id == s.profile.id);
        if registry.selected != s.profile.id
            || registry.logged_out.contains(&s.profile.id)
            || self.selection_revision.load(Ordering::Acquire) != s.selection
            || !current.is_some_and(|p| {
                p.kind == "account"
                    && !p.read_only
                    && p.server_url == s.profile.server_url
                    && p.user_id == s.profile.user_id
                    && p.device_id == s.profile.device_id
            })
            || lock(&self.tokens)?.get(&s.profile.id) != Some(&s.token)
        {
            return Err(AppError::new("SESSION_CHANGED", "附件传输会话已变化"));
        }
        Ok(registry)
    }

    fn attachment_step(&self, target: Option<&str>) -> Result<Option<&'static str>> {
        let (session, task) = {
            let _lease = self.activity.enter()?;
            let selection = self.selection_revision.load(Ordering::Acquire);
            let profile = self.profile(&json!({}))?;
            if profile.kind != "account" || profile.read_only {
                return Ok(None);
            }
            let db = self.open_db(&profile)?;
            if bootstrap::pending(&db)? || !enabled(&db)? {
                return Ok(None);
            }
            let token = self.token(&profile)?;
            let epoch = db::get_state(&db, "epoch")?.unwrap_or_default();
            let Some(task) = fetch_task(&db, target)? else {
                return Ok(None);
            };
            (
                BoundSession {
                    profile,
                    token,
                    epoch,
                    selection,
                },
                task,
            )
        };
        if !valid_digest(&task.digest) {
            return Err(AppError::new("LOCAL_STORAGE_FAILED", "附件队列校验失败"));
        }
        drop(self.attachment_fence(&session)?);
        let mut result = self.run_attachment(&session, &task);
        let _lease = self.activity.enter()?;
        let mut staged = None;
        let mut file_slot = None;
        if let TransferResult::Downloaded(ref bytes, ref meta) = result {
            if let Ok(slot) = self.attachment_work.try_lock() {
                file_slot = Some(slot);
                drop(self.attachment_fence(&session)?);
                let db = self.open_db(&session.profile)?;
                let existing = object(&db, &task.digest)?.is_some_and(|old| {
                    old.read(&self.dataset.space_dir(&session.profile), &task.digest)
                        .is_ok()
                });
                if !existing {
                    match Staged::prepare(
                        &self.dataset.space_dir(&session.profile),
                        &meta.generation,
                        bytes,
                    ) {
                        Ok(stage) => staged = Some(stage),
                        Err(_) => result = TransferResult::Wait(300),
                    }
                }
            } else {
                result = TransferResult::Wait(0);
            }
        }
        let guard = self.attachment_fence(&session)?;
        let mut db = self.open_db(&session.profile)?;
        let tx = db.transaction_with_behavior(Immediate)?;
        if !enabled(&tx)?
            || db::get_state(&tx, "epoch")?.as_deref() != Some(&session.epoch)
            || bootstrap::pending(&tx)?
        {
            return Ok(None);
        }
        let exact = params![task.digest, task.direction, task.demand];
        let matches: bool = tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM attachment_transfers WHERE digest=?1 AND direction=?2 AND demand=?3)",
            exact, |r| r.get(0)
        )?;
        if !matches {
            return Ok(None);
        }
        let remove =
            "DELETE FROM attachment_transfers WHERE digest=?1 AND direction=?2 AND demand=?3";
        let progress = match result {
            TransferResult::QuotaExceeded(_) => "quota_exceeded",
            TransferResult::UploadsPaused(_) => "uploads_paused",
            _ => "processed",
        };
        match result {
            TransferResult::Unauthorized => {
                drop(tx);
                drop(guard);
                self.forget_token_if_current(&session.profile, Some(&session.token))?;
                return Ok(None);
            }
            TransferResult::EpochChanged => {
                db::set_state(&tx, "attachment_enabled", "0")?;
                self.changed(&session.profile);
            }
            TransferResult::Verified => {
                observe_remote(&tx, &session.epoch, &task.digest, true)?;
                tx.execute(remove, exact)?;
            }
            TransferResult::Downloaded(_, meta) => {
                let referenced: bool = tx.query_row(
                    "SELECT EXISTS(SELECT 1 FROM note_attachment_refs WHERE digest=?1)",
                    [&task.digest],
                    |r| r.get(0),
                )?;
                if referenced && staged.is_some() {
                    meta.publish(&tx, &task.digest)?;
                } else {
                    staged = None;
                }
                if referenced {
                    observe_remote(&tx, &session.epoch, &task.digest, true)?;
                }
                tx.execute(remove, exact)?;
            }
            TransferResult::Reject => {
                tx.execute("UPDATE attachment_transfers SET blocked=1 WHERE digest=?1 AND direction=?2 AND demand=?3", exact)?;
            }
            TransferResult::Wait(_)
            | TransferResult::Missing(_)
            | TransferResult::QuotaExceeded(_)
            | TransferResult::UploadsPaused(_) => {
                let minimum = match result {
                    TransferResult::Wait(seconds) | TransferResult::Missing(seconds) => seconds,
                    TransferResult::QuotaExceeded(seconds)
                    | TransferResult::UploadsPaused(seconds) => seconds,
                    _ => 60,
                };
                if task.direction == "download" && matches!(result, TransferResult::Missing(_)) {
                    observe_remote(&tx, &session.epoch, &task.digest, false)?;
                }
                let next = retry_time(task.attempts, minimum);
                let exhausted = task.direction == "download" && task.attempts >= 4;
                tx.execute(
                    "UPDATE attachment_transfers SET attempts=min(attempts+1,64),retry_at=?4,blocked=?5
                     WHERE digest=?1 AND direction=?2 AND demand=?3",
                    params![task.digest,task.direction,task.demand,next,if exhausted { 2 } else { 0 }],
                )?;
            }
        }
        if let Some(staged) = &mut staged {
            staged.keep_on_commit_attempt()
        }
        tx.commit()?;
        drop(file_slot);
        if staged.is_some() {
            self.attachment_revision.fetch_add(1, Ordering::Release);
        }
        self.event.fetch_add(1, Ordering::Release);
        Ok(Some(progress))
    }

    fn run_attachment(&self, s: &BoundSession, task: &Task) -> TransferResult {
        let path = format!("/v1/attachments/sha256/{}", task.digest);
        if task.direction == "download" {
            let response = self.attachment_http(s, "GET", &path, None);
            let Ok(response) = response else {
                return TransferResult::Wait(0);
            };
            if response.status().as_u16() != 200 {
                return transfer_error(response);
            }
            if !epoch_matches(&response, &s.epoch) {
                return TransferResult::Reject;
            }
            let Some(meta) = response_meta(&response) else {
                return TransferResult::Reject;
            };
            let Ok(bytes) = read_full(response, meta.size as usize) else {
                return TransferResult::Wait(0);
            };
            let Ok(_slot) = self.attachment_work.try_lock() else {
                return TransferResult::Wait(0);
            };
            if bytes.len() != meta.size as usize
                || format!("{:x}", Sha256::digest(&bytes)) != task.digest
                || validate_received_image(&bytes, &meta.mime, (meta.width, meta.height)).is_err()
            {
                return TransferResult::Reject;
            }
            return TransferResult::Downloaded(bytes, meta);
        }

        let Ok(db) = self.open_db(&s.profile) else {
            return TransferResult::Wait(60);
        };
        let Ok(Some(meta)) = object(&db, &task.digest) else {
            return TransferResult::Reject;
        };
        drop(db);
        let Ok(limits) = self.attachment_http(s, "GET", "/v1/attachments/limits", None) else {
            return TransferResult::Wait(0);
        };
        if !limits.status().is_success() {
            return transfer_error(limits);
        }
        if !epoch_matches(&limits, &s.epoch) {
            return TransferResult::Wait(30);
        }
        let limits = read_full(limits, 4096)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok());
        let Some(limits) = limits.filter(|v| v["uploads_enabled"].is_boolean()) else {
            return TransferResult::Wait(60);
        };
        let Ok(head) = self.attachment_http(s, "HEAD", &path, None) else {
            return TransferResult::Wait(0);
        };
        if head.status().as_u16() == 200 {
            return if epoch_matches(&head, &s.epoch)
                && response_meta(&head).is_some_and(|known| {
                    known.mime == meta.mime
                        && known.width == meta.width
                        && known.height == meta.height
                        && known.size == meta.size
                }) {
                TransferResult::Verified
            } else {
                TransferResult::Reject
            };
        }
        if head.status().as_u16() != 404
            || head
                .headers()
                .get("X-Memo-Error-Code")
                .is_none_or(|h| h != "NOT_FOUND")
        {
            return transfer_error(head);
        }
        if limits["uploads_enabled"] == false {
            return TransferResult::UploadsPaused(60);
        }
        if let (Some(quota), Some(stored)) = (
            limits["quota_bytes"].as_u64(),
            limits["stored_bytes"].as_u64(),
        ) && quota.saturating_sub(stored) < u64::from(meta.size)
        {
            return TransferResult::QuotaExceeded(3600);
        }
        let Ok(bytes) = meta.read(&self.dataset.space_dir(&s.profile), &task.digest) else {
            return TransferResult::Wait(60);
        };
        let Ok(response) = self.attachment_http(s, "PUT", &path, Some((meta.mime.as_str(), bytes)))
        else {
            return TransferResult::Wait(0);
        };
        if !matches!(response.status().as_u16(), 200 | 201) {
            return transfer_error(response);
        }
        if !epoch_matches(&response, &s.epoch) {
            return TransferResult::Reject;
        }
        let valid = read_full(response, 4096)
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
            .is_some_and(|v| {
                v["digest"] == task.digest
                    && v["mime"] == meta.mime
                    && v["size"] == meta.size
                    && v["width"] == meta.width
                    && v["height"] == meta.height
            });
        if valid {
            TransferResult::Verified
        } else {
            TransferResult::Reject
        }
    }

    fn attachment_http(
        &self,
        s: &BoundSession,
        method: &str,
        path: &str,
        body: Option<(&str, Vec<u8>)>,
    ) -> Result<Response> {
        let mut request = self
            .authenticated_request(&s.profile, &s.token, method, path)?
            .header("X-Memo-Epoch", &s.epoch)
            .header("Accept", "image/jpeg, image/png, application/json")
            .timeout(Duration::from_secs(10));
        if let Some((mime, bytes)) = body {
            request = request
                .header("Content-Type", mime)
                .header("Content-Length", bytes.len())
                .body(bytes);
        }
        // No registry, database or installation lease is retained during I/O.
        {
            let _lease = self.activity.enter()?;
            let _guard = self.attachment_fence(s)?;
            let db = self.open_db(&s.profile)?;
            if bootstrap::pending(&db)?
                || !enabled(&db)?
                || db::get_state(&db, "epoch")?.as_deref() != Some(&s.epoch)
            {
                return Err(AppError::new("SESSION_CHANGED", "附件传输会话已变化"));
            }
            if method == "PUT" {
                let digest = path
                    .strip_prefix("/v1/attachments/sha256/")
                    .unwrap_or_default();
                let required: bool = db.query_row(
                    "SELECT EXISTS(SELECT 1 FROM active_attachment_uploads WHERE digest=?1)",
                    [digest],
                    |r| r.get(0),
                )?;
                if !required {
                    return Err(AppError::new("ATTACHMENT_UNAVAILABLE", "图片已无待传引用"));
                }
            }
        }
        request.send().map_err(|_| AppError::network())
    }
}

fn retry_time(attempts: u32, minimum: u64) -> i64 {
    let base = 1_u64 << attempts.min(12);
    let jitter = u64::from(uuid::Uuid::new_v4().as_bytes()[0]) % (1 + base / 4);
    let delay = (base + jitter).min(3600).max(minimum);
    chrono::Utc::now()
        .timestamp()
        .saturating_add(i64::try_from(delay).unwrap_or(i64::MAX))
}

fn observe_remote(db: &Connection, epoch: &str, digest: &str, present: bool) -> Result<()> {
    db.execute(
        "INSERT INTO attachment_observations(digest,epoch,observed_at,present)
        VALUES(?1,?2,?3,?4) ON CONFLICT(digest) DO UPDATE SET epoch=excluded.epoch,
        observed_at=excluded.observed_at,present=excluded.present",
        params![digest, epoch, chrono::Utc::now().timestamp(), present],
    )?;
    Ok(())
}

fn cloud_usage(value: Value) -> Option<Value> {
    let bytes = |key: &str| value[key].as_u64().filter(|v| *v < (1_u64 << 53));
    Some(
        json!({"stored_bytes":bytes("stored_bytes")?,"quota_bytes":bytes("quota_bytes")?,
                "uploads_enabled":value["uploads_enabled"].as_bool()?}),
    )
}

fn epoch_matches(response: &Response, epoch: &str) -> bool {
    response
        .headers()
        .get("X-Memo-Epoch")
        .is_some_and(|v| v == epoch)
}

fn response_meta(response: &Response) -> Option<Object> {
    let h = response.headers();
    let mime = h.get("Content-Type")?.to_str().ok()?;
    let number = |key| h.get(key)?.to_str().ok()?.parse::<u32>().ok();
    let size = number("Content-Length")?;
    let width = number("X-Attachment-Width")?;
    let height = number("X-Attachment-Height")?;
    if !matches!(mime, "image/png" | "image/jpeg")
        || !(1..=LIMIT as u32).contains(&size)
        || !(1..=2048).contains(&width)
        || !(1..=2048).contains(&height)
        || h.contains_key("Content-Encoding")
    {
        return None;
    }
    Some(Object {
        generation: id(),
        mime: mime.into(),
        size,
        width,
        height,
    })
}

fn transfer_error(response: Response) -> TransferResult {
    let status = response.status().as_u16();
    let wait = response
        .headers()
        .get("Retry-After")
        .and_then(|v| v.to_str().ok())
        .and_then(sync::retry_delay)
        .map_or(0, |d| d.as_secs());
    let code = response
        .headers()
        .get("X-Memo-Error-Code")
        .and_then(|v| v.to_str().ok())
        .map(str::to_owned)
        .or_else(|| {
            read_full(response, 16384)
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .and_then(|v| v["error"]["code"].as_str().map(str::to_owned))
        });
    match (status, code.as_deref()) {
        (401, Some("AUTH_REQUIRED")) => TransferResult::Unauthorized,
        (409, Some("SYNC_EPOCH_MISMATCH")) => TransferResult::EpochChanged,
        (404, Some("NOT_FOUND")) => TransferResult::Missing(wait),
        (_, Some("ATTACHMENT_QUOTA_EXCEEDED")) => TransferResult::QuotaExceeded(wait.max(3600)),
        (_, Some("ATTACHMENTS_DISABLED")) => TransferResult::UploadsPaused(wait.max(3600)),
        (_, Some("ATTACHMENT_STORAGE_FULL")) => TransferResult::Wait(wait.max(300)),
        (400 | 413 | 415 | 422, Some(_)) => TransferResult::Reject,
        _ => TransferResult::Wait(wait),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // Remove the periodic waits to exercise short-lived WAL connections.
    // Keep this timing-dependent stress run separate from deterministic CI tests.
    #[cfg(windows)]
    #[test]
    #[ignore = "Windows idle storage stress"]
    fn windows_idle_state_during_empty_attachment_checks() {
        use crate::tests::{MemoryCredentials, install_account};
        let root = tempfile::tempdir().unwrap();
        let app = Engine::open(
            root.path().join("qa"),
            Arc::new(MemoryCredentials::default()),
            true,
        )
        .unwrap();
        let profile = install_account(&app, "http://127.0.0.1:1".into());
        {
            let db = app.open_db(&profile).unwrap();
            let epoch = id();
            db::set_state(&db, "epoch", &epoch).unwrap();
            db::set_state(&db, "attachment_epoch", &epoch).unwrap();
            db::set_state(&db, "attachment_enabled", "1").unwrap();
            assert!(enabled(&db).unwrap() && !bootstrap::pending(&db).unwrap());
        }
        let barrier = std::sync::Barrier::new(2);
        std::thread::scope(|scope| {
            scope.spawn(|| {
                barrier.wait();
                for _ in 0..1900 {
                    assert_eq!(app.attachment_step(None).unwrap(), None);
                }
            });
            barrier.wait();
            for _ in 0..750 {
                let state = app.dispatch(&json!({"action":"state"})).unwrap();
                assert_ne!(state["sync"]["state"], "auth_required");
            }
        });
        app.dataset.verify_session(&profile).unwrap();
    }

    #[test]
    fn cloud_usage_rejects_invalid_limits_but_accepts_over_quota() {
        let maximum = (1_u64 << 53) - 1;
        let valid = json!({"stored_bytes":maximum,"quota_bytes":0,"uploads_enabled":false});
        assert_eq!(cloud_usage(valid.clone()), Some(valid.clone()));
        for key in ["quota_bytes", "stored_bytes"] {
            for invalid in [json!(maximum + 1), json!(-1), Value::Null, json!("30")] {
                let mut v = valid.clone();
                v[key] = invalid;
                assert!(cloud_usage(v).is_none());
            }
        }
    }

    #[test]
    fn upload_requires_a_current_shadow_or_frozen_reference() {
        let directory = tempfile::tempdir().unwrap();
        let mut db = db::open(&directory.path().join("account.sqlite")).unwrap();
        let digest = "f".repeat(64);
        let image = format!("![fixture](djhx:attachment/sha256/&#102;{})", &digest[1..]);
        let tx = db.transaction().unwrap();
        let mut note = db::create(&tx, image.clone(), &id(), true).unwrap();
        enqueue_upload(&tx, &digest).unwrap();
        tx.commit().unwrap();
        assert!(fetch_task(&db, None).unwrap().is_some());

        db::freeze(&mut db).unwrap().unwrap();
        note.content = "removed before reconnect".into();
        db::put(&db, &note).unwrap();
        assert!(fetch_task(&db, None).unwrap().is_some());

        let snapshot = json!({"content":image});
        db.execute(
            "INSERT INTO note_shadows VALUES(?1,?2)",
            params![note.id, snapshot.to_string()],
        )
        .unwrap();
        db.execute("DELETE FROM outbox", []).unwrap();
        assert!(fetch_task(&db, None).unwrap().is_some());
        db.execute("DELETE FROM note_shadows", []).unwrap();
        assert!(fetch_task(&db, None).unwrap().is_none());
        let stored: i64 = db
            .query_row("SELECT count(*) FROM attachment_transfers", [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(stored, 1);
    }
}
