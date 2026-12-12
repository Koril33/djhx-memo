# 回收站与彻底删除

## 1. 删除范围与承诺

- 回收站支持单条和多选彻底删除。提交前须确认。禁止自动清理或一键清空。
- 本机空间只影响本机。同一服务器账号中的同一 note_id 在设备联网同步后收敛到永久删除。独立副本、冲突副本、其他空间及已导出文件不级联删除。
- 成功后应用不可恢复，不出现在列表、搜索或后续导出中。当前正文清空，保留 ID、版本及永久删除状态以阻止复活。不承诺磁盘安全擦除或立即释放空间；既有不可变 changes、迁移副本、恢复空间、备份和用户导出不追溯清理。
- 其他端尚未联网前可能仍显示旧内容。收到永久删除状态后，不再保存或自动生成该笔记的冲突副本；未提交输入仅留救援缓冲，由用户主动复制或另存新 ID。

## 2. 本地请求与并发

- UI 先 flush，按 profile_id、note_id、expected_generation 请求 core 的 purge。正常笔记、只读空间、过期代次不可请求。
- 本机笔记或从未冻结上传的账号新笔记（`base_rev=0`、无冻结 outbox 且无 shadow）可以本地完成。其他账号笔记先持久化 purge_requests，返回 purge_state=pending；条目显示“待彻底删除”，禁止编辑、恢复和重复请求，后续导出排除它。批量彻底删除对已 `pending` 的条目幂等成功、**不重复写入 purge_requests、不计新增请求（回执仍为 pending，计入批量结果的“待同步”）**；已 `purged` 的条目亦幂等成功。
- 请求绑定申请时的权威回收站版本。若普通删除仍在 outbox 中，先可靠确认原操作，再将它确认的删除版本绑定到请求；不得使用随后拉取的新版本自动提高基准。
- 待确认的普通删除若已发生冲突，沿用普通删除规则保全副本，并取消原笔记的彻底删除请求；不得迁移到冲突副本继续删除。
- 退出、重启、断网、注销和空间切换均保留请求及原账号归属。网络及临时服务错误按原 op_id 重试。
- 服务端仅在当前仍为回收站且 rev 等于 base_rev 时接受。其他端已恢复或修改则返回 PURGE_CONFLICT，不创建副本；本地取消请求、刷新权威内容并显示“彻底删除未执行”。成功后所有旧编辑/恢复返回 NOTE_PURGED，不生成副本。
- 结果未知时保留请求；Pull 先见永久删除即完成本地清除。永久删除优先于未确认的旧 outbox，清除旧待发并保留最小标记，不能复活。永久失败须可见，不能误报成功。

## 3. 线协议与存储

- 所有客户端先核对 protocol_version=2。sync push/pull、events、export 和 purge 请求携带 X-Memo-Protocol: 2；服务端拒绝不兼容请求为 PROTOCOL_UNSUPPORTED（426）。旧客户端必须升级，禁止混用；服务端更新需部署后才能使用账号同步。
- Note 增加 purged 布尔值；永久删除快照必须 deleted=true、purged=true、content=""、conflict=null。状态不可逆，原 ID 永不重用。
- POST /v1/notes/purge：请求 {epoch,op_id,note_id,base_rev}，UUID/counter 规则沿用现有协议。成功返回 {epoch,note}，已永久删除的新请求返回同一最终 note。原 op_id 和规范化参数重试返回原成功结果，复用不同参数返回 OP_ID_REUSED。
- 服务端账号授权、epoch 检查、版本检查、正文清空、rev/seq 分配、changes 追加与 processed_ops 成功结果同事务，提交后通知。不存在或跨账号返回 NOTE_NOT_FOUND。PURGE_CONFLICT 为 409，NOTE_PURGED 为 409（Push 内为单项 error）。
- 服务端新增版本化迁移；客户端新增版本化迁移保存 purge_state（none/pending/rejected/purged）与持久化请求。保留已发布迁移校验，验证升级、重开和旧程序拒绝高版本库。

## 回收站多选与批量彻底删除

- 回收站（`deleted=true` 列表）提供与普通列表同构的多选入口（桌面顶部 ListChecks 图标、Android 长按），入口唯一，不在“更多”菜单重复。
- 全选包含所有可见条目（含 `purge_state=pending`/`rejected`；`purged` 不在列表）。`pending` 条目置灰标记但可勾选。
- 工具栏动作：恢复（`rotate-ccw`）+ 彻底删除（`trash-2`，危险色，二次确认）。恢复走 `batch_set_deleted(deleted:false)`；彻底删除走新增 `batch_purge`。
- 批量彻底删除的二次确认在**打开确认框时**冻结 `(profile_id, id, generation)` 快照，确认时按快照提交；确认期间列表刷新不得改变提交范围。提交前走既有 flush/IME 屏障。
- 结果口径：恢复按“已恢复 N · 撤销”提示，撤销 = 把刚恢复条目重新移回回收站（`batch_set_deleted(deleted:true)`），仅撤销成功项、使用恢复成功后的代次；彻底删除按“已彻底删除 X · 待同步 Y”（账号空间 `pending`，含本就 `pending` 且本次幂等成功的条目，不重复入队）或“已彻底删除 N”（本机空间），不可撤销、不并入撤销模型；失败项保留选中并提示失败数（“已彻底删除 X · 待同步 Y · 失败 Z”）。
- 含当前编辑笔记的批次：仅当成功进入 `pending`/`purged`（彻底删除）或恢复成功（恢复）才关闭编辑器；失败或代次冲突的当前笔记保留编辑器。
- `pending` 条目恢复时返回 `PURGE_PENDING` 计入失败提示，彻底删除时幂等成功。

### `batch_purge` 接口

- 输入：`profile_id`（两端 UI 均显式携带，经 `self.profile()` 校验，与选中空间不符返回 `PROFILE_CHANGED`）、`items[{id, expected_generation}]`，上限 10_000，重复 id 返回 `INVALID_REQUEST`。
- 输出：`results[{id, ok, error?, purge_state?}]`（**精简视图**，不含正文/标题/冲突，避免大批次回执体积）。
- 逐项复用 `purge::request` 单条语义：已 `purged` 幂等 Ok（代次检查前）；代次不符 `LOCAL_GENERATION_CONFLICT`；非回收站 `PURGE_CONFLICT`；已 `pending` 幂等 Ok（**不重复写入 purge_requests、不计新增请求；回执仍为 pending，计入“待同步”**）；否则按第 2 节判断，本机笔记和从未冻结上传的账号新笔记直接 `purged`，其余账号笔记入队 `pending`。
- 逐项事务与可写校验、整批错误与逐项错误、中断后已提交结果，语义同 `batch_set_deleted`。

## 6. 必须覆盖的场景

PURGE-01 本机单条删除、重复请求、搜索/导出/恢复排除、重启保持。

PURGE-02 账号离线申请、重启及注销保留、原账号联网完成、另一端收到最终标记。

PURGE-03 申请后另一端恢复/修改，拒绝删除且不误删新内容；不自动抬升基准。

PURGE-04 成功回包丢失、同 op_id 重试、Pull 先见结果，结果幂等。

PURGE-05 永久删除后旧编辑/恢复及冻结 outbox 不复活、不自动创建冲突副本；UI 未保存缓冲可手动救援。

PURGE-06 未确认普通创建/删除先确认再彻底删除；从未发送的删除只留本机。

PURGE-07 账号隔离、设备吊销、epoch、操作 ID 复用、事务回滚、旧客户端拒绝、旧库升级。
