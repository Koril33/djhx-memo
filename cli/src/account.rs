use crate::{
    Result,
    credentials::{hidden, secret_line},
    storage::Session,
};
use clap::{Args, Subcommand};
use serde_json::{Value, json};

use uuid::Uuid;

#[derive(Args)]
pub struct Login {
    pub username: String,
    #[arg(long, default_value = "https://memo.djhx.site")]
    server: String,
    #[arg(long, default_value = "mxm CLI")]
    device_name: String,
    /// 从 stdin 逐行读取密码、注册邀请码
    #[arg(long)]
    pub secrets_stdin: bool,
    /// 仅保存登录，稍后运行 mxm sync 初始化云笔记
    #[arg(long)]
    pub skip_initial_sync: bool,
}
#[derive(Subcommand)]
pub enum Device {
    List,
    Revoke { id: Uuid },
    Forget { id: Uuid },
}

pub fn authenticate(
    s: &Session,
    args: &Login,
    register: bool,
    keep_stdin_bom: bool,
) -> Result<Value> {
    s.prepare_login(&args.server, &args.username, args.secrets_stdin)?;
    let mut input = crate::credentials::stdin_secrets(keep_stdin_bom);
    let mut read = |label| {
        if args.secrets_stdin {
            secret_line(&mut input)
        } else {
            hidden(label)
        }
    };
    let password = read("账号密码")?;
    let mut request = json!({"action":if register{"register"}else{"login"},"username":args.username,
        "server_url":args.server,"device_name":args.device_name,"password":password});
    if register {
        request["invite_code"] = json!(read("注册邀请码")?)
    }
    let mut result = s.call(request).inspect_err(|code| {
        if code == "CLI_AUTH_UNCONFIRMED" {
            eprintln!("可能已注册或轮换凭据。请确认账号状态后重新登录，不要再次提交邀请码。");
        }
    })?;
    if result["credential_persistent"] != true {
        return Err(s
            .access
            .error()
            .unwrap_or_else(|| "CREDENTIAL_NOT_SAVED".into()));
    }
    if let Some(id) = result["profile"]["id"].as_str() {
        s.clear_login_observation(id);
    }
    // Once the grant is committed a failed initial pull is a partial success.
    // Never turn it into a second enrollment or a request for another invite.
    let initial = if args.skip_initial_sync {
        Value::Null
    } else {
        initial_sync(s, &result["profile"]).unwrap_or_else(round_error)
    };
    result["authenticated"] = json!(true);
    result["ok"] = json!(initial.is_null() || initial["ok"] == true);
    if result["ok"] == false {
        eprintln!("账号认证已成功，无需再次注册。");
        match initial["state"].as_str() {
            Some("auth_required") => eprintln!("会话已失效，请重新登录。"),
            Some("recovery_required") => eprintln!("同步历史已变化，请用 mxm status 核对空间。"),
            _ if !initial["summary_error"].is_null() => {
                eprintln!("同步摘要未保存，请检查本地存储并运行 mxm status。")
            }
            _ => {
                if let Some(seconds) = initial["retry_after_seconds"].as_u64() {
                    eprintln!("请等待 {seconds} 秒后运行 mxm sync 继续首次同步。");
                } else {
                    eprintln!("首次同步未完成，请检查 mxm status 并运行 mxm sync 继续。");
                }
            }
        }
    }
    result["initial_sync"] = initial;
    Ok(result)
}

fn initial_sync(s: &Session, profile: &Value) -> Result<Value> {
    let id = profile["id"].as_str().ok_or("INVALID_CORE_RESPONSE")?;
    // The session snapshot predates the grant. Query the actual selected
    // account, reusing the newly verified in-process token and already read FD.
    let current = s.call_for(id, json!({"action":"state"}))?;
    if current["profile"] != *profile || current["credential_persistent"] != true {
        return Err("SESSION_CHANGED".into());
    }
    let mut status = current["sync"].clone();
    if status["bootstrap"].is_null() {
        return Ok(Value::Null);
    }
    if inactive(&status) || waiting(&status) {
        status["ok"] = json!(false);
        return Ok(status);
    }
    eprintln!("正在首次同步云笔记，若中断可运行 mxm sync 继续。");
    let info = s.call_for(
        id,
        json!({"action":"sync","wait":true,"bootstrap_only":true}),
    )?;
    Ok(round_result(info))
}

fn waiting(status: &Value) -> bool {
    status["retry_after_seconds"]
        .as_u64()
        .is_some_and(|n| n > 0)
}

fn inactive(status: &Value) -> bool {
    matches!(
        status["bootstrap"]["phase"].as_str(),
        Some("failed" | "paused")
    )
}

pub fn sync(s: &Session) -> Value {
    sync_round(s, false)
}

/// Only an explicit whole-space sync may resume a stopped initial import.
pub fn sync_space(s: &Session) -> Value {
    sync_round(s, true)
}

fn sync_round(s: &Session, resume: bool) -> Value {
    // A rejected early retry must not unlock the credential backend or extend the deadline.
    if waiting(&s.info["sync"]) {
        let mut result = s.info["sync"].clone();
        result["ok"] = json!(false);
        return result;
    }
    if let Err(code) = s.ensure_remote() {
        let state = if code == "AUTH_REQUIRED" {
            "auth_required"
        } else {
            "credential_error"
        };
        return json!({"state":state,"error":{"code":code},"ok":false});
    }
    if let Some(code) = s.access.error() {
        return json!({"state":"credential_error","error":{"code":code},"ok":false});
    }
    if resume
        && inactive(&s.info["sync"])
        && let Err(code) = s.call(json!({"action":"resume_bootstrap"}))
    {
        return round_error(code);
    }
    s.call(json!({"action":"sync","wait":true}))
        .map(round_result)
        .unwrap_or_else(round_error)
}

fn round_error(code: String) -> Value {
    json!({"state":"error","error":{"code":code},"ok":false})
}

fn round_result(mut info: Value) -> Value {
    let conflicts = info["receipts"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|r| r["sync"] == "conflict"));
    info["ok"] = json!(
        info["error"].is_null()
            && info["summary_error"].is_null()
            && info["bootstrap"].is_null()
            && info["state"] == "synced"
            && !conflicts
    );
    info
}
pub fn receipt(
    s: &Session,
    id: &Value,
    g: &Value,
    purge: bool,
    op_id: Option<&Uuid>,
    round: &Value,
) -> Value {
    let mut data = json!({"note_id":id,"generation":g,"local":"saved"});
    let action = if purge && round["ok"] == true {
        "confirm_observed_purge"
    } else {
        "write_receipt"
    };
    let target=s.call(json!({"action":action,"id":id,"generation":g,"purge":purge,"op_id":op_id.map(ToString::to_string)}));
    let mut outcome = round.clone();
    let exact = match target {
        Ok(value) => value,
        Err(code) if action == "confirm_observed_purge" => {
            outcome["state"] = json!(match code.as_str() {
                "RATE_LIMITED" => "rate_limited",
                "SERVER_BUSY" => "server_busy",
                "NETWORK_UNAVAILABLE" => "offline",
                _ => "error",
            });
            outcome["error"] = json!({"code":code});
            s.call(json!({"action":"write_receipt","id":id,"generation":g,"purge":true,"op_id":op_id.map(ToString::to_string)}))
                .unwrap_or_else(|code|json!({"sync":"unknown","local":"unknown","error":{"code":code}}))
        }
        Err(code) => json!({"sync":"unknown","local":"unknown","error":{"code":code}}),
    };
    if let Some(obj) = exact.as_object() {
        for (k, v) in obj {
            data[k] = v.clone();
        }
    }
    if let Some(confirmation) = data.as_object_mut().and_then(|v| v.remove("confirmation")) {
        outcome = confirmation;
    }
    combine(data, &outcome)
}

fn combine(mut data: Value, round: &Value) -> Value {
    let pending = data["sync"] == "pending";
    data["target_sync"] = data["sync"].clone();
    data["round_state"] = round["state"].clone();
    data["round_error"] = round["error"].clone();
    data["retry_after_seconds"] = round["retry_after_seconds"].clone();
    if !round["summary_error"].is_null() {
        data["summary_error"] = round["summary_error"].clone();
    }
    if pending {
        if !round["error"].is_null() {
            data["sync"] = round["state"].clone();
            data["error"] = round["error"].clone();
        } else if !round["bootstrap"].is_null() {
            data["sync"] = json!("initializing");
        }
        if round["error"].is_null()
            || round["error"]["retryable"] == true
            || matches!(
                round["state"].as_str(),
                Some(
                    "credential_error"
                        | "auth_required"
                        | "rate_limited"
                        | "server_busy"
                        | "offline"
                )
            )
        {
            data["retry"] = json!("sync");
        }
    }
    data["ok"] = json!(data["sync"] == "synced" && data["summary_error"].is_null());
    data
}
pub fn finish(s: &Session, n: &Value, wait: bool) -> Value {
    let mut out = if wait {
        receipt(s, &n["id"], &n["generation"], false, None, &sync(s))
    } else {
        json!({"note_id":n["id"],"generation":n["generation"],"local":"saved","sync":if s.account(){"pending"}else{"local"}})
    };
    for field in ["original_id", "copy_id"] {
        if !n[field].is_null() {
            out[field] = n[field].clone()
        }
    }
    out["local"] = json!("saved");
    out["space_id"] = json!(s.space);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unrelated_failures_cannot_replace_target_facts() {
        let busy = json!({"state":"server_busy","error":{"code":"SERVER_BUSY","retryable":true},"retry_after_seconds":8});
        for target in [
            "synced",
            "unknown",
            "superseded",
            "observed_purged",
            "conflict",
            "rejected",
        ] {
            let row = combine(
                json!({"sync":target,"op_id":"op","error":{"code":"target"}}),
                &busy,
            );
            assert_eq!(row["ok"], target == "synced");
            assert_eq!(row["sync"], target);
            assert_eq!(row["error"]["code"], "target");
            assert_eq!(row["round_error"]["code"], "SERVER_BUSY");
            assert_eq!(row["retry_after_seconds"], 8);
            assert!(row["retry"].is_null());
        }
        let pending = combine(json!({"sync":"pending"}), &busy);
        assert_eq!(pending["sync"], "server_busy");
        assert_eq!(pending["target_sync"], "pending");
        assert_eq!(pending["retry"], "sync");
        let failed = combine(
            json!({"sync":"synced"}),
            &json!({"state":"synced","summary_error":{"code":"CLI_SYNC_STATE_WRITE_FAILED"}}),
        );
        assert_eq!(failed["ok"], false);
        assert_eq!(failed["sync"], "synced");
        assert!(failed["round_error"].is_null() && failed["retry"].is_null());
    }
}
