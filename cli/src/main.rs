mod files;
mod storage;
mod writing;

use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use storage::{APP_ID, Session};
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(Parser)]
#[command(version, about = "阳墨随记本地笔记")]
struct Cli {
    /// 以 JSON 输出业务结果
    #[arg(long, global = true)]
    json: bool,
    /// 选择本机空间（local 或空间 UUID）
    #[arg(long, global = true)]
    space: Option<String>,
    /// 在指定绝对目录下使用独立的 CLI 数据
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    /// 要求云端确认（本机空间不适用）
    #[arg(long, global = true)]
    sync: bool,
    #[command(subcommand)]
    command: Cmd,
}
#[derive(Args)]
struct Edit {
    id: Uuid,
    /// 仅在笔记代次匹配时写入
    #[arg(long)]
    expected_generation: Option<u64>,
    /// 即使 stdin 重定向也启动编辑器
    #[arg(long)]
    editor: bool,
}
#[derive(Args)]
struct Batch {
    #[arg(required = true)]
    ids: Vec<Uuid>,
}
#[derive(Subcommand)]
enum Space {
    List,
    Current,
    Use { id: String },
}
#[derive(Subcommand)]
enum Task {
    Toggle {
        id: Uuid,
        #[arg(long,value_parser=clap::value_parser!(u64).range(1..))]
        line: u64,
        #[arg(long)]
        expected_generation: Option<u64>,
    },
}
#[derive(Subcommand)]
enum Cmd {
    /// 显示活动数据集和空间
    Status,
    /// 只读检查本机存储登记
    Doctor,
    /// 查看或选择本机空间
    Space {
        #[command(subcommand)]
        command: Space,
    },
    /// 从 UTF-8 stdin 或编辑器新建笔记
    New {
        #[arg(long)]
        editor: bool,
    },
    /// 输出原始 Markdown
    Show { id: Uuid },
    /// 替换笔记正文
    Edit(Edit),
    /// 原样追加输入的正文
    Append(Edit),
    /// 修改 Markdown 任务勾选状态
    Task {
        #[command(subcommand)]
        command: Task,
    },
    /// 列出笔记或回收站条目
    List {
        #[arg(long)]
        deleted: bool,
    },
    /// 全文搜索本机笔记
    Search {
        term: String,
        #[arg(long)]
        include_deleted: bool,
        #[arg(long)]
        all_spaces: bool,
    },
    /// 将笔记移入回收站
    Delete(Batch),
    /// 从回收站恢复笔记
    Restore(Batch),
    /// 彻底删除指定回收站条目
    Purge {
        #[command(flatten)]
        batch: Batch,
        #[arg(long)]
        yes: bool,
    },
    /// 导入一个 UTF-8 Markdown 文件
    Import { file: PathBuf },
    /// 导出单篇笔记或空间 ZIP
    Export {
        id: Option<Uuid>,
        #[arg(long)]
        output: PathBuf,
        #[arg(long,conflicts_with_all=["id","deleted_only"])]
        include_deleted: bool,
        #[arg(long, conflicts_with = "id")]
        deleted_only: bool,
        #[arg(long)]
        text_only: bool,
    },
}

fn batch(session: &Session, items: &Batch, action: &str, deleted: bool) -> Result<Value> {
    let mut requests = Vec::with_capacity(items.ids.len());
    for id in &items.ids {
        let id = id.to_string();
        // Even missing notes enter the core batch to get its per-item error in input order.
        let generation = match session.note(&id) {
            Ok(note) => note["generation"].clone(),
            Err(e) if e == "NOT_FOUND" => json!("0"),
            Err(e) => return Err(e),
        };
        requests.push(json!({"id":id,"expected_generation":generation}));
    }
    let mut data = session.call(json!({"action":action,"deleted":deleted,"items":requests}))?;
    if let Some(results) = data["results"].as_array_mut() {
        for row in results {
            if let Some(note) = row.as_object_mut().and_then(|r| r.remove("note")) {
                row["generation"] = note["generation"].clone()
            }
        }
    }
    Ok(data)
}
fn execute(cli: &Cli) -> Result<Value> {
    let paths = storage::paths(cli.root.as_deref())?;
    if matches!(cli.command, Cmd::Doctor) {
        let state = Path::new(&paths.state).join("bootstrap");
        let existing = state.try_exists().map_err(|_| "STATE_UNAVAILABLE")?;
        let report = djhx_memo_core::inspect_storage(paths, APP_ID.into(), false);
        return Ok(
            json!({"initialized":existing,"registry_valid":report.registry_valid,
            "previous_registry_available":report.previous_registry_available,"transaction_pending":report.transaction_pending,
            "unavailable_spaces":report.unavailable_spaces,"unregistered_spaces":report.unregistered_spaces,
            "healthy":!existing || (report.registry_valid && !report.transaction_pending && report.unavailable_spaces.is_empty() && report.unregistered_spaces.is_empty())}),
        );
    }
    let s = Session::open(&paths, cli.space.as_deref())?;
    match &cli.command {
        Cmd::Status => Ok(json!({
            "space_id": s.space, "space_kind": "local", "dataset_id": s.dataset,
            "data_location": s.location, "credential_persistent": false, "sync": s.sync,
        })),
        Cmd::Space { command } => {
            let row = json!({"id": s.space, "kind": "local", "selected": true});
            match command {
                Space::List => Ok(json!([row])),
                Space::Current => Ok(row),
                Space::Use { id } => {
                    if id != "local" && id != &s.space {
                        return Err("SPACE_UNAVAILABLE".into());
                    }
                    s.call(json!({"action": "switch"}))?;
                    Ok(row)
                }
            }
        }
        Cmd::New { editor } => writing::write_note(s, &paths, None, None, false, *editor),
        Cmd::Edit(edit) | Cmd::Append(edit) => {
            let expected = edit.expected_generation.map(|n| n.to_string());
            writing::write_note(
                s,
                &paths,
                Some(&edit.id.to_string()),
                expected.as_deref(),
                matches!(cli.command, Cmd::Append(_)),
                edit.editor,
            )
        }
        Cmd::Show { id } => s.note(&id.to_string()),
        Cmd::List { deleted } => {
            let mut notes = s.call(json!({"action":"list", "deleted":deleted}))?;
            for row in notes.as_array_mut().ok_or("INVALID_CORE_RESPONSE")? {
                row.as_object_mut()
                    .ok_or("INVALID_CORE_RESPONSE")?
                    .remove("content");
            }
            Ok(notes)
        }
        Cmd::Search {
            term,
            include_deleted,
            all_spaces,
        } => {
            let kind = if *all_spaces { "all_local" } else { "current" };
            s.call(json!({"action":"search_notes", "query":term,
                "scope":{"kind":kind, "include_deleted":include_deleted}}))
        }
        Cmd::Task {
            command:
                Task::Toggle {
                    id,
                    line,
                    expected_generation,
                },
        } => {
            let id = id.to_string();
            let generation = match expected_generation {
                Some(g) => json!(g.to_string()),
                None => s.note(&id)?["generation"].clone(),
            };
            s.call(json!({"action":"toggle_task", "id":id, "line":line-1,
                "expected_generation":generation}))
        }
        Cmd::Delete(ids) => batch(&s, ids, "batch_set_deleted", true),
        Cmd::Restore(ids) => batch(&s, ids, "batch_set_deleted", false),
        Cmd::Purge { batch: ids, yes } => {
            if !yes {
                if !io::stdin().is_terminal() {
                    return Err("CONFIRMATION_REQUIRED".into());
                }
                eprintln!("彻底删除 {} 条回收站笔记？输入 yes 确认", ids.ids.len());
                let mut answer = String::new();
                io::stdin()
                    .read_line(&mut answer)
                    .map_err(|_| "INPUT_READ_FAILED")?;
                if answer.trim() != "yes" {
                    return Err("CANCELLED".into());
                }
            }
            batch(&s, ids, "batch_purge", false)
        }
        Cmd::Import { file } => files::import(&s, file),
        Cmd::Export {
            id,
            output,
            include_deleted,
            deleted_only,
            text_only,
        } => {
            let id = id.map(|i| i.to_string());
            files::export(
                &s,
                id.as_deref(),
                output,
                *include_deleted,
                *deleted_only,
                *text_only,
            )
        }
        Cmd::Doctor => unreachable!(),
    }
}

fn output(cli: &Cli, data: &Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    if cli.json {
        if matches!(
            cli.command,
            Cmd::New { .. } | Cmd::Edit(_) | Cmd::Append(_) | Cmd::Task { .. } | Cmd::Import { .. }
        ) {
            let receipt = json!({"note_id":data["id"], "generation":data["generation"], "local":"saved", "sync":"local"});
            return writeln!(out, "{receipt}");
        }
        return writeln!(out, "{data}");
    }
    match cli.command {
        Cmd::Search { .. } => {
            for hit in data["hits"].as_array().into_iter().flatten() {
                writeln!(
                    out,
                    "{}\t{}\t{}  ({} 处命中)",
                    hit["note_id"].as_str().unwrap_or_default(),
                    hit["title"].as_str().unwrap_or_default(),
                    hit["profile_id"].as_str().unwrap_or_default(),
                    hit["hit_count"]
                )?;
                writeln!(out, "{}", hit["snippet"].as_str().unwrap_or_default())?;
            }
            if data["truncated"] == true {
                eprintln!("仅显示前 50 条结果");
            }
            if data["initializing_profile_ids"].is_array() {
                eprintln!("部分空间正在初始化");
            }
            Ok(())
        }
        Cmd::Show { .. } => out.write_all(data["content"].as_str().unwrap_or_default().as_bytes()),
        Cmd::New { .. } | Cmd::Edit(_) | Cmd::Append(_) | Cmd::Import { .. } | Cmd::Task { .. } => {
            writeln!(out, "{}", data["id"].as_str().unwrap_or_default())
        }
        Cmd::List { .. } => {
            for n in data.as_array().into_iter().flatten() {
                writeln!(
                    out,
                    "{}\t{}",
                    n["id"].as_str().unwrap_or_default(),
                    n["title"].as_str().unwrap_or_default()
                )?
            }
            Ok(())
        }
        _ => writeln!(out, "{data:#}"),
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    if cli.sync {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "本机空间没有同步目标，请移除 --sync",
            )
            .exit()
    }
    match execute(&cli) {
        Ok(data) => {
            let failed = data["results"]
                .as_array()
                .is_some_and(|items| items.iter().any(|r| r["ok"] == false))
                || data["healthy"] == false;
            if output(&cli, &data).is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::from(u8::from(failed))
        }
        Err(code) => {
            if cli.json
                && writeln!(io::stdout().lock(), "{}", json!({"error":{"code":code}})).is_err()
            {
                return ExitCode::FAILURE;
            }
            eprintln!("mxm: {code}");
            if code == "DATASET_BUSY" {
                eprintln!("数据集正由其他进程使用，请稍后重试。");
            }
            if code == "CONFIRMATION_REQUIRED" {
                eprintln!("在非交互环境中须传 --yes 确认彻底删除。");
            }
            ExitCode::FAILURE
        }
    }
}
