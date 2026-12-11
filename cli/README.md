# mxm 命令行客户端

`mxm` 是阳墨随记的命令行客户端。它使用独立数据集，可在本机空间离线写作，也可通过账号与桌面 GUI 同步。Windows 从系统 Known Folder、Linux 从 XDG 路径定位独立数据。首次运行 `mxm status` 可查看数据位置；`mxm doctor` 可以在创建数据集前运行。完整范围和实施进度见[规范](../spec/cli-client.md)与[验收计划](../docs/cli-development-plan.md)。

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


## 账号、空间与同步

`mxm login 用户名` 默认连接官方实例。自建实例使用 `--server https://实例域名`，注册使用 `mxm register 用户名`。默认隐藏输入密码、注册邀请码。无人值守登录或注册可用 `--secrets-stdin` 按行读取密码、邀请码。登录成功后当前空间切到账号；先执行一次 `mxm sync` 完成首次初始化，然后即可离线编辑。CLI 和 GUI 各自登录同一服务器的同一账号，保留各自的设备身份。

```bash
mxm space list --json
mxm sync
id=$(printf '会议纪要\n' | mxm new)
mxm sync --note "$id" --generation 1 --json
printf '补充意见\n' | mxm append "$id" --sync --json
```

账号写入默认在本地提交后返回。`--sync` 等待当前写入的权威结果。脚本应同时读退出码和 JSON。断网时返回 1，保留 `local=saved`、笔记 ID 和代次；下一进程按原 ID 和代次运行 sync。发生冲突时，`sync=conflict` 并返回 `conflict_note_id`。同一代次被后续本地修改合并时得到 `superseded`。彻底删除的单项回执有独立操作身份，重查用 `sync --note UUID --generation G --purge --op-id OP_UUID`。

用 `mxm space use local` 持久切换；`--space UUID` 只绑定本次命令。在账号空间执行 `mxm copy --from local 笔记UUID --sync` 可复制指定笔记。设备管理使用 `devices list/revoke/forget`；`logout --json` 分别报告本机清除和服务器吊销的结果。

## 凭据保存

Windows 使用 Credential Manager。Linux 桌面使用 Secret Service，需要已解锁的系统密钥环以及 libsecret 的 `secret-tool`。Ubuntu/Debian 的工具包名为 `libsecret-tools`。Linux 可用 `--credential-store system` 或 `--credential-store encrypted` 固定后端；同一设备的后续同步使用登录时的后端。

无桌面 Linux 默认在 CLI 私有状态目录内保存加密凭据。交互终端隐藏输入解锁口令；自动化用独立 FD（≥3）或 systemd 凭据，正文管道可以照常使用。以下 Bash 例子让用户输入解锁口令，进程参数中只出现 FD 编号。

```bash
printf '来自脚本的笔记\n' |
  mxm --unlock-fd 3 new --sync --json 3< <(systemd-ask-password --echo=no 'mxm 凭据口令')
```

systemd 服务以登录时的系统用户运行，使用同一数据目录，配置 `LoadCredentialEncrypted=mxm-unlock:/etc/credstore.encrypted/mxm-unlock`。将服务的 `ExecStart` 指向实际安装路径和 `--credential-store encrypted sync --json`。服务管理器负责解封，CLI 每次从本次服务的凭据目录读取。普通配置只需保存凭据名与路径。遗失解锁口令会影响该设备凭据的使用；笔记仍可离线读取。

## 整理冲突

`mxm conflict list` 可从副本定位原笔记。`conflict show COPY --json` 返回双方正文和代次，`conflict diff COPY` 显示差异。整理后明确指定目标 ID，并传入刚才读到的两个代次，例如：

```bash
mxm conflict resolve "$copy" --target "$original" \
  --original-generation "$original_gen" --copy-generation "$copy_gen" \
  --sync --json < merged.md
```

使用 `--editor` 可改为交互整理。提交前任一方变化，命令退出 1，并在 stderr 给出独立编辑稿的位置。成功后原笔记和冲突副本均保留。
