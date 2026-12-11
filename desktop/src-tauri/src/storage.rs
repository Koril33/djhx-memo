//! Resolve OS roots before any native or WebView store is opened.

use djhx_memo_core::StoragePaths;
use djhx_memo_core::{NativePreferences, PresentationPreferences};
#[cfg(target_os = "linux")]
use std::env;
#[cfg(any(target_os = "linux", test))]
use std::path::PathBuf;
use std::sync::Arc;
use std::{io, path::Path};
use tauri::{AppHandle, Manager};

#[tauri::command]
pub(crate) fn read_presentation(
    store: tauri::State<'_, Arc<NativePreferences>>,
) -> Result<PresentationPreferences, &'static str> {
    store.presentation().map_err(|_| "PREFERENCES_STORAGE")
}

#[tauri::command]
pub(crate) fn write_presentation(
    store: tauri::State<'_, Arc<NativePreferences>>,
    display: PresentationPreferences,
) -> Result<(), &'static str> {
    store
        .set_presentation(display)
        .map_err(|_| "PREFERENCES_STORAGE")
}

pub(crate) fn resolve(
    app: &AppHandle,
    id: &str,
) -> Result<StoragePaths, Box<dyn std::error::Error>> {
    if !djhx_memo_core::valid_app_id(id) {
        return Err(
            io::Error::new(io::ErrorKind::InvalidInput, "invalid application identity").into(),
        );
    }
    #[cfg(target_os = "linux")]
    let roots = {
        let home = app.path().home_dir()?;
        let base = |var, relative| xdg(env::var_os(var).map(PathBuf::from), &home, relative);
        [
            base("XDG_DATA_HOME", ".local/share").join(id),
            base("XDG_CONFIG_HOME", ".config").join(id),
            base("XDG_STATE_HOME", ".local/state").join(id),
            base("XDG_CACHE_HOME", ".cache").join(id),
        ]
    };
    #[cfg(not(target_os = "linux"))]
    let roots = {
        // Tauri resolves data/local data through OS Known Folders on Windows.
        let local = app.path().local_data_dir()?.join(id);
        let roaming = app.path().data_dir()?.join(id);
        for parent in [&local, &roaming] {
            create_namespace(parent)?;
        }
        [
            local.join("data"),
            roaming.join("config"),
            local.join("state"),
            local.join("cache"),
        ]
    };
    #[cfg(target_os = "linux")]
    for path in &roots {
        // The core must inspect registered roots before creating a managed leaf.
        let parent = path
            .parent()
            .filter(|p| p.is_absolute())
            .ok_or_else(|| io::Error::from(io::ErrorKind::InvalidInput))?;
        std::fs::create_dir_all(parent)?;
    }
    let [data, config, state, cache] = roots.map(|path| path.into_os_string().into_string());
    let encoding = |_| io::Error::new(io::ErrorKind::InvalidInput, "storage path is not Unicode");
    Ok(StoragePaths {
        data: data.map_err(encoding)?,
        config: config.map_err(encoding)?,
        state: state.map_err(encoding)?,
        cache: cache.map_err(encoding)?,
    })
}

#[cfg(not(target_os = "linux"))]
fn create_namespace(path: &Path) -> io::Result<()> {
    let parent = path
        .parent()
        .filter(|p| p.is_absolute())
        .ok_or(io::ErrorKind::InvalidInput)?;
    std::fs::create_dir_all(parent)?;
    djhx_memo_core::private_directory(path)
}

#[cfg(any(target_os = "linux", test))]
fn xdg(setting: Option<PathBuf>, home: &Path, suffix: &str) -> PathBuf {
    setting
        .filter(|path| {
            path.is_absolute()
                && !path
                    .components()
                    .any(|part| part == std::path::Component::ParentDir)
        })
        .unwrap_or_else(|| home.join(suffix))
}

#[cfg(test)]
mod tests {
    use super::xdg;
    use std::path::{Path, PathBuf};

    #[test]
    fn xdg_rejects_missing_empty_and_relative_values() {
        let home = std::env::temp_dir().join("example-home");
        for value in [
            None,
            Some(PathBuf::new()),
            Some("relative".into()),
            Some(home.join("../alias")),
        ] {
            assert_eq!(xdg(value, &home, ".local/state"), home.join(".local/state"));
        }
        let explicit = home.join("custom-state");
        assert_eq!(
            xdg(Some(explicit.clone()), &home, ".local/state"),
            Path::new(&explicit)
        );
    }
}
