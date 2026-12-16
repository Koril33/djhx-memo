//! The fixed bootstrap selects one dataset. A separate journal prepares each registry change.
use crate::{
    db,
    model::{self, AppError, Profile, Registry, Result},
    storage_paths::{
        Context, Locations, StoragePaths, check_private_directory as check_directory, file_exists,
        invalid, private_directory, read_json, timestamp, valid_timestamp, write_json,
    },
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions},
    io,
    path::{Path, PathBuf},
};
use uuid::{Uuid, Variant};

pub(crate) mod cli_bindings;
pub(crate) mod restore;

pub(crate) fn nullable<'de, D: serde::Deserializer<'de>, T: Deserialize<'de>>(
    input: D,
) -> std::result::Result<Option<T>, D::Error> {
    Option::deserialize(input)
}

fn uuid(value: &str) -> bool {
    model::valid_id(value)
        && Uuid::parse_str(value).is_ok_and(|id| id.get_variant() == Variant::RFC4122)
}

fn label(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 512
        && value.chars().count() <= 128
        && !value.chars().any(char::is_control)
}

fn ownership() -> AppError {
    AppError::new(
        "STORAGE_OWNERSHIP_MISMATCH",
        "空间数据库与登记的归属不一致，已保留原文件并停止访问",
    )
}

pub(crate) fn normalize_server(input: &str, allow_http: bool) -> Result<String> {
    let invalid = || AppError::new("INVALID_REQUEST", "服务器须使用 HTTPS 根地址");
    let mut url = reqwest::Url::parse(input.trim()).map_err(|_| invalid())?;
    let loopback = url.host_str().is_some_and(|host| {
        host.trim_matches(['[', ']'])
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
    }) || url.host_str() == Some("localhost")
        || (cfg!(target_os = "android") && url.host_str() == Some("10.0.2.2"));
    if (url.scheme() != "https" && !(allow_http && url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.path().trim_matches('/').is_empty()
        || url.host_str().is_none()
        || input.len() > 2048
    {
        return Err(invalid());
    }
    url.set_path("");
    let normalized = url.to_string().trim_end_matches('/').to_owned();
    if normalized.len() > 2048 {
        return Err(invalid());
    }
    Ok(normalized)
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct RecoveryOrigin {
    pub(crate) dataset_id: String,
    pub(crate) profile_id: String,
    kind: String,
    #[serde(deserialize_with = "nullable")]
    pub(crate) epoch: Option<String>,
    preserved_at: String,
    pub(crate) reason: String,
}

impl RecoveryOrigin {
    pub(crate) fn server_epoch(
        dataset_id: String,
        profile_id: String,
        epoch: Option<String>,
    ) -> Self {
        Self {
            dataset_id,
            profile_id,
            kind: "account".into(),
            epoch,
            preserved_at: timestamp(),
            reason: "server_epoch".into(),
        }
    }

    fn valid(&self) -> bool {
        uuid(&self.dataset_id)
            && uuid(&self.profile_id)
            && matches!(self.kind.as_str(), "local" | "account" | "recovery")
            && self.epoch.as_deref().is_none_or(uuid)
            && valid_timestamp(&self.preserved_at)
            && matches!(
                self.reason.as_str(),
                "server_epoch" | "archive_restore" | "unknown_copy" | "migration_source"
            )
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Entry {
    pub(crate) id: String,
    pub(crate) kind: String,
    label: String,
    #[serde(deserialize_with = "nullable")]
    server_url: Option<String>,
    #[serde(deserialize_with = "nullable")]
    user_id: Option<String>,
    #[serde(deserialize_with = "nullable")]
    username: Option<String>,
    #[serde(deserialize_with = "nullable")]
    recovery_origin: Option<RecoveryOrigin>,
}

impl Entry {
    fn from_profile(profile: &Profile, origin: Option<&RecoveryOrigin>) -> Self {
        Self {
            id: profile.id.clone(),
            kind: profile.kind.clone(),
            label: profile.label.clone(),
            server_url: profile.server_url.clone(),
            user_id: profile.user_id.clone(),
            username: profile.username.clone(),
            recovery_origin: origin.cloned(),
        }
    }
    pub(crate) fn profile(&self) -> Profile {
        Profile {
            id: self.id.clone(),
            kind: self.kind.clone(),
            label: self.label.clone(),
            server_url: self.server_url.clone(),
            user_id: self.user_id.clone(),
            username: self.username.clone(),
            device_id: None,
            read_only: self.kind == "recovery",
        }
    }
    fn valid(&self, allow_http: bool) -> bool {
        let account = match (&self.server_url, &self.user_id, &self.username) {
            (Some(url), Some(user), Some(name)) => {
                uuid(user)
                    && label(name)
                    && normalize_server(url, allow_http).is_ok_and(|canonical| canonical == *url)
            }
            (None, None, None) => false,
            _ => return false,
        };
        let local = self.server_url.is_none();
        uuid(&self.id)
            && label(&self.label)
            && match self.kind.as_str() {
                "local" => local && self.recovery_origin.is_none(),
                "account" => account && self.recovery_origin.is_none(),
                "recovery" => {
                    (local || account)
                        && self
                            .recovery_origin
                            .as_ref()
                            .is_some_and(RecoveryOrigin::valid)
                }
                _ => false,
            }
    }
    pub(crate) fn collection(&self) -> &'static str {
        if self.kind == "recovery" {
            "recovery"
        } else {
            "spaces"
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Profiles {
    document_type: String,
    format_version: u32,
    dataset_id: String,
    pub(crate) profiles: Vec<Entry>,
}

impl Profiles {
    fn new(dataset_id: String, profiles: Vec<Entry>) -> Self {
        Self {
            document_type: "profiles".into(),
            format_version: 1,
            dataset_id,
            profiles,
        }
    }
    pub(crate) fn validate(&self, dataset: &str, allow_http: bool) -> Result<()> {
        let mut ids = HashSet::new();
        let mut accounts = HashSet::new();
        if self.document_type != "profiles"
            || self.format_version != 1
            || self.dataset_id != dataset
            || self.profiles.len() > 128
            || self.profiles.iter().filter(|p| p.kind == "local").count() != 1
            || self.profiles.iter().any(|p| {
                !p.valid(allow_http)
                    || !ids.insert(&p.id)
                    || (p.kind == "account" && !accounts.insert((&p.server_url, &p.user_id)))
            })
        {
            return Err(ownership());
        }
        Ok(())
    }
    fn entry(&self, profile_id: &str) -> Result<&Entry> {
        self.profiles
            .iter()
            .find(|p| p.id == profile_id)
            .ok_or_else(ownership)
    }
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Storage {
    document_type: String,
    format_version: u32,
    pub(crate) dataset_id: Uuid,
    layout_version: u32,
    created_at: String,
    pub(crate) location_generation: String,
    pub(crate) lifecycle: String,
    #[serde(deserialize_with = "nullable")]
    retired_by: Option<Uuid>,
    #[serde(deserialize_with = "nullable")]
    restored_from: Option<RestoreOrigin>,
    pub(crate) evidence: Vec<Evidence>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct RestoreOrigin {
    backup_id: Uuid,
    dataset_id: Uuid,
    restored_at: String,
    archive_sha256: String,
    profile_map: Vec<ProfileMap>,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct ProfileMap {
    source_profile_id: String,
    new_profile_id: String,
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Evidence {
    pub(crate) sha256: String,
    pub(crate) source_dataset_id: Uuid,
    pub(crate) source_profile_id: String,
    pub(crate) source_kind: String,
    pub(crate) schema_version: u32,
    pub(crate) migrations_sha256: String,
    preserved_at: String,
}

pub(crate) fn storage_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

impl Storage {
    pub(crate) fn validate_archive(&self, id: &str) -> Result<()> {
        let valid_uuid = |id: Uuid| uuid(&id.to_string());
        if self.document_type != "storage"
            || self.format_version != 1
            || self.layout_version != 1
            || self.dataset_id.to_string() != id
            || !uuid(id)
            || !valid_timestamp(&self.created_at)
            || decimal(&self.location_generation).is_none_or(|n| n == 0)
            || !match (&*self.lifecycle, self.retired_by) {
                ("active", None) => true,
                ("retired", Some(operation)) => valid_uuid(operation),
                _ => false,
            }
            || self.evidence.len() > 4096
        {
            return Err(ownership());
        }
        if let Some(origin) = &self.restored_from {
            let mut sources = HashSet::new();
            let mut destinations = HashSet::new();
            if !valid_uuid(origin.backup_id)
                || !valid_uuid(origin.dataset_id)
                || origin.dataset_id == self.dataset_id
                || !valid_timestamp(&origin.restored_at)
                || !storage_digest(&origin.archive_sha256)
                || !(1..=128).contains(&origin.profile_map.len())
                || origin.profile_map.iter().any(|item| {
                    !uuid(&item.source_profile_id)
                        || !uuid(&item.new_profile_id)
                        || item.source_profile_id == item.new_profile_id
                        || !sources.insert(&item.source_profile_id)
                        || !destinations.insert(&item.new_profile_id)
                })
                || !sources.is_disjoint(&destinations)
            {
                return Err(ownership());
            }
        }
        let mut digests = HashSet::new();
        if self.evidence.iter().any(|entry| {
            !storage_digest(&entry.sha256)
                || !digests.insert(&entry.sha256)
                || !valid_uuid(entry.source_dataset_id)
                || !uuid(&entry.source_profile_id)
                || !matches!(entry.source_kind.as_str(), "local" | "account" | "recovery")
                || !(1..=i32::MAX as u32).contains(&entry.schema_version)
                || !storage_digest(&entry.migrations_sha256)
                || !valid_timestamp(&entry.preserved_at)
        }) {
            return Err(ownership());
        }
        Ok(())
    }
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Init {
    operation_id: Uuid,
    context_id: Uuid,
    dataset_id: Uuid,
    local_id: Uuid,
    created_at: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct SpaceTransaction {
    context_id: Uuid,
    before: Profiles,
    after: Profiles,
    additions: Vec<Preparation>,
}
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Preparation {
    profile_id: String,
    #[serde(deserialize_with = "nullable")]
    epoch: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Selection {
    dataset_id: String,
    profile_id: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Binding {
    dataset_id: String,
    profile_id: String,
    device_id: String,
    logged_out: bool,
    #[serde(deserialize_with = "nullable")]
    credential_ref: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct DeviceState {
    document_type: String,
    format_version: u32,
    context_id: Uuid,
    revision: String,
    #[serde(deserialize_with = "nullable")]
    selected_dataset_id: Option<String>,
    selections: Vec<Selection>,
    bindings: Vec<Binding>,
}

pub(crate) struct Dataset {
    data: PathBuf,
    state: PathBuf,
    bootstrap: PathBuf,
    context_id: Uuid,
    id: String,
    pub(crate) local_id: String,
    allow_http: bool,
}

/// Read-only recovery information. Entries are app-relative identifiers without note contents.
#[derive(uniffi::Record)]
pub struct StorageInspection {
    /// The active profiles document has a valid structure.
    pub registry_valid: bool,
    /// A previously committed registry is available for recovery.
    pub previous_registry_available: bool,
    /// A local initialization or space transaction requires reconciliation.
    pub transaction_pending: bool,
    /// Registered locations whose database or binding could not be verified.
    pub unavailable_spaces: Vec<String>,
    /// Regular database candidates absent from the active registry.
    pub unregistered_spaces: Vec<String>,
}

/// Inspects only the platform's known roots without creating or registering data.
#[uniffi::export]
pub fn inspect_storage(
    paths: StoragePaths,
    application_id: String,
    allow_http: bool,
) -> StorageInspection {
    inspect_with(paths, application_id, allow_http, |_, _| {})
}

/// Local account queue totals for the active dataset. No account identifiers or secrets are exposed.
#[derive(Default)]
pub struct AccountQueueInspection {
    /// Registered account spaces observed, including unavailable spaces.
    pub accounts: usize,
    /// Account spaces whose queue could not be read.
    pub unavailable: usize,
    /// Pending notes across readable account spaces.
    pub pending_notes: usize,
    /// Readable account spaces still performing first sync.
    pub bootstrapping: usize,
}

/// Inspects storage and account queues through the same verified read-only database handles.
pub fn inspect_account_queues(
    paths: StoragePaths,
    application_id: String,
    allow_http: bool,
) -> (StorageInspection, AccountQueueInspection) {
    let mut queues = AccountQueueInspection::default();
    let report = inspect_with(paths, application_id, allow_http, |entry, connection| {
        if entry.kind != "account" {
            return;
        }
        queues.accounts += 1;
        let counts = connection.and_then(|db| {
            let tx = db.unchecked_transaction().ok()?;
            Some((db::pending(&tx).ok()?, crate::bootstrap::pending(&tx).ok()?))
        });
        match counts {
            Some((notes, bootstrap)) => {
                queues.pending_notes += notes;
                queues.bootstrapping += usize::from(bootstrap);
            }
            None => queues.unavailable += 1,
        }
    });
    (report, queues)
}

fn inspect_with(
    paths: StoragePaths,
    application_id: String,
    allow_http: bool,
    mut inspect: impl FnMut(&Entry, Option<&Connection>),
) -> StorageInspection {
    let bootstrap = paths.bootstrap();
    let mut report = StorageInspection {
        registry_valid: false,
        previous_registry_available: false,
        transaction_pending: false,
        unavailable_spaces: vec![],
        unregistered_spaces: vec![],
    };
    if check_directory(&bootstrap).is_err() {
        return report;
    }
    report.transaction_pending = [
        "dataset-init.json",
        "space-transaction.json",
        "location-transaction.json",
    ]
    .iter()
    .any(|name| file_exists(&bootstrap.join(name)).unwrap_or(false));
    let active = paths.read_context(&application_id).and_then(|context| {
        paths
            .read_locations(&context)
            .map(|location| (context, location))
    });
    let effective = active
        .as_ref()
        .map(|(_, location)| location.paths())
        .unwrap_or(paths);
    let data = PathBuf::from(&effective.data);
    if check_directory(&data).is_err() {
        return report;
    }
    let mut registered = HashSet::new();
    if let Ok((context, locations)) = active
        && let Some(dataset) = locations.active_dataset_id
    {
        let store = Dataset {
            data: data.clone(),
            state: PathBuf::from(&effective.state),
            bootstrap,
            context_id: context.context_id,
            id: dataset.to_string(),
            local_id: String::new(),
            allow_http,
        };
        report.previous_registry_available =
            read_json::<Profiles>(&data.join("profiles.previous.json"))
                .is_ok_and(|previous| previous.validate(&store.id, allow_http).is_ok());
        if let Ok(profiles) = store.profiles() {
            report.registry_valid = true;
            for entry in &profiles.profiles {
                let relative = format!("{}/{}", entry.collection(), entry.id);
                let db = store.verify(entry);
                inspect(entry, db.as_ref().ok());
                if db.is_err() {
                    report.unavailable_spaces.push(relative.clone());
                }
                registered.insert(relative);
            }
        }
    }
    for collection in ["spaces", "recovery"] {
        let parent = data.join(collection);
        if check_directory(&parent).is_err() {
            continue;
        }
        let Ok(entries) = fs::read_dir(parent) else {
            continue;
        };
        for file in entries.take(256).flatten() {
            let Some(name) = file.file_name().into_string().ok().filter(|id| uuid(id)) else {
                continue;
            };
            let relative = format!("{collection}/{name}");
            if !registered.contains(&relative)
                && check_directory(&file.path()).is_ok()
                && file_exists(&file.path().join("notes.sqlite")).unwrap_or(false)
            {
                report.unregistered_spaces.push(relative);
            }
        }
    }
    report.unavailable_spaces.sort();
    report.unregistered_spaces.sort();
    report
}

impl Dataset {
    pub(crate) fn cli_summary_path(&self, profile: &Profile) -> PathBuf {
        self.state
            .join(format!("mxm-sync-{}-{}.json", self.id, profile.id))
    }
    pub(crate) fn open(
        paths: &StoragePaths,
        application_id: &str,
        allow_http: bool,
    ) -> Result<(Self, Registry, File)> {
        paths.initialize(application_id)?;
        let context = paths.read_context(application_id)?;
        let locations = paths.read_locations(&context)?;
        let effective = locations.paths();
        let data = PathBuf::from(&effective.data);
        let lockfile = data.join(".instance.lock");
        file_exists(&lockfile)?;
        let guard = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(lockfile)?;
        guard
            .try_lock()
            .map_err(|_| AppError::new("LOCAL_STORAGE_FAILED", "已有实例正在使用此数据目录"))?;
        let mut this = Self {
            data,
            state: PathBuf::from(&effective.state),
            bootstrap: paths.bootstrap(),
            context_id: context.context_id,
            id: String::new(),
            local_id: String::new(),
            allow_http,
        };
        let journal = this.bootstrap.join("dataset-init.json");
        let initializing = file_exists(&journal)? || locations.active_dataset_id.is_none();
        let cli = application_id == cli_bindings::APP;
        if initializing {
            let init = if file_exists(&journal)? {
                read_json::<Init>(&journal)?
            } else {
                this.check_empty_root()?;
                let init = Init {
                    operation_id: Uuid::new_v4(),
                    context_id: context.context_id,
                    dataset_id: Uuid::new_v4(),
                    local_id: Uuid::new_v4(),
                    created_at: timestamp(),
                };
                write_json(&journal, &init)?;
                init
            };
            this.finish_init(paths, &context, &init)?;
            if !cli {
                remove_journal(&journal)?;
            }
        }
        let committed = paths.read_locations(&context)?;
        let active = committed.active()?;
        if active.active_location.value() != effective.data {
            return Err(ownership());
        }
        this.id = active.dataset_id.to_string();
        let storage: Storage = read_json(&this.data.join("storage.json"))?;
        storage.validate_archive(&this.id)?;
        if storage.lifecycle != "active"
            || storage.location_generation != active.location_generation
        {
            return Err(ownership());
        }
        let journal = this.bootstrap.join("space-transaction.json");
        if file_exists(&journal)? {
            this.finish_change(&read_json(&journal)?)?;
            remove_journal(&journal)?;
        }
        let profiles = this.profiles()?;
        this.local_id = profiles
            .profiles
            .iter()
            .find(|p| p.kind == "local")
            .ok_or_else(ownership)?
            .id
            .clone();
        for entry in &profiles.profiles {
            this.verify(entry)?;
        }
        let mut registry = Registry {
            selected: this.local_id.clone(),
            profiles: profiles.profiles.iter().map(Entry::profile).collect(),
            logged_out: HashSet::new(),
            origins: profiles
                .profiles
                .into_iter()
                .filter_map(|p| p.recovery_origin.map(|origin| (p.id, origin)))
                .collect(),
            persistent_bindings: HashSet::new(),
        };
        if cli {
            registry = this
                .open_cli_state(registry, initializing)
                .map_err(|_| cli_bindings::invalid_state())?;
            if initializing {
                remove_journal(&this.bootstrap.join("dataset-init.json"))?;
            }
            return Ok((this, registry, guard));
        }
        let state = this.state.join("device-state.json");
        match read_json::<DeviceState>(&state) {
            Ok(value) => {
                let changed_dataset = value.selected_dataset_id.as_deref() != Some(&this.id);
                if let Some(valid) = this.device_projection(value, &registry) {
                    registry = valid;
                    if changed_dataset {
                        this.save_device(&registry)?;
                    }
                }
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => this.save_device(&registry)?,
            Err(_) => {} // Keep damage intact. No credentials are consulted without a verified file.
        }
        Ok((this, registry, guard))
    }

    /// Prepared destinations are verified without consulting credentials or device bindings.
    pub(crate) fn validate_location(
        data: &Path,
        bootstrap: &Path,
        context_id: Uuid,
        dataset_id: Uuid,
        generation: &str,
        allow_http: bool,
        quick_check: bool,
    ) -> Result<()> {
        check_directory(data)?;
        let dataset = Self {
            data: data.to_owned(),
            state: PathBuf::new(),
            bootstrap: bootstrap.to_owned(),
            context_id,
            id: dataset_id.to_string(),
            local_id: String::new(),
            allow_http,
        };
        let storage: Storage = read_json(&data.join("storage.json"))?;
        storage.validate_archive(&dataset.id)?;
        if storage.lifecycle != "active" || storage.location_generation != generation {
            return Err(ownership());
        }
        for entry in &dataset.profiles()?.profiles {
            let db = dataset.verify(entry)?;
            if quick_check {
                db.pragma_update(None, "cache_size", -2048)?;
                let result: String = db.query_row("PRAGMA quick_check(1)", [], |r| r.get(0))?;
                if result != "ok" {
                    return Err(ownership());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn update_generation(data: &Path, dataset: Uuid, generation: &str) -> Result<()> {
        let path = data.join("storage.json");
        let mut storage: Storage = read_json(&path)?;
        storage.validate_archive(&dataset.to_string())?;
        if storage.lifecycle != "active"
            || decimal(generation)
                != decimal(&storage.location_generation).and_then(|n| n.checked_add(1))
        {
            return Err(ownership());
        }
        storage.location_generation = generation.into();
        write_json(&path, &storage)?;
        Ok(())
    }

    pub(crate) fn retire_location(
        data: &Path,
        dataset: Uuid,
        generation: &str,
        operation: Uuid,
    ) -> Result<()> {
        check_directory(data)?;
        let path = data.join("storage.json");
        let mut storage: Storage = read_json(&path)?;
        storage.validate_archive(&dataset.to_string())?;
        if storage.location_generation != generation
            || storage.lifecycle == "retired" && storage.retired_by != Some(operation)
        {
            return Err(ownership());
        }
        if storage.retired_by.is_none() {
            storage.lifecycle = "retired".into();
            storage.retired_by = Some(operation);
            write_json(&path, &storage)?;
        }
        Ok(())
    }

    pub(crate) fn create_empty(
        data: &Path,
        bootstrap: &Path,
        context_id: Uuid,
        dataset_id: Uuid,
        allow_http: bool,
    ) -> Result<()> {
        let mut profile = Profile::local();
        profile.id = Uuid::new_v4().to_string();
        let dataset = Self {
            data: data.to_owned(),
            state: PathBuf::new(),
            bootstrap: bootstrap.to_owned(),
            context_id,
            id: dataset_id.to_string(),
            local_id: profile.id.clone(),
            allow_http,
        };
        dataset.check_empty_root()?;
        let entry = Entry::from_profile(&profile, None);
        dataset.prepare(&entry, None, None)?;
        let profiles = Profiles::new(dataset.id.clone(), vec![entry]);
        write_json(
            &data.join("storage.json"),
            &Self::header(dataset_id, timestamp()),
        )?;
        write_json(&data.join("profiles.previous.json"), &profiles)?;
        write_json(&data.join("profiles.json"), &profiles)?;
        Ok(())
    }

    pub(crate) fn id(&self) -> &str {
        &self.id
    }
    pub(crate) fn data(&self) -> &Path {
        &self.data
    }

    #[cfg(test)]
    pub(crate) fn add_fixture(&self, registry: &mut Registry, profile: Profile) {
        if profile.kind == "recovery" {
            registry.origins.insert(
                profile.id.clone(),
                RecoveryOrigin::server_epoch(self.id.clone(), profile.id.clone(), None),
            );
        }
        let entry = Entry::from_profile(&profile, registry.origins.get(&profile.id));
        self.prepare(&entry, None, None).unwrap();
        if profile.kind == "account" && profile.device_id.is_some() {
            registry.persistent_bindings.insert(profile.id.clone());
        }
        registry.profiles.push(profile);
        let profiles = Profiles::new(
            self.id.clone(),
            registry
                .profiles
                .iter()
                .map(|p| Entry::from_profile(p, registry.origins.get(&p.id)))
                .collect(),
        );
        profiles.validate(&self.id, self.allow_http).unwrap();
        write_json(&self.data.join("profiles.json"), &profiles).unwrap();
    }

    fn check_empty_root(&self) -> Result<()> {
        for file in fs::read_dir(&self.data)? {
            if !matches!(
                file?.file_name().to_str(),
                Some(".default-root.json" | ".instance.lock")
            ) {
                return Err(AppError::new(
                    "STORAGE_RECOVERY_REQUIRED",
                    "目录已有文件，请保全原件或选择新的数据位置",
                ));
            }
        }
        Ok(())
    }

    fn header(dataset_id: Uuid, created_at: String) -> Storage {
        Storage {
            document_type: "storage".into(),
            format_version: 1,
            dataset_id,
            layout_version: 1,
            created_at,
            location_generation: "1".into(),
            lifecycle: "active".into(),
            retired_by: None,
            restored_from: None,
            evidence: Vec::new(),
        }
    }

    fn finish_init(&mut self, paths: &StoragePaths, context: &Context, init: &Init) -> Result<()> {
        let location = paths.read_locations(context)?;
        if init.context_id != context.context_id
            || !valid_timestamp(&init.created_at)
            || [init.operation_id, init.dataset_id, init.local_id]
                .iter()
                .any(|id| !uuid(&id.to_string()))
            || location.active_dataset_id.is_some_and(|id| {
                id != init.dataset_id || location.last_operation_id != Some(init.operation_id)
            })
        {
            return Err(ownership());
        }
        self.id = init.dataset_id.to_string();
        let mut local = Profile::local();
        local.id = init.local_id.to_string();
        let entry = Entry::from_profile(&local, None);
        let profiles = Profiles::new(self.id.clone(), vec![entry.clone()]);
        let header = Self::header(init.dataset_id, init.created_at.clone());
        if location.active_dataset_id.is_some() {
            check_document(&self.data.join("storage.json"), &header)?;
            check_document(&self.data.join("profiles.json"), &profiles)?;
            self.verify(&entry)?;
            return Ok(());
        }
        self.prepare(&entry, None, None)?;
        initialize_document(&self.data.join("storage.json"), &header)?;
        initialize_document(&self.data.join("profiles.previous.json"), &profiles)?;
        initialize_document(&self.data.join("profiles.json"), &profiles)?;
        paths.commit_dataset(context, init.dataset_id, init.operation_id)?;
        Ok(())
    }

    fn profiles(&self) -> Result<Profiles> {
        let profiles: Profiles = read_json(&self.data.join("profiles.json"))?;
        profiles.validate(&self.id, self.allow_http)?;
        Ok(profiles)
    }

    #[cfg(test)]
    pub(crate) fn path(&self, profile: &Profile) -> PathBuf {
        self.space_dir(profile).join("notes.sqlite")
    }

    pub(crate) fn space_dir(&self, profile: &Profile) -> PathBuf {
        self.space_dir_for(&profile.kind, &profile.id)
    }

    pub(crate) fn space_dir_for(&self, kind: &str, profile: &str) -> PathBuf {
        self.directory(
            if kind == "recovery" {
                "recovery"
            } else {
                "spaces"
            },
            profile,
        )
    }

    fn directory(&self, collection: &str, profile: &str) -> PathBuf {
        self.data.join(collection).join(profile)
    }

    fn prepare(&self, entry: &Entry, epoch: Option<&str>, source: Option<&Entry>) -> Result<()> {
        let parent = self.data.join(entry.collection());
        private_directory(&parent)?;
        let destination = parent.join(&entry.id);
        match fs::symlink_metadata(&destination) {
            Ok(_) => {
                let db = self.verify(entry)?;
                if epoch.is_some() && db::get_state(&db, "epoch")?.as_deref() != epoch {
                    return Err(ownership());
                }
                return Ok(());
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        let mut builder = tempfile::Builder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            builder.permissions(fs::Permissions::from_mode(0o700));
        }
        let staging = builder.prefix(".prepare-").tempdir_in(&parent)?;
        check_directory(staging.path())?;
        let output = staging.path().join("notes.sqlite");
        let attachments = staging.path().join("attachments");
        private_directory(&attachments)?;
        if let Some(source) = source {
            // Publish a consistent copy, keeping the prior account database untouched.
            let db = self.verify(source)?;
            db.backup(
                rusqlite::MAIN_DB,
                &output,
                None::<fn(rusqlite::backup::Progress)>,
            )?;
            self.copy_attachments(source, &db, &attachments)?;
        }
        {
            let mut db = db::open(&output)?;
            let tx = db.transaction()?;
            if source.is_some() {
                tx.execute("DELETE FROM storage_identity", [])?;
            }
            let origin = entry.recovery_origin.as_ref();
            let revision = if origin.is_some() { "2" } else { "1" };
            tx.execute(
                "INSERT INTO storage_identity VALUES(1,?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![
                    self.id,
                    entry.id,
                    entry.kind,
                    entry.server_url,
                    entry.user_id,
                    entry.username,
                    revision,
                    origin.map(|o| &o.dataset_id),
                    origin.map(|o| &o.profile_id)
                ],
            )?;
            if let Some(epoch) = epoch {
                db::set_state(&tx, "epoch", epoch)?;
                if source.is_none() && entry.kind == "account" {
                    db::set_state(&tx, "bootstrap", "pending")?;
                }
            }
            tx.commit()?;
            db.execute_batch("PRAGMA wal_checkpoint(TRUNCATE)")?;
        }
        OpenOptions::new().write(true).open(&output)?.sync_all()?;
        sync_directory(&attachments)?;
        sync_directory(staging.path())?;
        fs::rename(staging.path(), &destination)?;
        sync_directory(&parent)?;
        self.verify(entry)?;
        Ok(())
    }

    fn copy_attachments(&self, source: &Entry, db: &Connection, destination: &Path) -> Result<()> {
        crate::attachments::preserve_space_files(
            db,
            &self.directory(source.collection(), &source.id),
            destination,
        )
    }

    fn verify(&self, entry: &Entry) -> Result<Connection> {
        self.open_entry(entry, true)
    }

    fn open_entry(&self, entry: &Entry, read_only: bool) -> Result<Connection> {
        if entry.kind == "account" && self.is_retired(&entry.id)? {
            return Err(ownership());
        }
        let directory = self.directory(entry.collection(), &entry.id);
        check_directory(&self.data)?;
        check_directory(directory.parent().ok_or_else(ownership)?)?;
        check_directory(&directory)?;
        check_directory(&directory.join("attachments"))?;
        // The managed leaves were checked above. Resolve OS-owned base aliases
        // (including Android /data/user) before SQLite's no-follow open.
        let path = directory.canonicalize()?.join("notes.sqlite");
        check_db_files(&path)?;
        db::open_existing(&path, read_only, |db| verify_identity(db, &self.id, entry))
    }

    pub(crate) fn open_db(&self, profile: &Profile) -> Result<Connection> {
        self.require_committed_registry()?;
        let entry = if profile.kind == "recovery" {
            self.profiles()?.entry(&profile.id)?.clone()
        } else {
            Entry::from_profile(profile, None)
        };
        if entry.kind != profile.kind {
            return Err(ownership());
        }
        self.open_entry(&entry, entry.kind == "recovery")
    }

    pub(crate) fn verify_session(&self, profile: &Profile) -> Result<()> {
        self.require_committed_registry()?;
        let current = self.profiles()?;
        let entry = current.entry(&profile.id)?;
        if entry.kind != "account"
            || entry.server_url != profile.server_url
            || entry.user_id != profile.user_id
            || entry.username != profile.username
        {
            return Err(ownership());
        }
        self.verify(entry)?;
        Ok(())
    }

    fn require_committed_registry(&self) -> Result<()> {
        if file_exists(&self.bootstrap.join("space-transaction.json"))? {
            return Err(AppError::new(
                "STORAGE_RECOVERY_REQUIRED",
                "空间登记需要恢复，请重启应用并保留原文件",
            ));
        }
        let locations: Locations = read_json(&self.bootstrap.join("locations.json"))?;
        let active = locations.active()?;
        if locations.context_id != self.context_id
            || active.dataset_id.to_string() != self.id
            || Path::new(active.active_location.value()) != self.data
        {
            return Err(ownership());
        }
        Ok(())
    }

    fn is_retired(&self, id: &str) -> io::Result<bool> {
        let root = self.bootstrap.join("retired-spaces");
        match check_directory(&root) {
            Ok(()) => file_exists(&root.join(format!("{id}.json"))),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(e),
        }
    }

    fn mark_retired(&self, tx: &SpaceTransaction) -> Result<()> {
        for original in &tx.before.profiles {
            let replacement = tx.after.entry(&original.id)?;
            if original.kind != "account" || replacement.kind != "recovery" {
                continue;
            }
            let root = self.bootstrap.join("retired-spaces");
            private_directory(&root)?;
            initialize_document(
                &root.join(format!("{}.json", original.id)),
                &replacement.recovery_origin,
            )?;
        }
        Ok(())
    }

    pub(crate) fn change_profiles(
        &self,
        registry: &Registry,
        new: &Registry,
        preparations: &[(&str, Option<&str>)],
    ) -> Result<()> {
        let before = Profiles::new(
            self.id.clone(),
            registry
                .profiles
                .iter()
                .map(|p| Entry::from_profile(p, registry.origins.get(&p.id)))
                .collect(),
        );
        let after = Profiles::new(
            self.id.clone(),
            new.profiles
                .iter()
                .map(|p| Entry::from_profile(p, new.origins.get(&p.id)))
                .collect(),
        );
        let tx = SpaceTransaction {
            context_id: self.context_id,
            before,
            after,
            additions: preparations
                .iter()
                .map(|(p, epoch)| Preparation {
                    profile_id: (*p).into(),
                    epoch: epoch.map(str::to_owned),
                })
                .collect(),
        };
        let journal = self.bootstrap.join("space-transaction.json");
        if file_exists(&journal)? || self.profiles()? != tx.before {
            return Err(ownership());
        }
        self.validate_change(&tx)?;
        for item in &tx.additions {
            let entry = tx.after.entry(&item.profile_id)?;
            let path = self.directory(entry.collection(), &entry.id);
            if !matches!(fs::symlink_metadata(path), Err(e) if e.kind() == io::ErrorKind::NotFound)
            {
                return Err(ownership());
            }
        }
        write_json(&journal, &tx)?;
        self.finish_change(&tx)?;
        remove_journal(&journal)?;
        Ok(())
    }

    fn validate_change(&self, tx: &SpaceTransaction) -> Result<()> {
        tx.before.validate(&self.id, self.allow_http)?;
        tx.after.validate(&self.id, self.allow_http)?;
        if tx.context_id != self.context_id
            || !(1..=2).contains(&tx.additions.len())
            || tx.after.profiles.len() != tx.before.profiles.len() + 1
        {
            return Err(ownership());
        }
        let planned: HashMap<_, _> = tx
            .additions
            .iter()
            .map(|p| (p.profile_id.as_str(), p))
            .collect();
        if planned.len() != tx.additions.len() {
            return Err(ownership());
        }
        for old in &tx.before.profiles {
            let next = tx.after.entry(&old.id)?;
            if next != old {
                let origin = next.recovery_origin.as_ref().ok_or_else(ownership)?;
                if old.kind != "account"
                    || next.kind != "recovery"
                    || old.server_url != next.server_url
                    || old.user_id != next.user_id
                    || old.username != next.username
                    || origin.dataset_id != self.id
                    || origin.profile_id != old.id
                    || origin.kind != "account"
                    || origin.reason != "server_epoch"
                    || planned
                        .get(old.id.as_str())
                        .is_none_or(|prep| prep.epoch.is_some())
                {
                    return Err(ownership());
                }
            } else if planned.contains_key(old.id.as_str()) {
                return Err(ownership());
            }
        }
        for new in &tx.after.profiles {
            if tx.before.entry(&new.id).is_err()
                && (new.kind != "account"
                    || planned
                        .get(new.id.as_str())
                        .is_none_or(|prep| !prep.epoch.as_deref().is_some_and(uuid)))
            {
                return Err(ownership());
            }
        }
        for item in &tx.additions {
            tx.after.entry(&item.profile_id)?;
        }
        Ok(())
    }

    fn finish_change(&self, tx: &SpaceTransaction) -> Result<()> {
        self.validate_change(tx)?;
        let current = self.profiles()?;
        if current == tx.after {
            for entry in &current.profiles {
                self.verify(entry)?;
            }
            return self.mark_retired(tx);
        }
        if current != tx.before {
            return Err(ownership());
        }
        for entry in &tx.before.profiles {
            self.verify(entry)?;
        }
        for item in &tx.additions {
            let entry = tx.after.entry(&item.profile_id)?;
            let source = if entry.kind == "recovery" {
                Some(tx.before.entry(&entry.id)?)
            } else {
                None
            };
            self.prepare(entry, item.epoch.as_deref(), source)?;
        }
        write_json(&self.data.join("profiles.previous.json"), &tx.before)?;
        write_json(&self.data.join("profiles.json"), &tx.after)?;
        self.mark_retired(tx)
    }

    pub(crate) fn credential_key(&self, profile: &Profile) -> Option<String> {
        Some(format!(
            "{}:{}:{}:{}",
            self.context_id,
            self.id,
            profile.id,
            profile.device_id.as_deref()?
        ))
    }

    fn device_projection(&self, state: DeviceState, registry: &Registry) -> Option<Registry> {
        if state.document_type != "device_state"
            || state.format_version != 1
            || state.context_id != self.context_id
            || decimal(&state.revision).is_none()
            || state
                .selected_dataset_id
                .as_deref()
                .is_some_and(|id| !uuid(id))
            || state.selections.len() > 128
            || state.bindings.len() > 16384
        {
            return None;
        }
        let mut selected_datasets = HashSet::new();
        if state.selections.iter().any(|selection| {
            !uuid(&selection.dataset_id)
                || !uuid(&selection.profile_id)
                || !selected_datasets.insert(&selection.dataset_id)
        }) {
            return None;
        }
        let selection = state
            .selections
            .iter()
            .find(|entry| entry.dataset_id == self.id)
            .map_or(&self.local_id, |entry| &entry.profile_id);
        if registry
            .profiles
            .iter()
            .all(|profile| &profile.id != selection)
        {
            return None;
        }
        let mut updated = registry.clone();
        updated.logged_out.clear();
        updated.persistent_bindings.clear();
        for profile in &mut updated.profiles {
            profile.device_id = None;
        }
        let mut ids = HashSet::new();
        for binding in state
            .bindings
            .into_iter()
            .filter(|binding| binding.dataset_id == self.id)
        {
            if !ids.insert(binding.profile_id.clone()) || !uuid(&binding.device_id) {
                return None;
            }
            let profile = updated
                .profiles
                .iter_mut()
                .find(|p| p.id == binding.profile_id)?;
            if profile.kind == "recovery"
                && updated.origins.get(&profile.id).is_some_and(|origin| {
                    origin.reason == "server_epoch"
                        && origin.dataset_id == self.id
                        && origin.profile_id == profile.id
                })
            {
                // A crash after profiles commit may leave one retired account binding.
                continue;
            }
            if profile.kind != "account" {
                return None;
            }
            profile.device_id = Some(binding.device_id);
            if binding.logged_out || binding.credential_ref.is_none() {
                if binding.credential_ref.is_some() {
                    return None;
                }
                updated.logged_out.insert(profile.id.clone());
            } else {
                if binding.credential_ref != self.credential_key(profile) {
                    return None;
                }
                updated.persistent_bindings.insert(profile.id.clone());
            }
        }
        updated.selected.clone_from(selection);
        Some(updated)
    }

    pub(crate) fn save_device(&self, registry: &Registry) -> Result<()> {
        write_json(
            &self.state.join("device-state.json"),
            &self.next_device(registry)?,
        )?;
        Ok(())
    }

    fn next_device(&self, registry: &Registry) -> Result<DeviceState> {
        let path = self.state.join("device-state.json");
        let existing = file_exists(&path)?;
        let old = read_json::<DeviceState>(&path)
            .ok()
            .filter(|state| self.device_projection(state.clone(), registry).is_some());
        if existing && old.is_none() {
            let snapshot = self
                .state
                .join(format!("device-state-invalid-{}.json", Uuid::new_v4()));
            let source = crate::attachments::open_input(&path)?;
            if source.metadata()?.len() > 16 * 1024 * 1024 {
                return Err(invalid().into());
            }
            let mut input = source.take(16 * 1024 * 1024 + 1);
            let mut kept = tempfile::NamedTempFile::new_in(&self.state)?;
            if io::copy(&mut input, &mut kept)? > 16 * 1024 * 1024 {
                return Err(invalid().into());
            }
            kept.as_file().sync_all()?;
            kept.persist_noclobber(snapshot)
                .map_err(|error| error.error)?;
            sync_directory(&self.state)?;
        }
        let revision = old
            .as_ref()
            .and_then(|s| decimal(&s.revision))
            .unwrap_or(0)
            .checked_add(1)
            .ok_or_else(ownership)?;
        let (mut selections, mut bindings) = old.map_or_else(
            || (vec![], vec![]),
            |state| (state.selections, state.bindings),
        );
        selections.retain(|selection| selection.dataset_id != self.id);
        selections.push(Selection {
            dataset_id: self.id.clone(),
            profile_id: registry.selected.clone(),
        });
        bindings.retain(|binding| binding.dataset_id != self.id);
        bindings.extend(
            registry
                .profiles
                .iter()
                .filter(|p| p.kind == "account")
                .filter_map(|p| {
                    p.device_id.as_ref().map(|device| Binding {
                        dataset_id: self.id.clone(),
                        profile_id: p.id.clone(),
                        device_id: device.clone(),
                        logged_out: registry.logged_out.contains(&p.id),
                        credential_ref: if !registry.logged_out.contains(&p.id)
                            && registry.persistent_bindings.contains(&p.id)
                        {
                            self.credential_key(p)
                        } else {
                            None
                        },
                    })
                }),
        );
        Ok(DeviceState {
            document_type: "device_state".into(),
            format_version: 1,
            context_id: self.context_id,
            revision: revision.to_string(),
            selected_dataset_id: Some(self.id.clone()),
            selections,
            bindings,
        })
    }
}

use std::io::Read;

fn decimal(value: &str) -> Option<u64> {
    value.parse::<u64>().ok().filter(|n| n.to_string() == value)
}

fn check_db_files(path: &Path) -> Result<()> {
    if !file_exists(path)? {
        return Err(ownership());
    }
    let parent = path.parent().ok_or_else(ownership)?;
    for name in [
        "notes.sqlite-wal",
        "notes.sqlite-shm",
        "notes.sqlite-journal",
    ] {
        let sidecar = parent.join(name);
        #[cfg(windows)]
        check_windows_sidecar(|| file_exists(&sidecar))?;
        #[cfg(not(windows))]
        file_exists(&sidecar)?;
    }
    Ok(())
}

// The last SQLite connection can be unlinking a WAL/SHM file just as
// symlink_metadata opens it. Windows can report access denied in this gap.
// Recheck only these optional files, never accept a failed check as absence.
#[cfg(any(windows, test))]
fn check_windows_sidecar(mut check: impl FnMut() -> io::Result<bool>) -> io::Result<()> {
    let mut delays = [1, 4, 12].into_iter();
    loop {
        match check() {
            Ok(_) => return Ok(()),
            Err(e) if matches!(e.raw_os_error(), Some(5 | 32 | 33)) => {
                let Some(ms) = delays.next() else {
                    return Err(e);
                };
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
            Err(e) => return Err(e),
        }
    }
}

pub(crate) fn verify_identity(db: &Connection, dataset: &str, entry: &Entry) -> Result<()> {
    use rusqlite::types::Value;
    let expected = [
        Value::from(dataset.to_owned()),
        Value::from(entry.id.clone()),
        Value::from(entry.kind.clone()),
        entry.server_url.clone().map_or(Value::Null, Value::from),
        entry.user_id.clone().map_or(Value::Null, Value::from),
        entry.username.clone().map_or(Value::Null, Value::from),
        Value::from(if entry.recovery_origin.is_some() {
            "2".to_owned()
        } else {
            "1".to_owned()
        }),
        entry
            .recovery_origin
            .as_ref()
            .map_or(Value::Null, |o| Value::from(o.dataset_id.clone())),
        entry
            .recovery_origin
            .as_ref()
            .map_or(Value::Null, |o| Value::from(o.profile_id.clone())),
    ];
    let actual = db.query_row(
        "SELECT dataset_id,profile_id,kind,server_url,user_id,username,identity_revision,source_dataset_id,source_profile_id
         FROM storage_identity WHERE singleton=1 AND (SELECT count(*) FROM storage_identity)=1",
        [], |row| Ok((0..9).map(|i| row.get::<_, Value>(i)).collect::<rusqlite::Result<Vec<_>>>())
    ).optional().map_err(|_| ownership())?.transpose().map_err(|_| ownership())?;
    if actual.as_deref() != Some(&expected) {
        return Err(ownership());
    }
    Ok(())
}

fn initialize_document<T: for<'de> Deserialize<'de> + Serialize + PartialEq>(
    path: &Path,
    expected: &T,
) -> io::Result<()> {
    if file_exists(path)? {
        check_document(path, expected)
    } else {
        write_json(path, expected)
    }
}

fn check_document<T: for<'de> Deserialize<'de> + PartialEq>(
    path: &Path,
    expected: &T,
) -> io::Result<()> {
    if &read_json::<T>(path)? == expected {
        Ok(())
    } else {
        Err(invalid())
    }
}

fn remove_journal(path: &Path) -> io::Result<()> {
    fs::remove_file(path)?;
    sync_directory(path.parent().ok_or_else(invalid)?)
}

fn sync_directory(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    return File::open(path)?.sync_all();
    #[cfg(not(unix))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{APPLICATION_ID, storage_paths::fixture_paths};

    fn open(paths: &StoragePaths) -> (Dataset, Registry, File) {
        Dataset::open(paths, APPLICATION_ID, true).unwrap()
    }

    #[test]
    fn windows_sidecar_rechecks_only_delete_and_sharing_races() {
        for (code, present) in [(5, false), (32, true), (33, false)] {
            let mut results = [Err(io::Error::from_raw_os_error(code)), Ok(present)].into_iter();
            check_windows_sidecar(|| results.next().unwrap()).unwrap();
            assert!(results.next().is_none());
        }
        let mut calls = 0;
        let error = check_windows_sidecar(|| {
            calls += 1;
            Err(io::Error::from_raw_os_error(5))
        })
        .unwrap_err();
        assert_eq!((calls, error.raw_os_error()), (4, Some(5)));
        let mut results = [Err(io::Error::from_raw_os_error(5)), Err(invalid())].into_iter();
        let error = check_windows_sidecar(|| results.next().unwrap()).unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[test]
    fn sidecars_are_optional_but_must_be_regular_files_and_main_is_required() {
        let temp = tempfile::tempdir().unwrap();
        let path = temp.path().join("notes.sqlite");
        assert!(check_db_files(&path).is_err());
        File::create(&path).unwrap();
        check_db_files(&path).unwrap();
        for suffix in ["wal", "shm", "journal"] {
            let sidecar = temp.path().join(format!("notes.sqlite-{suffix}"));
            fs::create_dir(&sidecar).unwrap();
            assert!(check_db_files(&path).is_err());
            fs::remove_dir(&sidecar).unwrap();
            File::create(&sidecar).unwrap();
            check_db_files(&path).unwrap();
        }
    }

    fn account(label: &str, url: &str) -> Profile {
        Profile {
            id: model::id(),
            kind: "account".into(),
            label: label.into(),
            server_url: Some(url.into()),
            user_id: Some(model::id()),
            username: Some("tester".into()),
            device_id: Some(model::id()),
            read_only: false,
        }
    }

    #[test]
    fn interrupted_first_dataset_opens_same_local_space_and_preserves_anchor() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        paths.initialize(APPLICATION_ID).unwrap();
        let context = paths.read_context(APPLICATION_ID).unwrap();
        let init = Init {
            operation_id: Uuid::new_v4(),
            context_id: context.context_id,
            dataset_id: Uuid::new_v4(),
            local_id: Uuid::new_v4(),
            created_at: timestamp(),
        };
        let journal = paths.bootstrap().join("dataset-init.json");
        let anchor_path = paths.bootstrap().join("replay-anchor.json");
        let anchor = fs::read(&anchor_path).unwrap();
        write_json(&journal, &init).unwrap();
        let interrupted = Dataset {
            data: PathBuf::from(&paths.data),
            state: PathBuf::from(&paths.state),
            bootstrap: paths.bootstrap(),
            context_id: context.context_id,
            id: init.dataset_id.to_string(),
            local_id: init.local_id.to_string(),
            allow_http: true,
        };
        let entry = Entry::from_profile(
            &Profile {
                id: init.local_id.to_string(),
                ..Profile::local()
            },
            None,
        );
        interrupted.prepare(&entry, None, None).unwrap();
        let header = Dataset::header(init.dataset_id, init.created_at.clone());
        write_json(&interrupted.data.join("storage.json"), &header).unwrap();
        let (dataset, registry, lock) = open(&paths);
        assert_eq!(registry.selected, init.local_id.to_string());
        let locations = paths.read_locations(&context).unwrap();
        assert_eq!(locations.active_dataset_id, Some(init.dataset_id));
        assert_eq!(locations.last_operation_id, Some(init.operation_id));
        assert_eq!(locations.revision, "1");
        assert!(!journal.exists());
        assert!(dataset.path(&registry.profiles[0]).is_file());
        assert_eq!(anchor, fs::read(anchor_path).unwrap());
        drop(lock);

        // The active locations revision and operation survive a crash after publish.
        write_json(&journal, &init).unwrap();
        let (_dataset, registry, _lock) = open(&paths);
        assert_eq!(registry.selected, init.local_id.to_string());
        assert!(!journal.exists());
    }

    #[test]
    fn account_scope_replays_after_profile_publish_without_reusing_retired_binding() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, guard) = open(&paths);
        let old = account("original", "https://one.invalid");
        let other = account("other", "https://two.invalid");
        dataset.add_fixture(&mut registry, old.clone());
        dataset.add_fixture(&mut registry, other.clone());
        registry.selected.clone_from(&old.id);
        dataset.save_device(&registry).unwrap();
        let before = dataset.profiles().unwrap();
        let mut copy = old.clone();
        copy.kind = "recovery".into();
        copy.read_only = true;
        let previous = model::id();
        let origin = RecoveryOrigin::server_epoch(
            dataset.id.clone(),
            old.id.clone(),
            Some(previous.clone()),
        );
        let source = dataset.open_db(&old).unwrap();
        db::set_state(&source, "epoch", &previous).unwrap();
        db::set_state(&source, "preserved_test", "present").unwrap();
        drop(source);

        let fresh = Profile {
            id: model::id(),
            ..old.clone()
        };
        let mut after = before.clone();
        *after.profiles.iter_mut().find(|p| p.id == old.id).unwrap() =
            Entry::from_profile(&copy, Some(&origin));
        after.profiles.push(Entry::from_profile(&fresh, None));
        let tx = SpaceTransaction {
            context_id: dataset.context_id,
            before,
            after,
            additions: vec![
                Preparation {
                    profile_id: old.id.clone(),
                    epoch: None,
                },
                Preparation {
                    profile_id: fresh.id.clone(),
                    epoch: Some(model::id()),
                },
            ],
        };
        let journal = dataset.bootstrap.join("space-transaction.json");
        write_json(&journal, &tx).unwrap();
        let recovery = tx.after.entry(&old.id).unwrap();
        dataset
            .prepare(recovery, None, Some(tx.before.entry(&old.id).unwrap()))
            .unwrap();
        drop(guard);

        let (dataset, registry, guard) = open(&paths);
        assert!(dataset.verify_session(&old).is_err());
        assert!(dataset.path(&old).exists()); // Original account remains a candidate, never an active account.
        let database = dataset.open_db(&copy).unwrap();
        assert_eq!(
            db::get_state(&database, "preserved_test")
                .unwrap()
                .as_deref(),
            Some("present")
        );
        assert!(db::set_state(&database, "preserved_test", "mutable").is_err());
        assert!(
            registry
                .profiles
                .iter()
                .find(|p| p.id == fresh.id)
                .unwrap()
                .device_id
                .is_none()
        );
        assert_eq!(
            registry
                .profiles
                .iter()
                .find(|p| p.id == other.id)
                .unwrap()
                .device_id,
            other.device_id
        );
        drop(database);
        drop(guard);

        write_json(&journal, &tx).unwrap();
        let (dataset, registry, guard) = open(&paths);
        assert_eq!(registry.profiles.len(), 4);
        assert!(!journal.exists());
        drop(guard);
        write_json(&dataset.data.join("profiles.json"), &tx.before).unwrap();
        assert!(Dataset::open(&paths, APPLICATION_ID, true).is_err());
        assert!(dataset.path(&old).exists());
    }

    #[test]
    fn manual_label_edits_are_safe_but_a_changed_account_cannot_open_or_authorize() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, guard) = open(&paths);
        let account = account("original", "https://one.invalid");
        dataset.add_fixture(&mut registry, account.clone());
        let target = dataset.data.join("profiles.json");
        let mut document = dataset.profiles().unwrap();
        let entry = document
            .profiles
            .iter_mut()
            .find(|p| p.id == account.id)
            .unwrap();
        entry.label = "新的显示名称".into();
        write_json(&target, &document).unwrap();
        drop(guard);
        let (dataset, reopened, guard) = open(&paths);
        assert!(reopened.profiles.iter().any(|p| p.label == "新的显示名称"));
        dataset.verify_session(&account).unwrap();

        let entry = document
            .profiles
            .iter_mut()
            .find(|p| p.id == account.id)
            .unwrap();
        let before = fs::read(dataset.path(&account)).unwrap();
        entry.server_url = Some("https://two.invalid".into());
        write_json(&target, &document).unwrap();
        assert!(dataset.verify_session(&account).is_err());
        drop(guard);
        assert!(Dataset::open(&paths, APPLICATION_ID, true).is_err());
        assert_eq!(before, fs::read(dataset.path(&account)).unwrap());
    }

    #[test]
    fn diagnostics_preserve_damaged_profiles_and_list_only_unregistered_candidates() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, _, guard) = open(&paths);
        let orphan = model::id();
        let directory = dataset.directory("spaces", &orphan);
        private_directory(&directory).unwrap();
        fs::write(directory.join("notes.sqlite"), b"untrusted bytes").unwrap();
        let report = inspect_storage(paths.clone(), APPLICATION_ID.into(), true);
        assert!(report.registry_valid);
        assert_eq!(report.unregistered_spaces, [format!("spaces/{orphan}")]);
        let invalid = b"{\"document_type\":\"profiles\"}";
        fs::write(dataset.data.join("profiles.json"), invalid).unwrap();
        drop(guard);
        assert!(Dataset::open(&paths, APPLICATION_ID, true).is_err());
        let report = inspect_storage(paths.clone(), APPLICATION_ID.into(), true);
        assert!(!report.registry_valid);
        assert!(report.previous_registry_available);
        assert_eq!(
            fs::read(dataset.data.join("profiles.json")).unwrap(),
            invalid
        );
    }
}
