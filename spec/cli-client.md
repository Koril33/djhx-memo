# mxm CLI 首版规范

本文规定命令、数据归属和安装更新行为。CLI 首版纳入 [0.3.3 候选](../docs/releases/0.3.3-validation.md)，随 [0.3.4](../docs/releases/0.3.4-validation.md) 首次公开。阶段与平台实测见[开发与验收计划](../docs/cli-development-plan.md)。

> **自 0.3.8 起。** [11 项行为修订](cli-stability.md)覆盖输入、凭据、搜索、主动吊销、跨进程状态与命令参数。下文保留首版契约，涉及上述差异时以修订为准。旧版限制见 [0.3.7 实测](../docs/verification/mxm-0.3.7.md)。

## 1. 平台、数据与身份

可执行文件为 `mxm`，Windows 为 `mxm.exe`。最低支持 Windows 10 22H2 x64 和 Ubuntu 24.04 LTS x86_64，Linux 包覆盖桌面及无桌面环境。Windows 11 25H2 和 Debian 13 x86_64 纳入实测矩阵。ARM64 暂缓。发行包以项目品牌区分，安装遇到其他软件的同名文件须保留原文件，显示冲突路径和本程序的调用路径。

CLI 身份为 `site.djhx.memo.cli`，默认路径按原生存储规范的 Known Folder/XDG 分类解析，采用 CLI 专属子目录。CLI 直接复用 Rust core，使用独立的默认数据集、位置登记、设备身份和凭据命名空间。本机空间可免登录离线使用。CLI 与 GUI 通过同一实例上的同一账号同步账号笔记；两者各自的本机空间保持独立。打开数据集时核对归属及排他锁，遇占用显式报告，禁止回退到空库或借用 GUI 的活动目录、设备或 token。数据集与空间的切换、锁与恢复按[存储规范](client-storage.md)和[原生存储接口](client-storage-api.md)执行。

## 2. 命令范围

下表为正式交付范围。示例省略 `mxm` 前缀。笔记使用 UUID；跨空间结果同时带空间 UUID。持久切换使用 `space use`，单次调用用 `--space` 绑定目标，不能改变后续命令的默认空间。

| 工作流 | 命令与行为 |
| --- | --- |
| 状态、空间、账号 | `status`、`space list/current/use`、`login/register/logout`。支持官方和自建实例；显示选中空间、数据位置、凭据持久性、首次同步阶段、待发数和最近错误。退出时区分本地凭据清除与远端设备吊销结果。 |
| 写作与任务 | `new`、`show ID`、`edit ID`、`append ID`、`task toggle ID --line N`。支持 UTF-8 管道输入、替换和追加；show 默认只输出 Markdown。行号从 1 开始，CLI 转为 core 所需行号。编辑、追加、勾选都绑定所读代次；脚本可显式传预期代次。使用 VISUAL、EDITOR 或平台默认编辑器时，等待编辑结束后重新核验数据集、空间、UUID 和 generation；冲突或写回失败时保留用户编辑稿并告知恢复路径。 |
| 搜索与回收站 | `list [--deleted]`、`search TERM [--include-deleted]` 支持当前空间及显式跨空间搜索，按 core 返回标题、来源、摘要和命中数；索引或首次同步未就绪时明示。批量 `delete/restore/purge ID...` 按项输出结果。普通删除保留正文；彻底删除仅处理合资格的回收站条目，须确认，待云端确认时显示 pending。[彻底删除契约](permanent-deletion.md) |
| 文件与空间复制 | `import FILE.md`、`export --output PATH`、`copy --from SPACE`。支持单篇 Markdown、带图单篇、整空间与回收站归档。完整导出或复制缺图时列出受阻项，显式请求纯文字才可省略图片。导出中断不把半包交付为成功。 |
| 同步与设备 | `sync` 等待一次同步结果；`devices list/revoke/forget` 查看、吊销、清理设备记录。移除已吊销记录受服务端能力约束。持续运行的监听模式另行评估，首版脚本可定时调用一次性 sync。 |
| 冲突处理 | `conflict list/show/diff` 能从副本追溯原笔记并比较内容；`conflict resolve` 让用户明确指定保存目标和人工整理的正文。提交前重验涉及笔记的身份、内容代次及读写资格；任一变化则保留编辑稿并要求重读。成功返回目标和副本 ID，副本保留，之后可单独删除。冲突仍由[同步协议](sync-protocol.md)裁决。 |
| 图片 | `image add/list/usage` 支持从文件插图、查看笔记引用和缺失状态、查看本机占用及账号配额。格式、尺寸、摘要、引用语法和上传沿用[附件规范](attachments.md)与[接口](attachment-api.md)。本地插入和云端传输分别报告；配额不足、能力关闭、代次变化不得覆盖已有正文。 |
| 分享 | `share list/show/create/rotate/revoke`。创建或轮换绑定所见的已同步 rev、分享版本和有效期，确认当前及后续同步的内容对持链接者可见。收到冲突、版本变化或结果未知时重查权威状态。仅在明确请求链接的业务输出中返回 URL，诊断隐藏访问凭据。禁用实例给出能力反馈。[分享契约](share.md) |
| 数据保全 | `storage overview`、`backup create/verify/restore` 提供占用、完整数据集备份、校验及新数据集恢复，行为见第 4 节。 |
| 工具与分发 | `help`、`--version`、`doctor`、`completions SHELL`、`update [--check]`。doctor 提供脱敏的路径、权限、凭据可用性和同步诊断。PowerShell、Bash、Zsh、Fish 补全与帮助从同一命令定义生成，输出脚本由用户选择安装位置。通过独立安装的启动器查看帮助或参数错误时，用法中的命令名始终是 `mxm`，不能展示带摘要的内部程序名。 |

本地写入的 JSON 回执包含 `note_id`、`generation`、`local: saved` 和 `sync: local`。新建纯空白失败并保留原数据，已有笔记可清空正文。阶段 1 的 `--space` 可使用 local 或本机空间的真实 UUID；其他空间不会自动创建。交互编辑产生的恢复稿仅存于 CLI 私有目录；管道编辑不打开外部编辑器。export 创建新输出文件，遇已有路径返回错误，避免破坏原有归档。doctor 可在首次打开数据集前读取状态。

## 3. 本地提交、同步与脚本结果

本地笔记类写入默认在事务持久提交后返回；账号写入同时遵循 core 的可靠待发语义。普通成功退出只承诺本地提交。适用写命令的 `--sync` 在本地提交后等待目标账号写入的权威结果，检查 SyncInfo.error、初始化状态、目标操作及代次回执；单凭队列启动、SSE 通知或网络请求成功不足以宣布同步成功。本机空间没有远端目标，对本机写命令传 `--sync` 应在写入前报告用法错误。分享、设备管理等远程操作沿用各自的服务端确认语义。[桥接契约](core-bridge.md)

| 写入结果 | 对调用者的承诺 |
| --- | --- |
| 本地提交失败 | 非零退出，指出失败阶段；不启动本次同步。 |
| 本地已保存，未要求同步 | 成功，返回笔记 UUID；账号记录可处于 pending。 |
| 本地已保存，同步断网、超时或需重登 | 非零退出，返回原 UUID、generation、本地成功和同步状态。保留正文与待发记录。重试 sync，以同一操作身份核对；不重新执行 new。 |
| 权威确认或产生冲突副本 | 目标代次按请求确认才报告同步成功。生成副本则返回非零、原 ID、副本 ID 和冲突状态，提示查看差异，保全两份正文。 |

业务数据写 stdout，进度及脱敏诊断写 stderr。支持 `--json`；非 TTY 默认无颜色，不弹交互确认。退出码 0 表示达到请求的完成条件，1 表示业务失败或部分成功，2 表示用法错误。批量操作返回逐项结果。generation、rev、seq 使用十进制字符串。下例表示账号新建笔记已提交到本地，但等待同步时断网，退出码为 1：

```json
{"note_id":"e3065c70-23fc-476d-a170-140a7a3ae779","generation":"1","local":"saved","sync":"offline","retry":"sync"}
```

Windows 使用 Credential Manager，Linux 桌面使用 Secret Service 系统密钥环；无桌面 Linux 必须在没有图形会话或桌面密钥环的条件下支持跨进程认证和无人值守同步。允许宿主通过受保护的独立输入通道按调用提供凭据，正文 stdin 仍能用于管道；无桌面后端将设备凭据独立加密存储，允许隐藏交互输入、继承的专用 FD 或 systemd 加密凭据解锁；密钥与密文分离。密码、邀请码、设备 token、备份口令不得进入命令参数、普通配置、日志或错误输出。交互终端使用隐藏输入。

### 0.3.9 首次同步

- Windows、Linux 的 `login` 和 `register` 在服务端认证成功、本机凭据保存并回读验证后，以返回的账号空间和设备重新核对选中状态。在同一进程及安装锁内，仅对仍符合[首次引导](sync-bootstrap.md)资格的空间执行一次前台同步。优先快照，按协议追赶和原子发布。初始化完成后立即可以离线列出、检索和编辑笔记，不等待附件下载，不上传本机笔记，不启动常驻任务。
- 已就绪的空间重登不主动收发，已有待发由用户另行同步。`login/register --skip-initial-sync` 只完成认证和本地登记，适用于延后初始化或沿用旧脚本的情况。暂停的引导只有用户显式恢复才能继续。进度提示写 stderr，等待遵守既有请求超时及退避，不循环重试或等待下一轮。
- 保留认证成功的原有 JSON 字段，增加 `authenticated=true`（本次认证曾成功）、`ok` 和 `initial_sync`。已就绪或显式跳过时后者为 null，退出 0。其余情况返回本轮同步结果，含 `state`、`ok` 及可得的 `bootstrap`、`error.code`、`retry_after_seconds` 和 `summary_error`。首次发布成功且同步摘要无误才以 `ok=true` 退出 0。认证已完成但引导未完成或结果无法确认时，保留认证回执，以 `ok=false` 退出 1，禁止重复注册。暂时网络故障保留已确认会话和有效进度，遵守 Retry-After；令牌失效、epoch 变化、存储异常分别遵循原有处理。认证或凭据落盘未确认仍按[原约定](cli-stability.md)失败，不发起引导。
- 顶层 `profile`、`credential_persistent` 和 `import_count` 是认证完成时的回执。引导时如遇 401、服务器恢复等情况，后续登录状态和当前空间以 `initial_sync` 及重新读取的 `mxm status` 为准。调用方不得依据认证回执把旧空间当作当前写入目标。
- 主动 `mxm sync` 可在原有的待初始化空间继续，包括从 0.3.8 升级的账号。通过等待期限、凭据及会话检查后，若用户明确执行的是普通空间同步，可恢复已暂停或失败的引导，再执行一次同步；指定目标的回执查询及写入等待不隐式恢复。完成后继续沿用手动增量同步。
- `list`、`search` 和 `status` 保持离线。初始化未完成时，`list` 仍返回 `BOOTSTRAP_NOT_READY`，搜索仍在 `initializing_profile_ids` 标出未就绪空间，不泄漏暂存数据。人读提示分别给出当前空间或指定目标空间的同步命令。

### 阶段 2 命令契约

- login/register 接受账号名、--server 和 --device-name。交互隐藏输入；--secrets-stdin 用专用登录命令的 stdin 逐行读取密码、注册邀请码。Linux 可显式选择 --credential-store encrypted 或 system，有图形会话默认系统密钥环，无桌面默认加密文件。--unlock-fd N（N ≥ 3）或 systemd 的 mxm-unlock 凭据提供解锁口令，正文仍可独占 stdin。凭据保存失败必须非零退出，报告脱敏原因。
- 独立 CLI 进程只在显式 sync、远程账号/设备操作或写入 --sync 时访问服务。sync --note ID --generation G 按空间、UUID、写入代次重查；普通同步表示空间同步结果。回执随 core 已验证的冻结操作在同一事务保存，包含 op_id、权威 rev/seq，冲突时额外返回服务器给出的 conflict_note_id。合并前被取代的代次报告 superseded。永久删除按请求代次和独立 op_id 单独核验；可用 --purge --op-id 查询原操作。本机、空间切换和登录等没有写入目标的命令使用 --sync 是用法错误。
- conflict show/diff COPY 读取原笔记与副本；resolve COPY --target ID --original-generation G --copy-generation G 只写指定的一侧。正文从管道或编辑器读入。core 在同一笔事务校验关联、双方代次和可写状态，保存失败保留人工草稿。copy --from SPACE ID... 与 devices list/revoke/forget 复用原生操作。阶段 2 不扩展服务端协议。

### 阶段 3 命令契约

- `image add ID FILE` 默认在正文末尾插入。可指定 UTF-8 字节范围 `--start/--end` 和 `--expected-generation`；切开字符、越界或代次不符时拒绝写入。账号下 `--sync` 分别报告正文回执和目标图片传输状态。后续 `sync` 继续当前可执行的附件任务。图片引用列表区分本地可读、缺图与云端已观察状态。
- 完整导出受阻时退出 1，返回稳定错误码、独立缺图摘要数组和预算标记，保留既有目标文件。用户显式传 `--text-only` 时返回省略摘要列表。
- `share show ID` 读取当前权威笔记 rev、分享版本；创建和轮换显式传入这两个值、有效期及 `--yes`，在已确认的本地代次上校验。撤销确认当前分享版本。读分享状态不提交本地编辑；发生冲突或回执不明时只重读状态。显式传 `--url` 的单笔业务命令才输出活动链接。

### 阶段 4 命令契约

- `storage overview` 只读列出目录分类、容量和已登记数据集。`storage activate ID --yes` 显式切换已登记数据集。
- `backup create --output FILE` 保存活动数据集的完整归档，遇缺图默认失败；显式传 `--allow-incomplete` 才交付不完整归档。目标必须位于受管理根以外且不能覆盖已有文件。`--encrypt` 启用 age，口令从隐藏提示或 `--passphrase-stdin` 单独读取，与设备凭据分开。
- `backup verify FILE` 与 `backup restore FILE --target DIR` 都独立验证归档；后者默认只预检。报告包括来源、完整性及已验证 ZIP 字节的 SHA-256。独立 verify 的摘要可通过 `--expect-sha256` 固定。预检返回十分钟有效的 confirmation，绑定目标父目录的规范路径与文件系统身份、归档摘要、激活及不完整选项、安装位置和当前登记版本。执行时显式传入预检的 `--confirm CONFIRMATION` 及相同选项；CLI 重新验证并匹配后，使用同一份私有快照创建新数据集。默认激活，`--no-activate` 只登记；不完整归档的执行另需 `--allow-incomplete`。错误口令、损坏或摘要不符均在打开目标数据集前失败。
- 从归档恢复空间执行 `copy --from SPACE ID...` 只复制列出的笔记，需先重新登录并同步目标账号。core 比对实例和用户，在线核验目标 epoch。归档 epoch 缺失或变化时默认拒绝，用户核对后可显式传 `--accept-epoch-change CURRENT_EPOCH`（拒绝回执列出原 epoch 与当前 epoch）接受来源差异。普通回收站需显式 `--from-trash` 才能复制为新笔记；待彻底删除和永久标记不可回传。复制默认保存在本机，`--sync` 等待新操作的回执。

### 阶段 5 命令与安装契约

公开 Release 同时提供 `install.sh` 与 `install.ps1`，从 0.3.7 起，首选 `https://memo.djhx.site/install.sh` 和 `https://memo.djhx.site/install.ps1`，同一脚本还可从 GitHub Release 的 `releases/latest/download/` 获取。脚本由通过发行验签的目录生成，固定版本、平台归档、大小与 SHA-256。安装包优先从官网 `/downloads/releases/v{version}/` 下载，传输或完整性检查失败时重新向 GitHub 同版本取包。每次单独下载，两个来源使用相同的大小与摘要，均失败时不解包或安装。安装入口不改变 `mxm update` 的签名目录、信任根和防回放约束。以普通用户下载到私有临时目录，校验后解包并核对启动器版本，最后提交到独立目录。既有安装用明确路径运行 `mxm update`；安装脚本不得替换已有目录或同名命令。发现 PATH 冲突时保留原命令的优先级，输出双方的调用路径。Linux 使用用户 bin 目录的符号链接，Windows 将新目录追加到用户 PATH。首发公开后这两个在线入口才可使用。

`doctor` 离线检查固定登记、有效存储根的读写权限、凭据后端与账号空间的本地待发总数及首次同步状态。加密凭据只检查解锁输入是否可用。报告不读取解锁口令、不打印账号或笔记内容；程序和 PATH 同名候选保留完整调用路径，存储路径以用户主目录、XDG 或显式根目录代号代替个人前缀，另选位置仅显示类别。机器输出用 `--json`。未建库、无账号、无法读取账号状态和待发为零分别表示。

四种 shell 的补全脚本由 clap 命令树生成。`mxm completions powershell` 在所有平台输出带 UTF-8 BOM 的脚本，供 Windows PowerShell 5.1 识别含中文的补全提示。以原字节保存的脚本应能被 Windows PowerShell 5.1 和 PowerShell 7 直接加载。管道加载示例临时以 UTF-8 解码，只在命令成功时移除脚本起始的 BOM 并加载，随后恢复原控制台编码。Bash、Zsh、Fish 的脚本使用无 BOM 的 UTF-8。

独立包由用户通过 `mxm` 调用。`mxm --help` 和 `mxm update --help` 的用法提示均使用命令名 `mxm`，退出码为 0。`mxm update --not-an-option` 报告用法错误并退出 2。三种输出都不得出现带摘要的内部文件名。该要求不改变 `doctor` 对真实调用路径和同名冲突的诊断。

独立包在同一私有安装目录提供稳定的 mxm 启动器、活动程序文件名指针和按内容摘要命名的程序。启动器格式为 1。更新在同一文件系统内验证并落盘新程序，确认版本后原子替换指针；运行中的 Windows 进程可以继续使用旧文件。中断发生在提交之前时，下一次启动仍使用旧程序。CLI 独立签名目录以 `mxm-current.json` 随 Release 交付，采用已有公钥、CLI 应用身份、独立序号和两个 x64 目标，归档另验制品签名。只在当前运行程序与活动指针匹配时更新。

## 4. 备份、恢复及更新边界

- 笔记导出用于阅读和交换。完整备份按[存储格式与预算](client-storage-s0.md)生成一致归档，支持既有加密格式，明确附件完整性；凭据、设备绑定和更新安全状态不随数据归档。缺图时只有显式接受不完整备份才能产出，并在校验报告中标明。
- verify 验证归档、附件摘要及完整性。restore 必须预检并展示范围、目标及是否激活；确认只消费同一已验证快照。独立调用 restore 时重新验证或按原生接口使用有效能力。恢复创建新数据集和新空间身份，原数据集保持可用。旧账号内容作为只读恢复空间，可离线浏览和导出；重新登录并核对账号与 epoch 后，用户选定的内容以新笔记 ID 复制。禁止重放备份中的旧 outbox、设备凭据或彻底删除请求。[恢复契约](client-storage.md)
- 首发 Windows x64 ZIP、Linux x64 tar.gz 与独立安装自更新。WinGet 与 APT 暂缓。update --check 仅查询并显示当前版本、候选版本和渠道；已是最新、无适用制品及查询失败须可区分。独立安装的 update 校验安装归属、签名目录、防回放序号、平台、架构、制品尺寸与摘要，校验成功才替换程序。更新失败后旧程序应能启动，Windows 要处理运行中文件的替换；包管理器安装输出对应渠道的升级方式。更新无需登录或打开数据集，不能改写其他同名程序。CLI 平台资产和版本副本遵循统一发行登记。[更新契约](automatic-updates.md) · [版本管理](release-versioning.md)
