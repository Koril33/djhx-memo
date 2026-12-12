//! Native, bounded and self-contained backups of a single dataset.
//!
//! Staging and output paths are selected by a trusted platform adapter. These
//! functions are intentionally outside the general-purpose JSON bridge.

mod encryption;
mod snapshot;
mod sqlite;
mod wire;

use std::fs::{self, File};
use std::io::{self, Read, Seek, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::dataset::nullable;

const MIB: u64 = 1024 * 1024;
const ZIP_MAX: u64 = 64 * 1024 * MIB;
const AGE_MAX: u64 = ZIP_MAX + 17 * MIB;
const METADATA_MAX: u64 = 32 * MIB;
const MAX_FILES: usize = 100_000;
const DB_MAX: u64 = 8 * 1024 * MIB;
const SPACE_RESERVE: u64 = 64 * MIB;
const BUFFER: usize = 64 * 1024;

/// A redacted native error. It never carries a path, payload, SQL, or secret.
#[derive(Clone, Copy, Debug, PartialEq, Eq, uniffi::Error)]
pub enum BackupError {
    /// Archive or manifest fields do not satisfy the v1 format.
    Format,
    /// An archive has an unknown format version.
    Version,
    /// A file, archive or metadata exceeded a resource limit.
    Limit,
    /// The age stanza exceeds the permitted work factor or header budget.
    KdfLimit,
    /// The path cannot be used as trusted private storage.
    Path,
    /// The archive's identity or mapping is inconsistent.
    Ownership,
    /// Access was denied by the platform.
    Permission,
    /// The destination is unavailable or a file operation could not finish.
    Target,
    /// Reserved staging/target space is unavailable.
    Space,
    /// An existing file was preserved instead of being overwritten.
    Exists,
    /// Another job is holding the storage barrier.
    Busy,
    /// The task stopped before publishing any result.
    Canceled,
    /// The operation may have published a result and requires inspection.
    Unknown,
    /// Attachment bytes could not be included in a complete backup.
    Incomplete,
    /// The ZIP or a payload checksum is invalid.
    Corrupt,
    /// Database schema or migration definitions are unsupported.
    Schema,
    /// An encrypted input requires a native password.
    Secret,
    /// The password or encrypted input could not be authenticated.
    Auth,
    /// A bounded operation returned after its soft deadline.
    Timeout,
}

impl BackupError {
    /// Stable error code for a native storage response.
    pub fn code(self) -> &'static str {
        match self {
            Self::Format => "STORAGE_FORMAT_INVALID",
            Self::Version => "STORAGE_VERSION_UNSUPPORTED",
            Self::Limit => "STORAGE_LIMIT_EXCEEDED",
            Self::KdfLimit => "STORAGE_KDF_LIMIT",
            Self::Path => "STORAGE_PATH_UNSAFE",
            Self::Ownership => "STORAGE_OWNERSHIP_MISMATCH",
            Self::Permission => "STORAGE_PERMISSION_DENIED",
            Self::Target => "STORAGE_TARGET_UNAVAILABLE",
            Self::Space => "STORAGE_NO_SPACE",
            Self::Exists => "STORAGE_TARGET_EXISTS",
            Self::Busy => "STORAGE_BUSY",
            Self::Canceled => "STORAGE_CANCELED",
            Self::Unknown => "STORAGE_RESULT_UNKNOWN",
            Self::Incomplete => "STORAGE_INCOMPLETE",
            Self::Corrupt => "STORAGE_CORRUPT_ARCHIVE",
            Self::Schema => "STORAGE_SCHEMA_UNSUPPORTED",
            Self::Secret => "STORAGE_SECRET_REQUIRED",
            Self::Auth => "STORAGE_AUTH_FAILED",
            Self::Timeout => "STORAGE_TIMEOUT",
        }
    }
}

impl std::fmt::Display for BackupError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.code())
    }
}

impl std::error::Error for BackupError {}

impl From<io::Error> for BackupError {
    fn from(error: io::Error) -> Self {
        match error.kind() {
            io::ErrorKind::PermissionDenied => Self::Permission,
            io::ErrorKind::StorageFull => Self::Space,
            io::ErrorKind::AlreadyExists => Self::Exists,
            io::ErrorKind::FileTooLarge => Self::Limit,
            _ => Self::Target,
        }
    }
}

impl From<rusqlite::Error> for BackupError {
    fn from(error: rusqlite::Error) -> Self {
        if let rusqlite::Error::SqliteFailure(code, _) = &error {
            return match code.code {
                rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked => {
                    Self::Busy
                }
                rusqlite::ErrorCode::DiskFull => Self::Space,
                rusqlite::ErrorCode::TooBig | rusqlite::ErrorCode::OutOfMemory => Self::Limit,
                _ => Self::Schema,
            };
        }
        Self::Schema
    }
}

type Result<T> = std::result::Result<T, BackupError>;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Scope {
    kind: String,
    dataset_id: String,
}

/// One database in the archive, bound to the bundled migration checksums.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SchemaEntry {
    /// Archived space identity.
    pub profile_id: String,
    /// SQLite user_version.
    pub schema_version: i32,
    /// SHA-256 of ordered versions and migration checksums.
    pub migrations_sha256: String,
}

/// The permitted role of an ordinary archive entry.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileRole {
    /// Dataset ownership and lineage.
    Storage,
    /// Space registry.
    Profiles,
    /// A verified independent space snapshot.
    Database,
    /// An exact registered attachment generation.
    Attachment,
    /// Portable user preferences.
    Preferences,
    /// Original database evidence retained by a restore.
    EvidenceDatabase,
}

impl FileRole {
    fn max(self) -> u64 {
        match self {
            Self::Storage | Self::Profiles => 4 * MIB,
            Self::Database | Self::EvidenceDatabase => DB_MAX,
            Self::Attachment => 3 * MIB,
            Self::Preferences => 64 * 1024,
        }
    }
}

/// One payload claim. The verified snapshot matches the length, CRC and hash.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArchiveFile {
    /// Strict display-independent archive path.
    pub path: String,
    /// Role determining the only permitted path and file size.
    pub role: FileRole,
    /// Space associated with a database or attachment.
    #[serde(deserialize_with = "nullable")]
    pub profile_id: Option<String>,
    /// File generation associated with the attachment object.
    #[serde(deserialize_with = "nullable")]
    pub object_generation: Option<String>,
    /// Canonical decimal byte count.
    pub size_bytes: String,
    /// Lowercase SHA-256 of the uncompressed bytes.
    pub sha256: String,
}

/// Whether every known attachment was present and valid when captured.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Completeness {
    /// No missing attachment was found.
    Complete,
    /// One or more attachments could not be captured.
    Incomplete,
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct MissingAttachment {
    profile_id: String,
    #[serde(deserialize_with = "nullable")]
    object_generation: Option<String>,
    digest: String,
    reason: MissingReason,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum MissingReason {
    Missing,
    Corrupt,
}

/// Strict v1 archive metadata. It excludes paths on the origin device.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BackupManifest {
    document_type: String,
    format_version: u32,
    /// Unique identity of this backup operation.
    pub backup_id: String,
    application_id: String,
    source_version: String,
    /// Dataset archived by this backup.
    pub dataset_id: String,
    created_at: String,
    scope: Scope,
    /// Whether every required attachment was captured.
    pub completeness: Completeness,
    storage_format_version: u32,
    profiles_format_version: u32,
    /// One entry for each archived space database.
    pub schemas: Vec<SchemaEntry>,
    /// Exactly one claim for every file other than the manifest itself.
    pub files: Vec<ArchiveFile>,
    missing_attachments: Vec<MissingAttachment>,
}

impl BackupManifest {
    /// Number of attachment omissions explicitly recorded in this archive.
    pub fn missing_count(&self) -> usize {
        self.missing_attachments.len()
    }
}

/// Native backup options. The secret is borrowed only for the operation.
#[derive(Default)]
pub struct BackupOptions<'a> {
    /// Portable preferences exported through the validated native store.
    pub preferences: Option<&'a crate::NativePreferences>,
    /// Explicit user opt-in to a snapshot with missing attachments.
    pub allow_incomplete: bool,
    /// Confirmed native password for age encryption.
    pub passphrase: Option<&'a str>,
}

/// An immutable, private snapshot of the exact input and its verified payload.
/// Native callers grant an expiring capability and retain this handle while in use.
pub struct VerifiedBackup {
    directory: tempfile::TempDir,
    zip_sha256: String,
    manifest_sha256: String,
    manifest: BackupManifest,
    profiles: Vec<ReportProfile>,
    bytes: u64,
}

#[derive(Serialize)]
struct ReportProfile {
    profile_id: String,
    kind: String,
    schema_version: i32,
}

impl VerifiedBackup {
    /// Verified source metadata.
    pub fn manifest(&self) -> &BackupManifest {
        &self.manifest
    }

    /// App-private root for reading verified payload files during restore.
    pub fn payload(&self) -> PathBuf {
        self.directory.path().join("payload")
    }

    /// App-private exact ZIP retained for restore capability binding.
    pub fn zip_path(&self) -> PathBuf {
        self.directory.path().join("archive.zip")
    }

    /// SHA-256 of the exact verified plaintext ZIP.
    pub fn zip_sha256(&self) -> &str {
        &self.zip_sha256
    }

    /// SHA-256 of the verified manifest entry.
    pub fn manifest_sha256(&self) -> &str {
        &self.manifest_sha256
    }

    pub(crate) fn open_space(&self, profile_id: &str) -> Result<rusqlite::Connection> {
        let existing = self
            .manifest
            .files
            .iter()
            .find(|item| {
                item.role == FileRole::Database && item.profile_id.as_deref() == Some(profile_id)
            })
            .ok_or(BackupError::Ownership)?;
        sqlite::open_readonly(&self.payload().join(&existing.path))
    }

    /// A bounded report for trusted settings with no note bodies or local paths.
    pub fn report(&self) -> serde_json::Value {
        use serde_json::json;
        let manifest = &self.manifest;
        let missing = &manifest.missing_attachments;
        let displayed = missing.len().min(10_000);
        json!({
            "document_type": "validation_report",
            "format_version": 1,
            "backup_id": manifest.backup_id,
            "dataset_id": manifest.dataset_id,
            "completeness": manifest.completeness,
            "profiles": self.profiles,
            "file_count": manifest.files.len().to_string(),
            "total_bytes": self.bytes.to_string(),
            "missing_count": missing.len().to_string(),
            "missing_attachments": &missing[..displayed],
            "truncated": displayed < missing.len(),
        })
    }
}

fn check_cancel(canceled: &AtomicBool) -> Result<()> {
    if canceled.load(Ordering::Acquire) {
        Err(BackupError::Canceled)
    } else {
        Ok(())
    }
}

fn uuid(s: &str) -> bool {
    Uuid::parse_str(s).is_ok_and(|id| !id.is_nil() && id.to_string() == s)
}

fn hash(s: &str) -> bool {
    s.len() == 64
        && s.bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn count(s: &str) -> Result<u64> {
    s.parse::<u64>()
        .ok()
        .filter(|n| n.to_string() == s)
        .ok_or(BackupError::Format)
}

pub(crate) fn stream(
    mut input: impl Read,
    mut output: impl Write,
    limit: u64,
    canceled: &AtomicBool,
    on_read_error: impl Fn(io::Error) -> BackupError,
) -> Result<(u64, String)> {
    let mut size = 0;
    let mut hash = Sha256::new();
    let mut buffer = vec![0; BUFFER];
    loop {
        check_cancel(canceled)?;
        let n = match input.read(&mut buffer) {
            Err(error) if error.kind() == io::ErrorKind::Interrupted => continue,
            result => result.map_err(&on_read_error)?,
        };
        if n == 0 {
            break;
        }
        size += n as u64;
        if size > limit {
            return Err(BackupError::Limit);
        }
        hash.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
    }
    Ok((size, format!("{:x}", hash.finalize())))
}

fn copy_private(
    mut input: impl Read,
    path: &Path,
    limit: u64,
    canceled: &AtomicBool,
) -> Result<(u64, String)> {
    let mut file = File::create_new(path)?;
    stream(&mut input, &mut file, limit, canceled, BackupError::from)
}

pub(crate) fn private_staging(parent: &Path) -> Result<tempfile::TempDir> {
    crate::storage_paths::check_private_directory(parent).map_err(|_| BackupError::Path)?;
    Ok(tempfile::Builder::new()
        .prefix("backup-")
        .tempdir_in(parent)?)
}

#[cfg(unix)]
fn available(path: &Path) -> Result<u64> {
    let stats = rustix::fs::statvfs(path).map_err(io::Error::from)?;
    Ok(stats.f_bavail.saturating_mul(stats.f_frsize))
}

#[cfg(windows)]
fn available(path: &Path) -> Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut free = 0;
    // The owned UTF-16 buffer is terminated; the API does not retain it.
    if unsafe {
        GetDiskFreeSpaceExW(
            wide.as_ptr(),
            &mut free,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    } == 0
    {
        return Err(io::Error::last_os_error().into());
    }
    Ok(free)
}

pub(crate) fn ensure_space(path: &Path, needed: u64) -> Result<()> {
    if available(path)? < needed.saturating_add(SPACE_RESERVE) {
        return Err(BackupError::Space);
    }
    Ok(())
}

/// Validates and pins a user-selected stream as a private ZIP and checked
/// payload. The caller keeps the verified handle until restoration completes.
pub fn validate_backup(
    input: impl Read,
    staging_root: &Path,
    passphrase: Option<&str>,
    canceled: &AtomicBool,
) -> Result<VerifiedBackup> {
    validate_inner(input, staging_root, passphrase, canceled)
}

fn validate_inner(
    mut input: impl Read,
    staging_root: &Path,
    passphrase: Option<&str>,
    canceled: &AtomicBool,
) -> Result<VerifiedBackup> {
    check_cancel(canceled)?;
    let dir = private_staging(staging_root)?;
    let zip_path = dir.path().join("archive.zip");
    let mut prefix = [0u8; 4];
    input
        .read_exact(&mut prefix)
        .map_err(|_| BackupError::Format)?;
    let chained = std::io::Cursor::new(prefix).chain(input);
    let parent_available = available(staging_root)?.saturating_sub(SPACE_RESERVE);
    let (size, zip_sha256) = match &prefix {
        b"age-" => encryption::decrypt(chained, &zip_path, passphrase, parent_available, canceled)?,
        b"PK\x03\x04" => copy_private(chained, &zip_path, ZIP_MAX.min(parent_available), canceled)?,
        _ => return Err(BackupError::Format),
    };
    check_cancel(canceled)?;
    let mut zip = File::open(&zip_path)?;
    let index = wire::preflight(&mut zip, size, canceled)?;
    let payload = dir.path().join("payload");
    fs::create_dir(&payload)?;
    ensure_space(staging_root, index.bytes)?;
    zip.rewind()?;
    let checked = wire::extract(zip, index, &payload, canceled)?;
    let profiles = snapshot::verify_payload(&payload, &checked.manifest, canceled)?;
    check_cancel(canceled)?;
    Ok(VerifiedBackup {
        directory: dir,
        zip_sha256,
        manifest_sha256: checked.manifest_sha256,
        manifest: checked.manifest,
        bytes: checked.bytes,
        profiles,
    })
}

#[cfg(test)]
mod tests;
