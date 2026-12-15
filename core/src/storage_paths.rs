//! Default private roots and the fixed bootstrap for native clients.

use crate::CoreError;
use chrono::{SecondsFormat, Utc};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::collections::HashSet;
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Component, Path, PathBuf},
};
use uuid::Uuid;

#[cfg(windows)]
pub(crate) mod windows;

/// Stable product identity used by release packages and the signed update catalog.
pub const APPLICATION_ID: &str = "site.djhx.memo";

/// Platform-resolved private directories. The bootstrap stays under the default state root.
#[derive(Clone, Debug, Eq, PartialEq, uniffi::Record)]
pub struct StoragePaths {
    /// Active note storage.
    pub data: String,
    /// User preferences.
    pub config: String,
    /// Ordinary state.
    pub state: String,
    /// Rebuildable files.
    pub cache: String,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Context {
    document_type: String,
    format_version: u32,
    pub(crate) context_id: Uuid,
    application_id: String,
    channel: String,
    created_at: String,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub(crate) enum Location {
    Native { path: String },
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct Locations {
    document_type: String,
    format_version: u32,
    pub(crate) context_id: Uuid,
    pub(crate) revision: String,
    pub(crate) data: Location,
    pub(crate) config: Location,
    pub(crate) state: Location,
    pub(crate) cache: Location,
    pub(crate) active_dataset_id: Option<Uuid>,
    pub(crate) datasets: Vec<DatasetEntry>,
    pub(crate) last_operation_id: Option<Uuid>,
}

#[derive(Clone, Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
pub(crate) struct DatasetEntry {
    pub(crate) dataset_id: Uuid,
    pub(crate) active_location: Location,
    pub(crate) location_generation: String,
    pub(crate) last_transaction_id: Option<Uuid>,
    pub(crate) retired_locations: Vec<Location>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DefaultRootBinding {
    context_id: Uuid,
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct ReplayAnchor {
    document_type: String,
    format_version: u32,
    context_id: Uuid,
    application_id: String,
    channel: String,
    phase: String,
    sequence: String,
    pub(crate) digest: Option<String>,
    accepted_at: Option<String>,
}

impl ReplayAnchor {
    fn new(context: &Context, sequence: u64, digest: Option<String>) -> Self {
        Self {
            document_type: "replay_anchor".into(),
            format_version: 1,
            context_id: context.context_id,
            application_id: context.application_id.clone(),
            channel: "stable".into(),
            phase: if sequence > 0 {
                "ready"
            } else {
                "uninitialized"
            }
            .into(),
            sequence: sequence.to_string(),
            accepted_at: digest.as_ref().map(|_| timestamp()),
            digest,
        }
    }

    pub(crate) fn sequence(&self, context: &Context) -> io::Result<u64> {
        let sequence: u64 = self.sequence.parse().map_err(|_| invalid())?;
        let digest = self.digest.as_deref();
        let semantic = if sequence == 0 {
            self.phase == "uninitialized" && digest.is_none() && self.accepted_at.is_none()
        } else {
            self.phase == "ready"
                && digest.is_some_and(|s| {
                    s.len() == 64
                        && s.bytes()
                            .all(|c| c.is_ascii_digit() || (b'a'..=b'f').contains(&c))
                })
                && self.accepted_at.as_deref().is_some_and(valid_timestamp)
        };
        if self.document_type != "replay_anchor"
            || self.format_version != 1
            || self.context_id != context.context_id
            || self.application_id != context.application_id
            || self.channel != context.channel
            || sequence.to_string() != self.sequence
            || !semantic
        {
            return Err(invalid());
        }
        Ok(sequence)
    }

    pub(crate) fn advance(
        path: &Path,
        context: &Context,
        sequence: u64,
        digest: &str,
    ) -> io::Result<()> {
        let old: Self = read_json(path)?;
        let previous = old.sequence(context)?;
        if sequence < previous || sequence == previous && old.digest.as_deref() != Some(digest) {
            return Err(invalid());
        }
        if sequence == previous {
            return Ok(());
        }
        let next = Self::new(context, sequence, Some(digest.into()));
        next.sequence(context)?;
        write_json(path, &next)
    }
}

pub(crate) fn timestamp() -> String {
    Utc::now().to_rfc3339_opts(SecondsFormat::Millis, true)
}

pub(crate) fn valid_timestamp(value: &str) -> bool {
    chrono::DateTime::parse_from_rfc3339(value).is_ok_and(|t| {
        t.with_timezone(&Utc)
            .to_rfc3339_opts(SecondsFormat::Millis, true)
            == value
    })
}

pub(crate) fn invalid() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid native storage")
}

pub(crate) fn linked(meta: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        // FILE_ATTRIBUTE_REPARSE_POINT also covers junctions.
        meta.file_attributes() & 0x400 != 0
    }
    #[cfg(not(windows))]
    meta.file_type().is_symlink()
}

/// Creates a private app-owned directory and rejects links at the managed path.
pub fn private_directory(path: &Path) -> io::Result<()> {
    if !path.is_absolute()
        || path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
    {
        return Err(invalid());
    }
    match fs::symlink_metadata(path) {
        Ok(meta) if !linked(&meta) && meta.is_dir() => {}
        Ok(_) => return Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::DirBuilderExt;
                fs::DirBuilder::new().mode(0o700).create(path)?;
            }
            #[cfg(windows)]
            windows::create(path)?;
            #[cfg(not(any(unix, windows)))]
            fs::create_dir(path)?;
        }
        Err(error) => return Err(error),
    }
    check_private_directory(path)
}

pub(crate) fn check_private_directory(path: &Path) -> io::Result<()> {
    let meta = fs::symlink_metadata(path)?;
    if !meta.is_dir() || linked(&meta) {
        return Err(invalid());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if meta.permissions().mode() & 0o077 != 0 {
            return Err(invalid());
        }
    }
    #[cfg(windows)]
    windows::check(path)?;
    Ok(())
}

pub(crate) fn file_exists(path: &Path) -> io::Result<bool> {
    match fs::symlink_metadata(path) {
        Ok(meta) if meta.is_file() && !linked(&meta) => Ok(true),
        Ok(_) => Err(invalid()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(false),
        Err(error) => Err(error),
    }
}

pub(crate) fn read_json<T: DeserializeOwned>(path: &Path) -> io::Result<T> {
    if !file_exists(path)? {
        return Err(io::ErrorKind::NotFound.into());
    }
    let limit = match path.file_name().and_then(|name| name.to_str()) {
        Some("locations.json" | "profiles.json" | "profiles.previous.json" | "storage.json") => {
            4 * 1024 * 1024
        }
        Some("space-transaction.json" | "location-transaction.json") => 8 * 1024 * 1024,
        Some("device-state.json") => 16 * 1024 * 1024,
        Some("mxm-bindings.json") => 48 * 1024 * 1024,
        _ => 64 * 1024,
    };
    let mut bytes = Vec::new();
    File::open(path)?.take(limit + 1).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(invalid());
    }
    serde_json::from_slice(&bytes).map_err(io::Error::other)
}

pub(crate) fn write_json(path: &Path, value: &impl Serialize) -> io::Result<()> {
    let parent = path.parent().ok_or_else(invalid)?;
    file_exists(path)?;
    let mut staging = tempfile::NamedTempFile::new_in(parent)?;
    serde_json::to_writer_pretty(&mut staging, value).map_err(io::Error::other)?;
    staging.write_all(b"\n")?;
    staging.as_file().sync_all()?;
    #[cfg(windows)]
    windows::atomic_replace(staging.into_temp_path(), path)?;
    #[cfg(not(windows))]
    staging.persist(path)?;
    #[cfg(unix)]
    File::open(parent)?.sync_all()?;
    Ok(())
}

impl StoragePaths {
    pub(crate) fn bootstrap(&self) -> PathBuf {
        Path::new(&self.state).join("bootstrap")
    }

    fn locations(&self, context_id: Uuid) -> Locations {
        let native = |path: &String| Location::Native { path: path.clone() };
        Locations {
            document_type: "locations".into(),
            format_version: 1,
            context_id,
            revision: "0".into(),
            data: native(&self.data),
            config: native(&self.config),
            state: native(&self.state),
            cache: native(&self.cache),
            active_dataset_id: None,
            datasets: vec![],
            last_operation_id: None,
        }
    }

    pub(crate) fn read_context(&self, application_id: &str) -> io::Result<Context> {
        let context: Context = read_json(&self.bootstrap().join("context.json"))?;
        if context.document_type != "context"
            || context.format_version != 1
            || context.context_id.get_version_num() != 4
            || context.application_id != application_id
            || context.channel != "stable"
            || !valid_timestamp(&context.created_at)
        {
            return Err(invalid());
        }
        Ok(context)
    }

    pub(crate) fn read_locations(&self, context: &Context) -> io::Result<Locations> {
        let actual: Locations = read_json(&self.bootstrap().join("locations.json"))?;
        actual.validate(context)?;
        if actual.revision == "0" && actual.paths() != *self {
            return Err(invalid());
        }
        self.check_platform_locations(&actual)?;
        Ok(actual)
    }

    pub(crate) fn check_platform_locations(&self, locations: &Locations) -> io::Result<()> {
        if !cfg!(target_os = "android") {
            return Ok(());
        }
        let paths = locations.paths();
        if paths.config != self.config || paths.state != self.state || paths.cache != self.cache {
            return Err(invalid());
        }
        let parent = Path::new(&self.data).parent().ok_or_else(invalid)?;
        for entry in &locations.datasets {
            if !entry.retired_locations.is_empty() {
                return Err(invalid());
            }
            let path = Path::new(entry.active_location.value());
            if path != Path::new(&self.data)
                && path != parent.join("datasets").join(entry.dataset_id.to_string())
            {
                return Err(invalid());
            }
        }
        Ok(())
    }

    pub(crate) fn commit_dataset(
        &self,
        context: &Context,
        dataset: Uuid,
        operation: Uuid,
    ) -> io::Result<()> {
        let mut locations = self.read_locations(context)?;
        if locations.active_dataset_id == Some(dataset)
            && locations.last_operation_id == Some(operation)
        {
            return Ok(());
        }
        locations.activate(dataset, operation)?;
        write_json(&self.bootstrap().join("locations.json"), &locations)
    }

    pub(crate) fn initialize(&self, application_id: &str) -> io::Result<()> {
        if !valid_app_id(application_id) {
            return Err(invalid());
        }
        let data = Path::new(&self.data);
        private_directory(Path::new(&self.state))?;
        let bootstrap = self.bootstrap();
        private_directory(&bootstrap)?;
        let init_lock = bootstrap.join(".init.lock");
        file_exists(&init_lock)?;
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(init_lock)?;
        lock.lock().map_err(io::Error::other)?;
        let context_path = bootstrap.join("context.json");
        if file_exists(&context_path)? {
            let context = self.read_context(application_id)?;
            crate::storage_locations::recover(self, &context)?;
            let locations = self.read_locations(&context)?;
            let paths = locations.paths();
            paths.check_roots(false)?;
            let selected = Path::new(&paths.data);
            if selected == data {
                let binding: DefaultRootBinding = read_json(&data.join(".default-root.json"))?;
                if binding.context_id != context.context_id {
                    return Err(invalid());
                }
            }
            file_exists(&selected.join(".instance.lock"))?;
            if locations.active_dataset_id.is_none()
                && !file_exists(&bootstrap.join("dataset-init.json"))?
            {
                for entry in fs::read_dir(selected)? {
                    let name = entry?.file_name();
                    if name != ".instance.lock" && name != ".default-root.json" {
                        return Err(invalid());
                    }
                }
            }
            return crate::native_preferences::initialize(Path::new(&paths.config));
        }
        self.check_roots(true)?;
        if fs::read_dir(data)?.next().is_some()
            || fs::read_dir(&bootstrap)?.count() != 1
            || file_exists(&Path::new(&self.state).join("update-state.json"))?
        {
            return Err(invalid());
        }
        let context = Context {
            document_type: "context".into(),
            format_version: 1,
            context_id: Uuid::new_v4(),
            application_id: application_id.into(),
            channel: "stable".into(),
            created_at: timestamp(),
        };
        write_json(
            &bootstrap.join("replay-anchor.json"),
            &ReplayAnchor::new(&context, 0, None),
        )?;
        write_json(
            &bootstrap.join("locations.json"),
            &self.locations(context.context_id),
        )?;
        write_json(
            &data.join(".default-root.json"),
            &DefaultRootBinding {
                context_id: context.context_id,
            },
        )?;
        write_json(&context_path, &context)?;
        crate::native_preferences::initialize(Path::new(&self.config))
    }
}

impl StoragePaths {
    /// Validates the registered roots and rejects aliases between them.
    pub(crate) fn check_roots(&self, creating: bool) -> io::Result<()> {
        let mut roots = Vec::new();
        for value in [&self.data, &self.config, &self.state, &self.cache] {
            if !valid_path(value) {
                return Err(invalid());
            }
            let path = Path::new(value);
            // Android's cacheDir already has the app's UID/SELinux boundary.
            if cfg!(target_os = "android") && value == &self.cache {
                let metadata = fs::symlink_metadata(path)?;
                if linked(&metadata) || !metadata.is_dir() {
                    return Err(invalid());
                }
            } else if creating || value == &self.cache {
                private_directory(path)?;
            } else {
                check_private_directory(path)?;
            }
            let resolved = fs::canonicalize(path)?;
            if roots
                .iter()
                .any(|other: &PathBuf| overlap(other, &resolved))
            {
                return Err(invalid());
            }
            roots.push(resolved);
        }
        Ok(())
    }
}

pub(crate) fn overlap(a: &Path, b: &Path) -> bool {
    a.starts_with(b) || b.starts_with(a)
}

pub(crate) fn valid_path(value: &str) -> bool {
    let path = Path::new(value);
    value.len() <= 4096
        && !value.chars().any(char::is_control)
        && path.is_absolute()
        && !path
            .components()
            .any(|part| matches!(part, Component::ParentDir))
}

pub(crate) fn decimal(value: &str) -> io::Result<u64> {
    let parsed: u64 = value.parse().map_err(|_| invalid())?;
    if parsed.to_string() != value {
        return Err(invalid());
    }
    Ok(parsed)
}

impl Location {
    pub(crate) fn native(path: &Path) -> io::Result<Self> {
        let path = path
            .to_str()
            .filter(|path| valid_path(path))
            .ok_or_else(invalid)?;
        Ok(Self::Native { path: path.into() })
    }

    pub(crate) fn value(&self) -> &str {
        let Self::Native { path } = self;
        path
    }
}

impl Locations {
    pub(crate) fn paths(&self) -> StoragePaths {
        StoragePaths {
            data: self.data.value().into(),
            config: self.config.value().into(),
            state: self.state.value().into(),
            cache: self.cache.value().into(),
        }
    }

    pub(crate) fn active(&self) -> io::Result<&DatasetEntry> {
        self.datasets
            .iter()
            .find(|entry| Some(entry.dataset_id) == self.active_dataset_id)
            .ok_or_else(invalid)
    }

    pub(crate) fn validate(&self, context: &Context) -> io::Result<()> {
        let revision = decimal(&self.revision)?;
        if self.document_type != "locations"
            || self.format_version != 1
            || self.context_id != context.context_id
            || (revision == 0) != self.last_operation_id.is_none()
            || (revision == 0) != self.active_dataset_id.is_none()
            || self
                .last_operation_id
                .is_some_and(|id| id.get_version_num() != 4)
            || self.datasets.len() > 128
            || revision == 0 && !self.datasets.is_empty()
            || revision > 0 && self.active()?.active_location != self.data
        {
            return Err(invalid());
        }
        let mut ids = HashSet::new();
        let mut paths = HashSet::new();
        for root in [&self.config, &self.state, &self.cache] {
            let path = root.value();
            if !valid_path(path) || !paths.insert(path) {
                return Err(invalid());
            }
        }
        if !valid_path(self.data.value()) {
            return Err(invalid());
        }
        for dataset in &self.datasets {
            if !ids.insert(dataset.dataset_id)
                || dataset.dataset_id.get_version_num() != 4
                || decimal(&dataset.location_generation)?
                    != dataset.retired_locations.len() as u64 + 1
                || dataset
                    .last_transaction_id
                    .is_none_or(|id| id.get_version_num() != 4)
                || dataset.retired_locations.len() > 128
            {
                return Err(invalid());
            }
            for location in
                std::iter::once(&dataset.active_location).chain(&dataset.retired_locations)
            {
                let path = location.value();
                if !valid_path(path) || !paths.insert(path) {
                    return Err(invalid());
                }
            }
        }
        Ok(())
    }

    pub(crate) fn advance(&mut self, operation: Uuid) -> io::Result<()> {
        self.revision = decimal(&self.revision)?
            .checked_add(1)
            .ok_or_else(invalid)?
            .to_string();
        self.last_operation_id = Some(operation);
        Ok(())
    }
    fn activate(&mut self, dataset: Uuid, operation: Uuid) -> io::Result<()> {
        if self.active_dataset_id.is_some() || self.revision != "0" || !self.datasets.is_empty() {
            return Err(invalid());
        }
        self.revision = "1".into();
        self.active_dataset_id = Some(dataset);
        self.last_operation_id = Some(operation);
        self.datasets.push(DatasetEntry {
            dataset_id: dataset,
            active_location: Location::Native {
                path: match &self.data {
                    Location::Native { path } => path.clone(),
                },
            },
            location_generation: "1".into(),
            last_transaction_id: Some(operation),
            retired_locations: vec![],
        });
        Ok(())
    }
}

/// Tests whether a configured identity belongs to this product family.
pub fn valid_app_id(identifier: &str) -> bool {
    identifier == APPLICATION_ID
        || identifier.len() <= 128
            && identifier
                .strip_prefix(APPLICATION_ID)
                .and_then(|s| s.strip_prefix('.'))
                .is_some_and(|suffix| {
                    suffix.split('.').all(|segment| {
                        !segment.is_empty()
                            && segment
                                .bytes()
                                .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
                    })
                })
}

/// Validates default roots and initializes the first native storage context before opening notes.
#[uniffi::export]
pub fn prepare_storage(paths: StoragePaths, application_id: String) -> Result<(), CoreError> {
    paths
        .initialize(&application_id)
        .map_err(|_| CoreError::Storage)
}

#[cfg(test)]
pub(crate) fn fixture_paths(root: &Path) -> StoragePaths {
    let child = |name| root.join(name).into_os_string().into_string().unwrap();
    StoragePaths {
        data: child("data"),
        config: child("config"),
        state: child("state"),
        cache: child("cache"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reopening_keeps_context_and_refuses_a_new_location_or_identity() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        paths.initialize(APPLICATION_ID).unwrap();
        let captured = fs::read(paths.bootstrap().join("context.json")).unwrap();
        paths.initialize(APPLICATION_ID).unwrap();
        assert_eq!(
            captured,
            fs::read(paths.bootstrap().join("context.json")).unwrap()
        );
        assert!(paths.initialize("site.djhx.memo.debug").is_err());
        let alternate = StoragePaths {
            state: temp.path().join("other-state").to_str().unwrap().into(),
            ..paths.clone()
        };
        fs::write(Path::new(&paths.data).join("existing-note"), b"test").unwrap();
        assert!(alternate.initialize(APPLICATION_ID).is_err());
        assert!(!alternate.bootstrap().join("replay-anchor.json").exists());
        let alternate_data = temp.path().join("retired-data");
        fs::rename(&paths.data, &alternate_data).unwrap();
        assert!(paths.initialize(APPLICATION_ID).is_err());
        assert!(!Path::new(&paths.data).exists());
        private_directory(Path::new(&paths.data)).unwrap();
        assert!(paths.initialize(APPLICATION_ID).is_err());
        fs::remove_dir(&paths.data).unwrap();
        fs::rename(alternate_data, &paths.data).unwrap();
        fs::remove_file(paths.bootstrap().join("locations.json")).unwrap();
        assert!(paths.initialize(APPLICATION_ID).is_err());
        assert!(!paths.bootstrap().join("locations.json").exists());
    }

    #[cfg(unix)]
    #[test]
    fn refuses_a_symlink_in_a_managed_root() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let target = temp.path().join("foreign");
        private_directory(&target).unwrap();
        std::os::unix::fs::symlink(&target, &paths.data).unwrap();
        assert!(paths.initialize(APPLICATION_ID).is_err());
        assert_eq!(fs::read_dir(target).unwrap().count(), 0);
    }
}
