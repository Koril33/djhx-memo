mod account;
mod backup;
mod conflict;
mod credentials;
mod doctor;
mod files;
mod image;
mod input;
mod install_layout;
mod share;
mod storage;
mod update;
mod writing;

use clap::{Args, CommandFactory, Parser, Subcommand, error::ErrorKind};
use serde_json::{Value, json};
use std::{
    io::{self, IsTerminal, Write},
    path::{Path, PathBuf},
    process::ExitCode,
};
use storage::Session;
use uuid::Uuid;

type Result<T> = std::result::Result<T, String>;

#[derive(Parser)]
// The standalone launcher starts a digest-named engine. Usage examples must
// remain valid on PATH after the engine is replaced.
#[command(bin_name = "mxm", version, about = "阳墨随记本地笔记")]
struct Cli {
    /// 以 JSON 输出业务结果
    #[arg(long, global = true)]
    json: bool,
    #[arg(long, global = true, value_enum)]
    credential_store: Option<credentials::Store>,
    /// 无桌面 Linux 的凭据解锁 FD（至少为 3）
    #[arg(long, global=true,value_parser=clap::value_parser!(u32).range(3..))]
    unlock_fd: Option<u32>,
    /// 选择本机空间（local）或具体空间 UUID
    #[arg(long, global = true)]
    space: Option<String>,
    /// 在指定绝对目录下使用独立的 CLI 数据
    #[arg(long, global = true)]
    root: Option<PathBuf>,
    /// 要求云端确认（本机空间不适用）
    #[arg(long, global = true)]
    sync: bool,
    /// 保留 stdin 流首 UTF-8 BOM，适用 --secrets-stdin、--passphrase-stdin 和管道正文 new/edit/append/conflict resolve
    #[arg(long, global = true)]
    keep_stdin_bom: bool,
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
#[derive(clap::ValueEnum, Clone, Copy)]
enum CompletionShell {
    Bash,
    Zsh,
    Fish,
    Powershell,
}

#[derive(Subcommand)]
enum Cmd {
    /// 为指定 shell 输出命令补全脚本
    Completions {
        #[arg(value_enum)]
        shell: CompletionShell,
    },
    /// 检查并安装已签名的独立 CLI 更新
    Update {
        #[arg(long)]
        check: bool,
    },
    /// 登录并保存本设备凭据，自动完成首次同步
    Login(account::Login),
    /// 使用邀请码注册账号并完成首次同步
    Register(account::Login),
    /// 清除本机凭据并尝试吊销本设备
    Logout,
    /// 完成一次同步，或核对指定写入的权威结果
    Sync {
        #[arg(long, requires = "generation")]
        note: Option<Uuid>,
        #[arg(long, requires = "note")]
        generation: Option<u64>,
        #[arg(long, requires = "note")]
        purge: bool,
        #[arg(long, requires = "purge")]
        op_id: Option<Uuid>,
    },
    /// 查看或选择已登记的数据集
    Storage {
        #[command(subcommand)]
        command: backup::Storage,
    },
    /// 创建、验证和恢复数据集备份
    Backup {
        #[command(subcommand)]
        command: backup::Backup,
    },
    /// 查看设备或管理已吊销的设备
    Devices {
        #[command(subcommand)]
        command: account::Device,
    },
    /// 插入图片、查看笔记引用及图片用量
    Image {
        #[command(subcommand)]
        command: image::Image,
    },
    /// 管理在线分享链接
    Share {
        #[command(subcommand)]
        command: share::Share,
    },
    /// 查看、比较及整理冲突副本
    Conflict {
        #[command(subcommand)]
        command: conflict::Conflict,
    },
    /// 将指定来源的笔记复制到当前账号空间
    Copy {
        #[arg(long)]
        from: String,
        #[arg(required = true)]
        ids: Vec<Uuid>,
        #[arg(long)]
        text_only: bool,
        /// 从归档恢复空间选择普通回收站笔记，复制为新的活动笔记
        #[arg(long)]
        from_trash: bool,
        /// 已核对恢复空间的来源，接受原 epoch 变化或未知
        #[arg(long)]
        accept_epoch_change: Option<Uuid>,
    },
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

fn batch(
    session: &Session,
    items: &Batch,
    action: &str,
    deleted: bool,
    wait: bool,
) -> Result<Value> {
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
    let committed = data["results"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|row| row["ok"] == true));
    let round = (wait && committed).then(|| account::sync(session));
    if let Some(results) = data["results"].as_array_mut() {
        for row in results {
            if let Some(note) = row.as_object_mut().and_then(|r| r.remove("note")) {
                row["generation"] = note["generation"].clone()
            }
            if row["ok"] == true && session.account() {
                if let Some(r) = &round {
                    let mut receipt = account::receipt(
                        session,
                        &row["id"],
                        &row["generation"],
                        action == "batch_purge",
                        None,
                        r,
                    );
                    receipt["local"] = json!("saved");
                    row["ok"] = receipt["ok"].clone();
                    row["receipt"] = receipt;
                } else {
                    row["local"] = json!("saved");
                    row["sync"] = json!("pending");
                    if action=="batch_purge" && let Ok(identity)=session.call(json!({"action":"write_receipt","id":row["id"],"generation":row["generation"],"purge":true})){
                        row["op_id"]=identity["op_id"].clone();row["sync"]=identity["sync"].clone();
                    }
                }
            }
        }
    }
    if data["results"]
        .as_array()
        .is_some_and(|rows| rows.iter().any(|row| row["ok"] == false))
    {
        data["ok"] = json!(false);
    }
    Ok(data)
}
fn allow_debug_http() -> bool {
    cfg!(debug_assertions)
        && std::env::var_os("MXM_DEBUG_HTTP").as_deref() == Some(std::ffi::OsStr::new("1"))
}

fn execute(cli: &Cli) -> Result<Value> {
    if let Err(error) = credentials::protect_fd(cli.credential_store, cli.unlock_fd) {
        if matches!(cli.command, Cmd::Doctor) && error == "INVALID_UNLOCK_FD" {
            return Ok(
                json!({"healthy":false,"credentials":{"backend":"encrypted","available":false,
                "unlock_source":"fd","error":error,"reason":"invalid_unlock_fd"}}),
            );
        }
        return Err(error);
    }
    let paths = storage::paths(cli.root.as_deref())?;
    match &cli.command {
        Cmd::Update { check } => return update::run(&paths, *check),
        Cmd::Backup { command } => return backup::execute(&paths, command, cli),
        Cmd::Storage { command } => return backup::storage(&paths, command, cli),
        _ => (),
    }
    if matches!(cli.command, Cmd::Doctor) {
        return doctor::report(cli, paths);
    }
    let auth = matches!(cli.command, Cmd::Register(_) | Cmd::Login(_));
    let remote = auth
        || matches!(&cli.command, Cmd::Copy { from, .. } if from != "local")
        || cli.sync
        || matches!(
            cli.command,
            Cmd::Logout
                | Cmd::Sync { .. }
                | Cmd::Devices { .. }
                | Cmd::Share { .. }
                | Cmd::Image {
                    command: image::Image::Usage
                }
        );
    if cli.sync
        && (cli.space.as_deref() == Some("local")
            || (cli.space.is_none()
                && [&paths.data, &paths.state, &paths.config]
                    .iter()
                    .all(|root| match std::fs::read_dir(root) {
                        Ok(mut entries) => entries.next().is_none(),
                        Err(error) => error.kind() == io::ErrorKind::NotFound,
                    })))
    {
        return Err("USAGE_LOCAL_SYNC".into());
    }
    let access = credentials::Credentials::open(
        Path::new(&paths.state),
        cli.credential_store,
        cli.unlock_fd,
        remote,
    )?;
    let allow_http = allow_debug_http();
    let s = Session::open(&paths, cli.space.as_deref(), access, allow_http)?;
    if cli.sync && !s.account() {
        return Err(if s.info["profile"]["kind"] == "local" {
            "USAGE_LOCAL_SYNC"
        } else {
            "RECOVERY_REQUIRED"
        }
        .into());
    }
    if !s.account()
        && matches!(
            cli.command,
            Cmd::Sync { .. }
                | Cmd::Share { .. }
                | Cmd::Logout
                | Cmd::Devices { .. }
                | Cmd::Conflict { .. }
                | Cmd::Copy { .. }
        )
    {
        return Err("ACCOUNT_SPACE_REQUIRED".into());
    }
    if remote && !auth {
        s.validate_remote()?;
        match &cli.command {
            Cmd::Logout => {
                let _ = s.load_remote();
            }
            Cmd::Devices {
                command: account::Device::Revoke { id },
            } if s.info["profile"]["device_id"] == id.to_string() => {
                let _ = s.load_remote();
            }
            Cmd::Share { .. } | Cmd::Devices { .. } => s.ensure_remote()?,
            Cmd::Image {
                command: image::Image::Usage,
            } if s.account() => {
                if let Err(code) = s.ensure_remote() {
                    let mut report = s.call(json!({"action":"local_image_usage"}))?;
                    report["ok"] = json!(false);
                    report["error"] = json!({"code":code});
                    return Ok(report);
                }
            }
            Cmd::Copy { from, .. } if s.app.cli_copy_requires_token(from) => s.ensure_remote()?,
            _ => (),
        }
    }
    match &cli.command {
        Cmd::Login(args) | Cmd::Register(args) => account::authenticate(
            &s,
            args,
            matches!(cli.command, Cmd::Register(_)),
            cli.keep_stdin_bom,
        ),
        Cmd::Sync {
            note,
            generation,
            purge,
            op_id,
        } => {
            if let (Some(note), Some(g)) = (note, generation) {
                Ok(account::receipt(
                    &s,
                    &json!(note.to_string()),
                    &json!(g.to_string()),
                    *purge,
                    op_id.as_ref(),
                    &account::sync(&s),
                ))
            } else {
                Ok(image::finish_round(&s, account::sync_space(&s)))
            }
        }
        Cmd::Image { command } => image::execute(&s, command, cli.sync),
        Cmd::Share { command } => share::execute(&s, command),
        Cmd::Logout => s.device_action(json!({"action":"logout"})),
        Cmd::Devices { command } => s.device_action(match command {
            account::Device::List => json!({"action":"devices"}),
            account::Device::Revoke { id } => json!({"action":"revoke_device","id":id.to_string()}),
            account::Device::Forget { id } => json!({"action":"forget_device","id":id.to_string()}),
        }),
        Cmd::Conflict { command } => conflict::execute(s, &paths, command, cli),
        Cmd::Copy {
            from,
            ids,
            text_only,
            from_trash,
            accept_epoch_change,
        } => {
            let ids: Vec<_> = ids.iter().map(ToString::to_string).collect();
            let mut data=s.call(json!({"action":"import","source_profile_id":from,"ids":ids,"from_trash":from_trash,"accept_epoch_change":accept_epoch_change,"attachments":if *text_only{"text"}else{"complete"}}))?;
            if data["ok"] == false {
                return Ok(data);
            }
            let round = (cli.sync
                && data["created"]
                    .as_array()
                    .is_some_and(|rows| !rows.is_empty()))
            .then(|| account::sync(&s));
            let mut results = Vec::new();
            for saved in data["created"].as_array().ok_or("INVALID_CORE_RESPONSE")? {
                results.push(if let Some(r) = &round {
                    account::receipt(&s, &saved["id"], &saved["generation"], false, None, r)
                } else {
                    account::finish(&s, saved, false)
                });
            }
            data["results"] = json!(results);
            data["ok"] = json!(
                data["blocked"].as_array().is_some_and(Vec::is_empty)
                    && results.iter().all(|row| row["ok"] != false)
            );
            Ok(data)
        }
        Cmd::Status => {
            let (state, error) = s.credential_status();
            Ok(json!({
                "space_id": s.space, "space_kind": s.info["profile"]["kind"], "dataset_id": s.dataset,
                "data_location": s.location, "credential_persistent": s.info["credential_persistent"],
                "credential_state": state,
                "credential_error":error,"sync": s.info["sync"],
            }))
        }
        Cmd::Space { command } => match command {
            Space::List => Ok(s.info["profiles"].clone()),
            Space::Current => Ok(s.info["profile"].clone()),
            Space::Use { id } => s.switch(id),
        },
        Cmd::New { editor } => writing::write_note(s, &paths, None, None, false, *editor, cli),
        Cmd::Edit(edit) | Cmd::Append(edit) => {
            let expected = edit.expected_generation.map(|n| n.to_string());
            writing::write_note(
                s,
                &paths,
                Some(&edit.id.to_string()),
                expected.as_deref(),
                matches!(cli.command, Cmd::Append(_)),
                edit.editor,
                cli,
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
            let kind = if *all_spaces {
                "cli_logged_in"
            } else {
                "current"
            };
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
            let saved = s.call(json!({"action":"toggle_task", "id":id, "line":line-1,
                "expected_generation":generation}))?;
            Ok(account::finish(&s, &saved, cli.sync))
        }
        Cmd::Delete(ids) => batch(&s, ids, "batch_set_deleted", true, cli.sync),
        Cmd::Restore(ids) => batch(&s, ids, "batch_set_deleted", false, cli.sync),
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
            batch(&s, ids, "batch_purge", false, cli.sync)
        }
        Cmd::Import { file } => Ok(account::finish(&s, &files::import(&s, file)?, cli.sync)),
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
        Cmd::Completions { .. }
        | Cmd::Update { .. }
        | Cmd::Doctor
        | Cmd::Backup { .. }
        | Cmd::Storage { .. } => unreachable!(),
    }
}

fn output(cli: &Cli, data: &Value) -> io::Result<()> {
    let mut out = io::stdout().lock();
    if cli.json {
        return writeln!(out, "{data}");
    }
    if data["ok"] == false || (cli.sync && !data["note_id"].is_null()) {
        return writeln!(out, "{data:#}");
    }
    match cli.command {
        Cmd::Status if data["sync"]["state"] == "synced" => {
            writeln!(out, "上次同步成功")?;
            writeln!(out, "{data:#}")
        }
        Cmd::Doctor => {
            let installation = &data["installation"];
            for path in installation["path_conflicts"]
                .as_array()
                .into_iter()
                .flatten()
            {
                writeln!(
                    out,
                    "发现同名命令 {}。可使用 {} 调用本程序。",
                    path.as_str().unwrap_or_default(),
                    installation["invocation_path"].as_str().unwrap_or_default()
                )?;
            }
            writeln!(out, "{data:#}")
        }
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
            if data["initializing_profile_ids"]
                .as_array()
                .is_some_and(|ids| !ids.is_empty())
            {
                if matches!(
                    cli.command,
                    Cmd::Search {
                        all_spaces: true,
                        ..
                    }
                ) {
                    eprintln!(
                        "部分空间尚未初始化，请用 mxm space list 查看空间，再运行 mxm --space <空间编号> sync。"
                    );
                } else {
                    initial_sync_hint(cli.space.as_deref());
                }
            }
            Ok(())
        }
        Cmd::Show { .. } => out.write_all(data["content"].as_str().unwrap_or_default().as_bytes()),
        Cmd::New { .. } | Cmd::Edit(_) | Cmd::Append(_) | Cmd::Import { .. } | Cmd::Task { .. } => {
            writeln!(out, "{}", data["note_id"].as_str().unwrap_or_default())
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

fn initial_sync_hint(space: Option<&str>) {
    if let Some(id) = space {
        eprintln!("此空间尚未初始化，请运行 mxm --space {id} sync。");
    } else {
        eprintln!("此空间尚未初始化，请运行 mxm sync。");
    }
}

fn main() -> ExitCode {
    let cli = Cli::parse();

    if cli.sync
        && !matches!(
            cli.command,
            Cmd::New { .. }
                | Cmd::Image {
                    command: image::Image::Add { .. }
                }
                | Cmd::Edit(_)
                | Cmd::Append(_)
                | Cmd::Task { .. }
                | Cmd::Import { .. }
                | Cmd::Copy { .. }
                | Cmd::Delete(_)
                | Cmd::Restore(_)
                | Cmd::Purge { .. }
                | Cmd::Conflict {
                    command: conflict::Conflict::Resolve { .. }
                }
        )
    {
        Cli::command()
            .error(ErrorKind::ArgumentConflict, "该命令不接受 --sync")
            .exit()
    }
    if cli.space.is_some()
        && matches!(
            cli.command,
            Cmd::Register(_)
                | Cmd::Search {
                    all_spaces: true,
                    ..
                }
                | Cmd::Backup { .. }
                | Cmd::Storage { .. }
                | Cmd::Login(_)
                | Cmd::Space {
                    command: Space::Use { .. }
                }
        )
    {
        Cli::command()
            .error(ErrorKind::ArgumentConflict, "该命令不能与 --space 合用")
            .exit()
    }
    if cli.keep_stdin_bom
        && !match &cli.command {
            Cmd::Register(args) | Cmd::Login(args) => args.secrets_stdin,
            Cmd::Backup { command } => command.accepts_stdin(),
            Cmd::New { editor }
            | Cmd::Edit(Edit { editor, .. })
            | Cmd::Append(Edit { editor, .. })
            | Cmd::Conflict {
                command: conflict::Conflict::Resolve { editor, .. },
            } => !editor && !io::stdin().is_terminal(),
            _ => false,
        }
    {
        Cli::command()
            .error(
                ErrorKind::ArgumentConflict,
                "--keep-stdin-bom 需要指定 stdin 输入",
            )
            .exit()
    }
    if let Cmd::Completions { shell } = cli.command {
        use clap_complete::Shell;
        let generator = match shell {
            CompletionShell::Bash => Shell::Bash,
            CompletionShell::Zsh => Shell::Zsh,
            CompletionShell::Fish => Shell::Fish,
            CompletionShell::Powershell => Shell::PowerShell,
        };
        let mut out = io::stdout().lock();
        // Windows PowerShell 5.1 falls back to the system code page for BOM-less scripts.
        if generator == Shell::PowerShell && out.write_all(b"\xEF\xBB\xBF").is_err() {
            return ExitCode::FAILURE;
        }
        clap_complete::generate(generator, &mut Cli::command(), "mxm", &mut out);
        return ExitCode::SUCCESS;
    }
    match execute(&cli) {
        Ok(data) => {
            let failed = data["results"]
                .as_array()
                .is_some_and(|items| items.iter().any(|r| r["ok"] == false))
                || data["healthy"] == false
                || data["ok"] == false;
            if output(&cli, &data).is_err() {
                return ExitCode::FAILURE;
            }
            ExitCode::from(u8::from(failed))
        }
        Err(code) => {
            if matches!(
                code.as_str(),
                "CREDENTIAL_STORE_CONFLICT" | "UNLOCK_FD_REQUIRES_ENCRYPTED_STORE"
            ) {
                Cli::command()
                    .error(ErrorKind::ArgumentConflict, code)
                    .exit()
            }
            if code == "USAGE_LOCAL_SYNC" {
                Cli::command()
                    .error(ErrorKind::ArgumentConflict, "本机空间没有同步目标")
                    .exit()
            }
            if cli.json
                && writeln!(io::stdout().lock(), "{}", json!({"error":{"code":code}})).is_err()
            {
                return ExitCode::FAILURE;
            }
            eprintln!("mxm: {code}");
            if code == "BOOTSTRAP_NOT_READY" {
                initial_sync_hint(cli.space.as_deref());
            }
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
