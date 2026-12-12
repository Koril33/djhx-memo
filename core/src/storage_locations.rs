//! Fixed-bootstrap directory transactions shared by native location and restore commands.

use crate::{
    MemoApp,
    dataset::Dataset,
    storage_paths::{
        Context, DatasetEntry, Location, Locations, StoragePaths, check_private_directory, decimal,
        file_exists, invalid, linked, overlap, read_json, valid_path, write_json,
    },
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use uuid::Uuid;

const JOURNAL: &str = "location-transaction.json";
const MAX_BYTES: u64 = 64 * 1024 * 1024 * 1024;
const MAX_FILES: usize = 100_000;
const SPACE_MARGIN: u64 = 64 * 1024 * 1024;

/// Trusted native intent selected through a folder picker.
#[derive(Clone, Copy, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum DirectoryChange {
    /// Duplicate the active dataset to a new root without changing its identity.
    MoveData,
    /// Switch to another location already registered in this bootstrap.
    OpenData,
    /// Initialize a separate local dataset.
    NewData,
    /// Copy portable preferences and switch their root.
    MoveConfig,
    /// Copy ordinary device state while retaining the fixed bootstrap.
    MoveState,
    /// Switch rebuildable cache without copying content.
    MoveCache,
}

impl DirectoryChange {
    fn role(self) -> &'static str {
        match self {
            Self::MoveData | Self::OpenData | Self::NewData => "data",
            Self::MoveConfig => "config",
            Self::MoveState => "state",
            Self::MoveCache => "cache",
        }
    }
}

/// A redacted outcome for trusted native settings.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChangeError {
    /// Roots alias an existing root, cannot be accessed safely or have unsupported semantics.
    Unsafe,
    /// The chosen data directory is not trusted by this bootstrap.
    Untrusted,
    /// Another operation changed the location after it was previewed.
    ContextChanged,
    /// The native confirmation was not completed within the plan lifetime.
    Expired,
    /// Other activity could not be paused safely.
    Busy,
    /// The planned destination already contains an entry.
    TargetExists,
    /// Target had insufficient available space.
    NoSpace,
    /// Source or target could not be read, copied or verified.
    Unavailable,
    /// Publication may have occurred. Preserve the pause until the app restarts.
    RecoveryRequired,
}

impl ChangeError {
    /// Stable code without paths or private data.
    pub fn code(self) -> &'static str {
        match self {
            Self::Unsafe => "STORAGE_PATH_UNSAFE",
            Self::Untrusted => "STORAGE_UNTRUSTED_COPY",
            Self::ContextChanged => "STORAGE_CONTEXT_CHANGED",
            Self::Expired => "STORAGE_PLAN_EXPIRED",
            Self::Busy => "STORAGE_BUSY",
            Self::TargetExists => "STORAGE_TARGET_EXISTS",
            Self::NoSpace => "STORAGE_NO_SPACE",
            Self::Unavailable => "STORAGE_TARGET_UNAVAILABLE",
            Self::RecoveryRequired => "STORAGE_RECOVERY_REQUIRED",
        }
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Retirement {
    path: Location,
    dataset: Uuid,
    generation: String,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Placement {
    format_version: u32,
    context_id: Uuid,
    operation_id: Uuid,
    expected_revision: String,
    proposed: Locations,
    validated: bool,
    retire: Option<Retirement>,
}

fn lock_defaults(defaults: &StoragePaths) -> io::Result<File> {
    let bootstrap = defaults.bootstrap();
    check_private_directory(&bootstrap)?;
    let path = bootstrap.join(".init.lock");
    file_exists(&path)?;
    let file = OpenOptions::new().read(true).write(true).open(path)?;
    file.try_lock().map_err(io::Error::other)?;
    Ok(file)
}

fn sync_dir(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    File::open(path)?.sync_all()?;
    #[cfg(not(unix))]
    let _ = path;
    Ok(())
}

fn clear_journal(defaults: &StoragePaths) -> io::Result<()> {
    let bootstrap = defaults.bootstrap();
    fs::remove_file(bootstrap.join(JOURNAL))?;
    sync_dir(&bootstrap)
}

fn verify_active(defaults: &StoragePaths, locations: &Locations) -> io::Result<()> {
    let active = locations.active()?;
    let path = Path::new(active.active_location.value());
    Dataset::validate_location(
        path,
        &defaults.bootstrap(),
        locations.context_id,
        active.dataset_id,
        &active.location_generation,
        cfg!(debug_assertions),
        false,
    )
    .map_err(|_| invalid())
}

pub(crate) fn recover(defaults: &StoragePaths, context: &Context) -> io::Result<()> {
    let path = defaults.bootstrap().join(JOURNAL);
    if !file_exists(&path)? {
        return Ok(());
    }
    let placement: Placement = read_json(&path)?;
    let locations = defaults.read_locations(context)?;
    placement.proposed.validate(context)?;
    defaults.check_platform_locations(&placement.proposed)?;
    if placement.format_version != 1
        || placement.context_id != context.context_id
        || placement.proposed.last_operation_id != Some(placement.operation_id)
        || decimal(&placement.expected_revision)?.checked_add(1)
            != Some(decimal(&placement.proposed.revision)?)
    {
        return Err(invalid());
    }
    if locations.revision == placement.expected_revision {
        // Uncommitted staging is preserved. A future plan chooses a fresh directory.
        return clear_journal(defaults);
    }
    if !placement.validated || locations != placement.proposed {
        return Err(invalid());
    }
    verify_active(defaults, &locations)?;
    if let Some(retirement) = placement.retire {
        let root = Path::new(retirement.path.value());
        if root.exists() {
            // Never retire an unbound reproduction that may now occupy the path.
            let entry = locations
                .datasets
                .iter()
                .find(|entry| entry.dataset_id == retirement.dataset)
                .filter(|entry| entry.retired_locations.contains(&retirement.path))
                .ok_or_else(invalid)?;
            if decimal(&retirement.generation)?.checked_add(1)
                == Some(decimal(&entry.location_generation)?)
            {
                Dataset::retire_location(
                    root,
                    retirement.dataset,
                    &retirement.generation,
                    placement.operation_id,
                )
                .map_err(|_| invalid())?;
            }
        }
        // The catalog itself retires offline sources, even without a local marker.
    }
    clear_journal(defaults)
}

fn prepare(
    defaults: &StoragePaths,
    context: &Context,
    before: &Locations,
    proposed: Locations,
    operation_id: Uuid,
    retire: Option<Retirement>,
) -> io::Result<Placement> {
    proposed.validate(context)?;
    defaults.check_platform_locations(&proposed)?;
    if serde_json::to_vec_pretty(&proposed)?.len() >= 4 * 1024 * 1024 {
        return Err(invalid());
    }
    let placement = Placement {
        format_version: 1,
        context_id: context.context_id,
        operation_id,
        expected_revision: before.revision.clone(),
        proposed,
        validated: false,
        retire,
    };
    if serde_json::to_vec_pretty(&placement)?.len() >= 8 * 1024 * 1024 {
        return Err(invalid());
    }
    write_json(&defaults.bootstrap().join(JOURNAL), &placement)?;
    Ok(placement)
}

fn commit(
    defaults: &StoragePaths,
    context: &Context,
    mut placement: Placement,
) -> Result<(), ChangeError> {
    let bootstrap = defaults.bootstrap();
    if !defaults
        .read_locations(context)
        .is_ok_and(|locations| locations.revision == placement.expected_revision)
    {
        return Err(ChangeError::RecoveryRequired);
    }
    placement.validated = true;
    write_json(&bootstrap.join(JOURNAL), &placement).map_err(|_| ChangeError::Unavailable)?;
    write_json(&bootstrap.join("locations.json"), &placement.proposed)
        .map_err(|_| ChangeError::RecoveryRequired)?;
    recover(defaults, context).map_err(|_| ChangeError::RecoveryRequired)?;
    Ok(())
}

/// Read the revision displayed by the trusted native settings.
pub fn locations_revision(defaults: &StoragePaths, application_id: &str) -> io::Result<String> {
    let context = defaults.read_context(application_id)?;
    Ok(defaults.read_locations(&context)?.revision)
}

/// Reads committed roots without constructing a new storage context or accepting overrides.
#[uniffi::export]
pub fn effective_storage_paths(
    defaults: StoragePaths,
    application_id: String,
) -> Result<StoragePaths, crate::CoreError> {
    let context = defaults
        .read_context(&application_id)
        .map_err(|_| crate::CoreError::Storage)?;
    defaults
        .read_locations(&context)
        .map(|catalog| catalog.paths())
        .map_err(|_| crate::CoreError::Storage)
}

pub(crate) struct RestoredPlacement<'a> {
    pub(crate) operation_id: Uuid,
    pub(crate) dataset_id: Uuid,
    pub(crate) path: &'a Path,
    pub(crate) activate: bool,
}

/// Registers a new, wholly prepared dataset. Native callers hold the coordinator barrier until
/// restart when activating it. The old dataset and its binding are retained as registered roots.
pub(crate) fn publish_dataset(
    defaults: &StoragePaths,
    application_id: &str,
    expected_revision: &str,
    restored: RestoredPlacement<'_>,
    allow_http: bool,
) -> io::Result<()> {
    let RestoredPlacement {
        operation_id,
        dataset_id,
        path: destination,
        activate,
    } = restored;
    let _guard = lock_defaults(defaults)?;
    let context = defaults.read_context(application_id)?;
    recover(defaults, &context)?;
    let before = defaults.read_locations(&context)?;
    if before.revision != expected_revision {
        return Err(invalid());
    }
    let destination = if cfg!(target_os = "android") {
        // Android's path must retain the Context API spelling of aliased base paths.
        destination.to_path_buf()
    } else {
        checked_existing(destination)?
    };
    guard_target(defaults, &before, &destination)?;
    Dataset::validate_location(
        &destination,
        &defaults.bootstrap(),
        context.context_id,
        dataset_id,
        "1",
        allow_http,
        true,
    )
    .map_err(|_| invalid())?;
    let mut proposed = before.clone();
    let location = Location::native(&destination)?;
    proposed.datasets.push(DatasetEntry {
        dataset_id,
        active_location: location.clone(),
        location_generation: "1".into(),
        last_transaction_id: Some(operation_id),
        retired_locations: vec![],
    });
    if activate {
        proposed.active_dataset_id = Some(dataset_id);
        proposed.data = location;
    }
    proposed.advance(operation_id)?;
    let placement = prepare(defaults, &context, &before, proposed, operation_id, None)?;
    commit(defaults, &context, placement).map_err(|_| invalid())
}

#[uniffi::export]
impl MemoApp {
    /// Pauses writes and activates a verified registered dataset. A successful activation
    /// requires the platform to reopen its application and background handles.
    pub fn activate_saved_dataset(
        &self,
        defaults: StoragePaths,
        application_id: String,
        expected_revision: String,
        dataset_id: String,
        allow_http: bool,
    ) -> Result<(), crate::CoreError> {
        let dataset = Uuid::parse_str(&dataset_id).map_err(|_| crate::CoreError::Storage)?;
        self.pause_for_update()?;
        let result = activate_registered(
            &defaults,
            &application_id,
            &expected_revision,
            dataset,
            allow_http,
        );
        if result.is_err() && result != Err(ChangeError::RecoveryRequired) {
            self.resume_after_update();
        }
        result.map_err(|_| crate::CoreError::Storage)
    }
}

fn activate_registered(
    defaults: &StoragePaths,
    application_id: &str,
    revision: &str,
    dataset: Uuid,
    allow_http: bool,
) -> Result<(), ChangeError> {
    let _guard = lock_defaults(defaults).map_err(|_| ChangeError::Busy)?;
    let context = defaults
        .read_context(application_id)
        .map_err(|_| ChangeError::RecoveryRequired)?;
    recover(defaults, &context).map_err(|_| ChangeError::RecoveryRequired)?;
    let before = defaults
        .read_locations(&context)
        .map_err(|_| ChangeError::RecoveryRequired)?;
    if before.revision != revision || before.active_dataset_id == Some(dataset) {
        return Err(ChangeError::ContextChanged);
    }
    let entry = before
        .datasets
        .iter()
        .find(|entry| entry.dataset_id == dataset)
        .ok_or(ChangeError::Untrusted)?;
    Dataset::validate_location(
        Path::new(entry.active_location.value()),
        &defaults.bootstrap(),
        context.context_id,
        entry.dataset_id,
        &entry.location_generation,
        allow_http,
        false,
    )
    .map_err(|_| ChangeError::Untrusted)?;
    let operation = Uuid::new_v4();
    let mut proposed = before.clone();
    proposed.data = entry.active_location.clone();
    proposed.active_dataset_id = Some(dataset);
    proposed
        .advance(operation)
        .map_err(|_| ChangeError::Unavailable)?;
    let placement = prepare(defaults, &context, &before, proposed, operation, None)
        .map_err(|_| ChangeError::Unavailable)?;
    commit(defaults, &context, placement)
}

/// One native directory selection and the physical identity of the selected directory.
pub struct DirectorySelection {
    change: DirectoryChange,
    selected: PathBuf,
    destination: PathBuf,
    operation_id: Uuid,
    identity: DirectoryIdentity,
    expires: Instant,
}

impl DirectorySelection {
    /// Inspect a selected directory before the user confirms the actual target.
    pub fn preview(change: DirectoryChange, selected: &Path) -> Result<Self, ChangeError> {
        let operation_id = Uuid::new_v4();
        let selected = checked_existing(selected).map_err(|_| ChangeError::Unsafe)?;
        let identity = directory_identity(&selected).map_err(|_| ChangeError::Unsafe)?;
        let destination = planned_directory(change, &selected, operation_id)?;
        Ok(Self {
            change,
            selected,
            destination,
            operation_id,
            identity,
            expires: Instant::now() + Duration::from_secs(10 * 60),
        })
    }

    /// The path displayed for native confirmation.
    pub fn destination(&self) -> &Path {
        &self.destination
    }

    /// Revalidation detects deletion, replacement and mount changes during confirmation.
    fn revalidate(&self) -> Result<(), ChangeError> {
        if Instant::now() >= self.expires {
            return Err(ChangeError::Expired);
        }
        let selected = checked_existing(&self.selected).map_err(|_| ChangeError::Unsafe)?;
        if selected != self.selected
            || directory_identity(&selected).map_err(|_| ChangeError::Unsafe)? != self.identity
        {
            return Err(ChangeError::Unsafe);
        }
        Ok(())
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize)]
pub(crate) struct DirectoryIdentity(u64, u64);

#[cfg(unix)]
pub(crate) fn directory_identity(path: &Path) -> io::Result<DirectoryIdentity> {
    use std::os::unix::fs::MetadataExt;
    let meta = fs::symlink_metadata(path)?;
    if linked(&meta) || !meta.is_dir() {
        return Err(invalid());
    }
    Ok(DirectoryIdentity(meta.dev(), meta.ino()))
}

#[cfg(windows)]
pub(crate) fn directory_identity(path: &Path) -> io::Result<DirectoryIdentity> {
    use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, FILE_FLAG_BACKUP_SEMANTICS, FILE_FLAG_OPEN_REPARSE_POINT,
        GetFileInformationByHandle,
    };
    let file = OpenOptions::new()
        .read(true)
        .custom_flags(FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)?;
    let mut info = std::mem::MaybeUninit::<BY_HANDLE_FILE_INFORMATION>::uninit();
    // A successful call initializes the complete fixed-size structure.
    let info = unsafe {
        if GetFileInformationByHandle(file.as_raw_handle(), info.as_mut_ptr()) == 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    if info.dwFileAttributes & 0x400 != 0 {
        return Err(invalid());
    }
    Ok(DirectoryIdentity(
        u64::from(info.dwVolumeSerialNumber),
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

/// Create a private app-specific child of the native folder selection with no replacement.
pub fn planned_directory(
    change: DirectoryChange,
    selected: &Path,
    operation_id: Uuid,
) -> Result<PathBuf, ChangeError> {
    if cfg!(target_os = "android") {
        return Err(ChangeError::Unsafe);
    }
    let parent = checked_existing(selected).map_err(|_| ChangeError::Unsafe)?;
    if change == DirectoryChange::OpenData {
        return Ok(parent);
    }
    if parent.parent().is_none() {
        return Err(ChangeError::Unsafe);
    }
    supported_volume(&parent).map_err(|_| ChangeError::Unsafe)?;
    Ok(parent.join(format!("djhx-memo-{}-{}", change.role(), operation_id)))
}

impl MemoApp {
    /// Checks the expected revision after native confirmation, pauses the live engine, and
    /// commits the chosen move without replacing user files. After success or uncertain
    /// publication the caller must restart before reopening input or synchronization.
    pub fn change_storage_directory(
        &self,
        defaults: &StoragePaths,
        application_id: &str,
        expected_revision: &str,
        selection: DirectorySelection,
        allow_http: bool,
    ) -> Result<(), ChangeError> {
        selection.revalidate()?;
        let effective = effective_storage_paths(defaults.clone(), application_id.into())
            .map_err(|_| ChangeError::RecoveryRequired)?;
        if Path::new(&effective.data) != self.inner.dataset.data() {
            return Err(ChangeError::ContextChanged);
        }
        self.pause_for_update().map_err(|_| ChangeError::Busy)?;
        let result = selection.revalidate().and_then(|()| {
            change_directory(
                defaults,
                application_id,
                expected_revision,
                selection.change,
                &selection.destination,
                selection.operation_id,
                allow_http,
            )
        });
        if result.is_err() && result != Err(ChangeError::RecoveryRequired) {
            self.resume_after_update();
        }
        result
    }
}

fn change_directory(
    defaults: &StoragePaths,
    application_id: &str,
    expected_revision: &str,
    change: DirectoryChange,
    destination: &Path,
    operation: Uuid,
    allow_http: bool,
) -> Result<(), ChangeError> {
    if cfg!(target_os = "android") {
        return Err(ChangeError::Unsafe);
    }
    let _guard = lock_defaults(defaults).map_err(|_| ChangeError::Busy)?;
    let context = defaults
        .read_context(application_id)
        .map_err(|_| ChangeError::RecoveryRequired)?;
    recover(defaults, &context).map_err(|_| ChangeError::RecoveryRequired)?;
    let before = defaults
        .read_locations(&context)
        .map_err(|_| ChangeError::RecoveryRequired)?;
    if before.revision != expected_revision {
        return Err(ChangeError::ContextChanged);
    }
    let mut proposed = before.clone();
    let old = before.active().map_err(|_| ChangeError::RecoveryRequired)?;
    let location = Location::native(destination).map_err(|_| ChangeError::Unsafe)?;
    let mut retire = None;
    if change == DirectoryChange::OpenData {
        let found = before
            .datasets
            .iter()
            .find(|entry| same_directory(entry.active_location.value(), destination))
            .ok_or(ChangeError::Untrusted)?;
        if found.dataset_id == old.dataset_id {
            return Err(ChangeError::ContextChanged);
        }
        proposed.data = found.active_location.clone();
        proposed.active_dataset_id = Some(found.dataset_id);
    } else {
        guard_target(defaults, &before, destination).map_err(|_| ChangeError::Unsafe)?;
        match change {
            DirectoryChange::MoveData => {
                let active = proposed
                    .datasets
                    .iter_mut()
                    .find(|entry| entry.dataset_id == old.dataset_id)
                    .ok_or(ChangeError::RecoveryRequired)?;
                retire = Some(Retirement {
                    path: old.active_location.clone(),
                    dataset: old.dataset_id,
                    generation: old.location_generation.clone(),
                });
                active.location_generation = decimal(&old.location_generation)
                    .ok()
                    .and_then(|generation| generation.checked_add(1))
                    .ok_or(ChangeError::Unavailable)?
                    .to_string();
                active.retired_locations.push(old.active_location.clone());
                active.active_location = location.clone();
                active.last_transaction_id = Some(operation);
                proposed.data = location;
            }
            DirectoryChange::NewData => {
                let dataset_id = Uuid::new_v4();
                proposed.datasets.push(DatasetEntry {
                    dataset_id,
                    active_location: location.clone(),
                    location_generation: "1".into(),
                    last_transaction_id: Some(operation),
                    retired_locations: vec![],
                });
                proposed.data = location;
                proposed.active_dataset_id = Some(dataset_id);
            }
            DirectoryChange::MoveConfig => proposed.config = location,
            DirectoryChange::MoveState => proposed.state = location,
            DirectoryChange::MoveCache => proposed.cache = location,
            DirectoryChange::OpenData => unreachable!(),
        }
    }
    proposed
        .advance(operation)
        .map_err(|_| ChangeError::Unavailable)?;
    let placement = prepare(defaults, &context, &before, proposed, operation, retire)
        .map_err(|_| ChangeError::Unavailable)?;
    let result = build_target(
        defaults,
        &before,
        &placement,
        change,
        destination,
        allow_http,
    )
    .and_then(|()| {
        if change == DirectoryChange::MoveState {
            crate::update_catalog::verify_moved_state(destination, &defaults.bootstrap(), &context)
                .map_err(|_| ChangeError::Unavailable)?;
        }
        Ok(())
    });
    if let Err(error) = result {
        clear_journal(defaults).map_err(|_| ChangeError::RecoveryRequired)?;
        return Err(error);
    }
    commit(defaults, &context, placement)
}

fn build_target(
    defaults: &StoragePaths,
    before: &Locations,
    placement: &Placement,
    change: DirectoryChange,
    destination: &Path,
    allow_http: bool,
) -> Result<(), ChangeError> {
    if change != DirectoryChange::OpenData {
        if destination.symlink_metadata().is_ok() {
            return Err(ChangeError::TargetExists);
        }
        // Exclusive creation is essential: private_directory permits an existing root.
        new_directory(destination).map_err(|_| ChangeError::Unavailable)?;
    }
    let copy = |source: &Location, names: &[&str]| {
        let parent = destination.parent().ok_or(ChangeError::Unsafe)?;
        duplicate(source, destination, parent, names)
    };
    let dataset = placement
        .proposed
        .active()
        .map_err(|_| ChangeError::Unavailable)?;
    match change {
        DirectoryChange::MoveData => {
            copy(
                &before.data,
                &[
                    "storage.json",
                    "profiles.json",
                    "profiles.previous.json",
                    "spaces",
                    "recovery",
                    "evidence",
                ],
            )?;
            Dataset::update_generation(
                destination,
                dataset.dataset_id,
                &dataset.location_generation,
            )
            .map_err(|_| ChangeError::Unavailable)?;
        }
        DirectoryChange::NewData => Dataset::create_empty(
            destination,
            &defaults.bootstrap(),
            placement.context_id,
            dataset.dataset_id,
            allow_http,
        )
        .map_err(|_| ChangeError::Unavailable)?,
        DirectoryChange::MoveConfig => {
            copy(&before.config, &["preferences.json"])?;
            crate::native_preferences::updates(destination)
                .map_err(|_| ChangeError::Unavailable)?;
        }
        DirectoryChange::MoveState => {
            copy(
                &before.state,
                &[
                    "device-state.json",
                    "update-state.json",
                    "backup-jobs.json",
                    "backup-ledger.json",
                ],
            )?;
        }
        DirectoryChange::MoveCache | DirectoryChange::OpenData => {}
    }
    placement
        .proposed
        .paths()
        .check_roots(false)
        .map_err(|_| ChangeError::Unsafe)?;
    Dataset::validate_location(
        Path::new(dataset.active_location.value()),
        &defaults.bootstrap(),
        placement.context_id,
        dataset.dataset_id,
        &dataset.location_generation,
        allow_http,
        matches!(change, DirectoryChange::MoveData | DirectoryChange::NewData),
    )
    .map_err(|_| ChangeError::Untrusted)?;
    sync_dir(destination).map_err(|_| ChangeError::Unavailable)?;
    if let Some(parent) = destination.parent() {
        sync_dir(parent).map_err(|_| ChangeError::Unavailable)?;
    }
    Ok(())
}

fn checked_existing(path: &Path) -> io::Result<PathBuf> {
    let value = path
        .to_str()
        .filter(|path| valid_path(path))
        .ok_or_else(invalid)?;
    let meta = fs::symlink_metadata(value)?;
    if linked(&meta) || !meta.is_dir() {
        return Err(invalid());
    }
    let canonical = fs::canonicalize(path)?;
    // Reject linked components for user-selected paths. OS defaults use their own aliases.
    for part in path.ancestors().filter(|part| part.has_root()) {
        let meta = fs::symlink_metadata(part)?;
        if linked(&meta) || !meta.is_dir() {
            return Err(invalid());
        }
    }
    Ok(canonical)
}

fn same_directory(path: &str, target: &Path) -> bool {
    fs::canonicalize(path).is_ok_and(|resolved| resolved == target)
}

fn registered_roots(defaults: &StoragePaths, locations: &Locations) -> io::Result<Vec<PathBuf>> {
    let bootstrap = defaults.bootstrap().canonicalize()?;
    let mut roots = vec![bootstrap];
    for location in [
        &locations.data,
        &locations.config,
        &locations.state,
        &locations.cache,
    ] {
        roots.push(
            fs::canonicalize(location.value()).unwrap_or_else(|_| PathBuf::from(location.value())),
        );
    }
    for dataset in &locations.datasets {
        for location in std::iter::once(&dataset.active_location).chain(&dataset.retired_locations)
        {
            roots.push(
                fs::canonicalize(location.value())
                    .unwrap_or_else(|_| PathBuf::from(location.value())),
            );
        }
    }
    Ok(roots)
}

/// Read-only restore preflight binding for a CLI confirmation.
#[derive(Serialize, PartialEq)]
pub struct CliRestoreContext {
    pub(crate) parent_identity: DirectoryIdentity,
    context: Option<Uuid>,
    dataset: Option<Uuid>,
    /// Placement revision before confirmation, absent for a new installation.
    pub revision: Option<String>,
}

/// Validate the destination and pin its filesystem identity. Existing registrations
/// must be readable. On a fresh installation this lookup creates no catalog.
pub fn cli_restore_context(
    defaults: &StoragePaths,
    parent: &Path,
) -> io::Result<CliRestoreContext> {
    let resolved = checked_existing(parent)?;
    let parent_identity = directory_identity(&resolved)?;
    if defaults.bootstrap().try_exists()? {
        external_backup_directory(defaults, "site.djhx.memo.cli", &resolved)?;
        let context = defaults.read_context("site.djhx.memo.cli")?;
        let locations = defaults.read_locations(&context)?;
        return Ok(CliRestoreContext {
            parent_identity,
            context: Some(context.context_id),
            dataset: locations.active_dataset_id,
            revision: Some(locations.revision),
        });
    }
    for root in [
        &defaults.data,
        &defaults.config,
        &defaults.state,
        &defaults.cache,
    ] {
        if let Ok(root) = fs::canonicalize(root)
            && resolved.starts_with(root)
        {
            return Err(invalid());
        }
    }
    Ok(CliRestoreContext {
        parent_identity,
        context: None,
        dataset: None,
        revision: None,
    })
}

/// Returns the canonical destination directory after checking that backup
/// output will be outside every live or retired root and the fixed bootstrap.
/// An unavailable or invalid bootstrap fails closed before granting access.
pub fn external_backup_directory(
    defaults: &StoragePaths,
    application_id: &str,
    directory: &Path,
) -> io::Result<PathBuf> {
    let context = defaults.read_context(application_id)?;
    let locations = defaults.read_locations(&context)?;
    let resolved = directory.canonicalize()?;
    let mut protected = registered_roots(defaults, &locations)?;
    for root in [
        &defaults.data,
        &defaults.config,
        &defaults.state,
        &defaults.cache,
    ] {
        protected.push(fs::canonicalize(root).unwrap_or_else(|_| PathBuf::from(root)));
    }
    if !resolved.is_dir() || protected.iter().any(|root| resolved.starts_with(root)) {
        return Err(invalid());
    }
    Ok(resolved)
}

fn guard_target(defaults: &StoragePaths, locations: &Locations, target: &Path) -> io::Result<()> {
    let roots = registered_roots(defaults, locations)?;
    let resolved = match fs::canonicalize(target) {
        Ok(path) => path,
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let parent = target.parent().ok_or_else(invalid)?.canonicalize()?;
            parent.join(target.file_name().ok_or_else(invalid)?)
        }
        Err(error) => return Err(error),
    };
    if roots.iter().any(|root| overlap(root, &resolved)) {
        return Err(invalid());
    }
    Ok(())
}

pub(crate) fn new_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        fs::DirBuilder::new().mode(0o700).create(path)?;
    }
    #[cfg(windows)]
    super::storage_paths::windows::create(path)?;
    check_private_directory(path)
}

fn duplicate(
    source: &Location,
    destination: &Path,
    target_volume: &Path,
    names: &[&str],
) -> Result<(), ChangeError> {
    let source = Path::new(source.value());
    let mut files = Vec::new();
    let mut directories = Vec::new();
    let mut size = 0u64;
    for name in names {
        let relative = PathBuf::from(name);
        match fs::symlink_metadata(source.join(&relative)) {
            Ok(_) => enumerate(
                source,
                &relative,
                0,
                &mut files,
                &mut directories,
                &mut size,
            )
            .map_err(|_| ChangeError::Unavailable)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(_) => return Err(ChangeError::Unavailable),
        }
    }
    let free = available_bytes(target_volume).map_err(|_| ChangeError::Unavailable)?;
    if free < size.saturating_add(SPACE_MARGIN) {
        return Err(ChangeError::NoSpace);
    }
    for dir in &directories {
        new_directory(&destination.join(dir)).map_err(|_| ChangeError::Unavailable)?;
    }
    for (relative, len) in files {
        copy_verified(&source.join(&relative), &destination.join(&relative), len).map_err(
            |error| {
                if error.kind() == io::ErrorKind::StorageFull {
                    ChangeError::NoSpace
                } else {
                    ChangeError::Unavailable
                }
            },
        )?;
    }
    for dir in directories.iter().rev() {
        sync_dir(&destination.join(dir)).map_err(|_| ChangeError::Unavailable)?;
    }
    Ok(())
}

fn enumerate(
    root: &Path,
    relative: &Path,
    depth: usize,
    files: &mut Vec<(PathBuf, u64)>,
    dirs: &mut Vec<PathBuf>,
    size: &mut u64,
) -> io::Result<()> {
    let path = root.join(relative);
    let metadata = fs::symlink_metadata(&path)?;
    if depth >= 8 || files.len() + dirs.len() >= MAX_FILES || linked(&metadata) {
        return Err(invalid());
    }
    if metadata.is_dir() {
        check_private_directory(&path)?;
        dirs.push(relative.to_owned());
        for entry in fs::read_dir(&path)? {
            let entry = entry?;
            let name = entry.file_name();
            // SQLite shared-memory pages are lock state, never a movable data file.
            if name != "notes.sqlite-shm" {
                enumerate(root, &relative.join(name), depth + 1, files, dirs, size)?;
            }
        }
    } else if metadata.is_file() {
        *size = size
            .checked_add(metadata.len())
            .filter(|&n| n <= MAX_BYTES)
            .ok_or_else(invalid)?;
        files.push((relative.to_owned(), metadata.len()));
    } else {
        return Err(invalid());
    }
    Ok(())
}

fn copy_verified(source: &Path, destination: &Path, expected: u64) -> io::Result<()> {
    let mut input = crate::attachments::open_input(source)?.take(expected.saturating_add(1));
    let mut output = tempfile::NamedTempFile::new_in(destination.parent().ok_or_else(invalid)?)?;
    let mut buffer = [0u8; 64 * 1024];
    let mut hash = Sha256::new();
    let mut written = 0u64;
    loop {
        let len = input.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        written += len as u64;
        if written > expected {
            return Err(invalid());
        }
        hash.update(&buffer[..len]);
        output.write_all(&buffer[..len])?;
    }
    if written != expected {
        return Err(invalid());
    }
    output.as_file().sync_all()?;
    let output = output.persist_noclobber(destination)?;
    let mut reread = crate::attachments::open_input(destination)?.take(expected.saturating_add(1));
    let mut verified = Sha256::new();
    if io::copy(&mut reread, &mut verified)? != expected || hash.finalize() != verified.finalize() {
        return Err(invalid());
    }
    drop(output);
    Ok(())
}

#[cfg(any(target_os = "linux", target_os = "android"))]
fn supported_volume(path: &Path) -> io::Result<()> {
    let kind = rustix::fs::statfs(path)?.f_type as u32;
    // ext, XFS, Btrfs, f2fs and ZFS support local locking and durable rename.
    if [0xef53, 0x5846_5342, 0x9123_683e, 0xf2f5_2010, 0x2fc1_2fc1].contains(&kind) {
        Ok(())
    } else {
        Err(invalid())
    }
}

#[cfg(unix)]
fn available_bytes(path: &Path) -> io::Result<u64> {
    let volume = rustix::fs::statvfs(path)?;
    Ok(volume.f_bavail.saturating_mul(volume.f_frsize))
}

#[cfg(windows)]
use win_volume::{available_bytes, supported_volume};

#[cfg(windows)]
mod win_volume {
    use super::*;
    use std::{os::windows::ffi::OsStrExt, ptr};
    use windows_sys::Win32::Storage::FileSystem::{
        GetDiskFreeSpaceExW, GetDriveTypeW, GetVolumeInformationW, GetVolumePathNameW,
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub(super) fn supported_volume(path: &Path) -> io::Result<()> {
        let path = wide(path);
        let mut root = vec![0u16; 32768];
        let mut file_system = [0u16; 32];
        // SAFETY: Each buffer is terminated by the OS or initialized to zero.
        unsafe {
            if GetVolumePathNameW(path.as_ptr(), root.as_mut_ptr(), root.len() as u32) == 0
                || !matches!(GetDriveTypeW(root.as_ptr()), 2 | 3)
                || GetVolumeInformationW(
                    root.as_ptr(),
                    ptr::null_mut(),
                    0,
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    file_system.as_mut_ptr(),
                    file_system.len() as u32,
                ) == 0
            {
                return Err(invalid());
            }
        }
        let size = file_system
            .iter()
            .position(|&c| c == 0)
            .ok_or_else(invalid)?;
        match String::from_utf16_lossy(&file_system[..size]).as_str() {
            "NTFS" | "ReFS" => Ok(()),
            _ => Err(invalid()),
        }
    }

    pub(super) fn available_bytes(path: &Path) -> io::Result<u64> {
        let mut free = 0u64;
        // SAFETY: the path is terminated and the result points to a valid u64.
        if unsafe {
            GetDiskFreeSpaceExW(
                wide(path).as_ptr(),
                &mut free,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        } == 0
        {
            return Err(io::Error::last_os_error());
        }
        Ok(free)
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android", windows)))]
fn supported_volume(_path: &Path) -> io::Result<()> {
    Err(invalid())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage_paths::{APPLICATION_ID, fixture_paths};

    struct Local;
    impl crate::CredentialStore for Local {
        fn load(&self, _: String) -> Option<String> {
            None
        }
        fn save(&self, _: String, _: String) -> bool {
            false
        }
        fn remove(&self, _: String) {}
    }

    fn opened(paths: &StoragePaths) -> std::sync::Arc<MemoApp> {
        MemoApp::open_native(paths.clone(), APPLICATION_ID.into(), Box::new(Local), true).unwrap()
    }

    #[test]
    fn directory_move_keeps_identity_and_retires_original_copy() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let app = opened(&paths);
        let destination = temp.path().join("new-data");
        let context = paths.read_context(APPLICATION_ID).unwrap();
        let original = paths.read_locations(&context).unwrap();
        let original_id = original.active().unwrap().dataset_id;
        let content = "# Synthetic migration note\n\n- [x] Preserve this text";
        let created: serde_json::Value = serde_json::from_str(&app.invoke(
            serde_json::json!({"action":"create","content":content,"request_id":Uuid::new_v4()})
                .to_string(),
        )).unwrap();
        let note = created["data"]["id"].as_str().unwrap();
        app.pause_for_update().unwrap();
        assert_eq!(
            change_directory(
                &paths,
                APPLICATION_ID,
                "1",
                DirectoryChange::MoveData,
                &destination,
                Uuid::new_v4(),
                true,
            ),
            Ok(())
        );
        let moved = paths.read_locations(&context).unwrap();
        assert_eq!(moved.revision, "2");
        let entry = moved.active().unwrap();
        assert_eq!(entry.dataset_id, original_id);
        assert_eq!(entry.location_generation, "2");
        assert_eq!(entry.active_location.value(), destination.to_str().unwrap());
        assert!(entry.retired_locations == vec![original.data.clone()]);
        for protected in [
            paths.bootstrap(),
            PathBuf::from(&paths.data),
            destination.clone(),
        ] {
            assert!(external_backup_directory(&paths, APPLICATION_ID, &protected).is_err());
        }
        assert_eq!(
            external_backup_directory(&paths, APPLICATION_ID, temp.path()).unwrap(),
            temp.path().canonicalize().unwrap()
        );
        let old: crate::dataset::Storage =
            read_json(&Path::new(&paths.data).join("storage.json")).unwrap();
        assert_eq!(old.lifecycle, "retired");
        assert!(!paths.bootstrap().join(JOURNAL).exists());
        drop(app);
        let reopened = opened(&paths);
        assert_eq!(reopened.inner.dataset.id(), original_id.to_string());
        let restored: serde_json::Value = serde_json::from_str(
            &reopened.invoke(serde_json::json!({"action":"get","id":note}).to_string()),
        )
        .unwrap();
        assert_eq!(restored["data"]["content"], content);
        reopened.pause_for_update().unwrap();
        assert_eq!(
            change_directory(
                &paths,
                APPLICATION_ID,
                "2",
                DirectoryChange::OpenData,
                &Path::new(&paths.data).canonicalize().unwrap(),
                Uuid::new_v4(),
                true,
            ),
            Err(ChangeError::Untrusted)
        );
        assert_eq!(locations_revision(&paths, APPLICATION_ID).unwrap(), "2");
    }

    #[test]
    fn devices_can_switch_between_verified_datasets_with_separate_profiles() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let app = opened(&paths);
        let original = app.inner.dataset.id().to_owned();
        let original_local = app.inner.dataset.local_id.clone();
        let target = temp.path().join("fresh-dataset");
        app.pause_for_update().unwrap();
        assert_eq!(
            change_directory(
                &paths,
                APPLICATION_ID,
                "1",
                DirectoryChange::NewData,
                &target,
                Uuid::new_v4(),
                true,
            ),
            Ok(())
        );
        drop(app);
        let next = opened(&paths);
        assert_ne!(next.inner.dataset.id(), original);
        assert_ne!(next.inner.dataset.local_id, original_local);
        assert!(
            next.activate_saved_dataset(
                paths.clone(),
                APPLICATION_ID.into(),
                "1".into(),
                original.clone(),
                true,
            )
            .is_err()
        );
        next.activate_saved_dataset(
            paths.clone(),
            APPLICATION_ID.into(),
            "2".into(),
            original.clone(),
            true,
        )
        .unwrap();
        drop(next);
        let restored = opened(&paths);
        assert_eq!(restored.inner.dataset.id(), original);
        assert_eq!(restored.inner.dataset.local_id, original_local);
        assert!(external_backup_directory(&paths, APPLICATION_ID, &target).is_err());
    }

    #[test]
    fn startup_reconciles_old_or_new_atomic_catalog_without_guessing() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        drop(opened(&paths));
        let context = paths.read_context(APPLICATION_ID).unwrap();
        let before = paths.read_locations(&context).unwrap();
        let target = temp.path().join("new-cache");
        new_directory(&target).unwrap();
        let mut proposed = before.clone();
        proposed.cache = Location::native(&target).unwrap();
        let operation = Uuid::new_v4();
        proposed.advance(operation).unwrap();
        let mut record =
            prepare(&paths, &context, &before, proposed.clone(), operation, None).unwrap();
        recover(&paths, &context).unwrap();
        assert_eq!(
            paths.read_locations(&context).unwrap().cache.value(),
            paths.cache
        );
        assert!(target.exists()); // Staging was never treated as an authorized deletion.
        record.validated = true;
        write_json(&paths.bootstrap().join(JOURNAL), &record).unwrap();
        write_json(&paths.bootstrap().join("locations.json"), &proposed).unwrap();
        let reopened = opened(&paths);
        assert_eq!(
            reopened.inner.dataset.id(),
            before.active().unwrap().dataset_id.to_string()
        );
        assert_eq!(
            paths.read_locations(&context).unwrap().cache.value(),
            target.to_str().unwrap()
        );
        assert!(!paths.bootstrap().join(JOURNAL).exists());
    }

    #[test]
    fn config_state_and_cache_roots_do_not_move_the_replay_anchor() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let app = opened(&paths);
        app.pause_for_update().unwrap();
        let bootstrap = paths.bootstrap();
        let anchor = bootstrap.join("replay-anchor.json");
        let old_anchor = fs::read(&anchor).unwrap();
        let expected_preferences =
            fs::read(Path::new(&paths.config).join("preferences.json")).unwrap();
        let expected_state = fs::read(Path::new(&paths.state).join("device-state.json")).unwrap();
        for (i, (change, name)) in [
            (DirectoryChange::MoveConfig, "new-config"),
            (DirectoryChange::MoveState, "new-state"),
            (DirectoryChange::MoveCache, "new-cache"),
        ]
        .into_iter()
        .enumerate()
        {
            assert_eq!(
                change_directory(
                    &paths,
                    APPLICATION_ID,
                    &(i + 1).to_string(),
                    change,
                    &temp.path().join(name),
                    Uuid::new_v4(),
                    true,
                ),
                Ok(())
            );
        }
        assert_eq!(fs::read(anchor).unwrap(), old_anchor);
        assert_eq!(
            fs::read(temp.path().join("new-config/preferences.json")).unwrap(),
            expected_preferences
        );
        assert_eq!(
            fs::read(temp.path().join("new-state/device-state.json")).unwrap(),
            expected_state
        );
        assert!(!temp.path().join("new-state/bootstrap").exists());
        drop(app);
        drop(opened(&paths));
        let effective = effective_storage_paths(paths, APPLICATION_ID.into()).unwrap();
        assert_eq!(Path::new(&effective.cache), &temp.path().join("new-cache"));
    }

    #[test]
    fn replacement_between_preview_and_confirmation_invalidates_native_selection() {
        let temp = tempfile::tempdir().unwrap();
        let selected = temp.path().join("first");
        let moved = temp.path().join("second");
        fs::create_dir(&selected).unwrap();
        let plan = DirectorySelection::preview(DirectoryChange::OpenData, &selected).unwrap();
        fs::rename(&selected, &moved).unwrap();
        fs::create_dir(&selected).unwrap();
        assert_eq!(plan.revalidate(), Err(ChangeError::Unsafe));
    }

    #[test]
    fn existing_destination_and_stale_revision_never_replace_files() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let app = opened(&paths);
        app.pause_for_update().unwrap();
        let target = temp.path().join("occupied");
        fs::create_dir(&target).unwrap();
        fs::write(target.join("unrelated.txt"), b"keep").unwrap();
        let change = |revision| {
            change_directory(
                &paths,
                APPLICATION_ID,
                revision,
                DirectoryChange::NewData,
                &target,
                Uuid::new_v4(),
                true,
            )
        };
        assert_eq!(change("0"), Err(ChangeError::ContextChanged));
        assert_eq!(change("1"), Err(ChangeError::TargetExists));
        assert_eq!(fs::read(target.join("unrelated.txt")).unwrap(), b"keep");
        assert_eq!(locations_revision(&paths, APPLICATION_ID).unwrap(), "1");
    }
}
