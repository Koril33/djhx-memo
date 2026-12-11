//! Shared atomic preferences for the native desktop and Android clients.

use crate::{
    CoreError, StoragePaths,
    storage_paths::{file_exists, read_json, write_json},
};
use serde::{Deserialize, Serialize};
use std::{
    io,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

static PREFERENCES_LOCK: Mutex<()> = Mutex::new(());

/// Portable presentation choices. Platform-inapplicable fields survive edits.
#[derive(Clone, Debug, Deserialize, Serialize, uniffi::Record)]
#[serde(deny_unknown_fields)]
pub struct PresentationPreferences {
    /// UI language choice.
    pub language: String,
    /// UI theme choice.
    pub theme: String,
    /// Display time zone.
    pub time_zone: String,
    /// Enables Markdown lint on supporting platforms.
    pub markdown_lint_enabled: bool,
    /// Synchronizes scrolling in desktop split mode.
    pub split_scroll_sync: bool,
    /// Last manually selected desktop mode.
    pub editor_mode: String,
    /// Desktop outline visibility.
    pub outline_visible: bool,
    /// Desktop note list visibility.
    pub note_list_visible: bool,
}

impl Default for PresentationPreferences {
    fn default() -> Self {
        Self {
            language: "system".into(),
            theme: "system".into(),
            time_zone: "Asia/Shanghai".into(),
            markdown_lint_enabled: false,
            split_scroll_sync: true,
            editor_mode: "source".into(),
            outline_visible: false,
            note_list_visible: true,
        }
    }
}

impl PresentationPreferences {
    fn valid(&self) -> bool {
        matches!(self.language.as_str(), "system" | "en" | "zh-CN")
            && matches!(self.theme.as_str(), "system" | "light" | "dark")
            && matches!(self.time_zone.as_str(), "system" | "UTC" | "Asia/Shanghai")
            && matches!(self.editor_mode.as_str(), "source" | "preview" | "split")
    }
}

#[derive(Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct UpdatePreferences {
    pub(crate) auto_check: bool,
    pub(crate) download_policy: String,
    pub(crate) source: String,
    custom_base_url: Option<String>,
}

impl Default for UpdatePreferences {
    fn default() -> Self {
        Self {
            auto_check: true,
            download_policy: "unmetered".into(),
            source: "memo".into(),
            custom_base_url: None,
        }
    }
}

impl UpdatePreferences {
    fn valid(&self) -> bool {
        matches!(
            self.download_policy.as_str(),
            "notify" | "unmetered" | "any"
        ) && match self.source.as_str() {
            "memo" | "github" => self.custom_base_url.is_none(),
            // S6 validates and enables custom mirror transport. Preserve a valid HTTPS
            // field without letting S1 silently change which host is used.
            "custom" => self.custom_base_url.as_deref().is_some_and(|url| {
                url.len() <= 2048
                    && reqwest::Url::parse(url).is_ok_and(|url| {
                        url.scheme() == "https"
                            && url.host().is_some()
                            && url.username().is_empty()
                            && url.password().is_none()
                            && url.query().is_none()
                            && url.fragment().is_none()
                    })
            }),
            _ => false,
        }
    }

    pub(crate) fn set_source(&mut self, source: &str) {
        self.source = source.into();
        self.custom_base_url = None;
    }
}

// Explicit fields reject both duplicate and unknown keys through serde. A nested
// display object would not match the portable Preferences schema.
#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Document {
    document_type: String,
    format_version: u32,
    language: String,
    theme: String,
    time_zone: String,
    markdown_lint_enabled: bool,
    split_scroll_sync: bool,
    editor_mode: String,
    outline_visible: bool,
    note_list_visible: bool,
    updates: UpdatePreferences,
}
impl Document {
    fn new(display: PresentationPreferences, updates: UpdatePreferences) -> Self {
        Self {
            document_type: "preferences".into(),
            format_version: 1,
            language: display.language,
            theme: display.theme,
            time_zone: display.time_zone,
            markdown_lint_enabled: display.markdown_lint_enabled,
            split_scroll_sync: display.split_scroll_sync,
            editor_mode: display.editor_mode,
            outline_visible: display.outline_visible,
            note_list_visible: display.note_list_visible,
            updates,
        }
    }
    fn display(&self) -> PresentationPreferences {
        PresentationPreferences {
            language: self.language.clone(),
            theme: self.theme.clone(),
            time_zone: self.time_zone.clone(),
            markdown_lint_enabled: self.markdown_lint_enabled,
            split_scroll_sync: self.split_scroll_sync,
            editor_mode: self.editor_mode.clone(),
            outline_visible: self.outline_visible,
            note_list_visible: self.note_list_visible,
        }
    }
    fn load(path: &Path) -> io::Result<Self> {
        let value: Self = read_json(path)?;
        if value.document_type != "preferences"
            || value.format_version != 1
            || !value.display().valid()
            || !value.updates.valid()
        {
            return Err(io::ErrorKind::InvalidData.into());
        }
        Ok(value)
    }
}

/// Native access to the portable preferences file; its path is never supplied by WebView content.
#[derive(uniffi::Object)]
pub struct NativePreferences(PathBuf);

#[uniffi::export]
impl NativePreferences {
    /// Attaches to the configuration root prepared by the platform.
    #[uniffi::constructor]
    pub fn new(paths: StoragePaths) -> Arc<Self> {
        Arc::new(Self(Path::new(&paths.config).join("preferences.json")))
    }

    /// Reads the current native display settings or returns a redacted storage error.
    pub fn presentation(&self) -> Result<PresentationPreferences, CoreError> {
        let _lock = PREFERENCES_LOCK.lock().map_err(|_| CoreError::Storage)?;
        Document::load(&self.0)
            .map(|value| value.display())
            .map_err(|_| CoreError::Storage)
    }

    /// Atomically updates display fields while preserving the update-policy fields.
    pub fn set_presentation(&self, display: PresentationPreferences) -> Result<(), CoreError> {
        let _lock = PREFERENCES_LOCK.lock().map_err(|_| CoreError::Storage)?;
        if !display.valid() {
            return Err(CoreError::Storage);
        }
        let current = Document::load(&self.0).map_err(|_| CoreError::Storage)?;
        write_json(&self.0, &Document::new(display, current.updates))
            .map_err(|_| CoreError::Storage)
    }
}

pub(crate) fn initialize(config: &Path) -> io::Result<()> {
    let _lock = PREFERENCES_LOCK
        .lock()
        .map_err(|_| io::Error::other("preferences lock"))?;
    let path = config.join("preferences.json");
    if !file_exists(&path)? {
        write_json(
            &path,
            &Document::new(
                PresentationPreferences::default(),
                UpdatePreferences::default(),
            ),
        )?;
    }
    Ok(())
}

pub(crate) fn updates(config: &Path) -> io::Result<UpdatePreferences> {
    let _lock = PREFERENCES_LOCK
        .lock()
        .map_err(|_| io::Error::other("preferences lock"))?;
    Document::load(&config.join("preferences.json")).map(|value| value.updates)
}

pub(crate) fn change_updates(
    config: &Path,
    change: impl FnOnce(&mut UpdatePreferences),
) -> io::Result<()> {
    let _lock = PREFERENCES_LOCK
        .lock()
        .map_err(|_| io::Error::other("preferences lock"))?;
    let path = config.join("preferences.json");
    let mut current = Document::load(&path)?;
    change(&mut current.updates);
    if !current.updates.valid() {
        return Err(io::ErrorKind::InvalidData.into());
    }
    write_json(&path, &current)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presentation_and_update_writes_preserve_each_others_options_and_corrupt_files() {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::storage_paths::fixture_paths(root.path());
        crate::prepare_storage(paths.clone(), crate::APPLICATION_ID.into()).unwrap();
        let config = Path::new(&paths.config);
        let store = NativePreferences::new(paths.clone());
        change_updates(config, |u| u.set_source("github")).unwrap();
        let display = PresentationPreferences {
            theme: "dark".into(),
            ..store.presentation().unwrap()
        };
        store.set_presentation(display.clone()).unwrap();
        assert_eq!(updates(config).unwrap().source, "github");
        change_updates(config, |u| u.auto_check = false).unwrap();
        assert_eq!(store.presentation().unwrap().theme, "dark");
        let damaged = config.join("preferences.json");
        std::fs::write(&damaged, b"{").unwrap();
        assert!(store.set_presentation(display).is_err());
        assert_eq!(std::fs::read(damaged).unwrap(), b"{");
    }
}
