# 错误码与恢复行为

HTTP 错误结构为 `{"error":{"code":"...","message":"...","retryable":false},"request_id":"..."}`。message 供展示，可本地化，不参与程序分支。错误不得含正文或凭据。Push 内部错误使用同样的 code/retryable，但位于对应结果项，HTTP 仍可为 200。

| code | HTTP（外层） | 自动重试 | 客户端行为 |
|---|---|---|---|
| INVALID_REQUEST | 400 | 否 | 保留本地内容，修正字段；单项字段错误可在 Push 结果中返回 |
| NOTE_TOO_LARGE | 422 | 否 | 保留内容，提示正文超过 1MiB，不截断；Push 为单项 error |
| PAYLOAD_TOO_LARGE | 413 | 否 | 拆分批次；外层超过 8MiB 不执行 |
| AUTH_INVALID_CREDENTIALS | 401 | 否 | 注册/登录页提示凭据错误 |
| AUTH_REQUIRED | 401 | 否 | 暂停同步，保留本地，重新登录 |
| DEVICE_ID_UNAVAILABLE | 409 | 否 | 重新生成设备 ID，不泄露其归属 |
| INVITE_INVALID | 403 | 否 | 邀请码无效、过期或已用，统一提示 |
| USERNAME_TAKEN | 409 | 否 | 提示更换用户名 |
| NOT_FOUND | 404 | 否 | 设备等资源不存在，跨账号同样返回此码 |
| NOTE_NOT_FOUND | 422 | 否 | 保留操作和正文，不自动作为新建 |
| INVALID_BASE_REV | 422 | 否 | 基准超前，停止该笔记推送并报告 |
| OP_ID_REUSED | 409 | 否 | 操作标识与内容不符，保全诊断信息并阻止重试 |
| CURSOR_INVALID | 409 | 否 | 保全旧库并进入重新同步恢复流程 |
| SYNC_EPOCH_MISMATCH | 409 | 否 | 按协议保全旧库，禁止原操作自动重放 |
| PURGE_CONFLICT | 409 | 否 | 彻底删除未执行，刷新已恢复/变化的笔记并重新确认 |
| NOTE_PURGED | 409 | 否 | 原笔记不可恢复，不生成冲突副本；未提交输入可手动另存新 ID |
| PROTOCOL_UNSUPPORTED | 426 | 否 | 提示升级，本地继续可用 |
| RATE_LIMITED | 429 | 是 | 等待 Retry-After；登录不自动反复提交密码 |
| SERVER_BUSY | 503 | 是 | 退避重试，操作 ID 不变 |
| ATTACHMENT_INDEX_INCOMPLETE | 503 | 是 | 无法在预算内安全生成图片搜索投影；退避重试，不回退到可能泄露私有图片目标的原始片段 |
| INTERNAL_ERROR | 500 | 是 | 保留操作，退避重试，以 request_id 排查 |

所有未说明的 5xx 视为临时错误，网络超时视为结果未知，原 op_id 重试。冲突是成功保存副本的业务结果 `status=conflict`，不作为 HTTP 409。already_deleted 是成功确认。

## 首次引导增量错误

| code | 范围 | 可重试 | 行为 |
|---|---|---|---|
| BOOTSTRAP_TOO_LARGE | HTTP 409 | 否 | 单作业容量或行数超额；仍有首次引导资格才走旧 Pull 暂存回退 |
| BOOTSTRAP_EXPIRED | HTTP 410 | 否 | 原会话的作业过期；不能重试同一失效页，按上限重新获取完整快照 |
| BOOTSTRAP_INVALID_RESPONSE | core | 否 | manifest、页或未安装追赶响应矛盾；不推进正式 cursor，不静默回退 |
| BOOTSTRAP_NOT_READY | core | 否 | 当前账号尚未发布，禁止直接读写该账号的笔记；本机空间可继续使用 |
| BOOTSTRAP_CURSOR_INVALID | core | 否 | 未发布的追赶位置无效且未确认 epoch 变化；清理未发布阶段后等待显式重试，不触发既有副本的保全恢复 |

`NOT_FOUND`、`AUTH_REQUIRED`、`SYNC_EPOCH_MISMATCH`、`RATE_LIMITED`、`SERVER_BUSY` 和本地存储错误仍按既有格式与[首次引导契约](sync-bootstrap.md)处理。错误消息不应用于判断是否回退。

## 分享增量错误

| code | HTTP | retryable | 行为 |
| --- | --- | --- | --- |
| SHARE_NOTE_UNAVAILABLE | 409 | 否 | 本账号笔记已删除或彻底删除，关闭创建或重置流程 |
| SHARE_STATE_CHANGED | 409 | 否 | 权威版本、分享版本或回执冲突，重新读取并确认 |
| SHARE_LIMIT_REACHED | 409 | 否 | 账号有效分享数达到上限，现有授权可撤销 |
| SHARE_SYNC_PENDING | core | 否 | 当前版本还未获得云端确认，等正常同步后重新发起 |
| SHARE_INVALID_RESPONSE | core | 否 | 回执字段或 URL 校验失败，不显示链接 |

`NOT_FOUND`、`AUTH_REQUIRED`、`SYNC_EPOCH_MISMATCH`、`RATE_LIMITED`、`SERVER_BUSY` 沿用现有形式。公开页使用 HTML 响应，不返回认证 JSON 信封。详见[分享契约](share.md)。

## 本地错误

mxm 下一版的[隐藏输入错误](cli-stability.md#01-windows-隐藏输入)、[凭据诊断](cli-stability.md#09-离线诊断与错误分类)与[限流和退避输出](cli-stability.md#10-限流服务忙与断网)为待实施、待验证的 CLI 契约。新增本地错误和展示状态不改变 HTTP 错误信封。

| code | 含义 | 行为 |
|---|---|---|
| IMPORT_INVALID_FILE | 不是单个 .md 文件 | 不创建记录，重新选择 |
| IMPORT_INVALID_ENCODING | 文件不是有效 UTF-8 | 不猜测编码，不创建记录 |
| IMPORT_EMPTY | 规范化后内容为空白 | 不创建记录，重新选择 |
| IMPORT_READ_FAILED | 文件权限或读取失败 | 保留原编辑缓冲，重新选择 |
| PURGE_PENDING | 正在等待彻底删除 | 禁止编辑和恢复，联网后确认 |
| LOCAL_STORAGE_FAILED | 本地数据库或文件操作失败 | 写入失败不得确认已保存，保留输入并提供救援。状态刷新失败单独提示，见[桌面状态](product-v1.md#桌面后台状态刷新) |
| LOCAL_SCHEMA_TOO_NEW | 数据库版本高于应用 | 不写入、不降级，提示升级 |
| CREDENTIAL_STORE_UNAVAILABLE | 系统凭据服务不可用 | 本次 token 仅存进程内，说明重启需登录 |
| RECOVERY_REQUIRED | epoch/cursor 异常 | 保全旧空间、提供导出与恢复 |
| PROFILE_CHANGED | 操作关联的空间已切换 | 禁止把原任务应用到当前空间 |
| LOCAL_GENERATION_CONFLICT | UI 使用的本地代次已过期 | 保留缓冲并重读，禁止旧内容覆盖新代次 |
| EXPORT_FAILED | 导出未全部完成 | 不显示全部成功，允许重新导出 |
| UPDATE_BUSY | 原生安装屏障正等待/交接 | 暂停冲突操作，确认可安全写入后恢复。与账号和同步协议错误区分 |

0.3.9 的本地 core 错误可以在 `LOCAL_STORAGE_FAILED` 下附带 `storage_cause`。白名单为 `busy`（数据库忙、锁或共享冲突）、`full`（空间不足）、`permission`（权限不足或只读）、`corrupt`（损坏或无法识别数据库格式）、`io`（其他文件读写失败）、`database`（其他数据库错误）。缺失或不认识的分类按一般存储失败处理。此字段只用于本机诊断和展示，不改变 HTTP 协议和已有操作的重试语义，禁止携带路径、SQL、系统错误原文或用户数据。

发行更新的 `UPDATE_NETWORK / UPDATE_SIGNATURE / UPDATE_PACKAGE / UPDATE_CATALOG / UPDATE_EXPIRED / UPDATE_REPLAY / UPDATE_INCOMPATIBLE / UPDATE_UNSUPPORTED / UPDATE_CHANGED / UPDATE_STORAGE / UPDATE_SAVE / UPDATE_INSTALL / UPDATE_CANCELED / UPDATE_NOT_CONFIGURED / UPDATE_UNAVAILABLE` 只属于更新模块，使用固定本地化提示，不显示网络响应正文或安装器原始错误。常规检查、取包或系统能力不足不阻止记笔记。安装前校验失败不能切换到不验签的路径。系统安装已交接、并发替换或状态不明时优先按[安装恢复规则](linux-deb-updates.md#4-失败与回退)决定能否写入。

### Linux 安装结果

0.3.6 区分授权取消与授权失败，沿用既有安装错误。错误描述本次动作结果，[安装限制原因](core-api.md#linux-更新快照)描述当前可用操作。二者不能覆盖安全状态损坏的 `UPDATE_STORAGE`。以下提示均不得包含底层命令输出。

| 结果 | 显示与恢复 |
|---|---|
| `UPDATE_CANCELED` | 授权阶段 [pkexec](https://polkit.pages.freedesktop.org/polkit/pkexec.1.html) 返回 126 表示用户关闭认证框。可主动重试，不改变下载策略或永久禁用授权 |
| `UPDATE_LINUX_AUTH` | 授权阶段 127 表示未获授权或发生错误，不能仅凭此断定缺少认证代理。提示核对桌面授权条件、重新检测或另存，不自动重试 |
| `UPDATE_LINUX_BUSY` | 系统正在安装，等待结束后重新确认状态，不删除系统锁 |
| `UPDATE_LINUX_APT` | 计划、依赖、审计或系统安装失败。核实旧版完整后才可重试。目标已配置但有后置错误时提示检查并手动重开 |
| `UPDATE_LINUX_STATE` | 交接或系统状态无法确认。优先核对事务与包管理器，不能据此解锁或重新提交 |

上述 126、127 仅用于确定来自认证阶段的结果。助手已经接手时须结合协议及真实事务状态判定，不能把子进程错误误判成用户取消。

## 设备记录移除

`DEVICE_NOT_REVOKED`：HTTP409、retryable=false，目标已重新登录或尚未吊销；刷新设备列表，先按正常流程吊销，不自动反复删除。
