//! Device-local scheduled backup policy for trusted native workers.
//!
//! A registry describes jobs and prior outputs. It does not grant access to
//! external paths, Android providers, or the native credential service.

use crate::{
    StoragePaths,
    backup::{BackupError, Completeness, validate_backup},
    dataset::nullable,
    storage_paths::{
        check_private_directory, decimal, file_exists, valid_path, valid_timestamp, write_json,
    },
};
use chrono::{DateTime, Duration, SecondsFormat, Utc};
use serde::{
    Deserialize, Serialize,
    de::{self, DeserializeOwned},
};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    fs::{File, OpenOptions},
    io::{self, Read},
    path::{Path, PathBuf},
    sync::atomic::AtomicBool,
};
use uuid::{Uuid, Variant};

const JOBS: &str = "backup-jobs.json";
const LEDGER: &str = "backup-ledger.json";
const PUBLICATION: &str = "backup-publication.json";
const MAX_JSON: usize = 16 * 1024 * 1024;
const MAX_JOBS: usize = 32;
const MAX_ENTRIES: usize = 10_000;
const MAX_ARCHIVE: u64 = 64 * 1024 * 1024 * 1024 + 17 * 1024 * 1024;
type Result<T> = std::result::Result<T, BackupError>;

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields, rename_all = "snake_case", tag = "kind")]
enum Target {
    Native { path: String },
    Saf { uri: String, display_name: String },
}

impl Target {
    fn valid(&self) -> bool {
        match self {
            Self::Native { path } => valid_path(path),
            Self::Saf { uri, display_name } => {
                uri.starts_with("content://")
                    && uri.len() <= 4096
                    && !uri
                        .chars()
                        .any(|c| c.is_control() || c.is_whitespace() || c == '\\')
                    && reqwest::Url::parse(uri).is_ok_and(|url| {
                        url.host_str().is_some_and(|host| !host.is_empty())
                            && url.password().is_none()
                            && url.username().is_empty()
                            && url.port().is_none()
                            && url.query().is_none()
                            && url.fragment().is_none()
                            && url.path().len() > 1
                    })
                    && !display_name.is_empty()
                    && display_name.len() <= 512
                    && display_name.chars().count() <= 128
                    && !display_name.chars().any(char::is_control)
            }
        }
    }

    // The native authority also verifies provider identity and that the opened
    // file is a child of the held directory handle. A URI/path cannot do that.
    fn belongs_to(&self, directory: &Self) -> bool {
        match (self, directory) {
            (Self::Native { path }, Self::Native { path: root }) => {
                Path::new(path).parent() == Some(Path::new(root.as_str()))
            }
            (Self::Saf { uri, .. }, Self::Saf { uri: tree, .. }) => {
                let Some((authority, root, true)) = saf_tree(uri) else {
                    return false;
                };
                saf_tree(tree) == Some((authority, root, false))
            }
            _ => false,
        }
    }
}

fn saf_tree(uri: &str) -> Option<(String, String, bool)> {
    let url = reqwest::Url::parse(uri).ok()?;
    let pieces = url.path_segments()?.collect::<Vec<_>>();
    let (root, child) = match pieces.as_slice() {
        ["tree", root] if !root.is_empty() => (*root, false),
        ["tree", root, "document", child]
            if !root.is_empty() && !child.is_empty() && root != child =>
        {
            (*root, true)
        }
        _ => return None,
    };
    Some((url.host_str()?.into(), root.into(), child))
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    kind: String,
    dataset_id: String,
}

impl Scope {
    fn valid(&self, dataset: &str) -> bool {
        self.kind == "dataset_all" && self.dataset_id == dataset
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Job {
    task_id: String,
    dataset_id: String,
    enabled: bool,
    target: Target,
    scope: Scope,
    interval_hours: u32,
    retain_successful: u32,
    #[serde(deserialize_with = "nullable")]
    capacity_bytes: Option<String>,
    encryption: Encryption,
    #[serde(deserialize_with = "nullable")]
    secret_ref: Option<String>,
    #[serde(deserialize_with = "nullable")]
    last_success_at: Option<String>,
    #[serde(deserialize_with = "nullable")]
    next_due_at: Option<String>,
}

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Encryption {
    None,
    AgePassphrase,
}

impl Job {
    fn valid(&self) -> bool {
        uuid(&self.task_id)
            && uuid(&self.dataset_id)
            && self.scope.valid(&self.dataset_id)
            && self.target.valid()
            && (1..=720).contains(&self.interval_hours)
            && (1..=365).contains(&self.retain_successful)
            && self
                .capacity_bytes
                .as_deref()
                .is_none_or(|cap| decimal(cap).is_ok_and(|cap| cap > 0))
            && match self.encryption {
                Encryption::None => self.secret_ref.is_none(),
                Encryption::AgePassphrase => self.secret_ref.as_deref().is_some_and(|reference| {
                    !reference.is_empty()
                        && reference.len() <= 256
                        && !reference.chars().any(char::is_control)
                }),
            }
            && self.last_success_at.as_deref().is_none_or(valid_timestamp)
            && self.next_due_at.as_deref().is_none_or(valid_timestamp)
    }

    fn due(&self, time: &str) -> bool {
        self.enabled && self.next_due_at.as_deref().is_none_or(|next| next <= time)
    }

    fn schedule_after(&mut self, time: DateTime<Utc>) -> Result<()> {
        let hours = Duration::hours(i64::from(self.interval_hours));
        let due = time.checked_add_signed(hours).ok_or(BackupError::Limit)?;
        self.next_due_at = self.enabled.then(|| iso(due));
        Ok(())
    }
}

#[derive(Clone, Debug, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    task_id: String,
    dataset_id: String,
    backup_id: String,
    scope: Scope,
    target: Target,
    archive_sha256: String,
    manifest_sha256: String,
    size_bytes: String,
    completed_at: String,
    completeness: Completeness,
}

impl Entry {
    fn valid(&self) -> bool {
        uuid(&self.task_id)
            && uuid(&self.dataset_id)
            && uuid(&self.backup_id)
            && self.scope.valid(&self.dataset_id)
            && self.target.valid()
            && hash(&self.archive_sha256)
            && hash(&self.manifest_sha256)
            && decimal(&self.size_bytes).is_ok_and(|size| (1..=MAX_ARCHIVE).contains(&size))
            && valid_timestamp(&self.completed_at)
    }

    fn owned_by(&self, job: &Job) -> bool {
        self.task_id == job.task_id && self.dataset_id == job.dataset_id && self.scope == job.scope
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Jobs {
    document_type: String,
    format_version: u32,
    context_id: String,
    revision: String,
    #[serde(deserialize_with = "bounded_list::<_, _, MAX_JOBS>")]
    jobs: Vec<Job>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Ledger {
    document_type: String,
    format_version: u32,
    context_id: String,
    revision: String,
    #[serde(deserialize_with = "bounded_list::<_, _, MAX_ENTRIES>")]
    entries: Vec<Entry>,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Publication {
    document_type: String,
    format_version: u32,
    context_id: String,
    #[serde(deserialize_with = "nullable")]
    published_at: Option<String>,
    directory: Target,
    output: OutputCommit,
}

#[derive(Clone, Deserialize, PartialEq, Eq, Serialize)]
#[serde(deny_unknown_fields)]
struct OutputCommit {
    backup_id: String,
    task_id: String,
    dataset_id: String,
    target: Target,
    provider_identity: String,
    size_bytes: String,
    archive_sha256: String,
    manifest_sha256: String,
    completeness: Completeness,
    phase: PublicationPhase,
}

#[derive(Clone, Copy, Deserialize, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum PublicationPhase {
    Writing,
    Published,
    LedgerRecorded,
}

impl Publication {
    fn valid(&self, context_id: &str) -> bool {
        self.document_type == "backup_publication"
            && self.format_version == 1
            && self.context_id == context_id
            && self.directory.valid()
            && self.output.target.valid()
            && self.output.target.belongs_to(&self.directory)
            && uuid(&self.output.backup_id)
            && uuid(&self.output.task_id)
            && uuid(&self.output.dataset_id)
            && hash(&self.output.archive_sha256)
            && hash(&self.output.manifest_sha256)
            && decimal(&self.output.size_bytes).is_ok_and(|size| (1..=MAX_ARCHIVE).contains(&size))
            && valid_provider(&self.output.provider_identity)
            && self.output.completeness == Completeness::Complete
            && match self.output.phase {
                PublicationPhase::Writing => self.published_at.is_none(),
                _ => self.published_at.as_deref().is_some_and(valid_timestamp),
            }
    }

    fn matches(&self, job: &Job) -> bool {
        self.output.task_id == job.task_id
            && self.output.dataset_id == job.dataset_id
            && self.directory == job.target
    }
}

struct Files {
    root: PathBuf,
    active: String,
    jobs: Jobs,
    ledger: Ledger,
    publication: Option<Publication>,
    publication_path: PathBuf,
    _lock: File,
}

impl Files {
    fn write_jobs(&mut self) -> Result<()> {
        bump(&mut self.jobs.revision)?;
        persist(&self.root.join(JOBS), &self.jobs)
    }

    fn write_ledger(&mut self) -> Result<()> {
        bump(&mut self.ledger.revision)?;
        persist(&self.root.join(LEDGER), &self.ledger)
    }
}

/// Resolves scheduler state through the fixed bootstrap and checks revisions on
/// each operation. Device jobs do not follow freshly restored datasets.
pub struct Schedule {
    defaults: StoragePaths,
    application_id: String,
}

impl Schedule {
    /// Attach to a prepared native context, without creating or rewriting state.
    pub fn open(defaults: &StoragePaths, application_id: &str) -> Result<Self> {
        let schedule = Self {
            defaults: defaults.clone(),
            application_id: application_id.into(),
        };
        schedule.files()?;
        Ok(schedule)
    }

    /// Returns only due jobs in the current dataset. The platform must renew
    /// access and acquire a run before any external I/O.
    pub fn due(&self, now: DateTime<Utc>) -> Result<String> {
        let files = self.files()?;
        let now = iso(now);
        let due = files
            .jobs
            .jobs
            .iter()
            .filter(|job| job.dataset_id == files.active && job.due(&now))
            .collect::<Vec<_>>();
        serde_json::to_string(&due).map_err(|_| BackupError::Format)
    }

    /// Returns task settings for trusted native settings, including inactive
    /// tasks. Persisted references are not permissions or password values.
    pub fn jobs(&self) -> Result<String> {
        let files = self.files()?;
        serde_json::to_string(&files.jobs.jobs).map_err(|_| BackupError::Format)
    }

    /// Create or update a native-authorized task in the active dataset. The
    /// separate descriptor and secret reference must come from a validated
    /// native picker/authorization store and a task-bound credential lookup.
    pub fn save_job(
        &self,
        job_json: &str,
        authorized_target_json: &str,
        authorized_secret_ref: Option<&str>,
        now: DateTime<Utc>,
    ) -> Result<()> {
        let mut files = self.files()?;
        if files.publication.is_some() {
            return Err(BackupError::Unknown);
        }
        let mut job: Job = parse(job_json.as_bytes(), 64 * 1024)?;
        require_authority(&job, authorized_target_json, authorized_secret_ref)?;
        if job.dataset_id != files.active {
            return Err(BackupError::Ownership);
        }

        let existing = files
            .jobs
            .jobs
            .iter()
            .position(|entry| entry.task_id == job.task_id);
        if let Some(index) = existing {
            let old = &files.jobs.jobs[index];
            if old.dataset_id != job.dataset_id || old.scope != job.scope {
                return Err(BackupError::Ownership);
            }
            job.last_success_at = old.last_success_at.clone();
            job.schedule_after(now)?;
            files.jobs.jobs[index] = job;
        } else {
            if files.jobs.jobs.len() == MAX_JOBS {
                return Err(BackupError::Limit);
            }
            if files
                .ledger
                .entries
                .iter()
                .any(|entry| entry.task_id == job.task_id)
            {
                return Err(BackupError::Ownership);
            }
            job.last_success_at = None;
            job.schedule_after(now)?;
            files.jobs.jobs.push(job);
        }
        // Initialize the ledger first. A crash between the two writes leaves
        // an empty registry, never a runnable task without its ledger.
        if !file_exists(&files.root.join(LEDGER))? {
            files.write_ledger()?;
        }
        files.write_jobs()
    }

    /// Stops scheduling this task, retaining both all archives and their ledger.
    pub fn delete_job(&self, task_id: &str) -> Result<()> {
        let mut files = self.files()?;
        if files
            .publication
            .as_ref()
            .is_some_and(|receipt| receipt.output.task_id == task_id)
        {
            return Err(BackupError::Unknown);
        }
        let index = files
            .jobs
            .jobs
            .iter()
            .position(|job| job.task_id == task_id)
            .ok_or(BackupError::Target)?;
        files.jobs.jobs.remove(index);
        files.write_jobs()
    }

    /// Acquire one due task and hold the native schedule lease until the
    /// worker records its outcome or drops the run. A positive declared
    /// size is a conservative preflight bound for the next output.
    pub fn begin(
        &self,
        task_id: &str,
        authorized_target_json: &str,
        authorized_secret_ref: Option<&str>,
        size_upper_bound: u64,
        now: DateTime<Utc>,
    ) -> Result<ScheduledRun<'_>> {
        let files = self.files()?;
        let job = files
            .jobs
            .jobs
            .iter()
            .find(|job| job.task_id == task_id)
            .cloned()
            .ok_or(BackupError::Target)?;
        require_authority(&job, authorized_target_json, authorized_secret_ref)?;
        if files.publication.is_some() {
            return Err(BackupError::Unknown);
        }
        if files.active != job.dataset_id || !job.due(&iso(now)) {
            return Err(BackupError::Ownership);
        }
        if files.ledger.entries.len() == MAX_ENTRIES
            || !(1..=MAX_ARCHIVE).contains(&size_upper_bound)
        {
            return Err(BackupError::Limit);
        }
        if let Some(cap) = job.capacity_bytes.as_deref() {
            let cap = decimal(cap)?;
            let kept_bytes = files
                .ledger
                .entries
                .iter()
                .filter(|entry| entry.owned_by(&job) && !entry.target.belongs_to(&job.target))
                .try_fold(0u64, |sum, entry| {
                    sum.checked_add(decimal(&entry.size_bytes)?)
                        .ok_or(BackupError::Limit)
                })?;
            if kept_bytes
                .checked_add(size_upper_bound)
                .is_none_or(|total| total > cap)
            {
                return Err(BackupError::Space);
            }
        }
        Ok(ScheduledRun {
            schedule: self,
            files,
            job,
            size_upper_bound,
        })
    }

    /// Resolves the active context and dataset for a trusted native credential
    /// key. A caller must additionally bind its key to the task UUID.
    pub fn authorization_context(&self) -> Result<(String, String)> {
        let (context, dataset, _) = self.active()?;
        Ok((context, dataset))
    }

    /// Returns the exact interrupted output descriptor for a trusted native
    /// adapter. A descriptor is not a provider grant and must be reauthorized.
    pub fn pending_output(&self) -> Result<Option<String>> {
        let files = self.files()?;
        let Some(receipt) = files.publication else {
            return Ok(None);
        };
        if receipt.output.dataset_id != files.active {
            return Err(BackupError::Ownership);
        }
        serde_json::to_string(&receipt)
            .map(Some)
            .map_err(|_| BackupError::Format)
    }

    /// Reacquires the exact interrupted output without authorizing a new one.
    /// The adapter reopens the previous target under the original platform
    /// identity and must present that identity again at read-back.
    pub fn resume(
        &self,
        task_id: &str,
        authorized_target_json: &str,
        authorized_secret_ref: Option<&str>,
    ) -> Result<ScheduledRun<'_>> {
        let files = self.files()?;
        let receipt = files.publication.as_ref().ok_or(BackupError::Target)?;
        let job = files
            .jobs
            .jobs
            .iter()
            .find(|job| job.task_id == task_id)
            .cloned()
            .ok_or(BackupError::Target)?;
        if files.active != job.dataset_id || !receipt.matches(&job) {
            return Err(BackupError::Ownership);
        }
        require_authority(&job, authorized_target_json, authorized_secret_ref)?;
        let size_upper_bound = decimal(&receipt.output.size_bytes)?;
        Ok(ScheduledRun {
            schedule: self,
            files,
            job,
            size_upper_bound,
        })
    }

    fn active(&self) -> Result<(String, String, PathBuf)> {
        let context = self.defaults.read_context(&self.application_id)?;
        let placement = self.defaults.read_locations(&context)?;
        let active = placement.active()?.dataset_id.to_string();
        let root = PathBuf::from(placement.paths().state);
        check_private_directory(&root)?;
        Ok((context.context_id.to_string(), active, root))
    }

    fn files(&self) -> Result<Files> {
        let bootstrap = self.defaults.bootstrap();
        check_private_directory(&bootstrap)?;
        // The existing bootstrap lock serializes device-state writes with
        // relocation and restore, including across separate processes.
        let path = bootstrap.join(".init.lock");
        if !file_exists(&path)? {
            return Err(BackupError::Unknown);
        }
        let lock = OpenOptions::new().read(true).write(true).open(&path)?;
        lock.try_lock().map_err(|_| BackupError::Busy)?;
        let (context_id, active, root) = self.active()?;
        let mut jobs = match load::<Jobs>(&root.join(JOBS))? {
            Some(value) => value,
            None => Jobs {
                document_type: "backup_jobs".into(),
                format_version: 1,
                context_id: context_id.clone(),
                revision: "0".into(),
                jobs: Vec::new(),
            },
        };
        let ledger = match load::<Ledger>(&root.join(LEDGER))? {
            Some(value) => value,
            None if jobs.jobs.is_empty() => Ledger {
                document_type: "backup_ledger".into(),
                format_version: 1,
                context_id: context_id.clone(),
                revision: "0".into(),
                entries: Vec::new(),
            },
            None => return Err(BackupError::Unknown),
        };
        validate_documents(&jobs, &ledger, &context_id)?;
        reconcile_successes(&mut jobs, &ledger)?;
        let publication_path = bootstrap.join(PUBLICATION);
        let publication = load::<Publication>(&publication_path)?;
        if publication
            .as_ref()
            .is_some_and(|receipt| !receipt.valid(&context_id))
        {
            return Err(BackupError::Unknown);
        }
        Ok(Files {
            root,
            active,
            jobs,
            ledger,
            publication,
            publication_path,
            _lock: lock,
        })
    }
}

/// Holds an exclusive, dataset-bound job. Native code must create a unique
/// child output using the authorized directory and return a reopened reader.
pub struct ScheduledRun<'a> {
    schedule: &'a Schedule,
    files: Files,
    job: Job,
    size_upper_bound: u64,
}

impl ScheduledRun<'_> {
    /// Enforces the aggregate byte limit using all retained outputs for the
    /// task, including outputs under a previous grant. Call before reserving
    /// an external file. It never removes an earlier complete backup.
    pub fn check_capacity(&self, size: u64) -> Result<()> {
        if !(1..=self.size_upper_bound).contains(&size) {
            return Err(BackupError::Limit);
        }
        if let Some(limit) = self.job.capacity_bytes.as_deref() {
            let cap = decimal(limit)?;
            let total = self
                .files
                .ledger
                .entries
                .iter()
                .filter(|entry| entry.owned_by(&self.job))
                .try_fold(size, |total, entry| {
                    total
                        .checked_add(decimal(&entry.size_bytes)?)
                        .ok_or(BackupError::Limit)
                })?;
            if total > cap {
                return Err(BackupError::Space);
            }
        }
        Ok(())
    }

    /// Persists the already-resolved output identity and validated private
    /// archive checksums before any bytes are written to the external file.
    /// If the worker stops, future runs must inspect this exact output.
    pub fn prepare_output(&mut self, planned: PlannedOutput<'_>) -> Result<()> {
        if self.files.publication.is_some() {
            return Err(BackupError::Unknown);
        }
        self.check_capacity(planned.size_bytes)?;
        let target: Target = parse(planned.resolved_file_json.as_bytes(), 64 * 1024)?;
        let receipt = Publication {
            document_type: "backup_publication".into(),
            format_version: 1,
            context_id: self.files.jobs.context_id.clone(),
            published_at: None,
            directory: self.job.target.clone(),
            output: OutputCommit {
                backup_id: planned.backup_id.into(),
                task_id: self.job.task_id.clone(),
                dataset_id: self.job.dataset_id.clone(),
                target,
                provider_identity: planned.provider_identity.into(),
                size_bytes: planned.size_bytes.to_string(),
                archive_sha256: planned.archive_sha256.into(),
                manifest_sha256: planned.manifest_sha256.into(),
                completeness: Completeness::Complete,
                phase: PublicationPhase::Writing,
            },
        };
        if !receipt.valid(&self.files.jobs.context_id)
            || planned.size_bytes > self.size_upper_bound
            || self
                .files
                .ledger
                .entries
                .iter()
                .any(|entry| entry.backup_id == planned.backup_id)
        {
            return Err(BackupError::Ownership);
        }
        persist(&self.files.publication_path, &receipt)?;
        self.files.publication = Some(receipt);
        Ok(())
    }

    /// Verifies the exact published bytes after close and records one complete
    /// success. The caller supplies the new backup ID, resolved target and
    /// reopened file handle owned by this operation. No file is removed.
    /// Returns only older entries that an authorized worker can reverify for
    /// retention. Keep the referenced successful output before deleting any.
    pub fn record_verified(
        mut self,
        output: PublishedOutput<'_>,
        completed: DateTime<Utc>,
        cancel: &AtomicBool,
    ) -> Result<String> {
        let target: Target = parse(output.resolved_file_json.as_bytes(), 64 * 1024)?;
        let receipt = self
            .files
            .publication
            .as_mut()
            .ok_or(BackupError::Unknown)?;
        if target != receipt.output.target
            || output.backup_id != receipt.output.backup_id
            || output.provider_identity != receipt.output.provider_identity
        {
            return Err(BackupError::Ownership);
        }
        if (self.job.encryption == Encryption::AgePassphrase) != output.passphrase.is_some() {
            return Err(BackupError::Secret);
        }
        let mut counted = Counted {
            source: output.reader,
            hash: Sha256::new(),
            bytes: 0,
            max: self.size_upper_bound,
            header: [0; AGE_HEADER.len()],
        };
        let archive =
            validate_backup(&mut counted, output.staging_root, output.passphrase, cancel)?;
        if archive.manifest().dataset_id != self.job.dataset_id
            || archive.manifest().backup_id != output.backup_id
            || archive.manifest().completeness != Completeness::Complete
        {
            return Err(BackupError::Ownership);
        }
        if (counted.header == *AGE_HEADER) != (self.job.encryption == Encryption::AgePassphrase) {
            return Err(BackupError::Secret);
        }
        if counted.read(&mut [0])? != 0 {
            return Err(BackupError::Corrupt);
        }
        let (context, active, root) = self.schedule.active()?;
        if context != self.files.jobs.context_id
            || active != self.job.dataset_id
            || root != self.files.root
        {
            return Err(BackupError::Ownership);
        }
        let observed_hash = format!("{:x}", counted.hash.finalize());
        if observed_hash != receipt.output.archive_sha256
            || counted.bytes != decimal(&receipt.output.size_bytes)?
            || archive.manifest_sha256() != receipt.output.manifest_sha256
        {
            return Err(BackupError::Corrupt);
        }
        let completed_at = receipt
            .published_at
            .get_or_insert_with(|| iso(completed))
            .clone();
        receipt.output.phase = PublicationPhase::Published;
        persist(&self.files.publication_path, receipt)?;
        let entry = Entry {
            task_id: self.job.task_id.clone(),
            dataset_id: self.job.dataset_id.clone(),
            backup_id: output.backup_id.into(),
            scope: self.job.scope.clone(),
            target,
            archive_sha256: observed_hash,
            manifest_sha256: archive.manifest_sha256().into(),
            size_bytes: counted.bytes.to_string(),
            completed_at,
            completeness: Completeness::Complete,
        };
        if let Some(previous) = self
            .files
            .ledger
            .entries
            .iter()
            .find(|old| old.backup_id == entry.backup_id)
        {
            if previous != &entry {
                return Err(BackupError::Ownership);
            }
        } else {
            self.files.ledger.entries.push(entry.clone());
            self.files.write_ledger()?;
        }
        let job = self
            .files
            .jobs
            .jobs
            .iter_mut()
            .find(|job| job.task_id == self.job.task_id)
            .ok_or(BackupError::Unknown)?;
        let verified_at = DateTime::parse_from_rfc3339(&entry.completed_at)
            .map_err(|_| BackupError::Format)?
            .with_timezone(&Utc);
        job.last_success_at = Some(entry.completed_at);
        job.schedule_after(verified_at)?;
        self.files.write_jobs()?;
        let receipt = self
            .files
            .publication
            .as_mut()
            .ok_or(BackupError::Unknown)?;
        receipt.output.phase = PublicationPhase::LedgerRecorded;
        persist(&self.files.publication_path, receipt)?;
        std::fs::remove_file(&self.files.publication_path).map_err(|_| BackupError::Unknown)?;
        #[cfg(unix)]
        File::open(self.schedule.defaults.bootstrap())?.sync_all()?;
        let candidates = retention(&self.job, &self.files.ledger.entries, output.backup_id)?;
        serde_json::to_string(&candidates).map_err(|_| BackupError::Format)
    }
}

/// Descriptor of the new output reserved by the already-authorized adapter.
/// Hashes and length come from the fully verified private archive.
pub struct PlannedOutput<'a> {
    /// Backup UUID from the private archive.
    pub backup_id: &'a str,
    /// Resolved authorized child, distinct from the job's directory.
    pub resolved_file_json: &'a str,
    /// Stable private provider/file identity, checked again on reopen.
    pub provider_identity: &'a str,
    /// Exact bytes in the published format, including any age envelope.
    pub size_bytes: u64,
    /// SHA-256 of those exact bytes.
    pub archive_sha256: &'a str,
    /// SHA-256 of the validated manifest entry.
    pub manifest_sha256: &'a str,
}

/// Evidence from the native adapter that owns the authorization and output.
pub struct PublishedOutput<'a> {
    /// The operation's backup UUID returned by the archive writer.
    pub backup_id: &'a str,
    /// Platform-resolved file descriptor, not the directory descriptor.
    pub resolved_file_json: &'a str,
    /// Provider/file identity independently checked when reopening the file.
    pub provider_identity: &'a str,
    /// The new file reopened under the same verified provider/directory grant.
    pub reader: &'a mut dyn Read,
    /// Private scratch space selected by the platform.
    pub staging_root: &'a Path,
    /// Secret resolved from the task's native credential service.
    pub passphrase: Option<&'a str>,
}

fn retention<'a>(job: &Job, entries: &'a [Entry], preserve: &str) -> Result<Vec<&'a Entry>> {
    let mut owned = entries
        .iter()
        .filter(|entry| entry.owned_by(job) && entry.completeness == Completeness::Complete)
        .collect::<Vec<_>>();
    if !owned
        .iter()
        .any(|entry| entry.backup_id == preserve && entry.target.belongs_to(&job.target))
    {
        return Err(BackupError::Ownership);
    }
    let mut total = owned.iter().try_fold(0u64, |total, entry| {
        total
            .checked_add(decimal(&entry.size_bytes)?)
            .ok_or(BackupError::Limit)
    })?;
    let mut count = owned.len();
    let capacity = job
        .capacity_bytes
        .as_deref()
        .map(decimal)
        .transpose()?
        .unwrap_or(u64::MAX);
    owned.sort_unstable_by(|a, b| {
        (&a.completed_at, &a.backup_id).cmp(&(&b.completed_at, &b.backup_id))
    });
    let mut candidates = Vec::new();
    for entry in owned {
        if count <= job.retain_successful as usize && total <= capacity {
            break;
        }
        if entry.backup_id != preserve && entry.target.belongs_to(&job.target) {
            total -= decimal(&entry.size_bytes)?;
            count -= 1;
            candidates.push(entry);
        }
    }
    Ok(candidates)
}

fn require_authority(job: &Job, target: &str, secret: Option<&str>) -> Result<()> {
    let approved: Target = parse(target.as_bytes(), 64 * 1024)?;
    if !job.valid()
        || !approved.valid()
        || approved != job.target
        || matches!(&approved, Target::Saf { uri, .. } if !matches!(saf_tree(uri), Some((_, _, false))))
    {
        return Err(BackupError::Permission);
    }
    if job.secret_ref.as_deref() != secret {
        return Err(BackupError::Secret);
    }
    Ok(())
}

fn validate_documents(jobs: &Jobs, ledger: &Ledger, context: &str) -> Result<()> {
    if jobs.document_type != "backup_jobs"
        || jobs.format_version != 1
        || ledger.document_type != "backup_ledger"
        || ledger.format_version != 1
        || jobs.context_id != context
        || ledger.context_id != context
        || !uuid(context)
        || jobs.jobs.len() > MAX_JOBS
        || ledger.entries.len() > MAX_ENTRIES
    {
        return Err(BackupError::Format);
    }
    decimal(&jobs.revision)?;
    decimal(&ledger.revision)?;
    let mut task_ids = HashSet::new();
    let mut backup_ids = HashSet::new();
    if jobs
        .jobs
        .iter()
        .any(|job| !job.valid() || !task_ids.insert(&job.task_id))
        || ledger
            .entries
            .iter()
            .any(|entry| !entry.valid() || !backup_ids.insert(&entry.backup_id))
    {
        return Err(BackupError::Format);
    }
    Ok(())
}

fn reconcile_successes(jobs: &mut Jobs, ledger: &Ledger) -> Result<()> {
    // Ledger publication is the success point. Recover task display and due
    // time if the process died before the separate job state was updated.
    for job in &mut jobs.jobs {
        if let Some(entry) = ledger
            .entries
            .iter()
            .rev()
            .find(|entry| entry.owned_by(job) && entry.completeness == Completeness::Complete)
            && job.last_success_at.as_deref() != Some(entry.completed_at.as_str())
        {
            job.last_success_at = Some(entry.completed_at.clone());
            let completed = DateTime::parse_from_rfc3339(&entry.completed_at)
                .map_err(|_| BackupError::Format)?
                .with_timezone(&Utc);
            job.schedule_after(completed)?;
        }
    }
    Ok(())
}

/// Native directory identity for persisting an independently approved picker
/// target. The worker must also hold/open the same directory when publishing.
#[cfg(unix)]
pub fn native_directory_identity(path: &Path) -> Result<String> {
    use rustix::fs::{Mode, OFlags, open};
    use std::os::unix::fs::MetadataExt;
    let handle: File = open(
        path,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io::Error::from)?
    .into();
    let meta = handle.metadata()?;
    Ok(format!("unix:{}:{}", meta.dev(), meta.ino()))
}

/// Native directory identity for persisting an independently approved picker
/// target. Windows volume serial and file index distinguish replaced paths.
#[cfg(windows)]
pub fn native_directory_identity(path: &Path) -> Result<String> {
    use std::{
        mem::MaybeUninit,
        os::windows::{fs::OpenOptionsExt, io::AsRawHandle},
    };
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        FILE_SHARE_READ, FILE_SHARE_WRITE, GetFileInformationByHandle,
    };
    let file = OpenOptions::new()
        .read(true)
        .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let meta = file.metadata()?;
    if !meta.is_dir() || crate::storage_paths::linked(&meta) {
        return Err(BackupError::Path);
    }
    let mut info = MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // The handle is live and the structure is initialized on a nonzero return.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) } == 0 {
        return Err(io::Error::last_os_error().into());
    }
    let info = unsafe { info.assume_init() };
    Ok(format!(
        "windows:{:08x}:{:08x}{:08x}",
        info.dwVolumeSerialNumber, info.nFileIndexHigh, info.nFileIndexLow,
    ))
}

fn valid_provider(value: &str) -> bool {
    !value.is_empty() && value.len() <= 4096 && !value.chars().any(char::is_control)
}

fn uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|uuid| {
        uuid.get_version_num() == 4
            && uuid.get_variant() == Variant::RFC4122
            && uuid.to_string() == value
    })
}

fn hash(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || matches!(b, b'a'..=b'f'))
}

fn bump(revision: &mut String) -> Result<()> {
    *revision = decimal(revision)?
        .checked_add(1)
        .ok_or(BackupError::Limit)?
        .to_string();
    Ok(())
}

fn iso(time: DateTime<Utc>) -> String {
    time.to_rfc3339_opts(SecondsFormat::Millis, true)
}

fn load<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    if !file_exists(path)? {
        return Ok(None);
    }
    let mut bytes = Vec::new();
    File::open(path)?
        .take((MAX_JSON + 1) as u64)
        .read_to_end(&mut bytes)?;
    parse(&bytes, MAX_JSON).map(Some)
}

fn bounded_list<'de, D, T, const N: usize>(deserializer: D) -> std::result::Result<Vec<T>, D::Error>
where
    D: serde::Deserializer<'de>,
    T: Deserialize<'de>,
{
    struct Bounded<T, const N: usize>(std::marker::PhantomData<T>);
    impl<'de, T: Deserialize<'de>, const N: usize> de::Visitor<'de> for Bounded<T, N> {
        type Value = Vec<T>;
        fn expecting(&self, out: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(out, "a list of up to {N} entries")
        }
        fn visit_seq<A: de::SeqAccess<'de>>(
            self,
            mut entries: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut result = Vec::new();
            while result.len() < N {
                match entries.next_element()? {
                    Some(value) => result.push(value),
                    None => return Ok(result),
                }
            }
            if entries.next_element::<de::IgnoredAny>()?.is_some() {
                return Err(de::Error::custom("backup schedule list exceeds limit"));
            }
            Ok(result)
        }
    }
    deserializer.deserialize_seq(Bounded::<T, N>(std::marker::PhantomData))
}

fn parse<T: DeserializeOwned>(input: &[u8], max: usize) -> Result<T> {
    if input.len() > max {
        return Err(BackupError::Limit);
    }
    let mut depth = 0usize;
    let mut string = false;
    let mut escaped = false;
    for &byte in input {
        if string {
            if escaped {
                escaped = false;
            } else if byte == b'\\' {
                escaped = true;
            } else if byte == b'"' {
                string = false;
            }
        } else {
            match byte {
                b'"' => string = true,
                b'{' | b'[' => {
                    depth += 1;
                    if depth > 32 {
                        return Err(BackupError::Limit);
                    }
                }
                b'}' | b']' => depth = depth.checked_sub(1).ok_or(BackupError::Format)?,
                _ => {}
            }
        }
    }
    serde_json::from_slice(input).map_err(|_| BackupError::Format)
}

fn persist(path: &Path, value: &impl Serialize) -> Result<()> {
    let bytes = serde_json::to_vec_pretty(value).map_err(|_| BackupError::Format)?;
    if bytes.len() >= MAX_JSON {
        return Err(BackupError::Limit);
    }
    write_json(path, value)?;
    Ok(())
}

const AGE_HEADER: &[u8; 22] = b"age-encryption.org/v1\n";

struct Counted<'a> {
    source: &'a mut dyn Read,
    hash: Sha256,
    bytes: u64,
    max: u64,
    header: [u8; AGE_HEADER.len()],
}

impl Read for Counted<'_> {
    fn read(&mut self, bytes: &mut [u8]) -> io::Result<usize> {
        let read = self.source.read(bytes)?;
        if self.bytes < self.header.len() as u64 {
            let start = self.bytes as usize;
            let len = read.min(self.header.len() - start);
            self.header[start..start + len].copy_from_slice(&bytes[..len]);
        }
        self.bytes += read as u64;
        if self.bytes > self.max {
            return Err(io::ErrorKind::FileTooLarge.into());
        }
        self.hash.update(&bytes[..read]);
        Ok(read)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{APPLICATION_ID, CredentialStore, MemoApp, storage_paths::fixture_paths};

    struct NoSecrets;
    impl CredentialStore for NoSecrets {
        fn load(&self, _: String) -> Option<String> {
            None
        }
        fn save(&self, _: String, _: String) -> bool {
            false
        }
        fn remove(&self, _: String) {}
    }

    fn hour(hour: u32) -> DateTime<Utc> {
        use chrono::TimeZone;
        Utc.with_ymd_and_hms(2026, 1, 1, hour, 0, 0).unwrap()
    }

    fn schedule() -> (tempfile::TempDir, Schedule) {
        let tmp = tempfile::tempdir().unwrap();
        let roots = fixture_paths(tmp.path());
        let app = MemoApp::open_native(
            roots.clone(),
            APPLICATION_ID.into(),
            Box::new(NoSecrets),
            false,
        )
        .unwrap();
        drop(app);
        let schedule = Schedule::open(&roots, APPLICATION_ID).unwrap();
        (tmp, schedule)
    }

    fn job(dataset: String, root: &Path) -> Job {
        Job {
            task_id: Uuid::new_v4().to_string(),
            dataset_id: dataset.clone(),
            enabled: true,
            target: Target::Native {
                path: root.to_str().unwrap().into(),
            },
            scope: Scope {
                kind: "dataset_all".into(),
                dataset_id: dataset,
            },
            interval_hours: 2,
            retain_successful: 1,
            capacity_bytes: Some("200".into()),
            encryption: Encryption::None,
            secret_ref: None,
            last_success_at: None,
            next_due_at: None,
        }
    }

    fn entry(job: &Job, path: &Path, completed_at: DateTime<Utc>) -> Entry {
        Entry {
            task_id: job.task_id.clone(),
            dataset_id: job.dataset_id.clone(),
            backup_id: Uuid::new_v4().to_string(),
            scope: job.scope.clone(),
            target: Target::Native {
                path: path.to_str().unwrap().into(),
            },
            archive_sha256: "a".repeat(64),
            manifest_sha256: "b".repeat(64),
            size_bytes: "100".into(),
            completed_at: iso(completed_at),
            completeness: Completeness::Complete,
        }
    }

    fn json(value: &impl Serialize) -> String {
        serde_json::to_string(value).unwrap()
    }

    #[test]
    fn schedule_respects_picker_scope_due_time_and_exclusive_operation() {
        let (tmp, schedule) = schedule();
        let (_, dataset, _) = schedule.active().unwrap();
        let job = job(dataset, tmp.path());
        let approved = json(&job.target);
        let forbidden = json(&Target::Native {
            path: tmp.path().join("other").to_str().unwrap().into(),
        });
        assert_eq!(
            schedule.save_job(&json(&job), &forbidden, None, hour(0)),
            Err(BackupError::Permission),
        );
        schedule
            .save_job(&json(&job), &approved, None, hour(0))
            .unwrap();
        assert_eq!(schedule.due(hour(1)).unwrap(), "[]");
        assert!(schedule.due(hour(2)).unwrap().contains(&job.task_id));
        assert_eq!(
            schedule
                .begin(&job.task_id, &approved, None, 201, hour(2))
                .err(),
            Some(BackupError::Space),
        );
        let run = schedule
            .begin(&job.task_id, &approved, None, 100, hour(2))
            .unwrap();
        assert_eq!(schedule.delete_job(&job.task_id), Err(BackupError::Busy));
        drop(run);
        schedule.delete_job(&job.task_id).unwrap();
        assert_eq!(schedule.due(hour(2)).unwrap(), "[]");
    }

    #[test]
    fn rotation_keeps_current_success_and_never_claims_a_foreign_output() {
        let (tmp, schedule) = schedule();
        let (_, dataset, _) = schedule.active().unwrap();
        let policy = job(dataset, tmp.path());
        let foreign = job(Uuid::new_v4().to_string(), tmp.path());
        let another_task = job(policy.dataset_id.clone(), tmp.path());
        let old = entry(&policy, &tmp.path().join("old.zip"), hour(1));
        let new = entry(&policy, &tmp.path().join("new.zip"), hour(2));
        let other_root = entry(
            &policy,
            &tmp.path().join("old-root").join("old.zip"),
            hour(0),
        );
        let rows = [
            entry(&foreign, &tmp.path().join("foreign.zip"), hour(0)),
            entry(&another_task, &tmp.path().join("other-task.zip"), hour(0)),
            other_root,
            old.clone(),
            new.clone(),
        ];
        assert_eq!(
            retention(&policy, &rows, &new.backup_id).unwrap(),
            vec![&old]
        );
        assert!(
            retention(&policy, std::slice::from_ref(&new), &new.backup_id)
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn a_missing_ledger_does_not_reset_an_existing_task() {
        let (tmp, schedule) = schedule();
        let (_, dataset, root) = schedule.active().unwrap();
        let job = job(dataset, tmp.path());
        schedule
            .save_job(&json(&job), &json(&job.target), None, hour(0))
            .unwrap();
        std::fs::remove_file(root.join(LEDGER)).unwrap();
        assert_eq!(schedule.due(hour(3)), Err(BackupError::Unknown));
        assert!(!root.join(LEDGER).exists());
    }

    #[test]
    fn successful_ledger_is_authoritative_if_job_file_write_was_interrupted() {
        let (tmp, schedule) = schedule();
        let (_, dataset, _) = schedule.active().unwrap();
        let job = job(dataset, tmp.path());
        schedule
            .save_job(&json(&job), &json(&job.target), None, hour(0))
            .unwrap();
        {
            let mut files = schedule.files().unwrap();
            files
                .ledger
                .entries
                .push(entry(&job, &tmp.path().join("new.zip"), hour(2)));
            files.write_ledger().unwrap();
        }
        assert_eq!(schedule.due(hour(3)).unwrap(), "[]");
        assert!(schedule.due(hour(4)).unwrap().contains(&job.task_id));
    }

    #[test]
    fn strict_json_rejects_unknown_duplicate_missing_fields_and_deep_values() {
        let target = |text: &str| parse::<Target>(text.as_bytes(), 64 * 1024);
        assert_eq!(
            target(r#"{"kind":"saf","uri":"content://a/tree/a"}"#),
            Err(BackupError::Format)
        );
        assert_eq!(
            target(
                r#"{"kind":"saf","uri":"content://a/tree/a","display_name":"a","uri":"content://b/tree/b"}"#
            ),
            Err(BackupError::Format),
        );
        assert_eq!(
            target(r#"{"kind":"native","path":"/tmp/backup","token":"secret"}"#),
            Err(BackupError::Format),
        );
        let deep = "[".repeat(33) + &"]".repeat(33);
        assert_eq!(target(&deep), Err(BackupError::Limit));
    }

    #[test]
    fn only_the_complete_reopened_archive_records_success() {
        use crate::backup::BackupOptions;

        let (tmp, schedule) = schedule();
        let app = MemoApp::open_native(
            schedule.defaults.clone(),
            APPLICATION_ID.into(),
            Box::new(NoSecrets),
            false,
        )
        .unwrap();
        let (_, dataset, root) = schedule.active().unwrap();
        let mut job = job(dataset, tmp.path());
        job.capacity_bytes = Some((8 * 1024 * 1024).to_string());
        let approved = json(&job.target);
        schedule
            .save_job(&json(&job), &approved, None, hour(0))
            .unwrap();

        let staging = tmp.path().join("work");
        crate::private_directory(&staging).unwrap();
        let file = tmp.path().join("backup.djhx-backup.zip");
        let cancel = AtomicBool::default();
        let manifest = app
            .create_backup(&staging, &file, BackupOptions::default(), &cancel)
            .unwrap();
        let resolved = json(&Target::Native {
            path: file.to_str().unwrap().into(),
        });
        let archive_sha256 = format!("{:x}", Sha256::digest(std::fs::read(&file).unwrap()));
        let verified =
            validate_backup(File::open(&file).unwrap(), &staging, None, &cancel).unwrap();
        let mut run = schedule
            .begin(&job.task_id, &approved, None, 4 * 1024 * 1024, hour(2))
            .unwrap();
        run.prepare_output(PlannedOutput {
            backup_id: &manifest.backup_id,
            resolved_file_json: &resolved,
            provider_identity: "native-fixture",
            size_bytes: file.metadata().unwrap().len(),
            archive_sha256: &archive_sha256,
            manifest_sha256: verified.manifest_sha256(),
        })
        .unwrap();
        let mut invalid = io::Cursor::new(b"not a backup");
        assert!(
            run.record_verified(
                PublishedOutput {
                    backup_id: &manifest.backup_id,
                    resolved_file_json: &resolved,
                    provider_identity: "native-fixture",
                    reader: &mut invalid,
                    staging_root: &staging,
                    passphrase: None,
                },
                hour(2),
                &cancel
            )
            .is_err()
        );
        assert!(
            load::<Ledger>(&root.join(LEDGER))
                .unwrap()
                .unwrap()
                .entries
                .is_empty()
        );

        assert_eq!(
            schedule
                .begin(&job.task_id, &approved, None, 4 * 1024 * 1024, hour(3))
                .err(),
            Some(BackupError::Unknown),
        );
        let fresh = Schedule::open(&schedule.defaults, APPLICATION_ID).unwrap();
        assert!(
            fresh
                .pending_output()
                .unwrap()
                .unwrap()
                .contains(&manifest.backup_id)
        );
        let mut opened = File::open(&file).unwrap();
        let candidates = fresh
            .resume(&job.task_id, &approved, None)
            .unwrap()
            .record_verified(
                PublishedOutput {
                    backup_id: &manifest.backup_id,
                    resolved_file_json: &resolved,
                    provider_identity: "native-fixture",
                    reader: &mut opened,
                    staging_root: &staging,
                    passphrase: None,
                },
                hour(2),
                &cancel,
            )
            .unwrap();
        assert_eq!(candidates, "[]");
        assert_eq!(fresh.pending_output().unwrap(), None);
        let entries = load::<Ledger>(&root.join(LEDGER)).unwrap().unwrap().entries;
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].backup_id, manifest.backup_id);
        assert_eq!(
            entries[0].archive_sha256,
            format!("{:x}", Sha256::digest(std::fs::read(file).unwrap()))
        );
        assert_eq!(schedule.due(hour(3)).unwrap(), "[]");
    }

    #[test]
    fn directory_identity_changes_if_the_user_path_is_replaced() {
        let tmp = tempfile::tempdir().unwrap();
        let selected = tmp.path().join("chosen");
        std::fs::create_dir(&selected).unwrap();
        let original = native_directory_identity(&selected).unwrap();
        std::fs::rename(&selected, tmp.path().join("previous")).unwrap();
        std::fs::create_dir(&selected).unwrap();
        assert_ne!(native_directory_identity(&selected).unwrap(), original);
    }

    #[test]
    fn same_provider_is_not_enough_to_claim_another_tree() {
        let saf = |path: &str| Target::Saf {
            display_name: "fixture".into(),
            uri: format!("content://com.example.provider/{path}"),
        };
        let target = saf("tree/my%3Abackups");
        assert!(target.valid());
        assert!(saf("tree/my%3Abackups/document/file-1").belongs_to(&target));
        assert!(!saf("tree/foreign/document/file-1").belongs_to(&target));
        assert!(!saf("document/file-1").belongs_to(&target));
    }
}
