//! Desktop task controls and scheduler using independently held native grants.

use crate::{Backend, storage::BootstrapPaths, storage_backup::password, update::Updates};
use djhx_memo_core::{
    BackupCancellation, NativeBackupSchedule, NativeScheduledDirectory, ScheduledAuthority,
    StoragePaths, backup_jobs::native_directory_identity, private_directory,
    storage_locations::external_backup_directory,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{Arc, Mutex, atomic::Ordering},
    time::{Duration, Instant},
};
use tauri::{Manager, WebviewWindow};
use tauri_plugin_dialog::DialogExt;
use uuid::{Uuid, Variant};

type Result<T> = std::result::Result<T, &'static str>;
const ARCHIVE_MAX: u64 = 64 * 1024 * 1024 * 1024 + 17 * 1024 * 1024;
const RETRY: Duration = Duration::from_secs(300);
static OPERATION: Mutex<()> = Mutex::new(());
static ATTEMPTS: Mutex<BTreeMap<String, Attempt>> = Mutex::new(BTreeMap::new());

struct Attempt {
    when: Instant,
    error: Option<&'static str>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct DirectoryGrant {
    path: String,
    identity: String,
    secret_ref: Option<String>,
}

impl DirectoryGrant {
    fn descriptor(&self) -> String {
        json!({"kind":"native","path":self.path}).to_string()
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Settings {
    task_id: Option<String>,
    enabled: bool,
    pick_directory: bool,
    encrypted: bool,
    interval_hours: u32,
    retain_successful: u32,
    capacity_bytes: Option<String>,
}

fn open(window: &WebviewWindow) -> Result<Arc<NativeBackupSchedule>> {
    if !crate::storage::trusted(window) {
        return Err("STORAGE_PERMISSION_DENIED");
    }
    NativeBackupSchedule::new(
        window.state::<BootstrapPaths>().0.clone(),
        window.app_handle().config().identifier.clone(),
    )
    .map_err(|error| error.code())
}

fn valid_uuid(value: &str) -> bool {
    Uuid::parse_str(value).is_ok_and(|uuid| {
        uuid.get_version_num() == 4
            && uuid.get_variant() == Variant::RFC4122
            && uuid.to_string() == value
    })
}

fn entry(window: &WebviewWindow, scope: &str, group: &str) -> Result<keyring::Entry> {
    let id = &window.app_handle().config().identifier;
    keyring::Entry::new(&format!("{id}.scheduled-backup-{group}"), scope)
        .map_err(|_| "STORAGE_PERMISSION_DENIED")
}

fn get(entry: &keyring::Entry) -> Result<Option<String>> {
    match entry.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(_) => Err("STORAGE_PERMISSION_DENIED"),
    }
}

fn scope(schedule: &NativeBackupSchedule, task_id: &str) -> Result<(String, String)> {
    if !valid_uuid(task_id) {
        return Err("STORAGE_FORMAT_INVALID");
    }
    let selection = schedule.selection().map_err(|error| error.code())?;
    let [context, dataset] = selection.as_slice() else {
        return Err("STORAGE_CONTEXT_CHANGED");
    };
    Ok((format!("{context}/{dataset}/{task_id}"), dataset.clone()))
}

fn authorized_path(window: &WebviewWindow, path: &Path) -> Result<DirectoryGrant> {
    let defaults = window.state::<BootstrapPaths>();
    let path =
        external_backup_directory(&defaults.0, &window.app_handle().config().identifier, path)
            .map_err(|_| "STORAGE_PATH_UNSAFE")?;
    let identity = native_directory_identity(&path).map_err(|error| error.code())?;
    let path = path
        .into_os_string()
        .into_string()
        .map_err(|_| "STORAGE_PATH_UNSAFE")?;
    if path.len() > 4096 || path.chars().any(char::is_control) {
        return Err("STORAGE_PATH_UNSAFE");
    }
    Ok(DirectoryGrant {
        path,
        identity,
        secret_ref: None,
    })
}

fn decode_grant(raw: &str) -> Result<DirectoryGrant> {
    if raw.len() > 8192 {
        return Err("STORAGE_FORMAT_INVALID");
    }
    let grant: DirectoryGrant = serde_json::from_str(raw).map_err(|_| "STORAGE_FORMAT_INVALID")?;
    if grant
        .secret_ref
        .as_deref()
        .is_some_and(|value| !valid_uuid(value))
    {
        return Err("STORAGE_FORMAT_INVALID");
    }
    Ok(grant)
}

fn checked_grant(window: &WebviewWindow, raw: &str) -> Result<DirectoryGrant> {
    let saved = decode_grant(raw)?;
    let actual = authorized_path(window, Path::new(&saved.path))?;
    if actual.path != saved.path || actual.identity != saved.identity {
        return Err("STORAGE_TARGET_UNAVAILABLE");
    }
    Ok(saved)
}

fn values(raw: String) -> Result<Vec<Value>> {
    serde_json::from_str(&raw).map_err(|_| "STORAGE_FORMAT_INVALID")
}

fn task_id(job: &Value) -> Option<&str> {
    job["task_id"].as_str().filter(|id| valid_uuid(id))
}

fn choose(window: &WebviewWindow) -> Result<Option<DirectoryGrant>> {
    let Some(path) = window
        .dialog()
        .file()
        .set_parent(window)
        .blocking_pick_folder()
    else {
        return Ok(None);
    };
    let path = path.into_path().map_err(|_| "STORAGE_PATH_UNSAFE")?;
    authorized_path(window, &path).map(Some)
}

fn set(window: &WebviewWindow, options: Settings) -> Result<bool> {
    let _operation = OPERATION.try_lock().map_err(|_| "STORAGE_BUSY")?;
    let updates = window.state::<Arc<Updates>>();
    let _roots = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
    let schedule = open(window)?;
    if !(1..=720).contains(&options.interval_hours)
        || !(1..=365).contains(&options.retain_successful)
        || options.capacity_bytes.as_ref().is_some_and(|value| {
            value
                .parse::<u64>()
                .ok()
                .is_none_or(|n| n == 0 || n.to_string() != *value)
        })
    {
        return Err("STORAGE_FORMAT_INVALID");
    }
    let new = options.task_id.is_none();
    let id = options
        .task_id
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    let (binding, dataset) = scope(&schedule, &id)?;
    let list = values(schedule.jobs().map_err(|error| error.code())?)?;
    let previous = list.iter().find(|job| task_id(job) == Some(&id));
    if (!new && previous.is_none())
        || previous.is_some_and(|job| job["dataset_id"].as_str() != Some(&dataset))
    {
        return Err("STORAGE_CONTEXT_CHANGED");
    }
    let keeper = entry(window, &binding, "target")?;
    let old_raw = get(&keeper)?;
    let old = old_raw.as_deref().map(decode_grant).transpose()?;
    let mut grant = if new || options.pick_directory {
        let Some(grant) = choose(window)? else {
            return Ok(false);
        };
        grant
    } else {
        checked_grant(
            window,
            old_raw.as_deref().ok_or("STORAGE_PERMISSION_DENIED")?,
        )?
    };
    let old_secret = old.and_then(|old| old.secret_ref);
    let mut new_secret = None;
    grant.secret_ref = if options.encrypted {
        if let Some(existing) = old_secret.as_deref() {
            let stored = entry(window, &format!("{binding}/{existing}"), "secret")?;
            if get(&stored)?.is_some() {
                Some(existing.into())
            } else {
                new_secret = create_password(window, &binding)?;
                if new_secret.is_none() {
                    return Ok(false);
                }
                new_secret.as_ref().map(|(id, _)| id.clone())
            }
        } else {
            new_secret = create_password(window, &binding)?;
            if new_secret.is_none() {
                return Ok(false);
            }
            new_secret.as_ref().map(|(id, _)| id.clone())
        }
    } else {
        None
    };

    let actual = authorized_path(window, Path::new(&grant.path))?;
    if actual.identity != grant.identity || scope(&schedule, &id)?.0 != binding {
        return Err("STORAGE_CONTEXT_CHANGED");
    }
    let archive_type = if options.encrypted {
        "age_passphrase"
    } else {
        "none"
    };
    let target = grant.descriptor();
    let scheduled = json!({
        "task_id":id,"dataset_id":dataset,"enabled":options.enabled,
        "target":serde_json::from_str::<Value>(&target).map_err(|_| "STORAGE_FORMAT_INVALID")?,
        "scope":{"kind":"dataset_all","dataset_id":dataset},
        "interval_hours":options.interval_hours,"retain_successful":options.retain_successful,
        "capacity_bytes":options.capacity_bytes,"encryption":archive_type,"secret_ref":grant.secret_ref,
        "last_success_at":null,"next_due_at":null
    });
    let raw = serde_json::to_string(&grant).map_err(|_| "STORAGE_FORMAT_INVALID")?;
    if let Some((reference, passphrase)) = &new_secret {
        entry(window, &format!("{binding}/{reference}"), "secret")?
            .set_password(passphrase)
            .map_err(|_| "STORAGE_PERMISSION_DENIED")?;
    }
    if let Err(error) = keeper
        .set_password(&raw)
        .map_err(|_| "STORAGE_PERMISSION_DENIED")
        .and_then(|()| {
            schedule
                .save(scheduled.to_string(), target, grant.secret_ref.clone())
                .map_err(|error| error.code())
        })
    {
        if let Some(previous) = old_raw {
            let _ = keeper.set_password(&previous);
        } else {
            let _ = keeper.delete_credential();
        }
        if let Some((reference, _)) = new_secret {
            let _ = entry(window, &format!("{binding}/{reference}"), "secret")?.delete_credential();
        }
        return Err(error);
    }
    ATTEMPTS.lock().map_err(|_| "STORAGE_BUSY")?.remove(&id);
    Ok(true)
}

fn create_password(window: &WebviewWindow, _binding: &str) -> Result<Option<(String, String)>> {
    let chinese = window.state::<Backend>().chinese.load(Ordering::Acquire);
    password::prompt(window, chinese, true)
        .map(|secret| secret.map(|pass| (Uuid::new_v4().to_string(), pass)))
}

fn next(schedule: &NativeBackupSchedule) -> Result<Option<(String, Value)>> {
    let jobs = if let Some(pending) = schedule.pending_output().map_err(|error| error.code())? {
        let receipt: Value =
            serde_json::from_str(&pending).map_err(|_| "STORAGE_FORMAT_INVALID")?;
        let pending_id = receipt["output"]["task_id"]
            .as_str()
            .ok_or("STORAGE_FORMAT_INVALID")?;
        values(schedule.jobs().map_err(|error| error.code())?)?
            .into_iter()
            .filter(|job| task_id(job) == Some(pending_id))
            .collect()
    } else {
        values(schedule.due().map_err(|error| error.code())?)?
    };
    let attempts = ATTEMPTS.lock().map_err(|_| "STORAGE_BUSY")?;
    Ok(jobs.into_iter().find_map(|job| {
        let id = task_id(&job)?.to_owned();
        if attempts
            .get(&id)
            .is_some_and(|attempt| attempt.when.elapsed() < RETRY)
        {
            return None;
        }
        Some((id, job))
    }))
}

fn execute(window: &WebviewWindow) -> Result<Option<String>> {
    let _operation = OPERATION.try_lock().map_err(|_| "STORAGE_BUSY")?;
    let updates = window.state::<Arc<Updates>>();
    let _roots = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
    let schedule = open(window)?;
    let Some((id, job)) = next(&schedule)? else {
        return Ok(None);
    };
    let (binding, _) = scope(&schedule, &id)?;
    let worker = (|| {
        let stored =
            get(&entry(window, &binding, "target")?)?.ok_or("STORAGE_PERMISSION_DENIED")?;
        let grant = checked_grant(window, &stored)?;
        let passphrase = grant
            .secret_ref
            .as_ref()
            .map(|reference| {
                get(&entry(window, &format!("{binding}/{reference}"), "secret")?)?
                    .ok_or("STORAGE_SECRET_REQUIRED")
            })
            .transpose()?;
        let stage = Path::new(&window.state::<StoragePaths>().cache).join("backup-work");
        private_directory(&stage).map_err(|_| "STORAGE_PATH_UNSAFE")?;
        let cancel = BackupCancellation::new();
        let target =
            NativeScheduledDirectory::open(Path::new(&grant.path), &grant.identity, cancel.clone())
                .map_err(|error| error.code())?;
        let authority = ScheduledAuthority {
            task_id: id.clone(),
            directory_json: grant.descriptor(),
            secret_ref: grant.secret_ref,
            passphrase,
            staging_root: stage
                .into_os_string()
                .into_string()
                .map_err(|_| "STORAGE_PATH_UNSAFE")?,
            size_limit: job["capacity_bytes"]
                .as_str()
                .and_then(|value| value.parse().ok())
                .unwrap_or(ARCHIVE_MAX)
                .min(ARCHIVE_MAX),
        };
        window
            .state::<Backend>()
            .core
            .run_scheduled_backup(schedule, authority, Box::new(target), cancel)
            .map_err(|error| error.code())
    })();
    let mut attempts = ATTEMPTS.lock().map_err(|_| "STORAGE_BUSY")?;
    attempts.retain(|_, attempt| attempt.when.elapsed() < Duration::from_secs(86_400));
    if attempts.len() >= 128 {
        let oldest = attempts
            .iter()
            .min_by_key(|(_, attempt)| attempt.when)
            .map(|(id, _)| id.clone());
        if let Some(oldest) = oldest {
            attempts.remove(&oldest);
        }
    }
    attempts.insert(
        id,
        Attempt {
            when: Instant::now(),
            error: worker.as_ref().err().copied(),
        },
    );
    worker.map(Some)
}

#[tauri::command]
pub(crate) async fn backup_schedule_status(window: WebviewWindow) -> Result<String> {
    tauri::async_runtime::spawn_blocking(move || {
        let schedule = open(&window)?;
        let selection = schedule.selection().map_err(|error| error.code())?;
        let mut jobs = values(schedule.jobs().map_err(|error| error.code())?)?;
        let attempts = ATTEMPTS.lock().map_err(|_| "STORAGE_BUSY")?;
        for job in &mut jobs {
            let error = task_id(job)
                .and_then(|id| attempts.get(id))
                .and_then(|state| state.error);
            job["last_error"] = json!(error);
            if let Some(job) = job.as_object_mut() {
                job.remove("secret_ref");
            }
        }
        Ok(json!({"dataset_id":selection.get(1),"jobs":jobs}).to_string())
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[tauri::command]
pub(crate) async fn configure_backup_schedule(
    window: WebviewWindow,
    options: Settings,
) -> Result<bool> {
    tauri::async_runtime::spawn_blocking(move || set(&window, options))
        .await
        .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[tauri::command]
pub(crate) async fn delete_backup_schedule(window: WebviewWindow, task_id: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let _operation = OPERATION.try_lock().map_err(|_| "STORAGE_BUSY")?;
        let updates = window.state::<Arc<Updates>>();
        let _roots = updates.operation.use_roots().ok_or("STORAGE_BUSY")?;
        if !valid_uuid(&task_id) {
            return Err("STORAGE_FORMAT_INVALID");
        }
        open(&window)?
            .delete(task_id.clone())
            .map_err(|error| error.code())?;
        ATTEMPTS
            .lock()
            .map_err(|_| "STORAGE_BUSY")?
            .remove(&task_id);
        Ok(())
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[tauri::command]
pub(crate) async fn scheduled_backup_ready(window: WebviewWindow) -> Result<bool> {
    tauri::async_runtime::spawn_blocking(move || {
        let schedule = open(&window)?;
        next(&schedule).map(|due| due.is_some())
    })
    .await
    .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}

#[tauri::command]
pub(crate) async fn run_next_backup_schedule(window: WebviewWindow) -> Result<Option<String>> {
    tauri::async_runtime::spawn_blocking(move || execute(&window))
        .await
        .map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?
}
