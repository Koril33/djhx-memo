//! CLI-only companion to the v1 device registry. Never included in user data or archives.
use super::*;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

pub(crate) const APP: &str = "site.djhx.memo.cli";
const FILE: &str = "mxm-bindings.json";

pub(crate) fn invalid_state() -> AppError {
    AppError::new(
        "CLI_DEVICE_STATE_INVALID",
        "本机设备登记不一致，请保留原件并检查存储目录",
    )
}

/// Local credential metadata scoped to one CLI target. No secrets are loaded.
/// An active reference without a backend requires explicit legacy source verification.
#[derive(Clone, Default)]
pub struct CliBinding {
    /// Opaque key for an active, registered credential, absent for logged-out spaces.
    pub reference: Option<String>,
    /// Confirmed storage provider. None never implies a specific provider.
    pub backend: Option<String>,
    /// Local login generation, independent of synchronization counters.
    pub session_id: Option<String>,
    /// Persistent default selection generation.
    pub selection_id: String,
    /// A newly created vault would put an existing or unverified binding at risk.
    pub vault_in_use: bool,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Session {
    generation: String,
    provider: Option<String>,
    owner: Option<String>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    revision: String,
    device_hash: String,
    selection: String,
    sessions: BTreeMap<String, Session>,
    // Revoked entries are cleanup receipts, never eligible for credential loading.
    retired: BTreeMap<String, Session>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Journal {
    format_version: u32,
    context_id: Uuid,
    before: Snapshot,
    after: Option<Snapshot>,
    // Only removal of authorization may be completed on reopen. A new grant
    // never becomes usable until its exact v1 commit is present on disk.
    protection: Option<DeviceState>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Envelope {
    record: Journal,
    digest: String,
}

fn hash(value: &impl Serialize) -> Result<String> {
    Ok(format!("{:x}", Sha256::digest(serde_json::to_vec(value)?)))
}

fn owner(profile: &Profile) -> Result<String> {
    hash(&(&profile.server_url, &profile.user_id))
}

fn refs(device: &DeviceState) -> impl Iterator<Item = &String> {
    device
        .bindings
        .iter()
        .filter(|b| !b.logged_out)
        .filter_map(|b| b.credential_ref.as_ref())
}

impl Snapshot {
    fn legacy(device: &DeviceState) -> Result<Self> {
        let generation = format!("legacy-{}", device.revision);
        Ok(Self {
            revision: device.revision.clone(),
            device_hash: hash(device)?,
            selection: generation.clone(),
            retired: BTreeMap::new(),
            sessions: refs(device)
                .map(|key| {
                    (
                        key.clone(),
                        Session {
                            generation: generation.clone(),
                            provider: None,
                            owner: None,
                        },
                    )
                })
                .collect(),
        })
    }

    fn validate(&self, device: &DeviceState) -> Result<()> {
        if self.revision != device.revision
            || self.device_hash != hash(device)?
            || self.selection.is_empty()
            || self.sessions.len() != refs(device).count()
            || !refs(device).all(|k| {
                self.sessions.get(k).is_some_and(|s| {
                    !s.generation.is_empty()
                        && matches!(s.provider.as_deref(), None | Some("system" | "encrypted"))
                        && s.owner.is_some() == s.provider.is_some()
                })
            })
        {
            return Err(invalid_state());
        }
        Ok(())
    }
}

impl Dataset {
    fn journal(&self, record: Journal) -> Result<()> {
        write_json(
            &self.state.join(FILE),
            &Envelope {
                digest: hash(&record)?,
                record,
            },
        )?;
        Ok(())
    }

    fn cli_state(&self, recover: bool) -> Result<(DeviceState, Snapshot)> {
        let path = self.state.join("device-state.json");
        let device: DeviceState = read_json(&path)?;
        if device.context_id != self.context_id
            || device.document_type != "device_state"
            || device.format_version != 1
            || decimal(&device.revision).is_none()
        {
            return Err(invalid_state());
        }
        if !file_exists(&self.state.join(FILE))? {
            return Ok((device.clone(), Snapshot::legacy(&device)?));
        }
        let Envelope { record, digest } = read_json(&self.state.join(FILE))?;
        if record.format_version != 1
            || record.context_id != self.context_id
            || digest != hash(&record)?
        {
            return Err(invalid_state());
        }
        if let Some(next) = record.after {
            if next.revision == device.revision && next.device_hash == hash(&device)? {
                next.validate(&device)?;
                return Ok((device, next));
            }
            if record.before.revision == device.revision {
                record.before.validate(&device)?;
                if let Some(protected) = record.protection {
                    if !recover {
                        return Err(invalid_state());
                    }
                    next.validate(&protected)?;
                    if !refs(&protected).all(|k| record.before.sessions.contains_key(k)) {
                        return Err(invalid_state());
                    }
                    write_json(&path, &protected)?;
                    return Ok((protected, next));
                }
                return Ok((device, record.before));
            }
            // An old client can advance v1 repeatedly between recording a revocation
            // and committing it. A later revision alone cannot prove that the same
            // credential reference was granted again. Preserve both files for recovery.
            if record.protection.is_some()
                && refs(&device).any(|key| {
                    record.before.sessions.contains_key(key) && !next.sessions.contains_key(key)
                })
            {
                return Err(invalid_state());
            }
        } else if record.before.revision == device.revision {
            record.before.validate(&device)?;
            return Ok((device, record.before));
        }
        // A legacy writer can advance v1 without updating our companion. Its
        // sessions and deadlines cannot inherit a previous generation.
        if record
            .protection
            .is_some_and(|p| decimal(&p.revision) >= decimal(&device.revision))
            || decimal(&record.before.revision) >= decimal(&device.revision)
        {
            return Err(invalid_state());
        }
        Ok((device.clone(), Snapshot::legacy(&device)?))
    }

    pub(super) fn open_cli_state(
        &self,
        registry: Registry,
        initializing: bool,
    ) -> Result<Registry> {
        if !file_exists(&self.state.join("device-state.json"))? {
            if !initializing || file_exists(&self.state.join(FILE))? {
                return Err(invalid_state());
            }
            self.save_device(&registry)?;
        }
        let (state, snapshot) = self.cli_state(true)?;
        let switched = state.selected_dataset_id.as_deref() != Some(&self.id);
        let registry = self
            .device_projection(state, &registry)
            .ok_or_else(invalid_state)?;
        for profile in &registry.profiles {
            if let Some(key) = self.credential_key(profile)
                && let Some(session) = snapshot.sessions.get(&key)
                && let Some(subject) = &session.owner
                && subject != &owner(profile)?
            {
                return Err(invalid_state());
            }
        }
        if switched {
            self.cli_save_device(&registry, false, None)?;
        }
        Ok(registry)
    }

    pub(crate) fn cli_binding(&self, profile: Option<&Profile>) -> Result<CliBinding> {
        let (_, snapshot) = self.cli_state(false)?;
        let mut binding = CliBinding {
            selection_id: snapshot.selection,
            vault_in_use: snapshot
                .sessions
                .values()
                .any(|s| s.provider.as_deref() != Some("system")),
            ..Default::default()
        };
        if let Some(profile) = profile
            && let Some(key) = self.credential_key(profile)
            && let Some(session) = snapshot.sessions.get(&key)
        {
            if let Some(subject) = &session.owner
                && subject != &owner(profile)?
            {
                return Err(invalid_state());
            }
            binding.reference = Some(key);
            binding.backend.clone_from(&session.provider);
            binding.session_id = Some(session.generation.clone());
        }
        Ok(binding)
    }

    pub(crate) fn cli_adopt(&self, profile: &Profile, provider: &str) -> Result<()> {
        let (_, mut before) = self.cli_state(false)?;
        let key = self.credential_key(profile).ok_or_else(invalid_state)?;
        let session = before.sessions.get_mut(&key).ok_or_else(invalid_state)?;
        if let Some(current) = &session.provider {
            if current != provider || session.owner.as_ref() != Some(&owner(profile)?) {
                return Err(invalid_state());
            }
            return Ok(());
        }
        session.provider = Some(provider.into());
        session.owner = Some(owner(profile)?);
        self.journal(Journal {
            format_version: 1,
            context_id: self.context_id,
            before,
            after: None,
            protection: None,
        })
    }

    pub(crate) fn cli_save_device(
        &self,
        registry: &Registry,
        protect: bool,
        grant: Option<(&Profile, &str, String)>,
    ) -> Result<()> {
        self.cli_transition(registry, protect, grant, None)
    }

    pub(crate) fn cli_save_logout(&self, registry: &Registry, profile: &Profile) -> Result<()> {
        self.cli_transition(registry, true, None, Some(profile))
    }

    pub(crate) fn cli_retirement(
        &self,
        profile: &Profile,
        finish: bool,
    ) -> Result<Option<CliBinding>> {
        let (_, mut before) = self.cli_state(false)?;
        let Some(key) = self.credential_key(profile) else {
            return Ok(None);
        };
        let Some(session) = before.retired.remove(&key) else {
            return Ok(None);
        };
        if before.sessions.contains_key(&key) || session.owner.as_ref() != Some(&owner(profile)?) {
            return Err(invalid_state());
        }
        if finish {
            self.journal(Journal {
                format_version: 1,
                context_id: self.context_id,
                before,
                after: None,
                protection: None,
            })?;
            return Ok(None);
        }
        Ok(Some(CliBinding {
            reference: Some(key),
            backend: session.provider,
            vault_in_use: true,
            ..Default::default()
        }))
    }

    fn cli_transition(
        &self,
        registry: &Registry,
        protect: bool,
        grant: Option<(&Profile, &str, String)>,
        logout: Option<&Profile>,
    ) -> Result<()> {
        let (old, before) = self.cli_state(false)?;
        if self.device_projection(old.clone(), registry).is_none() {
            return Err(invalid_state());
        }
        let next = self.next_device(registry)?;
        let mut after = Snapshot::legacy(&next)?;
        after.retired.clone_from(&before.retired);
        if let Some(profile) = logout {
            let key = self.credential_key(profile).ok_or_else(invalid_state)?;
            let retired = before.sessions.get(&key).ok_or_else(invalid_state)?;
            if retired.provider.is_some() {
                after.retired.insert(key, retired.clone());
            }
        }
        if old.selected_dataset_id == next.selected_dataset_id
            && old
                .selections
                .iter()
                .find(|s| s.dataset_id == self.id)
                .is_some_and(|s| s.profile_id == registry.selected)
        {
            after.selection.clone_from(&before.selection);
        } else {
            after.selection = Uuid::new_v4().to_string();
        }
        for (key, session) in &mut after.sessions {
            after.retired.remove(key);
            if let Some(previous) = before.sessions.get(key) {
                session.clone_from(previous);
            } else if let Some((profile, backend, generation)) = &grant
                && self.credential_key(profile).as_ref() == Some(key)
                && matches!(*backend, "system" | "encrypted")
            {
                session.provider = Some((*backend).into());
                session.owner = Some(owner(profile)?);
                session.generation.clone_from(generation);
            } else {
                return Err(invalid_state());
            }
        }
        self.journal(Journal {
            format_version: 1,
            context_id: self.context_id,
            before,
            after: Some(after),
            protection: protect.then(|| next.clone()),
        })?;
        write_json(&self.state.join("device-state.json"), &next)?;
        Ok(())
    }
}

/// Inspect the selected CLI device without opening an application, polling stores, or creating files.
pub fn inspect_cli_binding(
    paths: &StoragePaths,
    space: Option<&str>,
    allow_http: bool,
) -> std::result::Result<CliBinding, &'static str> {
    let inspect = || -> Result<CliBinding> {
        let context = paths.read_context(APP)?;
        let locations = paths.read_locations(&context)?;
        let id = locations.active()?.dataset_id.to_string();
        let effective = locations.paths();
        let mut dataset = Dataset {
            data: PathBuf::from(&effective.data),
            state: PathBuf::from(&effective.state),
            bootstrap: paths.bootstrap(),
            context_id: context.context_id,
            id,
            local_id: String::new(),
            allow_http,
        };
        check_directory(&dataset.state)?;
        check_directory(&dataset.data)?;
        let profiles = dataset.profiles()?.profiles;
        dataset.local_id = profiles
            .iter()
            .find(|p| p.kind == "local")
            .ok_or_else(invalid_state)?
            .id
            .clone();
        let registry = Registry {
            selected: dataset.local_id.clone(),
            profiles: profiles.iter().map(Entry::profile).collect(),
            logged_out: HashSet::new(),
            persistent_bindings: HashSet::new(),
            origins: profiles
                .into_iter()
                .filter_map(|p| p.recovery_origin.map(|origin| (p.id, origin)))
                .collect(),
        };
        let (state, _) = dataset.cli_state(false)?;
        let registry = dataset
            .device_projection(state, &registry)
            .ok_or_else(invalid_state)?;
        let requested = match space {
            Some("local") => &dataset.local_id,
            Some(s) => s,
            None => &registry.selected,
        };
        let target = registry
            .profiles
            .iter()
            .find(|p| p.id == requested)
            .ok_or_else(|| AppError::new("SPACE_UNAVAILABLE", "目标空间不可用"))?;
        dataset.cli_binding(Some(target))
    };
    inspect().map_err(|e| {
        if e.code == "SPACE_UNAVAILABLE" {
            "SPACE_UNAVAILABLE"
        } else {
            "CLI_DEVICE_STATE_INVALID"
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage_paths::fixture_paths;

    fn enroll(dataset: &Dataset, registry: &mut Registry) -> Profile {
        let profile = Profile {
            id: model::id(),
            kind: "account".into(),
            label: "fixture".into(),
            server_url: Some("https://fixture.invalid".into()),
            user_id: Some(model::id()),
            username: Some("fixture".into()),
            device_id: Some(model::id()),
            read_only: false,
        };
        let mut updated = registry.clone();
        updated.profiles.push(profile.clone());
        dataset
            .change_profiles(registry, &updated, &[(&profile.id, Some(&model::id()))])
            .unwrap();
        updated.selected.clone_from(&profile.id);
        updated.persistent_bindings.insert(profile.id.clone());
        dataset
            .cli_save_device(&updated, false, Some((&profile, "system", model::id())))
            .unwrap();
        *registry = updated;
        profile
    }

    #[test]
    fn authorization_is_never_replayed_but_logout_is_completed_after_a_crash() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, lock) = Dataset::open(&paths, APP, false).unwrap();
        let path = dataset.state.join("device-state.json");
        let initial = fs::read(&path).unwrap();
        let profile = enroll(&dataset, &mut registry);
        let authorized = fs::read(&path).unwrap();
        fs::write(&path, initial).unwrap();
        assert!(
            dataset
                .cli_binding(Some(&profile))
                .unwrap()
                .reference
                .is_none()
        );
        fs::write(&path, &authorized).unwrap();
        registry.persistent_bindings.remove(&profile.id);
        registry.logged_out.insert(profile.id.clone());
        registry.selected.clone_from(&dataset.local_id);
        dataset.cli_save_device(&registry, true, None).unwrap();
        fs::write(&path, &authorized).unwrap();
        assert!(inspect_cli_binding(&paths, None, false).is_err());
        assert_eq!(fs::read(&path).unwrap(), authorized);
        drop(lock);
        let (reloaded, current, _lock) = Dataset::open(&paths, APP, false).unwrap();
        assert_eq!(current.selected, dataset.local_id);
        assert!(current.logged_out.contains(&profile.id));
        assert!(
            reloaded
                .cli_binding(Some(&profile))
                .unwrap()
                .session_id
                .is_none()
        );
    }

    #[test]
    fn legacy_writes_cannot_resurrect_a_protected_binding() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, guard) = Dataset::open(&paths, APP, false).unwrap();
        let profile = enroll(&dataset, &mut registry);
        let path = dataset.state.join("device-state.json");
        let journal = dataset.state.join(FILE);
        let authorized = fs::read(&path).unwrap();
        let mut revoked = registry.clone();
        revoked.persistent_bindings.remove(&profile.id);
        revoked.logged_out.insert(profile.id.clone());
        revoked.selected.clone_from(&dataset.local_id);
        dataset.cli_save_logout(&revoked, &profile).unwrap();
        // Simulate a crash before v1 replacement, then two selection changes
        // by a v1 client which cannot see the pending revocation.
        fs::write(&path, authorized).unwrap();
        registry.selected.clone_from(&dataset.local_id);
        dataset.save_device(&registry).unwrap();
        registry.selected.clone_from(&profile.id);
        dataset.save_device(&registry).unwrap();
        let legacy = fs::read(&path).unwrap();
        let intent = fs::read(&journal).unwrap();
        drop(guard);
        assert_eq!(
            inspect_cli_binding(&paths, None, false).err(),
            Some("CLI_DEVICE_STATE_INVALID")
        );
        assert!(matches!(
            Dataset::open(&paths, APP, false),
            Err(e) if e.code == "CLI_DEVICE_STATE_INVALID"
        ));
        assert_eq!(fs::read(path).unwrap(), legacy);
        assert_eq!(fs::read(journal).unwrap(), intent);
    }

    #[test]
    fn selection_and_legacy_rewrites_are_distinguished_without_reading_credentials() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, _lock) = Dataset::open(&paths, APP, false).unwrap();
        let profile = enroll(&dataset, &mut registry);
        let before = dataset.cli_binding(Some(&profile)).unwrap();
        registry.selected.clone_from(&dataset.local_id);
        dataset.cli_save_device(&registry, false, None).unwrap();
        let after = inspect_cli_binding(&paths, Some(&profile.id), false).unwrap();
        assert_eq!(after.session_id, before.session_id);
        assert_ne!(after.selection_id, before.selection_id);
        assert_eq!(after.backend.as_deref(), Some("system"));
        assert!(!after.vault_in_use);
        assert!(
            inspect_cli_binding(&paths, None, false)
                .unwrap()
                .reference
                .is_none()
        );
        // The original v1 writer knows nothing about provider or login generations.
        dataset.save_device(&registry).unwrap();
        let legacy = dataset.cli_binding(Some(&profile)).unwrap();
        assert_eq!(legacy.reference, before.reference);
        assert_ne!(legacy.session_id, before.session_id);
        assert!(legacy.backend.is_none());
        assert!(legacy.vault_in_use);
        dataset.cli_adopt(&profile, "encrypted").unwrap();
        let adopted = dataset.cli_binding(Some(&profile)).unwrap();
        assert_eq!(adopted.backend.as_deref(), Some("encrypted"));
        assert_eq!(adopted.session_id, legacy.session_id);
        assert!(dataset.cli_adopt(&profile, "system").is_err());
    }

    #[test]
    fn cleanup_cannot_touch_a_new_login_at_the_same_key() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, _lock) = Dataset::open(&paths, APP, false).unwrap();
        let profile = enroll(&dataset, &mut registry);
        let previous = dataset.cli_binding(Some(&profile)).unwrap();
        registry.persistent_bindings.remove(&profile.id);
        registry.logged_out.insert(profile.id.clone());
        dataset.cli_save_logout(&registry, &profile).unwrap();
        let pending = dataset.cli_retirement(&profile, false).unwrap().unwrap();
        assert_eq!(pending.reference, previous.reference);
        assert!(pending.session_id.is_none());
        assert!(
            dataset
                .cli_binding(Some(&profile))
                .unwrap()
                .reference
                .is_none()
        );
        registry.persistent_bindings.insert(profile.id.clone());
        registry.logged_out.remove(&profile.id);
        dataset
            .cli_save_device(&registry, false, Some((&profile, "system", model::id())))
            .unwrap();
        let active = dataset.cli_binding(Some(&profile)).unwrap();
        assert_eq!(active.reference, previous.reference);
        assert_ne!(active.session_id, previous.session_id);
        assert!(dataset.cli_retirement(&profile, false).unwrap().is_none());
    }

    #[test]
    fn damaged_or_missing_device_registry_never_recreates_a_default_space() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let (dataset, mut registry, lock) = Dataset::open(&paths, APP, false).unwrap();
        enroll(&dataset, &mut registry);
        drop(lock);
        for name in ["device-state.json", FILE] {
            let path = dataset.state.join(name);
            let bytes = fs::read(&path).unwrap();
            fs::write(&path, b"{}").unwrap();
            assert!(
                matches!(Dataset::open(&paths,APP,false), Err(e) if e.code=="CLI_DEVICE_STATE_INVALID")
            );
            assert_eq!(fs::read(&path).unwrap(), b"{}");
            fs::write(&path, bytes).unwrap();
        }
        let main = dataset.state.join("device-state.json");
        fs::remove_file(&main).unwrap();
        assert!(
            matches!(Dataset::open(&paths,APP,false), Err(e) if e.code=="CLI_DEVICE_STATE_INVALID")
        );
        assert!(!main.exists());
    }
}
