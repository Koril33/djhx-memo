use crate::{
    Result, account,
    storage::{self, Session},
};
use clap::Subcommand;
use serde_json::{Value, json};
use std::path::PathBuf;
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Image {
    /// 在给定 UTF-8 字节范围替换选区，默认追加到末尾
    Add {
        id: Uuid,
        file: PathBuf,
        #[arg(long, requires = "end")]
        start: Option<usize>,
        #[arg(long, requires = "start")]
        end: Option<usize>,
        #[arg(long)]
        expected_generation: Option<u64>,
    },
    /// 列出每一处图片引用及本地与云端状态
    List { id: Uuid },
    /// 查看本机占用和当前账号的云端配额
    Usage,
}

pub fn finish_round(s: &Session, mut round: Value) -> Value {
    if round["state"] == "synced" && round["error"].is_null() && round["bootstrap"].is_null() {
        match s.call(json!({"action":"cli_transfer"})) {
            Ok(state) => {
                if state["uploads"].as_u64().unwrap_or(0) + state["downloads"].as_u64().unwrap_or(0)
                    > 0
                {
                    round["ok"] = json!(false);
                }
                round["attachments"] = state;
            }
            Err(code) => {
                round["ok"] = json!(false);
                round["attachment_error"] = json!({"code":code});
            }
        }
    }
    round
}

pub fn execute(s: &Session, args: &Image, wait: bool) -> Result<Value> {
    match args {
        Image::List { id } => s.call(json!({"action":"cli_image_list","id":id.to_string()})),
        Image::Usage => {
            let mut report = s.call(json!({"action":"local_image_usage"}))?;
            if s.account() {
                if let Some(code) = s.access.error() {
                    report["ok"] = json!(false);
                    report["error"] = json!({"code":code});
                } else {
                    match s.call(json!({"action":"attachment_usage"})) {
                        Ok(cloud) => {
                            report["ok"] = json!(!cloud["cloud"].is_null());
                            report["account"] = cloud;
                        }
                        Err(code) => {
                            report["ok"] = json!(false);
                            report["error"] = json!({"code":code});
                        }
                    }
                }
            }
            Ok(report)
        }
        Image::Add {
            id,
            file,
            start,
            end,
            expected_generation,
        } => {
            let note = s.note(&id.to_string())?;
            let source = note["content"].as_str().ok_or("INVALID_CORE_RESPONSE")?;
            let start = start.unwrap_or(source.len());
            let end = end.unwrap_or(source.len());
            if source.get(start..end).is_none() {
                return Err("ATTACHMENT_INVALID_POSITION".into());
            }
            let anchor = s.call(json!({"action":"attachment_editor_anchor"}))?;
            let generation = expected_generation
                .map(|g| json!(g.to_string()))
                .unwrap_or_else(|| note["generation"].clone());
            let request = json!({"profile_id":s.space,"selection_revision":anchor["selection_revision"],
                "id":id.to_string(),"expected_generation":generation,"request_id":Uuid::new_v4().to_string(),
                "source":source,"start":start,"end":end});
            let saved = storage::decode(
                &s.app
                    .insert_local_image_from_path(&request.to_string(), file),
            )?;
            let mut receipt = account::finish(s, &saved["note"], wait);
            let digest = &saved["digest"];
            receipt["may_shift_color"] = saved["may_shift_color"].clone();
            receipt["image"] = if wait && receipt["ok"] == true {
                let transfer = s
                    .call(json!({"action":"cli_transfer","digest":digest}))
                    .unwrap_or_else(
                        |code| json!({"digest":digest,"state":"unknown","error":{"code":code}}),
                    );
                if transfer["state"] != "verified" {
                    receipt["ok"] = json!(false);
                }
                transfer
            } else {
                json!({"digest":digest,"state":if s.account() {"pending"} else {"local_only"}})
            };
            Ok(receipt)
        }
    }
}
