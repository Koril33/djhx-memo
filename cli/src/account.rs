use crate::{
    Result,
    credentials::{hidden, secret_line},
    storage::Session,
};
use clap::{Args, Subcommand};
use serde_json::{Value, json};
use std::io;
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
    secrets_stdin: bool,
}
#[derive(Subcommand)]
pub enum Device {
    List,
    Revoke { id: Uuid },
    Forget { id: Uuid },
}

pub fn authenticate(s: &Session, args: &Login, register: bool) -> Result<Value> {
    s.access
        .preflight(s.app.cli_login_binding(&args.server, &args.username))?;
    let mut input = io::stdin().lock();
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
    let result = s.call(request)?;
    if result["credential_persistent"] != true {
        return Err(s
            .access
            .error()
            .unwrap_or_else(|| "CREDENTIAL_NOT_SAVED".into()));
    }
    Ok(result)
}
pub fn sync(s: &Session) -> Value {
    if let Some(code) = s.access.error() {
        return json!({"state":"credential_error","error":{"code":code},"ok":false});
    }
    match s.call(json!({"action":"sync","wait":true})) {
        Err(code) => json!({"state":"error","error":{"code":code},"ok":false}),
        Ok(mut info) => {
            let conflicts = info["receipts"]
                .as_array()
                .is_some_and(|rows| rows.iter().any(|r| r["sync"] == "conflict"));
            info["ok"] = json!(
                info["error"].is_null()
                    && info["bootstrap"].is_null()
                    && info["state"] == "synced"
                    && !conflicts
            );
            info
        }
    }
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
    let exact = match target {
        Ok(value) => value,
        Err(code) => json!({"sync":"unknown","local":"unknown","error":{"code":code}}),
    };
    if let Some(obj) = exact.as_object() {
        for (k, v) in obj {
            data[k] = v.clone()
        }
    }
    if !round["error"].is_null() || !round["bootstrap"].is_null() {
        if data["sync"] != "conflict" {
            data["target_sync"] = data["sync"].take();
            data["sync"] = if round["bootstrap"].is_null() {
                round["state"].clone()
            } else {
                json!("initializing")
            };
        }
        data["error"] = round["error"].clone();
        data["ok"] = json!(false);
    } else {
        data["ok"] = json!(data["sync"] == "synced");
    }
    if data["ok"] == false
        && matches!(
            data["sync"].as_str(),
            Some(
                "offline"
                    | "pending"
                    | "initializing"
                    | "credential_error"
                    | "auth_required"
                    | "observed_purged"
            )
        )
    {
        data["retry"] = json!("sync");
    }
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
