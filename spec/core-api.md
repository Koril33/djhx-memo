# UI 与 core 的接口边界

平台包装可使用各语言的命名习惯，须保留参数、结果和错误语义。

## 1. 接口分组

| 操作 | 输入/输出 | 要求 |
|---|---|---|
| open_profile / select_profile | 本机或服务器+账号标识 → ProfileInfo | 复核数据库路径和 schema；切换前 flush，隔离后台任务 |
| list_notes / get_note | profile、分页/回收站条件 → NoteView | 只读本地；列表稳定排序；分页游标由 core 生成 |
| create_note | profile、首份非空白正文、客户端本地请求 ID → NoteView | core 生成 UUID；同本地请求 ID 重试返回同一笔记，创建与幂等映射一起提交 |
| save_note | profile、note_id、expected_generation、content → 新 generation | 乐观并发校验；同事务保存 notes/索引/待发状态 |
| purge | profile、note_id、expected_generation → NoteView | 仅单条回收站；持久化请求、永久标记及错误见增量契约 |
| batch_purge | profile、items[{id,expected_generation}]（最多10000项）→ results[{id,ok,error?,purge_state?}] | 0.2.7 批量彻底删除；逐项复用 purge 语义、精简回执、逐项事务 |
| set_deleted | profile、note_id、expected_generation、deleted → 新 generation | 删除和恢复保留正文，过期 UI 不能覆盖更新内容 |
| search_notes | query、空间范围 → hits、truncated | 本地字面匹配，结果字段见[搜索接口](#搜索扩展) |
| export_notes | profile、范围 → 导出数据/结果 | 核心生成 ZIP 内容，平台层选择目标位置并原子写入 |
| register / login | 服务器、账号凭据、设备信息 → 账号空间 | 密码只短期使用；账号切换与本机导入分开 |
| import_local_notes | 源空间、目标空间、选择 → 进度与映射 | 目标事务幂等，保留来源，不跨账号复用映射 |
| logout / list_devices / revoke_device | 账号空间、设备 ID → 状态 | 按认证规范执行，不清库 |
| request_sync | profile → 已受理 | 合并触发，网络工作异步，禁止阻塞 UI 线程 |
| flush / shutdown | profile → 已提交或明确失败 | 不要求联网；失败保留内容，不误报保存成功 |
| list_recovery_notes / import_recovery | 恢复空间、目标账号、选择 → 新 ID 映射 | 不重放旧 epoch 操作，来源只读保全 |

NoteView 同时带 generation、正文、删除/冲突元数据、本地保存状态与云状态；UI 不自行推导 dirty 或生成 base_rev/op_id。expected_generation 不匹配返回可识别的本地并发错误，UI 保留缓冲并重新读取，不盲目覆盖。

## 2. 事件与线程

事件至少包含 profile_id、单调递增的本地事件序号和类型：NotesChanged、LocalSaveStateChanged、SyncStateChanged、ConflictCreated、AuthRequired、RecoveryRequired。可合并变更通知；事件只提示重新查询，不能成为唯一持久化数据来源。

事件回调交由平台调度到 UI 线程。订阅必须可取消，空间切换后旧事件不能更新新 UI。Android 前台和 WorkManager 共享同一空间协调器；多进程或双实例访问需数据库锁/单实例策略，不能并行发送同一笔记操作。v1 桌面同一用户只允许一个应用实例，第二次启动激活已有窗口。

核心拥有数据库事务、网络同步和重试；平台层负责安全凭据存取适配、路径选择、生命周期触发、窗口/托盘与 WorkManager。Android 经 UniFFI，Tauri Rust 后端直接链接核心；前端不得接触数据库文件或明文 token。

## 3. 错误与持久性

错误分类复用 [错误码](error-codes.md)。本地 generation 冲突以 LOCAL_GENERATION_CONFLICT 表达，可重读并保留草稿。异步取消不撤回已经提交的本地事务；UI 超时必须查询结果，不能假定保存未发生。

“已保存到本机”只由提交完成事件或返回值产生。无法写入数据库时，UI 持有未提交文本并允许复制/救援导出；core 保存失败不能通过触发云请求绕过。

[首次引导扩展](sync-bootstrap.md)。尚未完成初始化的新账号的暂存及是否可编辑、导出由 core 判定；平台仅呈现状态、取消/重试及切换本机的意图，不能直接读取暂存表、推进游标或在后台触发第二个同步协调器。参数和状态见 [桥接契约](core-bridge.md#首次云同步引导扩展)。

## 列表与文件入口

`batch_set_deleted` 逐条以原 ID、原 generation 提交普通删除或恢复，返回各项成功的 NoteView 或稳定错误。不重定向冲突副本，不修改冻结 outbox；撤销也是新代次。`import_markdown` 在 core 校验单文件扩展名、UTF-8/BOM、规范化行尾及有界大小，再用 request_id 幂等创建。平台选择器携带原空间和请求令牌；重复回调不重建，空间变化停止。参数见[桥接接口](core-bridge.md)，交互见[列表与导入](client/list-actions.md)。

## 单篇导出文件名

`markdown_export_filename(source: String) -> String`为公开UniFFI纯函数，供三端复用首行标题与文件名清理：过滤路径分隔符/控制字符和Windows保留名，stem最多180个UTF-8字节，保证单个`.md`后缀。函数不读写笔记、凭据或文件，不改变正文；平台捕获编辑快照后通过系统保存对话框写入完整UTF-8。取消/写入失败不表示导出完成；新接口不改变协议/schema。

## 搜索扩展

- 输入：`query`（字面子串，可为空）、`scope{kind: current|all_local|account, space_ids?, include_deleted}`。
- 输出：`hits[] / truncated`；`SearchHit` 含 `note_id / profile_id / space_kind(local|account) / deleted / title / title_segments / snippet / segments / hit_count / score / updated_at / generation`。`segments`/`title_segments` 是已切分文本 `{text, hit}`，无裸偏移；`snippet` 为围绕首个命中的单片段。
- 只读本地、不返回全文；**全量召回（无 SQL `LIMIT` 预截断）→ 打分 → 排序 → 取 top 50**；`truncated` = 合并排序后命中数 >50 被截断。不做 offset 分页、不触发同步、不持全局 busy。
- 匹配语义延续 v1：字面子串、ASCII 大小写不敏感、其他 Unicode 按原字符、不解释为 FTS/正则/布尔；候选检索用 FTS5 trigram（≥3 字符）与字面 LIKE 兜底（<3 字符），不构造 FTS `MATCH` 语法。v1 全局搜索范围不含恢复空间。

## 搜索目标扩展

**0.3.8 待实施、未验证。** 仅 CLI 会话新增 [`scope.kind=cli_logged_in`](cli-stability.md#05-全空间搜索)。先校验会话类型、根 `profile_id`、禁止出现 `scope.space_ids`（含空数组或 null），再按已登录范围执行召回。缺少或格式无效、越界调用及混用列表返回 `INVALID_REQUEST`，选择或授权快照变化返回 `PROFILE_CHANGED`。沿用下列排序和整批失败语义，显式返回 `initializing_profile_ids`。不改变其他模式。

- `scope.kind` 新增 `local_and_current_account`：从同一 registry 快照取全部 `local` profile，加 selected 恰为 `account` 时的该一个 profile；去重并排除 recovery。selected 为本机/恢复空间时只取 local，不读取上次账号或其他账号。先限定集合，再召回/排序/截断。
- 新模式要求根 `profile_id` 为非空字符串；缺少或格式不符返回 `INVALID_REQUEST`，与该快照 selected 不同返回 `PROFILE_CHANGED`。校验与枚举使用同一快照，不长时间持 registry 锁。旧模式不增加此必填约束。
- 新模式不接受 `scope.space_ids` 混用，提供即返回 `INVALID_REQUEST`，不能让显式 IDs 覆盖固定集合。旧模式显式 IDs 行为保持。
- `include_deleted` 保留原接口语义与默认 false；原生界面 固定发送 true，移除过滤选项。账号只搜本机副本，凭据过期不触发网络鉴权。普通回收站包含，彻底删除/恢复归档规则不变。
- 输出继续 `{hits:[SearchHit],truncated}`，来源由 UI 按请求时 ProfileInfo 安全快照解析。结果身份为 `(profile_id,note_id)`；排序沿用 score/updated_at/note_id，完全平局再按 profile_id。全量候选合并后 top 50，不做分页；空查询为空 hits、truncated=false。
- 任一目标库失败则整次返回既有稳定错误，不新增部分成功响应、不伪报空结果。查询中切换空间允许旧快照计算完成，UI 作废迟到响应；搜索不修改正文/凭据、不触发同步，正常开库/迁移机制保持。

## 更新传输入口

更新器独立于笔记操作。以下两个入口返回与 `snapshot()` 相同结构的 JSON。切源只改变安装包的传输地址，签名目录、信任根、校验规则和防回放记录保持不变。

- `UpdateService.set_download_source(source: String) -> String` 只接受内置来源 `memo` 或 `github`。
- `UpdateService.set_custom_download_base(base_url: String) -> String` 对已初始化原生存储中的自定义 HTTPS 镜像基础地址执行[镜像校验](client-storage-s0.md)。校验通过后使用来源 `custom`，由更新器拼接受信任的版本与文件名。

切源时先取消在途传输，等待原生操作锁释放再持久化，不自动重新下载。平台须在后台执行并允许用户返回或编辑，不能把发出取消请求当作传输已结束。来源失败通过 `source_error` 报告 `UPDATE_SOURCE`。准备安装或安全状态损坏时拒绝切源并报告 `UPDATE_BUSY`，损坏的安全状态继续保留 `UPDATE_STORAGE`。

`manual_download_url() -> String` 由可信原生适配器获取 Linux 浏览器地址，不访问网络，不产生可安装候选。x86_64 的内置来源指向最新 amd64 DEB。自定义镜像须先核验签名目录并取得可用版本，再拼接版本化地址。其他架构由内置来源返回官网或 GitHub 发行页，界面根据 `manual_download_supported=false` 提示架构限制。来源无效、镜像缺少版本或架构不适用时返回空串，不打开浏览器。

`snapshot()` 区分当前选择的 `download_source`、`custom_base_url`、`selected_package_url` 与实际传输的 `downloaded_from`、`observed_package_url`。切源期间显示 `source_changing`。进程重启时先清空候选和传输来源，重新接受签名目录、确认候选并验证缓存与回执后，才可恢复原包的传输来源。未知来源不以当前设置推断。

更新传输偏好损坏时可恢复默认来源，但不得清除防回放序号或摘要。偏好和安全状态的存放位置见[存储规则](client-storage.md)。

### Linux 更新快照

[Linux DEB](linux-deb-updates.md) 的能力由原生端探测。core 合成内容核验结论和探测结果后再计算自身 `revision`。Tauri 用同一 `instance_id` 作为 `service_id`，把原生互斥状态与操作结果合入最新快照后分配桌面单调 `revision`。原生层可收紧动作，不可放宽 core 授权。即使只有窗口或操作锁变化，命令回执、事件和主动读取也须使用同一桌面序列，旧实例或旧修订不得覆盖新状态。字段为进程内快照，不进入偏好、目录信封或缓存回执。Windows、Android 与非 DEB 渠道原有动作不变。

| 正式 DEB 快照 | 约束 |
|---|---|
| `target`、`can_download` | 按渠道和架构选定目标。下载依据有效候选、传输状态、来源及互斥条件决定，独立于安装工具。自动任务另受[调度策略](automatic-updates.md#u1-能力与默认策略)限制 |
| `package_verified`、`can_export` | 前者表示当前目录下完整缓存已复核，后者还要求候选有效、来源可复核、无互斥操作。已验包的 `phase=ready` 不单独授权安装。仅有字节或重开待复验时两者均为假 |
| `install_method` | `checking` 正在探测，`system` 可申请系统授权，`manual` 仅可人工处理，`blocked` 安装结果待确认。后者按恢复规则暂停冲突操作。初始为 `checking` |
| `install_block_reason` | 可申请授权或探测中为 `null`。其他情况按优先级返回 `transaction`、`ownership`、`version`、`held`、`tools`、`authorization`、`apt_plan` 或 `unknown`。固定原因只用于诊断，不能覆盖现有签名、存储与交接错误 |
| `can_install` | 仅当已验包、方法为 `system`、候选仍有效且可取得安装意向时为真。用户点击后仍要重新核验。方法未识别、过期或缺字段一律不允许安装 |

桌面另提供 `can_reveal_export`，仅在[本次导出引用](core-bridge.md#原生更新意图)有效时为真。所有 `can_*` 均为布尔值。安装意向、互斥操作和恢复阻塞期间拒绝新的冲突动作。普通能力探测不占传输操作锁，已核验包仍可另存。只有进入内容复核、导出或交接时才申请对应互斥。

- 存储错误优先。冷启动无缓存或清空缓存后重开时 `cache_pending=false`，没有其他任务时为 `idle`。仅在有完整受管包与对应回执或完整待验对、尚未在线复核时，显示 `cache_pending=true`、`catalog_verified=false`，按策略等待目录检查。工具缺失且已有有效目录和完整待验包时，`phase=pending_verification`、`cache_pending=true`、`catalog_verified=true`、`wait_reason=package_identity`，主操作为「重新检测」。两种状态下下载、另存与安装均不可用，允许按策略检查目录，`automatic_action` 不能为 `download`。
- 已验包只因安装能力变化时不丢弃。恢复能力不会自动发起安装。探测按实例、目标和探测代次丢弃旧结果，涉及候选的判断另核对版本及摘要。用户取消认证保留原能力，认证不可用或计划不受支持时展示对应原因与重试入口。

## 批量彻底删除

`batch_purge` 对冻结的空间、笔记 ID 和预期代次逐项处理，返回精简回执。参数、错误、幂等及部分成功规则见[批量删除接口](permanent-deletion.md)。
