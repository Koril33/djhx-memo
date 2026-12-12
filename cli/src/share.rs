use crate::{Result, storage::Session};
use clap::{Args, Subcommand, ValueEnum};
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Clone, Copy, ValueEnum)]
pub enum Lifetime {
    #[value(name = "1d")]
    Day,
    #[value(name = "7d")]
    Week,
    #[value(name = "30d")]
    Month,
}
impl Lifetime {
    fn seconds(self) -> u32 {
        match self {
            Self::Day => 86400,
            Self::Week => 604800,
            Self::Month => 2592000,
        }
    }
}
#[derive(Args)]
pub struct Write {
    id: Uuid,
    #[arg(long)]
    expected_rev: u64,
    #[arg(long)]
    expected_version: u64,
    #[arg(long, value_enum)]
    expires: Lifetime,
    /// 确认当前及随后同步的内容可被任何持链接者读取
    #[arg(long)]
    yes: bool,
    /// 在本次业务输出中包含访问链接
    #[arg(long)]
    url: bool,
}
#[derive(Subcommand)]
pub enum Share {
    List,
    Show {
        id: Uuid,
        #[arg(long)]
        url: bool,
    },
    Create(Write),
    Rotate(Write),
    Revoke {
        id: Uuid,
        #[arg(long)]
        expected_version: u64,
        #[arg(long)]
        yes: bool,
    },
}

fn state(row: &Value, url: bool) -> Value {
    let mut out = json!({"note_id":row["note_id"],"note_rev":row["note_rev"],"version":row["version"],"share":null});
    if !row["share"].is_null() {
        let share = &row["share"];
        out["share"] = json!({"created_at":share["created_at"],"expires_at":share["expires_at"]});
        if url {
            out["share"]["url"] = share["url"].clone();
        }
    }
    out
}

pub fn execute(s: &Session, cmd: &Share) -> Result<Value> {
    if let Some(e) = s.access.error() {
        return Err(e);
    }
    let binding = s.call(json!({"action":"cli_share_session"}))?;
    let get = |id: &Uuid| {
        s.call(json!({"action":"share_get","note_id":id.to_string(),"share_session":binding}))
    };
    let (id, version, confirmed, op, grant) = match cmd {
        Share::List => {
            let list = s.call(json!({"action":"share_list","share_session":binding}))?;
            let rows: Vec<_> = list["shares"]
                .as_array()
                .ok_or("INVALID_CORE_RESPONSE")?
                .iter()
                .map(|v| state(v, false))
                .collect();
            return Ok(json!({"shares":rows}));
        }
        Share::Show { id, url } => return Ok(state(&get(id)?, *url)),
        Share::Create(w) | Share::Rotate(w) => (
            &w.id,
            w.expected_version,
            w.yes,
            if matches!(cmd, Share::Create(_)) {
                "create"
            } else {
                "rotate"
            },
            Some(w),
        ),
        Share::Revoke {
            id,
            expected_version,
            yes,
        } => (id, *expected_version, *yes, "revoke", None),
    };
    if !confirmed {
        return Err("SHARE_CONFIRMATION_REQUIRED".into());
    }
    let mut request = json!({"action":"share_write","share_session":binding,"note_id":id.to_string(),
        "operation":op,"request_id":Uuid::new_v4().to_string(),"expected_version":version.to_string()});
    if let Some(w) = grant {
        request["expected_generation"] = s.note(&id.to_string())?["generation"].clone();
        request["expected_note_rev"] = json!(w.expected_rev.to_string());
        request["expires_in"] = json!(w.expires.seconds());
    }
    match s.call(request) {
        Ok(row) => Ok(state(&row, grant.is_some_and(|w| w.url))),
        Err(code) => {
            // A lost HTTP response may follow a committed write. Return the readback
            // separately and never issue another mutation against a newer version.
            let mut result = json!({"ok":false,"error":{"code":code}});
            match get(id) {
                Ok(row) => result["current"] = state(&row, false),
                Err(read_code) => result["readback_error"] = json!({"code":read_code}),
            }
            Ok(result)
        }
    }
}
