//! Platform callbacks feed a per-service schedule. The operation mutex serializes
//! workers; the state mutex orders cancellation with the final package commit.
//! Never wait for the worker while holding the state mutex.
use super::*;

impl Runtime {
    pub(super) fn invalidate(&mut self) {
        self.catalog_verified = false;
        self.catalog_expires_at = 0;
        self.candidate = None;
        self.linux_release_version = None;
        self.downloaded = 0;
        self.downloaded_from = None;
        self.observed_package_url = None;
    }

    pub(super) fn ensure_live(&self) -> Result<()> {
        if self.error == Some("UPDATE_STORAGE") {
            Err("UPDATE_STORAGE")
        } else if !self.catalog_verified || self.catalog_expires_at <= Utc::now().timestamp() {
            Err("UPDATE_EXPIRED")
        } else {
            Ok(())
        }
    }

    pub(super) fn expire(&mut self) {
        if self.catalog_verified && self.catalog_expires_at <= Utc::now().timestamp() {
            self.fail("UPDATE_EXPIRED");
        }
    }

    pub(super) fn fail(&mut self, code: &'static str) {
        // No installer or network error may mask an unreadable replay anchor.
        if self.error == Some("UPDATE_STORAGE") {
            return;
        }
        if matches!(
            code,
            "UPDATE_EXPIRED" | "UPDATE_STORAGE" | "UPDATE_REPLAY" | "UPDATE_CHANGED"
        ) || self.schedule.task == Some(Action::Check)
            || self.phase == "preparing"
        {
            self.invalidate();
        }
        self.phase = if code == "UPDATE_CANCELED" {
            "canceled"
        } else {
            "failed"
        };
        self.error = Some(code);
    }
}

impl UpdateService {
    fn automatic_target(&self) -> bool {
        matches!(
            self.target.as_str(),
            "windows-x86_64-nsis" | "android-universal-apk" | LINUX_DEB
        )
    }

    pub(super) fn status(&self, outcome: Option<&'static str>) -> String {
        let Ok(mut s) = self.state.lock() else {
            return json!({"phase":"failed","error":"UPDATE_STORAGE","outcome":"failed"})
                .to_string();
        };
        s.expire();
        let browser_managed =
            matches!(self.target.as_str(), "system-managed" | "linux-browser-deb");
        let selected_package_url = if browser_managed {
            browser_url(&s)
        } else {
            s.candidate.as_ref().and_then(|release| {
                download_url_for(
                    release,
                    &self.target,
                    s.source,
                    s.custom_base_url.as_deref(),
                )
                .ok()
            })
        };
        let changing_source = self.source_changing.load(Ordering::Acquire);
        let decision = s.decision(self.automatic_target(), changing_source);
        let task = if changing_source {
            Some("source")
        } else if s.schedule.changing {
            Some("preferences")
        } else {
            s.schedule.task.map(|task| match task {
                Action::Check => "check",
                Action::Download => "download",
                Action::Prepare => "prepare",
            })
        };
        let ready = s.catalog_verified
            && s.phase == "ready"
            && s.candidate.is_some()
            && s.source_error.is_none()
            && task.is_none();
        let pending = s.phase == "pending_verification" && s.catalog_verified;
        let deb = self.target == LINUX_DEB;
        let method = match s.install_limit() {
            Some("checking") => "checking",
            Some("transaction") => "blocked",
            Some(_) => "manual",
            None => "system",
        };
        // manual_download_supported belongs to the browser-only DEB entry.
        // Native APK and NSIS clients consume can_download instead.
        let mut snapshot = json!({
            "phase":s.phase,"candidate":s.candidate,"downloaded":s.downloaded,"error":s.error,
            "catalog_url":self.trust.feed,"catalog_verified":s.catalog_verified,
            "custom_base_url":s.custom_base_url,"selected_package_url":selected_package_url,
            "observed_package_url":s.observed_package_url,"cache_location":self.root,
            "package_verified":ready,"catalog_expires_at":s.catalog_expires_at,
            "cache_pending":s.cached && (!s.catalog_verified || pending),
            "download_source":s.source,"source_error":s.source_error,"downloaded_from":s.downloaded_from,
            "source_changing":changing_source,
            "manual_download_supported":cfg!(target_arch = "x86_64"),
            "browser_mirror_supported":self.target=="linux-browser-deb",
            "browser_release_version":s.linux_release_version,
            "configured":!self.trust.catalog_keys.is_empty(),"current_version":self.version,"target":self.target,
            "last_checked":s.saved.last_checked,"auto_check":s.saved.auto_check,
            "download_policy":s.saved.download_policy,"deferred":s.saved.deferred
        });
        let detail = json!({
            "instance_id":s.schedule.instance,"operation_id":s.schedule.task_id,
            "operation":task,"operation_finished":task.is_none(),"operation_pending":task.is_some(),
            "manual":s.schedule.manual,"wait_reason":if pending { Some("package_identity") } else {decision.wait},"network":s.schedule.network,
            "automatic_action":decision.action,"can_install":ready && (!deb || method=="system"),
            "can_export":ready && (!deb || method!="blocked"),
            "can_download":task.is_none() && s.candidate.is_some() && !ready && !pending && s.catalog_verified &&
                s.phase!="preparing" && s.source_error.is_none() && self.automatic_target(),
        });
        if let (Some(object), serde_json::Value::Object(extra)) = (snapshot.as_object_mut(), detail)
        {
            object.extend(extra);
        }
        if deb {
            snapshot["export_stamp"] = json!(s.export_stamp());
            snapshot["install_method"] = json!(method);
            snapshot["install_block_reason"] =
                json!(s.install_limit().filter(|r| *r != "checking"));
        }
        // Time remaining and individual command receipts are not UI revisions.
        let digest: [u8; 32] = Sha256::digest(snapshot.to_string()).into();
        if s.schedule.previous != Some(digest) {
            s.schedule.revision = s.schedule.revision.saturating_add(1);
            s.schedule.previous = Some(digest);
        }
        snapshot["revision"] = json!(s.schedule.revision);
        snapshot["next_check_ms"] = json!(decision.delay);
        snapshot["outcome"] = json!(outcome.unwrap_or(if s.error.is_some() {
            "failed"
        } else {
            "completed"
        }));
        snapshot.to_string()
    }

    /// One worker owns the full request and verification. A manual check can
    /// take over a pending check without introducing a second HTTP request.
    pub(super) fn execute(&self, requested: Option<(Action, bool)>) -> String {
        let Ok(guard) = self.operation.try_lock() else {
            if requested == Some((Action::Check, true))
                && let Ok(mut state) = self.state.lock()
                && state.schedule.task == Some(Action::Check)
                && !self.canceled.load(Ordering::Acquire)
            {
                state.schedule.manual = true;
                state.schedule.manual_hold = true;
                drop(state);
                return self.status(Some("merged"));
            }
            return self.status(Some("busy"));
        };
        let action = match self.start(requested) {
            Ok(action) => action,
            Err(outcome) => return self.status(Some(outcome)),
        };
        let result = match action {
            Action::Check => self.fetch_catalog().map(drop),
            Action::Download => self.download_inner(),
            Action::Prepare => unreachable!(),
        };
        let outcome = self.end(action, result);
        drop(guard);
        self.status(Some(outcome))
    }

    pub(super) fn start(&self, requested: Option<(Action, bool)>) -> Result<Action> {
        let mut state = self.state.lock().map_err(|_| "failed")?;
        state.expire();
        if state.phase == "preparing"
            || state.schedule.changing
            || self.source_changing.load(Ordering::Acquire)
        {
            return Err("busy");
        }
        if state.error == Some("UPDATE_STORAGE") {
            return Err("failed");
        }
        let manual = requested.is_some_and(|(_, manual)| manual);
        let task = if let Some((task, true)) = requested {
            if !self.automatic_target()
                && !(task == Action::Check && self.target == "linux-browser-deb")
            {
                state.fail("UPDATE_UNSUPPORTED");
                return Err("failed");
            }
            if task == Action::Download
                && self.target == "android-universal-apk"
                && !state.schedule.active
            {
                return Err("busy");
            }
            task
        } else {
            let task = state
                .decision(self.automatic_target(), false)
                .action
                .ok_or("merged")?;
            if requested.is_some_and(|(expected, _)| expected != task) {
                return Err("merged");
            }
            task
        };
        if task == Action::Download {
            if matches!(state.phase, "ready" | "pending_verification") {
                return Err("merged");
            }
            if state.candidate.is_none()
                || state.ensure_live().is_err()
                || state.source_error.is_some()
            {
                return Err("failed");
            }
            if manual {
                state.schedule.blocked = None;
            }
            state.phase = "downloading";
            state.downloaded = 0;
            state.downloaded_from = None;
            state.observed_package_url = None;
        } else {
            state.invalidate();
            state.phase = "checking";
        }
        state.schedule.begin(task, manual);
        state.error = None;
        self.canceled.store(false, Ordering::Release);
        Ok(task)
    }

    pub(super) fn end(&self, action: Action, result: Result<()>) -> &'static str {
        let Ok(mut state) = self.state.lock() else {
            return "failed";
        };
        let interrupted = self.canceled.load(Ordering::Acquire)
            && (action == Action::Check
                || !matches!(state.phase, "ready" | "pending_verification"));
        let error = if interrupted && result != Err("UPDATE_STORAGE") {
            Some("UPDATE_CANCELED")
        } else {
            result.err()
        };
        if let Some(code) = error {
            if action == Action::Download
                && code != "UPDATE_CANCELED"
                && (state.schedule.manual || code != "UPDATE_NETWORK")
            {
                let manual = state.schedule.manual;
                state.block_download(if manual { "manual" } else { "verification" });
            }
            state.fail(code);
        }
        state.schedule.finish(error);
        state.expire();
        if error.is_some() || state.error.is_some() {
            "failed"
        } else {
            "completed"
        }
    }

    pub(super) fn change_policy(&self, auto_check: bool, policy: String) -> String {
        if !matches!(policy.as_str(), "notify" | "unmetered" | "any") {
            return self.status(Some("failed"));
        }
        {
            let Ok(mut s) = self.state.lock() else {
                return self.status(Some("failed"));
            };
            if s.error == Some("UPDATE_STORAGE") {
                drop(s);
                return self.status(Some("failed"));
            }
            if s.phase == "preparing"
                || s.schedule.changing
                || s.schedule.task == Some(Action::Prepare)
                || self.source_changing.load(Ordering::Acquire)
            {
                drop(s);
                return self.status(Some("busy"));
            }
            s.schedule.changing = true;
            if !s.schedule.manual
                && match s.schedule.task {
                    Some(Action::Download) => !auto_check || !s.schedule.allows_network(&policy),
                    Some(Action::Check) => !auto_check,
                    _ => false,
                }
            {
                s.schedule.interrupted = true;
                self.canceled.store(true, Ordering::Release);
            }
        }
        let result = (|| {
            let _op = self.operation.lock().map_err(|_| "UPDATE_STORAGE")?;
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            state.schedule.changing = false;
            if state.error == Some("UPDATE_STORAGE") {
                return Err("UPDATE_STORAGE");
            }
            let mut saved = state.saved.clone();
            saved.auto_check = auto_check;
            saved.download_policy.clone_from(&policy);
            let persisted = if self.bootstrap.is_some() {
                native_preferences::change_updates(&self.config_root, |prefs| {
                    prefs.auto_check = auto_check;
                    prefs.download_policy.clone_from(&policy);
                })
                .map_err(|_| "UPDATE_STORAGE")
            } else {
                self.persist(&saved)
            };
            if let Err(code) = persisted {
                if self.bootstrap.is_some()
                    && let Ok(actual) = native_preferences::updates(&self.config_root)
                {
                    state.apply_preferences(actual.auto_check, actual.download_policy);
                }
                state.fail(code);
                return Err(code);
            }
            state.apply_preferences(auto_check, policy);
            Ok(())
        })();
        self.status(Some(if result.is_ok() {
            "completed"
        } else {
            "failed"
        }))
    }

    pub(super) fn prepare(&self, expected: Option<(&str, &str)>) -> String {
        let result = (|| {
            let _op = self.operation.try_lock().map_err(|_| "UPDATE_BUSY")?;
            let prior = {
                let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
                if state.schedule.changing
                    || self.source_changing.load(Ordering::Acquire)
                    || state.phase == "preparing"
                {
                    return Err("UPDATE_BUSY");
                }
                state.expire();
                state.ensure_live()?;
                let prior = state.candidate.clone().ok_or("UPDATE_UNAVAILABLE")?;
                if self.target == LINUX_DEB && state.install_limit().is_some() {
                    return Err("UPDATE_UNSUPPORTED");
                }
                if state.phase != "ready"
                    || state.source_error.is_some()
                    || expected.is_some_and(|(v, hash)| v != prior.version || hash != prior.sha256)
                {
                    return Err("UPDATE_CHANGED");
                }
                state.schedule.begin(Action::Prepare, true);
                state.invalidate();
                state.phase = "checking";
                self.canceled.store(false, Ordering::Release);
                prior
            };
            let result = self.authorize(&prior);
            let mut state = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            state.schedule.finish(result.as_ref().err().copied());
            if let Err(code) = result
                && !(code == "UPDATE_UNSUPPORTED"
                    && self.target == LINUX_DEB
                    && matches!(state.phase, "ready" | "pending_verification"))
            {
                state.invalidate();
                state.fail(code);
            }
            result
        })();
        match result {
            Ok(data) => json!({"ok":true,"data":data}).to_string(),
            Err(code) => json!({"ok":false,"error":code}).to_string(),
        }
    }

    fn authorize(&self, prior: &Release) -> Result<serde_json::Value> {
        self.fetch_catalog()?;
        let mut s = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
        if s.candidate.as_ref() != Some(prior) {
            return Err("UPDATE_CHANGED");
        }
        // Package identity and local upgrade eligibility are independent.
        if self.target == LINUX_DEB && s.phase == "pending_verification" {
            return Err("UPDATE_UNSUPPORTED");
        }
        if s.phase != "ready" {
            return Err("UPDATE_PACKAGE");
        }
        if self.target == LINUX_DEB {
            drop(s);
            let result = linux_deb::check_upgrade(&self.version, &prior.version);
            s = self.state.lock().map_err(|_| "UPDATE_STORAGE")?;
            if let Err(reason) = result {
                s.deb_block = Some(reason);
            }
            if s.deb_block.is_some() {
                return Err("UPDATE_UNSUPPORTED");
            }
        }
        s.ensure_live()?;
        let mut saved = s.saved.clone();
        saved.attempted = Some(prior.version.clone());
        self.persist(&saved)?;
        s.saved = saved;
        s.phase = "preparing";
        let key = prior
            .package_key_id
            .as_ref()
            .and_then(|k| self.trust.package_keys.get(k));
        Ok(json!({"path":self.package_path(),"release":prior,"package_public_key":key}))
    }
}
