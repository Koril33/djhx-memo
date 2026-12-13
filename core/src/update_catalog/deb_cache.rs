//! Distribution and installation have separate trust boundaries. A deferred
//! identity check can keep bytes but must never issue an installation receipt.
use super::*;

impl Runtime {
    pub(super) fn probe_key(&self) -> String {
        format!(
            "{}:{}:{}",
            self.schedule.instance,
            self.export_stamp().as_deref().unwrap_or_default(),
            matches!(self.phase, "ready" | "preparing")
        )
    }

    pub(super) fn install_limit(&self) -> Option<&'static str> {
        if self.deb_block != Some("transaction")
            && self.deb_checked.as_ref() != Some(&self.probe_key())
        {
            return Some("checking");
        }
        self.deb_block
    }

    pub(super) fn export_stamp(&self) -> Option<String> {
        let release = self.candidate.as_ref()?;
        let binding = json!([
            self.schedule.instance,
            LINUX_DEB,
            release.version,
            release.sha256,
            self.source_generation,
            self.source,
            self.downloaded_from,
            self.observed_package_url
        ]);
        Some(format!("{:x}", Sha256::digest(binding.to_string())))
    }
}

impl UpdateService {
    pub(super) fn check_export(&self, s: &Runtime, stamp: Option<&str>) -> Result<()> {
        if s.phase != "ready"
            || !s.catalog_verified
            || s.source_error.is_some()
            || s.schedule.changing
            || self.source_changing.load(Ordering::Acquire)
            || s.schedule.task.is_some()
            || (self.target == LINUX_DEB && s.deb_block == Some("transaction"))
        {
            return Err("UPDATE_UNAVAILABLE");
        }
        s.ensure_live()?;
        if stamp.is_some() && s.export_stamp().as_deref() != stamp {
            return Err("UPDATE_CHANGED");
        }
        Ok(())
    }

    /// Bind a native chooser to the verified candidate. The native lease
    /// returned by authorize is held across the no-overwrite file publication.
    pub fn export_verified_deb<G>(
        &self,
        target: &Path,
        stamp: &str,
        authorize: impl FnOnce(&File) -> std::result::Result<G, &'static str>,
    ) -> std::result::Result<G, &'static str> {
        if self.target != LINUX_DEB {
            return Err("UPDATE_UNSUPPORTED");
        }
        self.export_selected(target, Some(stamp), authorize)
    }

    /// Capture the current package and readiness transition before a slow probe.
    pub fn begin_linux_probe(&self) -> Option<String> {
        if self.target != LINUX_DEB {
            return None;
        }
        let mut s = self.state.lock().ok()?;
        if s.phase == "preparing" || s.schedule.task == Some(Action::Prepare) {
            return None;
        }
        let id = uuid::Uuid::new_v4();
        let key = format!("{}:{id}", s.probe_key());
        s.deb_probe = Some(id);
        if s.deb_block != Some("transaction") {
            s.deb_block = Some("checking");
        }
        Some(key)
    }

    /// Reject late results, including an availability probe completing after
    /// the package has become ready or a fresh source has been selected.
    pub fn finish_linux_probe(&self, key: &str, reason: Option<&'static str>) -> bool {
        self.update_install_limit(Some(key), reason)
    }

    /// A local denial at handoff takes precedence over a previous advisory probe.
    pub fn linux_install_limit(&self, reason: Option<&'static str>) {
        self.update_install_limit(None, reason);
    }

    fn update_install_limit(&self, key: Option<&str>, reason: Option<&'static str>) -> bool {
        if self.target != LINUX_DEB {
            return false;
        }
        let Ok(mut s) = self.state.lock() else {
            return false;
        };
        let current = s.probe_key();
        if let Some(key) = key
            && !s
                .deb_probe
                .is_some_and(|id| key == format!("{current}:{id}"))
        {
            return false;
        }
        s.deb_probe = None;
        s.deb_checked = Some(current);
        s.deb_block = reason.map(|r| match r {
            "checking" | "transaction" | "ownership" | "version" | "held" | "tools"
            | "authorization" | "apt_plan" => r,
            _ => "unknown",
        });
        true
    }

    /// Revalidates a pending DEB without any network activity. A policy change
    /// or a different catalog may supersede this operation at any time.
    pub fn recheck_deb(&self) -> String {
        let result = (|| {
            if self.target != LINUX_DEB {
                return Err("UPDATE_UNSUPPORTED");
            }
            let _op = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
            {
                let state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
                if state.phase != "pending_verification" || !state.catalog_verified {
                    return Ok(());
                }
                state.ensure_live()?;
                if self.source_changing.load(Ordering::Acquire) || state.schedule.changing {
                    return Err("UPDATE_BUSY");
                }
                self.canceled.store(false, Ordering::Release);
            }
            self.restore_package()
        })();
        if let Err(code) = result
            && !matches!(code, "UPDATE_BUSY" | "UPDATE_UNSUPPORTED")
        {
            self.fail(code);
        }
        result.err().unwrap_or("OK").into()
    }

    pub(super) fn cache_pair_present(&self) -> Result<bool> {
        let pair = |file: PathBuf, meta: PathBuf| -> Result<bool> {
            Ok(file_exists(&file).map_err(|_| "UPDATE_STORAGE")?
                && file_exists(&meta).map_err(|_| "UPDATE_STORAGE")?)
        };
        let (bytes, receipt) = self.pending_paths();
        Ok(
            pair(self.package_path(), self.root.join("package-receipt.json"))?
                || (self.target == LINUX_DEB && pair(bytes, receipt)?),
        )
    }

    pub(super) fn pending_paths(&self) -> (PathBuf, PathBuf) {
        (
            self.root.join("package-pending.bin"),
            self.root.join("package-pending.json"),
        )
    }

    pub(super) fn remove_pending(&self) -> Result<()> {
        if self.target != LINUX_DEB {
            return Ok(());
        }
        crate::storage_paths::check_private_directory(&self.root).map_err(|_| "UPDATE_STORAGE")?;
        let (bytes, meta) = self.pending_paths();
        for file in [meta, bytes] {
            if file_exists(&file).map_err(|_| "UPDATE_STORAGE")? {
                fs::remove_file(file).map_err(|_| "UPDATE_STORAGE")?;
            }
        }
        Ok(())
    }

    pub(super) fn discard_changed_pending(
        &self,
        state: &mut Runtime,
        source: DownloadSource,
        base: &Option<String>,
    ) -> Result<()> {
        if self.target == LINUX_DEB && (state.source != source || &state.custom_base_url != base) {
            let pending = file_exists(&self.pending_paths().1).map_err(|_| "UPDATE_STORAGE")?;
            self.remove_pending()?;
            if pending && state.phase == "pending_verification" {
                state.cached = self.cache_pair_present()?;
                state.phase = if state.candidate.is_some() {
                    "available"
                } else {
                    "idle"
                };
                state.downloaded = 0;
                state.observed_package_url = None;
                state.downloaded_from = None;
            }
        }
        Ok(())
    }

    /// Returns true only if this call handled the whole restore, including a
    /// pending identity check. Keep the original source until its binding is verified.
    pub(super) fn restore_pending(
        &self,
        release: &Release,
        existing: Option<&PackageReceipt>,
    ) -> Result<bool> {
        let (bytes, path) = self.pending_paths();
        if !file_exists(&path).map_err(|_| "UPDATE_STORAGE")? {
            if file_exists(&bytes).map_err(|_| "UPDATE_STORAGE")? {
                self.remove_pending()?;
            }
            return Ok(false);
        }
        if existing.is_some_and(|p| p.version == release.version && p.sha256 == release.sha256)
            && self.verify_cached_package(release).is_ok()
        {
            self.remove_pending()?;
            return Ok(false);
        }
        let Ok(receipt) = read_json::<PackageReceipt>(&path) else {
            self.remove_pending()?;
            self.state.lock().map_err(|_| "UPDATE_STORAGE")?.cached = self.cache_pair_present()?;
            return Err("UPDATE_PACKAGE");
        };
        let same_source = self.state.lock().map_err(|_| "UPDATE_STORAGE")?.source == receipt.source;
        if receipt.version != release.version || receipt.sha256 != release.sha256 || !same_source {
            self.remove_pending()?;
            return Ok(false);
        }
        let result = self
            .verify_receipt(release, &receipt)
            .and_then(|_| self.verify_file_at(bytes.clone(), release));
        let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        state.ensure_live()?;
        if self.source_changing.load(Ordering::Acquire) {
            return Err("UPDATE_BUSY");
        }
        self.check_cancellation()?;
        if state.candidate.as_ref() != Some(release) {
            return Err("UPDATE_CHANGED");
        }
        match result {
            Ok(()) => {
                self.publish_received(&mut state, &bytes, release, receipt, false)?;
                self.remove_pending()?;
            }
            Err("UPDATE_UNSUPPORTED") => {
                state.phase = "pending_verification";
                state.error = None;
                state.cached = true;
                state.downloaded = release.size;
                state.downloaded_from = Some(receipt.source);
                state.observed_package_url = receipt.redirect_url.or(Some(receipt.selected_url));
            }
            Err(code) => {
                self.remove_pending()?;
                state.cached = self.cache_pair_present()?;
                state.block_download("verification");
                return Err(code);
            }
        }
        Ok(true)
    }
}
