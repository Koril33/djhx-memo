# 存储操作与错误

## 1. 状态和权限边界

本文规定原生存储操作的权限边界和统一接口目标。格式与校验遵循[存储格式](client-storage-s0.md)与 [JSON Schema](schemas/client-storage-v1.schema.json)。下文的 `StorageService`、`storage_invoke`、通用能力 ID、操作计划及回执查询仍是待实施接口，不可据此调用或宣称已完成验收。

已接入的原生入口各自限定用途。桌面通过 [Tauri 专用命令](../desktop/src-tauri/src/main.rs)访问偏好、存储总览、目录切换、清单、归档和备份任务。Android 由 Activity 持有系统选择器，通过 UniFFI 使用共享 core。偏好导入预检、确认和替换绑定同一份输入快照；归档恢复使用[一次性原生验证句柄](../core/src/native_backup.rs)。这些入口不授予任意文件读写权限，也不要求现有调用方发送下述统一请求信封。

统一接口要求原生层构造 `StorageService(paths, platform_io, credentials, backup_secrets)`，各组件职责如下。

- `StoragePaths` 含解析后的 data/config/state/cache 根及固定 bootstrap 根，均为原生 PathBuf/平台等价类型，不从笔记、网页 URL 或普通 JSON 构造器读取。
- `PlatformIo` 提供位置选择/高级路径输入确认、能力创建、限量读写/关闭/同步、原子发布、空间查询及持久授权核验。Android URI 不强转成磁盘路径。
- `CredentialStore` 与 `BackupSecrets` 按应用/context/dataset/profile/task 隔离；秘密只通过原生回调或系统服务取用，接口不向前端返回 token、备份口令或系统密钥。
- core 持有排他协调门闩、事务及业务规则；平台异步工作线程执行 IO/KDF。桌面主线程、Android Main 和 WebView 不承担大文件/同步数据库工作。

目标 Tauri 命令 `storage_invoke(request_json)` 只向可信本地设置视图授权；Android 调用同一 StorageService/UniFFI 等价方法。成功信封固定为 `{ok:true,data:<类型化对象>}`，失败信封见第 7 节。它不进入通用 Markdown/图片协议，不接受来自 Web 客户端的本机文件请求。现有 `core_invoke` 的笔记接口不因此变成任意文件操作接口。

## 2. 原生位置与秘密能力

`pick_location(purpose, role)` 或可信高级设置中的 `confirm_native_path(path, role)` 经原生处理后返回 `{capability_id, role, display_name, expires_at, capabilities}`。角色为 source_file、new_output_file、output_directory、data_root、config_root、state_root、cache_root。界面可以显示受控实际位置，但之后操作只提交 capability_id，不提交描述器/文件句柄数字/任意 URL 来替代授权。

能力绑定进程、调用窗口/Activity、引导上下文、用途、已解析目标与提供者身份。最多 32 个未使用能力，15 分钟到期；操作启动后输入能力由 job 独占并在终态释放。结果另发 output_read/report_read/verified_archive 三种只读能力，合计同受 32 个和 15 分钟限制；不能将已消费输入能力作为结果返回。进程退出、用户撤权、目标身份变化或文档提供者失效后必须重新选择；持久 SAF 授权可重新建立原生能力，但不会使旧进程 capability_id 继续有效。

`capture_backup_secret(purpose, task_id?) -> SecretCapability` 由原生保密输入或已授权系统凭据引用生成，仅供对应备份/验证/恢复任务使用。ID 不是可持久复用的口令，不允许从通用 JSON 传入口令字符串。原生确认口令长度、重复输入和秘密引用分组；不得把能力 ID 当作可转交给第三方的永久授权。

原生方法的桥接签名固定为 `storage_overview(cursor?)`、`storage_pick_location(purpose,role)`、`storage_confirm_native_path(path,role,purpose)`、`storage_capture_backup_secret(purpose,task_id?)`、`storage_invoke(request_json)`、`storage_read_report(capability_id)`、`storage_open_output(capability_id)` 与 `storage_subscribe(operation_id,callback)`。purpose 使用本文 intent.kind，role 不能越过该用途；verified_archive/report_read/output_read 不能由 picker 自行授予。read_report 返回 ValidationReport 成功信封，上限 4 MiB，不执行任意路径读取；open_output 仅交给原生文件查看/分享入口，返回当前 OperationStatus，不向 WebView 传文件正文。overview 上限 256 KiB；其余请求/响应/事件 64 KiB。秘密捕获方法返回 SecretCapability 成功信封，仅有 capability_id/purpose/expires_at 元数据，取消以统一失败信封表示，不返回明文。

## 3. 查询与计划

`overview(cursor?) -> StorageOverview`：返回格式版本、context_id、locations_revision、selection_revision、当前 dataset/profile、各根实际位置/生效来源/可读写性/占用（未知为 null）、活动/退役数据集摘要、备份状态及更新安全状态。datasets 每页最多 16 项并受 256 KiB 响应字节预算，返回 datasets_total 与 datasets_next_cursor（末页为空）；不得截断路径。cursor 为原生随机 UUID，绑定 context/locations revision/顺序偏移，15 分钟内有效，revision 改变返回 CONTEXT_CHANGED，过期返回 PLAN_EXPIRED。按 dataset_id 排序，后续页保留相同总览字段，jobs 最多 32 项无需分页；任何合法登记均可逐页访问。凭据只返回服务/是否保存，不含秘密。详细路径仅在可信设置响应内，不进入日志/进度事件。

带副作用的操作必须先 `prepare`，再 `start`；准备只做有界预检与进程内计划登记（不跨进程恢复），不修改活动数据或覆盖用户输出。大归档完整校验发生在 validate_backup 的 start 工作任务，不在准备阶段冻结编辑。恢复本身必须先持有完整验证所得的 verified_archive 能力；不能用“先确认、再验证并自动激活”绕过内容预览。准备结果是 Plan：

```text
plan_id, request_id, context,
kind, confirmation_digest, expires_at,
estimated_input_bytes?, estimated_temporary_bytes?,
warnings[], requires_confirmation
```

context 包含 context_id、dataset_id（无数据时可空）、selection_revision、locations_revision。计划最多 4 个、10 分钟有效，绑定目标能力和归一化意图；未知大小显式为空且以资源上限预检，不能显示成零。用户确认内容、目标或范围改变后必须重新 prepare。

## 4. 请求与操作范围

所有请求有 `document_type:operation_request`、`format_version:1`、UUID request_id。prepare 请求带 context 和 intent；start 带 plan_id、同一 request_id、confirmation_digest；status/cancel 带 operation_id，lookup 带 original_request_id（查询请求自身的 request_id 不改变原操作身份）。字段全部由结构 Schema 限定，不接受自由扩展参数。

| intent.kind | parameters | 行为与结果 |
|---|---|---|
| create_dataset | destination_capability | 在空的应用子目录创建 storage/profiles/local 库，返回新 dataset_id；不把已有文件当新装 |
| open_dataset | source_capability | 只读核验；本机可信活动位置可切换，陌生/退役来源返回 UNTRUSTED_COPY 和恢复入口，不续发旧操作 |
| relocate_dataset | destination_capability | 按 context 锚迁移当前数据集，保留数据/设备身份，提交新位置代次并退役源 |
| relocate_root | root=config/state/cache、destination_capability | 配置/普通状态安全迁移；固定 bootstrap 不移动，状态迁移先验证安全锚，缓存可取消重建 |
| backup | destination_capability、include_preferences、allow_incomplete、encryption、secret_capability | 当前数据集一致快照，完整/不完整结果明确；秘密能力与加密方式必须一致 |
| validate_backup | source_capability、secret_capability | 完整认证/归档/schema/附件核验，返回范围/完整性报告能力及绑定完整 ZIP/manifest 摘要的 validation_capability，不创建活动库 |
| restore | validation_capability、destination_capability、include_preferences、activate | 仅消费已验证不可变快照；prepare 展示报告、完整性、偏好选择、新目标及是否激活并绑定摘要，确认后创建新数据集/空间 UUID 与只读证据；activate 前再次核对当前上下文 |
| export_preferences | destination_capability | 仅输出可移植偏好，不带设备定位/秘密 |
| import_preferences | source_capability | 严格验证后原子替换配置，保持原失败副本与安全状态 |
| clear_cache | categories[] | updates/thumbnails/webview/stale_temporary 的去重子集；只清已登记且未被使用的应用缓存，不跟随链接 |
| backup_job_save | job、target_capability、secret_capability | 创建/修改设备任务，task/dataset/scope 一致，能力与持久授权已验证；job JSON 不可自行声明拥有一个未知 URI |
| backup_job_delete | task_id | 删除本机调度，不删除归档/ledger或秘密；任务无正在提交操作，否则先停止或返回 BUSY |
| credentials_clear | group、scope=one/all、profile_id、task_id | one+login 要求 profile_id 非空、task_id 为空；one+backup_secret 相反；all 两者为空。范围仅当前 context/dataset 的该组秘密，独立原生确认，不清其他组或数据集 |

新建/更改目标时 target_capability 非空；未更改且已有有效持久授权时可空。新建/更改保存口令时 secret_capability 非空；原生分配并核对 secret_ref，前端不能伪造引用。清除正在使用的秘密返回 BUSY；清除口令不删除任务/归档，下次加密任务等待重新授权。

备份任务编辑时，job.target 必须与本次原生选择/既有持久授权对应，不能仅凭可读 JSON 字段获取系统访问权限。外部手工编辑设备状态触发重新预检，不能使调度器越权写文件。对非当前活动数据集不偷偷切换执行排他任务。

手动 `backup` 使用 `new_output_file` 能力；`backup_job_save` 保存可持久重验的 `output_directory` 授权。工作器从绑定目录创建独立输出文件，其实际文件身份与任务目录身份分别核验。`validate_backup` 的 `source_capability` 指归档文件，`open_dataset` 的同名字段指 `data_root` 目录能力。`relocate_root` 的目标角色须匹配对应根。Android 恢复的目标能力由原生层提供，仅绑定本机私有恢复位置，外部 SAF 只授权读取归档或写用户输出。

存储清单是 `overview` 的脱敏报告出口，走可信设置和平台原生文件选择及交付，不是可恢复数据备份。Markdown/附件继续使用[笔记桥接和导出契约](core-bridge.md)，安装包另存走更新器的已验证包出口。新增桥接前须在相应阶段补齐具体签名和受限输出权限。前端不因读取总览获得任意文件读取或写入权限。

## 5. 幂等、进度和结果

1. prepare 的相同 request_id/相同意图在有效期内返回同一计划；不同意图返回 REQUEST_REUSED。start 在任何副作用之前持久登记 request_id→operation_id、计划摘要和事务；重复 start 只能返回同一操作，不再复制/恢复/发布。
2. 重复 start **先按 request_id 查持久回执**：若原 plan_id/confirmation_digest 匹配，返回同一操作（即使计划到期或进程重启）；不匹配返回 REQUEST_REUSED。只有未登记请求才查计划有效期并重验 context CAS、能力、所有权、预算及计划摘要，不以“此前预检成功”代替实时条件。过期/重启失效计划不能自动重建并继续 start。
3. 状态与回执按 operation_id 查询，返回 OperationStatus：kind、phase、commit_state、cancelable/cancel_requested、递增 progress_seq、bytes_done/bytes_total，以及可空 result/error。UI 丢弃旧进度序号；读取 100% 不是成功，只有 complete 回执才表示已发布且核验/登记完成。
4. result 含 dataset_id/backup_id/completeness/output_capability/report_capability/validation_capability 的适用字段，其余为空。详细验证信息通过 `storage_read_report` 的只读 report 能力（JSON）读取，最多 4 MiB，结构固定为范围/空间/schema/计数/缺失列表及截断标记，不含正文或秘密；此报告不是可恢复归档。
5. 完整终态回执保留 90 天或 10000 项，先清理不再被活动事务、数据集位置或输出恢复引用的旧终态记录；不能为了限额删除恢复依据。达到上限而无可回收项返回 RECORD_LIMIT。过期查询返回 RESULT_UNKNOWN，不启动新操作；UI 重新读取实际状态并让用户建立新计划，不能把未知结果解释成未提交后盲重试。
结果/报告能力过期或重启后，status/lookup 在核验私有回执、输出身份/权限后可新发只读能力，持久回执内所有能力字段为空；历史成功不因当前目标离线变失败，相关能力为空并提示重新授权。verified_archive 仅在对应私有快照仍有效且摘要/权限重验通过时重发，否则重新验证外部源。

6. 工作器重启先恢复固定事务，再开放常规写入/WorkManager；无法恢复时仍启动只读救援 UI 并说明离线/缺权，不无限阻塞界面；正在执行操作的原生能力不跨进程复活。提交前无法重新取得资源可安全终止并保留已知 staging；提交后按持久操作记录核验结果，不重新执行数据导入或网络请求。

`subscribe(operation_id, callback)` 是原生观察接口，事件与 OperationStatus 同一结构，最多 10 Hz；断开订阅不取消工作。每上下文最多一个排他任务、排队最多 2 个；其他请求 BUSY。普通编辑只在确有必要的一致快照/切换阶段短暂停止，并保留原有 flush/IME/救援机制。

## 6. 取消与提交

`cancel` 幂等地返回最新状态；进入不可回退提交点后 cancelable=false，取消不能使成功变成“未执行”。提交前取消要终止后续工作并只清理该操作拥有的暂存，得到 canceled 回执后才能告诉用户已取消。请求超时不代表任务已停止。

commit_state 为 not_committed、committed、unknown。目录切换只以固定 locations.json 原子提交为准，不以 Transaction.phase 或 datasets 查询投影判断；归档输出以完成认证、关闭/读回核验及 Transaction.output 的持久 published 回执为准。已发布但 ledger 未完成的操作查询/重启先补登记，不生成第二份输出。不能确定发布或定位状态时 needs_recovery，保全现场，不以重试覆盖。

IO 每 64 KiB、SQLite 每 256 页批次检查取消；KDF 是有界但不可中断的单次调用，执行中只能记录请求，返回后放弃发布。超出软期限、提供者卡顿或 fsync 阻塞不承诺强制中止。状态页必须区别“正在取消”和“已取消”。

## 7. 稳定错误

新接口的失败信封保持 `ok:false,error`，error 含 code、message_key、retryable、operation_id（可空）、phase、commit_state；不能输出原始异常、正文、秘密、绝对路径或任意 URI。可信设置可另查受控位置用于救援。操作错误同时写入其终态，status 查询本身成功不表示原操作成功。

下表 code 均带前缀 `STORAGE_`；已有更新器的 `UPDATE_STORAGE` 继续表示防回放存储失败，不重定义已有业务错误。

| 后缀 | 含义 | retryable |
|---|---|---|
| FORMAT_INVALID / VERSION_UNSUPPORTED | JSON/归档结构或格式版本不支持 | false |
| LIMIT_EXCEEDED / KDF_LIMIT / RECORD_LIMIT | 资源、KDF或可保留记录超限，不降级/截断 | false |
| PATH_UNSAFE / OWNERSHIP_MISMATCH / UNTRUSTED_COPY | 路径/归属/可信位置不满足，需重新选择或恢复 | false |
| PERMISSION_DENIED / TARGET_UNAVAILABLE / NO_SPACE | 权限、撤权/离线、磁盘不足，解决环境问题后可新计划 | true |
| TARGET_EXISTS | 目标不空或已存在用户文件，不覆盖 | false |
| CAPABILITY_EXPIRED / PLAN_EXPIRED / CONTEXT_CHANGED | 能力、计划或选择/定位锚过期，重新预检 | false |
| REQUEST_REUSED | 相同请求身份对应不同意图 | false |
| BUSY | 排他门闩/队列已满或库 busy 超限，可稍后重试 | true |
| CANCELED | 已确认提交前取消 | false |
| RESULT_UNKNOWN / RECOVERY_REQUIRED | 结果或权威副本未知；先查询/恢复，不自动重复副作用 | false |
| INCOMPLETE / CORRUPT_ARCHIVE / SCHEMA_UNSUPPORTED | 缺失数据、认证后归档损坏、库 schema 不受支持 | false |
| SECRET_REQUIRED / AUTH_FAILED | 缺少秘密能力或口令/密文认证失败，不区分具体密码细节 | false |
| POLICY_UNSUPPORTED | 提供者不支持所选持久授权/保留/读回策略 | false |
| TIMEOUT | 软期限超出且已能确定提交前终止；未知提交结果不能用此码 | true |

retryable 只说明条件可恢复，不授予自动重发副作用；提交状态未知始终先查询同一 operation_id。稳定错误新增、改义和接口签名变更须同批更新本表、Schema、桥接和有效测试。

## 8. 接口验收

必须在后续实现验证：重复 start/响应丢失、取消跨提交点、崩溃后查询、不可信复制库、前端伪造能力、SAF 撤权/重启、KDF 不可中断、未知结果及记录限额。S0 的 schema/示例检查不冒充这些运行测试。
