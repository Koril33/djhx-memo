//! Rebuilds verified archive data using the current schema and new space ownership.
use super::*;
use crate::backup::VerifiedBackup;
use std::{
    io::{Read, Write},
    sync::atomic::{AtomicBool, Ordering},
};

pub(crate) fn stage_archive(
    archive: &VerifiedBackup,
    staging: &Path,
    dataset_id: Uuid,
    allow_http: bool,
    canceled: &AtomicBool,
) -> Result<()> {
    let source = archive.payload().join("data");
    let manifest = archive.manifest();
    let mut header: Storage = read_json(&source.join("storage.json"))?;
    let source_id = header.dataset_id.to_string();
    header.validate_archive(&source_id)?;
    let profiles: Profiles = read_json(&source.join("profiles.json"))?;
    profiles.validate(&source_id, allow_http)?;

    check_directory(staging)?;
    if fs::read_dir(staging)?.next().transpose()?.is_some() {
        return Err(AppError::new(
            "STORAGE_TARGET_EXISTS",
            "恢复暂存目录已被占用",
        ));
    }
    let evidence = staging.join("evidence");
    private_directory(&evidence)?;
    let mut digests = HashSet::new();
    for entry in &header.evidence {
        let filename = format!("{}.sqlite", entry.sha256);
        copy_file(
            &source.join("evidence").join(&filename),
            &evidence.join(&filename),
            canceled,
        )?;
        digests.insert(entry.sha256.clone());
    }

    let restored_at = timestamp();
    let mut projection = Vec::with_capacity(profiles.profiles.len());
    let mut profile_map = Vec::with_capacity(profiles.profiles.len());
    let forbidden: HashSet<_> = profiles.profiles.iter().map(|entry| &entry.id).collect();
    let mut assigned = HashSet::new();
    for entry in &profiles.profiles {
        check_cancel(canceled)?;
        let mut new_id = model::id();
        while forbidden.contains(&new_id) || !assigned.insert(new_id.clone()) {
            new_id = model::id();
        }
        let source_dir = source.join(entry.collection()).join(&entry.id);
        let database = source_dir.join("notes.sqlite");
        let schema = manifest
            .schemas
            .iter()
            .find(|schema| schema.profile_id == entry.id)
            .ok_or_else(ownership)?;
        let record = manifest
            .files
            .iter()
            .find(|file| {
                file.path == format!("data/{}/{}/notes.sqlite", entry.collection(), entry.id)
            })
            .ok_or_else(ownership)?;
        if digests.insert(record.sha256.clone()) {
            if header.evidence.len() == 4096 {
                return Err(AppError::new(
                    "STORAGE_LIMIT_EXCEEDED",
                    "恢复证据已达到上限",
                ));
            }
            copy_file(
                &database,
                &evidence.join(format!("{}.sqlite", record.sha256)),
                canceled,
            )?;
            header.evidence.push(Evidence {
                sha256: record.sha256.clone(),
                source_dataset_id: header.dataset_id,
                source_profile_id: entry.id.clone(),
                source_kind: entry.kind.clone(),
                schema_version: u32::try_from(schema.schema_version).map_err(|_| ownership())?,
                migrations_sha256: schema.migrations_sha256.clone(),
                preserved_at: restored_at.clone(),
            });
        }

        let db = archive.open_space(&entry.id).map_err(|_| ownership())?;
        verify_identity(&db, &source_id, entry)?;
        let mut target = entry.clone();
        target.id = new_id;
        if entry.kind != "local" {
            let epoch = db.query_row(
                "SELECT value FROM sync_state WHERE key='epoch' AND length(CAST(value AS BLOB))=36",
                [],
                |row| row.get::<_, String>(0),
            ).optional()?.filter(|value| uuid(value))
                .or_else(|| entry.recovery_origin.as_ref().and_then(|origin| origin.epoch.clone()));
            target.kind = "recovery".into();
            target.recovery_origin = Some(RecoveryOrigin {
                dataset_id: source_id.clone(),
                profile_id: entry.id.clone(),
                kind: entry.kind.clone(),
                epoch,
                preserved_at: restored_at.clone(),
                reason: "archive_restore".into(),
            });
        }
        project_space(
            &db,
            &dataset_id.to_string(),
            &target,
            &source_dir,
            staging,
            canceled,
        )?;
        profile_map.push(ProfileMap {
            source_profile_id: entry.id.clone(),
            new_profile_id: target.id.clone(),
        });
        projection.push(target);
    }
    sync_directory(&evidence)?;
    let source_dataset = header.dataset_id;
    header.dataset_id = dataset_id;
    header.created_at = restored_at.clone();
    header.location_generation = "1".into();
    header.lifecycle = "active".into();
    header.retired_by = None;
    header.restored_from = Some(RestoreOrigin {
        backup_id: Uuid::parse_str(&manifest.backup_id).map_err(|_| ownership())?,
        dataset_id: source_dataset,
        restored_at,
        archive_sha256: archive.zip_sha256().into(),
        profile_map,
    });
    let id = dataset_id.to_string();
    header.validate_archive(&id)?;
    let profiles = Profiles::new(id, projection);
    profiles.validate(&profiles.dataset_id, allow_http)?;
    check_cancel(canceled)?;
    write_json(&staging.join("profiles.previous.json"), &profiles)?;
    write_json(&staging.join("profiles.json"), &profiles)?;
    write_json(&staging.join("storage.json"), &header)?;
    sync_directory(staging)?;
    Ok(())
}

fn project_space(
    source: &Connection,
    dataset_id: &str,
    target: &Entry,
    source_dir: &Path,
    root: &Path,
    canceled: &AtomicBool,
) -> Result<()> {
    let collection = root.join(target.collection());
    private_directory(&collection)?;
    let directory = collection.join(&target.id);
    private_directory(&directory)?;
    let attachments = directory.join("attachments");
    private_directory(&attachments)?;
    let path = directory.join("notes.sqlite");
    let mut destination = db::open(&path)?;
    {
        let tx = destination.transaction()?;
        let origin = target.recovery_origin.as_ref();
        tx.execute(
            "INSERT INTO storage_identity VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                dataset_id,
                target.id,
                target.kind,
                target.server_url,
                target.user_id,
                target.username,
                if origin.is_some() { "2" } else { "1" },
                origin.map(|value| &value.dataset_id),
                origin.map(|value| &value.profile_id),
            ],
        )?;
        copy_notes(source, &tx, canceled)?;
        copy_attachment_objects(source, &tx, source_dir, &attachments, canceled)?;
        tx.commit()?;
    }
    let busy: i64 =
        destination.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |row| row.get(0))?;
    if busy != 0 {
        return Err(ownership());
    }
    verify_identity(&destination, dataset_id, target)?;
    drop(destination);
    OpenOptions::new().write(true).open(&path)?.sync_all()?;
    sync_directory(&attachments)?;
    sync_directory(&directory)?;
    sync_directory(&collection)?;
    Ok(())
}

fn copy_notes(source: &Connection, target: &Connection, canceled: &AtomicBool) -> Result<()> {
    // Bounded conversions read one row at a time. FTS and attachment membership
    // are rebuilt by the installed schema; the archive's triggers never run.
    let mut query = source.prepare(
        "SELECT CASE WHEN length(id)=36 THEN id END,
                CASE WHEN purge_state IN ('pending','purged') THEN ''
                     WHEN length(CAST(content AS BLOB)) <= ?1 THEN content END,
                deleted, generation,
                CASE WHEN length(created_at)<=64 THEN created_at END,
                CASE WHEN length(updated_at)<=64 THEN updated_at END,
                CASE WHEN length(purge_state)<=8 THEN purge_state END
         FROM notes ORDER BY rowid",
    )?;
    let mut rows = query.query([model::MAX_CONTENT as i64])?;
    while let Some(row) = rows.next()? {
        check_cancel(canceled)?;
        let id: String = row.get(0)?;
        let content: String = row.get(1)?;
        let deleted: i64 = row.get(2)?;
        let generation: i64 = row.get(3)?;
        let created_at: String = row.get(4)?;
        let updated_at: String = row.get(5)?;
        let purge_state: String = row.get(6)?;
        let suppressed = matches!(purge_state.as_str(), "pending" | "purged");
        if !uuid(&id)
            || !matches!(deleted, 0 | 1)
            || suppressed && deleted != 1
            || !(1..i64::MAX).contains(&generation)
            || !matches!(
                purge_state.as_str(),
                "none" | "pending" | "rejected" | "purged"
            )
            || chrono::DateTime::parse_from_rfc3339(&created_at).is_err()
            || chrono::DateTime::parse_from_rfc3339(&updated_at).is_err()
        {
            return Err(ownership());
        }
        db::put(
            target,
            &model::LocalNote {
                id,
                content,
                deleted: deleted == 1,
                generation: 1,
                acknowledged: 1,
                base_rev: 0,
                created_at,
                updated_at,
                conflict: None,
                purge_state,
            },
        )?;
    }
    Ok(())
}

fn copy_attachment_objects(
    source: &Connection,
    target: &Connection,
    source_dir: &Path,
    attachments: &Path,
    canceled: &AtomicBool,
) -> Result<()> {
    let mut query = source.prepare(
        "SELECT CASE WHEN length(digest)=64 THEN digest END,
                CASE WHEN length(generation)=36 THEN generation END,
                CASE WHEN length(mime)<=16 THEN mime END, size, width, height
         FROM attachment_objects ORDER BY digest",
    )?;
    let mut rows = query.query([])?;
    while let Some(row) = rows.next()? {
        check_cancel(canceled)?;
        let digest: String = row.get(0)?;
        let generation: String = row.get(1)?;
        let mime: String = row.get(2)?;
        let size: u32 = row.get(3)?;
        let width: u32 = row.get(4)?;
        let height: u32 = row.get(5)?;
        if !storage_digest(&digest) || !uuid(&generation) {
            return Err(ownership());
        }
        let filename = format!("blob-{generation}");
        let path = source_dir.join("attachments").join(&filename);
        // An explicitly incomplete archive keeps its missing-attachment placeholders.
        if file_exists(&path)? {
            copy_file(&path, &attachments.join(filename), canceled)?;
            target.execute(
                "INSERT INTO attachment_objects VALUES(?1,?2,?3,?4,?5,?6)",
                params![digest, generation, mime, size, width, height],
            )?;
        }
    }
    Ok(())
}

fn copy_file(source: &Path, destination: &Path, canceled: &AtomicBool) -> Result<()> {
    let mut reader = crate::attachments::open_input(source)?;
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut writer = options.open(destination)?;
    let mut chunk = [0; 64 * 1024];
    loop {
        check_cancel(canceled)?;
        let size = reader.read(&mut chunk)?;
        if size == 0 {
            break;
        }
        writer.write_all(&chunk[..size])?;
    }
    writer.sync_all()?;
    Ok(())
}

fn check_cancel(canceled: &AtomicBool) -> Result<()> {
    if canceled.load(Ordering::Acquire) {
        return Err(AppError::new("STORAGE_CANCELED", "已取消恢复"));
    }
    Ok(())
}
