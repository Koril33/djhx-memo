use super::*;
use std::io::{BufRead, BufReader, Read};

#[cfg(test)]
mod refresh_tests;

fn auth_unconfirmed() -> AppError {
    AppError::new(
        "CLI_AUTH_UNCONFIRMED",
        "可能已注册或轮换凭据，请确认后重新登录，不要再次提交邀请码",
    )
}

// The scheduler needs the transport outcome. The UI needs the complete
// status, including rejected outbox items even when the round ran to completion.
#[derive(Clone)]
pub(super) struct CompletedRound {
    result: Result<()>,
    info: SyncInfo,
}

#[derive(Default)]
pub(super) struct RunningRound {
    pub(super) followers: Vec<std::sync::mpsc::Sender<Result<CompletedRound>>>,
    superseded: bool,
}

struct SyncLease<'a> {
    engine: &'a Engine,
    profile_id: String,
    outcome: Option<Result<CompletedRound>>,
}
impl Drop for SyncLease<'_> {
    fn drop(&mut self) {
        if let Ok(mut running) = self.engine.running.lock() {
            let round = running.remove(&self.profile_id).unwrap_or_default();
            self.engine.finished.notify_all();
            drop(running);
            if let Some(result) = &self.outcome {
                for follower in round.followers {
                    let _ = follower.send(result.clone());
                }
            }
        }
    }
}

impl Engine {
    pub(crate) fn api(
        &self,
        profile: &Profile,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let token = self.token(profile)?;
        self.api_with_token(profile, &token, method, path, body)
    }
    pub(crate) fn api_with_token(
        &self,
        profile: &Profile,
        token: &str,
        method: &str,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let response = self.authenticated_request(profile, token, method, path)?;
        let response = if let Some(body) = body {
            response.json(body)
        } else {
            response
        };
        let response = response.send().map_err(|_| AppError::network())?;
        if self.cli_mode && (path.starts_with("/v1/sync/") || path == "/v1/notes/purge") {
            let status = response.status().as_u16();
            let delay = cli_sync::retry_header(response.headers());
            let result = self.decode(response);
            if let Err(error) = &result {
                if !cli_sync::valid_error(status, &error.code) {
                    return Err(AppError::new("INVALID_REQUEST", "同步响应无效"));
                }
                if status == 401 && !self.forget_token_if_current(profile, Some(token))? {
                    return Err(session_changed());
                }
                if matches!(error.code.as_str(), "RATE_LIMITED" | "SERVER_BUSY")
                    && let Some(deadline) = delay.and_then(|wait| Instant::now().checked_add(wait))
                {
                    lock(&self.retry_after)?.insert(profile.id.clone(), deadline);
                }
            }
            return result;
        }
        if response.status().as_u16() == 401
            && !self.forget_token_if_current(profile, Some(token))?
        {
            return Err(session_changed());
        }
        if matches!(response.status().as_u16(), 429 | 503)
            && let Some(wait) = response
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(retry_delay)
            && let Some(deadline) = Instant::now().checked_add(wait)
        {
            let _registry = lock(&self.registry)?;
            if lock(&self.tokens)?.get(&profile.id).map(String::as_str) == Some(token) {
                lock(&self.retry_after)?.insert(profile.id.clone(), deadline);
            }
        }
        self.decode(response)
    }
    pub(crate) fn authenticated_request(
        &self,
        profile: &Profile,
        token: &str,
        method: &str,
        path: &str,
    ) -> Result<reqwest::blocking::RequestBuilder> {
        self.dataset.verify_session(profile)?;
        let server = profile
            .server_url
            .as_ref()
            .ok_or_else(|| AppError::new("INVALID_REQUEST", "当前空间没有服务器"))?;
        let method = method
            .parse()
            .map_err(|_| AppError::new("INVALID_REQUEST", "请求方法无效"))?;
        Ok(self
            .http
            .request(method, format!("{server}{path}"))
            .bearer_auth(token)
            .header("X-Memo-Protocol", "2")
            .header("Accept", "application/json"))
    }
    pub(crate) fn decode(&self, response: reqwest::blocking::Response) -> Result<Value> {
        let status = response.status();
        if status.as_u16() == 204 {
            return Ok(Value::Null);
        }
        if response
            .content_length()
            .is_some_and(|n| n > 8 * 1024 * 1024)
        {
            return Err(AppError::new("INVALID_REQUEST", "服务器响应超过协议限制"));
        }
        let mut bytes = Vec::new();
        std::io::Read::take(response, 8 * 1024 * 1024 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| AppError::network())?;
        if bytes.len() > 8 * 1024 * 1024 {
            return Err(AppError::new("INVALID_REQUEST", "服务器响应超过协议限制"));
        }
        let json: Value = serde_json::from_slice(&bytes)?;
        if !status.is_success() {
            if self.cli_mode
                && (!json["error"]["code"]
                    .as_str()
                    .is_some_and(|code| cli_sync::valid_http(status.as_u16(), code))
                    || !json["error"]["retryable"].is_boolean())
            {
                return Err(AppError::new("INVALID_REQUEST", "服务器错误响应无效"));
            }
            let code = json["error"]["code"]
                .as_str()
                .unwrap_or(if status.as_u16() == 401 {
                    "AUTH_REQUIRED"
                } else {
                    "SERVER_BUSY"
                });
            return Err(AppError {
                code: code.into(),
                storage_cause: None,
                message: public_message(code).into(),
                retryable: json["error"]["retryable"]
                    .as_bool()
                    .unwrap_or(status.is_server_error() || status.as_u16() == 429),
            });
        }
        Ok(json)
    }
    pub(crate) fn normalized_server(&self, input: &str) -> Result<String> {
        dataset::normalize_server(input, self.allow_http)
    }
    pub(crate) fn authenticate(&self, request: &Value, register: bool) -> Result<Value> {
        let server = self.normalized_server(&text(request, "server_url")?)?;
        let username = text(request, "username")?;
        let password = text(request, "password")?;
        let device_name = text(request, "device_name")?;
        let known = lock(&self.registry)?
            .profiles
            .iter()
            .find(|p| {
                p.kind == "account"
                    && p.server_url.as_deref() == Some(&server)
                    && p.username.as_deref() == Some(&username)
            })
            .cloned();
        if let Some(profile) = &known {
            self.dataset.verify_session(profile)?;
        }
        if username.is_empty()
            || username.chars().count() > 128
            || username.len() > 512
            || username.chars().any(char::is_control)
        {
            return Err(AppError::new(
                "INVALID_REQUEST",
                "账号名超过本地空间登记限制",
            ));
        }
        let device_id = known
            .as_ref()
            .and_then(|p| p.device_id.clone())
            .unwrap_or_else(id);
        let mut body = json!({"username":username,"password":password,"device_id":device_id,"device_name":device_name});
        if register {
            body["invite_code"] = json!(text(request, "invite_code")?);
        }
        let previous = if self.cli_mode {
            let backend = lock(&self.cli_backend)?
                .clone()
                .ok_or_else(dataset::cli_bindings::invalid_state)?;
            let mut registry = lock(&self.registry)?;
            if let Some(profile) = known
                .as_ref()
                .filter(|p| registry.persistent_bindings.contains(&p.id))
            {
                let binding = self.dataset.cli_binding(Some(profile))?;
                let generation = binding
                    .session_id
                    .ok_or_else(dataset::cli_bindings::invalid_state)?;
                if binding.backend.as_ref() != Some(&backend)
                    || !lock(&self.tokens)?.contains_key(&profile.id)
                {
                    return Err(dataset::cli_bindings::invalid_state());
                }
                let mut protected = registry.clone();
                protected.persistent_bindings.remove(&profile.id);
                protected.logged_out.insert(profile.id.clone());
                self.persist_cli(&protected, true, None)?;
                *registry = protected;
                Some((profile, backend, generation))
            } else {
                None
            }
        } else {
            None
        };
        let response = self
            .http
            .post(format!(
                "{server}/v1/auth/{}",
                if register { "register" } else { "login" }
            ))
            .json(&body)
            .send()
            .map_err(|_| {
                if self.cli_mode {
                    auth_unconfirmed()
                } else {
                    AppError::network()
                }
            })?;
        drop(body);
        let status = response.status().as_u16();
        let result = match self.decode(response) {
            Ok(result) => result,
            Err(error) => {
                if matches!(
                    (status, error.code.as_str()),
                    (401, "AUTH_INVALID_CREDENTIALS")
                        | (403, "INVITE_INVALID")
                        | (409, "USERNAME_TAKEN")
                        // Both explicit admission failures precede token rotation.
                        | (429, "RATE_LIMITED")
                        | (503, "SERVER_BUSY")
                ) {
                    if let Some((profile, backend, generation)) = previous {
                        let mut registry = lock(&self.registry)?;
                        registry.logged_out.remove(&profile.id);
                        registry.persistent_bindings.insert(profile.id.clone());
                        self.persist_cli(&registry, false, Some((profile, &backend, generation)))?;
                    }
                } else if self.cli_mode && (previous.is_some() || !(400..500).contains(&status)) {
                    return Err(auth_unconfirmed());
                }
                return Err(error);
            }
        };
        self.commit_auth(&result, server, username, device_id, known.as_ref())
            .map_err(|error| {
                if self.cli_mode {
                    auth_unconfirmed()
                } else {
                    error
                }
            })
    }

    fn commit_auth(
        &self,
        result: &Value,
        server: String,
        username: String,
        device_id: String,
        known: Option<&Profile>,
    ) -> Result<Value> {
        let user = text(result, "user_id")?;
        let epoch = text(result, "epoch")?;
        let token = text(result, "token")?;
        if token.is_empty()
            || !valid_id(&user)
            || !valid_id(&epoch)
            || result["protocol_version"] != 2
            || text(result, "device_id")? != device_id
        {
            return Err(AppError::new(
                "PROTOCOL_UNSUPPORTED",
                "服务器协议版本或账号信息不兼容",
            ));
        }
        let mut registry = lock(&self.registry)?;
        if self.cli_mode
            && (known.is_some_and(|p| p.user_id.as_ref() != Some(&user))
                || registry.profiles.iter().any(|p| {
                    p.kind == "account"
                        && p.server_url.as_ref() == Some(&server)
                        && p.user_id.as_ref() == Some(&user)
                        && known.is_none_or(|k| k.id != p.id)
                }))
        {
            return Err(dataset::cli_bindings::invalid_state());
        }
        let mut profile = registry
            .profiles
            .iter()
            .find(|p| {
                p.kind == "account"
                    && p.server_url.as_deref() == Some(&server)
                    && p.user_id.as_deref() == Some(&user)
            })
            .cloned()
            .unwrap_or_else(|| Profile {
                id: id(),
                kind: "account".into(),
                label: username.clone(),
                server_url: Some(server),
                user_id: Some(user),
                username: Some(username),
                device_id: Some(device_id.clone()),
                read_only: false,
            });
        let mut updated = registry.clone();
        let is_new = !updated.profiles.iter().any(|p| p.id == profile.id);
        let old_key = self.dataset.credential_key(&profile);
        profile.device_id = Some(device_id);
        if is_new {
            updated.profiles.push(profile.clone());
            self.dataset
                .change_profiles(&registry, &updated, &[(&profile.id, Some(&epoch))])?;
        } else {
            self.dataset.verify_session(&profile)?;
            if let Some(existing) = updated.profiles.iter_mut().find(|p| p.id == profile.id) {
                existing.device_id.clone_from(&profile.device_id);
            }
        }
        let mut db = self.open_db(&profile)?;
        if db::get_state(&db, "epoch")?.is_none() {
            db::set_state(&db, "epoch", &epoch)?;
        }
        if bootstrap::pending(&db)? {
            bootstrap::unstage(&mut db)?;
        }
        // A fresh login also replaces grants held by the same selected account.
        updated.selected.clone_from(&profile.id);
        updated.logged_out.remove(&profile.id);
        let persisted = self.save_session_binding(&mut updated, &profile, &token)?;
        *registry = updated;
        self.invalidate_profile_selection();
        // Login may complete while a previous session is still on the network.
        // Keep its exclusive database lease, but stop accepting new followers
        // before the registry lock exposes the replacement session.
        if let Some(round) = lock(&self.running)?.get_mut(&profile.id) {
            round.superseded = true;
        }
        self.attachment_revision.fetch_add(1, Ordering::Release);
        if let Some(old_key) =
            old_key.filter(|old| Some(old) != self.dataset.credential_key(&profile).as_ref())
        {
            self.credentials.remove(old_key);
        }
        lock(&self.tokens)?.insert(profile.id.clone(), token);
        lock(&self.credentials_loaded)?.insert(profile.id.clone());
        lock(&self.persistent)?.insert(profile.id.clone(), persisted);
        lock(&self.statuses)?.remove(&profile.id);
        lock(&self.auto_blocked)?.remove(&profile.id);
        lock(&self.retry_after)?.remove(&profile.id);
        self.clear_sharing(&profile.id)?;
        drop(registry);
        self.changed(&profile);
        let local_profile = self.local_profile();
        let local = self.open_db(&local_profile)?;
        let import_count = if bootstrap::pending(&db)? {
            0
        } else {
            self.import_count(&local, &db, &local_profile.id)?
        };
        Ok(json!({"profile":profile,"import_count":import_count,"credential_persistent":persisted}))
    }

    fn save_session_binding(
        &self,
        registry: &mut Registry,
        profile: &Profile,
        token: &str,
    ) -> Result<bool> {
        if self.cli_mode {
            let backend = lock(&self.cli_backend)?
                .clone()
                .ok_or_else(dataset::cli_bindings::invalid_state)?;
            let key = self
                .dataset
                .credential_key(profile)
                .ok_or_else(dataset::cli_bindings::invalid_state)?;
            // Once a new secret can occupy this key a prior cleanup job must not touch it,
            // even if the process fails before the final device registration.
            self.dataset.cli_retirement(profile, true)?;
            if !self.credentials.save(key.clone(), token.to_owned())
                || self.credentials.load(key).as_deref() != Some(token)
            {
                return Err(auth_unconfirmed());
            }
            registry.persistent_bindings.insert(profile.id.clone());
            self.persist_cli(registry, false, Some((profile, &backend, id())))?;
            return Ok(true);
        }
        // First remove durable permission to reload an older token. If the
        // app dies during the platform write, the next launch requires login.
        registry.persistent_bindings.remove(&profile.id);
        self.persist_device(registry)?;
        let Some(key) = self.dataset.credential_key(profile) else {
            return Ok(false);
        };
        if !self.credentials.save(key.clone(), token.into()) {
            return Ok(false);
        }
        registry.persistent_bindings.insert(profile.id.clone());
        if let Err(error) = self.persist_device(registry) {
            registry.persistent_bindings.remove(&profile.id);
            self.credentials.remove(key);
            return Err(error);
        }
        Ok(true)
    }
    pub(crate) fn forget_token_if_current(
        &self,
        profile: &Profile,
        expected: Option<&str>,
    ) -> Result<bool> {
        let mut registry = lock(&self.registry)?;
        if !lock(&self.tokens)?.contains_key(&profile.id)
            && registry.logged_out.contains(&profile.id)
        {
            return Ok(true);
        }
        if lock(&self.tokens)?.get(&profile.id).map(String::as_str) != expected {
            return Ok(false);
        }
        if registry.selected == profile.id {
            // Invalidate held preview/save grants while preserving offline access via a fresh frame.
            self.selection_revision.fetch_add(1, Ordering::SeqCst);
            self.attachment_revision.fetch_add(1, Ordering::Release);
        }
        registry.logged_out.insert(profile.id.clone());
        registry.persistent_bindings.remove(&profile.id);
        let saved = if self.cli_mode {
            self.persist_cli(&registry, true, None)
        } else {
            self.persist_device(&registry)
        };
        lock(&self.tokens)?.remove(&profile.id);
        self.clear_sharing(&profile.id)?;
        lock(&self.persistent)?.remove(&profile.id);
        if let Some(key) = self.dataset.credential_key(profile) {
            self.credentials.remove(key);
        }
        // Even if the disk is unavailable, authentication has already been removed.
        // A later login must clear this private staging before accepting a new session.
        if let Ok(mut db) = self.open_db(profile)
            && bootstrap::pending(&db).unwrap_or(false)
        {
            let _ = bootstrap::unstage(&mut db);
        }
        let mut info = SyncInfo::new("auth_required");
        info.error = Some(AppError::new("AUTH_REQUIRED", "请重新登录，本地笔记已保留"));
        lock(&self.statuses)?.insert(profile.id.clone(), info);
        self.event.fetch_add(1, Ordering::SeqCst);
        saved?;
        Ok(true)
    }
    fn cli_logout(&self, profile: &Profile) -> Result<Value> {
        self.dataset.verify_session(profile)?;
        let token = self.token(profile).ok();
        let mut registry = lock(&self.registry)?;
        if profile.kind != "account"
            || profile.device_id.is_none()
            || registry
                .profiles
                .iter()
                .all(|p| p.id != profile.id || p.device_id != profile.device_id)
            || !registry.persistent_bindings.contains(&profile.id)
            || registry.logged_out.contains(&profile.id)
            || lock(&self.tokens)?.get(&profile.id) != token.as_ref()
        {
            return Err(AppError::new("AUTH_REQUIRED", "请重新登录"));
        }
        let mut protected = registry.clone();
        protected.logged_out.insert(profile.id.clone());
        protected.persistent_bindings.remove(&profile.id);
        let default = self.cli_default.as_ref().unwrap_or(&registry.selected);
        let switch = default == &profile.id;
        protected.selected.clone_from(if switch {
            &self.dataset.local_id
        } else {
            default
        });
        if self.dataset.cli_save_logout(&protected, profile).is_err() {
            let mut stages = vec!["protect"];
            if switch {
                stages.push("default_switch");
            }
            return Ok(
                json!({"ok":false,"remote_revoked":false,"local_cleared":false,"failure_stages":stages}),
            );
        }
        *registry = protected;
        lock(&self.tokens)?.remove(&profile.id);
        lock(&self.persistent)?.remove(&profile.id);
        self.clear_sharing(&profile.id)?;
        if let Ok(mut db) = self.open_db(profile)
            && bootstrap::pending(&db).unwrap_or(false)
        {
            let _ = bootstrap::unstage(&mut db);
        }
        if switch {
            self.invalidate_profile_selection();
        }
        self.event.fetch_add(1, Ordering::SeqCst);
        // The v1 change is already durable. Avoid the ordinary 401 handler:
        // it is for passive invalidation and must not repeat our local transition.
        let remote = token.as_deref().is_some_and(|token| {
            self.authenticated_request(profile, token, "POST", "/v1/auth/logout")
                .ok()
                .and_then(|req| req.json(&json!({})).send().ok())
                .is_some_and(|r| r.status() == reqwest::StatusCode::NO_CONTENT)
        });
        let mut stages = Vec::new();
        if !remote {
            stages.push("remote_unconfirmed");
        }
        let cleared = if let (Some(key), Some(_)) = (self.dataset.credential_key(profile), token) {
            self.credentials.remove(key);
            true
        } else {
            stages.push("credential_cleanup");
            false
        };
        Ok(
            json!({"ok":remote && cleared,"remote_revoked":remote,"local_cleared":cleared,"failure_stages":stages}),
        )
    }

    pub(crate) fn logout(&self, profile: &Profile) -> Result<Value> {
        if self.cli_mode {
            return self.cli_logout(profile);
        }
        let token = self.token(profile).ok();
        let remote_revoked = token.as_deref().is_some_and(|token| {
            self.api_with_token(profile, token, "POST", "/v1/auth/logout", Some(&json!({})))
                .is_ok()
        });
        if !self.forget_token_if_current(profile, token.as_deref())? {
            return Err(session_changed());
        }
        let mut registry = lock(&self.registry)?;
        // A delayed logout cannot move a different account's selected space.
        if registry.selected == profile.id && registry.logged_out.contains(&profile.id) {
            self.invalidate_profile_selection();
            registry.selected.clone_from(&self.dataset.local_id);
        }
        self.persist_device(&registry)?;
        self.event.fetch_add(1, Ordering::SeqCst);
        Ok(json!({"remote_revoked":remote_revoked}))
    }
    fn recover(&self, profile: &Profile, epoch: &str, token: String) -> Result<()> {
        if !valid_id(epoch) {
            return Err(AppError::new("INVALID_REQUEST", "恢复代次无效"));
        }
        // The old file is never removed or reset. Holding the registry lock
        // serializes this transition with all local write transactions.
        let mut registry = lock(&self.registry)?;
        if lock(&self.tokens)?.get(&profile.id) != Some(&token) {
            return Err(session_changed());
        }
        let mut updated = registry.clone();
        let current = updated
            .profiles
            .iter_mut()
            .find(|p| p.id == profile.id)
            .ok_or_else(|| AppError::new("NOT_FOUND", "空间不存在"))?;
        if current.kind != "account" {
            return Err(AppError::new("RECOVERY_REQUIRED", "已保全恢复空间"));
        }
        let mut old_db = self.open_db(profile)?;
        if bootstrap::pending(&old_db)? {
            bootstrap::unstage(&mut old_db)?;
        }
        current.kind = "recovery".into();
        current.read_only = true;
        current.device_id = None;
        current.label = format!(
            "恢复空间 · {} · {}",
            profile.username.as_deref().unwrap_or("账号"),
            now()
        );
        let mut fresh = profile.clone();
        fresh.id = id();
        fresh.kind = "account".into();
        fresh.read_only = false;
        let previous_epoch = db::get_state(&old_db, "epoch")?;
        drop(old_db);
        updated.origins.insert(
            profile.id.clone(),
            dataset::RecoveryOrigin::server_epoch(
                self.dataset.id().to_owned(),
                profile.id.clone(),
                previous_epoch,
            ),
        );
        updated.profiles.push(fresh.clone());
        let switched = updated.selected == profile.id;
        if switched {
            updated.selected.clone_from(&fresh.id);
        }
        updated.logged_out.insert(profile.id.clone());
        updated.persistent_bindings.remove(&profile.id);
        self.dataset.change_profiles(
            &registry,
            &updated,
            &[(&profile.id, None), (&fresh.id, Some(epoch))],
        )?;
        *registry = updated;
        if switched {
            self.invalidate_profile_selection();
        }
        let stored = self.save_session_binding(&mut registry, &fresh, &token);
        if stored.is_ok() {
            lock(&self.tokens)?.insert(fresh.id.clone(), token);
        }
        lock(&self.persistent)?.insert(fresh.id.clone(), stored.as_ref().copied().unwrap_or(false));
        lock(&self.tokens)?.remove(&profile.id);
        lock(&self.persistent)?.remove(&profile.id);
        if let Some(key) = self.dataset.credential_key(profile) {
            self.credentials.remove(key);
        }
        lock(&self.statuses)?.insert(profile.id.clone(), SyncInfo::new("recovery_required"));
        drop(registry);
        self.changed(&fresh);
        stored?;
        Ok(())
    }

    fn pull(&self, profile: &Profile, epoch: &str) -> Result<()> {
        let mut db = self.open_db(profile)?;
        let mut cursor = db::get_state(&db, "cursor")?.unwrap_or_else(|| "0".into());
        let mut upper: Option<String> = None;
        loop {
            let mut url = format!("/v1/sync/pull?epoch={epoch}&cursor={cursor}&limit=50");
            if let Some(until) = &upper {
                url.push_str(&format!("&until={until}"));
            }
            let page = self.api(profile, "GET", &url, None)?;
            if text(&page, "epoch")? != epoch {
                return Err(AppError::new("SYNC_EPOCH_MISMATCH", "服务器恢复代次已变化"));
            }
            let next = text(&page, "next_cursor")?;
            let until = text(&page, "until")?;
            let next_value = counter(&next)?;
            let until_value = counter(&until)?;
            let previous = counter(&cursor)?;
            if next_value < previous
                || until_value < next_value
                || upper.as_ref().is_some_and(|u| u != &until)
            {
                return Err(AppError::new(
                    "CURSOR_INVALID",
                    "服务器返回不连续的同步位置",
                ));
            }
            let changes: Vec<WireNote> = serde_json::from_value(page["changes"].clone())?;
            let mut seen = previous;
            for n in &changes {
                let seq = counter(&n.seq)?;
                if seq <= seen || seq > until_value {
                    return Err(AppError::new("CURSOR_INVALID", "服务器变化顺序无效"));
                }
                seen = seq;
            }
            if seen != next_value {
                return Err(AppError::new("CURSOR_INVALID", "分页末尾与同步位置不一致"));
            }
            let more = page["has_more"]
                .as_bool()
                .ok_or_else(|| AppError::new("INVALID_REQUEST", "同步分页状态缺失"))?;
            if (more && (next_value == previous || next_value >= until_value))
                || (!more && next_value != until_value)
            {
                return Err(AppError::new("CURSOR_INVALID", "同步分页无法前进"));
            }
            db::apply_page(&mut db, &changes, &next, &until, false)?;
            if !changes.is_empty() {
                self.event.fetch_add(1, Ordering::SeqCst);
            }
            cursor = next;
            upper = Some(until);
            if !more {
                break;
            }
        }
        Ok(())
    }

    pub(crate) fn synchronize(&self, profile: &Profile) -> Result<()> {
        if profile.kind != "account" {
            return Ok(());
        }
        self.synchronize_or_join(profile, None)?.result
    }

    pub(super) fn refresh_sync(&self, request: &Value) -> Result<SyncInfo> {
        let selection = self.refresh_revision.load(Ordering::SeqCst);
        let profile = self.profile(request)?;
        if request["wait"] != true
            || profile.kind != "account"
            || profile.read_only
            || request["profile_id"].as_str() != Some(profile.id.as_str())
        {
            return Err(AppError::new("INVALID_REQUEST", "下拉刷新需要当前账号空间"));
        }
        let round = self.synchronize_or_join(&profile, Some(selection));
        if self.refresh_revision.load(Ordering::SeqCst) != selection {
            return Err(AppError::new("PROFILE_CHANGED", "当前空间已变化"));
        }
        // Never re-read the shared status here: another round can already
        // have started or finished by the time a follower wakes up.
        Ok(round?.info)
    }

    fn synchronize_or_join(
        &self,
        profile: &Profile,
        refresh: Option<u64>,
    ) -> Result<CompletedRound> {
        let _activity = self.activity.enter()?;
        {
            let mut running = lock(&self.running)?;
            loop {
                if refresh.is_some_and(|r| self.refresh_revision.load(Ordering::SeqCst) != r) {
                    return Err(AppError::new("PROFILE_CHANGED", "当前空间已变化"));
                }
                let Some(round) = running.get_mut(&profile.id) else {
                    break;
                };
                if refresh.is_some() && !round.superseded {
                    let (send, receive) = std::sync::mpsc::channel();
                    round.followers.push(send);
                    drop(running);
                    return receive
                        .recv()
                        .map_err(|_| AppError::new("LOCAL_STORAGE_FAILED", "同步状态不可用"))?;
                }
                // A new login still shares the same database. Once the old
                // lease drains, join any new round that already won the slot.
                running = self
                    .finished
                    .wait(running)
                    .map_err(|_| AppError::new("LOCAL_STORAGE_FAILED", "同步状态不可用"))?;
            }
            running.insert(profile.id.clone(), RunningRound::default());
        }
        let mut lease = SyncLease {
            engine: self,
            profile_id: profile.id.clone(),
            outcome: None,
        };
        // Only a fresh explicit request may clear a permanent auto-sync block.
        // A follower must preserve the result of the round already in progress.
        if refresh.is_some() {
            lock(&self.auto_blocked)?.remove(&profile.id);
        }
        let result = self.run_selected_round(profile);
        lease.outcome = Some(result.clone());
        result
    }

    fn sync_error_state(&self, error: &AppError) -> &'static str {
        if error.code == "AUTH_REQUIRED" {
            "auth_required"
        } else if error.code == "RECOVERY_REQUIRED" {
            "recovery_required"
        } else if self.cli_mode {
            cli_sync::classification(&error.code)
        } else if error.retryable {
            "offline"
        } else {
            "error"
        }
    }

    fn run_selected_round(&self, profile: &Profile) -> Result<CompletedRound> {
        let token_at_start = match self.token(profile) {
            Ok(token) => Some(token),
            Err(error) if error.code == "AUTH_REQUIRED" => None,
            Err(error) => return Err(error),
        };
        let mut result = (|| {
            let result = self.sync_round(profile);
            if result
                .as_ref()
                .is_err_and(|e| e.code == "CURSOR_INVALID" || e.code == "SYNC_EPOCH_MISMATCH")
                && let Some(token) = &token_at_start
                && let Ok(status) =
                    self.api_with_token(profile, token, "GET", "/v1/sync/status", None)
                && let Some(epoch) = status["epoch"].as_str()
            {
                self.recover(profile, epoch, token.clone())?;
                return Err(AppError::new(
                    "RECOVERY_REQUIRED",
                    "同步历史已变化，旧数据库已保全",
                ));
            }
            result
        })();
        let mut status = self.sync_info(profile)?;
        // Publish the result under the same lock as session replacement: an
        // older 401 must not re-block an account after a successful login.
        let registry = lock(&self.registry)?;
        if result.as_ref().is_err_and(|e| e.code != "SESSION_CHANGED")
            && !registry.logged_out.contains(&profile.id)
            && lock(&self.tokens)?.get(&profile.id) != token_at_start.as_ref()
        {
            result = Err(session_changed());
        }
        if let Err(error) = &result {
            status.state = self.sync_error_state(error).into();
            status.error = Some(error.clone());
            if error.code != "SESSION_CHANGED" {
                if !error.retryable {
                    lock(&self.auto_blocked)?.insert(profile.id.clone());
                }
                lock(&self.statuses)?.insert(profile.id.clone(), status.clone());
                self.event.fetch_add(1, Ordering::SeqCst);
            }
        } else {
            lock(&self.auto_blocked)?.remove(&profile.id);
        }
        let wake_attachments = result.is_ok() && registry.selected == profile.id;
        drop(registry);
        if wake_attachments {
            self.wake_attachments();
        }
        Ok(CompletedRound {
            result,
            info: status,
        })
    }
    fn sync_round(&self, profile: &Profile) -> Result<()> {
        if lock(&self.retry_after)?
            .get(&profile.id)
            .is_some_and(|deadline| *deadline > Instant::now())
        {
            return Err(AppError {
                code: "RATE_LIMITED".into(),
                storage_cause: None,
                message: public_message("RATE_LIMITED").into(),
                retryable: true,
            });
        }
        let selection = self.selection_revision.load(Ordering::SeqCst);
        let token = self.token(profile)?;
        let mut db = self.open_db(profile)?;
        let awaiting = bootstrap::pending(&db)?;
        if awaiting && bootstrap::inactive(&db)? {
            return Ok(());
        }
        let status = self.api_with_token(profile, &token, "GET", "/v1/sync/status", None)?;
        if status["protocol_version"] != 2 {
            return Err(AppError::new(
                "PROTOCOL_UNSUPPORTED",
                "请升级客户端后再同步",
            ));
        }
        let epoch = text(&status, "epoch")?;
        let old_epoch = db::get_state(&db, "epoch")?;
        if old_epoch.as_deref().is_some_and(|old| old != epoch) {
            self.recover(profile, &epoch, token)?;
            return Err(AppError::new(
                "RECOVERY_REQUIRED",
                "服务器已恢复备份，旧笔记已保全为只读恢复空间",
            ));
        }
        if old_epoch.is_none() {
            db::set_state(&db, "epoch", &epoch)?;
        }
        let head = counter(&text(&status, "head_seq")?)?;
        let cursor = counter(&db::get_state(&db, "cursor")?.unwrap_or_else(|| "0".into()))?;
        if cursor > head {
            self.recover(profile, &epoch, token)?;
            return Err(AppError::new(
                "RECOVERY_REQUIRED",
                "同步历史异常，旧空间已保全",
            ));
        }
        self.observe_sharing(profile, &token, &epoch, selection, &status)?;
        if !epoch.is_empty() {
            // Account attachments are optional. Their local state cannot turn
            // a valid note sync into an attachment-dependent operation.
            let _ = self
                .observe_attachment_capability(&db, profile, &token, &epoch, selection, &status);
        }
        lock(&self.statuses)?.insert(profile.id.clone(), SyncInfo::new("syncing"));
        self.event.fetch_add(1, Ordering::SeqCst);
        if awaiting && self.bootstrap_round(profile, &mut db, &token, &epoch, &status, selection)? {
            return Ok(());
        }
        self.pull(profile, &epoch)?;
        let mut permanent: Option<AppError> = None;
        for _ in 0..10_000 {
            let current = self.fixed_profile(&profile.id)?;
            if current.kind != "account" {
                break;
            }
            let Some((operation, generation)) = db::freeze(&mut db)? else {
                break;
            };
            let response = self.api(
                profile,
                "POST",
                "/v1/sync/push",
                Some(&json!({"epoch":epoch,"ops":[operation]})),
            )?;
            if text(&response, "epoch")? != epoch {
                return Err(AppError::new("SYNC_EPOCH_MISMATCH", "服务器恢复代次已变化"));
            }
            let results = response["results"]
                .as_array()
                .filter(|v| v.len() == 1)
                .ok_or_else(|| AppError::new("INVALID_REQUEST", "服务器确认数量无效"))?;
            if results[0]["op_id"].as_str() != Some(&operation.op_id) {
                return Err(AppError::new(
                    "INVALID_REQUEST",
                    "服务器确认的操作标识不一致",
                ));
            }
            if self.cli_mode
                && (!results[0]["status"].is_string()
                    || (results[0]["status"] == "error"
                        && !cli_sync::valid_item(&results[0]["error"])))
            {
                return Err(AppError::new("INVALID_REQUEST", "同步项错误无效"));
            }
            if results[0]["status"] == "conflict" {
                self.pull(profile, &epoch)?;
            }
            if let Err(error) = db::acknowledge_operation(
                &mut db,
                &operation,
                generation,
                &results[0],
                profile,
                self.cli_mode,
            ) {
                if error.retryable || results[0]["status"] != "error" {
                    return Err(error);
                }
                permanent = Some(error);
            } else if self.cli_mode
                && let Some(saved) = db::get_state(
                    &db,
                    &crate::cli_operations::receipt_key(&operation.note_id, generation),
                )?
            {
                let mut row: Value = serde_json::from_str(&saved)?;
                row["note_id"] = json!(operation.note_id);
                row["generation"] = json!(generation.to_string());
                lock(&self.cli_receipts)?.push(row);
            }
            self.event.fetch_add(1, Ordering::SeqCst);
        }
        while let Some((note_id, op_id, base_rev)) = purge::next(&db)? {
            if self.cli_mode {
                let tx = db.unchecked_transaction()?;
                let n = db::note(&tx, &note_id)?;
                crate::cli_operations::store_purge(
                    &tx,
                    &note_id,
                    n.generation,
                    &json!({"sync":"pending","purge_state":"pending",
                    "op_id":op_id,"epoch":epoch,"base_rev":base_rev.to_string()}),
                )?;
                tx.commit()?;
            }
            match self.api(profile, "POST", "/v1/notes/purge", Some(&json!({"epoch":epoch,"op_id":op_id,"note_id":note_id,"base_rev":base_rev.to_string()}))) {
                Ok(response) => {
                    if text(&response, "epoch")? != epoch { return Err(AppError::new("SYNC_EPOCH_MISMATCH", "服务器恢复代次已变化")); }
                    let wire: WireNote = serde_json::from_value(response["note"].clone())?;
                    if wire.id != note_id || counter(&wire.rev)? < base_rev { return Err(AppError::new("INVALID_REQUEST", "永久删除确认不匹配")); }
                    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    if self.cli_mode{
                        let n=db::note(&tx,&note_id)?;
                        crate::cli_operations::store_purge(&tx,&note_id,n.generation,&json!({"sync":"synced","purge_state":"purged","op_id":op_id,"rev":wire.rev,"seq":wire.seq}))?;
                    }
                    purge::install(&tx, &wire)?;
                    tx.commit()?;
                }
                Err(error) if matches!(error.code.as_str(), "PURGE_CONFLICT" | "NOTE_NOT_FOUND") => {
                    let tx = db.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
                    if self.cli_mode{
                        let n=db::note(&tx,&note_id)?;
                        crate::cli_operations::store_purge(&tx,&note_id,n.generation,&json!({"sync":"rejected","purge_state":"rejected","op_id":op_id,"error":{"code":error.code}}))?;
                    }
                    purge::reject(&tx, &note_id)?;
                    tx.commit()?;
                    permanent = Some(error);
                }
                Err(error) => return Err(error),
            }
            self.event.fetch_add(1, Ordering::SeqCst);
        }
        self.pull(profile, &epoch)?;
        let mut info = SyncInfo::new("synced");
        info.pending = db::pending(&db)?;
        let blocked: Option<String> = db
            .query_row(
                "SELECT blocked FROM outbox WHERE blocked IS NOT NULL LIMIT 1",
                [],
                |r| r.get(0),
            )
            .optional()?;
        if let Some(error) = permanent.or_else(|| {
            blocked.map(|serialized| {
                let value: Value = serde_json::from_str(&serialized).unwrap_or(Value::Null);
                let code = value["code"].as_str().unwrap_or("INVALID_REQUEST");
                AppError::new(code, public_message(code))
            })
        }) {
            info.state = "error".into();
            info.error = Some(error);
        } else if self.cli_mode
            && lock(&self.cli_receipts)?
                .iter()
                .any(|r| r["sync"] == "conflict")
        {
            info.state = "error".into();
            info.error = Some(AppError::new("SYNC_CONFLICT", "已生成冲突副本"));
        } else if info.pending > 0 {
            info.state = "pending".into();
        } else {
            let stamp = now();
            db::set_state(&db, "last_success", &stamp)?;
            info.last_success = Some(stamp);
        }
        lock(&self.statuses)?.insert(profile.id.clone(), info);
        self.event.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }

    pub(crate) fn start(this: &Arc<Self>) {
        let weak = Arc::downgrade(this);
        std::thread::spawn(move || {
            let mut next = HashMap::<String, Instant>::new();
            let mut attempts = HashMap::<String, u32>::new();
            loop {
                std::thread::sleep(Duration::from_millis(300));
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                let Ok(profile) = engine.profile(&json!({})) else {
                    continue;
                };
                let manual = engine
                    .manual_requested
                    .lock()
                    .ok()
                    .is_some_and(|mut requested| requested.remove(&profile.id));
                // Tray "sync now" is a one-shot request even when its window
                // is hidden. Background polling/SSE still require foreground.
                if !engine.foreground.load(Ordering::SeqCst) && !manual {
                    continue;
                }
                // Loading platform credentials updates caches and must also drain before install.
                let eligible = {
                    let Ok(_activity) = engine.activity.enter() else {
                        continue;
                    };
                    profile.kind == "account" && engine.token(&profile).is_ok()
                };
                if !eligible {
                    continue;
                }
                if engine
                    .auto_blocked
                    .lock()
                    .is_ok_and(|blocked| blocked.contains(&profile.id))
                {
                    continue;
                }
                if engine.retry_after.lock().is_ok_and(|deadlines| {
                    deadlines
                        .get(&profile.id)
                        .is_some_and(|deadline| *deadline > Instant::now())
                }) {
                    if manual && let Ok(mut requested) = engine.manual_requested.lock() {
                        requested.insert(profile.id.clone());
                    }
                    continue;
                }
                let requested = engine
                    .requested
                    .lock()
                    .ok()
                    .is_some_and(|mut p| p.remove(&profile.id));
                let due = next
                    .get(&profile.id)
                    .is_none_or(|deadline| *deadline <= Instant::now());
                if !requested && !manual && !due {
                    continue;
                }
                let result = engine.synchronize(&profile);
                let wait = if result.as_ref().is_err_and(|e| e.retryable) {
                    let n = attempts.entry(profile.id.clone()).or_default();
                    *n = (*n + 1).min(6);
                    Duration::from_secs((1u64 << (*n - 1)).min(60))
                        + Duration::from_millis((engine.event.load(Ordering::Relaxed) % 7) * 83)
                } else {
                    attempts.remove(&profile.id);
                    Duration::from_secs(30)
                };
                next.insert(profile.id, Instant::now() + wait);
            }
        });
        let weak = Arc::downgrade(this);
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_secs(1));
                let Some(engine) = weak.upgrade() else {
                    break;
                };
                let (profile, token, server) = {
                    let Ok(_activity) = engine.activity.enter() else {
                        continue;
                    };
                    if !engine.foreground.load(Ordering::SeqCst) {
                        continue;
                    }
                    let Ok(profile) = engine.profile(&json!({})) else {
                        continue;
                    };
                    if profile.kind != "account" {
                        continue;
                    }
                    let Ok(token) = engine.token(&profile) else {
                        continue;
                    };
                    let Some(server) = profile.server_url.clone() else {
                        continue;
                    };
                    (profile, token, server)
                };
                let stream = engine
                    .http
                    .get(format!("{server}/v1/events"))
                    .bearer_auth(&token)
                    .header("X-Memo-Protocol", "2")
                    .header("Accept", "text/event-stream")
                    .send();
                let Ok(response) = stream else {
                    continue;
                };
                if response.status().as_u16() == 401 {
                    let Ok(_activity) = engine.activity.enter() else {
                        continue;
                    };
                    let _ = engine.forget_token_if_current(&profile, Some(&token));
                    continue;
                }
                if !response.status().is_success() {
                    continue;
                }
                // A healthy SSE stream can live indefinitely: blocking read timeout restarts
                // on each read. Hold no installation lease while waiting on the network.
                let mut reader = BufReader::new(response);
                loop {
                    let mut bytes = Vec::new();
                    let read = std::io::Read::take(&mut reader, 4097).read_until(b'\n', &mut bytes);
                    if read.is_err() || bytes.is_empty() || bytes.len() > 4096 {
                        break;
                    }
                    let Ok(_activity) = engine.activity.enter() else {
                        break;
                    };
                    if !engine.foreground.load(Ordering::SeqCst)
                        || !engine
                            .profile(&json!({}))
                            .is_ok_and(|p| p.id == profile.id && p.kind == "account")
                        || !engine.token(&profile).is_ok_and(|current| current == token)
                    {
                        break;
                    }
                    let line = String::from_utf8_lossy(&bytes);
                    if let Some(data) = line.strip_prefix("data:")
                        && let Ok(signal) = serde_json::from_str::<Value>(data.trim())
                        && let Ok(db) = engine.open_db(&profile)
                    {
                        let cursor = db::get_state(&db, "cursor")
                            .ok()
                            .flatten()
                            .unwrap_or_else(|| "0".into());
                        let epoch = db::get_state(&db, "epoch")
                            .ok()
                            .flatten()
                            .unwrap_or_default();
                        if signal["epoch"].as_str() != Some(&epoch)
                            || signal["head_seq"].as_str() != Some(&cursor)
                        {
                            engine.changed(&profile);
                        }
                    }
                }
            }
        });
    }
}

fn session_changed() -> AppError {
    AppError {
        code: "SESSION_CHANGED".into(),
        storage_cause: None,
        message: "登录凭据已更新，将继续同步".into(),
        retryable: true,
    }
}

pub(crate) fn retry_delay(value: &str) -> Option<Duration> {
    if let Ok(seconds) = value.trim().parse::<u64>() {
        return Some(Duration::from_secs(seconds));
    }
    let deadline = chrono::DateTime::parse_from_rfc2822(value).ok()?;
    Some(
        (deadline.with_timezone(&chrono::Utc) - chrono::Utc::now())
            .to_std()
            .unwrap_or_default(),
    )
}

pub(crate) fn public_message(code: &str) -> &'static str {
    match code {
        "AUTH_INVALID_CREDENTIALS" => "用户名或密码不正确",
        "AUTH_REQUIRED" => "登录已过期或设备已被吊销，请重新登录",
        "INVITE_INVALID" => "邀请码无效、已使用或已过期",
        "USERNAME_TAKEN" => "用户名已被使用",
        "RATE_LIMITED" => "请求过于频繁，请稍后重试",
        "DEVICE_NOT_REVOKED" => "设备已重新登录，请刷新后先吊销设备",
        "DEVICE_ID_UNAVAILABLE" => "设备标识不可用，请重启应用后重试",
        "SYNC_EPOCH_MISMATCH" => "服务器恢复代次发生变化，本地内容已保留",
        "SHARE_STATE_CHANGED" => "分享状态已变化，请刷新后重新确认",
        "SHARE_NOTE_UNAVAILABLE" => "这条笔记已无法分享",
        "SHARE_LIMIT_REACHED" => "此账号已达到分享数量上限",
        "CURSOR_INVALID" => "同步历史位置无效，本地内容已保留",
        "PROTOCOL_UNSUPPORTED" => "服务器协议不兼容，请升级客户端",
        "INVALID_REQUEST" => "请求参数无效，请检查后重试",
        _ => "服务器暂时无法完成请求，本地内容已保留",
    }
}
