//! Scoped, one-shot command operations. Network results are recorded by the core
//! at the same commit boundary as outbox removal.
use super::*;

pub(crate) fn receipt_key(id: &str, generation: i64) -> String {
    format!("mxm.receipt.{id}.{generation}")
}
pub(crate) fn mark(db: &Connection, n: &LocalNote, tracked: bool) -> Result<()> {
    if tracked {
        // A retried create returns the original identity; preserve any terminal receipt.
        db.execute(
            "INSERT OR IGNORE INTO sync_state(key,value) VALUES(?1,?2)",
            params![receipt_key(&n.id, n.generation), r#"{"sync":"pending"}"#],
        )?;
    }
    Ok(())
}
pub(crate) fn purge_key(id: &str, g: i64) -> String {
    format!("mxm.purge.{id}.{g}")
}
pub(crate) fn store_purge(db: &Connection, id: &str, generation: i64, row: &Value) -> Result<()> {
    let key = purge_key(id, generation);
    let serialized = row.to_string();
    if let Some(op) = row["op_id"].as_str() {
        db::set_state(db, &format!("{key}.{op}"), &serialized)?;
    }
    db::set_state(db, &key, &serialized)
}
impl Engine {
    pub(crate) fn write_receipt(&self, profile: &Profile, req: &Value) -> Result<Value> {
        let id = text(req, "id")?;
        let generation = counter(&text(req, "generation")?)?;
        let purge = req["purge"] == true;
        let key = if purge {
            let key = purge_key(&id, generation);
            match req["op_id"].as_str() {
                Some(op) if valid_id(op) => format!("{key}.{op}"),
                None => key,
                _ => return Err(AppError::new("INVALID_REQUEST", "操作 ID 无效")),
            }
        } else {
            receipt_key(&id, generation)
        };
        let db = self.open_db(profile)?;
        let raw = db::get_state(&db, &key)?
            .ok_or_else(|| AppError::new("RECEIPT_NOT_FOUND", "没有这次本地提交记录"))?;
        let mut row: Value = serde_json::from_str(&raw)?;
        if row["sync"] != "pending" {
            return Ok(row);
        }
        let note = db::note(&db, &id)?;
        if purge {
            row["purge_state"] = json!(note.purge_state);
            if note.purge_state == "rejected" {
                row["sync"] = json!("rejected")
            }
            if note.purge_state == "purged" {
                row["sync"] = json!("observed_purged");
                // A pull may install the immutable tombstone and clear purge_requests
                // after a lost POST response. Replay only a previously dispatched fingerprint.
                if req["action"] == "confirm_observed_purge"
                    && row["base_rev"].is_string()
                    && db::get_state(&db, "epoch")?.as_deref() == row["epoch"].as_str()
                {
                    let payload = json!({"epoch":row["epoch"],"base_rev":row["base_rev"],"op_id":row["op_id"],"note_id":id});
                    let Some(answer) = self.cli_confirm_purge(profile, &payload, &mut row)? else {
                        return Ok(row);
                    };
                    let wire: WireNote = serde_json::from_value(answer["note"].clone())?;
                    let shadow = db::shadow(&db, &id)?
                        .ok_or_else(|| AppError::new("RECOVERY_REQUIRED", "缺少永久删除标记"))?;
                    if answer["epoch"] != row["epoch"]
                        || wire.id != id
                        || !wire.purged
                        || !wire.deleted
                        || !wire.content.is_empty()
                        || wire.conflict.is_some()
                        || wire.rev != shadow.rev
                        || wire.seq != shadow.seq
                    {
                        return Err(AppError::new("INVALID_REQUEST", "永久删除回执不匹配"));
                    }
                    row = json!({"sync":"synced","op_id":row["op_id"],"purge_state":"purged","rev":wire.rev,"seq":wire.seq});
                    let tx = db.unchecked_transaction()?;
                    store_purge(&tx, &id, generation, &row)?;
                    tx.commit()?;
                }
            }
        } else {
            let frozen: bool = db.query_row(
                "SELECT EXISTS(SELECT 1 FROM outbox WHERE note_id=?1 AND frozen_generation=?2)",
                params![id, generation],
                |r| r.get(0),
            )?;
            if note.generation > generation && !frozen {
                row["sync"] = json!("superseded")
            } else if note.deleted && note.base_rev == 0 && !frozen {
                row["sync"] = json!("local_only")
            }
        }
        Ok(row)
    }

    pub(crate) fn resolve_conflict(&self, profile: &Profile, req: &Value) -> Result<Value> {
        let _guard = self.writable(profile)?;
        let mut db = self.open_db(profile)?;
        let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let copy = db::note(&tx, &text(req, "copy_id")?)?;
        let source_id = &copy
            .conflict
            .as_ref()
            .ok_or_else(|| AppError::new("NOT_CONFLICT", "所选笔记不是冲突副本"))?
            .source_note_id;
        let original = db::note(&tx, source_id)?;
        if [&original, &copy]
            .iter()
            .any(|n| matches!(n.purge_state.as_str(), "pending" | "purged"))
        {
            return Err(AppError::new(
                "NOTE_PURGED",
                "涉及的笔记已彻底删除或正在等待删除",
            ));
        }
        if copy.id == original.id
            || original.generation != counter(&text(req, "original_generation")?)?
            || copy.generation != counter(&text(req, "copy_generation")?)?
        {
            return Err(AppError::new(
                "LOCAL_GENERATION_CONFLICT",
                "原笔记或副本已变化",
            ));
        }
        let target = text(req, "target_id")?;
        let mut n = if target == original.id {
            original
        } else if target == copy.id {
            copy.clone()
        } else {
            return Err(AppError::new("INVALID_REQUEST", "目标不属于这对笔记"));
        };
        if n.deleted || matches!(n.purge_state.as_str(), "pending" | "purged") {
            return Err(AppError::new("NOTE_DELETED", "请先恢复目标笔记"));
        }
        if n.generation == n.acknowledged
            && let Some(shadow) = db::shadow(&tx, &n.id)?
        {
            n.base_rev = counter(&shadow.rev)?;
        }
        n.purge_state = "none".into();
        n.content = content(text(req, "content")?)?;
        n.generation += 1;
        n.updated_at = now();
        db::put(&tx, &n)?;
        mark(&tx, &n, true)?;
        tx.commit()?;
        self.changed(profile);
        Ok(
            json!({"id":n.id,"generation":n.generation.to_string(),"copy_id":copy.id,"original_id":source_id}),
        )
    }
}
