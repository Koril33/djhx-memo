# 数据模型与术语

## 1. 通用类型与限制

- `note_id`、`op_id`、`user_id`、`device_id`、`sync_epoch` 均为 UUID v4，小写规范形式；不从 ID 推导修改顺序。
- `rev`、`seq`、`cursor`、`until` 为非负 64 位整数，HTTP JSON 和查询参数中使用十进制字符串，避免跨语言精度损失；无前导零（零本身除外）。
- `rev=0` 表示客户端尚无服务端版本，服务端实体从 1 开始。每个用户的 `seq` 独立、严格递增；`cursor` 是该用户已经应用的变化位置。
- wire 时间统一为 UTC RFC3339 毫秒字符串，展示时转换本地时区。服务端创建时间为首次接收时间；离线创建的本地时间仅用于同步前展示。时间不参与冲突决策。
- 正文最大 1,048,576 UTF-8 字节，允许空内容；新建纯空白草稿的产品行为见 [product](product-v1.md)。服务端校验正文为合法 UTF-8，不做正文 trim；客户端将 CRLF/CR 转为 LF。
- 设备名称 1～80 个 Unicode 字符；用户名、密码和邀请码约束见 [auth](auth.md)。

术语：note 为笔记；tombstone 为软删除状态；outbox 为持久化待发送操作；shadow 为最后已知权威笔记快照；generation 为本地每次保存递增的代次；epoch 为服务端恢复代次，正常重启保持不变。

## 2. 服务端实体

迁移 009 添加[实例管理](instance-admin.md)的站长、认领、策略、账号限制、任务与审计表。所有跨账号管理投影只取必要的运营元数据，原生及 Web 业务查询保持账号隔离。

| 实体 | 关键字段与约束 |
|---|---|
| users | id；username 唯一；password_hash；created_at；禁止通过客户端传 user_id 选择查询范围 |
| invitations | id；code_hash 唯一；expires_at；used_by/used_at；邀请码仅可成功使用一次，事务中消费 |
| devices | id；user_id；name；token_hash；expires_at；last_seen_at；revoked_at；设备归属不可转移 |
| user_sync_state | user_id 主键；head_seq，分配序号与写入变化处于同一事务 |
| notes | 联合主键 (user_id,id)；content；deleted；rev；seq；created_at；updated_at；conflict 元数据 |
| changes | 联合主键 (user_id,seq)；变更后的完整 Note 快照；追加后不可修改，v1 不裁剪 |
| processed_ops | 联合主键 (user_id,op_id)；规范化请求指纹；完整结果；created_at；v1 不过期 |
| schema_migrations | 版本、校验与应用时间，已发布版本不修改 |

所有业务实体的关联、索引及写入均带账号条件。相同 note ID 可以存在于不同账号，跨账号查询只返回不存在。设备名变化不改变历史冲突记录的来源设备 ID。

完整 Note wire 字段：`id, content, deleted, purged, rev, seq, created_at, updated_at, conflict`。普通笔记 `conflict=null`；冲突副本包含 `source_note_id, source_device_id, source_device_name, source_op_id, reason, detected_at`，reason 取 `stale_edit / stale_delete / edit_after_delete`。元数据由服务端生成并在后续编辑中保留，客户端不能注入或修改。

服务端更新 notes、分配序号、追加 changes、保存 processed_ops 结果必须原子完成。冲突只创建副本时，原笔记 rev/seq 不变，副本 rev=1，消耗一个新 seq。普通删除保留正文，恢复复用原 ID 并增加版本。[彻底删除](permanent-deletion.md)清空当前正文，永久保留标记，禁止恢复旧 ID 或自动生成冲突副本。

服务端和客户端启用 WAL、foreign_keys 和 busy_timeout；可靠性优先，事务使用适当的 FULL 同步持久性配置。具体连接池、锁和超时由技术验证确定，测试必须覆盖写入竞争、磁盘满和事务回滚。WAL 不代替备份。

## 3. 客户端空间与数据库

每个空间独立 SQLite：一个本机空间；每个“规范化服务器 URL + user_id”一个账号空间。不要用用户名作为存储隔离键。URL 去掉末尾斜杠、域名小写，只允许服务器根路径，v1 不支持 API 子路径部署；同一服务器换域名不自动认作同一空间。

| 实体 | 关键字段与约束 |
|---|---|
| notes | id；当前可见 content/deleted；generation；draft_base_rev；本地时间；冲突元数据 |
| note_shadows | id；最后已知的完整权威快照；干净状态下的新编辑以其 rev 为依据 |
| purge_requests | note_id 主键、op_id 唯一、base_rev 可空；待普通删除确认后只绑定一次；随账号数据库隔离 |
| outbox | op_id；note_id；base_rev；content/deleted 不可变快照；frozen_generation；状态；重试信息 |
| sync_state | epoch；cursor；进行中的 until；最近成功时间；需恢复状态 |
| imports | source_profile_id、source_note_id、source_generation 联合唯一；target_note_id；目标账号由数据库本身限定 |
| local_requests | 本地创建请求 ID 唯一；结果 note_id；防止创建成功但 UI 未收到响应时重复建笔记 |
| notes_fts | 可重建搜索索引，与 notes 事务一致；本机空间也提供 |
| schema_migrations | 本地版本与应用时间 |

使用数据根内的 `profiles.json` 登记空间 ID/类型、服务器、账号 ID、展示名和恢复来源；库/附件路径由类型和 ID 派生，不记录绝对路径或密码。当前选中空间、登出状态与设备绑定属于本机设备状态，按数据集和空间隔离；可靠写入与中断恢复详见[存储规范](client-storage.md#5-数据集布局与-json-登记表)。设备 token 存系统凭据库；不可用时仅驻留当前进程，重启需重新登录。不得降级到明文配置文件。Android 使用 Keystore 保护凭据，桌面使用系统凭据服务；具体库在实施时以 ADR 记录。

登记必须与库内空间/服务器/账号归属一致，人工更改 JSON 归属不能激活原库发送；全数据集归档恢复为所有空间分配新 profile_id，旧来源映射与回执仅作保全，不冒充新来源的活动导入记录。具体规则见[存储规范](client-storage.md)。

恢复空间使用独立 profile_id 和文件路径，以原账号、epoch 与保全时间关联；同一账号只激活一个正常同步空间，可以保留多个只读恢复空间，不能覆盖原文件来“重新同步”。

首次未同步编辑记录 draft_base_rev，Pull 更新 shadow 时不修改该基准；冻结操作使用此基准。只有本机自己的前序操作得到正式确认，才能将其后续编辑重定基准到该确认版本。每条笔记最多一个已经发送或可能已被服务端接收的冻结操作；后续输入保存在更高 generation 的 notes 中。未发送快照可合并，已经发送的快照不得修改，重试复用原 op_id。一个空间同一时刻只运行一个同步协调器，前台与后台触发应合并。

本机笔记无 shadow、outbox 和云 cursor。离线新建后又删除、且从未冻结发送的笔记只留本地回收站；恢复后再创建云端操作。曾经发送的创建请求即使响应丢失，也必须先确认原操作，再发送删除，不得当作“从未上传”。

## 4. 迁移与恢复边界

迁移前保全数据库，使用版本化脚本；升级测试包括从上一版本迁移、失败回滚以及备份恢复。旧版本应用发现高于自身支持的 schema 时只读提示升级，不自动降级。

服务器恢复导致 epoch 改变时，不在旧数据库内清空 notes 或 outbox。按[协议恢复规则](sync-protocol.md#6-epoch-与备份恢复)以原 profile ID 保存只读副本，退役原账号目录，再为正常账号空间分配新 ID 全量同步。选中的旧内容以新笔记 ID 显式导入。[客户端历史归档恢复](client-storage.md#9-恢复设备身份与云端边界)另建数据集并重映射全部空间，不触发服务器 epoch 变更。

changes 的完整快照用于可靠增量同步，并不意味着 v1 提供历史版本 UI。v1 不自动清理 changes、processed_ops 或墓碑；观察存储增长，日后裁剪需另立契约。

## 首次引导扩展

[首次引导契约](sync-bootstrap.md)从本机 schema 5 起在账号 SQLite 中单独保存作业绑定、阶段/位置与暂存笔记；暂存中无明文 token，不视为活动 notes/shadow/FTS。活动数据和正式 cursor 的安装在同一个提交内生效。首次引导未增加服务端迁移；服务端私有快照页是有界临时文件，不进入账号表、受支持备份或永久历史。

## 图片附件扩展

- `0006` 追加本机 schema 6。`attachment_objects` 按 profile 保存 digest、确切文件代次、MIME、大小、尺寸。`attachment_insert_receipts` 把插图请求绑定到参数指纹、笔记 ID 和提交代次；对象元数据、笔记与回执同一事务生效。
- `note_attachment_refs` 去重记录活动正文包含的有效 digest，包括普通回收站正文；无引用的笔记不占该表。`note_search` 使用稀疏 `note_projection` 提供 FTS 和精确匹配：完整无附件节点的笔记沿用原文，超出预算的笔记有明确的未完成投影，搜索不回退到它的原文。新增、改写及删除由同一 SQLite 写入的触发器维护三者。
- 5→6 只废弃尚未发布的引导输入，保留资格、绑定、明确暂停/失败及替换预算。正式 cursor、原文、shadow 和冻结 outbox 不改写。升级前完整复制 SQLite 到私有同目录临时文件，核验版本、迁移历史和完整性后原子发布 `before-v6.sqlite`。发现不完整的正式备份时停止升级。重试使用当前源库重新生成恢复点，完成新快照前保留先前副本。从 schema 6 重新打开并继续升级时，按相同规则建立 `before-v7.sqlite`。旧 FTS 只改名退役，不在首次打开事务中回收旧索引页。首开整库备份和旧引导暂存重置不计为有界回填步骤。
- `note_search_backfill` 持久化升级时的 rowid 上界和处理游标，`note_search_early` 标记游标尚未经过、但已由写触发器更新的新投影。回填每事务最多 32 行、4 MiB 原文，不对同一行做重复 FTS 插入；回滚不移动游标。回填期间原文仍可读写，搜索明确返回 `SEARCH_INDEX_NOT_READY`，不展示部分索引或回退到含附件地址的正文。当前后台只推进本机库和选中的可写账号库，恢复空间补建及实际发行升级矩阵仍待验收。

- 0007 追加本机 schema 7，按摘要和方向保存任务、需求代次、重试时间和阻塞状态。
- 0008 追加本机 schema 8 和空间所有权表。按[客户端存储规范](client-storage.md#5-数据集布局与-json-登记表)验证 dataset/profile/kind、账号归属和恢复来源。正常空间位于 `spaces/<profile_id>/`，恢复空间位于 `recovery/<profile_id>/`，均使用 `notes.sqlite` 与 `attachments/`，空间登记和本机设备状态分别使用 JSON。schema 6、7 时的 `*.blobs` 仅为历史布局。
- 服务端 005 建立权威引用索引，包含普通墓碑和冲突副本，彻底删除同事务解除引用。旧正文使用 `attachments-index` 分批补建，未建立的索引不能提供零引用依据。
- 服务端 006 追加[离线定期回收](attachment-auto-gc.md)所需的持久状态，按确切文件代次处理删除意图，不按摘要通配删除。

## 笔记分享

[账号笔记分享](share.md)在服务端图片迁移 `003` 后追加 `004`（schema 4）。分享状态按账号和笔记绑定，签发摘要用于禁止重用已知 token。权威删除同事务失效，公开查询还检查当前 epoch 和墓碑。分享状态不进入账号同步或导出。服务端 `007_share_images.sql` 为 `note_share_states` 追加 `image_grant`，默认 0 保留原链接的文字授权，仅成功创建或轮换的链接获得当前笔记图片授权。

预升级使用服务端 `backup` 和 `check` 时，校验现有版本及迁移校验值，保留源库和备份的 schema，不执行初始化或迁移。附件对象根已经绑定后，数据库单文件备份仍须拒绝，改用成套备份入口。

## 设备记录展示状态

服务端 `008_device_records.sql` 追加 `devices.hidden_at TEXT NULL`，只控制设备列表可见性。登录替换 token 时同事务清除 hidden_at/revoked_at；删除记录保留设备 ID 和所属账号，鉴权继续依吊销和有效期。详见[已吊销设备记录移除](auth.md#已吊销设备记录移除)。该变更不涉及本机 schema。
