//! Native-only handles for backup cancellation and verified restore.
use crate::{
    MemoApp, NativePreferences, StoragePaths,
    backup::{self, BackupError, BackupOptions, Completeness, VerifiedBackup},
    dataset::restore::stage_archive,
    storage_locations::{self, DirectoryChange},
};
use std::{
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use uuid::Uuid;

pub(crate) static BACKUP_WORK: Mutex<()> = Mutex::new(());

/// Serializes tests that enter the process-wide native backup gate.
#[cfg(test)]
pub(crate) fn lock_native_backup_tests() -> std::sync::MutexGuard<'static, ()> {
    static TESTS: Mutex<()> = Mutex::new(());
    TESTS
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// The native owner may request cancellation as a worker checks boundaries.
#[derive(Default, uniffi::Object)]
pub struct BackupCancellation(pub(crate) AtomicBool);

#[uniffi::export]
impl BackupCancellation {
    /// Creates a cancellation handle for one job.
    #[uniffi::constructor]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    /// Requests cancellation before publication. The worker reports the final state.
    pub fn request(&self) {
        self.0.store(true, Ordering::Release);
    }

    /// Checks a request between platform-owned streaming reads and writes.
    pub fn requested(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

/// Holds a verified archive and private payload for at most fifteen minutes.
/// The native platform keeps the handle and renders its redacted report.
#[derive(uniffi::Object)]
pub struct NativeVerifiedBackup {
    archive: Mutex<Option<VerifiedBackup>>,
    expires: Instant,
}

impl NativeVerifiedBackup {
    /// Digest of the verified inner ZIP bytes for cross-process confirmation.
    /// An expired or consumed snapshot cannot authorize a restore.
    pub fn zip_sha256(&self) -> Result<String, BackupError> {
        let slot = self.archive.lock().map_err(|_| BackupError::Busy)?;
        if Instant::now() >= self.expires {
            return Err(BackupError::Target);
        }
        Ok(slot
            .as_ref()
            .ok_or(BackupError::Target)?
            .zip_sha256()
            .to_owned())
    }
}

#[uniffi::export]
impl NativeVerifiedBackup {
    /// Returns the report used to confirm restore, without original paths or data.
    pub fn report_json(&self) -> Result<String, BackupError> {
        let archive = self.archive.lock().map_err(|_| BackupError::Busy)?;
        if Instant::now() >= self.expires {
            return Err(BackupError::Target);
        }
        archive
            .as_ref()
            .map(|value| value.report().to_string())
            .ok_or(BackupError::Target)
    }

    /// Returns optional portable settings from the exact verified payload.
    /// The native caller uses the normal preference import gate after confirmation.
    pub fn preferences_document(&self) -> Result<Option<Vec<u8>>, BackupError> {
        let slot = self.archive.lock().map_err(|_| BackupError::Busy)?;
        if Instant::now() >= self.expires {
            return Err(BackupError::Target);
        }
        let verified = slot.as_ref().ok_or(BackupError::Target)?;
        let path = verified.payload().join("config/preferences.json");
        if !crate::storage_paths::file_exists(&path)? {
            return Ok(None);
        }
        NativePreferences::read_selected_file(&path)
            .map(Some)
            .map_err(|_| BackupError::Format)
    }
}

/// Copies and verifies the content selected by the platform, pinning the exact
/// checked payload until it is consumed or its native handle is discarded.
#[uniffi::export]
pub fn verify_native_backup(
    selected_file: String,
    staging_root: String,
    passphrase: Option<String>,
    cancel: Arc<BackupCancellation>,
) -> Result<Arc<NativeVerifiedBackup>, BackupError> {
    let _job = BACKUP_WORK.try_lock().map_err(|_| BackupError::Busy)?;
    let source = crate::attachments::open_input(Path::new(&selected_file))?;
    let archive = backup::validate_backup(
        source,
        Path::new(&staging_root),
        passphrase.as_deref(),
        &cancel.0,
    )?;
    Ok(Arc::new(NativeVerifiedBackup {
        archive: Mutex::new(Some(archive)),
        expires: Instant::now() + Duration::from_secs(15 * 60),
    }))
}

/// Creates the app-owned private staging directory. The native adapter owns the path.
#[uniffi::export]
pub fn private_backup_staging(path: String) -> Result<(), BackupError> {
    crate::private_directory(Path::new(&path)).map_err(BackupError::from)
}

/// Gets the current committed storage placement revision for trusted confirmation.
#[uniffi::export]
pub fn native_locations_revision(
    defaults: StoragePaths,
    id: String,
) -> Result<String, BackupError> {
    storage_locations::locations_revision(&defaults, &id).map_err(BackupError::from)
}

/// A registered dataset belonging to this installation's fixed context.
#[derive(uniffi::Record)]
pub struct DatasetChoice {
    /// Dataset UUID used by the trusted activation command.
    pub dataset_id: String,
    /// True for the selected dataset.
    pub active: bool,
    /// Current registered location, suitable for a native confirmation dialog.
    pub display_path: String,
}

/// Reads saved data locations without opening databases or granting file access.
#[uniffi::export]
pub fn native_dataset_choices(
    defaults: StoragePaths,
    id: String,
) -> Result<Vec<DatasetChoice>, BackupError> {
    let context = defaults.read_context(&id)?;
    let locations = defaults.read_locations(&context)?;
    Ok(locations
        .datasets
        .iter()
        .map(|entry| DatasetChoice {
            dataset_id: entry.dataset_id.to_string(),
            active: locations.active_dataset_id == Some(entry.dataset_id),
            display_path: entry.active_location.value().to_owned(),
        })
        .collect())
}

/// Platform path and confirmation parameters for an already verified archive.
#[derive(uniffi::Record)]
pub struct RestoreDestination {
    /// Fixed platform defaults, independent of active user overrides.
    pub defaults: StoragePaths,
    /// Identifier provided by the installation.
    pub application_id: String,
    /// Native selected parent on desktop or application-owned datasets directory on Android.
    pub parent: String,
    /// Revision previewed before confirmation.
    pub expected_revision: String,
    /// Whether the platform will reopen the coordinator against the new dataset.
    pub activate: bool,
    /// Whether the confirmed report expressly permits missing attachments.
    pub allow_incomplete: bool,
    /// Debug-only platform configuration for the test server.
    pub allow_insecure_http: bool,
}

#[uniffi::export]
impl MemoApp {
    /// Creates a backup in a new file authorized by the platform, returning its identity.
    /// Save the current editor buffer in the native frontend before starting.
    pub fn write_native_backup(
        &self,
        preferences: Option<Arc<NativePreferences>>,
        staging_root: String,
        destination: String,
        allow_incomplete: bool,
        passphrase: Option<String>,
        cancel: Arc<BackupCancellation>,
    ) -> Result<String, BackupError> {
        let _job = BACKUP_WORK.try_lock().map_err(|_| BackupError::Busy)?;
        let manifest = self.create_backup(
            Path::new(&staging_root),
            Path::new(&destination),
            BackupOptions {
                preferences: preferences.as_deref(),
                allow_incomplete,
                passphrase: passphrase.as_deref(),
            },
            &cancel.0,
        )?;
        Ok(manifest.backup_id)
    }

    /// Projects the exact verified input into a new private dataset. On activation
    /// the old engine stays paused until the platform reopens the app.
    pub fn restore_native_backup(
        &self,
        verified: Arc<NativeVerifiedBackup>,
        target: RestoreDestination,
        cancel: Arc<BackupCancellation>,
    ) -> Result<String, BackupError> {
        self.restore_verified(verified, target, cancel, None)
    }
}

impl MemoApp {
    /// Restore the verified bytes into the exact CLI-preflighted directory. An
    /// expired snapshot, changed catalog or replaced directory fails closed.
    pub fn restore_cli_backup(
        &self,
        verified: Arc<NativeVerifiedBackup>,
        target: RestoreDestination,
        cancel: Arc<BackupCancellation>,
        context: &storage_locations::CliRestoreContext,
    ) -> Result<String, BackupError> {
        self.restore_verified(verified, target, cancel, Some(context.parent_identity))
    }

    fn restore_verified(
        &self,
        verified: Arc<NativeVerifiedBackup>,
        target: RestoreDestination,
        cancel: Arc<BackupCancellation>,
        parent_id: Option<storage_locations::DirectoryIdentity>,
    ) -> Result<String, BackupError> {
        let _job = BACKUP_WORK.try_lock().map_err(|_| BackupError::Busy)?;
        let mut slot = verified.archive.lock().map_err(|_| BackupError::Busy)?;
        let archive = slot.as_ref().ok_or(BackupError::Target)?;
        if Instant::now() >= verified.expires {
            return Err(BackupError::Target);
        }
        if archive.manifest().completeness == Completeness::Incomplete && !target.allow_incomplete {
            return Err(BackupError::Incomplete);
        }
        let revision =
            storage_locations::locations_revision(&target.defaults, &target.application_id)?;
        if revision != target.expected_revision {
            return Err(BackupError::Ownership);
        }
        let id = Uuid::new_v4();
        let operation = Uuid::new_v4();
        let parent = Path::new(&target.parent);
        let destination = if cfg!(target_os = "android") {
            let owned_parent = Path::new(&target.defaults.data).with_file_name("datasets");
            if owned_parent != parent {
                return Err(BackupError::Path);
            }
            crate::private_directory(parent)?;
            parent.join(id.to_string())
        } else {
            storage_locations::planned_directory(DirectoryChange::NewData, parent, operation)
                .map_err(|_| BackupError::Path)?
        };
        let validate_parent = || -> Result<(), BackupError> {
            if let Some(id) = parent_id
                && storage_locations::directory_identity(parent)? != id
            {
                return Err(BackupError::Ownership);
            }
            Ok(())
        };
        validate_parent()?;
        let database_bytes = archive
            .manifest()
            .files
            .iter()
            .filter(|file| {
                matches!(
                    file.role,
                    backup::FileRole::Database | backup::FileRole::EvidenceDatabase
                )
            })
            .try_fold(0_u64, |total, file| {
                file.size_bytes
                    .parse::<u64>()
                    .ok()
                    .and_then(|bytes| total.checked_add(bytes))
            })
            .ok_or(BackupError::Limit)?;
        let temporary = destination.parent().ok_or(BackupError::Path)?;
        backup::ensure_space(temporary, database_bytes.saturating_mul(3))?;
        let stage_path = temporary.join(format!(".djhx-restore-{operation}"));
        if stage_path.symlink_metadata().is_ok() {
            return Err(BackupError::Exists);
        }
        storage_locations::new_directory(&stage_path)?;
        let mut stage = ScratchDirectory {
            parent_id: storage_locations::directory_identity(temporary)?,
            id: storage_locations::directory_identity(&stage_path)?,
            path: stage_path,
            published: false,
        };
        stage_archive(
            archive,
            &stage.path,
            id,
            target.allow_insecure_http,
            &cancel.0,
        )
        .map_err(|e| match e.code.as_str() {
            "STORAGE_CANCELED" => BackupError::Canceled,
            "STORAGE_LIMIT_EXCEEDED" => BackupError::Limit,
            "LOCAL_STORAGE_FAILED" => BackupError::Target,
            _ => BackupError::Ownership,
        })?;
        if cancel.0.load(Ordering::Acquire) {
            return Err(BackupError::Canceled);
        }
        validate_parent()?;
        if !stage.same_directory() {
            return Err(BackupError::Ownership);
        }
        // Pausing after staging keeps ordinary editing available during IO.
        if target.activate {
            self.pause_for_update().map_err(|_| BackupError::Busy)?;
        }
        if let Err(error) = rename_new(&stage.path, &destination) {
            if target.activate {
                self.resume_after_update();
            }
            return Err(error.into());
        }
        // Only the committed catalog can make this restored path writable.
        stage.published = true;
        #[cfg(unix)]
        if std::fs::File::open(temporary)
            .and_then(|directory| directory.sync_all())
            .is_err()
        {
            if target.activate {
                self.resume_after_update();
            }
            return Err(BackupError::Unknown);
        }
        let publish = storage_locations::publish_dataset(
            &target.defaults,
            &target.application_id,
            &target.expected_revision,
            storage_locations::RestoredPlacement {
                operation_id: operation,
                dataset_id: id,
                path: &destination,
                activate: target.activate,
            },
            target.allow_insecure_http,
        );
        slot.take();
        if publish.is_err() {
            // Keep the prepared dataset if the fixed catalog commit could have happened.
            return Err(BackupError::Unknown);
        }
        Ok(id.to_string())
    }
}

struct ScratchDirectory {
    path: PathBuf,
    parent_id: storage_locations::DirectoryIdentity,
    id: storage_locations::DirectoryIdentity,
    published: bool,
}

impl ScratchDirectory {
    fn same_directory(&self) -> bool {
        self.path.parent().is_some_and(|parent| {
            storage_locations::directory_identity(parent).is_ok_and(|id| id == self.parent_id)
        }) && storage_locations::directory_identity(&self.path).is_ok_and(|id| id == self.id)
    }
}

impl Drop for ScratchDirectory {
    fn drop(&mut self) {
        // Cancellation or staging failure may follow an external rename. Only
        // remove the private directory created by this operation.
        if !self.published && self.same_directory() {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }
}

#[cfg(unix)]
fn rename_new(source: &Path, target: &Path) -> std::io::Result<()> {
    use rustix::fs::{CWD, RenameFlags, renameat_with};
    renameat_with(CWD, source, CWD, target, RenameFlags::NOREPLACE).map_err(Into::into)
}

#[cfg(windows)]
fn rename_new(source: &Path, target: &Path) -> std::io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{MOVEFILE_WRITE_THROUGH, MoveFileExW};
    let wide = |path: &Path| {
        path.as_os_str()
            .encode_wide()
            .chain(Some(0))
            .collect::<Vec<_>>()
    };
    let from = wide(source);
    let to = wide(target);
    // Both buffers are NUL-terminated. Omit REPLACE_EXISTING so the destination is preserved.
    if unsafe { MoveFileExW(from.as_ptr(), to.as_ptr(), MOVEFILE_WRITE_THROUGH) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok(())
}

#[cfg(all(test, not(target_os = "android")))]
mod tests {
    use super::*;
    use crate::{CredentialStore, db, model, storage_paths::fixture_paths};
    use rusqlite::params;

    struct NoCredentials;
    impl CredentialStore for NoCredentials {
        fn load(&self, _: String) -> Option<String> {
            None
        }
        fn save(&self, _: String, _: String) -> bool {
            false
        }
        fn remove(&self, _: String) {}
    }

    fn seed(db: &rusqlite::Connection, body: &str, purge: &str, deleted: bool) -> String {
        let id = model::id();
        db::put(
            db,
            &model::LocalNote {
                id: id.clone(),
                content: body.into(),
                deleted,
                generation: 1,
                acknowledged: 0,
                base_rev: 0,
                created_at: model::now(),
                updated_at: model::now(),
                conflict: None,
                purge_state: purge.into(),
            },
        )
        .unwrap();
        id
    }

    #[test]
    fn restores_pinned_snapshot_to_new_dataset_and_isolates_old_outbox_and_recovery() {
        let _test = lock_native_backup_tests();
        let temp = tempfile::tempdir().unwrap();
        let defaults = fixture_paths(temp.path());
        let run = || {
            MemoApp::open_native(
                defaults.clone(),
                crate::APPLICATION_ID.into(),
                Box::new(NoCredentials),
                false,
            )
            .unwrap()
        };
        let app = run();
        let old_dataset = app.inner.dataset.id().to_owned();
        let user_id = model::id();
        let account = model::Profile {
            id: model::id(),
            kind: "account".into(),
            label: "Account fixture".into(),
            server_url: Some("https://memo.example.invalid".into()),
            user_id: Some(user_id.clone()),
            username: Some("fixture".into()),
            device_id: Some(model::id()),
            read_only: false,
        };
        let local = {
            let mut registry = app.inner.registry.lock().unwrap();
            app.inner
                .dataset
                .add_fixture(&mut registry, account.clone());
            registry
                .profiles
                .iter()
                .find(|p| p.kind == "local")
                .unwrap()
                .clone()
        };
        let local_db = app.inner.dataset.open_db(&local).unwrap();
        let local_note = seed(&local_db, "archived local fixture", "none", false);
        let trash = seed(&local_db, "archived trash fixture", "none", true);
        let purged = seed(&local_db, "", "purged", true);
        local_db
            .execute(
                "INSERT INTO local_requests VALUES(?1,?2)",
                params![model::id(), local_note],
            )
            .unwrap();
        drop(local_db);

        let account_db = app.inner.dataset.open_db(&account).unwrap();
        let account_note = seed(&account_db, "offline fixture", "none", false);
        let pending = seed(&account_db, "untouchable pending fixture", "pending", true);
        account_db
            .execute(
                "INSERT INTO outbox VALUES(?1,?2,'{}',1,NULL)",
                params![model::id(), account_note],
            )
            .unwrap();
        account_db
            .execute(
                "INSERT INTO purge_requests VALUES(?1,?2,1)",
                params![pending, model::id()],
            )
            .unwrap();
        drop(account_db);
        let work = temp.path().join("work");
        let destination = temp.path().join("restore");
        crate::private_directory(&destination).unwrap();
        crate::private_directory(&work).unwrap();
        let input = temp.path().join("test.zip");
        let cancel = BackupCancellation::new();
        app.write_native_backup(
            None,
            work.to_str().unwrap().into(),
            input.to_str().unwrap().into(),
            false,
            None,
            cancel.clone(),
        )
        .unwrap();
        let verified = verify_native_backup(
            input.to_str().unwrap().into(),
            work.to_str().unwrap().into(),
            None,
            cancel.clone(),
        )
        .unwrap();
        std::fs::write(&input, b"replacement after validation").unwrap();
        let restored = app
            .restore_native_backup(
                verified,
                RestoreDestination {
                    defaults: defaults.clone(),
                    application_id: crate::APPLICATION_ID.into(),
                    parent: destination.to_str().unwrap().into(),
                    expected_revision: native_locations_revision(
                        defaults.clone(),
                        crate::APPLICATION_ID.into(),
                    )
                    .unwrap(),
                    activate: true,
                    allow_incomplete: false,
                    allow_insecure_http: false,
                },
                cancel,
            )
            .unwrap();
        assert_ne!(restored, old_dataset);
        drop(app);

        let app = run();
        assert_eq!(app.inner.dataset.id(), restored);
        let registry = app.inner.registry.lock().unwrap();
        assert!(registry.persistent_bindings.is_empty());
        let new_local = registry
            .profiles
            .iter()
            .find(|p| p.kind == "local")
            .unwrap();
        assert_ne!(new_local.id, local.id);
        let db = app.inner.dataset.open_db(new_local).unwrap();
        assert_eq!(
            db::note(&db, &local_note).unwrap().content,
            "archived local fixture"
        );
        assert!(db::note(&db, &trash).unwrap().deleted);
        assert_eq!(db::note(&db, &purged).unwrap().purge_state, "purged");
        let receipts: u32 = db
            .query_row("SELECT count(*) FROM local_requests", [], |row| row.get(0))
            .unwrap();
        assert_eq!(receipts, 0);
        drop(db);

        let recovery = registry
            .profiles
            .iter()
            .find(|p| p.kind == "recovery")
            .unwrap();
        assert_ne!(recovery.id, account.id);
        assert_eq!(recovery.user_id.as_deref(), Some(user_id.as_str()));
        assert!(recovery.read_only && recovery.device_id.is_none());
        let db = app.inner.dataset.open_db(recovery).unwrap();
        assert_eq!(
            db::note(&db, &account_note).unwrap().content,
            "offline fixture"
        );
        let pending = db::note(&db, &pending).unwrap();
        assert_eq!(pending.purge_state, "pending");
        assert!(pending.content.is_empty());
        let executable: u32 = db.query_row(
            "SELECT (SELECT count(*) FROM outbox)+(SELECT count(*) FROM purge_requests)+(SELECT count(*) FROM imports)",
            [], |row| row.get(0),
        ).unwrap();
        assert_eq!(executable, 0);
        let files = std::fs::read_dir(app.inner.dataset.data().join("evidence"))
            .unwrap()
            .count();
        assert_eq!(files, 2);
        assert!(Path::new(&defaults.data).join("storage.json").is_file());
    }
}
