use super::*;
use crate::attachments::transfer::{PENDING_LIMIT, can_queue_uploads};
use std::collections::BTreeSet;

struct CopiedImage {
    digest: String,
    object: Object,
    staged: Option<Staged>,
}

impl Engine {
    pub(crate) fn import(&self, request: &Value, target: &Profile) -> Result<Value> {
        if target.kind != "account" {
            return Err(AppError::new("INVALID_REQUEST", "请选择要导入的账号空间"));
        }
        let source =
            self.fixed_profile(request["source_profile_id"].as_str().unwrap_or("local"))?;
        if source.kind != "local"
            && !(source.kind == "recovery"
                && source.user_id == target.user_id
                && source.server_url == target.server_url)
        {
            return Err(AppError::new(
                "INVALID_REQUEST",
                "不允许在账号间自动复制笔记",
            ));
        }
        let text_only = match request["attachments"].as_str() {
            None if request["attachments"].is_null() => false,
            Some("complete") => false,
            Some("text") => true,
            _ => return Err(invalid()),
        };
        let ids: Option<HashSet<&str>> = request["ids"]
            .as_array()
            .map(|ids| ids.iter().filter_map(Value::as_str).collect());
        let selection = self.selection_revision.load(Ordering::Acquire);
        if request["selection_revision"]
            .as_str()
            .is_some_and(|anchor| anchor.parse::<u64>().ok() != Some(selection))
        {
            return Err(AppError::new(
                "PROFILE_CHANGED",
                "空间已变化，请重新确认复制",
            ));
        }
        drop(self.writable(target)?);
        let source_db = self.open_db(&source)?;
        let mut target_db = self.open_db(target)?;
        let from_trash = self.cli_mode && request["from_trash"] == true;
        let accept_epoch = request["accept_epoch_change"]
            .as_str()
            .filter(|_| self.cli_mode);
        let archive = if self.cli_mode && source.kind == "recovery" {
            lock(&self.registry)?
                .origins
                .get(&source.id)
                .filter(|o| o.reason == "archive_restore")
                .cloned()
        } else {
            None
        };
        if let Some(origin) = archive {
            if ids.as_ref().is_none_or(HashSet::is_empty) {
                return Err(invalid());
            }
            let token = self.token(target)?;
            let status = self.api_with_token(target, &token, "GET", "/v1/sync/status", None)?;
            let epoch = text(&status, "epoch")?;
            let head = counter(&text(&status, "head_seq")?)?;
            let cursor =
                counter(&db::get_state(&target_db, "cursor")?.unwrap_or_else(|| "0".into()))?;
            if cursor > head
                || status["protocol_version"] != 2
                || !valid_id(&epoch)
                || db::get_state(&target_db, "epoch")?.as_deref() != Some(&epoch)
            {
                return Err(AppError::new(
                    "RECOVERY_SYNC_REQUIRED",
                    "请先同步当前账号空间",
                ));
            }
            if accept_epoch.is_some_and(|v| v != epoch)
                || (origin.epoch.as_deref() != Some(&epoch) && accept_epoch != Some(&epoch))
            {
                return Ok(json!({"ok":false,"error":{"code":"RECOVERY_EPOCH_CHANGED"},
                    "source_space":source.id,"target_space":target.id,"archive_epoch":origin.epoch,"current_epoch":epoch}));
            }
        } else if from_trash || accept_epoch.is_some() {
            return Err(invalid());
        }
        let _slot = self
            .attachment_work
            .try_lock()
            .map_err(|_| AppError::new("ATTACHMENT_BUSY", "正在处理其他图片，请稍后重试"))?;
        let mut blocked = Vec::new();
        let mut omitted = BTreeSet::new();
        let mut selected_missing = ids.clone().unwrap_or_default();
        let mut imported = 0;
        let mut created = Vec::new();
        for note in db::list(&source_db, "", from_trash)? {
            if matches!(note.purge_state.as_str(), "pending" | "purged") {
                continue;
            }
            selected_missing.remove(note.id.as_str());
            if ids
                .as_ref()
                .is_some_and(|ids| !ids.contains(note.id.as_str()))
                || already_copied(&target_db, &source.id, &note)?
            {
                continue;
            }
            let references = image_references(&note.content);
            let digests = references.as_ref().map(|refs| {
                refs.iter()
                    .map(|r| r.digest.as_str())
                    .collect::<BTreeSet<_>>()
            });
            let mut copies = Vec::new();
            if !text_only {
                let issues = match digests {
                    Ok(digests) => self.stage_note_images(
                        &source,
                        &source_db,
                        target,
                        &target_db,
                        &digests,
                        &mut copies,
                    )?,
                    Err(_) => Some(("ATTACHMENT_REFERENCE_LIMIT", Vec::new())),
                };
                if let Some((reason, missing)) = issues {
                    blocked.push(json!({"id":note.id,"reason":reason,"digests":missing}));
                    continue;
                }
            } else if let Ok(digests) = digests {
                omitted.extend(digests.into_iter().map(str::to_owned));
            }
            let _writable = self.writable(target)?;
            if self.selection_revision.load(Ordering::Acquire) != selection {
                return Err(AppError::new("PROFILE_CHANGED", "空间已变化，复制已停止"));
            }
            let tx = target_db.transaction_with_behavior(Immediate)?;
            if already_copied(&tx, &source.id, &note)? {
                continue;
            }
            if !copies.is_empty() {
                self.require_image_write(target, &tx)?;
            }
            if !copies.is_empty()
                && !can_queue_uploads(
                    &tx,
                    copies
                        .iter()
                        .map(|image| (image.digest.clone(), image.object.size)),
                )?
            {
                blocked
                    .push(json!({"id":note.id,"reason":"ATTACHMENT_PENDING_LIMIT","digests":[]}));
                continue;
            }
            for image in &copies {
                if image.staged.is_some() {
                    image.object.publish(&tx, &image.digest)?;
                }
                enqueue_upload(&tx, &image.digest)?;
            }
            let mut copy = note.clone();
            if from_trash {
                copy.deleted = false;
                copy.purge_state = "none".into();
            }
            copy.id = id();
            copy.generation = 1;
            copy.acknowledged = 0;
            copy.base_rev = 0;
            copy.created_at = now();
            copy.updated_at = copy.created_at.clone();
            copy.conflict = None;
            db::put(&tx, &copy)?;
            crate::cli_operations::mark(&tx, &copy, self.cli_mode)?;
            tx.execute(
                "INSERT INTO imports VALUES(?1,?2,?3,?4)",
                params![source.id, note.id, note.generation, copy.id],
            )?;
            for image in &mut copies {
                if let Some(staged) = &mut image.staged {
                    staged.keep_on_commit_attempt();
                }
            }
            tx.commit()?;
            if self.cli_mode {
                created.push(json!({"id":copy.id,"generation":copy.generation.to_string()}));
            }
            imported += 1;
        }
        if self.cli_mode {
            for id in selected_missing {
                blocked.push(json!({"id":id,"reason":"SOURCE_NOTE_UNAVAILABLE"}));
            }
        }
        self.changed(target);
        let mut report =
            json!({"imported":imported,"blocked":blocked,"omitted_attachments":omitted});
        if self.cli_mode {
            report["created"] = json!(created)
        }
        Ok(report)
    }

    fn stage_note_images(
        &self,
        source: &Profile,
        source_db: &Connection,
        target: &Profile,
        target_db: &Connection,
        digests: &BTreeSet<&str>,
        copies: &mut Vec<CopiedImage>,
    ) -> Result<Option<(&'static str, Vec<String>)>> {
        if !digests.is_empty() && !enabled(target_db)? {
            return Ok(Some((
                "ATTACHMENTS_NOT_AVAILABLE",
                digests.iter().map(|&d| d.to_owned()).collect(),
            )));
        }
        let mut missing = Vec::new();
        let mut staged_bytes = 0_i64;
        for &digest in digests {
            if let Some(existing) = object(target_db, digest)?
                && existing
                    .read(&self.dataset.space_dir(target), digest)
                    .is_ok()
            {
                copies.push(CopiedImage {
                    digest: digest.into(),
                    object: existing,
                    staged: None,
                });
                continue;
            }
            let Some(mut meta) = object(source_db, digest)? else {
                missing.push(digest.to_owned());
                continue;
            };
            staged_bytes += i64::from(meta.size);
            if staged_bytes > PENDING_LIMIT {
                return Ok(Some(("ATTACHMENT_PENDING_LIMIT", Vec::new())));
            }
            let Ok(bytes) = meta.read(&self.dataset.space_dir(source), digest) else {
                missing.push(digest.to_owned());
                continue;
            };
            meta.generation = id();
            let staged =
                Staged::prepare(&self.dataset.space_dir(target), &meta.generation, &bytes)?;
            copies.push(CopiedImage {
                digest: digest.into(),
                object: meta,
                staged: Some(staged),
            });
        }
        Ok((!missing.is_empty()).then_some(("ATTACHMENT_IMPORT_INCOMPLETE", missing)))
    }
}

fn already_copied(db: &Connection, source: &str, note: &LocalNote) -> Result<bool> {
    Ok(db.query_row("SELECT EXISTS(SELECT 1 FROM imports WHERE source_profile_id=?1 AND source_note_id=?2 AND source_generation=?3)",
        params![source,note.id,note.generation], |r| r.get(0))?)
}
