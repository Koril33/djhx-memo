use super::*;
use crate::{CredentialStore, MemoApp};
use serde_json::json;
use std::io::Cursor;
use std::sync::Arc;

#[derive(Default)]
struct Secrets;

impl CredentialStore for Secrets {
    fn load(&self, _: String) -> Option<String> {
        None
    }

    fn save(&self, _: String, _: String) -> bool {
        false
    }

    fn remove(&self, _: String) {}
}

fn trial() -> (tempfile::TempDir, PathBuf, Arc<MemoApp>) {
    let temp = tempfile::tempdir().unwrap();
    let work = temp.path().join("work");
    crate::private_directory(&work).unwrap();
    let app = MemoApp::new(
        temp.path().join("active").to_string_lossy().into_owned(),
        Box::<Secrets>::default(),
        false,
    )
    .unwrap();
    (temp, work, app)
}

fn create(app: &MemoApp, content: &str) {
    let response: serde_json::Value = serde_json::from_str(
        &app.invoke(
            json!({
                "action": "create",
                "content": content,
                "request_id": Uuid::new_v4()
            })
            .to_string(),
        ),
    )
    .unwrap();
    assert_eq!(response["ok"], true, "{response}");
}

#[test]
fn backup_round_trip_checks_exact_data_and_new_output() {
    let (temp, work, app) = trial();
    create(&app, "backup fixture");
    let output = temp.path().join("sample.djhx-backup.zip");
    let canceled = AtomicBool::default();
    let manifest = app
        .create_backup(&work, &output, BackupOptions::default(), &canceled)
        .unwrap();
    let verified = validate_backup(File::open(&output).unwrap(), &work, None, &canceled).unwrap();
    assert_eq!(&manifest, verified.manifest());
    assert_eq!(verified.report()["completeness"], "complete");
    assert_eq!(verified.report()["file_count"], "3");
    assert!(hash(verified.zip_sha256()));
    assert!(hash(verified.manifest_sha256()));
    let database = manifest
        .files
        .iter()
        .find(|f| f.role == FileRole::Database)
        .unwrap();
    let db = rusqlite::Connection::open_with_flags(
        verified.payload().join(&database.path),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    assert_eq!(
        db.query_row("SELECT content FROM notes", [], |r| r.get::<_, String>(0))
            .unwrap(),
        "backup fixture"
    );
    let first = fs::read(&output).unwrap();
    assert_eq!(
        app.create_backup(&work, &output, BackupOptions::default(), &canceled)
            .unwrap_err(),
        BackupError::Exists
    );
    assert_eq!(fs::read(&output).unwrap(), first);

    let mut trailing = first;
    trailing.push(0);
    assert!(matches!(
        validate_backup(Cursor::new(trailing), &work, None, &canceled),
        Err(BackupError::Format)
    ));

    let stopped = temp.path().join("canceled.zip");
    canceled.store(true, Ordering::Release);
    assert_eq!(
        app.create_backup(&work, &stopped, BackupOptions::default(), &canceled)
            .unwrap_err(),
        BackupError::Canceled
    );
    assert!(!stopped.exists());
}

#[test]
fn incomplete_backup_must_be_explicit_and_reports_exact_missing_digest() {
    let (temp, work, app) = trial();
    let digest = "a".repeat(64);
    create(
        &app,
        &format!("![fixture](djhx:attachment/sha256/{digest})"),
    );
    let canceled = AtomicBool::default();
    let output = temp.path().join("sample.zip");
    assert_eq!(
        app.create_backup(&work, &output, BackupOptions::default(), &canceled)
            .unwrap_err(),
        BackupError::Incomplete
    );
    assert!(!output.exists());
    let options = BackupOptions {
        allow_incomplete: true,
        ..BackupOptions::default()
    };
    let manifest = app
        .create_backup(&work, &output, options, &canceled)
        .unwrap();
    assert_eq!(manifest.completeness, Completeness::Incomplete);
    let verified = validate_backup(File::open(&output).unwrap(), &work, None, &canceled).unwrap();
    assert_eq!(verified.report()["missing_count"], "1");
    assert_eq!(
        verified.report()["missing_attachments"][0]["digest"],
        digest
    );
}

#[test]
fn age_requires_the_configured_factor_and_authenticates_until_eof() {
    let (temp, work, app) = trial();
    let passphrase = "備忘錄-private-fixture";
    create(&app, "encrypted fixture");
    let canceled = AtomicBool::default();
    let output = temp.path().join("sample.zip.age");
    app.create_backup(
        &work,
        &output,
        BackupOptions {
            passphrase: Some(passphrase),
            ..BackupOptions::default()
        },
        &canceled,
    )
    .unwrap();
    let bytes = fs::read(&output).unwrap();
    assert!(bytes.starts_with(b"age-encryption.org/v1\n-> scrypt "));
    assert!(matches!(
        validate_backup(bytes.as_slice(), &work, None, &canceled),
        Err(BackupError::Secret)
    ));
    let plaintext = validate_backup(bytes.as_slice(), &work, Some(passphrase), &canceled).unwrap();
    assert_eq!(plaintext.manifest().completeness, Completeness::Complete);
    assert!(matches!(
        validate_backup(
            bytes.as_slice(),
            &work,
            Some("incorrect fixture phrase"),
            &canceled
        ),
        Err(BackupError::Auth)
    ));
    assert!(matches!(
        validate_backup(
            &bytes[..bytes.len() - 1],
            &work,
            Some(passphrase),
            &canceled
        ),
        Err(BackupError::Auth)
    ));
    let mut trailing = bytes.clone();
    trailing.push(0);
    assert!(matches!(
        validate_backup(trailing.as_slice(), &work, Some(passphrase), &canceled),
        Err(BackupError::Auth)
    ));
    let mut expensive = bytes;
    let factor = expensive.windows(4).position(|p| p == b" 16\n").unwrap();
    expensive[factor + 2] = b'7';
    assert!(matches!(
        validate_backup(expensive.as_slice(), &work, Some(passphrase), &canceled),
        Err(BackupError::KdfLimit)
    ));
}

#[test]
fn canonical_migrations_do_not_authorize_an_unexpected_sqlite_object() {
    let (temp, work, app) = trial();
    create(&app, "backup fixture");
    let output = temp.path().join("sample.zip");
    let canceled = AtomicBool::default();
    app.create_backup(&work, &output, BackupOptions::default(), &canceled)
        .unwrap();
    let verified = validate_backup(File::open(output).unwrap(), &work, None, &canceled).unwrap();
    let data = verified
        .manifest()
        .files
        .iter()
        .find(|f| f.role == FileRole::Database)
        .unwrap();
    let copy = temp.path().join("tampered.sqlite");
    fs::copy(verified.payload().join(&data.path), &copy).unwrap();
    let db = rusqlite::Connection::open(&copy).unwrap();
    db.execute(
        "CREATE VIEW added_by_other_tool AS SELECT content FROM notes",
        [],
    )
    .unwrap();
    drop(db);
    let schema = &verified.manifest().schemas[0];
    assert!(matches!(
        sqlite::verify(
            &copy,
            schema.schema_version,
            &schema.migrations_sha256,
            &canceled
        ),
        Err(BackupError::Schema)
    ));
}

#[test]
fn store_preflight_accepts_zip64_and_descriptors_but_rejects_local_aliases() {
    use zip::{CompressionMethod, ZipWriter, write::SimpleFileOptions};
    let tmp = tempfile::tempdir().unwrap();
    let path = tmp.path().join("descriptors.zip");
    let mut writer = ZipWriter::new_stream(File::create_new(&path).unwrap());
    writer.set_raw_zip64_extensible_data_sector(Box::new([]));
    for name in [
        "manifest.json",
        "data/storage.json",
        "data/profiles.json",
        "data/spaces/a11b1111-1111-4111-8111-111111111111/notes.sqlite",
    ] {
        writer
            .start_file(
                name,
                SimpleFileOptions::default()
                    .large_file(true)
                    .compression_method(CompressionMethod::Stored)
                    .unix_permissions(0o600),
            )
            .unwrap();
        writer.write_all(b"synthetic").unwrap();
    }
    writer.finish().unwrap();
    let mut input = File::open(&path).unwrap();
    let length = input.metadata().unwrap().len();
    let canceled = AtomicBool::default();
    assert_eq!(
        wire::preflight(&mut input, length, &canceled)
            .unwrap()
            .bytes,
        36
    );
    drop(input);
    let mut wire = fs::read(&path).unwrap();
    wire[30] = b'x';
    fs::write(&path, wire).unwrap();
    let mut input = File::open(path).unwrap();
    assert!(matches!(
        wire::preflight(&mut input, length, &canceled),
        Err(BackupError::Format)
    ));
}

#[test]
fn backs_up_exact_attachment_generation_and_committed_wal() {
    let (temp, work, app) = trial();
    let profile = app.inner.local_profile();
    let active = app.inner.open_db(&profile).unwrap();
    let attachment_dir = app.inner.dataset.space_dir(&profile).join("attachments");
    let mut bytes = Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(1, 1)
        .write_to(&mut bytes, image::ImageFormat::Png)
        .unwrap();
    let image = bytes.get_ref().as_slice();
    let digest = format!("{:x}", Sha256::digest(image));
    let generation = Uuid::new_v4().to_string();
    let actual = attachment_dir.join(format!("blob-{generation}"));
    fs::write(&actual, image).unwrap();
    fs::write(
        attachment_dir.join("stage-not-an-archive-object"),
        b"orphan fixture",
    )
    .unwrap();
    active
        .execute(
            "INSERT INTO attachment_objects VALUES(?1,?2,'image/png',?3,1,1)",
            rusqlite::params![digest, generation, image.len() as i64],
        )
        .unwrap();
    let note = format!("![fixture](djhx:attachment/sha256/{digest})");
    create(&app, &note);
    let canceled = AtomicBool::default();
    let output = temp.path().join("archive.zip");
    let manifest = app
        .create_backup(&work, &output, BackupOptions::default(), &canceled)
        .unwrap();
    let attachment = manifest
        .files
        .iter()
        .find(|item| item.role == FileRole::Attachment)
        .unwrap();
    assert_eq!(
        attachment.object_generation.as_deref(),
        Some(generation.as_str())
    );
    assert_eq!(attachment.sha256, digest);
    assert_eq!(manifest.files.len(), 4);
    let verified = validate_backup(File::open(&output).unwrap(), &work, None, &canceled).unwrap();
    assert_eq!(
        fs::read(verified.payload().join(&attachment.path)).unwrap(),
        image
    );
    let db = verified.open_space(&profile.id).unwrap();
    assert_eq!(
        db.query_row("SELECT content FROM notes", [], |r| r.get::<_, String>(0))
            .unwrap(),
        note
    );
    // The source still contains its database and registered attachment.
    assert_eq!(fs::read(&actual).unwrap(), image);
    drop(db);
    drop(verified);

    active
        .execute(
            "UPDATE attachment_objects SET width=2 WHERE digest=?1",
            [&digest],
        )
        .unwrap();
    assert_eq!(
        app.create_backup(
            &work,
            &temp.path().join("wrong-dimensions.zip"),
            BackupOptions::default(),
            &canceled
        )
        .unwrap_err(),
        BackupError::Incomplete
    );
    active
        .execute(
            "UPDATE attachment_objects SET width=1 WHERE digest=?1",
            [&digest],
        )
        .unwrap();
    fs::write(&actual, b"damaged generation").unwrap();
    let output = temp.path().join("partial.zip");
    let options = BackupOptions {
        allow_incomplete: true,
        ..BackupOptions::default()
    };
    let manifest = app
        .create_backup(&work, &output, options, &canceled)
        .unwrap();
    assert_eq!(manifest.completeness, Completeness::Incomplete);
    assert!(
        manifest
            .files
            .iter()
            .all(|f| f.role != FileRole::Attachment)
    );
    let verified = validate_backup(File::open(&output).unwrap(), &work, None, &canceled).unwrap();
    assert_eq!(
        verified.report()["missing_attachments"][0]["reason"],
        "corrupt"
    );
}
