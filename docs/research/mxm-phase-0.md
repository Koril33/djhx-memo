# mxm 阶段 0：接口、平台与分发决策

2026-12-11。审计基线为提交 `29d1f9d` 的 0.3.0 源码。以下是[首版契约](../../spec/cli-client.md)的实施建议与隔离实验；此处描述调研时的源码。阶段 0 已结束，维护者的最终决定见[开发计划](../cli-development-plan.md)。建议批准 Windows 10 22H2 x64 技术兼容底线、Ubuntu 24.04 LTS x64 构建及支持底线、无桌面加密凭据适配、独立二进制发行。下文的候选身份、字段和渠道须在维护者决定后才能作为实现契约。

## 一、逐命令接口清单

“复用”表示在当前源码中找到可调用入口；“组合”表示命令层还要做输入输出、确认或调用编排；“缺口”表示现有公开接口不足以给出规范承诺。下表以当前活动空间为前提；所有涉及单次 `--space` 的操作还受第一行限制。A1–A11 对应[验收矩阵](../cli-development-plan.md)。

| 命令 | 当前入口与可复用语义 | 所需工作与验收 |
| --- | --- | --- |
| 启动、space list/current/use、--space | MemoApp::open_native 接收 StoragePaths、应用 ID、CredentialStore；state 返回 profiles/profile，switch 持久写入选择及代次。profile(request) 遇非选中 UUID 返回 PROFILE_CHANGED，fixed_profile 只有内部调用。 | **core 缺口**：增加一次调用显式绑定空间的入口，保留读写资格、首次同步屏障和身份复核；不能先 switch 再切回，进程被杀会留下错误默认值。CLI 提供独立四根路径，锁占用须能与坏库/权限失败区分。构造器当前会归并为 CoreError::Storage。A1、A3。 |
| status、doctor | state 提供待发量、上次同步、错误、空间与持久凭据状态；inspect_storage、native_storage_overview、storage_manifest 可用于脱敏诊断。 | 组合 CLI 版本、安装来源、路径、锁及凭据适配诊断。doctor 在无库时先做只读探测，不因诊断初始化新库。A1、A10。 |
| new、show、list | create(content,request_id) 支持同请求幂等；get、list(deleted) 返回 NoteView，含正文、generation、冲突和本地/同步状态。 | 复用。CLI 输出 UUID 或原始正文；列表默认只投影摘要。大库开销须测，当前 list 会构造完整 NoteView。A2。 |
| edit、append、task toggle | get + save(expected_generation)，toggle_task 使用代次及零基源码行；旧代次写入会拒绝，某些 save 可按冲突映射重定向。 | 组合。编辑期间释放数据集，回来重新检查数据集/空间/笔记身份和代次；追加须在同一读取代次上提交；返回实际目标 ID。显示行号减一后调用。A1、A2。 |
| search、delete、restore、purge | search_notes 已支持多个作用域、片段及命中；batch_set_deleted、batch_purge 支持按代次逐项回执，单条也有 purge。 | 复用。由 CLI 显示搜索范围和索引状态、处理过滤与逐项错误，彻底删除区分 pending 和已确认。A2、A4。 |
| import、copy | import_markdown(filename,bytes_base64,request_id) 校验单文件；import 按来源空间及选定 ID 复制到活动账号，支持完整/纯文字和受阻项。 | 组合文件限额、显式来源、目标确认和缺图输出。独立本机空间不打开 GUI 库。A2、A6、A9。 |
| export | prepare_local_note_export / prepare_note_set_export + read_chunk / discard 提供单篇、空间、回收站的归档和缺图报告；旧 export 返回整包 base64。 | 使用分块作业写临时文件，成功后交付；明确当前快照、缺图与纯文字选择。A2、A6。 |
| login、register、logout | 同名 action；服务端返回的设备 token 由核心交 CredentialStore，logout 区分本机清除和 remote_revoked。 | 组合隐藏输入、服务地址和凭据接入。无桌面持久化见第三节；callback 的 bool/Option 不足以直接区分未配置、解密失败、服务不可用，适配层须保留脱敏原因。A3。 |
| sync、所有账号写入的 --sync | sync(wait=true) 返回空间级 SyncInfo；内部冻结 outbox、校验 op_id、处理重试、purge 和冲突；state 可见 redirects。 | **core 缺口**：本地事务返回可追踪的写入身份；提供按空间、笔记、代次核对终态的接口，覆盖冻结前合并、冲突副本、被后续写入取代、批量和 purge。进程重启后仍能核对。仅靠 pending=0 或最后一次同步成功不能确认本次写入。先验证能否从既有持久记录推导；仅在必要时追加迁移。A4、A5。 |
| devices list/revoke/forget | devices、revoke_device、forget_device 分别列出、吊销、删除记录；检查当前设备吊销与服务端 can_remove。 | 复用，补 CLI 确认与活跃会话反馈。A3。 |
| conflict list/show/diff/resolve | list/get 返回冲突元数据、原笔记与副本；差异可用两份只读正文生成。save 仅接收单目标预期代次。 | list/show/diff 组合实现。**core 缺口**：resolve 在同一事务校验双方 ID、代次、选定目标和读写资格，严格写指定 ID；禁止两次 get 后普通 save 造成竞态或跟随重定向。保留副本和失败的人工编辑稿。A5。 |
| image add/list/usage | attachment_editor_anchor、insert_local_image_from_path/from、local_image_receipt、image_references、prepare_local_preview、local_image_usage/attachment_usage；另有后台上传与下载重试。 | 组合受限文件读取、插入位置/选区及幂等回执。list 将解析到的引用与已保存笔记的预览/缺失信息对应，区分本地缺字节、未知云端状态和超配额；若需精确逐对象云状态，再补只读投影。A6。 |
| share list/show/create/rotate/revoke | state/share_session、share_list、share_get、share_write；写入校验 session、expected_version，创建/轮换核验 generation 及云端 rev。 | 组合已确认版本、有效期及权威重读。短进程须取得当前有效分享会话；会话不可从上次命令序列化复用。A7。 |
| storage overview、backup create/verify/restore | native_storage_overview；write_native_backup、verify_native_backup → NativeVerifiedBackup、report_json、restore_native_backup；BackupCancellation、RestoreDestination。 | 组合原生文件能力、临时区、口令、预检确认和恢复后重新打开新数据集。验证句柄有期限且属于本进程，独立 restore 应重新验证并消费同一不可变快照。无需新归档格式。A8、A9。 |
| help、--version、completions | 唯一发行版本在 config/release.json；core 没有命令树。 | CLI 层定义帮助、稳定 JSON、退出码和四种 shell 的补全，同一命令树生成；clap/clap_complete 的直接依赖、许可、版本和现有 ADR 覆盖在引入时登记。A10。 |
| update --check、update | UpdateService 有查询、验签、防回放、传输源、制品准备及安装屏障；核心 release 验证器目前明确受理 Windows NSIS 和 Android APK。 | **更新器、CLI、发行编排缺口**：增加 CLI 专属平台目标、归属判断、归档验证与本机替换，适配无数据集检查；扩展清单生成、制品校验、Release 工作流和版本工具。现有 GUI 安装器、Linux DEB 下载入口不能充当 CLI 更新目标。A11。 |

源码入口：[调度与空间检查](../../core/src/lib.rs)、[同步与凭据](../../core/src/sync.rs)、[批量操作](../../core/src/list_actions.rs)、[图片接口](../../core/src/attachments/local.rs)、[分块导出](../../core/src/attachments/local/export.rs)、[分享会话](../../core/src/share.rs)、[备份恢复](../../core/src/native_backup.rs)、[更新目标验证](../../core/src/update_catalog.rs)、[目录生成](../../scripts/build-catalog-manifest.py)。

## 二、平台底线与交付矩阵

| 项目 | 建议 | 依据及放行条件 |
| --- | --- | --- |
| Windows | x64 MSVC；保留 Windows 10 22H2（19045）为技术兼容底线，Windows 11 25H2 x64 加入候选实测。若维护者只支持仍在常规服务期的系统，改以 Windows 11 25H2 为底线。 | 当前 core 探针在 Win10 22H2 运行，过去桌面也以此为基线。Windows 10 常规服务已于 2025-10-14 结束，兼容承诺不延长微软维护期。候选机核对 PE 导入、VC 运行库、无需 WebView2、凭据和 exe 替换。 |
| Linux | Ubuntu 24.04 LTS x86_64 作为最低正式测试系统，在同版本干净构建环境产出 GNU/glibc 包；Debian 13 x86_64 建议列入兼容测试。首版不承诺 22.04、Debian 12、musl 或 ARM64。 | Ubuntu 24.04 使用 glibc 2.39、标准维护到 2029 年；Debian 13 的 libc6 为 2.41。本次当前 core 的 Ubuntu 凭据探针最高引用 GLIBC_2.34，只依赖 libc、libm、libgcc_s 和加载器；旧原型曾测得 2.39。两者都不能直接给正式 mxm 定 ABI。候选包检查 ELF NEEDED/版本符号，并在最低系统无开发包、无 GUI 下实跑。 |
| 独立身份与路径 | 建议 `site.djhx.memo.cli`；Windows 按 Known Folder 取 LocalAppData 下独立 data/state/cache 和 Roaming 下 config；Linux 按 XDG 的 data/config/state/cache 四根分别建该身份目录。凭据按 context/dataset/profile/device 隔离。 | 现有 valid_app_id 可接受该后缀，两个系统的探针都实际用它打开四根。安装程序所在目录与数据根分离；旧 GUI 身份、数据及设备绑定不迁入。 |

[微软生命周期](https://learn.microsoft.com/en-us/lifecycle/faq/windows) · [Windows 11 版本](https://learn.microsoft.com/en-us/windows/release-health/windows11-release-information) · [Ubuntu 24.04 发行说明](https://documentation.ubuntu.com/release-notes/24.04/) · [Debian 13 libc6](https://packages.debian.org/trixie/libc6) · [历史原型及其边界](cli-cross-platform-survey.md) · [存储身份检查](../../core/src/storage_paths.rs)

## 三、无桌面凭据：先解决第二条命令如何登录

核心先撤销载入旧凭据的授权，再调用 save；只有回调成功且设备绑定已持久写入，下一进程才能按相同绑定调用 load。只做“从 stdin 读一次密码”或把 save=false 当成功，会在第一次进程退出后失去账号访问。logout 仍应清除绑定并报告远端吊销结果。账号设备 token 与备份口令分开管理。[CredentialStore](../../core/src/lib.rs) · [绑定键](../../core/src/dataset.rs) · [持久化顺序](../../core/src/sync.rs)

- **桌面**沿用 Windows 系统凭据服务或可用的 Linux Secret Service。后者依赖会话 D-Bus，解锁集合可能要求用户交互；应把无服务、锁定与账号过期分别报告。[Secret Service 提示契约](https://specifications.freedesktop.org/secret-service/latest/prompts.html)
- **无桌面通用路径（推荐）**由 CLI 实现 CredentialStore 的受限加密文件适配，复用现有 age 依赖，对每个不透明绑定键独立保存密文。交互 SSH 可隐藏输入解锁口令；自动化用单独继承的 FD 提供高熵解锁秘密，正文照常使用 stdin。密钥不与密文同目录明文保存；不得用 argv、普通环境变量或日志传秘密。密文写入采用私有目录、0600 临时文件、原子替换、落盘成功再返回 true。读失败不覆盖旧密文，错误口令不能伪报凭据已保存。建议显式选择后端，不在密钥环故障时自动转换存储。KDF 上限、错误注入及清理语义需实施时评审。
- **systemd 服务**由管理员一次配置 LoadCredentialEncrypted，系统服务管理器解封，mxm 以普通用户运行，通过私有凭据文件或 FD 取得解锁秘密。无 TPM 可用宿主密钥，有 TPM 时可按部署策略绑定。宿主密钥与密文同盘时不抵御整盘被复制。无需 systemd 的 cron/容器可由已有秘密管理器传 FD。只使用只读注入的设备 token 则另需可信注册/轮换写回方，因此不建议作为首版唯一路径。[systemd-creds](https://www.freedesktop.org/software/systemd/man/latest/systemd-creds.html) · [systemd.exec](https://www.freedesktop.org/software/systemd/man/latest/systemd.exec.html)
- **实测边界**见第五节。研究适配验证了加密绑定的存取，未验产品级原子写故障、锁定/轮换、多账号串用、TPM 或非 systemd 的正式 FD 入口。桌面后端应按需加载，防止 GUI 依赖成为 headless 二进制启动前提。

## 四、首版安装与更新

建议 GitHub Release 为版本制品入口，官网/已有镜像承载同一签名目录与可校验副本。Windows x64 提供品牌命名的 ZIP，Linux x64 提供 tar.gz，内部可执行名固定为 mxm。允许安装到用户拥有的独立目录；受管理的机器可由管理员部署。首版仅维护独立渠道，暂不建 APT 仓库或提交 WinGet 清单；以后增加包管理器安装时，由包管理器升级，mxm 只报告渠道和对应命令。Windows WinGet 另需安装器 URL、摘要与版本清单，属于独立交付工作。[WinGet 发行清单](https://learn.microsoft.com/en-us/windows/package-manager/package/) · [项目发行流程](../production-release.md)

推荐 CLI 使用独立目录入口和 Windows/Linux x64 目标，共用已有信任根和校验规则，分别保存渠道和防回放状态。须验证旧客户端读取现有目录的兼容性，避免直接向老格式塞入未知平台或借用 NSIS 身份。--check 无需打开笔记库；写入前核对可执行归属、安装渠道和权限，验证签名、版本、尺寸、哈希及归档内文件。Linux 同文件系统暂存并原子替换；Windows 用校验过的同产品辅助进程在父进程退出后替换，失败保留可启动旧版。同名第三方文件不覆盖，不跟随不受控链接，不自动提权。最终放行需要两版真实候选包、中断/坏包/错误架构/旧目录回放/只读安装目录测试。当前无 CLI 更新 feed、制品、正式发行或部署。

## 五、实际验证与仍待证明的行为

实验使用源码基线的 Cargo.lock、临时私有数据及回环服务，未操作 GUI 用户库、真实账号或生产环境。仅在忽略的实验目录和 Ubuntu 测试 VM 中编译一次性断言探针，未创建 CLI crate 或修改 core/server。

| 场景 | 本轮证据 |
| --- | --- |
| 两个进程抢数据集 | Windows 10 Pro 22H2 build 19045 与 Ubuntu 24.04.3 amd64，持锁进程用 open_native 打开独立四根，第二个进程同根打开确实失败。释放后新进程重开成功。 |
| 外部编辑期间解锁与回写 | 两端均先创建 generation 1 并释放，另一进程写到 2；新进程带旧代次写入收到 LOCAL_GENERATION_CONFLICT，重读仍是第二个写者正文。此次模拟编辑器等待期间的生命周期，没有启动交互式编辑器。 |
| 无图形会话的第二进程认证 | Ubuntu 24.04.3、glibc 2.39、systemd 255；两个独立系统 transient unit 以普通用户运行，无 TTY、无图形密钥环。用合成邀请码向当前 Go 回环服务注册，真实 CredentialStore 回调以 age 保存绑定，核心返回 credential_persistent=true。第二服务用同一宿主加密 credential 解锁，devices 请求成功，随后 logout 返回 remote_revoked=true。宿主密钥模式，未测 TPM；来宾装有桌面，此处检验的是无桌面会话运行。 |
| 中断后同操作重试 | Ubuntu 上用同提交的 Linux Go 服务运行现成的 `offline_conflicts_response_loss_and_epoch_recovery`，1/1 通过。该用例丢弃服务端已接受的 push 响应、核对已冻结 op_id、重开客户端并确认同一 UUID 只创建一次，同时覆盖冲突与 epoch 恢复。它验证协议恢复；短命令开箱可查某代终态仍是缺口。 |
| Windows core 附带发现 | 并行 lib 测试 122 通过、1 失败、1 忽略，备份恢复用例返回 Busy；串行复跑 121 通过、2 失败、1 忽略，两项 SSE 屏障用例等待超时。单独重跑备份用例 1/1、SSE 分组 4/4 均通过。保留两次整套运行的失败结果；原因及隔离性应在对应模块单独跟踪。 |

复核入口：`cargo test --locked --manifest-path core/Cargo.toml --lib`；Linux 先构建独立服务，再对 server_integration 运行上述测试名并传 --ignored。[现有锁与代次用例](../../core/src/tests.rs) · [丢回执联调](../../core/tests/server_integration.rs) · [备份测试](../../core/src/native_backup.rs) · [屏障测试](../../core/src/update_barrier/stream_tests.rs)

## 六、建议冻结的输出与决策单

以下是供实现评审的字段样例，UUID 以简写表示。机器输出放 stdout，脱敏原因放 stderr；用法错误在变更前退出。新建的 request_id 和正文写入结果须能关联，重试同步不重复 new。

| 场景 | 退出码与关键 JSON 字段 |
| --- | --- |
| 本地提交成功 | 0，`{"note_id":"…","generation":"1","local":"saved","sync":"pending"}`（本机空间为 local） |
| 本地成功、等待确认时断网 | 1，`{"note_id":"…","generation":"1","local":"saved","sync":"offline","retry":"sync"}` |
| 远端生成冲突副本 | 1，保留 note_id、generation，sync=conflict 并返回 conflict_note_id |
| 批量部分失败 | 1，results 按输入列出 UUID、ok、成功状态或稳定错误码 |
| 凭据不可解锁 / 设备被吊销 | 1，分别报告凭据提供方错误 / auth_required；仅后者提示重新认证 |
| 本机空间错误指定 --sync | 2，报告用法错误，写入前终止 |

**当时提交维护者的三项选择**（已全部采用推荐项，现行结论见[CLI 规范](../../spec/cli-client.md)）：

1. 是否以 **Windows 10 22H2 技术兼容 + Windows 11 25H2 实测、Ubuntu 24.04 LTS 底线 + Debian 13 兼容实测**作为首版矩阵？若要 Debian 12/Ubuntu 22.04，须改用更低构建基线并增加候选实测，不能仅按探针符号推断。
2. 是否接受 **桌面系统凭据服务 + headless 独立加密凭据存储**，支持交互解锁、自动化 FD 和 systemd 加密凭据？若仅支持运维预先注入 token，则普通 SSH 用户首次配置、轮换与注销需要外部工具接管。
3. 是否接受 **独立 ZIP/tar.gz + 自更新**为首发渠道，包管理器渠道延期？若首版要 WinGet 或 APT，应同时确定清单/仓库维护人及相应渠道的更新和卸载验收。

应用身份及四根路径可随方案一并采用。核心接口补齐归入 A1/A4/A5，更新目标归入 A11。新增依赖、同步持久记录、鉴权或发行工作流按现有 ADR 和独立评审要求执行；本次调研不批准任何生产操作。
