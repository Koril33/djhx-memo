use super::*;
use rusqlite::TransactionBehavior::Immediate;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

const CAPABILITY: &str = "bootstrap_snapshot_v1";
const START: &str = "/v1/sync/bootstrap";
const STATUS: &str = "/v1/sync/status";

#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
struct Manifest {
    snapshot_id: String,
    epoch: String,
    snapshot_cursor: String,
    total_rows: i32,
    total_pages: i32,
}

#[derive(Deserialize, Serialize)]
struct Job {
    fence: String,
    request: String,
    session: String,
    epoch: String,
    manifest: Option<Manifest>,
    legacy: bool,
    paused: bool,
    failed: bool,
    replacements: u8,
    page: i32,
    rows: i32,
    last_id: String,
    max_seq: i64,
    cursor: String,
    until: Option<String>,
}

impl Job {
    fn fresh(session: String, epoch: &str) -> Self {
        Self {
            fence: id(),
            request: id(),
            session,
            epoch: epoch.into(),
            manifest: None,
            legacy: false,
            paused: false,
            failed: false,
            replacements: 0,
            page: 0,
            rows: 0,
            last_id: String::new(),
            max_seq: 0,
            cursor: "0".into(),
            until: None,
        }
    }
    fn read(db: &Connection) -> Result<Option<Self>> {
        let value: Option<String> = db
            .query_row("SELECT state FROM bootstrap_state", [], |r| r.get(0))
            .optional()?;
        value
            .map(|value| serde_json::from_str(&value).map_err(AppError::from))
            .transpose()
    }
    fn save(&self, db: &Connection) -> Result<()> {
        db.execute("INSERT INTO bootstrap_state VALUES(1,?1) ON CONFLICT(singleton) DO UPDATE SET state=excluded.state", [serde_json::to_string(self)?])?;
        Ok(())
    }
    fn clear_data(&mut self, db: &Connection) -> Result<()> {
        db.execute("DELETE FROM bootstrap_notes", [])?;
        self.manifest = None;
        self.page = 0;
        self.rows = 0;
        self.last_id.clear();
        self.max_seq = 0;
        self.cursor = "0".into();
        self.until = None;
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize)]
pub(crate) struct BootstrapInfo {
    mode: Option<&'static str>,
    phase: &'static str,
}

fn fingerprint(token: &str) -> String {
    let mut h = Sha256::new();
    h.update(b"djhx-memo/bootstrap/session/v1\0");
    h.update(token);
    format!("{:x}", h.finalize())
}

pub(crate) fn pending(db: &Connection) -> Result<bool> {
    Ok(db::get_state(db, "bootstrap")?.as_deref() == Some("pending"))
}

/// Changes to staged derived data leave existing notes and cursor alone.
/// Keep the job's pause/failure/attempt policy and restart unpublished input.
pub(crate) fn restart_staging_on_upgrade(tx: &Connection) -> Result<()> {
    if pending(tx)?
        && let Some(mut job) = Job::read(tx)?
    {
        job.clear_data(tx)?;
        job.fence = id();
        job.request = id();
        job.save(tx)?;
    } else {
        tx.execute_batch("DELETE FROM bootstrap_notes; DELETE FROM bootstrap_state")?;
    }
    Ok(())
}

pub(crate) fn status(db: &Connection, sync: &SyncInfo) -> Result<Option<BootstrapInfo>> {
    if !pending(db)? {
        return Ok(None);
    }
    let job = Job::read(db)?;
    let mode = job.as_ref().and_then(|j| {
        if j.legacy {
            Some("legacy_pull")
        } else {
            j.manifest.as_ref().map(|_| "snapshot")
        }
    });
    let phase = if job.as_ref().is_some_and(|j| j.paused) {
        "paused"
    } else if job.as_ref().is_some_and(|j| j.failed)
        || sync.state == "auth_required"
        || sync.state == "error"
    {
        "failed"
    } else if matches!(
        sync.state.as_str(),
        "offline" | "rate_limited" | "server_busy"
    ) {
        "retry_wait"
    } else if job
        .as_ref()
        .and_then(|j| j.manifest.as_ref())
        .is_some_and(|m| job.as_ref().expect("job exists").page < m.total_pages)
    {
        "downloading"
    } else if mode.is_some() {
        "catching_up"
    } else {
        "preparing"
    };
    Ok(Some(BootstrapInfo { mode, phase }))
}

pub(crate) fn inactive(db: &Connection) -> Result<bool> {
    Ok(Job::read(db)?.is_some_and(|j| j.paused || j.failed))
}

pub(crate) fn unstage(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(Immediate)?;
    let paused = Job::read(&tx)?.is_some_and(|j| j.paused);
    tx.execute_batch("DELETE FROM bootstrap_notes; DELETE FROM bootstrap_state")?;
    if paused {
        let mut state = Job::fresh(String::new(), "");
        state.paused = true;
        state.save(&tx)?;
    }
    tx.commit()?;
    Ok(())
}

pub(super) fn pristine(db: &Connection) -> Result<bool> {
    Ok(!db.query_row("SELECT EXISTS(SELECT 1 FROM notes) OR EXISTS(SELECT 1 FROM note_shadows) OR EXISTS(SELECT 1 FROM outbox) OR EXISTS(SELECT 1 FROM purge_requests) OR EXISTS(SELECT 1 FROM imports) OR EXISTS(SELECT 1 FROM local_requests) OR EXISTS(SELECT 1 FROM redirects) OR EXISTS(SELECT 1 FROM sync_state WHERE key='cursor')", [], |r| r.get::<_, bool>(0))?)
}

pub(crate) fn not_ready() -> AppError {
    AppError::new("BOOTSTRAP_NOT_READY", "云笔记正在初始化，请稍后重试")
}

fn invalid() -> AppError {
    AppError::new(
        "BOOTSTRAP_INVALID_RESPONSE",
        "首次同步响应不一致，尚未发布云笔记",
    )
}

fn obsolete() -> AppError {
    AppError {
        code: "SESSION_CHANGED".into(),
        storage_cause: None,
        message: "首次同步空间或会话已变化".into(),
        retryable: true,
    }
}

struct Run<'a> {
    engine: &'a Engine,
    profile: &'a Profile,
    token: &'a str,
    selection: u64,
}

impl Run<'_> {
    // Holds the registry lock while staging/activating, serializing with cancel, reauth,
    // recovery and switch. No call to this guard encloses a network request.
    fn guard(&self) -> Result<MutexGuard<'_, Registry>> {
        let registry = lock(&self.engine.registry)?;
        if registry.selected != self.profile.id
            || self.engine.selection_revision.load(Ordering::SeqCst) != self.selection
            || registry.logged_out.contains(&self.profile.id)
            || !registry
                .profiles
                .iter()
                .any(|p| p.id == self.profile.id && p.kind == "account")
            || lock(&self.engine.tokens)?
                .get(&self.profile.id)
                .map(String::as_str)
                != Some(self.token)
        {
            return Err(obsolete());
        }
        Ok(registry)
    }
    fn check_job(&self, db: &Connection, job: &Job) -> Result<()> {
        if !Job::read(db)?.is_some_and(|j| j.fence == job.fence && !j.paused && !j.failed) {
            return Err(obsolete());
        }
        Ok(())
    }
    fn transact(
        &self,
        db: &mut Connection,
        job: &Job,
        f: impl FnOnce(&Connection) -> Result<()>,
    ) -> Result<()> {
        let _guard = self.guard()?;
        self.check_job(db, job)?;
        let tx = db.transaction_with_behavior(Immediate)?;
        f(&tx)?;
        tx.commit()?;
        Ok(())
    }
    fn request(
        &self,
        db: &Connection,
        job: &Job,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        {
            let _guard = self.guard()?;
            self.check_job(db, job)?;
        }
        let result = self
            .engine
            .api_with_token(self.profile, self.token, method, path, body);
        // AUTH_REQUIRED legitimately clears this token as part of the HTTP call.
        if !result.as_ref().is_err_and(|e| e.code == "AUTH_REQUIRED") {
            let _guard = self.guard()?;
            self.check_job(db, job)?;
        }
        result.map_err(|e| {
            if e.code == "INVALID_REQUEST" {
                invalid()
            } else {
                e
            }
        })
    }
    fn status(&self, db: &Connection, job: &Job) -> Result<bool> {
        let status = self.request(db, job, "GET", STATUS, None)?;
        let epoch = status["epoch"]
            .as_str()
            .filter(|e| valid_id(e))
            .ok_or_else(invalid)?;
        if epoch != job.epoch {
            return Err(AppError::new("SYNC_EPOCH_MISMATCH", "服务器恢复代次已变化"));
        }
        capability(&status)
    }
}

fn capability(status: &Value) -> Result<bool> {
    if status["protocol_version"] != 2 || read_counter(status, "head_seq").is_err() {
        return Err(invalid());
    }
    match status.get("capabilities") {
        None => Ok(false),
        Some(Value::Array(values)) if values.iter().all(Value::is_string) => {
            Ok(values.iter().any(|v| v == CAPABILITY))
        }
        Some(_) => Err(invalid()),
    }
}

impl Engine {
    pub(crate) fn control_bootstrap(&self, profile: &Profile, cancel: bool) -> Result<Value> {
        let mut db = self.open_db(profile)?;
        let registry = lock(&self.registry)?;
        if registry.selected != profile.id {
            return Err(AppError::new("PROFILE_CHANGED", "当前空间已变化"));
        }
        let is_pending = profile.kind == "account" && pending(&db)?;
        if is_pending {
            let mut job = Job::read(&db)?.unwrap_or_else(|| Job::fresh(String::new(), ""));
            job.fence = id();
            job.paused = cancel;
            job.failed = false;
            let tx = db.transaction_with_behavior(Immediate)?;
            if cancel {
                job.clear_data(&tx)?;
            } else {
                job.replacements = 0;
            }
            job.save(&tx)?;
            tx.commit()?;
            lock(&self.statuses)?.remove(&profile.id);
            lock(&self.auto_blocked)?.remove(&profile.id);
            self.event.fetch_add(1, Ordering::SeqCst);
        }
        drop(registry);
        if cancel {
            Ok(json!({"canceled":is_pending}))
        } else {
            if is_pending {
                lock(&self.manual_requested)?.insert(profile.id.clone());
                self.changed(profile);
            }
            Ok(json!(self.sync_info(profile)?))
        }
    }

    pub(crate) fn bootstrap_round(
        &self,
        profile: &Profile,
        db: &mut Connection,
        token: &str,
        epoch: &str,
        server: &Value,
        selection: u64,
    ) -> Result<bool> {
        let run = Run {
            engine: self,
            profile,
            token,
            selection,
        };
        let mut job = {
            let _guard = run.guard()?;
            if !pristine(db)? {
                let tx = db.transaction_with_behavior(Immediate)?;
                tx.execute_batch("DELETE FROM bootstrap_notes; DELETE FROM bootstrap_state; DELETE FROM sync_state WHERE key='bootstrap'")?;
                tx.commit()?;
                return Ok(false);
            }
            let old = Job::read(db)?;
            if old.as_ref().is_some_and(|j| j.paused || j.failed) {
                return Ok(true);
            }
            let session = fingerprint(token);
            match old {
                Some(j) if j.session == session && j.epoch == epoch => j,
                _ => {
                    let j = Job::fresh(session, epoch);
                    let tx = db.transaction_with_behavior(Immediate)?;
                    tx.execute("DELETE FROM bootstrap_notes", [])?;
                    j.save(&tx)?;
                    tx.commit()?;
                    j
                }
            }
        };
        let result = execute(&run, db, &mut job, server);
        if let Err(e) = &result
            && !e.retryable
            && !matches!(e.code.as_str(), "SYNC_EPOCH_MISMATCH" | "AUTH_REQUIRED")
        {
            let fence = job.fence.clone();
            let _guard = run.guard()?;
            if let Some(mut committed) = Job::read(db)?.filter(|j| j.fence == fence && !j.paused) {
                // A page transaction may have failed after advancing the in-memory job.
                // Preserve only the position committed with its staged rows.
                let tx = db.transaction_with_behavior(Immediate)?;
                if e.code == "BOOTSTRAP_CURSOR_INVALID" {
                    committed.clear_data(&tx)?;
                    committed.request = id();
                }
                committed.failed = true;
                committed.save(&tx)?;
                tx.commit()?;
            }
        }
        result.map(|()| true)
    }
}

fn read_counter(value: &Value, key: &str) -> Result<i64> {
    counter(value[key].as_str().ok_or_else(invalid)?).map_err(|_| invalid())
}
fn decode_manifest(response: &Value, epoch: &str) -> Result<Manifest> {
    let m: Manifest = serde_json::from_value(response.clone()).map_err(|_| invalid())?;
    let h = counter(&m.snapshot_cursor).map_err(|_| invalid())?;
    if !valid_id(&m.snapshot_id)
        || m.epoch != epoch
        || m.total_rows < 0
        || m.total_pages < 0
        || (m.total_rows == 0) != (h == 0)
        || (m.total_pages == 0) != (h == 0)
        || m.total_pages > m.total_rows
        || i64::from(m.total_pages) * 50 < i64::from(m.total_rows)
    {
        return Err(invalid());
    }
    Ok(m)
}

fn read_notes(response: &Value, key: &str) -> Result<Vec<WireNote>> {
    let entries = response[key]
        .as_array()
        .filter(|v| v.len() <= 50)
        .ok_or_else(invalid)?;
    let mut notes = Vec::with_capacity(entries.len());
    for entry in entries {
        if entry.get("purged").is_none() || entry.get("conflict").is_none() {
            return Err(invalid());
        }
        let n: WireNote = serde_json::from_value(entry.clone()).map_err(|_| invalid())?;
        let valid_time =
            |s: &str| s.ends_with('Z') && chrono::DateTime::parse_from_rfc3339(s).is_ok();
        if !valid_id(&n.id)
            || n.content.len() > MAX_CONTENT
            || n.content.contains('\r')
            || counter(&n.rev).map_err(|_| invalid())? < 1
            || counter(&n.seq).map_err(|_| invalid())? < 1
            || !valid_time(&n.created_at)
            || !valid_time(&n.updated_at)
            || n.purged && (!n.deleted || !n.content.is_empty() || n.conflict.is_some())
            || n.conflict.as_ref().is_some_and(|c| {
                !valid_id(&c.source_note_id)
                    || !valid_id(&c.source_device_id)
                    || !valid_id(&c.source_op_id)
                    || !valid_time(&c.detected_at)
                    || !matches!(
                        c.reason.as_str(),
                        "stale_edit" | "stale_delete" | "edit_after_delete"
                    )
            })
        {
            return Err(invalid());
        }
        notes.push(n);
    }
    Ok(notes)
}

fn replace_stage(
    run: &Run<'_>,
    db: &mut Connection,
    job: &mut Job,
    legacy: bool,
    replacement: Option<Manifest>,
) -> Result<()> {
    let _guard = run.guard()?;
    run.check_job(db, job)?;
    let tx = db.transaction_with_behavior(Immediate)?;
    if !legacy {
        if job.replacements >= 2 {
            return Err(AppError::new(
                "BOOTSTRAP_EXPIRED",
                "快照多次失效，请手动重试",
            ));
        }
        job.replacements += 1;
    }
    job.clear_data(&tx)?;
    job.legacy = legacy;
    if let Some(m) = replacement {
        job.cursor.clone_from(&m.snapshot_cursor);
        job.manifest = Some(m);
    } else {
        job.request = id();
    }
    job.save(&tx)?;
    tx.commit()?;
    run.engine.event.fetch_add(1, Ordering::SeqCst);
    Ok(())
}

fn execute(run: &Run<'_>, db: &mut Connection, job: &mut Job, server: &Value) -> Result<()> {
    let mut enabled = capability(server)?;
    loop {
        if !job.legacy && !enabled {
            replace_stage(run, db, job, true, None)?;
        }
        if !job.legacy {
            let start = run.request(
                db,
                job,
                "POST",
                START,
                Some(&json!({"epoch":job.epoch,"request_id":job.request})),
            );
            let response = match start {
                Ok(value) => value,
                Err(e) if e.code == "BOOTSTRAP_TOO_LARGE" => {
                    replace_stage(run, db, job, true, None)?;
                    continue;
                }
                Err(e) if matches!(e.code.as_str(), "NOT_FOUND" | "BOOTSTRAP_EXPIRED") => {
                    enabled = run.status(db, job)?;
                    if enabled {
                        replace_stage(run, db, job, false, None)?;
                    }
                    continue;
                }
                Err(e) => return Err(e),
            };
            let m = decode_manifest(&response, &job.epoch)?;
            match job.manifest.as_ref() {
                Some(old) if old.snapshot_id != m.snapshot_id => {
                    replace_stage(run, db, job, false, Some(m.clone()))?
                }
                Some(old) if old != &m => return Err(invalid()),
                None => {
                    job.cursor.clone_from(&m.snapshot_cursor);
                    job.manifest = Some(m.clone());
                    run.transact(db, job, |tx| job.save(tx))?;
                    run.engine.event.fetch_add(1, Ordering::SeqCst);
                }
                _ => (),
            }
            let mut restart = false;
            while job.page < m.total_pages {
                let path = format!(
                    "{START}/{}/pages/{}?epoch={}",
                    m.snapshot_id, job.page, job.epoch
                );
                let response = match run.request(db, job, "GET", &path, None) {
                    Ok(v) => v,
                    Err(e) if matches!(e.code.as_str(), "NOT_FOUND" | "BOOTSTRAP_EXPIRED") => {
                        enabled = run.status(db, job)?;
                        if enabled {
                            replace_stage(run, db, job, false, None)?;
                        }
                        restart = true;
                        break;
                    }
                    Err(e) => return Err(e),
                };
                stage_snapshot_page(run, db, job, &m, &response)?;
            }
            if restart {
                continue;
            }
        }
        let catchup = chase(run, db, job);
        if catchup.as_ref().is_err_and(|e| e.code == "CURSOR_INVALID") {
            let _ = run.status(db, job)?;
            return Err(AppError::new(
                "BOOTSTRAP_CURSOR_INVALID",
                "首次同步位置异常，请手动重试",
            ));
        }
        catchup?;
        // Confirm the pinned account/epoch just before installation, including on an empty space.
        enabled = run.status(db, job)?;
        if !job.legacy && !enabled {
            continue;
        }
        activate(run, db, job)?;
        return Ok(());
    }
}

fn stage_snapshot_page(
    run: &Run<'_>,
    db: &mut Connection,
    job: &mut Job,
    m: &Manifest,
    response: &Value,
) -> Result<()> {
    if decode_manifest(response, &job.epoch)? != *m
        || response["page"].as_i64() != Some(i64::from(job.page))
    {
        return Err(invalid());
    }
    let notes = read_notes(response, "notes")?;
    let h = counter(&m.snapshot_cursor).map_err(|_| invalid())?;
    let mut last_id = job.last_id.clone();
    let mut max_seq = job.max_seq;
    if notes.is_empty() {
        return Err(invalid());
    }
    for n in &notes {
        let seq = counter(&n.seq).map_err(|_| invalid())?;
        if n.id <= last_id || seq > h {
            return Err(invalid());
        }
        last_id.clone_from(&n.id);
        max_seq = max_seq.max(seq);
    }
    let rows = job
        .rows
        .checked_add(notes.len() as i32)
        .ok_or_else(invalid)?;
    let remaining = m.total_pages - job.page - 1;
    if rows > m.total_rows
        || m.total_rows - rows < remaining
        || i64::from(m.total_rows - rows) > i64::from(remaining) * 50
        || remaining == 0 && max_seq != h
    {
        return Err(invalid());
    }
    job.rows = rows;
    job.last_id = last_id;
    job.max_seq = max_seq;
    job.page += 1;
    let projections = notes.iter().map(prepare_projection).collect::<Vec<_>>();
    run.transact(db, job, |tx| {
        for (n, projection) in notes.iter().zip(&projections) {
            let added = tx.execute(
                "INSERT OR IGNORE INTO bootstrap_notes(id,seq,snapshot,projection) VALUES(?1,?2,?3,?4)",
                params![n.id, counter(&n.seq)?, serde_json::to_string(n)?, projection],
            )?;
            if added != 1 {
                return Err(invalid());
            }
        }
        job.save(tx)
    })?;
    if remaining == 0 {
        run.engine.event.fetch_add(1, Ordering::SeqCst);
    }
    Ok(())
}

fn chase(run: &Run<'_>, db: &mut Connection, job: &mut Job) -> Result<()> {
    while job.until.as_ref() != Some(&job.cursor) {
        let mut path = format!(
            "/v1/sync/pull?epoch={}&cursor={}&limit=50",
            job.epoch, job.cursor
        );
        if let Some(until) = &job.until {
            path.push_str(&format!("&until={until}"));
        }
        let response = run.request(db, job, "GET", &path, None)?;
        if response["epoch"].as_str() != Some(&job.epoch) {
            return Err(invalid());
        }
        let mut seq = counter(&job.cursor)?;
        let until = read_counter(&response, "until")?;
        let next = read_counter(&response, "next_cursor")?;
        let notes = read_notes(&response, "changes")?;
        let more = response["has_more"].as_bool().ok_or_else(invalid)?;
        if until < next
            || next < seq
            || job.until.as_ref().is_some_and(|u| *u != until.to_string())
            || more != (next < until)
            || (more && notes.is_empty())
        {
            return Err(invalid());
        }
        for n in &notes {
            seq = seq.checked_add(1).ok_or_else(invalid)?;
            if counter(&n.seq).map_err(|_| invalid())? != seq {
                return Err(invalid());
            }
        }
        if seq != next {
            return Err(invalid());
        }
        job.cursor = next.to_string();
        job.until = Some(until.to_string());
        let projections = notes.iter().map(prepare_projection).collect::<Vec<_>>();
        run.transact(db, job, |tx| {
            for (n, projection) in notes.iter().zip(&projections) {
                let prior: Option<String> = tx.query_row("SELECT snapshot FROM bootstrap_notes WHERE id=?1", [&n.id], |r| r.get(0)).optional()?;
                let revision = counter(&n.rev)?;
                if let Some(prior) = prior {
                    let prior: WireNote = serde_json::from_str(&prior)?;
                    if prior.purged || counter(&prior.rev)?.checked_add(1) != Some(revision) { return Err(invalid()); }
                } else if revision != 1 { return Err(invalid()); }
                tx.execute("INSERT INTO bootstrap_notes(id,seq,snapshot,projection) VALUES(?1,?2,?3,?4)
                    ON CONFLICT(id) DO UPDATE SET seq=excluded.seq,snapshot=excluded.snapshot,projection=excluded.projection",
                    params![n.id, counter(&n.seq)?, serde_json::to_string(n)?, projection])?;
            }
            job.save(tx)
        })?;
    }
    Ok(())
}

fn prepare_projection(note: &WireNote) -> Option<String> {
    crate::attachments::derive_note(&note.content).map(|value| value.to_string())
}

fn activate(run: &Run<'_>, db: &mut Connection, job: &Job) -> Result<()> {
    let stamp = now();
    run.transact(db, job, |tx| {
        if !pending(tx)? || !pristine(tx)? {
            return Err(obsolete());
        }
        let mut query =
            tx.prepare("SELECT snapshot,projection FROM bootstrap_notes ORDER BY id")?;
        let mut rows = query.query([])?;
        while let Some(row) = rows.next()? {
            let snapshot: String = row.get(0)?;
            db::install_prepared_note(tx, serde_json::from_str(&snapshot)?, row.get(1)?)?;
        }
        db::set_state(tx, "epoch", &job.epoch)?;
        db::set_state(tx, "cursor", &job.cursor)?;
        db::set_state(tx, "until", &job.cursor)?;
        db::set_state(tx, "last_success", &stamp)?;
        db::set_state(tx, "bootstrap", "complete")?;
        tx.execute_batch("DELETE FROM bootstrap_notes; DELETE FROM bootstrap_state")?;
        Ok(())
    })?;
    // Ask the normal coordinator to catch changes beyond C, without delaying publication.
    let mut info = SyncInfo::new("synced");
    info.last_success = Some(stamp);
    if let Ok(_guard) = run.guard() {
        lock(&run.engine.statuses)?.insert(run.profile.id.clone(), info);
    }
    run.engine.changed(run.profile);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_initial_sync_rejects_stale_stopped_and_nonempty_spaces_before_network() {
        let root = tempfile::tempdir().unwrap();
        let mut engine =
            Engine::open(root.path().join("qa"), Arc::new(TestCredentials), true).unwrap();
        engine.cli_mode = true;
        let profile = Profile {
            id: id(),
            kind: "account".into(),
            server_url: Some("https://example.invalid".into()),
            username: Some("fixture".into()),
            user_id: Some(id()),
            device_id: Some(id()),
            read_only: false,
            ..Profile::local()
        };
        {
            let mut registry = engine.registry.lock().unwrap();
            registry.selected = profile.id.clone();
            engine.dataset.add_fixture(&mut registry, profile.clone());
        }
        let checked = |profile_id: &str| {
            engine.dispatch(&json!({"action":"sync","wait":true,"bootstrap_only":true,"profile_id":profile_id}))
                .unwrap_err().code
        };
        let db = engine.open_db(&profile).unwrap();
        assert_eq!(checked("local"), "PROFILE_CHANGED");
        db::set_state(&db, "bootstrap", "complete").unwrap();
        assert_eq!(checked(&profile.id), "BOOTSTRAP_NOT_READY");
        db::set_state(&db, "bootstrap", "pending").unwrap();
        engine.control_bootstrap(&profile, true).unwrap();
        assert_eq!(checked(&profile.id), "BOOTSTRAP_NOT_READY");
        assert!(Job::read(&db).unwrap().unwrap().paused);
        engine.control_bootstrap(&profile, false).unwrap();
        assert!(!inactive(&db).unwrap());
        db::set_state(&db, "cursor", "7").unwrap();
        assert_eq!(checked(&profile.id), "BOOTSTRAP_NOT_READY");
        assert_eq!(db::get_state(&db, "cursor").unwrap().as_deref(), Some("7"));
    }

    #[test]
    fn activation_rolls_back_notes_shadows_fts_and_cursor_together() {
        let root = std::env::temp_dir().join(format!("djhx-activation-{}", id()));
        let engine = Engine::open(root.clone(), Arc::new(TestCredentials), true).unwrap();
        let profile = Profile {
            id: id(),
            kind: "account".into(),
            server_url: Some("https://example.invalid".into()),
            username: Some("fixture".into()),
            user_id: Some(id()),
            device_id: Some(id()),
            read_only: false,
            ..Profile::local()
        };
        {
            let mut registry = engine.registry.lock().unwrap();
            registry.selected = profile.id.clone();
            engine.dataset.add_fixture(&mut registry, profile.clone());
        }
        let token = "only used as an in-memory test marker";
        engine
            .tokens
            .lock()
            .unwrap()
            .insert(profile.id.clone(), token.into());
        let run = Run {
            engine: &engine,
            profile: &profile,
            token,
            selection: 0,
        };
        let mut db = db::open(&engine.path(&profile)).unwrap();
        let epoch = id();
        let mut job = Job::fresh(fingerprint(token), &epoch);
        job.cursor = "2".into();
        job.until = Some("2".into());
        job.save(&db).unwrap();
        db::set_state(&db, "bootstrap", "pending").unwrap();
        let ids = [
            "00000000-0000-4000-8000-000000000001",
            "00000000-0000-4000-8000-000000000002",
        ];
        for (i, note_id) in ids.iter().enumerate() {
            let wire = WireNote {
                id: (*note_id).into(),
                content: "bootstrap marker".into(),
                deleted: false,
                purged: false,
                rev: "1".into(),
                seq: (i + 1).to_string(),
                conflict: None,
                created_at: now(),
                updated_at: now(),
            };
            db.execute(
                "INSERT INTO bootstrap_notes(id,seq,snapshot) VALUES(?1,?2,?3)",
                params![
                    wire.id,
                    (i + 1) as i64,
                    serde_json::to_string(&wire).unwrap()
                ],
            )
            .unwrap();
        }
        db.execute_batch("CREATE TEMP TRIGGER fail_activation BEFORE INSERT ON notes WHEN NEW.id='00000000-0000-4000-8000-000000000002' BEGIN SELECT RAISE(ABORT, 'injected activation failure'); END").unwrap();
        assert_eq!(
            activate(&run, &mut db, &job).unwrap_err().code,
            "LOCAL_STORAGE_FAILED"
        );
        assert!(db::get_state(&db, "cursor").unwrap().is_none());
        assert!(pending(&db).unwrap());
        assert!(db::shadow(&db, ids[0]).unwrap().is_none());
        assert!(db::search_notes(&db, "marker", false).unwrap().is_empty());
        assert_eq!(
            db.query_row("SELECT count(*) FROM bootstrap_notes", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            2
        );
        db.execute_batch("DROP TRIGGER fail_activation").unwrap();
        activate(&run, &mut db, &job).unwrap();
        assert_eq!(db::get_state(&db, "cursor").unwrap().as_deref(), Some("2"));
        assert!(!pending(&db).unwrap());
        assert!(db::shadow(&db, ids[0]).unwrap().is_some());
        assert_eq!(db::search_notes(&db, "marker", false).unwrap().len(), 2);
        drop(db);
        drop(engine);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn schema_five_keeps_v4_notes_fts_and_frozen_outbox_without_enrolling_old_space() {
        let root = std::env::temp_dir().join(format!("djhx-bootstrap-v4-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("account.sqlite");
        let mut db = db::open_at_version(&path, 4).unwrap();
        let tx = db.transaction().unwrap();
        let note = db::create(&tx, "synthetic offline marker".into(), &id(), true).unwrap();
        tx.commit().unwrap();
        let (op, _) = db::freeze(&mut db).unwrap().unwrap();
        drop(db);

        let mut upgraded = db::open(&path).unwrap();
        assert!(!pending(&upgraded).unwrap());
        assert_eq!(
            db::note(&upgraded, &note.id).unwrap().content,
            "synthetic offline marker"
        );
        assert_eq!(
            db::backfill::step(&mut upgraded).unwrap(),
            db::backfill::Step::Done
        );
        assert_eq!(
            db::search_notes(&upgraded, "offline", false).unwrap().len(),
            1
        );
        assert_eq!(
            db::freeze(&mut upgraded).unwrap().unwrap().0.op_id,
            op.op_id
        );
        let backup = Connection::open(path.with_extension("before-v5.sqlite")).unwrap();
        assert_eq!(
            backup
                .pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
                .unwrap(),
            4
        );
        drop(backup);
        drop(upgraded);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn schema_six_discards_only_unpublished_stage_and_preserves_pause_failure_and_budget() {
        let root = std::env::temp_dir().join(format!("djhx-bootstrap-v5-{}", id()));
        std::fs::create_dir(&root).unwrap();
        let path = root.join("account.sqlite");
        let old = db::open_at_version(&path, 5).unwrap();
        db::set_state(&old, "bootstrap", "pending").unwrap();
        let mut job = Job::fresh("test-fingerprint".into(), &id());
        job.paused = true;
        job.failed = true;
        job.replacements = 2;
        job.legacy = true;
        job.cursor = "7".into();
        job.until = Some("15".into());
        job.save(&old).unwrap();
        old.execute(
            "INSERT INTO bootstrap_notes(id,seq,snapshot) VALUES(?1,7,'unused synthetic data')",
            [id()],
        )
        .unwrap();
        drop(old);

        let db = db::open(&path).unwrap();
        let restarted = Job::read(&db).unwrap().unwrap();
        assert!(pending(&db).unwrap());
        assert!(restarted.paused && restarted.failed && restarted.legacy);
        assert_eq!(restarted.replacements, 2);
        assert_eq!(restarted.epoch, job.epoch);
        assert_eq!(restarted.session, job.session);
        assert_ne!(restarted.request, job.request);
        assert_ne!(restarted.fence, job.fence);
        assert_eq!(restarted.cursor, "0");
        assert!(restarted.until.is_none());
        assert!(db::get_state(&db, "cursor").unwrap().is_none());
        assert_eq!(
            db.query_row("SELECT count(*) FROM bootstrap_notes", [], |r| r
                .get::<_, i64>(0))
                .unwrap(),
            0
        );
        assert!(db::list(&db, "", false).unwrap().is_empty());
        assert!(path.with_extension("before-v6.sqlite").is_file());
        drop(db);
        std::fs::remove_dir_all(root).unwrap();
    }

    struct TestCredentials;
    impl CredentialStore for TestCredentials {
        fn load(&self, _: String) -> Option<String> {
            None
        }
        fn save(&self, _: String, _: String) -> bool {
            false
        }
        fn remove(&self, _: String) {}
    }
}
