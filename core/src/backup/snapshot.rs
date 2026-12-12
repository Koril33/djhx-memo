//! Frozen registry, SQLite, and attachment capture. Compression/encryption and
//! read-back act only on private files after the write barrier has been released.

use super::*;
use crate::dataset::{Entry, Profiles, Storage, verify_identity};
use crate::storage_paths::read_json;
use crate::{Engine, MemoApp, NativePreferences};
use rusqlite::Connection;
use std::collections::{BTreeMap, BTreeSet};

struct Frozen<'a>(&'a crate::update_barrier::ActivityGate);

impl Drop for Frozen<'_> {
    fn drop(&mut self) {
        self.0.resume();
    }
}

impl MemoApp {
    /// Captures the flushed dataset and publishes a read-back-verified new file.
    /// The native caller must flush its editor and obtain the target itself.
    /// For SAF, use a private native output first and verify the provider after close.
    pub fn create_backup(
        &self,
        staging_root: &Path,
        destination: &Path,
        options: BackupOptions<'_>,
        canceled: &AtomicBool,
    ) -> Result<BackupManifest> {
        check_cancel(canceled)?;
        let parent = destination.parent().ok_or(BackupError::Path)?;
        let filename = destination.file_name().ok_or(BackupError::Path)?;
        if !destination.is_absolute()
            || destination
                .components()
                .any(|c| matches!(c, std::path::Component::ParentDir))
        {
            return Err(BackupError::Path);
        }
        // Native settings validate the external target. Internal output may use private staging.
        let parent = parent.canonicalize()?;
        if parent.starts_with(&self.inner.root.canonicalize()?) {
            return Err(BackupError::Path);
        }
        let destination = parent.join(filename);
        if fs::symlink_metadata(&destination).is_ok() {
            return Err(BackupError::Exists);
        }
        ensure_space(staging_root, 0)?;
        ensure_space(&parent, 0)?;
        let stage = private_staging(staging_root)?;
        let frozen = stage.path().join("snapshot");
        fs::create_dir(&frozen)?;
        let manifest = capture(&self.inner, &frozen, &options, staging_root, canceled)?;

        let mut output = tempfile::Builder::new()
            .prefix(".djhx-backup-")
            .tempfile_in(&parent)?;
        let metadata = wire::manifest_bytes(&manifest)?;
        let estimated_zip = manifest.files.iter().try_fold(0u64, |sum, file| {
            Ok::<_, BackupError>(sum + count(&file.size_bytes)? + 200 + 2 * file.path.len() as u64)
        })? + metadata.len() as u64
            + 1024;
        if estimated_zip > ZIP_MAX {
            return Err(BackupError::Limit);
        }
        if let Some(passphrase) = options.passphrase {
            let scratch = stage.path().join("archive.zip");
            let mut zip_file = File::create_new(&scratch)?;
            ensure_space(staging_root, estimated_zip)?;
            ensure_space(&parent, estimated_zip + 17 * MIB)?;
            // These paths can be on one volume. After the ZIP is written,
            // sample the destination's remaining capacity again.
            wire::archive_zip(&manifest, &metadata, &frozen, &mut zip_file, canceled)?;
            ensure_space(&parent, zip_file.metadata()?.len() + 17 * MIB)?;
            drop(zip_file);
            encryption::encrypt(
                File::open(scratch)?,
                output.as_file_mut(),
                passphrase,
                canceled,
            )?;
        } else {
            ensure_space(&parent, estimated_zip)?;
            wire::archive_zip(
                &manifest,
                &metadata,
                &frozen,
                output.as_file_mut(),
                canceled,
            )?;
        }
        drop(metadata);
        drop(stage);
        output.as_file().sync_all()?;
        let verified =
            validate_inner(output.reopen()?, staging_root, options.passphrase, canceled)?;
        if verified.manifest() != &manifest {
            return Err(BackupError::Corrupt);
        }
        drop(verified);
        check_cancel(canceled)?;
        output
            .persist_noclobber(destination)
            .map_err(|e| BackupError::from(e.error))?;
        #[cfg(unix)]
        File::open(parent)
            .and_then(|file| file.sync_all())
            .map_err(|_| BackupError::Unknown)?;
        Ok(manifest)
    }
}

fn capture(
    engine: &Engine,
    snapshot_root: &Path,
    options: &BackupOptions<'_>,
    free_root: &Path,
    canceled: &AtomicBool,
) -> Result<BackupManifest> {
    if !engine
        .activity
        .pause_until(|| canceled.load(Ordering::Acquire))
    {
        check_cancel(canceled)?;
        return Err(BackupError::Busy);
    }
    let freeze = Frozen(&engine.activity);
    check_cancel(canceled)?;
    let source = engine.dataset.data();
    let target = snapshot_root.join("data");
    fs::create_dir(&target)?;
    let dataset_id = engine.dataset.id().to_owned();
    let storage: Storage =
        read_json(&source.join("storage.json")).map_err(|_| BackupError::Format)?;
    storage
        .validate_archive(&dataset_id)
        .map_err(|_| BackupError::Ownership)?;
    if storage.lifecycle != "active" {
        return Err(BackupError::Ownership);
    }
    let registry: Profiles =
        read_json(&source.join("profiles.json")).map_err(|_| BackupError::Format)?;
    registry
        .validate(&dataset_id, engine.allow_http)
        .map_err(|_| BackupError::Ownership)?;
    let mut capture = Capture {
        root: snapshot_root,
        files: Vec::new(),
        bytes: 0,
    };
    capture.document("data/storage.json", FileRole::Storage, &storage, canceled)?;
    capture.document(
        "data/profiles.json",
        FileRole::Profiles,
        &registry,
        canceled,
    )?;
    let mut schemas = Vec::new();
    let mut unavailable = BTreeSet::new();
    let version = sqlite::latest_version();
    let migrations_sha256 = sqlite::migration_hash(version)?;
    for profile in &registry.profiles {
        check_cancel(canceled)?;
        let path = profile_database(profile);
        let target = snapshot_root.join(&path);
        fs::create_dir_all(target.parent().ok_or(BackupError::Path)?)?;
        let source = engine
            .open_db(&profile.profile())
            .map_err(|_| BackupError::Ownership)?;
        let page_count: i64 = source.pragma_query_value(None, "page_count", |r| r.get(0))?;
        let page_size: i64 = source.pragma_query_value(None, "page_size", |r| r.get(0))?;
        let expected_bytes = page_count.saturating_mul(page_size) as u64;
        if expected_bytes > DB_MAX || capture.bytes + expected_bytes > ZIP_MAX {
            return Err(BackupError::Limit);
        }
        ensure_space(free_root, expected_bytes)?;
        sqlite::snapshot(&source, &target, canceled)?;
        capture.file(&path, FileRole::Database, Some(&profile.id), None, canceled)?;
        schemas.push(SchemaEntry {
            profile_id: profile.id.clone(),
            schema_version: version,
            migrations_sha256: migrations_sha256.clone(),
        });

        let directory = engine.dataset.space_dir(&profile.profile());
        let objects = objects(&source, canceled)?;
        for (digest, object) in &objects {
            check_cancel(canceled)?;
            let file = format!("blob-{}", object.generation);
            let path = profile_attachment(profile, &object.generation);
            let destination = snapshot_root.join(&path);
            let absent =
                match crate::attachments::open_input(&directory.join("attachments").join(&file)) {
                    Ok(input) => {
                        ensure_space(free_root, object.size)?;
                        fs::create_dir_all(destination.parent().ok_or(BackupError::Path)?)?;
                        match copy_private(input, &destination, object.size, canceled) {
                            Ok((size, sha256))
                                if size == object.size
                                    && sha256 == *digest
                                    && image_header(&destination, object, canceled)? =>
                            {
                                capture.push(
                                    path,
                                    FileRole::Attachment,
                                    Some(&profile.id),
                                    Some(&object.generation),
                                    size,
                                    sha256,
                                )?;
                                None
                            }
                            Ok(_) | Err(BackupError::Limit) => {
                                fs::remove_file(destination)?;
                                Some(MissingReason::Corrupt)
                            }
                            Err(error) => return Err(error),
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::NotFound => {
                        Some(MissingReason::Missing)
                    }
                    Err(error) if error.kind() == io::ErrorKind::InvalidData => {
                        Some(MissingReason::Corrupt)
                    }
                    Err(error) => return Err(error.into()),
                };
            if let Some(reason) = absent {
                missing(
                    &mut unavailable,
                    profile,
                    digest,
                    Some(&object.generation),
                    reason,
                )?;
            }
        }
        unregistered(&source, profile, &objects, &mut unavailable, canceled)?;
    }
    for evidence in &storage.evidence {
        let path = format!("data/evidence/{}.sqlite", evidence.sha256);
        let input = crate::attachments::open_input(
            &source.join(format!("evidence/{}.sqlite", evidence.sha256)),
        )?;
        let file_len = input.metadata()?.len();
        if file_len > DB_MAX || capture.bytes + file_len > ZIP_MAX {
            return Err(BackupError::Limit);
        }
        ensure_space(free_root, file_len)?;
        let output = snapshot_root.join(&path);
        fs::create_dir_all(output.parent().ok_or(BackupError::Path)?)?;
        let (size, digest) = copy_private(input, &output, DB_MAX, canceled)?;
        if digest != evidence.sha256 {
            return Err(BackupError::Corrupt);
        }
        capture.push(path, FileRole::EvidenceDatabase, None, None, size, digest)?;
    }
    if let Some(preferences) = options.preferences {
        let bytes = preferences
            .export_document()
            .map_err(|_| BackupError::Format)?;
        let path = "config/preferences.json";
        fs::create_dir(snapshot_root.join("config"))?;
        let (size, digest) = copy_private(
            bytes.as_slice(),
            &snapshot_root.join(path),
            FileRole::Preferences.max(),
            canceled,
        )?;
        capture.push(path.into(), FileRole::Preferences, None, None, size, digest)?;
    }
    drop(freeze);
    if !options.allow_incomplete && !unavailable.is_empty() {
        return Err(BackupError::Incomplete);
    }
    capture.files.sort_unstable_by(|a, b| a.path.cmp(&b.path));
    Ok(BackupManifest {
        document_type: "backup_manifest".into(),
        format_version: 1,
        backup_id: Uuid::new_v4().to_string(),
        application_id: crate::APPLICATION_ID.into(),
        source_version: env!("CARGO_PKG_VERSION").into(),
        scope: Scope {
            kind: "dataset_all".into(),
            dataset_id: dataset_id.clone(),
        },
        dataset_id,
        created_at: crate::model::now(),
        completeness: if unavailable.is_empty() {
            Completeness::Complete
        } else {
            Completeness::Incomplete
        },
        storage_format_version: 1,
        profiles_format_version: 1,
        schemas,
        files: capture.files,
        missing_attachments: unavailable.into_iter().collect(),
    })
}

struct Capture<'a> {
    root: &'a Path,
    files: Vec<ArchiveFile>,
    bytes: u64,
}

impl Capture<'_> {
    fn document<T: Serialize>(
        &mut self,
        path: &str,
        role: FileRole,
        value: &T,
        canceled: &AtomicBool,
    ) -> Result<()> {
        let bytes = serde_json::to_vec_pretty(value).map_err(|_| BackupError::Format)?;
        let (size, hash) = copy_private(
            bytes.as_slice(),
            &self.root.join(path),
            role.max(),
            canceled,
        )?;
        self.push(path.into(), role, None, None, size, hash)
    }

    fn file(
        &mut self,
        path: &str,
        role: FileRole,
        profile_id: Option<&str>,
        object_generation: Option<&str>,
        canceled: &AtomicBool,
    ) -> Result<()> {
        let (size, digest) = stream(
            File::open(self.root.join(path))?,
            io::sink(),
            role.max(),
            canceled,
            BackupError::from,
        )?;
        self.push(
            path.into(),
            role,
            profile_id,
            object_generation,
            size,
            digest,
        )
    }

    fn push(
        &mut self,
        path: String,
        role: FileRole,
        profile_id: Option<&str>,
        object_generation: Option<&str>,
        len: u64,
        sha256: String,
    ) -> Result<()> {
        self.bytes += len;
        if self.files.len() + 2 > MAX_FILES || self.bytes > ZIP_MAX {
            return Err(BackupError::Limit);
        }
        self.files.push(ArchiveFile {
            path,
            role,
            profile_id: profile_id.map(str::to_owned),
            object_generation: object_generation.map(str::to_owned),
            size_bytes: len.to_string(),
            sha256,
        });
        Ok(())
    }
}

fn profile_database(profile: &Entry) -> String {
    format!("data/{}/{}/notes.sqlite", profile.collection(), profile.id)
}

fn profile_attachment(profile: &Entry, generation: &str) -> String {
    format!(
        "data/{}/{}/attachments/blob-{generation}",
        profile.collection(),
        profile.id
    )
}

struct Object {
    generation: String,
    size: u64,
    mime: String,
    dimensions: (u32, u32),
}

fn image_header(path: &Path, object: &Object, canceled: &AtomicBool) -> Result<bool> {
    let mut bytes = Vec::new();
    let (size, _) = stream(
        crate::attachments::open_input(path)?,
        &mut bytes,
        object.size,
        canceled,
        BackupError::from,
    )?;
    Ok(size == object.size
        && crate::attachments::archive_image_header(&bytes, &object.mime, object.dimensions))
}

fn objects(database: &Connection, canceled: &AtomicBool) -> Result<BTreeMap<String, Object>> {
    let mut statement = database
        .prepare("SELECT digest,generation,size,mime,width,height FROM attachment_objects")?;
    let mut rows = statement.query([])?;
    let mut objects = BTreeMap::new();
    while let Some(row) = rows.next()? {
        check_cancel(canceled)?;
        if objects.len() >= MAX_FILES {
            return Err(BackupError::Limit);
        }
        let digest = row.get::<_, String>(0)?;
        let generation = row.get::<_, String>(1)?;
        let size = row.get::<_, i64>(2)? as u64;
        if !hash(&digest) || !uuid(&generation) || !(1..=FileRole::Attachment.max()).contains(&size)
        {
            return Err(BackupError::Corrupt);
        }
        objects.insert(
            digest,
            Object {
                generation,
                size,
                mime: row.get(3)?,
                dimensions: (row.get(4)?, row.get(5)?),
            },
        );
    }
    Ok(objects)
}

fn missing(
    unavailable: &mut BTreeSet<MissingAttachment>,
    profile: &Entry,
    digest: &str,
    generation: Option<&str>,
    reason: MissingReason,
) -> Result<()> {
    unavailable.insert(MissingAttachment {
        profile_id: profile.id.clone(),
        object_generation: generation.map(str::to_owned),
        digest: digest.to_owned(),
        reason,
    });
    if unavailable.len() > MAX_FILES {
        return Err(BackupError::Limit);
    }
    Ok(())
}

fn unregistered(
    database: &Connection,
    profile: &Entry,
    objects: &BTreeMap<String, Object>,
    unavailable: &mut BTreeSet<MissingAttachment>,
    canceled: &AtomicBool,
) -> Result<()> {
    // The asynchronous projection may lag a legitimate edit. Scan Markdown
    // from the frozen rows, including ordinary trash, using the existing parser.
    let mut statement =
        database.prepare("SELECT content FROM notes WHERE purge_state<>'purged'")?;
    let mut rows = statement.query([])?;
    while let Some(row) = rows.next()? {
        check_cancel(canceled)?;
        let source = row.get_ref(0)?.as_str().map_err(|_| BackupError::Corrupt)?;
        for image in crate::attachments::image_references(source).map_err(|_| BackupError::Limit)? {
            if !objects.contains_key(&image.digest) {
                missing(
                    unavailable,
                    profile,
                    &image.digest,
                    None,
                    MissingReason::Missing,
                )?;
            }
        }
    }
    Ok(())
}

pub(super) fn verify_payload(
    payload: &Path,
    manifest: &BackupManifest,
    canceled: &AtomicBool,
) -> Result<Vec<ReportProfile>> {
    let id = &manifest.dataset_id;
    let storage: Storage =
        read_json(&payload.join("data/storage.json")).map_err(|_| BackupError::Format)?;
    storage
        .validate_archive(id)
        .map_err(|_| BackupError::Ownership)?;
    let registry: Profiles =
        read_json(&payload.join("data/profiles.json")).map_err(|_| BackupError::Format)?;
    // This is offline validation, with no credentials or sync launch.
    registry
        .validate(id, true)
        .map_err(|_| BackupError::Ownership)?;
    let mut files: BTreeMap<&str, &ArchiveFile> = manifest
        .files
        .iter()
        .map(|file| (file.path.as_str(), file))
        .collect();
    files
        .remove("data/storage.json")
        .ok_or(BackupError::Format)?;
    files
        .remove("data/profiles.json")
        .ok_or(BackupError::Format)?;
    if files.remove("config/preferences.json").is_some() {
        let bytes = fs::read(payload.join("config/preferences.json"))?;
        NativePreferences::check_document(&bytes).map_err(|_| BackupError::Format)?;
    }
    if registry.profiles.len() != manifest.schemas.len() {
        return Err(BackupError::Ownership);
    }
    let declared_missing: BTreeMap<_, _> = manifest
        .missing_attachments
        .iter()
        .map(|m| ((m.profile_id.as_str(), m.digest.as_str()), m))
        .collect();
    let mut unavailable = BTreeSet::new();
    let mut profiles = Vec::new();
    for profile in &registry.profiles {
        let entry = manifest
            .schemas
            .iter()
            .find(|e| e.profile_id == profile.id)
            .ok_or(BackupError::Ownership)?;
        let path = profile_database(profile);
        files.remove(path.as_str()).ok_or(BackupError::Ownership)?;
        let db = sqlite::verify(
            &payload.join(path),
            entry.schema_version,
            &entry.migrations_sha256,
            canceled,
        )?;
        verify_identity(&db, id, profile).map_err(|_| BackupError::Ownership)?;
        let objects = objects(&db, canceled)?;
        for (digest, object) in &objects {
            check_cancel(canceled)?;
            let path = profile_attachment(profile, &object.generation);
            if let Some(file) = files.remove(path.as_str()) {
                if file.sha256 != *digest
                    || count(&file.size_bytes)? != object.size
                    || !image_header(&payload.join(&path), object, canceled)?
                {
                    return Err(BackupError::Corrupt);
                }
            } else {
                let claim = declared_missing
                    .get(&(profile.id.as_str(), digest.as_str()))
                    .ok_or(BackupError::Incomplete)?;
                missing(
                    &mut unavailable,
                    profile,
                    digest,
                    Some(&object.generation),
                    claim.reason,
                )?;
            }
        }
        unregistered(&db, profile, &objects, &mut unavailable, canceled)?;
        profiles.push(ReportProfile {
            profile_id: profile.id.clone(),
            kind: profile.kind.clone(),
            schema_version: entry.schema_version,
        });
    }
    for entry in storage.evidence {
        let path = format!("data/evidence/{}.sqlite", entry.sha256);
        let file = files.remove(path.as_str()).ok_or(BackupError::Ownership)?;
        if file.sha256 != entry.sha256 {
            return Err(BackupError::Corrupt);
        }
        let version = i32::try_from(entry.schema_version).map_err(|_| BackupError::Schema)?;
        let db = sqlite::verify(
            &payload.join(path),
            version,
            &entry.migrations_sha256,
            canceled,
        )?;
        let identity = db.query_row(
            "SELECT dataset_id,profile_id,kind FROM storage_identity WHERE singleton=1 AND (SELECT count(*) FROM storage_identity)=1",
            [],
            |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?, row.get::<_, String>(2)?)),
        )?;
        if identity
            != (
                entry.source_dataset_id.to_string(),
                entry.source_profile_id,
                entry.source_kind,
            )
        {
            return Err(BackupError::Ownership);
        }
    }
    if !files.is_empty()
        || unavailable.len() != manifest.missing_attachments.len()
        || !manifest
            .missing_attachments
            .iter()
            .all(|entry| unavailable.contains(entry))
    {
        return Err(BackupError::Ownership);
    }
    Ok(profiles)
}
