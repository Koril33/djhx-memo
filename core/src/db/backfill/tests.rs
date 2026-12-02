use super::*;

#[test]
#[ignore = "synthetic large-v5 migration measurement; run explicitly on the validation guest"]
fn synthetic_25000_note_rebuild_measurement() {
    use std::time::Instant;
    let (path, mut old) = fixture();
    let tx = old.transaction().unwrap();
    let sample = "普通笔记 example: review, organize, and edit offline. ".repeat(6);
    let digest = "dac90783".repeat(8);
    for i in 0..25_000 {
        let text = if i % 50 == 0 {
            format!("![sample image {i:05}](djhx:attachment/sha256/{digest})\n\n{sample}")
        } else {
            format!("Note {i:05}\n\n{sample}")
        };
        create(&tx, text, &id(), false).unwrap();
    }
    tx.commit().unwrap();
    drop(old);
    let start = Instant::now();
    let mut new = open(&path).unwrap();
    let open_ms = start.elapsed().as_secs_f64() * 1000.0;
    assert!(pending(&new).unwrap());
    assert!(path.with_extension("before-v6.sqlite").is_file());
    let backup_bytes = std::fs::metadata(path.with_extension("before-v6.sqlite"))
        .unwrap()
        .len();
    let mut batch_times = Vec::new();
    let start = Instant::now();
    loop {
        let one = Instant::now();
        let state = step(&mut new).unwrap();
        batch_times.push(one.elapsed().as_secs_f64() * 1000.0);
        if state != Step::More {
            break;
        }
    }
    batch_times.sort_by(f64::total_cmp);
    assert!(!pending(&new).unwrap());
    assert_eq!(
        search_notes(&new, "sample image", false).unwrap().len(),
        500
    );
    assert!(search_notes(&new, &digest, false).unwrap().is_empty());
    new.execute(
        "INSERT INTO notes_fts(notes_fts,rank) VALUES('integrity-check',1)",
        [],
    )
    .unwrap();
    eprintln!(
        "synthetic 25000: backup={} B open_with_v5_backup_ms={:.2} batches={} batch_p95_ms={:.2} batch_max_ms={:.2} rebuild_and_checks_ms={:.2}",
        backup_bytes,
        open_ms,
        batch_times.len(),
        batch_times[batch_times.len() * 95 / 100],
        batch_times.last().unwrap(),
        start.elapsed().as_secs_f64() * 1000.0
    );
    drop(new);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

fn fixture() -> (std::path::PathBuf, Connection) {
    let root = std::env::temp_dir().join(format!("djhx-projection-backfill-{}", id()));
    std::fs::create_dir(&root).unwrap();
    let path = root.join("local.sqlite");
    let db = open_at_version(&path, 5).unwrap();
    (path, db)
}

#[test]
fn migration_keeps_the_old_index_and_refuses_an_incomplete_named_backup() {
    let (path, old) = fixture();
    let tx = old.unchecked_transaction().unwrap();
    create(&tx, "Migration label 中文".into(), &id(), false).unwrap();
    tx.commit().unwrap();
    drop(old);
    let backup = path.with_extension("before-v6.sqlite");
    std::fs::write(&backup, []).unwrap();
    assert!(open(&path).is_err());
    let old = open_at_version(&path, 5).unwrap();
    assert_eq!(
        old.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap(),
        5
    );
    drop(old);
    std::fs::remove_file(&backup).unwrap();
    let new = open(&path).unwrap();
    assert!(pending(&new).unwrap());
    let legacy: i64 = new
        .query_row(
            "SELECT count(*) FROM notes_fts_before_v6 WHERE notes_fts_before_v6 MATCH 'migration'",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(legacy, 1);
    let previous = open_at_version(&backup, 5).unwrap();
    assert_eq!(
        previous
            .query_row("SELECT count(*) FROM notes", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        1
    );
    drop(previous);
    drop(new);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn migration_refuses_an_orphaned_backup_wal() {
    let (path, db) = fixture();
    drop(db);
    let backup = path.with_extension("before-v6.sqlite");
    let wal = path.with_extension("before-v6.sqlite-wal");
    std::fs::write(&wal, b"synthetic orphaned journal").unwrap();
    let error = open(&path).unwrap_err();
    assert_eq!(error.code, "LOCAL_STORAGE_FAILED");
    assert!(!backup.exists());
    assert!(wal.is_file());
    let old = open_at_version(&path, 5).unwrap();
    assert_eq!(
        old.pragma_query_value(None, "user_version", |row| row.get::<_, i64>(0))
            .unwrap(),
        5
    );
    drop(old);

    std::fs::remove_file(&wal).unwrap();
    let upgraded = open(&path).unwrap();
    let saved = Connection::open(&backup).unwrap();
    let mode: String = saved
        .pragma_query_value(None, "journal_mode", |row| row.get(0))
        .unwrap();
    assert_eq!(mode, "delete");
    assert!(!wal.exists());
    drop(saved);
    drop(upgraded);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn migration_projects_bounded_bytes_and_reopens_without_advancing_on_failure() {
    let (path, mut old) = fixture();
    let digest = "39abcdef".repeat(8);
    let full_body = |letter: char| {
        let mut input = format!("![visible label](djhx:attachment/sha256/{digest})\n\n");
        input.extend(std::iter::repeat_n(letter, MAX_CONTENT - input.len()));
        input
    };
    let tx = old.transaction().unwrap();
    for letter in 'a'..='e' {
        create(&tx, full_body(letter), &id(), false).unwrap();
    }
    tx.commit().unwrap();
    drop(old);
    let mut migrated = open(&path).unwrap();
    assert_eq!(
        migrated
            .query_row("SELECT count(*) FROM note_projection", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(
        search_notes(&migrated, "visible", false).unwrap_err().code,
        "SEARCH_INDEX_NOT_READY"
    );
    migrated.execute_batch("CREATE TRIGGER injected_backfill_failure BEFORE INSERT ON note_attachment_refs WHEN (SELECT count(*) FROM note_attachment_refs)>0 BEGIN SELECT RAISE(ABORT,'synthetic rollback'); END;").unwrap();
    assert!(step(&mut migrated).is_err());
    assert_eq!(
        migrated
            .query_row("SELECT through_rowid FROM note_search_backfill", [], |r| {
                r.get::<_, Option<i64>>(0)
            })
            .unwrap(),
        None
    );
    assert_eq!(
        migrated
            .query_row("SELECT count(*) FROM note_projection", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        0
    );
    migrated
        .execute_batch("DROP TRIGGER injected_backfill_failure")
        .unwrap();
    assert_eq!(step(&mut migrated).unwrap(), Step::More);
    assert_eq!(
        migrated
            .query_row("SELECT count(*) FROM note_projection", [], |r| r
                .get::<_, i64>(0))
            .unwrap(),
        4
    );
    drop(migrated);
    let mut reopened = open(&path).unwrap();
    assert_eq!(step(&mut reopened).unwrap(), Step::Done);
    assert!(
        search_notes(&reopened, &digest[..2], false)
            .unwrap()
            .is_empty()
    );
    assert!(search_notes(&reopened, &digest, false).unwrap().is_empty());
    assert_eq!(search_notes(&reopened, "visible", false).unwrap().len(), 5);
    reopened
        .execute(
            "INSERT INTO notes_fts(notes_fts,rank) VALUES('integrity-check',1)",
            [],
        )
        .unwrap();
    drop(reopened);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}

#[test]
fn live_writes_deletes_and_reused_row_ids_coexist_with_migration() {
    let (path, mut old) = fixture();
    let tx = old.transaction().unwrap();
    let ids = (0..(2 * STEP_ROWS + 5))
        .map(|i| {
            create(&tx, format!("old source {i:02}"), &id(), true)
                .unwrap()
                .id
        })
        .collect::<Vec<_>>();
    set_state(&tx, "cursor", "41").unwrap();
    tx.execute(
        "UPDATE notes SET updated_at='2000-01-01T00:00:00.000Z' WHERE id=?",
        [&ids[0]],
    )
    .unwrap();
    tx.commit().unwrap();
    let (frozen, generation) = freeze(&mut old).unwrap().unwrap();
    drop(old);

    let mut db = open(&path).unwrap();
    assert_eq!(list(&db, "", false).unwrap().len(), ids.len());
    assert_eq!(step(&mut db).unwrap(), Step::More);
    assert_eq!(
        db.query_row("SELECT through_rowid FROM note_search_backfill", [], |r| {
            r.get::<_, i64>(0)
        })
        .unwrap(),
        STEP_ROWS as i64
    );
    let digest = "ab79".repeat(16);
    let mut before = note(&db, &ids[1]).unwrap();
    let mut after = note(&db, &ids[STEP_ROWS + 8]).unwrap();
    before.content = "updated after first batch".into();
    after.content = format!("![visible alt](djhx:attachment/sha256/{digest})");
    put(&db, &before).unwrap();
    put(&db, &after).unwrap();
    after.content.push_str("\n\nlater edit");
    put(&db, &after).unwrap();
    for id in [&ids[3], ids.last().unwrap()] {
        db.execute("DELETE FROM local_requests WHERE note_id=?", [id])
            .unwrap();
        db.execute("DELETE FROM notes WHERE id=?", [id]).unwrap();
    }
    // Removing the highest rowid and creating a note can reuse it. The
    // overlay, not the rowid value alone, identifies the indexed row.
    let tx = db.transaction().unwrap();
    create(&tx, "inserted in a reused slot".into(), &id(), false).unwrap();
    create(
        &tx,
        "appended outside the migration ceiling".into(),
        &id(),
        false,
    )
    .unwrap();
    tx.commit().unwrap();
    assert!(search_notes(&db, "later", false).unwrap_err().retryable);
    drop(db);

    let mut db = open(&path).unwrap();
    for _ in 0..3 {
        if step(&mut db).unwrap() != Step::More {
            break;
        }
    }
    assert!(!pending(&db).unwrap());
    assert_eq!(search_notes(&db, "visible alt", false).unwrap().len(), 1);
    assert_eq!(search_notes(&db, "later edit", false).unwrap().len(), 1);
    assert_eq!(search_notes(&db, "reused slot", false).unwrap().len(), 1);
    assert_eq!(
        search_notes(&db, "outside the migration", false)
            .unwrap()
            .len(),
        1
    );
    assert!(
        search_notes(&db, "old source 03", false)
            .unwrap()
            .is_empty()
    );
    assert!(search_notes(&db, &digest, false).unwrap().is_empty());
    assert_eq!(
        db.query_row("SELECT count(*) FROM note_search_early", [], |r| r
            .get::<_, i64>(0))
            .unwrap(),
        0
    );
    assert_eq!(get_state(&db, "cursor").unwrap().as_deref(), Some("41"));
    let (same, same_generation) = freeze(&mut db).unwrap().unwrap();
    assert_eq!(same_generation, generation);
    assert_eq!(same.op_id, frozen.op_id);
    assert_eq!(same.content, frozen.content);
    db.execute(
        "INSERT INTO notes_fts(notes_fts,rank) VALUES('integrity-check',1)",
        [],
    )
    .unwrap();
    drop(db);
    std::fs::remove_dir_all(path.parent().unwrap()).unwrap();
}
