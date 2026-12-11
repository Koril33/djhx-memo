# mxm 本地笔记

`mxm` 是阳墨随记的命令行客户端。阶段 1 使用自己的本机空间，可离线写作和导出。Windows 从系统 Known Folder、Linux 从 XDG 路径定位独立数据。首次运行 `mxm status` 可查看数据位置；`mxm doctor` 可以在创建数据集前运行。完整范围和实施进度见[规范](../spec/cli-client.md)与[验收计划](../docs/cli-development-plan.md)。

## 从源码运行

使用项目[开发环境](../docs/dev-setup.md)中的 Rust 工具链。仓库根目录执行 `cargo build --locked --manifest-path cli/Cargo.toml`。默认生成 `cli/target/debug/mxm`（Windows 为 `mxm.exe`）。下面的命令假设该目录已加入 PATH。检查入口为 `bash scripts/validate-local.sh cli`，跨进程测试使用 Python 3。首发安装包和自更新安排在阶段 5。

## 写作与脚本

Bash 示例创建笔记、查找中文标题、勾选任务，并只导出这一篇。创建成功时 stdout 给出 UUID，`show` 原样输出规范化后的 UTF-8 Markdown。

```bash
id=$(printf '# 会议\n- [ ] 确认时间\n' | mxm new)
mxm search 会议
mxm task toggle "$id" --line 2
mxm show "$id"
mxm export "$id" --output "会议记录.md"
```

PowerShell 使用显式 UTF-8 管道编码。修改前可先核对脚本读到的代次。

```powershell
$OutputEncoding = [System.Text.UTF8Encoding]::new($false)
$note = '项目备忘' | mxm new --json | ConvertFrom-Json
'第二行' | mxm append $note.note_id --expected-generation $note.generation
mxm list --json
```

- `new`、`edit ID` 和 `append ID` 从管道读取到 EOF。追加保留调用者提供的分隔符。新建纯空白会失败，已有笔记可以编辑为空。
- 在终端运行这些命令会打开 VISUAL、EDITOR 或系统默认编辑器。可以用 `--editor` 显式选择编辑器。编辑器必须等到用户保存退出；例如用 VS Code 时配置 `code --wait`。写回发生冲突时，stderr 会给出私有编辑稿路径。
- `list --deleted` 查看回收站，`search TERM --include-deleted` 搜索含回收站的条目。`delete ID...`、`restore ID...`、`purge ID... --yes` 按项返回结果。彻底删除不可撤销。
- `import FILE.md` 导入单篇，`export --output notes.zip` 导出当前空间，`--deleted-only` 单独导出回收站。已有目标文件会受到保护。
- `--space local` 或空间 UUID 仅作用于本次命令。`--root 绝对路径` 在该目录下另建 `site.djhx.memo.cli` 命名空间，适合测试或隔离脚本。
- 使用 `--json` 解析业务结果，退出码 0 表示达到完成条件，1 表示失败或部分成功，2 表示参数错误。本机空间使用 `--sync` 会在写入前返回 2。`mxm help` 和 `mxm help 子命令` 列出当前可用命令与参数。
