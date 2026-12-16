# mxm 命令行客户端

`mxm` 是阳墨随记的命令行客户端。它使用独立数据集，可在本机空间离线写作，也可通过账号与桌面 GUI 同步。Windows 从系统 Known Folder、Linux 从 XDG 路径定位独立数据。首次运行 `mxm status` 可查看数据位置；`mxm doctor` 可以在创建数据集前运行。完整范围和实施进度见[规范](../spec/cli-client.md)与[验收计划](../docs/cli-development-plan.md)。

## 从源码运行

使用项目[开发环境](../docs/dev-setup.md)中的 Rust 工具链。仓库根目录执行 `cargo build --locked --manifest-path cli/Cargo.toml`。默认生成 `cli/target/debug/mxm`（Windows 为 `mxm.exe`）。下面的命令假设该目录已加入 PATH。检查入口为 `bash scripts/validate-local.sh cli`，跨进程测试使用 Python 3。独立包可从同一份源码构建，安装和更新方法见下文。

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

`mxm login 用户名` 默认连接官方实例。自建实例使用 `--server https://实例域名`，注册使用 `mxm register 用户名`。默认隐藏输入密码、注册邀请码。无人值守登录或注册可用 `--secrets-stdin` 按行读取密码、邀请码。CLI 和 GUI 各自登录同一服务器的同一账号，保留各自的设备身份。

登录或注册后，mxm 自动切到目标账号并在前台完成首次笔记同步。命令成功后可直接 `mxm list` 或 `mxm search 关键词`，图片按需下载。重登已就绪账号不会主动推送修改，日常同步仍用 `mxm sync`。大空间或脚本需要延后初始化时，可用 `mxm login 用户名 --skip-initial-sync`，注册同样支持此选项。

若首次同步中断、失败，或旧版登录过的空间尚未初始化，运行 `mxm status` 查看进度，随后用 `mxm sync` 继续。指定其他账号时使用 `mxm --space 空间编号 sync`。遇限流请先等提示的秒数。查询和搜索本身不会联网。

登录和注册的 `--json` 回执中，`authenticated=true` 表示本次认证已成功。若同时 `ok=false`（退出 1），请检查 `initial_sync` 里的错误和等待时间，避免重复注册。已就绪或主动跳过时 `initial_sync=null`。`profile` 和 `credential_persistent` 描述认证完成时的情况。同步期间令牌失效或服务器曾恢复备份时，先用 `mxm status` 核对当前空间与凭据，再按提示继续。详见[首次同步契约](../spec/cli-client.md#039-首次同步)。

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

管道正文和显式秘密输入默认只去掉流首的一个 UTF-8 BOM。旧密码、备份口令或正文确实以 U+FEFF 开头时加 `--keep-stdin-bom`，例如 `mxm backup verify 归档 --passphrase-stdin --keep-stdin-bom`。Windows PowerShell 5.1 向外部程序写入时须先选择 UTF-8 输出编码。已经被宿主替换为问号的字符无法还原。

`mxm search 关键字 --all-spaces` 在本机及仍有本地登录登记的账号中检索，不联网、不解锁。不能同时指定 `--space`。未完成首次同步的账号会在 `initializing_profile_ids` 列出。主动注销或吊销自己的设备后，默认命中该账号时切回本机。其他设备吊销本机后保留离线空间。

`mxm status --json` 中 `credential_state=saved` 表示已保存登记。`sync.last_attempt` 是同一登录会话最近一轮结果。`rate_limited`、`server_busy` 按 `retry_after_seconds` 等待，断网为 `offline`。写入等待时先看目标 `sync`，再看 `round_state`。`local=saved` 时保留原标识，按 `retry=sync` 重查。仅有 `summary_error` 时先检查本地存储，避免重复提交。详见[行为契约](../spec/cli-stability.md)。

Windows 使用 Credential Manager。Linux 桌面使用 Secret Service，需要已解锁的系统密钥环以及 libsecret 的 `secret-tool`。Ubuntu/Debian 的工具包名为 `libsecret-tools`。首次登录或注册可用 `--credential-store system` 或 `--credential-store encrypted`。桌面密钥环不可用时，交互环境可以确认改用加密文件。自动化须显式选择该后端并提供独立解锁来源。已有登录跟随设备绑定。旧版归属有歧义时，用明确的后端选择核验已有凭据。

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

## 图片与导出

```bash
mxm image add "$id" "插图.png" --sync --json
mxm image list "$id" --json
mxm image usage --json
mxm export "$id" --output "图文笔记.zip"
```

`image add` 默认追加到末尾，支持静态 PNG、JPEG。替换选区时同时传 `--start`、`--end`（UTF-8 字节偏移）和读到的 `--expected-generation`。本机空间省略 `--sync`。账号写入可先本地保存，再执行 `mxm sync` 传图。脚本以退出码和两个字段判断完成：`sync=synced` 表示正文已确认，`image.state=verified` 表示该摘要已在当前云端核验。配额不足时可见 `image.state=pending`、`image.reason=quota_exceeded`，本机保留图片。

完整导出发现缺图时退出 1，JSON 返回 `EXPORT_INCOMPLETE`、`missing` 摘要数组和 `over_budget`。目标文件保持原样。账号空间可以运行 `mxm sync` 下载已登记的缺图，再次导出。若只需文字，使用 `mxm export "$id" --text-only --output "笔记文字.zip"`。有图引用的纯文字 ZIP 保留 Markdown，清单分别注明缺失和主动省略的图片。

## 分享

```bash
mxm share show "$id" --json
mxm share create "$id" --expected-rev "$rev" --expected-version "$version" --expires 7d --yes --url
mxm share list --json
mxm share rotate "$id" --expected-rev "$rev" --expected-version "$version" --expires 1d --yes --url
mxm share revoke "$id" --expected-version "$version" --yes
```

每次操作前用 `share show` 读取最新的 `note_rev` 和 `version`，填入上例的变量。创建、轮换时的 `--yes` 确认持链接者可以读取当前内容和后续同步的修改。有效期可选 `1d`、`7d` 或 `30d`。需要取回现有链接时用 `share show "$id" --url`。若版本过期或写入回执丢失，命令退出 1；`current` 是随后读到的权威状态，重读也失败时会返回 `readback_error`。按当前状态核对意图后再操作。

## 存储、备份与恢复

`mxm storage overview --json` 查看各类存储的占用、活动数据集和其他已登记的数据集。备份覆盖整个活动数据集，包括本机和账号空间。设备凭据单独保存。下面的 Bash 示例使用已有的外部备份目录与恢复父目录；请先将两个路径换成本机目录。示例用 jq 读取 JSON，交互式口令由 mxm 隐藏输入。

```bash
set -e
archive="/mnt/backup/memo.zip.age"
target="/mnt/restored"
mxm backup create --output "$archive" --encrypt
sha=$(mxm backup verify "$archive" --json | jq -er .archive_sha256)
plan=$(mxm backup restore "$archive" --target "$target" --expect-sha256 "$sha" --json)
printf '%s\n' "$plan" | jq '{target_parent, activate, completeness, archive_sha256}'
```

核对目标、激活选项和完整性后，在同一 shell 中执行下一条命令。确认有效期为十分钟。若需要保留当前活动数据集，在预检与执行时都加 `--no-activate`，之后用 `mxm storage activate 数据集UUID --yes` 切换。

```bash
mxm backup restore "$archive" --target "$target" --expect-sha256 "$sha" \
  --confirm "$(printf '%s' "$plan" | jq -er .confirmation)" --json
```

无人值守可为每次调用单独提供 `--passphrase-stdin`，从受保护的输入读取一行备份口令。错误口令返回 `STORAGE_AUTH_FAILED`，附件摘要不符返回 `STORAGE_CORRUPT_ARCHIVE`，换成另一份有效归档会在核对预期摘要时返回 `BACKUP_SNAPSHOT_CHANGED`。预检后目标目录或活动数据集变化须重新预检。缺少引用图片时默认创建失败；接受缺图要在创建时指定 `--allow-incomplete`，恢复预检和执行也需分别带上该选项。

恢复后用 `mxm space list --json` 找到只读账号恢复空间，断网也能用 `mxm --space 恢复空间UUID show 笔记UUID` 阅读。回传前先重新登录同一实例的同一账号并执行 `mxm sync`，再运行 `mxm copy --from 恢复空间UUID 笔记UUID --sync --json`。只复制点名的条目，创建新的账号笔记。复制普通回收站条目需加 `--from-trash`。如果归档与当前服务端 epoch 不一致，应先核对服务实例，再按回执提供的当前 UUID 加上 `--accept-epoch-change UUID`。

## 安装、补全与更新

### 一行安装

使用普通用户在对应终端执行以下命令。Linux x86_64（含无桌面环境）使用 sh：

```sh
curl -fsSL https://memo.djhx.site/install.sh | sh
```

Windows x64 使用 Windows PowerShell：

```powershell
powershell -NoProfile -ExecutionPolicy Bypass -c "irm https://memo.djhx.site/install.ps1 | iex"
```

脚本和安装包首选项目官网。安装包下载或校验失败时，脚本尝试 GitHub 同版本包，仍须满足相同的大小和 SHA-256。若官网脚本不可达，可在上面的命令中改用 GitHub 的 [install.sh](https://github.com/Koril33/djhx-memo/releases/latest/download/install.sh) 或 [install.ps1](https://github.com/Koril33/djhx-memo/releases/latest/download/install.ps1)。可以先下载脚本检查其中固定的版本、下载地址和 SHA-256，再运行。Linux 默认安装到 `~/.local/share/djhx-memo-cli`，通过 `~/.local/bin/mxm` 调用；若当前 shell 尚未包含该目录，可执行 `export PATH="$HOME/.local/bin:$PATH"`。Windows 默认安装到 `%LOCALAPPDATA%\Programs\djhx-memo-cli`，新终端从用户 PATH 发现命令。可设置 `MXM_INSTALL_DIR` 指定新的绝对目录，`MXM_NO_MODIFY_PATH=1` 可跳过创建命令链接或修改用户 PATH。

已有同名命令时，脚本保留其优先级，并打印新安装的完整调用路径。手动解压后也可先在安装目录执行 `./mxm doctor` 或 `.\mxm.exe doctor`。用绝对路径执行 `mxm update` 可更新已安装的独立包。

### 手动安装与补全

Windows x64 使用 ZIP，Linux x64 使用 tar.gz。把完整归档解压到单独的用户可写目录，将该目录加入 PATH。在终端运行 `mxm --version` 核对安装。启动器依赖同目录内的 `mxm-active` 和程序文件，请保留两者。从源码制包可运行以下命令，输出文件名由统一发行版本决定。

```bash
cargo fetch --locked --manifest-path cli/Cargo.toml
cargo build --locked --release --manifest-path cli/Cargo.toml --bins
python scripts/package-mxm.py --bin-dir cli/target/release --output-dir dist
```

用 `mxm completions SHELL` 输出适合当前 shell 的脚本，SHELL 可选 `bash`、`zsh`、`fish` 或 `powershell`。以下命令分别在对应 shell 执行。

| Shell | 加载方式 |
| --- | --- |
| Bash | `source <(mxm completions bash)` |
| Zsh | 将 `mxm completions zsh` 的输出保存为 fpath 中的 `_mxm`，然后运行 `autoload -Uz compinit && compinit` |
| Fish | `mxm completions fish \| source` |
| Windows PowerShell 5.1、PowerShell 7 | 在当前会话执行下方代码，或将其加入 `$PROFILE` |

PowerShell 的补全脚本自带 UTF-8 BOM。用管道加载时，PowerShell 7 可能把 BOM 当作 `using` 前的语句。下面的写法兼容两代宿主，保留中文提示，并恢复原编码。

```powershell
$mxmEncoding = [Console]::OutputEncoding
try {
    [Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)
    $mxmCompletion = mxm completions powershell | Out-String
    if ($LASTEXITCODE -eq 0) {
        Invoke-Expression ($mxmCompletion.TrimStart([char]0xFEFF))
    }
} finally {
    [Console]::OutputEncoding = $mxmEncoding
}
```

`mxm update --check --json` 返回已安装版本、候选版本、平台和渠道。`available` 表示有新版，`up_to_date` 表示已达到目录版本，`unavailable` 表示没有适用目标；查询或验签失败会以非零退出码返回错误。`mxm update` 在成功验签并启动候选程序核对版本后切换，下次调用使用新版。签名失败得到 `UPDATE_SIGNATURE`，目录回放得到 `UPDATE_REPLAY`。中断后可再次运行相同命令。源代码构建的散装程序可查询目录，执行自更新需要从完整独立包启动。账号登录和笔记库初始化均可在更新后进行。

[验收结果与待测平台](../docs/cli-development-plan.md) · [安装与签名设计](../docs/adr/0034-cli-standalone-updates.md)

### 诊断

`mxm doctor --json` 可在建库前运行。`installation.path_command` 是 PATH 中找到的第一个可执行文件，`path_conflicts` 列出其他同名候选，`invocation_path` 给出本程序的入口。shell 自身的别名或函数可用 `type mxm` 或 `Get-Command mxm` 查看。分享诊断前可自行隐去程序路径中的用户名。

`storage_roots` 显示有效根目录的脱敏路径、来源和权限。`credentials` 报告系统密钥环能否查询，或加密文件后端可用的解锁输入（FD、systemd、终端或锁定）。`sync` 汇总当前数据集所有账号空间的本地待发笔记数和仍在首次同步的账号数，无法确定的计数为 `null`。这些检查无需登录或联网。
