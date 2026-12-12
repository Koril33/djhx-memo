//! Bounded private storage inventory and the user-facing redacted report.

use crate::{
    CoreError, StoragePaths,
    storage_paths::{check_private_directory, linked},
};
use serde::Serialize;
use std::{fs, io, path::Path};

/// One categorized storage location. Path-bearing records remain in native settings.
#[derive(Clone, Serialize, uniffi::Record)]
pub struct NativeStorageCategory {
    /// Stable category, not an account or space identifier.
    pub category: String,
    /// Local path when this category has a stable location.
    pub path: Option<String>,
    /// Whether the platform default, saved choice or fixed bootstrap governs the path.
    pub source: String,
    /// Whether the directory exists and can be inspected.
    pub readable: bool,
    /// Whether ordinary application writes are allowed here.
    pub writable: bool,
    /// Bounded logical file sizes. Unknown stays null.
    pub bytes: Option<u64>,
    /// Whether this category can be selected for an application backup.
    pub backup_scope: String,
    /// Whether the location stores data privately or is explicitly chosen by the user.
    pub access: String,
}

/// A snapshot of the main native settings storage inventory.
#[derive(Clone, Serialize, uniffi::Record)]
pub struct NativeStorageOverview {
    /// Whether a valid fixed location manifest was read.
    pub registered: bool,
    /// The location compare-and-swap revision.
    pub locations_revision: Option<String>,
    /// Active root, and the other application storage categories.
    pub categories: Vec<NativeStorageCategory>,
    /// Number of data sets registered to this context.
    pub datasets_total: u32,
    /// Number of retained source roots which cannot become writable.
    pub retired_sources: u32,
}

fn size(path: &Path, remaining: &mut usize, depth: u32) -> io::Result<u64> {
    if *remaining == 0 || depth == 0 {
        return Err(crate::storage_paths::invalid());
    }
    *remaining -= 1;
    let meta = fs::symlink_metadata(path)?;
    if linked(&meta) {
        return Err(crate::storage_paths::invalid());
    }
    if meta.is_file() {
        return Ok(meta.len());
    }
    let mut total = 0u64;
    for entry in fs::read_dir(path)? {
        let len = size(&entry?.path(), remaining, depth - 1)?;
        total = total
            .checked_add(len)
            .ok_or_else(crate::storage_paths::invalid)?;
    }
    Ok(total)
}

fn info(
    category: &str,
    path: Option<String>,
    source: &str,
    backup_scope: &str,
    access: &str,
) -> NativeStorageCategory {
    let file_path = path.as_deref().map(Path::new);
    let readable = file_path.is_some_and(|p| {
        fs::symlink_metadata(p).is_ok_and(|meta| !linked(&meta) && meta.is_dir())
            && fs::read_dir(p).is_ok()
    });
    let writable = readable && file_path.is_some_and(app_writable);
    let bytes = file_path.and_then(|p| size(p, &mut 25_000, 9).ok());
    NativeStorageCategory {
        category: category.into(),
        path,
        source: source.into(),
        readable,
        writable,
        bytes,
        backup_scope: backup_scope.into(),
        access: access.into(),
    }
}

fn app_writable(path: &Path) -> bool {
    if check_private_directory(path).is_err()
        || !fs::metadata(path).is_ok_and(|meta| !meta.permissions().readonly())
    {
        return false;
    }
    #[cfg(unix)]
    if rustix::fs::statvfs(path).is_ok_and(|volume| {
        volume
            .f_flag
            .contains(rustix::fs::StatVfsMountFlags::RDONLY)
    }) {
        return false;
    }
    true
}

/// Reads actual locations and prices the scan with fixed entry/depth limits.
/// A damaged manifest can be inspected without creating new files.
#[uniffi::export]
pub fn native_storage_overview(
    defaults: StoragePaths,
    application_id: String,
) -> NativeStorageOverview {
    let catalog = defaults
        .read_context(&application_id)
        .and_then(|context| defaults.read_locations(&context))
        .ok();
    let selected = catalog
        .as_ref()
        .map_or_else(|| defaults.clone(), |catalog| catalog.paths());
    let mut categories = Vec::new();
    let roots = [
        ("data", &selected.data, &defaults.data, "notes"),
        (
            "config",
            &selected.config,
            &defaults.config,
            "preferences_optional",
        ),
        ("state", &selected.state, &defaults.state, "excluded"),
        ("cache", &selected.cache, &defaults.cache, "excluded"),
    ];
    for (category, path, default, scope) in roots {
        let source = if path == default {
            "platform_default"
        } else {
            "saved"
        };
        categories.push(info(category, Some(path.clone()), source, scope, "private"));
    }
    categories.push(info(
        "bootstrap",
        defaults.bootstrap().into_os_string().into_string().ok(),
        "fixed_bootstrap",
        "excluded",
        "private",
    ));
    let updater = Path::new(&selected.cache).join("updates");
    categories.push(info(
        "updates",
        updater.into_os_string().into_string().ok(),
        "derived",
        "excluded",
        "private",
    ));
    let framework = if cfg!(target_os = "android") {
        // Android's package framework stores are system-controlled within the private sandbox.
        None
    } else {
        Path::new(&selected.cache)
            .join("webview")
            .into_os_string()
            .into_string()
            .ok()
    };
    if application_id != "site.djhx.memo.cli" {
        categories.push(info(
            "framework",
            framework,
            "platform",
            "excluded",
            "private",
        ));
    }
    if cfg!(target_os = "linux") && application_id == "site.djhx.memo.cli" {
        let vault = Path::new(&defaults.state).join("credentials");
        categories.push(info(
            "encrypted_credentials",
            vault.to_str().map(str::to_owned),
            "fixed_state",
            "excluded",
            "private",
        ));
    }
    categories.push(info(
        "credentials",
        None,
        "platform",
        "excluded",
        "system_service",
    ));
    categories.push(info(
        "backup_target",
        None,
        "user_choice",
        "excluded",
        "user_files",
    ));
    NativeStorageOverview {
        registered: catalog.is_some(),
        locations_revision: catalog.as_ref().map(|catalog| catalog.revision.clone()),
        categories,
        datasets_total: catalog
            .as_ref()
            .map_or(0, |catalog| catalog.datasets.len() as u32),
        retired_sources: catalog.map_or(0, |catalog| {
            catalog
                .datasets
                .iter()
                .map(|dataset| dataset.retired_locations.len() as u32)
                .sum()
        }),
    }
}

/// Serializes the same overview shown for confirmation. Device, account and credential
/// identifiers are absent. Path inclusion is separately authorized by the native settings UI.
#[uniffi::export]
pub fn storage_manifest(
    overview: NativeStorageOverview,
    include_paths: bool,
) -> Result<String, CoreError> {
    let categories = overview
        .categories
        .into_iter()
        .map(|mut category| {
            if !include_paths {
                category.path = None;
            }
            category
        })
        .collect::<Vec<_>>();
    let report = serde_json::json!({
        "document_type": "storage_manifest",
        "format_version": 1,
        "includes_paths": include_paths,
        "categories": categories,
    });
    let text = serde_json::to_string_pretty(&report).map_err(|_| CoreError::Storage)?;
    if text.len() > 256 * 1024 {
        return Err(CoreError::Storage);
    }
    Ok(format!("{text}\n"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::storage_paths::{APPLICATION_ID, fixture_paths};

    #[test]
    fn report_uses_unknown_counts_and_never_exports_paths_by_default() {
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        let survey = native_storage_overview(paths.clone(), APPLICATION_ID.into());
        assert!(!survey.registered);
        assert!(survey.categories[0].bytes.is_none());
        assert!(
            !storage_manifest(survey.clone(), false)
                .unwrap()
                .contains(&serde_json::to_string(&paths.data).unwrap())
        );
        assert!(
            storage_manifest(survey, true)
                .unwrap()
                .contains(&serde_json::to_string(&paths.data).unwrap())
        );
    }
}
