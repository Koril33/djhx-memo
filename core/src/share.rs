use super::*;

#[derive(Clone)]
pub(crate) struct ShareSession {
    profile: String,
    token: String,
    epoch: String,
    selection: u64,
    binding: String,
    manage_only: bool,
    retry_at: Option<Instant>,
}

// CLI callers expect a publish-capable session. GUI management remains
// available during an instance pause so owners can still revoke links.
fn management_mode(status: &Value, cli: bool) -> Option<bool> {
    let caps = status["capabilities"].as_array()?;
    if caps.iter().any(|v| v == "note_share_v1") {
        Some(false)
    } else if !cli && caps.iter().any(|v| v == "note_share_manage_v1") {
        Some(true)
    } else {
        None
    }
}

impl Engine {
    /// Observe capability and epoch without publishing pending local edits.
    pub(crate) fn cli_share_session(&self, profile: &Profile) -> Result<Value> {
        let selection = self.selection_revision.load(Ordering::SeqCst);
        let token = self.token(profile)?;
        let status = self.api_with_token(profile, &token, "GET", "/v1/sync/status", None)?;
        let epoch = text(&status, "epoch")?;
        let db = self.open_db(profile)?;
        if status["protocol_version"] != 2 || !valid_id(&epoch) {
            return Err(AppError::new("PROTOCOL_UNSUPPORTED", "服务端协议不兼容"));
        }
        if bootstrap::pending(&db)? || db::get_state(&db, "epoch")?.as_deref() != Some(&epoch) {
            return Err(AppError::new("SHARE_SYNC_REQUIRED", "请先同步当前空间"));
        }
        self.observe_sharing(profile, &token, &epoch, selection, &status)?;
        self.share_availability(profile)?
            .map(|(binding, _)| json!(binding))
            .ok_or_else(|| AppError::new("SHARE_NOT_AVAILABLE", "账号未启用分享"))
    }

    pub(crate) fn clear_sharing(&self, profile: &str) -> Result<()> {
        let mut current = lock(&self.share)?;
        if current.as_ref().is_some_and(|s| s.profile == profile) {
            *current = None;
        }
        Ok(())
    }

    pub(crate) fn observe_sharing(
        &self,
        profile: &Profile,
        token: &str,
        epoch: &str,
        selection: u64,
        status: &Value,
    ) -> Result<()> {
        let registry = lock(&self.registry)?;
        if registry.selected != profile.id
            || selection != self.selection_revision.load(Ordering::SeqCst)
            || lock(&self.tokens)?.get(&profile.id).map(String::as_str) != Some(token)
        {
            return Ok(());
        }
        let mut current = lock(&self.share)?;
        if let Some(manage_only) =
            management_mode(status, self.cli_mode).filter(|_| valid_id(epoch))
        {
            if !current.as_ref().is_some_and(|s| {
                s.profile == profile.id
                    && s.selection == selection
                    && s.token == token
                    && s.epoch == epoch
                    && s.manage_only == manage_only
            }) {
                *current = Some(ShareSession {
                    profile: profile.id.clone(),
                    token: token.into(),
                    epoch: epoch.into(),
                    selection,
                    manage_only,
                    binding: uuid::Uuid::new_v4().to_string(),
                    retry_at: None,
                });
            }
        } else {
            *current = None;
        }
        Ok(())
    }

    pub(crate) fn share_availability(&self, profile: &Profile) -> Result<Option<(String, bool)>> {
        if profile.kind != "account" || bootstrap::pending(&self.open_db(profile)?)? {
            return Ok(None);
        }
        Ok(self
            .current_share(profile)?
            .map(|s| (s.binding, s.manage_only)))
    }

    fn current_share(&self, profile: &Profile) -> Result<Option<ShareSession>> {
        let registry = lock(&self.registry)?;
        if registry.selected != profile.id
            || registry.logged_out.contains(&profile.id)
            || profile.kind != "account"
        {
            return Ok(None);
        }
        let tokens = lock(&self.tokens)?;
        let current = lock(&self.share)?;
        Ok(current
            .as_ref()
            .filter(|s| {
                s.profile == profile.id
                    && s.selection == self.selection_revision.load(Ordering::SeqCst)
                    && tokens.get(&profile.id) == Some(&s.token)
            })
            .cloned())
    }

    fn share_check(&self, profile: &Profile, session: &ShareSession) -> Result<()> {
        if self
            .current_share(profile)?
            .is_some_and(|s| s.binding == session.binding)
        {
            Ok(())
        } else {
            Err(AppError::new(
                "SESSION_CHANGED",
                "分享操作的账号空间或会话已变化",
            ))
        }
    }

    fn confirmed_share_rev(
        &self,
        profile: &Profile,
        session: &ShareSession,
        id: &str,
        generation: i64,
    ) -> Result<String> {
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut requested = false;
        loop {
            self.share_check(profile, session)?;
            let db = self.open_db(profile)?;
            if bootstrap::pending(&db)?
                || db::get_state(&db, "epoch")?.as_deref() != Some(&session.epoch)
            {
                return Err(AppError::new("SHARE_NOTE_UNAVAILABLE", "账号空间尚未就绪"));
            }
            let note = db::note(&db, id)?;
            if note.deleted
                || matches!(note.purge_state.as_str(), "pending" | "purged")
                || note.generation != generation
            {
                return Err(AppError::new(
                    "SHARE_NOTE_UNAVAILABLE",
                    "笔记状态已变化，请重新打开分享",
                ));
            }
            if note.generation == note.acknowledged
                && let Some(wire) = db::shadow(&db, id)?
                && !wire.deleted
                && !wire.purged
                && wire.content == note.content
            {
                return Ok(wire.rev);
            }
            drop(db);
            if Instant::now() >= deadline {
                return Err(AppError::new(
                    "SHARE_SYNC_PENDING",
                    "笔记尚未同步到云端，请同步后重试",
                ));
            }
            if !requested {
                self.changed(profile);
                requested = true;
            }
            std::thread::sleep(Duration::from_millis(125));
        }
    }

    fn share_request(
        &self,
        profile: &Profile,
        session: &ShareSession,
        path: &str,
        body: Option<Value>,
    ) -> Result<Value> {
        let mut request = self
            .authenticated_request(
                profile,
                &session.token,
                if body.is_some() { "POST" } else { "GET" },
                path,
            )?
            .timeout(Duration::from_secs(7))
            .header("X-Memo-Epoch", &session.epoch);
        if let Some(body) = body {
            if self
                .current_share(profile)?
                .and_then(|s| s.retry_at)
                .is_some_and(|t| t > Instant::now())
            {
                return Err(AppError::new(
                    "RATE_LIMITED",
                    "分享操作过于频繁，请稍后再试",
                ));
            }
            request = request.json(&body);
        }
        self.share_check(profile, session)?;
        let response = request.send().map_err(|_| AppError::network());
        self.share_check(profile, session)?;
        let response = response?;
        match response.status().as_u16() {
            401 => {
                if !self.forget_token_if_current(profile, Some(&session.token))? {
                    self.share_check(profile, session)?;
                }
                return Err(AppError::new("AUTH_REQUIRED", "请重新登录"));
            }
            429 | 503 => {
                if let Some(delay) = response
                    .headers()
                    .get("Retry-After")
                    .and_then(|v| v.to_str().ok())
                    .and_then(sync::retry_delay)
                    .and_then(|d| Instant::now().checked_add(d))
                    && let Some(current) = lock(&self.share)?
                        .as_mut()
                        .filter(|s| s.binding == session.binding)
                {
                    current.retry_at = Some(delay);
                }
            }
            _ => {}
        }
        let result = self.decode(response);
        self.share_check(profile, session)?;
        if result
            .as_ref()
            .is_err_and(|e| e.code == "SYNC_EPOCH_MISMATCH")
        {
            self.changed(profile);
        }
        result
    }

    pub(crate) fn share_dispatch(
        &self,
        profile: &Profile,
        action: &str,
        request: &Value,
    ) -> Result<Value> {
        let session = self
            .current_share(profile)?
            .filter(|s| {
                request["share_session"].as_str() == Some(&s.binding)
                    && request["profile_id"].as_str() == Some(&s.profile)
            })
            .ok_or_else(|| AppError::new("SESSION_CHANGED", "分享操作的账号空间或会话已变化"))?;
        if bootstrap::pending(&self.open_db(profile)?)? {
            return Err(bootstrap::not_ready());
        }
        if action == "share_list" {
            let result = self.share_request(profile, &session, "/v1/shares", None)?;
            let rows = result["shares"]
                .as_array()
                .filter(|rows| rows.len() <= 1000)
                .ok_or_else(invalid_share)?;
            let mut previous: Option<&str> = None;
            for row in rows {
                let id = validate_state(row)?;
                if row["share"].is_null() || previous.is_some_and(|p| p >= id) {
                    return Err(invalid_share());
                }
                previous = Some(id);
            }
            return Ok(result);
        }

        let id = text(request, "note_id")?;
        if !valid_id(&id) {
            return Err(AppError::new("INVALID_REQUEST", "笔记标识无效"));
        }
        let path = format!("/v1/notes/{id}/share");
        let response = if action == "share_get" {
            let expected = if let Some(generation) = request["expected_generation"].as_str() {
                Some(self.confirmed_share_rev(profile, &session, &id, counter(generation)?)?)
            } else {
                None
            };
            let result = self.share_request(profile, &session, &path, None)?;
            if expected.is_some_and(|rev| result["note_rev"] != rev) {
                return Err(AppError::new(
                    "SHARE_STATE_CHANGED",
                    "云端笔记已变化，请重新同步并确认",
                ));
            }
            result
        } else {
            let operation = text(request, "operation")?;
            let request_id = text(request, "request_id")?;
            let version = text(request, "expected_version")?;
            counter(&version)?;
            if !valid_id(&request_id)
                || !matches!(operation.as_str(), "create" | "revoke" | "rotate")
            {
                return Err(AppError::new("INVALID_REQUEST", "分享操作无效"));
            }
            let mut body =
                json!({"action":operation,"request_id":request_id,"expected_version":version});
            if operation != "revoke" {
                if session.manage_only {
                    return Err(AppError::new("SHARE_NOT_AVAILABLE", "实例已暂停公开分享"));
                }
                let generation = counter(&text(request, "expected_generation")?)?;
                let rev = self.confirmed_share_rev(profile, &session, &id, generation)?;
                if request["expected_note_rev"] != rev {
                    return Err(AppError::new(
                        "SHARE_STATE_CHANGED",
                        "云端笔记已变化，请重新确认",
                    ));
                }
                let lifetime = request["expires_in"]
                    .as_u64()
                    .filter(|ttl| matches!(ttl, 86400 | 604800 | 2592000))
                    .ok_or_else(|| AppError::new("INVALID_REQUEST", "分享有效期无效"))?;
                body["expected_note_rev"] = json!(rev);
                body["expires_in"] = json!(lifetime);
            }
            self.share_request(profile, &session, &path, Some(body))?
        };
        if validate_state(&response)? != id {
            return Err(invalid_share());
        }
        Ok(response)
    }
}

fn invalid_share() -> AppError {
    AppError::new("SHARE_INVALID_RESPONSE", "服务器返回的分享状态无效")
}

fn validate_state(state: &Value) -> Result<&str> {
    let id = state["note_id"]
        .as_str()
        .filter(|id| valid_id(id))
        .ok_or_else(invalid_share)?;
    for field in ["note_rev", "version"] {
        let number = state[field]
            .as_str()
            .and_then(|v| counter(v).ok())
            .ok_or_else(invalid_share)?;
        if field == "note_rev" && number == 0 {
            return Err(invalid_share());
        }
    }
    match state.get("share") {
        Some(Value::Null) => {}
        Some(value) => {
            let raw = value["url"].as_str().ok_or_else(invalid_share)?;
            let url = reqwest::Url::parse(raw).map_err(|_| invalid_share())?;
            let token = url.path().strip_prefix("/s/").ok_or_else(invalid_share)?;
            if url.scheme() != "https"
                || url.host_str().is_none()
                || !url.username().is_empty()
                || url.password().is_some()
                || url.query().is_some()
                || url.fragment().is_some()
                || token.len() != 12
                || !token.bytes().all(|c| c.is_ascii_alphanumeric())
                || url.as_str() != raw
            {
                return Err(invalid_share());
            }
            let time = |key: &str| {
                value[key]
                    .as_str()
                    .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
            };
            if !matches!((time("created_at"), time("expires_at")), (Some(created), Some(expires)) if expires > created)
            {
                return Err(invalid_share());
            }
        }
        None => return Err(invalid_share()),
    }
    Ok(id)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pause_keeps_only_gui_management_until_publishing_returns() {
        let paused = json!({"capabilities":["note_share_manage_v1"]});
        assert_eq!(management_mode(&paused, false), Some(true));
        assert_eq!(management_mode(&paused, true), None);
        assert_eq!(management_mode(&json!({"capabilities":[]}), false), None);
        let enabled = json!({"capabilities":["note_share_v1","note_share_manage_v1"]});
        for cli in [true, false] {
            assert_eq!(management_mode(&enabled, cli), Some(false));
        }
    }
}
