use crate::{
    Cli, Result, credentials,
    storage::{APP_ID, Session},
};
use clap::{Args, Subcommand};
use djhx_memo_core::{
    BackupCancellation, NativeVerifiedBackup, RestoreDestination, StoragePaths,
    backup::{BackupError, BackupOptions},
    native_dataset_choices, native_locations_revision, native_storage_overview,
    private_backup_staging,
    storage_locations::{DirectoryChange, external_backup_directory, planned_directory},
    verify_native_backup,
};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, atomic::AtomicBool},
};
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Storage {
    /// 只读查看存储分类、用量和已登记的数据集
    Overview,
    /// 将已登记的数据集设为活动数据集
    Activate {
        id: Uuid,
        #[arg(long)]
        yes: bool,
    },
}
#[derive(Args)]
pub struct Input {
    file: PathBuf,
    /// 从标准输入读取一行备份口令
    #[arg(long)]
    passphrase_stdin: bool,
}
#[derive(Subcommand)]
pub enum Backup {
    /// 创建整个活动数据集的备份
    Create {
        #[arg(long)]
        output: PathBuf,
        #[arg(long)]
        allow_incomplete: bool,
        #[arg(long)]
        encrypt: bool,
        #[arg(long, requires = "encrypt")]
        passphrase_stdin: bool,
    },
    /// 离线校验文件、附件及数据归属
    Verify(Input),
    /// 预检恢复，传入本次预检的确认值后执行
    Restore {
        #[command(flatten)]
        input: Input,
        /// 已存在的目标父目录，新数据集使用独立子目录
        #[arg(long)]
        target: PathBuf,
        /// 与独立 verify 返回的 archive_sha256 核对
        #[arg(long)]
        expect_sha256: Option<String>,
        /// 使用同一恢复预检的 confirmation 执行恢复
        #[arg(long)]
        confirm: Option<String>,
        #[arg(long)]
        no_activate: bool,
        #[arg(long)]
        allow_incomplete: bool,
    },
}

impl Backup {
    pub fn accepts_stdin(&self) -> bool {
        match self {
            Self::Create {
                passphrase_stdin, ..
            } => *passphrase_stdin,
            Self::Verify(input) | Self::Restore { input, .. } => input.passphrase_stdin,
        }
    }
}

fn code(err: BackupError) -> String {
    err.code().into()
}
fn path_str(path: &Path) -> Result<String> {
    path.to_str()
        .map(str::to_owned)
        .ok_or_else(|| "PATH_ENCODING".into())
}
fn session(paths: &StoragePaths, cli: &Cli) -> Result<Session> {
    let access = credentials::Credentials::open(
        Path::new(&paths.state),
        cli.credential_store,
        cli.unlock_fd,
        false,
    )?;
    Session::open(paths, None, access, crate::allow_debug_http())
}
fn revision(paths: &StoragePaths) -> Result<String> {
    native_locations_revision(paths.clone(), APP_ID.into()).map_err(code)
}

pub fn storage(paths: &StoragePaths, command: &Storage, cli: &Cli) -> Result<Value> {
    match command {
        Storage::Overview => {
            let inventory = native_storage_overview(paths.clone(), APP_ID.into());
            let mut choices = Vec::new();
            if inventory.registered {
                for d in native_dataset_choices(paths.clone(), APP_ID.into()).map_err(code)? {
                    choices.push(
                        json!({"dataset_id":d.dataset_id,"active":d.active,"path":d.display_path}),
                    );
                }
            }
            let mut result = json!(inventory);
            result["datasets"] = json!(choices);
            Ok(result)
        }
        Storage::Activate { id, yes } => {
            if !yes {
                return Err("CONFIRMATION_REQUIRED_DATASET".into());
            }
            let choices = native_dataset_choices(paths.clone(), APP_ID.into())
                .map_err(|_| "DATASET_NOT_REGISTERED")?;
            if !choices.iter().any(|d| d.dataset_id == id.to_string()) {
                return Err("DATASET_NOT_REGISTERED".into());
            }
            let s = session(paths, cli)?;
            s.app
                .activate_saved_dataset(
                    paths.clone(),
                    APP_ID.into(),
                    revision(paths)?,
                    id.to_string(),
                    s.allow_http,
                )
                .map_err(|_| "DATASET_ACTIVATION_FAILED")?;
            Ok(json!({"dataset_id":id.to_string(),"active":true}))
        }
    }
}
fn passphrase(stdin: bool, keep_bom: bool) -> Result<String> {
    if stdin {
        credentials::secret_line(&mut credentials::stdin_secrets(keep_bom))
    } else {
        credentials::hidden("备份口令")
    }
}
fn verified(input: &Input, stage: &str, keep_bom: bool) -> Result<Arc<NativeVerifiedBackup>> {
    let file = path_str(&input.file)?;
    let verify = |secret| {
        verify_native_backup(
            file.clone(),
            stage.into(),
            secret,
            BackupCancellation::new(),
        )
    };
    if input.passphrase_stdin {
        return verify(Some(passphrase(true, keep_bom)?)).map_err(code);
    }
    match verify(None) {
        Err(BackupError::Secret) => verify(Some(passphrase(false, keep_bom)?)).map_err(code),
        result => result.map_err(code),
    }
}
fn report(archive: &NativeVerifiedBackup) -> Result<Value> {
    let mut result: Value = serde_json::from_str(&archive.report_json().map_err(code)?)
        .map_err(|_| "INVALID_CORE_RESPONSE")?;
    result["archive_sha256"] = json!(archive.zip_sha256().map_err(code)?);
    Ok(result)
}

pub fn execute(paths: &StoragePaths, command: &Backup, cli: &Cli) -> Result<Value> {
    let tmp = tempfile::tempdir().map_err(|_| "STORAGE_TARGET_UNAVAILABLE")?;
    let stage = tmp.path().join("private");
    let stage_str = path_str(&stage)?;
    private_backup_staging(stage_str.clone()).map_err(code)?;
    match command {
        Backup::Create {
            output,
            allow_incomplete,
            encrypt,
            passphrase_stdin,
        } => {
            let s = session(paths, cli)?;
            let output = std::path::absolute(output).map_err(|_| "STORAGE_PATH_UNSAFE")?;
            let parent = output.parent().ok_or("STORAGE_PATH_UNSAFE")?;
            let safe = external_backup_directory(paths, APP_ID, parent)
                .map_err(|_| "STORAGE_PATH_UNSAFE")?;
            let destination = safe.join(output.file_name().ok_or("STORAGE_PATH_UNSAFE")?);
            let secret = encrypt
                .then(|| passphrase(*passphrase_stdin, cli.keep_stdin_bom))
                .transpose()?;
            if let Some(secret) = &secret
                && !passphrase_stdin
                && credentials::hidden("再次输入备份口令")? != *secret
            {
                return Err("BACKUP_PASSPHRASE_MISMATCH".into());
            }
            let manifest = s
                .app
                .create_backup(
                    &stage,
                    &destination,
                    BackupOptions {
                        preferences: None,
                        allow_incomplete: *allow_incomplete,
                        passphrase: secret.as_deref(),
                    },
                    &AtomicBool::new(false),
                )
                .map_err(code)?;
            Ok(
                json!({"backup_id":manifest.backup_id,"dataset_id":manifest.dataset_id,
                "output":output,"encrypted":encrypt,"completeness":manifest.completeness,
                "missing_count":manifest.missing_count().to_string()}),
            )
        }
        Backup::Verify(input) => report(verified(input, &stage_str, cli.keep_stdin_bom)?.as_ref()),
        Backup::Restore {
            input,
            target,
            confirm,
            expect_sha256,
            no_activate,
            allow_incomplete,
        } => {
            let archive = verified(input, &stage_str, cli.keep_stdin_bom)?;
            let mut result = report(&archive)?;
            if expect_sha256
                .as_ref()
                .is_some_and(|h| result["archive_sha256"].as_str() != Some(h))
            {
                return Err("BACKUP_SNAPSHOT_CHANGED".into());
            }
            let parent = std::path::absolute(target).map_err(|_| "STORAGE_PATH_UNSAFE")?;
            let planned = planned_directory(DirectoryChange::NewData, &parent, Uuid::new_v4())
                .map_err(|_| "STORAGE_PATH_UNSAFE")?;
            let canonical = planned.parent().ok_or("STORAGE_PATH_UNSAFE")?;
            let context = || {
                djhx_memo_core::storage_locations::cli_restore_context(paths, &parent)
                    .map_err(|_| "STORAGE_PATH_UNSAFE".to_string())
            };
            let before = context()?;
            let now = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_err(|_| "CLOCK_UNAVAILABLE")?
                .as_secs();
            let issued = match confirm {
                Some(token) => token
                    .split_once('.')
                    .and_then(|(ts, _)| ts.parse::<u64>().ok())
                    .filter(|ts| *ts <= now && now - ts <= 600)
                    .ok_or("RESTORE_CONFIRMATION_INVALID")?,
                None => now,
            };
            let intent = json!([
                "mxm-restore-v1",
                issued,
                result["archive_sha256"],
                canonical,
                !no_activate,
                allow_incomplete,
                paths.data,
                paths.config,
                paths.state,
                paths.cache,
                before
            ]);
            let confirmation = format!(
                "{issued}.{:x}",
                Sha256::digest(intent.to_string().as_bytes())
            );
            result["target_parent"] = json!(canonical);
            result["activate"] = json!(!no_activate);
            result["confirmation"] = json!(confirmation);
            result["restored"] = json!(false);
            if confirm.is_none() {
                return Ok(result);
            }
            if confirm.as_ref() != Some(&confirmation) {
                return Err("RESTORE_PLAN_CHANGED".into());
            }
            if result["completeness"] == "incomplete" && !allow_incomplete {
                return Err(code(BackupError::Incomplete));
            }
            let guard = Session::lock_installation(paths)?;
            if context()? != before {
                return Err("RESTORE_PLAN_CHANGED".into());
            }
            let access = credentials::Credentials::open(
                Path::new(&paths.state),
                cli.credential_store,
                cli.unlock_fd,
                false,
            )?;
            let s = Session::open_locked(paths, None, access, crate::allow_debug_http(), guard)?;
            let current_revision = revision(paths)?;
            if before
                .revision
                .as_ref()
                .is_some_and(|r| r != &current_revision)
            {
                return Err("RESTORE_PLAN_CHANGED".into());
            }
            let restored = s
                .app
                .restore_cli_backup(
                    archive,
                    RestoreDestination {
                        defaults: paths.clone(),
                        application_id: APP_ID.into(),
                        parent: path_str(&parent)?,
                        expected_revision: current_revision,
                        activate: !no_activate,
                        allow_incomplete: *allow_incomplete,
                        allow_insecure_http: s.allow_http,
                    },
                    BackupCancellation::new(),
                    &before,
                )
                .map_err(code)?;
            result["restored"] = json!(true);
            result["restored_dataset_id"] = json!(restored);
            Ok(result)
        }
    }
}
