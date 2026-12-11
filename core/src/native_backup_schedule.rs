//! Native worker adapter for validated scheduled archive publication.
use crate::{
    BackupCancellation, MemoApp, StoragePaths,
    attachments::AttachmentInput,
    backup::{self, BackupError, BackupOptions},
    backup_jobs::{PlannedOutput, PublishedOutput, Schedule},
};
use chrono::Utc;
use std::{
    fs::File,
    io::{self, Read},
    path::Path,
    sync::Arc,
};

#[cfg(any(windows, target_os = "linux"))]
mod directory;
#[cfg(any(windows, target_os = "linux"))]
pub use directory::NativeScheduledDirectory;

/// The output document belongs to a currently authorized native directory.
#[derive(uniffi::Record)]
pub struct ScheduledDocument {
    /// Limit-checked native destination description.
    pub location_json: String,
    /// Stable native file or document identifier.
    pub provider_identity: String,
}

/// A native directory that has been reauthorized for the exact scheduled task.
#[uniffi::export(callback_interface)]
pub trait ScheduledBackupTarget: Send + Sync {
    /// Reserves a uniquely named empty child of the directory for this operation.
    fn reserve(&self, backup_id: String, encrypted: bool) -> Option<ScheduledDocument>;
    /// Writes only the specified new document, closes it, and returns the result.
    fn publish(&self, output: ScheduledDocument, private_path: String) -> bool;
    /// Rechecks grant, provider and document identity and opens the exact document.
    fn reopen(&self, output: ScheduledDocument) -> Option<Box<dyn AttachmentInput>>;
}

/// The native task registry for this device and fixed bootstrap.
#[derive(uniffi::Object)]
pub struct NativeBackupSchedule(Schedule);

#[uniffi::export]
impl NativeBackupSchedule {
    /// Opens device-local registry and ledger, validating their shared context.
    #[uniffi::constructor]
    pub fn new(defaults: StoragePaths, id: String) -> Result<Arc<Self>, BackupError> {
        Schedule::open(&defaults, &id).map(|schedule| Arc::new(Self(schedule)))
    }

    /// Returns the context ID and selected dataset ID. Native settings use both
    /// to scope their persisted directory grants and passphrase lookups.
    pub fn selection(&self) -> Result<Vec<String>, BackupError> {
        let (context, dataset) = self.0.authorization_context()?;
        Ok(vec![context, dataset])
    }

    /// Lists task controls and last successful receipts for native settings.
    pub fn jobs(&self) -> Result<String, BackupError> {
        self.0.jobs()
    }

    /// Lists tasks currently eligible for an authorized worker.
    pub fn due(&self) -> Result<String, BackupError> {
        self.0.due(Utc::now())
    }

    /// Reports interrupted output for the authorized task to reopen.
    pub fn pending_output(&self) -> Result<Option<String>, BackupError> {
        self.0.pending_output()
    }

    /// Persists a task only after the platform independently validates its authorization.
    pub fn save(
        &self,
        task: String,
        authorized_target: String,
        secret_ref: Option<String>,
    ) -> Result<(), BackupError> {
        self.0
            .save_job(&task, &authorized_target, secret_ref.as_deref(), Utc::now())
    }

    /// Stops future runs of this task without modifying its outputs or secrets.
    pub fn delete(&self, task_id: String) -> Result<(), BackupError> {
        self.0.delete_job(&task_id)
    }
}

/// Native authorization obtained separately from editable task JSON.
#[derive(uniffi::Record)]
pub struct ScheduledAuthority {
    /// Device-local task UUID.
    pub task_id: String,
    /// Directory confirmed by the native authorization service.
    pub directory_json: String,
    /// Task-bound identifier from the backup secret service.
    pub secret_ref: Option<String>,
    /// Password borrowed from native secret storage for this work.
    pub passphrase: Option<String>,
    /// Private staging root.
    pub staging_root: String,
    /// Maximum expected size of the next archive.
    pub size_limit: u64,
}

#[uniffi::export]
impl MemoApp {
    /// Consumes the due task, or finishes its already-published exact output.
    /// The callback never receives account credentials or the backup passphrase.
    pub fn run_scheduled_backup(
        &self,
        schedule: Arc<NativeBackupSchedule>,
        authority: ScheduledAuthority,
        target: Box<dyn ScheduledBackupTarget>,
        cancel: Arc<BackupCancellation>,
    ) -> Result<String, BackupError> {
        let _operation = crate::native_backup::BACKUP_WORK
            .try_lock()
            .map_err(|_| BackupError::Busy)?;
        let schedule = &schedule.0;
        let (_, active) = schedule.authorization_context()?;
        if active != self.inner.dataset.id() {
            return Err(BackupError::Ownership);
        }
        let staging = Path::new(&authority.staging_root);
        let secret = authority.secret_ref.as_deref();
        let password = authority.passphrase.as_deref();
        if secret.is_some() != password.is_some() {
            return Err(BackupError::Secret);
        }
        if let Some(pending) = schedule.pending_output()? {
            let receipt: serde_json::Value =
                serde_json::from_str(&pending).map_err(|_| BackupError::Format)?;
            if receipt
                .pointer("/output/task_id")
                .and_then(serde_json::Value::as_str)
                != Some(authority.task_id.as_str())
            {
                return Err(BackupError::Ownership);
            }
            let text = |pointer| {
                receipt
                    .pointer(pointer)
                    .and_then(serde_json::Value::as_str)
                    .ok_or(BackupError::Format)
            };
            let output = ScheduledDocument {
                provider_identity: text("/output/provider_identity")?.into(),
                location_json: receipt
                    .pointer("/output/target")
                    .ok_or(BackupError::Format)?
                    .to_string(),
            };
            let run = schedule.resume(&authority.task_id, &authority.directory_json, secret)?;
            return record(
                run,
                &*target,
                output,
                text("/output/backup_id")?,
                staging,
                password,
                &cancel,
            );
        }
        let mut run = schedule.begin(
            &authority.task_id,
            &authority.directory_json,
            secret,
            authority.size_limit,
            Utc::now(),
        )?;
        let stage = backup::private_staging(staging)?;
        let path = stage.path().join("archive");
        let manifest = self.create_backup(
            staging,
            &path,
            BackupOptions {
                passphrase: password,
                ..BackupOptions::default()
            },
            &cancel.0,
        )?;
        let checked = backup::validate_backup(File::open(&path)?, staging, password, &cancel.0)?;
        let receipt_hash = checked.manifest_sha256().to_owned();
        drop(checked);
        let (size_bytes, archive_hash) = backup::stream(
            File::open(&path)?,
            io::sink(),
            authority.size_limit,
            &cancel.0,
            BackupError::from,
        )?;
        run.check_capacity(size_bytes)?;
        let output = target
            .reserve(manifest.backup_id.clone(), password.is_some())
            .ok_or(BackupError::Permission)?;
        run.prepare_output(PlannedOutput {
            backup_id: &manifest.backup_id,
            resolved_file_json: &output.location_json,
            provider_identity: &output.provider_identity,
            size_bytes,
            archive_sha256: &archive_hash,
            manifest_sha256: &receipt_hash,
        })?;
        let private_path = path
            .into_os_string()
            .into_string()
            .map_err(|_| BackupError::Path)?;
        if !target.publish(copy_document(&output), private_path) {
            return Err(BackupError::Unknown);
        }
        record(
            run,
            &*target,
            output,
            &manifest.backup_id,
            staging,
            password,
            &cancel,
        )
    }
}

fn copy_document(document: &ScheduledDocument) -> ScheduledDocument {
    ScheduledDocument {
        location_json: document.location_json.clone(),
        provider_identity: document.provider_identity.clone(),
    }
}

struct Reader(Box<dyn AttachmentInput>);
impl Read for Reader {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let bytes = self
            .0
            .read_chunk(buffer.len().min(64 * 1024) as u32)
            .ok_or_else(|| io::Error::other("provider read"))?;
        let portion = buffer
            .get_mut(..bytes.len())
            .ok_or_else(|| io::Error::other("provider size"))?;
        portion.copy_from_slice(&bytes);
        Ok(bytes.len())
    }
}

fn record(
    run: crate::backup_jobs::ScheduledRun<'_>,
    target: &dyn ScheduledBackupTarget,
    output: ScheduledDocument,
    backup_id: &str,
    root: &Path,
    passphrase: Option<&str>,
    cancel: &BackupCancellation,
) -> Result<String, BackupError> {
    let reader = target
        .reopen(copy_document(&output))
        .ok_or(BackupError::Permission)?;
    run.record_verified(
        PublishedOutput {
            backup_id,
            resolved_file_json: &output.location_json,
            provider_identity: &output.provider_identity,
            reader: &mut Reader(reader),
            staging_root: root,
            passphrase,
        },
        Utc::now(),
        &cancel.0,
    )
}

#[cfg(all(test, any(windows, target_os = "linux")))]
mod tests {
    use super::*;
    use crate::{CredentialStore, storage_paths::fixture_paths};
    use serde_json::json;

    struct EmptyCredentials;
    impl CredentialStore for EmptyCredentials {
        fn load(&self, _: String) -> Option<String> {
            None
        }
        fn save(&self, _: String, _: String) -> bool {
            false
        }
        fn remove(&self, _: String) {}
    }

    #[test]
    fn publishes_through_approved_directory_and_only_then_updates_schedule() {
        let _test = crate::native_backup::lock_native_backup_tests();
        let root = tempfile::tempdir().unwrap();
        let defaults = fixture_paths(root.path());
        let id = crate::APPLICATION_ID.to_owned();
        let app = MemoApp::open_native(
            defaults.clone(),
            id.clone(),
            Box::new(EmptyCredentials),
            false,
        )
        .unwrap();
        let scheduled = NativeBackupSchedule::new(defaults, id).unwrap();
        let work = root.path().join("work");
        let selected = root.path().join("destination");
        crate::private_directory(&work).unwrap();
        crate::private_directory(&selected).unwrap();
        let selected = selected.canonicalize().unwrap();
        let identity = crate::backup_jobs::native_directory_identity(&selected).unwrap();
        let task = uuid::Uuid::new_v4().to_string();
        let dataset = scheduled.selection().unwrap().remove(1);
        let directory = json!({"kind":"native","path":selected});
        let job = json!({
            "task_id": task, "dataset_id": dataset, "enabled": true, "target": directory,
            "scope": {"kind":"dataset_all","dataset_id": dataset}, "interval_hours": 24,
            "retain_successful": 7, "capacity_bytes": null, "encryption":"none","secret_ref":null,
            "last_success_at":null,"next_due_at":null
        });
        scheduled
            .0
            .save_job(
                &job.to_string(),
                &directory.to_string(),
                None,
                Utc::now() - chrono::Duration::hours(25),
            )
            .unwrap();
        let cancel = BackupCancellation::new();
        let granted = NativeScheduledDirectory::open(&selected, &identity, cancel.clone()).unwrap();
        assert!(scheduled.due().unwrap().starts_with("[{"));
        let candidates = app
            .run_scheduled_backup(
                scheduled.clone(),
                ScheduledAuthority {
                    task_id: task,
                    directory_json: directory.to_string(),
                    secret_ref: None,
                    passphrase: None,
                    staging_root: work.to_str().unwrap().into(),
                    size_limit: 16 * 1024 * 1024,
                },
                Box::new(granted),
                cancel,
            )
            .unwrap();
        assert_eq!(candidates, "[]");
        assert_eq!(scheduled.due().unwrap(), "[]");
        assert!(scheduled.pending_output().unwrap().is_none());
        let entries: Vec<_> = std::fs::read_dir(selected)
            .unwrap()
            .collect::<Result<_, _>>()
            .unwrap();
        assert_eq!(entries.len(), 1);
        assert!(
            entries[0]
                .file_name()
                .to_string_lossy()
                .ends_with(".djhx-backup.zip")
        );
    }
}
