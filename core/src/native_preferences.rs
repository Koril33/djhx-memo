//! Shared atomic preferences for the native desktop and Android clients.

use crate::{
    CoreError, StoragePaths,
    storage_paths::{file_exists, read_json, write_json},
};
use serde::{Deserialize, Serialize};
use std::{
    io::{self, Read, Write},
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
    #[serde(deserialize_with = "crate::dataset::nullable")]
    pub(crate) custom_base_url: Option<String>,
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
            "custom" => self.custom_base_url.as_deref().is_some_and(valid_mirror),
            _ => false,
        }
    }

    pub(crate) fn set_source(&mut self, source: &str, base: Option<String>) {
        self.source = source.into();
        self.custom_base_url = base;
    }
}

pub(crate) fn valid_mirror(raw: &str) -> bool {
    let Some((scheme, location)) = raw.split_once("://") else {
        return false;
    };
    let authority = location.split('/').next().unwrap_or_default();
    if !scheme.eq_ignore_ascii_case("https")
        || authority.is_empty()
        || authority.contains('@')
        || raw.len() > 2048
        || raw
            .chars()
            .any(|ch| ch.is_whitespace() || ch.is_control() || ch == '\\')
    {
        return false;
    }
    // Check the source before the URL parser normalizes dot segments.
    let encoded = raw.to_ascii_lowercase();
    let safe_escapes = encoded.split('%').skip(1).all(|part| {
        part.get(..2)
            .and_then(|hex| u8::from_str_radix(hex, 16).ok())
            .is_some_and(|byte| !byte.is_ascii_control() && !matches!(byte, b'/' | b'\\' | b'%'))
    });
    let safe_path = encoded.split_once("://").is_some_and(|(_, base)| {
        base.split('/').all(|part| {
            let segment = part.replace("%2e", ".");
            !matches!(segment.as_str(), "." | "..")
        })
    });
    safe_escapes
        && safe_path
        && reqwest::Url::parse(raw).is_ok_and(|url| {
            url.scheme() == "https"
                && url.host().is_some()
                && url.username().is_empty()
                && url.password().is_none()
                && url.query().is_none()
                && url.fragment().is_none()
        })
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
        value.validate().map_err(io::Error::other)?;
        Ok(value)
    }

    fn validate(&self) -> Result<(), CoreError> {
        if self.document_type != "preferences" {
            return Err(CoreError::PreferencesFormat);
        }
        if self.format_version != 1 {
            return Err(CoreError::PreferencesVersion);
        }
        if !self.display().valid() || !self.updates.valid() {
            return Err(CoreError::PreferencesFormat);
        }
        Ok(())
    }

    fn parse(bytes: &[u8]) -> Result<Self, CoreError> {
        if bytes.len() > 64 * 1024 {
            return Err(CoreError::PreferencesLimit);
        }
        let value: Self =
            serde_json::from_slice(bytes).map_err(|_| CoreError::PreferencesFormat)?;
        value.validate()?;
        Ok(value)
    }
}

/// Native access to the portable preferences file; its path is never supplied by WebView content.
#[derive(uniffi::Object)]
pub struct NativePreferences(PathBuf);

impl NativePreferences {
    pub(crate) fn check_document(bytes: &[u8]) -> Result<(), CoreError> {
        Document::parse(bytes).map(|_| ())
    }

    pub(crate) fn for_config(path: &Path) -> Self {
        Self(path.join("preferences.json"))
    }

    /// Reads a bounded regular file selected by the native application.
    pub fn read_selected_file(path: &Path) -> Result<Vec<u8>, CoreError> {
        let mut bytes = Vec::new();
        crate::attachments::open_input(path)
            .map_err(|_| CoreError::Storage)?
            .take(64 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| CoreError::Storage)?;
        if bytes.len() > 64 * 1024 {
            return Err(CoreError::PreferencesLimit);
        }
        Ok(bytes)
    }
}

#[uniffi::export]
impl NativePreferences {
    /// Attaches to the configuration root prepared by the platform.
    #[uniffi::constructor]
    pub fn new(paths: StoragePaths) -> Arc<Self> {
        Arc::new(Self::for_config(Path::new(&paths.config)))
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

    /// Exports only the portable settings. Callers publish through a native picker.
    pub fn export_document(&self) -> Result<Vec<u8>, CoreError> {
        let _lock = PREFERENCES_LOCK.lock().map_err(|_| CoreError::Storage)?;
        let settings = Document::load(&self.0).map_err(|_| CoreError::Storage)?;
        let mut bytes = serde_json::to_vec_pretty(&settings).map_err(|_| CoreError::Storage)?;
        bytes.push(b'\n');
        Ok(bytes)
    }

    /// Validates the immutable bytes retained by a native picker before confirmation.
    pub fn validate_document(&self, bytes: Vec<u8>) -> Result<(), CoreError> {
        Document::parse(&bytes).map(|_| ())
    }

    /// Revalidates and atomically replaces only preferences, preserving an invalid previous file.
    pub fn import_document(&self, bytes: Vec<u8>) -> Result<PresentationPreferences, CoreError> {
        self.import_checked(bytes, None)
    }
}

impl NativePreferences {
    fn original(&self) -> Result<(String, Option<Document>), CoreError> {
        use sha2::{Digest, Sha256};
        if !file_exists(&self.0).map_err(|_| CoreError::Storage)? {
            return Ok(("missing".to_string(), None));
        }
        let bytes = Self::read_selected_file(&self.0)?;
        Ok((
            format!("{:x}", Sha256::digest(&bytes)),
            Document::parse(&bytes).ok(),
        ))
    }

    /// Produce a local, non-secret description of exactly the proposed bytes.
    /// The opaque revision also binds missing and malformed destination files.
    pub fn review_import(&self, bytes: &[u8], zh: bool) -> Result<(String, String), CoreError> {
        let proposed = Document::parse(bytes)?;
        let _lock = PREFERENCES_LOCK.lock().map_err(|_| CoreError::Storage)?;
        let (revision, current) = self.original()?;
        let mut lines = Vec::new();
        let label = |cn: &'static str, en: &'static str| if zh { cn } else { en };
        if current.is_none() {
            lines.push(
                if revision == "missing" {
                    label("当前没有偏好文件。", "No current preferences file.")
                } else {
                    label(
                        "将保留无法读取的旧文件副本。",
                        "The damaged file will be preserved.",
                    )
                }
                .to_string(),
            );
        }
        let fields = |d: &Document| {
            let yn = |b| {
                if b {
                    label("开", "On")
                } else {
                    label("关", "Off")
                }
            };
            let policy = match d.updates.download_policy.as_str() {
                "any" => label(
                    "允许计费和未知网络",
                    "Including metered and unknown networks",
                ),
                "notify" => label("仅提醒", "Notify only"),
                _ => label("仅非计费网络", "Unmetered only"),
            };
            let mirror = match d.updates.custom_base_url.as_deref() {
                Some(s) => reqwest::Url::parse(s)
                    .map(|u| u.origin().ascii_serialization())
                    .unwrap_or_default(),
                None => d.updates.source.clone(),
            };
            [
                (label("语言", "Language"), d.language.clone()),
                (label("主题", "Theme"), d.theme.clone()),
                (label("时区", "Time zone"), d.time_zone.clone()),
                (
                    label("格式检查", "Markdown lint"),
                    yn(d.markdown_lint_enabled).into(),
                ),
                (
                    label("同步滚动", "Sync scrolling"),
                    yn(d.split_scroll_sync).into(),
                ),
                (label("编辑模式", "Editor mode"), d.editor_mode.clone()),
                (label("大纲", "Outline"), yn(d.outline_visible).into()),
                (
                    label("笔记列表", "Note list"),
                    yn(d.note_list_visible).into(),
                ),
                (
                    label("自动检查", "Auto check"),
                    yn(d.updates.auto_check).into(),
                ),
                (label("下载策略", "Download policy"), policy.into()),
                (label("来源", "Source"), mirror),
            ]
        };
        let previous = current.as_ref().map(fields);
        for (i, (name, value)) in fields(&proposed).into_iter().enumerate() {
            let old = previous.as_ref().map(|a| a[i].1.as_str()).unwrap_or("—");
            if old != value {
                lines.push(format!("{name} · {old} → {value}"));
            }
        }
        if current
            .as_ref()
            .is_some_and(|old| old.updates.custom_base_url != proposed.updates.custom_base_url)
        {
            lines.push(
                label(
                    "自定义镜像地址改变，确认前请核对来源。",
                    "Custom mirror address changed. Verify its source.",
                )
                .into(),
            );
        }
        if proposed.updates.auto_check && proposed.updates.download_policy == "any" {
            lines.push(
                label(
                    "将允许在计费和未知网络上自动下载。",
                    "Automatic downloads will use metered and unknown networks.",
                )
                .into(),
            );
        }
        if lines.is_empty() {
            lines.push(label("偏好无变化。", "No changes.").into());
        }
        Ok((
            revision,
            lines.join(
                "
",
            ),
        ))
    }

    pub(crate) fn import_checked(
        &self,
        bytes: Vec<u8>,
        expected: Option<&str>,
    ) -> Result<PresentationPreferences, CoreError> {
        let document = Document::parse(&bytes)?;
        let _lock = PREFERENCES_LOCK.lock().map_err(|_| CoreError::Storage)?;
        if let Some(expected) = expected
            && expected != self.original()?.0
        {
            return Err(CoreError::PreferencesBusy);
        }
        if file_exists(&self.0).map_err(|_| CoreError::Storage)? && Document::load(&self.0).is_err()
        {
            let original = Self::read_selected_file(&self.0)?;
            let saved = self
                .0
                .with_file_name(format!("preferences-invalid-{}.json", uuid::Uuid::new_v4()));
            let parent = saved.parent().ok_or(CoreError::Storage)?;
            let mut copy =
                tempfile::NamedTempFile::new_in(parent).map_err(|_| CoreError::Storage)?;
            copy.write_all(&original).map_err(|_| CoreError::Storage)?;
            copy.as_file().sync_all().map_err(|_| CoreError::Storage)?;
            copy.persist_noclobber(&saved)
                .map_err(|_| CoreError::Storage)?;
            #[cfg(unix)]
            std::fs::File::open(parent)
                .and_then(|dir| dir.sync_all())
                .map_err(|_| CoreError::Storage)?;
        }
        write_json(&self.0, &document).map_err(|_| CoreError::Storage)?;
        Ok(document.display())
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
    fn preview_cannot_overwrite_a_newly_repaired_file() {
        let temp = tempfile::tempdir().unwrap();
        let paths = crate::storage_paths::fixture_paths(temp.path());
        paths.initialize(crate::APPLICATION_ID).unwrap();
        let store = NativePreferences::new(paths);
        let original = store.export_document().unwrap();
        let mut change: serde_json::Value = serde_json::from_slice(&original).unwrap();
        change["updates"]["download_policy"] = "any".into();
        change["updates"]["source"] = "custom".into();
        change["updates"]["custom_base_url"] = "https://mirror.example/private-path".into();
        let bytes = serde_json::to_vec(&change).unwrap();
        for damaged in [false, true] {
            std::fs::remove_file(&store.0).unwrap();
            if damaged {
                std::fs::write(&store.0, b"{").unwrap();
            }
            let (revision, summary) = store.review_import(&bytes, false).unwrap();
            assert!(summary.contains("metered and unknown"));
            assert!(!summary.contains("private-path"));
            std::fs::write(&store.0, &original).unwrap();
            assert!(matches!(
                store.import_checked(bytes.clone(), Some(&revision)),
                Err(CoreError::PreferencesBusy)
            ));
            assert_eq!(store.export_document().unwrap(), original);
        }
    }

    #[test]
    fn portable_transfer_is_bounded_and_keeps_bad_originals_and_nonportable_state() {
        use crate::{APPLICATION_ID, UpdateService, storage_paths::fixture_paths};
        let temp = tempfile::tempdir().unwrap();
        let paths = fixture_paths(temp.path());
        paths.initialize(APPLICATION_ID).unwrap();
        let store = NativePreferences::new(paths.clone());
        let updater = UpdateService::new(
            paths.clone(),
            "system-managed".into(),
            "0.2.15".into(),
            0,
            APPLICATION_ID.into(),
        );
        let anchor = paths.bootstrap().join("replay-anchor.json");
        let saved_anchor = std::fs::read(&anchor).unwrap();
        let initial = store.export_document().unwrap();
        let mut document: serde_json::Value = serde_json::from_slice(&initial).unwrap();
        document["language"] = serde_json::json!("zh-CN");
        document["editor_mode"] = serde_json::json!("split");
        document["updates"]["auto_check"] = serde_json::json!(false);
        document["updates"]["source"] = serde_json::json!("github");
        let imported = serde_json::to_vec(&document).unwrap();

        let mut missing = document.clone();
        missing["updates"]
            .as_object_mut()
            .unwrap()
            .remove("custom_base_url");
        assert!(matches!(
            store.validate_document(serde_json::to_vec(&missing).unwrap()),
            Err(CoreError::PreferencesFormat)
        ));
        assert!(matches!(
            store.import_document(vec![0; 64 * 1024 + 1]),
            Err(CoreError::PreferencesLimit)
        ));
        assert_eq!(store.export_document().unwrap(), initial);

        std::fs::write(&store.0, b"damaged original").unwrap();
        let display = updater.import_preferences(imported).unwrap();
        assert_eq!(display.language, "zh-CN");
        assert_eq!(display.editor_mode, "split");
        let snapshot: serde_json::Value = serde_json::from_str(&updater.snapshot()).unwrap();
        assert_eq!(snapshot["auto_check"], false);
        assert_eq!(snapshot["download_source"], "github");
        assert_eq!(std::fs::read(anchor).unwrap(), saved_anchor);
        let copy = std::fs::read_dir(&paths.config)
            .unwrap()
            .flatten()
            .find(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("preferences-invalid-")
            })
            .unwrap()
            .path();
        assert_eq!(std::fs::read(copy).unwrap(), b"damaged original");
        assert_eq!(
            serde_json::from_slice::<serde_json::Value>(&store.export_document().unwrap()).unwrap(),
            document
        );
    }

    #[test]
    fn mirror_validation_rejects_encoded_segments_before_normalization() {
        assert!(valid_mirror("https://mirror.example.invalid/releases"));
        for input in [
            "https://mirror.example.invalid/a/../b",
            "https://mirror.example.invalid/a/%2e%2e/b",
            "https://mirror.example.invalid/a%2fb",
            "https://mirror.example.invalid/a%1fb",
            "https://mirror.example.invalid/a%5Cb",
            "https://mirror.example.invalid/a%252Fb",
            "https://user@mirror.example.invalid/",
        ] {
            assert!(!valid_mirror(input), "{input}");
        }
    }

    #[test]
    fn presentation_and_update_writes_preserve_each_others_options_and_corrupt_files() {
        let root = tempfile::tempdir().unwrap();
        let paths = crate::storage_paths::fixture_paths(root.path());
        crate::prepare_storage(paths.clone(), crate::APPLICATION_ID.into()).unwrap();
        let config = Path::new(&paths.config);
        let store = NativePreferences::new(paths.clone());
        change_updates(config, |u| u.set_source("github", None)).unwrap();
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
