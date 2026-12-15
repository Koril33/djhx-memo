use crate::{Cli, Result, credentials, install_layout, storage::APP_ID, update};
use djhx_memo_core::{StoragePaths, inspect_account_queues, native_storage_overview};
use serde_json::{Value, json};
use std::{
    env, fs,
    path::{Path, PathBuf},
};

#[cfg(unix)]
fn executable(path: &Path) -> bool {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    path.is_file()
        && CString::new(path.as_os_str().as_bytes())
            .is_ok_and(|p| unsafe { libc::access(p.as_ptr(), libc::X_OK) == 0 })
}

#[cfg(windows)]
fn executable(path: &Path) -> bool {
    path.is_file()
}

fn installation() -> Result<Value> {
    let exe = env::current_exe().map_err(|_| "EXECUTABLE_UNAVAILABLE")?;
    let channel = update::channel(&exe);
    let command = if channel == "standalone" {
        exe.with_file_name(install_layout::LAUNCHER)
    } else {
        exe
    };
    let identity = command
        .canonicalize()
        .map_err(|_| "EXECUTABLE_UNAVAILABLE")?;
    #[cfg(windows)]
    let names: Vec<String> = {
        // PowerShell also resolves .ps1 even when it is absent from PATHEXT.
        let extensions = env::var("PATHEXT").unwrap_or_else(|_| ".COM;.EXE;.BAT;.CMD".into());
        std::iter::once(".ps1")
            .chain(extensions.split(';'))
            .filter(|ext| {
                ext.len() > 1
                    && ext.starts_with('.')
                    && ext[1..].chars().all(|c| c.is_ascii_alphanumeric())
            })
            .map(|ext| format!("mxm{}", ext.to_ascii_lowercase()))
            .collect()
    };
    #[cfg(unix)]
    let names = ["mxm"];
    let mut conflicts = Vec::<PathBuf>::new();
    let mut first = None;
    if let Some(path) = env::var_os("PATH") {
        for dir in env::split_paths(&path) {
            for name in &names {
                let candidate = dir.join(name);
                if !executable(&candidate) {
                    continue;
                }
                let Ok(real) = candidate.canonicalize() else {
                    continue;
                };
                let absolute = std::path::absolute(candidate).map_err(|_| "PATH_UNAVAILABLE")?;
                first.get_or_insert(absolute.clone());
                if real != identity && !conflicts.contains(&absolute) {
                    conflicts.push(absolute);
                }
            }
        }
    }
    Ok(
        json!({"channel":channel, "invocation_path":command, "path_command":first,
        "path_conflicts":conflicts}),
    )
}

// Keep useful default suffixes, but never disclose a user-selected storage location.
fn redacted_path(cli: &Cli, category: &str, source: &str, path: &Path) -> String {
    if source != "saved" {
        if let Some(root) = &cli.root
            && let Ok(relative) = path.strip_prefix(root)
        {
            return format!("$ROOT/{}", relative.display());
        }
        #[cfg(unix)]
        {
            let var = match category {
                "bootstrap" | "state" => "XDG_STATE_HOME",
                "cache" => "XDG_CACHE_HOME",
                "config" => "XDG_CONFIG_HOME",
                _ => "XDG_DATA_HOME",
            };
            if let Some(base) = env::var_os(var)
                && let Ok(relative) = path.strip_prefix(base)
            {
                return format!("${var}/{}", relative.display());
            }
        }
        if let Some(home) = env::home_dir()
            && let Ok(relative) = path.strip_prefix(home)
        {
            return format!("~/{}", relative.display());
        }
    }
    format!("<{category}>")
}

pub fn report(cli: &Cli, paths: StoragePaths) -> Result<Value> {
    let existing = Path::new(&paths.state)
        .join("bootstrap")
        .try_exists()
        .map_err(|_| "STATE_UNAVAILABLE")?;
    let inventory = native_storage_overview(paths.clone(), APP_ID.into());
    let mut roots = Vec::new();
    for category in inventory.categories {
        if !matches!(
            category.category.as_str(),
            "data" | "config" | "state" | "cache" | "bootstrap"
        ) {
            continue;
        }
        let path = category.path.as_deref().map(Path::new);
        let exists = path.and_then(|path| match fs::symlink_metadata(path) {
            Ok(_) => Some(true),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(false),
            Err(_) => None,
        });
        let source = if cli.root.is_some() && category.source == "platform_default" {
            "explicit_root"
        } else {
            &category.source
        };
        roots.push(
            json!({"root":category.category,"source":source,"path":path.map(|p| redacted_path(cli, &category.category, &category.source, p)), "exists":exists,
            "readable":category.readable,"writable":category.writable}),
        );
    }
    let binding = if existing {
        djhx_memo_core::inspect_cli_binding(&paths, cli.space.as_deref(), crate::allow_debug_http())
    } else if cli.space.as_deref().is_some_and(|p| p != "local") {
        Err("SPACE_UNAVAILABLE")
    } else if [
        Path::new(&paths.data).join("storage.json"),
        Path::new(&paths.state).join("device-state.json"),
    ]
    .iter()
    .any(|p| p.try_exists().unwrap_or(true))
    {
        Err("CLI_DEVICE_STATE_INVALID")
    } else {
        Ok(Default::default())
    };
    let (r, queues) = inspect_account_queues(paths, APP_ID.into(), crate::allow_debug_http());
    let complete = r.registry_valid && !r.transaction_pending && queues.unavailable == 0;
    let state = if !existing {
        "uninitialized"
    } else if !complete {
        "unavailable"
    } else if queues.accounts == 0 {
        "local_only"
    } else {
        "account"
    };
    let credential = match binding {
        Ok(binding) => credentials::diagnose(&binding, cli.credential_store, cli.unlock_fd)?,
        Err(code) => json!({"available":false,"error":code,"reason":"invalid_registration"}),
    };
    let healthy = credential["available"] != false
        && credential["error"].is_null()
        && roots
            .iter()
            .all(|c| c["exists"] == false || (c["readable"] == true && c["writable"] == true))
        && (!existing
            || (complete && r.unavailable_spaces.is_empty() && r.unregistered_spaces.is_empty()));
    Ok(
        json!({"initialized":existing,"registry_valid":r.registry_valid,
        "previous_registry_available":r.previous_registry_available,"transaction_pending":r.transaction_pending,
        "unavailable_spaces":r.unavailable_spaces,"unregistered_spaces":r.unregistered_spaces,"healthy":healthy,
        "storage_roots":roots,"credentials":credential,"installation":installation()?,
        "sync":{"state":state,"accounts":r.registry_valid.then_some(queues.accounts),
            "pending_notes":complete.then_some(queues.pending_notes),
            "bootstrapping_accounts":complete.then_some(queues.bootstrapping)}}),
    )
}
