# UI 与 core 的接口边界

> 0.3.0 的[存储行为契约](client-storage.md)已建立、接口实现待开始。新增路径上下文、登记/配置、迁移、备份验证/恢复及取消/进度接口须按[实施计划 S0](../docs/client-storage-implementation.md#5-分阶段实施与关口)在编码前补齐；下表不是这些能力已存在的声明。特权设置可展示受控路径，笔记/Markdown 不获得任意文件访问权限。

0.1.4 增量以[单条彻底删除与协议 2 契约](permanent-deletion.md)为准，替代下文旧基线中不提供永久删除及保留正文的对应范围。普通删除/恢复行为不变；永久删除不生成冲突副本。

状态：语言无关的接口契约；Rust/UniFFI 和 Tauri 包装名称可遵循各语言风格，行为不得变化。具体类型定义随实现提交，本轮不生成绑定代码。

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
| search_notes | profile、literal_query、limit → 本地结果 | 字面搜索，短词兜底，过滤回收站；0.1.11 起扩展为跨空间搜索，签名见文末 [0.1.11 搜索扩展](#0111-搜索扩展) |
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

[首次引导扩展](sync-bootstrap.md)已定稿、未发布。未发布新账号的暂存及是否可编辑、导出由 core 判定；平台仅呈现状态、取消/重试及切换本机的意图，不能直接读取暂存表、推进游标或在后台触发第二个同步协调器。参数和状态见 [桥接契约](core-bridge.md#首次云同步引导扩展未发布)。

## 0.1.6 列表与文件入口

`batch_set_deleted` 逐条以原 ID、原 generation 提交普通删除或恢复，返回各项成功的 NoteView 或稳定错误。不重定向冲突副本，不修改冻结 outbox；撤销也是新代次。`import_markdown` 在 core 校验单文件扩展名、UTF-8/BOM、规范化行尾及有界大小，再用 request_id 幂等创建。平台选择器携带原空间和请求令牌；重复回调不重建，空间变化停止。参数见[桥接接口](core-bridge.md)，交互见[0.1.6 规范](client-0.1.6.md)。


## 单篇导出文件名（0.1.10）

`markdown_export_filename(source: String) -> String`为公开UniFFI纯函数，供三端复用首行标题与文件名清理：过滤路径分隔符/控制字符和Windows保留名，stem最多180个UTF-8字节，保证单个`.md`后缀。函数不读写笔记、凭据或文件，不改变正文；平台捕获编辑快照后通过系统保存对话框写入完整UTF-8。取消/写入失败不表示导出完成；新接口不改变协议/schema。

## 0.1.11 搜索扩展

0.1.11 将 `search_notes` 从"单空间字面过滤"扩展为"跨空间本地全文搜索"，行为契约见 [client-0.1.11](client-0.1.11.md)，设计见 [搜索功能详细设计](../docs/search-design.md)。要点（与上表 `search_notes` 行是"扩展"关系，不改变 `list` 的稳定排序+单空间语义）：

- 输入：`query`（字面子串，可为空）、`scope{kind: current|all_local|account, space_ids?, include_deleted}`。
- 输出：`hits[] / truncated`；`SearchHit` 含 `note_id / profile_id / space_kind(local|account) / deleted / title / title_segments / snippet / segments / hit_count / score / updated_at / generation`。`segments`/`title_segments` 是已切分文本 `{text, hit}`，无裸偏移；`snippet` 为围绕首个命中的单片段。
- 只读本地、不返回全文；**全量召回（无 SQL `LIMIT` 预截断）→ 打分 → 排序 → 取 top 50**；`truncated` = 合并排序后命中数 >50 被截断。不做 offset 分页、不触发同步、不持全局 busy。
- 匹配语义延续 v1：字面子串、ASCII 大小写不敏感、其他 Unicode 按原字符、不解释为 FTS/正则/布尔；候选检索用 FTS5 trigram（≥3 字符）与字面 LIKE 兜底（<3 字符），不构造 FTS `MATCH` 语法。v1 全局搜索范围不含恢复空间。

## 0.1.13 搜索目标扩展

以下为 [0.1.13 契约](client-0.1.13.md)已实现的接口增量，实施细节见 [开发文档 §4](../docs/client-0.1.13-development.md#4-w2固定搜索范围与接口)。旧模式与既有调用不变。

- `scope.kind` 新增 `local_and_current_account`：从同一 registry 快照取全部 `local` profile，加 selected 恰为 `account` 时的该一个 profile；去重并排除 recovery。selected 为本机/恢复空间时只取 local，不读取上次账号或其他账号。先限定集合，再召回/排序/截断。
- 新模式要求根 `profile_id` 为非空字符串；缺少或格式不符返回 `INVALID_REQUEST`，与该快照 selected 不同返回 `PROFILE_CHANGED`。校验与枚举使用同一快照，不长时间持 registry 锁。旧模式不增加此必填约束。
- 新模式不接受 `scope.space_ids` 混用，提供即返回 `INVALID_REQUEST`，不能让显式 IDs 覆盖固定集合。旧模式显式 IDs 行为保持。
- `include_deleted` 保留原接口语义与默认 false；0.1.13 两端 UI 固定发送 true，移除过滤选项。账号只搜本机副本，凭据过期不触发网络鉴权。普通回收站包含，彻底删除/恢复归档规则不变。
- 输出继续 `{hits:[SearchHit],truncated}`，字段不增减；来源由 UI 按请求时 ProfileInfo 安全快照解析。结果身份为 `(profile_id,note_id)`；排序沿用 score/updated_at/note_id，完全平局再按 profile_id。全量候选合并后 top 50，不做分页；空查询为空 hits、truncated=false。
- 任一目标库失败则整次返回既有稳定错误，不新增部分成功响应、不伪报空结果。查询中切换空间允许旧快照计算完成，UI 作废迟到响应；搜索不修改正文/凭据、不触发同步，正常开库/迁移机制保持。

该增量仍使用 `MemoApp.invoke` JSON action，无新 UniFFI 方法、数据库迁移或服务端搜索接口。上线时必须同步 core 与两端，不能只让 UI 发送新 kind 并依赖旧实现的默认分支。

## 0.2.2 更新传输入口

更新器仍独立于笔记action。`UpdateService.set_download_source(source: String) -> String`只接受`memo`/`github`，返回与`snapshot`相同的JSON。设置时取消在途传输，等待原生operation锁释放后持久化；不自动重新下载。准备安装或安全状态损坏时不改变来源。调用可能等待网络当前阻塞读取返回，平台必须在后台执行并保持返回/编辑可用，不能把发出cancel视为传输已结束。

`manual_download_url() -> String`仅为可信原生浏览器适配器返回固定Linux最新amd64DEB入口；不产生安装候选、不访问网络。非x86_64返回对应官网下载页/GitHub Release页，snapshot的`manual_download_supported=false`须提示架构边界。

snapshot新增`download_source`、`source_error`、`source_changing`、`downloaded_from`、`manual_download_supported`。来源失败用`UPDATE_SOURCE`；准备安装时切源为`UPDATE_BUSY`，损坏安全状态继续保留`UPDATE_STORAGE`。`downloaded_from`只表示本进程实际校验完成缓存的传输来源，重启后未知就不显示来源，不猜测。

偏好文件`transport-preferences.json`（version1/source）与原`state.json`独立；损坏偏好默认memo并提示，不能清防回放sequence/digest。固定路径、签名与缓存行为见[0.2.2](client-0.2.2.md)。

## 0.2.7 批量彻底删除

`batch_purge` 是[0.2.7 契约](client-0.2.7.md)新增的回收站批量彻底删除入口，逐项复用[单条 purge](permanent-deletion.md)语义，不改变同步协议/schema。输入 `profile_id` 经既有 `self.profile()` 校验、`items` 上限 10_000、重复 id 返回 `INVALID_REQUEST`；输出为**精简回执** `results[{id,ok,error?,purge_state?}]`（不含正文/标题/冲突，避免大批次回执体积）。逐项 Immediate 事务，与 `batch_set_deleted` 一致；`purged`/`pending` 幂等 Ok、代次不符 `LOCAL_GENERATION_CONFLICT`、非回收站 `PURGE_CONFLICT`。参数字段见[桥接接口](core-bridge.md)。
