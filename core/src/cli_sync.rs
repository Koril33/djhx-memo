//! Device-private CLI observations. Only the operation ledger can acknowledge a write.
use super::*;
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Attempt {
    version: u8,
    profile: String,
    session: String,
    epoch: Option<String>,
    state: String,
    code: Option<String>,
    retryable: bool,
    until_ms: Option<i64>,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

fn write_failure() -> AppError {
    AppError::new(
        "CLI_SYNC_STATE_WRITE_FAILED",
        "无法记录同步状态，请检查本地存储",
    )
}

pub(super) fn retry_header(headers: &reqwest::header::HeaderMap) -> Option<Duration> {
    let mut fields = headers.get_all("retry-after").iter();
    let first = fields.next()?.to_str().ok()?.trim();
    if fields.next().is_some() || first.is_empty() {
        return None;
    }
    if first.bytes().all(|c| c.is_ascii_digit()) {
        let delay = Duration::from_secs(first.parse().ok()?);
        now_ms().checked_add(i64::try_from(delay.as_millis()).ok()?)?;
        return Some(delay);
    }
    let date = chrono::NaiveDateTime::parse_from_str(first, "%a, %d %b %Y %H:%M:%S GMT").ok()?;
    Some(
        (date.and_utc() - chrono::Utc::now())
            .to_std()
            .unwrap_or_default(),
    )
}

pub(super) fn classification(code: &str) -> &'static str {
    match code {
        "RATE_LIMITED" => "rate_limited",
        "SERVER_BUSY" => "server_busy",
        "NETWORK_UNAVAILABLE" => "offline",
        "AUTH_REQUIRED" => "auth_required",
        "RECOVERY_REQUIRED" => "recovery_required",
        _ => "error",
    }
}

pub(super) fn valid_item(error: &Value) -> bool {
    matches!(
        error["code"].as_str(),
        Some(
            "INVALID_REQUEST"
                | "NOTE_TOO_LARGE"
                | "NOTE_NOT_FOUND"
                | "INVALID_BASE_REV"
                | "OP_ID_REUSED"
                | "NOTE_PURGED"
                | "INTERNAL_ERROR"
                | "PAYLOAD_TOO_LARGE"
        )
    ) && error["retryable"].is_boolean()
}

// Server error strings are untrusted. Never print or retain arbitrary content,
// even if a server formatted it like an uppercase identifier.
pub(super) fn valid_http(status: u16, code: &str) -> bool {
    valid_error(status, code)
        || matches!(
            (status, code),
            (401, "AUTH_INVALID_CREDENTIALS")
                | (
                    403,
                    "INVITE_INVALID" | "ATTACHMENT_QUOTA_EXCEEDED" | "WEB_ORIGIN_DENIED"
                )
                | (
                    409,
                    "DEVICE_NOT_REVOKED"
                        | "DEVICE_ID_UNAVAILABLE"
                        | "USERNAME_TAKEN"
                        | "SHARE_NOTE_UNAVAILABLE"
                        | "SHARE_STATE_CHANGED"
                        | "SHARE_LIMIT_REACHED"
                )
                | (408, "ATTACHMENT_UPLOAD_TIMEOUT")
                | (411, "ATTACHMENT_LENGTH_REQUIRED")
                | (413, "ATTACHMENT_TOO_LARGE")
                | (415, "ATTACHMENT_UNSUPPORTED_MEDIA_TYPE")
                | (
                    422,
                    "ATTACHMENT_DIGEST_MISMATCH" | "ATTACHMENT_INVALID_IMAGE"
                )
                | (503, "ATTACHMENTS_DISABLED" | "ATTACHMENT_GC_DISABLED")
                | (507, "ATTACHMENT_STORAGE_FULL")
        )
}

pub(super) fn valid_error(status: u16, code: &str) -> bool {
    matches!(
        (status, code),
        (400, "INVALID_REQUEST")
            | (401, "AUTH_REQUIRED")
            | (404, "NOT_FOUND")
            | (
                409,
                "SYNC_EPOCH_MISMATCH"
                    | "CURSOR_INVALID"
                    | "BOOTSTRAP_TOO_LARGE"
                    | "OP_ID_REUSED"
                    | "PURGE_CONFLICT"
                    | "NOTE_PURGED"
            )
            | (410, "BOOTSTRAP_EXPIRED")
            | (413, "PAYLOAD_TOO_LARGE")
            | (
                422,
                "NOTE_TOO_LARGE" | "NOTE_NOT_FOUND" | "INVALID_BASE_REV"
            )
            | (426, "PROTOCOL_UNSUPPORTED")
            | (429, "RATE_LIMITED")
            | (500, "INTERNAL_ERROR")
            | (503, "SERVER_BUSY" | "ATTACHMENT_INDEX_INCOMPLETE")
    )
}

fn safe_code(code: &str) -> &str {
    if [400, 401, 404, 409, 410, 413, 422, 426, 429, 500, 503]
        .into_iter()
        .any(|s| valid_error(s, code))
        || matches!(
            code,
            "NETWORK_UNAVAILABLE"
                | "LOCAL_STORAGE_FAILED"
                | "RECOVERY_REQUIRED"
                | "BOOTSTRAP_INVALID_RESPONSE"
                | "BOOTSTRAP_CURSOR_INVALID"
                | "BOOTSTRAP_NOT_READY"
                | "SESSION_CHANGED"
                | "PROFILE_CHANGED"
                | "SYNC_CONFLICT"
                | "DATASET_CHANGED"
        )
    {
        code
    } else {
        "INVALID_REQUEST"
    }
}

impl Attempt {
    fn wait(&self) -> Option<u64> {
        self.until_ms
            .map(|end| (end.saturating_sub(now_ms()).max(0) as u64).div_ceil(1000))
    }
    fn describe(&self, mut value: Value) -> Value {
        let wait = self.wait();
        let error = self.code.as_deref().map(safe_code);
        let state = if let Some(code) = error {
            classification(code)
        } else if self.state == "synced" && value["pending"] == 0 && value["bootstrap"].is_null() {
            "synced"
        } else if value["pending"] != 0 || !value["bootstrap"].is_null() {
            "pending"
        } else {
            "unknown"
        };
        value["state"] = json!(state);
        value["retry_after_seconds"] = json!(wait);
        value["error"] = json!(error.map(|code| AppError {
            code: code.into(),
            storage_cause: None,
            message: sync::public_message(code).into(),
            retryable: self.retryable
        }));
        value["last_attempt"] = json!({"state":self.state,"error":error.map(|c|json!({"code":c})),"retry_after_seconds":wait});
        if !value["bootstrap"].is_null()
            && !matches!(
                value["bootstrap"]["phase"].as_str(),
                Some("failed" | "paused")
            )
            && self.retryable
        {
            value["bootstrap"]["phase"] = json!("retry_wait");
        }
        value
    }
}

impl Engine {
    pub(super) fn cli_active_session(
        &self,
        registry: &Registry,
        p: &Profile,
    ) -> Result<Option<String>> {
        if p.kind != "account"
            || p.read_only
            || registry.logged_out.contains(&p.id)
            || !registry.persistent_bindings.contains(&p.id)
        {
            return Ok(None);
        }
        self.cli_session_id(p)
    }

    pub(super) fn cli_search_scope(
        &self,
        registry: &Registry,
    ) -> Result<Vec<(String, Option<String>)>> {
        let mut scope = Vec::new();
        for p in &registry.profiles {
            let session = self.cli_active_session(registry, p)?;
            if p.kind == "local" || session.is_some() {
                scope.push((p.id.clone(), session));
            }
        }
        Ok(scope)
    }

    pub(super) fn cli_status(&self, p: &Profile, session: Option<&str>) -> Result<Value> {
        let mut info = json!(self.sync_info(p)?);
        info["last_attempt"] = Value::Null;
        info["retry_after_seconds"] = Value::Null;
        if p.kind != "account" {
            return Ok(info);
        }
        let Some(session) = session else {
            info["state"] = json!("auth_required");
            return Ok(info);
        };
        let attempt: Attempt = match storage_paths::read_json(&self.dataset.cli_summary_path(p)) {
            Ok(v) => v,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(without_history(info)),
            Err(_) => return Err(AppError::new("CLI_SYNC_STATE_INVALID", "无法读取同步状态")),
        };
        if attempt.version != 1
            || attempt.profile != p.id
            || !matches!(
                attempt.state.as_str(),
                "synced"
                    | "unknown"
                    | "pending"
                    | "offline"
                    | "rate_limited"
                    | "server_busy"
                    | "error"
                    | "auth_required"
                    | "recovery_required"
            )
        {
            return Err(AppError::new("CLI_SYNC_STATE_INVALID", "同步记录无效"));
        }
        if attempt.session != session || attempt.epoch != db::get_state(&self.open_db(p)?, "epoch")?
        {
            return Ok(without_history(info));
        }
        Ok(attempt.describe(info))
    }

    // Confirmation is scoped to the original dispatched purge. Its quota must
    // neither suppress ordinary sync nor authorize replay under a new identity.
    pub(super) fn cli_confirm_purge(
        &self,
        p: &Profile,
        payload: &Value,
        row: &mut Value,
    ) -> Result<Option<Value>> {
        let Some(op) = payload["op_id"].as_str().filter(|id| valid_id(id)) else {
            return Err(AppError::new("INVALID_REQUEST", "永久删除回执无效"));
        };
        let session = self
            .cli_active_session(&*lock(&self.registry)?, p)?
            .ok_or_else(|| AppError::new("AUTH_REQUIRED", "请重新登录"))?;
        let path = self
            .dataset
            .cli_summary_path(p)
            .with_extension(format!("purge-{op}.json"));
        let epoch = db::get_state(&self.open_db(p)?, "epoch")?;
        let previous: Option<Attempt> = match storage_paths::read_json(&path) {
            Ok(v) => Some(v),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => return Err(AppError::new("CLI_SYNC_STATE_INVALID", "无法读取确认状态")),
        };
        if let Some(a) = previous
            && a.version == 1
            && a.profile == p.id
            && a.epoch == epoch
            && a.session == session
            && a.wait().is_some_and(|n| n > 0)
        {
            row["confirmation"] = a.describe(json!({}));
            return Ok(None);
        }
        lock(&self.retry_after)?.remove(&p.id);
        match self.api(p, "POST", "/v1/notes/purge", Some(payload)) {
            Ok(value) => {
                let _ = std::fs::remove_file(path);
                Ok(Some(value))
            }
            Err(error) => {
                let code = safe_code(&error.code);
                let until_ms = lock(&self.retry_after)?.get(&p.id).and_then(|deadline| {
                    now_ms().checked_add(
                        deadline
                            .saturating_duration_since(Instant::now())
                            .as_millis() as i64,
                    )
                });
                let a = Attempt {
                    version: 1,
                    profile: p.id.clone(),
                    session,
                    epoch,
                    state: classification(code).into(),
                    code: Some(code.into()),
                    retryable: error.retryable,
                    until_ms,
                };
                row["confirmation"] = a.describe(json!({}));
                if until_ms.is_some() && storage_paths::write_json(&path, &a).is_err() {
                    row["confirmation"]["summary_error"] = json!({"code":write_failure().code});
                }
                Ok(None)
            }
        }
    }

    pub(super) fn cli_round(&self, p: &Profile) -> Result<Value> {
        let session = self
            .cli_active_session(&*lock(&self.registry)?, p)?
            .ok_or_else(|| AppError::new("AUTH_REQUIRED", "请重新登录"))?;
        let status = self.cli_status(p, Some(&session))?;
        if status["retry_after_seconds"]
            .as_u64()
            .is_some_and(|n| n > 0)
        {
            return Ok(status);
        }
        self.token(p)?;
        let path = self.dataset.cli_summary_path(p);
        let mut attempt = Attempt {
            version: 1,
            profile: p.id.clone(),
            session,
            epoch: db::get_state(&self.open_db(p)?, "epoch")?,
            state: "unknown".into(),
            code: None,
            retryable: false,
            until_ms: None,
        };
        lock(&self.retry_after)?.remove(&p.id);
        storage_paths::write_json(&path, &attempt).map_err(|_| write_failure())?;
        let result = self.synchronize(p);
        let info = self.sync_info(p)?;
        let receipts = std::mem::take(&mut *lock(&self.cli_receipts)?);
        let conflict = receipts.iter().any(|r| r["sync"] == "conflict");
        let error = result
            .err()
            .or_else(|| info.error.clone())
            .or_else(|| conflict.then(|| AppError::new("SYNC_CONFLICT", "已生成冲突副本")));
        if let Some(error) = error {
            let code = safe_code(&error.code);
            attempt.state = classification(code).into();
            attempt.code = Some(code.into());
            attempt.retryable = error.retryable;
            if matches!(code, "SERVER_BUSY" | "RATE_LIMITED")
                && let Some(deadline) = lock(&self.retry_after)?.get(&p.id)
            {
                attempt.until_ms = now_ms().checked_add(
                    deadline
                        .saturating_duration_since(Instant::now())
                        .as_millis() as i64,
                );
            }
        } else if info.state == "synced" && info.pending == 0 && info.bootstrap.is_none() {
            attempt.state = "synced".into();
        } else if info.pending != 0 || info.bootstrap.is_some() {
            attempt.state = "pending".into();
        }
        let mut value = attempt.describe(json!(info));
        value["receipts"] = json!(receipts);
        // A logout, recovery or replacement invalidates this attempt, including its deadline.
        let registry = lock(&self.registry)?;
        if self.cli_active_session(&registry, p)?.as_ref() == Some(&attempt.session)
            && db::get_state(&self.open_db(p)?, "epoch")? == attempt.epoch
            && storage_paths::write_json(&path, &attempt).is_err()
        {
            value["summary_error"] = json!({"code":write_failure().code});
        }
        Ok(value)
    }
}

fn without_history(mut info: Value) -> Value {
    info["state"] = json!(if info["pending"] != 0 || !info["bootstrap"].is_null() {
        "pending"
    } else {
        "unknown"
    });
    info
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ambiguous_retry_headers_are_ignored() {
        let mut headers = reqwest::header::HeaderMap::new();
        for raw in [
            "+5",
            "-1",
            "5, 10",
            "18446744073709551615",
            "1.5",
            "not a date",
        ] {
            headers.insert("retry-after", raw.parse().unwrap());
            assert_eq!(retry_header(&headers), None);
        }
        for raw in ["0", "Sun, 06 Nov 1994 08:49:37 GMT"] {
            headers.insert("retry-after", raw.parse().unwrap());
            assert_eq!(retry_header(&headers), Some(Duration::ZERO));
        }
        headers.append("retry-after", "3".parse().unwrap());
        assert_eq!(retry_header(&headers), None);
        assert!(!valid_http(400, "UNTRUSTED_DATA_ECHO"));
        assert!(!valid_http(503, "AUTH_INVALID_CREDENTIALS"));
        assert!(valid_http(401, "AUTH_INVALID_CREDENTIALS"));
        assert!(!valid_error(429, "SERVER_BUSY"));
        assert!(!valid_error(500, "RATE_LIMITED"));
        assert_eq!(classification("INTERNAL_ERROR"), "error");
    }
}
