# mxm 0.3.7 双平台实测与问题清单

2026-12-15 · [发行记录](../releases/0.3.7-validation.md) · [标签源码](https://github.com/Koril33/djhx-memo/tree/v0.3.7) · [脱敏调用附录](mxm-0.3.7-calls.md)

从两项登录反馈出发，扩展到未登录、已登录、多账号、离线和恢复场景，覆盖 [29 个命令入口](#命令覆盖)。共记录 **11 项问题**，包括原反馈 2 项和扩展检查 9 项。P1 六项、P2 四项、P3 一项，优先级用于安排开发顺序。**11 项均纳入下一统一发行**，对应编号见[目标规范](../../spec/cli-stability.md)和[开发验收计划](../mxm-stability-plan.md)。本文仅记录历史实测，后续决策和候选验收不能回填为本版能力。

## 测试结论

- **正式包正常登录入口有阻断。** Windows 控制台不能关闭回显。Ubuntu 实机图形会话缺少 `secret-tool`，默认登录在读取账号密码之前退出。无桌面 Linux 的真实隐藏输入登录成功。
- **已登录的核心流程可以运转。** 通过官方服务上的专用 A、B 测试账号，实测两端收发、跨进程凭据、双账号隔离、离线重试、冲突合并、图文、回收站、恢复和设备管理。Windows 借助已支持的 `--secrets-stdin` 建立自动化测试会话，默认交互登录仍判失败。
- **主动吊销当前设备后，下一条笔记可能写入原账号。** 退出登录会回本机空间，主动吊销当前设备却还在账号空间。随后 `new` 写入原账号待发队列。已在重登之前清理该条测试笔记，未把它传到服务器。
- **本轮未观察到跨账号读出、同一回执重试导致的重复笔记，或恢复归档自动重放原待发操作。** 这些结论只覆盖本次环境和场景。

## 问题 01–06

### 01　Windows 关闭回显失败，影响五个交互入口　P1 · 原反馈

**复现**　在带真实控制台输入句柄的 Windows 10 22H2 上，使用正式启动器执行 `login`、`register`，或对加密备份执行 `backup create --encrypt`、`backup verify`、`backup restore`。五项都在读取秘密前以退出码 1 报 `TERMINAL_REQUIRED`。

**定位**　[Windows 控制台读取](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials/windows.rs#L62) 以只读权限打开 `CONIN$`。同一隔离控制台探针中，`GetConsoleMode` 成功，`SetConsoleMode` 关闭回显失败，系统错误 5。读写方式打开后关闭和恢复回显均成功。[备份口令](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/backup.rs#L136) 也复用此入口。

### 02　Linux 桌面缺少密钥环工具时，默认登录和注册均中断　P1 · 原反馈

**复现**　项目 Ubuntu 桌面用户会话中，`DISPLAY`、`WAYLAND_DISPLAY` 和 D-Bus 会话均存在，`secret-tool` 不在可执行路径。已安装的正式包在隔离根运行 `doctor` 返回 `backend=system`、`available=false`、`SECRET_SERVICE_UNAVAILABLE`。分别只设置 X11 或 Wayland 变量均能复现登录、注册失败。本机离线写作不受影响。

**对照**　在独立 D-Bus 会话加载临时解包的 `libsecret-tools` 和已解锁的 GNOME Keyring，系统后端诊断、测试账号登录、新进程同步和退出通过。[后端预检](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials/linux.rs#L19) 将多种失败合并，仅凭这一错误码无法区分缺程序、无会话、密钥环锁定或服务故障。

### 03　Linux 在桌面和 SSH 间切换会换掉凭据来源　P1 · 行为缺口

**复现**　同一数据根、同一设备，在无桌面终端用加密后端登录成功，切到图形环境后直接同步。缺工具时报 `SECRET_SERVICE_UNAVAILABLE`。有可用但没有该设备凭据的密钥环时，返回 `AUTH_REQUIRED`。反向从桌面已登录环境切到无桌面，状态也显示凭据不可用。切回原后端后无需重登即可继续同步。

**定位**　[后端选择逻辑](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials.rs#L30) 在每次进程启动时根据显式选项、FD 和显示环境变量决定后端。`cli/README.md` 说后续同步使用登录时的后端，实际默认选择没有跟随设备绑定。

### 04　Windows PowerShell 5.1 管道可能改变密码与笔记输入　P1 · 兼容性

**复现**　隔离 Windows 控制台中切换代码页，使用相同测试账号、相同口令和同版调试客户端连接真实隔离 Go 服务。密码由 `Read-Host -AsSecureString` 隐藏输入，经 PowerShell 管道传给 `login --secrets-stdin`，显式设置无 BOM 的 UTF-8 输出编码。另由字节探针独立核对管道前缀。

| 终端 | 代码页 936 | 代码页 65001 |
|---|---|---|
| Windows PowerShell 5.1 | 登录成功 | 管道出现 UTF-8 BOM，返回 `AUTH_INVALID_CREDENTIALS` |
| PowerShell 7.7.0 | 登录成功 | 登录成功 |

正式包在 Windows、Linux 上收到“仅 BOM”或“BOM 加空白”时，`new` 均成功创建视觉空白笔记。普通空白输入会被拒绝，`import` 会处理文件头 BOM。另观察到 5.1 默认输出编码可在送达 CLI 前把非 ASCII 字符替换成问号。若字符已经被宿主替换，CLI 无法还原。

**定位**　[秘密行读取](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials.rs#L84) 和 [管道正文读取](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/writing.rs#L88) 均未识别流首 BOM。代码页对照来自调试客户端，正式包另做正文原始字节验证。

### 05　`search --all-spaces` 只查本机，漏掉当前账号　P1 · 功能缺陷

**复现**　在当前账号保存含唯一关键词的原件与冲突副本。普通 `search` 得到两条，带 `--all-spaces` 得到零条。再在本机写一条同关键词笔记，两端的跨空间结果都只有本机这一条。当前账号还在初始化时，普通搜索返回 `initializing_profile_ids`，跨空间搜索漏掉该提示。命令返回 0，脚本容易把漏检当作没有结果。

**定位**　[CLI 搜索](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/main.rs#L450) 将选项映射到 `all_local`，[core 实现](https://github.com/Koril33/djhx-memo/blob/v0.3.7/core/src/lib.rs#L494) 只选择 `kind=local`。

### 06　主动吊销当前设备后，新笔记仍进入原账号待发队列　P1 · 数据归属

**复现**　用 `devices list` 确认本次新建的测试设备，只对自己的测试设备执行 `devices revoke`。Linux 正式包与 Windows 隔离服务调试版都返回成功，当前空间仍为 `account`，凭据不可用，状态为 `auth_required`。Linux 继续执行 `new` 返回 `local=saved`、`sync=pending`，空间 ID 属于原账号。阶段调用 376–386 记录了吊销、写入、清理和重新登录。普通 `logout` 会回本机，随后 `new` 返回 `sync=local`。

**定位**　[设备吊销](https://github.com/Koril33/djhx-memo/blob/v0.3.7/core/src/lib.rs#L767) 与 [退出流程](https://github.com/Koril33/djhx-memo/blob/v0.3.7/core/src/sync.rs#L318) 对选中空间的处理不同。参见 [账号与设备授权](https://github.com/Koril33/djhx-memo/blob/v0.3.7/spec/auth.md#L53)。

## 问题 07–11

### 07　重启后同步结果丢失，未解锁被当成未登录　P2

两端 `sync` 成功后立即启动新进程。`status` 有上次成功时间、待发 0，状态却是 `pending`。断网执行 `append --sync` 已本地保存，返回 `NETWORK_UNAVAILABLE`。下一次 `status` 有待发 1，`error` 已为空。见阶段调用 138–155，嵌套状态来自另外核对的业务输出。[状态重建](https://github.com/Koril33/djhx-memo/blob/v0.3.7/core/src/lib.rs#L940) 没有跨进程保留最近一轮结果。

Linux 加密模式登录后，普通终端中执行 `status` 还会出现 `CREDENTIAL_LOCKED`、`credential_persistent=false` 和 `auth_required`。提供原解锁口令即可同步，已保存的密文仍然有效。

### 08　首次解锁口令在账号登录失败后仍然生效　P2

全新 Linux 数据根连接不可达的回环服务。只输入一次本机解锁口令，随后账号认证报网络失败。账号数仍为 0，`key-check.age` 已存在。下次换口令，在读取账号密码前即报 `CREDENTIAL_DECRYPT_FAILED`。原口令仍能通过预检。[加密凭据预检](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials/encrypted.rs#L121) 有保护旧绑定的作用。首次设置缺少确认，也没有说明口令的生效时间。

### 09　缺少隐藏输入程序时诊断误报健康　P2

Linux 有 TTY，在隔离进程的 PATH 中隐藏 `systemd-ask-password`。`doctor` 仍返回 0、`healthy=true`、`unlock_source=prompt`，实际登录和注册均报 `TERMINAL_REQUIRED`。[诊断逻辑](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/credentials.rs#L45) 只用标准错误是否连接终端判定提示能力。这里缺的是隐藏输入工具，问题 02 缺的是密钥环客户端。

### 10　限流被报告为离线　P2

同一账号两台设备先后初始化，第三台首次 `sync` 返回 `error.code=RATE_LIMITED`、`state=offline`，未看到可供脚本使用的等待秒数。快照到期后原客户端重试成功。见阶段调用 159、186 和下文第三设备对照。[服务端快照配额](https://github.com/Koril33/djhx-memo/blob/v0.3.7/server/bootstrap.go#L216) 和 15 分钟有效期符合契约。[core 的错误映射](https://github.com/Koril33/djhx-memo/blob/v0.3.7/core/src/sync.rs#L535) 把这类可重试错误归入 offline。

### 11　命令不支持 `--sync` 时误报本机空间没有目标　P3

已选中账号时，`status --sync`、`sync --sync` 仍提示“本机空间没有同步目标”。`login --sync` 也使用同一提示。退出码 2 正确。[参数校验](https://github.com/Koril33/djhx-memo/blob/v0.3.7/cli/src/main.rs#L620) 在命令不适用时使用了本机写入的错误文案。见基础检查 54–58、阶段调用 282–287 和 339–347。

## 怎样阅读结果

根据正式包 `mxm --help` 的 **29 个顶层入口**逐项核对。每个入口至少实际调用一次。“序号”对应命令入口，结论中的两位数对应问题编号。表中的“通过”仅适用于列出的场景。预期的拒绝也检查退出码和原数据。“部分”表示存在缺陷、兼容风险或仅在部分环境完成。每条命令未穷举所有选项排列。

[脱敏记录](mxm-0.3.7-calls.md) 有两部分。第一部分是两端各 106 次基础调用的对应结果，包括错误输入、空输入、管道、编辑器、大小上限、回收站和非登录限制。第二部分是分阶段抽取的 400 次调用，包含正式包、隔离服务、重试、复现及清理。表中“记录”数字指第二部分序号。其他原生控制台探针、安装、更新、回环联调和仓库测试单独列出。**调用次数不能换算成通过率。**

## 环境与被测对象

| 项目 | 取值与用途 |
|---|---|
| 发行身份 | `v0.3.7`，提交 `ccabeefcd3cab42877f165e73518ceaf81c62993`。实测工作树的 CLI、core、server 源码与该标签无差异。 |
| Windows | Windows 10 22H2 x64，构建 19045。Windows PowerShell 5.1、PowerShell 7.7.0、独立 Win32 控制台。正式登录会话用 Credential Manager。 |
| Linux | Ubuntu 24.04.3 LTS x86_64，系统用户图形会话、Bash、无桌面伪终端、独立 D-Bus、GNOME Keyring、加密文件、单独 FD、systemd 加密凭据。原桌面缺少 `secret-tool`，对照工具只解包到临时目录。 |
| 官方 HTTPS | 测试账号 A 在 Windows 与 Linux 设备间收发。另一个 Windows 测试数据根先登录 B，再加入 A。账号名、设备 ID、凭据、正文及链接都不写入交付记录。 |
| 隔离 Go 实例 | 同版正式 Linux 服务端，独立数据库和 epoch。用同版 Windows 与 Linux 调试客户端连接回环开发地址。通过邀请码真实注册、认证、写入及核对服务端响应。未给正式包放宽 TLS，未在官方环境主动填充附件配额或发出公开链接。 |
| 正式包安装 | 两份官网安装脚本分别先校验摘要再执行。使用私有 Linux HOME 和 Windows 临时安装目录，未改 Windows 长期 PATH。两边均返回 `mxm 0.3.7`，活动程序指针与正式归档相同。 |
| 升级 | 在隔离的旧正式包内创建笔记，再从 0.3.6 查询、更新、重启至 0.3.7，按原 UUID 逐字节复核，最终查询 `up_to_date`。Ubuntu 直连 GitHub 超时，同一地址 curl 也超时。使用宿主已有代理后成功，未更换签名目录或信任根。 |

## 命令覆盖

### 账号、诊断和同步

| 序号 | 命令 | 本轮实测 | 结论 |
|---|---|---|---|
| 01 | `login` | 双平台真实账号、非默认设备名、重复进程、Ubuntu 隐藏输入、Windows 专用 stdin、隔离实例错误密码、正式包拒绝不安全地址。记录 1–6、18、181、190–191、313、336–344、384。 | 部分 · 01–04、08、09、11 |
| 02 | `register` | 隔离实例实际生成一次性邀请码。Windows 专用 stdin 和 Linux 三次无回显提示均注册成功，重复邀请码被拒。Windows 默认终端与 Linux 缺工具环境仍失败。 | 部分 · 01、02、04、09 |
| 03 | `logout` | 在线退出同时清除本机与吊销远端，切回本机。模拟断网后本机清除成功，远程未吊销，非零退出。定向退出 A 不改变已选 B，随后由仍有权限的设备完成清理。记录 169–179、318–323、374–400。 | 通过 |
| 04 | `status` | 区分本机、账号、位置和待发数。成功后重开仍 pending，断网后最近错误丢失，Linux 密文未解锁时持久性信息容易误解。记录 138–155。 | 部分 · 07、11 |
| 05 | `doctor` | 建库前不建库，诊断同名命令、路径、系统后端、解锁来源、待发和首次同步数。检查账号信息脱敏。缺少隐藏输入工具时误报健康。 | 部分 · 09 |
| 06 | `space list/current/use` | 本机与账号持久切换、A/B 账号同根、只读恢复空间、显式 `--space` 读写及同步后保持原选择。非法空间拒绝。记录 64–92、296–323。 | 通过 |
| 07 | `sync` | 初始化前阻止正常列表、写入和导出。跨端同步、掉线、重试同一 generation、替代代次、未知代次、冲突副本、彻底删除 op_id 与断点恢复。第三设备初始化受限，稍后恢复。 | 部分 · 07、10、11 |
| 08 | `devices list/revoke/forget` | 未吊销记录不能移除。远程吊销后联网需重登，本地仍能编辑。重新授权后补传且恢复设备可见性。主动吊销自己后仍在账号空间。记录 202–205、305–323、376–390。 | 部分 · 06 |
| 09 | `copy --from` | 本机按指定 ID 复制到账号，新 ID 和同步回执正确。再次复制同一来源没有多建。恢复归档选择回传、普通回收站显式复制、epoch 变更和拒绝旧确认另做隔离联调。 | 通过 |

### 写作、搜索和笔记管理

| 序号 | 命令 | 本轮实测 | 结论 |
|---|---|---|---|
| 10 | `new` | UTF-8、中文、emoji、普通空白、非法编码、1 MiB 边界、外部编辑器、本机离线、账号本地提交和等待同步。管道传入 BOM 可创建视觉空白笔记。 | 部分 · 04 |
| 11 | `show` | 默认逐字节输出 Markdown，JSON 读取代次，跨账号或错误空间不返回目标。永久标记的正文为空，恢复空间可读。 | 通过 |
| 12 | `edit` | 替换、清空已有笔记、并发编辑、旧代次拒绝、失败保留编辑稿，另一进程的正文不被覆盖。 | 通过 · 输入编码需随 04 回归 |
| 13 | `append` | 保留调用方分隔符、UTF-8 追加、超限拒绝、断网后重试、吊销后离线追加和重新登录补传。 | 通过 · 输入编码需随 04 回归 |
| 14 | `task toggle` | 从 1 开始的行号、零行与超范围、代码块内任务、旧代次拒绝，Linux 勾选后 Windows 收到变化。 | 通过 |
| 15 | `list` | 新库空列表、当前空间、普通及回收站列表、初始化前拒绝、恢复空间只读列表、同步收尾核对。 | 通过 |
| 16 | `search` | 当前空间、`--include-deleted`、双账号隔离和初始化状态正确。`--all-spaces` 漏查账号和初始化提示。恢复归档按现行 core 搜索边界排除。记录 48、52–61、66–67、81–82、184–185、294–295。 | 部分 · 05 |
| 17 | `delete` | 普通删除保留内容。真实账号批量操作夹入不存在的 UUID，按输入顺序返回成功、失败、成功，总退出 1。另一端可见回收站。 | 通过 |
| 18 | `restore` | 单条与批量回收站恢复、跨端按原 ID 读回、已彻底删除拒绝恢复。 | 通过 |
| 19 | `purge` | 活动条目拒绝，管道输入 yes 不能替代确认，显式确认后按项核对 pending 和最终回执，重复编辑、恢复不能复活。隔离实例另测回执丢失与他端抢先恢复。 | 通过 |
| 20 | `import` | 中文及含空格路径、UTF-8 BOM、CRLF 归一化、账号导入后同步，复核实际正文。 | 通过 |
| 21 | `export` | 单篇、带图、普通全空间、含回收站、仅回收站和纯文字 ZIP。缺图阻止出包，补图后成功，已有目标不被覆盖。 | 通过 |

### 附件、分享、冲突、存储和分发

| 序号 | 命令 | 本轮实测 | 结论 |
|---|---|---|---|
| 22 | `image add/list/usage` | 本机添加、非法 UTF-8 字节边界和旧代次保护、账号上传、异端缺图、下载、摘要及用量。另在隔离服务实测关闭能力和真实配额用尽。 | 通过 |
| 23 | `share list/show/create/rotate/revoke` | 官方账号只查状态、未确认拒绝和 B 账号隔离。隔离服务创建后匿名读取、未发布编辑不可见、轮换使旧链接失效、版本冲突和丢响应后回读、撤销后 404。列表不泄露链接。 | 通过 · 正向公开链路仅隔离实例 |
| 24 | `conflict list/show/diff/resolve` | 同账号两端基于旧版本编辑，服务端保留原件并产生副本，比较内容、手动合并、重开复核双方。旧代次被拒并保留草稿。记录 34–47。 | 通过 |
| 25 | `storage overview/activate` | 空登记只读查询、未知 ID 拒绝，恢复后新旧数据集来回激活，旧确认失效。 | 通过 |
| 26 | `backup create/verify/restore` | 明文及加密、错误口令、损坏和更换归档、摘要固定、目录身份变化、未激活恢复、缺图显式同意、只读账号恢复，无凭据继承。Linux 真实终端加密流程通过，Windows 默认提示失败。 | 部分 · 01、04 |
| 27 | `completions` | PowerShell 5.1 加载补全与中文提示，Bash、Fish、Zsh 实际补出 `backup restore` 和 `update --check`，另核对生成脚本编码。 | 通过 |
| 28 | `update` | 正式包执行 `--check`、已是最新、真实跨版本更新和数据保留。Ubuntu 直连失败时明确返回 `UPDATE_NETWORK`，网络恢复后验证成功。 | 通过 · 有网络条件 |
| 29 | `help` | 顶层、子命令、`--help`、`--version` 和非法选项。用法展示 `mxm`，未展示带摘要的内部程序名。 | 通过 · 参数提示见 11 |

## 三个需要结合上下文判断的结果

1. **附件和完整备份。** 新设备最初缺少本地图片，`backup create` 正确返回 `STORAGE_INCOMPLETE`。显式同意不完整后验证和只读恢复成功。两端请求完整导出时各报 3 个缺失摘要，执行同步后再导出，两份 ZIP 都通过完整性检查，完整加密备份与验证通过。图片插入时经过规范化，最终以正文引用的摘要和两端导出图片核对。直接比较原 PNG 文件产生的差异没有列为缺陷。
2. **恢复目录。** 首次 Linux 账号恢复联调把目标置于 `/dev/shm`，在预检得到 `STORAGE_PATH_UNSAFE`。复测 tmpfs 同样拒绝。改用测试机磁盘上的私有临时目录，同一脚本通过，包括不重放旧队列和 epoch 变化。`core/src/storage_locations.rs` 的支持列表没有 tmpfs，保留这项保护。
3. **第三设备。** 两台设备刚完成首次引导后，第三台首次请求遭遇 `RATE_LIMITED`。已有设备仍能同步。等待快照过期后，第三台不改凭据，原数据根 `sync` 成功，A/B 账号隔离再次通过。服务端同账号快照数有上限，客户端将限流显示为 offline，详见问题 10。

## 可重复的回归入口

- Windows 在对应源码运行 `bash scripts/validate-local.sh cli`，格式、Clippy 和 6 项集成测试通过。Ubuntu 对标签源码离线构建后运行 `cargo test --offline --locked --manifest-path cli/Cargo.toml`，6 项集成测试通过。版本一致性在当时的发行工作树和原工作树分别核对。
- 正式启动器分别运行 `cli/tests/local_workflow.py`、`image_workflow.py`、`installer_workflow.py`、`backup_workflow.py`。补全使用 Windows 的 `completion_workflow.py` 以及 Ubuntu 临时用户路径下的实际 shell。没有修改仓库测试。
- Ubuntu 同版调试构建与正式服务端运行 `account_workflow.py`、`account_workflow.py --systemd`、`media_account_workflow.py --fill-quota`、`backup_account_workflow.py`。命令还需传入对应客户端及服务端二进制路径，详见仓库各脚本。配额、回执丢失、epoch 轮换只在临时服务进行。
- `git diff --check` 和工作树状态核对通过。未运行发布流水线。安装脚本、更新程序及其他测试均只指向独立目录，没有替换用户正在用的 CLI。

## 已核对的发行文件

| 发行文件 | SHA-256 |
|---|---|
| Windows x64 ZIP | `2f463640f3791414229b333402270c655753cb75bee247140bae554c8f480287` |
| Linux x64 tar.gz | `c6413e1f23a8ad3b82f7274f64b7ad7ca781cd4f406f46fece6179dc66e310e3` |
| Linux 服务端 tar.gz | `53444375e9c3840a25a7391f1eab21b79d08371fd68bc93749db97edd74830ad` |
| Linux 服务端程序 | `c21bb0c41917ddc5b834c57852aaab0846dbe5acd8481bf259ef35a618a96ecb` |

## 测试边界与清理

- 本次测试以发行包和对应标签为准。执行测试时未修改产品代码、测试、版本或工作流，也未创建发行。
- 真实 HTTPS 使用既有专用测试账号，只操作本轮创建的设备和笔记。邀请注册、故障注入、配额填充和可访问的匿名分享在隔离 Go 实例完成。未使用个人账号，未公开测试账号里的现有内容。
- 本轮同步到官方服务的五条测试笔记均按产品规则彻底删除。两端核对活动列表、回收站和关键词均无这些条目，A 账号活动条数回到初始 12，待发数为 0。未上传的自吊销后写入也已在重登前清除。新建的测试会话均已退出或吊销，已核对本机凭据状态。永久标记、服务端设备历史、按规则留存的附件和备份不作物理清除承诺。
- 本轮创建的两端临时安装、测试根、测试归档、隔离服务和临时工具已清理。没有向用户安装目录覆盖程序，未改长期 PATH。未重新验收 GUI、Windows 11、Debian 13、完整性能矩阵和所有硬件组合。本轮结果不能当作下一版本通过验收。
