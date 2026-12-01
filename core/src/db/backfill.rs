//! Resumable projection migration. Formal notes, shadows and cursors are not staging data.
use super::*;
use crate::Engine;
use rusqlite::TransactionBehavior::Immediate;
use std::collections::HashSet;
use std::sync::{Arc, mpsc};
use std::thread;
use std::time::Duration;

const STEP_ROWS: usize = 32;
const STEP_BYTES: usize = 4 * MAX_CONTENT;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Step {
    Idle,
    More,
    Done,
}

pub(crate) fn pending(db: &Connection) -> Result<bool> {
    Ok(db.query_row(
        "SELECT EXISTS(SELECT 1 FROM note_search_backfill)",
        [],
        |r| r.get(0),
    )?)
}

pub(crate) fn step(db: &mut Connection) -> Result<Step> {
    if !pending(db)? {
        return Ok(Step::Idle);
    }
    let tx = db.transaction_with_behavior(Immediate)?;
    let bounds: Option<(Option<i64>, i64)> = tx
        .query_row(
            "SELECT through_rowid,ceiling_rowid FROM note_search_backfill",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .optional()?;
    let Some((mut through, ceiling)) = bounds else {
        return Ok(Step::Idle);
    };
    // Separate the first page from subsequent pages so the query planner can
    // seek to the lower rowid bound. Never scan the already completed range.
    let rows: Vec<(i64, bool)> = {
        let bounds = if through.is_some() {
            "n.rowid>?1 AND n.rowid<=?2"
        } else {
            "n.rowid<=?2"
        };
        let sql = format!(
            "SELECT n.rowid,e.rowid IS NOT NULL FROM notes n LEFT JOIN note_search_early e ON e.rowid=n.rowid WHERE {bounds} ORDER BY n.rowid LIMIT ?3"
        );
        let mut statement = tx.prepare(&sql)?;
        statement
            .query_map(params![through, ceiling, STEP_ROWS as i64], |r| {
                Ok((r.get(0)?, r.get(1)?))
            })?
            .collect::<rusqlite::Result<_>>()?
    };
    let mut bytes = 0;
    let mut consumed = 0;
    for &(rowid, live_write) in &rows {
        if !live_write {
            let size = tx.query_row(
                "SELECT length(CAST(content AS BLOB)) FROM notes WHERE rowid=?",
                [rowid],
                |r| r.get::<_, u32>(0),
            )? as usize;
            // Old app writes are bounded to 1 MiB. Even if an external writer
            // made an oversized row, record one unavailable projection rather
            // than deadlocking the cursor at that row.
            let charge = size.min(MAX_CONTENT);
            if bytes + charge > STEP_BYTES {
                break;
            }
            bytes += charge;
            if size > MAX_CONTENT {
                tx.execute("INSERT INTO note_projection(rowid,value) VALUES(?1,'{\"complete\":0,\"content\":\"\",\"digests\":[]}')", [rowid])?;
            } else {
                tx.execute("INSERT INTO note_projection(rowid,value) SELECT ?1,value FROM (SELECT memo_note_projection_v1(content) AS value FROM notes WHERE rowid=?1 LIMIT 1) WHERE value IS NOT NULL", [rowid])?;
            }
            tx.execute("INSERT INTO notes_fts(rowid,content) SELECT rowid,content FROM note_search WHERE rowid=?", [rowid])?;
        } else {
            tx.execute("DELETE FROM note_search_early WHERE rowid=?", [rowid])?;
        }
        through = Some(rowid);
        consumed += 1;
    }
    let complete = consumed == rows.len() && rows.len() < STEP_ROWS;
    if complete {
        tx.execute("DELETE FROM note_search_backfill", [])?;
    } else {
        tx.execute("UPDATE note_search_backfill SET through_rowid=?", [through])?;
    }
    tx.commit()?;
    Ok(if complete { Step::Done } else { Step::More })
}

pub(crate) struct Worker {
    stop: mpsc::Sender<()>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.stop.send(());
        if let Some(worker) = self.thread.take() {
            let _ = worker.join();
        }
    }
}

/// Quietly advance the local/selected writable account projections without
/// coupling search availability to network progress. A completed profile will
/// never re-enter backfill in this process, because migration is one-way.
pub(crate) fn start(engine: &Arc<Engine>) -> Worker {
    let weak = Arc::downgrade(engine);
    let (stop, requested) = mpsc::channel();
    let thread = thread::spawn(move || {
        let mut complete = HashSet::new();
        let mut wait = Duration::from_millis(110);
        while requested.recv_timeout(wait) == Err(mpsc::RecvTimeoutError::Timeout) {
            let Some(engine) = weak.upgrade() else { break };
            let mut worked = false;
            if engine.foreground.load(std::sync::atomic::Ordering::Acquire)
                && let Ok(_activity) = engine.activity.enter()
            {
                let selected = engine.registry.try_lock().ok().and_then(|r| {
                    r.profiles
                        .iter()
                        .find(|p| p.id == r.selected && !p.read_only && p.kind == "account")
                        .cloned()
                });
                for profile in [Some(Profile::local()), selected].into_iter().flatten() {
                    if complete.contains(&profile.id) {
                        continue;
                    }
                    let path = engine.path(&profile);
                    if !path.is_file() {
                        continue;
                    }
                    if let Ok(mut db) = open(&path) {
                        // Prefer to retry over waiting behind a user write.
                        let _ = db.busy_timeout(Duration::from_millis(40));
                        let Ok(registry) = engine.registry.try_lock() else {
                            continue;
                        };
                        // Recovery marks the old ID read-only instead of reusing
                        // it. Verify ownership immediately before changing it.
                        if profile.kind == "account"
                            && !registry.profiles.iter().any(|p| {
                                p.id == profile.id
                                    && p.kind == "account"
                                    && !p.read_only
                                    && p.id == registry.selected
                            })
                        {
                            continue;
                        }
                        match step(&mut db) {
                            Ok(Step::More) => worked = true,
                            Ok(Step::Done) => {
                                complete.insert(profile.id);
                                engine
                                    .event
                                    .fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                            }
                            Ok(Step::Idle) => {
                                complete.insert(profile.id);
                            }
                            Err(_) => {} // Search reports the persisted pending state.
                        }
                    }
                }
            }
            drop(engine);
            wait = Duration::from_millis(if worked { 110 } else { 750 });
        }
    });
    Worker {
        stop,
        thread: Some(thread),
    }
}

#[cfg(test)]
mod tests;
