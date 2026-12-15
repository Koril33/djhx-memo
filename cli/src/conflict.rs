use crate::{Result, account, storage::Session, writing};
use clap::Subcommand;
use djhx_memo_core::StoragePaths;
use serde_json::{Value, json};
use uuid::Uuid;

#[derive(Subcommand)]
pub enum Conflict {
    List,
    Show {
        copy: Uuid,
    },
    Diff {
        copy: Uuid,
    },
    Resolve {
        copy: Uuid,
        #[arg(long)]
        target: Uuid,
        #[arg(long)]
        original_generation: u64,
        #[arg(long)]
        copy_generation: u64,
        #[arg(long)]
        editor: bool,
    },
}
pub fn execute(
    s: Session,
    paths: &StoragePaths,
    cmd: &Conflict,
    cli: &crate::Cli,
) -> Result<Value> {
    if matches!(cmd, Conflict::List) {
        let mut pairs = Vec::new();
        for deleted in [false, true] {
            let list = s.call(json!({"action":"list","deleted":deleted}))?;
            for n in list.as_array().ok_or("INVALID_CORE_RESPONSE")? {
                if let Some(original) = n["conflict"]["source_note_id"].as_str() {
                    pairs.push(json!({"copy_id":n["id"],"original_id":original,"title":n["title"],"generation":n["generation"],"deleted":deleted}));
                }
            }
        }
        return Ok(json!(pairs));
    }
    let copy_id = match cmd {
        Conflict::Show { copy } | Conflict::Diff { copy } | Conflict::Resolve { copy, .. } => copy,
        Conflict::List => unreachable!(),
    }
    .to_string();
    let copy = s.note(&copy_id)?;
    let original = s.note(
        copy["conflict"]["source_note_id"]
            .as_str()
            .ok_or("NOT_CONFLICT")?,
    )?;
    match cmd {
        Conflict::Show { .. } => Ok(json!({"original":original,"copy":copy})),
        Conflict::Diff { .. } => {
            let a = original["content"]
                .as_str()
                .ok_or("INVALID_CORE_RESPONSE")?;
            let b = copy["content"].as_str().ok_or("INVALID_CORE_RESPONSE")?;
            let left: Vec<_> = a.split('\n').collect();
            let right: Vec<_> = b.split('\n').collect();
            let start = left.iter().zip(&right).take_while(|(x, y)| x == y).count();
            let end = left[start..]
                .iter()
                .rev()
                .zip(right[start..].iter().rev())
                .take_while(|(x, y)| x == y)
                .count();
            Ok(
                json!({"original_id":original["id"],"copy_id":copy_id,"line":start+1,
                "removed":left[start..left.len()-end],"added":right[start..right.len()-end]}),
            )
        }
        Conflict::Resolve {
            target,
            original_generation,
            copy_generation,
            editor,
            ..
        } => {
            let target = target.to_string();
            let initial = if original["id"] == target {
                &original
            } else if copy_id == target {
                &copy
            } else {
                return Err("INVALID_TARGET".into());
            };
            let reopen = writing::reopener(s, paths);
            writing::input(
                paths,
                initial["content"].as_str().ok_or("INVALID_CORE_RESPONSE")?,
                *editor,
                cli.keep_stdin_bom,
                |bytes| {
                    let session = reopen()?;
                    let saved=session.call(json!({"action":"resolve_conflict","target_id":target,"copy_id":copy_id,
                    "original_generation":original_generation.to_string(),"copy_generation":copy_generation.to_string(),
                    "content":String::from_utf8(bytes).map_err(|_|"INVALID_UTF8")?}))?;
                    Ok(account::finish(&session, &saved, cli.sync))
                },
            )
        }
        Conflict::List => unreachable!(),
    }
}
