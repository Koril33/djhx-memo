# 存储文件、归档与事务

## 1. 格式版本与验证边界

本文细化[客户端存储规范](client-storage.md)。文件格式 `format_version=1`、数据布局 `layout_version=1`、[接口格式](client-storage-api.md)、SQLite schema 和软件发行版本分别演进。统一操作、计划与回执格式属于接口目标，已接入的专用入口按各自契约使用。

[JSON Schema 2020-12](schemas/client-storage-v1.schema.json) 与[正反例](schemas/client-storage-v1.examples.json)用于结构验证。运行时还须核对字节与资源预算、路径和文件身份、唯一性、跨文件归属及事务顺序。通过 Schema 不能授权操作或证明文件安全。依赖见 [ADR-0031](../docs/adr/0031-storage-contract-dependencies.md)，设计复核见[评审记录](../docs/reviews/client-storage-s0-review.md)。

## 2. JSON 编码与解析

所有新文件使用 UTF-8、无 BOM、LF；对象拒绝重复键、未知字段、非法 UTF-8、孤立代理项、NaN/Infinity、根后非空白内容和超过 32 层嵌套。写入两空格缩进、末尾 LF，读取不依赖字段顺序。不执行文件中任何脚本、扩展或远程 `$ref`。

每个持久文件及类型化响应数据根对象有 `document_type` 和整数 `format_version:1`。根 Schema 按类型分派；表中 `$defs` 是该角色的准确结构入口，不能通过另一个角色的 schema 来打开文件。

- UUID 为随机 v4、小写标准形式。除计数外的 ID 不依赖时间。
- 计数、代次、序号、文件字节数使用无前导零的十进制字符串，范围 `0..18446744073709551615`；Schema 的 20 位模式只是预检，必须再次按 u64 校验。
- 时间格式为 UTC `YYYY-MM-DDTHH:mm:ss.SSSZ`；正则之外核对真实日期，不接受闰秒。时间只用于展示、调度和保留，不参与笔记新旧裁决。
- 标签 1–128 个 Unicode 标量、最多 512 UTF-8 字节，不含控制字符。路径/URI 的字符长度与表中 UTF-8 字节上限同时检查，不截断修正。
- 序列化后的意图摘要为 SHA-256：只对版本固定、字段按 ASCII 名排序的已校验对象编码，紧凑 UTF-8、无空白、不转义非 ASCII、不使用浮点数；数组保序。摘要用于回执一致性，不是来源签名。

## 3. 文件角色与权威来源

| 位置 | `$defs` / document_type | 权威内容 |
|---|---|---|
| 数据根 `storage.json` | Storage / storage | 数据集 ID、布局、创建时间、位置代次、退役标识、恢复来源与不可执行原库证据清单 |
| 数据根 `profiles.json` | Profiles / profiles | 空间登记，不含本机选择/设备/秘密 |
| 配置根 `preferences.json` | Preferences / preferences | 所有平台共享的可移植偏好及更新策略 |
| 默认状态根 `bootstrap/context.json` | Context / context | 本机引导上下文、应用/频道身份 |
| 同目录 `locations.json` | Locations / locations | 生效根、活动 dataset、完整数据集位置登记、revision 与 last_operation_id；定位唯一提交权威，Android 仅允许私有内部根 |
| 诊断查询的 datasets 投影（不单独落盘） | Datasets / datasets | 从 locations 派生的只读登记；不能作为另一定位权威 |
| 同目录 `replay-anchor.json` | ReplayAnchor / replay_anchor | 固定最高 sequence/digest 与初始化状态，不随状态根覆盖移动 |
| 固定 bootstrap 的 desktop-update-attempt.json、update-return.json | 桌面单次安装与可选导航凭据 | 各 ≤4 KiB，格式 1，原子写、拒绝链接与未知字段，排除于迁移、同步和备份。尝试绑定应用、上下文、目标版本、SHA-256 与 UUID。导航附数据集、空间、笔记 ID 和创建时间，15 分钟过期。旧版重开、手动启动、失配、撤销均放弃导航。两个文件不授予安装、账号或文件访问权限，Linux 的 dpkg 恢复仍独立生效 |
| 普通状态根 `device-state.json` | DeviceState / device_state | 按数据集隔离的选择、设备绑定和系统凭据引用 |
| 普通状态根 `update-state.json` | UpdateState / update_state | 普通检查/延后/尝试状态及安装会话恢复，不能覆盖固定安全锚 |
| 普通状态根 `backup-jobs.json`、`backup-ledger.json` | BackupJobs、BackupLedger | 本机任务、授权/秘密引用、成功输出身份及轮换范围 |
| 固定 bootstrap 的 `operations/<operation-id>.json` | Transaction / transaction | 统一接口目标，跨目录/手动输出事务与提交恢复证据，不进入用户数据备份 |
| 固定 bootstrap 的 `backup-publication.json` | BackupPublication / backup_publication | 定期任务持有跨进程排他锁时的单个输出回执，嵌入同一 OutputCommit 定义，不含临时能力或秘密 |
| 同目录 `results/<operation-id>.json`、`reports/<operation-id>.json` | OperationReceipt、ValidationReport | 统一接口目标，持久请求回执与只读报告；能力 ID 不作为持久授权 |
| 空间库单行 `storage_identity` 的逻辑投影 | SpaceBinding / space_binding | dataset/profile/kind/server/user、identity_revision、来源绑定；不是另一份可手改 JSON 文件 |
| 归档根 `manifest.json` | BackupManifest / backup_manifest | 文件角色、确切大小/hash、库 schema、缺失对象和备份范围 |

`locations.data` 必须等于 active_dataset_id 对应登记的位置；尚无数据集时为空登记且 data 是待创建默认位置，不能据空登记覆盖已有文件。DeviceState 的 selected_dataset_id 仅为可修复投影，启动必须以 locations 为准。

引导文件只由原生协调器写；普通状态迁移不能把唯一活动位置或安全锚一起移走。定位文件的 revision 和数据集位置代次都是 CAS 条件，修改成功严格递增，不能以旧副本覆盖。重复 dataset/profile/task/backup ID、重复路径、跨上下文引用均拒绝。

### 3.1 数据集与空间

数据集恰有一个 local，正常 account 的规范服务器 URL + user_id 唯一，recovery 可有相同账号的多个只读副本。登记表、库内单行归属及目录派生结果必须一致。本机迁移 [0008](../core/migrations/0008_storage_identity.sql) 追加空间归属表，不重编号既有迁移。

普通空间路径 `spaces/<profile-id>/notes.sqlite`，恢复空间路径 `recovery/<profile-id>/notes.sqlite`，附件在各空间的 `attachments/blob-<object-generation>`。对象代次为 UUID，内容 SHA-256 与库内登记一致；最大 3 MiB，沿用既有图片约束，不在备份时重编码。JSON 不接受用户指定空间相对路径。

归档恢复创建新 dataset/profile UUID，库内元数据通过已审计转换建立，而不是直接改原库字符串。可写 local 仅恢复可见笔记、普通回收站及永久标记等保全数据；清除可执行请求/导入回执，不把旧 local_requests/outbox 当作新请求。账号/原恢复空间转换为 recovery，只读投影不执行任何同步、导入回执或 purge 请求。pending/purged 标记保留其限制，不因转换重新成为可上传/可导出的普通条目。

原始独立数据库快照按内容摘要保存在数据根 `evidence/<sha256>.sqlite`，不作为普通 core 活动库打开；storage.json 的 evidence 记录原 dataset/profile/kind、schema/迁移摘要及保全时间。受控投影的 notes.sqlite 使用新的归属，来源映射保留旧→新关系；原始证据不需要和新归属伪装一致。再次备份须包含已登记 evidence，按摘要去重，不嵌套整个旧归档。证据只读，无可执行旧请求入口；语义检查、资源预算和归档白名单同样适用，不自动回收。

### 3.2 偏好与设备状态

language/theme/time_zone、编辑模式、目录/列表显示及更新策略的默认值依主规范；已知但平台不适用的字段保留、不执行，未知字段拒绝。source=memo/github 时 custom_base_url 必须为空，source=custom 时必需有效 HTTPS 镜像基址。导入偏好不能覆盖位置、设备绑定、安全锚、备份任务或授权。

server URL 按数据模型规范化后比较，不依赖 username；正式持久数据只允许 HTTPS 根地址。HTTP 仅在原生调试开关明确开启且目标是受控回环服务时可由语义层接受，不能从 JSON 启用该开关。Schema 的 URL 模式不构成网络放行。

任务固定 dataset_all 范围，目标/secret_ref/授权和 ledger 不出现在偏好导出。secret_ref 只引用系统服务，不能放入可移植文件或当作秘密本身。删除任务只取消调度、保留现有归档；删除 ledger 不授予基于文件名前缀重建删除权限。达到任务/ledger 限额拒绝新登记，先由用户在范围预览后归档或清理已核验记录，不能悄悄遗忘最后成功副本。

### 3.3 更新安装状态

UpdateState 的 accepted_sequence/digest 只是 anchor 的副本。installer 只登记本应用已验证包及原生创建的会话；Android session/versionCode、兼容安装 URI、回调 UUID 与缓存相对路径均核验归属，Windows 的 Android 字段为空。callback_ids 最多 128，已消费回调移除；外部 JSON 不能授权安装或任意 URI。未知结果先查询系统会话/包状态，不重复提交安装。终态解除缓存引用后才可清理；Linux 的通用 installer 字段仍为空。支持 DEB 更新的原生进程将本次 UUID、原版本、目标版本与 SHA-256 单独写入固定的 `bootstrap/linux-deb-attempt.json`，在加载笔记前结合系统事务与实际 dpkg 状态恢复。该回执随设备保留，排除于迁移和数据备份。root 安装器独立保存防回放锚与提交状态，详见 [DEB 契约](linux-deb-updates.md)。

## 4. ZIP/ZIP64 归档 1

扩展名 `.djhx-backup.zip`。v1 **只写和接受 STORE（method=0）**，不启用 DEFLATE、加密 ZIP、多卷、嵌套归档解析或压缩器插件。ZIP64 可用于大文件/数量；普通 ZIP 在不溢出时可用。每文件 CRC32 和 manifest 的 SHA-256/长度均须通过，STORE 的压缩/展开长度必须一致。

manifest.application_id 是固定产品族 ID `site.djhx.memo`，区别于 Context 中带 debug/验收后缀的安装身份；它用于格式识别，不授予正式包信任或凭据权限。`migrations_sha256` 取已知迁移按正整数 version 升序，逐行编码 `version:checksum\n`（十进制无前导零、checksum 为该迁移既定算法的 64 位小写十六进制、末行也有 LF），对该 UTF-8 字节串计算 SHA-256；不含 applied_at/执行时间。缺号、重复号或与随包迁移校验不符即拒绝，不重编号历史迁移。

根 manifest 恰一份；文件清单与其他普通文件条目逐项对应，不输出/接受独立目录条目。所有路径只用小写 ASCII、安全固定片段与 `/`，UTF-8 标志为 0/1 均不改变 ASCII 含义。禁止归档/条目注释；额外字段只接受合法 ZIP64 字段，拒绝重叠区间、不同本地/中心目录名称、非法 ZIP64 偏移、重复 EOCD、尾部垃圾和不一致 data descriptor。外部属性仅接受普通文件或未指定文件类型，不接受链接、目录、设备或可执行载荷类型。

| 归档路径 | role | 对应关系 |
|---|---|---|
| `data/storage.json` | storage | 一份，profile_id/object_generation 为空 |
| `data/profiles.json` | profiles | 一份，同 dataset ID |
| `data/spaces/<id>/notes.sqlite`、`data/recovery/<id>/notes.sqlite` | database | 每个登记空间恰一份，profile_id 和 schema 项一致 |
| 各空间 `attachments/blob-<generation>` | attachment | profile_id、对象代次、字节 hash 与库登记一致，不收 stage/孤立文件 |
| `data/evidence/<sha256>.sqlite` | evidence_database | 与 storage.evidence 逐项对应，文件名即字节摘要；profile_id/object_generation 为空 |
| `config/preferences.json` | preferences | 可选恰一份，其他配置/状态/秘密均不收 |

任何 SQLite `-wal/-shm/-journal`、锁、迁移前备份、内部事务记录、临时文件或白名单外文件均拒绝。空间快照和原库证据已是独立一致的 SQLite 文件，不在恢复时依赖 sidecar。

### 4.1 验证顺序

1. 原生读句柄提供已知长度；未知长度源先限量复制到私有 seekable 暂存，超过输入预算即终止。
2. 对 ZIP 尾部、EOCD/ZIP64、中心目录大小/数量/偏移及边界做有界预检，**先于 `ZipArchive` 构造和索引分配**；不能等库分配完再检查 len。
3. 限量读取并严格解析 manifest，固定角色/路径/条目映射，核验每条长度、区间及累计预算。所有索引集合受总体元数据预算约束。
4. 流式校验 CRC32、SHA-256 和文件长度到私有暂存；不执行归档中任意路径、SQL、扩展或脚本。
5. 在只读/防御式 SQLite 连接中核验支持的 schema、已知迁移校验、预期表/触发器定义及归属，禁止自动迁移、加载扩展和未知 schema 对象。仅通过完整性检查不足以信任可执行 schema；之后才按本应用已知模板创建新库并转换。
6. 校验附件和引用；缺失清单必须和实际一致。完整备份不能存在缺失或损坏项，不完整快照只供用户显式选择，不能登记为完整成功或用于自动轮换保底。

## 5. age 口令封装 1

加密归档为同一 ZIP 的标准二进制 age v1 封装，扩展名 `.djhx-backup.zip.age`。写入只使用一个 scrypt recipient，`r=8,p=1,logN=16`；读取同样只接受一个 scrypt stanza 且 logN=16，不接收 plugin/SSH/其他 recipient 或 armor。不能因设备慢而自动降低因子；更高因子或另一配置需后续明确的兼容契约。

使用 age 0.13.0 的显式 work_factor/max_work_factor，不能使用随机器估计的默认接受预算。在运行 KDF 前限制头部、参数和内存；主工作区约 64 MiB，任务同时仅一个 KDF。用户口令 12–1024 UTF-8 字节，原样使用，不 trim/归一化；写入需重复确认。错误不暴露口令或密钥，原生秘密回调/系统服务引用不得进入 JSON 请求。

先生成私有 seekable ZIP，再以 64 KiB 块加密；写端必须成功 finish，读端必须验证完整 final chunk 和 EOF 后才承认解密成功。不能只读到 ZIP 中心目录就提前停止认证。解密到私有 seekable 暂存后，重新执行第 4 节的全部验证。

单次 scrypt 不可中断：取消在进入前生效，执行中先登记 cancel_requested，等待该次有界 KDF 返回后放弃结果，不承诺强制杀线程或 1 秒内结束。文件 IO/SQLite 提交也不承诺操作系统阻塞期间硬超时。CPU 软期限只控制返回后是否继续，不作为已完成取消的证据。

## 6. 发行资源预算

下表为 v1 的拒绝上限和调度约束，**不是已实测性能结论**；不能静默截断、忽略条目或降低安全配置通过。超限返回稳定错误并保留活动数据/最近成功输出。将来上调须更新规范、预算与跨端验证。

| 资源 | 上限 / 规则 |
|---|---|
| 普通 JSON | preferences/context/anchor/update-state 64 KiB；profiles/storage/locations 4 MiB；device-state/jobs/ledger 16 MiB；事务 8 MiB；持久回执/报告各 4 MiB；桥接请求/事件各 64 KiB（可信 overview 响应 256 KiB、read_report 响应 4 MiB 为明确例外） |
| JSON 深度/字符串 | 深度 32；路径/SAF URI 4096 UTF-8 字节；URL 2048；标签 512；超限在对应分配前拒绝 |
| 数据集/空间 | 引导登记最多 128 数据集，每集最多 128 空间；证据快照最多 4096；正常账户唯一性单独检查 |
| 归档 | 未加密 ZIP 最大 64 GiB；加密输入额外开销上限 17 MiB（含标签、头部和 nonce 余量）；manifest/中心目录分别最大 32 MiB；文件条目不超过 100000 |
| 单文件 | 空间/证据数据库不超过 8 GiB；附件不超过 3 MiB；其他文件按该角色 JSON 限额；总文件展开字节不超过 64 GiB |
| 归档路径 | 最多 512 ASCII 字节，最多 8 段；角色模板、Windows 名称/ADS/尾点空格和重复项仍须校验 |
| 比率/索引 | STORE 强制 compressed_size=uncompressed_size；不因文件小而放宽；全部 manifest/中心目录/路径集合额外内存合计不超过 96 MiB |
| 流式内存 | 每 IO 块最多 64 KiB；单任务额外内存预算 192 MiB（含 KDF/索引/SQLite）；不得一次读入整个数据库/归档；超预算拒绝且不与图片转换争抢无界内存 |
| SQLite | 单次仅处理一个库，连接缓存不超过 2 MiB，备份每批最多 256 页，busy 等待最多 5 秒后可重试；检查点不改变 FULL 持久性要求 |
| KDF | 头部最多 16 KiB；logN 固定 16；并发 1；单次 30 秒软期限，返回后超期则不发布，不承诺中途抢占 |
| 操作与进度 | 每上下文一个排他存储任务，额外排队最多 2 个；事件每秒最多 10 次，进度不能含正文/文件路径；IO 每块、SQLite 每批检查取消 |
| 计划/句柄 | 计划最多 4 个、10 分钟有效；未使用输入及新发结果能力合计最多 32 个、15 分钟有效；使用后归 job 独占，进程退出失效；验证快照租期 15 分钟，使用期间固定并纳入磁盘预算 |
| 回执/调度 | 完整操作回执最多 10000 项或 90 天；备份任务最多 32 个，成功 ledger 最多 10000 项；超限不自动丢弃仍影响恢复/保留的记录 |
| 暂存磁盘 | 预检分别计算源/暂存/目标所在卷的剩余空间；备份至少独立快照 S + ZIP Z + 64 MiB 元数据余量，加密另计输出 E（同卷并存时求和） |
| 恢复磁盘 | 原输入归档、完整解密 Z、原始证据 S、新投影 P 和目标原数据均不得相互覆盖；同卷至少 Z+S+P+64 MiB，加上原输入已占空间；未知大小按上限预留或拒绝 |

快照源增长可能使预估失效，复制时仍按实际累计量检查，磁盘满要失败而非先删最后成功归档。达到任一限制即拒绝，不要求同时达到所有单项上限的数据必能容纳于总体预算。Android 应在 S4 用参考设备测量 RSS/耗时，再决定是否需要显式更新这组预算。

## 7. 多文件提交与中断恢复

启动参数优先级只解析候选位置；不同于已提交根时先只读预检/用户确认，再走同一 prepare/start 和 locations 提交，不能形成另一个未登记可写会话。

所有改变定位的操作先创建固定 bootstrap 中的 durable transaction；意图摘要、源/目标、expected_locations_revision、完整 proposed_locations 和代次绑定，原子写入每次阶段并同步可用目录。目标只在空且经用户选择的应用子目录中准备，禁止覆盖非本应用目录；源/目标 canonical identity 和拥有权标识先核验。

| 阶段 | 权威副本与允许动作 | 重启恢复 |
|---|---|---|
| prepared | 源活动，目标 staging；flush 后暂停相关工作，持久记录原定位/代次与目标 | locations 未提交该操作则不激活目标；清理仅限登记的 staging，可要求重选失效句柄 |
| validated | 目标独立副本及 hash/库归属核验完成，但源仍权威 | 可安全放弃或继续提交，必须重新核对源未产生新写入/迁移意图未过期 |
| committed | 原子替换并落盘固定 locations.json（revision+1、last_operation_id、所有新根和登记）是唯一定位提交点；事务 phase 随后记账，后台尚未恢复 | 即使事务 phase 仍是 validated，也依 locations 的 operation_id/revision/内容摘要修复为 committed；不得因源可打开而恢复旧定位 |
| reopened | 目标开库/归属再核验通过，尚未开放输入/同步 | 写源退役标记；源失联时引导仍拒绝旧源，显示待补标记 |
| retired/complete | 源只读恢复，开放目标输入和任务 | 只允许目标会话；旧源不能通过另一启动参数重新激活 |
| needs_recovery | 提交点、IO 结果或两侧代次无法证明 | 保全两侧，停止写入/同步并允许导出救援；查询回执而非盲重试 |

顺序固定为：prepared 事务落盘 → 目标及 validated/proposed_locations 落盘 → CAS 替换 locations → 事务 committed → 目标复核/源退役 → 终态回执。不存在单独 datasets.json 更新；locations 中同时提交根和数据集登记。启动先读取 locations，并结合未终结事务校验预期 revision/完整候选内容；旧 revision 证明未提交，新 revision 和 last_operation_id 匹配证明已提交，损坏或不匹配进入 needs_recovery。此前操作未完成恢复前禁止下一个定位提交，不能让 last_operation_id 被覆盖而丢证。普通 prefs/jobs/ledger 各以自己的单文件原子替换及 revision 为提交点，不声称跨多文件原子；恢复时选择导入偏好是定位提交后的独立子步骤，失败报告“数据集已恢复、偏好未导入”，不能撤销数据集或重复导入。

Windows 使用同卷受支持的原子替换及 FlushFileBuffers；不得用不受支持的 REPLACEFILE_WRITE_THROUGH 宣称持久性，也不以先删除旧文件模拟 replace。Unix 同步文件并按能力同步目录。tempfile 只提供暂存设施，不自动完成上述持久化协议。

提交后不能用 cancel 回退已发布身份；若目标首次开库失败，只在可证明其从未开放新写入且可恢复提交记录允许时做一个新的补偿提交，原提交不能抹除。已经新写入或结果未知时只读保全并进入恢复。启动恢复操作幂等，重复恢复不再次生成空间或发送网络请求。

### 7.1 安全锚的写入顺序

检查签名/应用/channel/时效及候选 sequence/digest后，先原子推进固定 anchor 并落盘，再更新可移动状态副本，最后发布候选/安装权限。锚领先但副本落后时只可从锚修复副本；不能以副本覆盖锚。同序号异 digest 一律失败，不用“取最大值”消解；反过来副本领先须重新验证可信目录后推进锚或失败关闭，不能信任任意 JSON。

锚不存在但上下文/副本声称已初始化时，不走新装默认值。用户显式建立全新上下文不承诺保留未知旧基线，仍须验签且先落锚；新装离线可记录 uninitialized（sequence=0、digest/accepted_at为空），笔记可用但更新不可安装，首次成功获取可信目录再进入 ready。清缓存、换数据集或普通状态根迁移不改变安全上下文。

### 7.2 输出发布与 SAF

Transaction.output 持久保存 backup_id/task_id/dataset_id、实际 Native/SAF target、provider_identity、长度、archive/manifest SHA-256、完整性及 created/writing/verified/published/ledger_recorded 阶段。输出 URI 在写首字节前登记，最终长度/摘要在发布前登记，不以失效的 capability ID 恢复。输出发布与定位提交是两类不同提交点。定期任务使用固定引导目录的 BackupPublication 输出回执。原生层拿到新输出身份后、写首字节前登记精确长度、归档及清单摘要和已授权目录身份。恢复仍需原生授权重验同一输出，认证、长度和摘要均对应后才能补记 published 和 ledger。未能证明的输出保留回执等待用户处理，不自动另建或删除。

普通文件先写独立临时输出、finish/同步和读回核验，再以不覆盖用户文件的方式发布；不支持可靠无覆盖发布的目标，用唯一新文件名并核对文件身份。SAF 以能力描述的创建/写入/关闭/读回协议发布，新 URI 只在完整核验后登记到 ledger。取消或进程终止留下的 URI 不能当成功输出，清理前重验归属且不得替换上一成功文件。

已成功发布、尚未写 ledger 时发生中断，要通过持久 transaction 的 backup_id、目标身份、长度和摘要恢复登记；不能重新生成另一份并删除原成功文件。published 是完整输出读回核验后持久落盘的发布回执，ledger 之后幂等按 backup_id 登记。若物理输出已完成但发布回执未落盘，重启按已登记 URI/提供者身份/期望长度/hash 重新核验后补回执；无法证明则 needs_recovery，既不认成功也不另建替代输出。创建 URI 后尚未来得及登记的崩溃最多留下未确认空文件，不取得清理未知用户文件的权限。若目标提供者不支持必要的读回/清理操作，手动可明确保留“不完整输出”，定期任务不得伪装完成。

### 7.3 回执、报告与已验证恢复源

首次副作用前 results 回执绑定 request_id、plan_id、confirmation_digest 与意图 hash。持久 status 中 output/report/validation capability 一律为空；真实结果保存 OutputCommit、报告相对路径及 verified_artifact（相对固定 bootstrap 的 verified/<operation-id>/archive.zip、ZIP/manifest hash、长度和到期时间）。原生查询重新核验所有权/权限后只发新的只读能力；未知授权/过期私有快照要求重选或重新验证，不重放任务。报告仅列元数据和缺失清单，不含正文。

恢复必须先完成独立 validate_backup 工作，认证到 EOF，生成固定私有不可变 ZIP 和完整报告，再发 verified_archive 能力。prepare restore 绑定该快照摘要、报告完整性/空间、用户选择的偏好及 activate/新目标，展示后确认；start 只读取被固定的同一私有快照，不重新打开可能被用户替换的外部源。部分报告截断不允许隐藏 missing_count 或把 incomplete 说成完整，用户须明确确认不完整恢复。快照到期/退出进程后旧能力失效；可用私有文件也须重新核验摘要及权限后才可新授予，否则重做 validate。快照受限清理只处理本操作登记文件，活动恢复持有期间不可清理。

## 8. 更新镜像传输约束

默认 memo 和 GitHub 沿既有来源；custom 只接受用户在可信设置中选择的 HTTPS 基址：无 userinfo、query、fragment，使用 IDNA 规范主机和有效端口，路径由标准 URL 库拼接固定 `v<version>/<产品文件名>`。拒绝 `.`/`..`、编码分隔符、控制字符与 scheme-relative URL；不从目录的任意字段拼接目标路径。镜像请求不发账号 token/cookie，不复用账号 HTTP 客户端，不跟随镜像重定向。

签名目录、应用 ID、包大小/摘要/平台/签名/撤回检查不变；新配置不接受任意 feed URL、公钥或路径。GitHub 原源仅沿现有受限资产主机跳转；“镜像可达”不表示包可信。正式 DEB 使用独立的签名目标绑定包摘要和大小。其他安装渠道可以打开浏览器手动下载。[Linux DEB 更新](linux-deb-updates.md)

## 声明式验证

开发期离线校验 Schema 和[契约样例](schemas/client-storage-v1.examples.json)。日期、URI、重复键、u64、跨文件映射和文件摘要还须按本文规则核验。校验器不联网解析引用，也不假设 `format` 一定会被执行。平台原子性、故障注入、内存和 KDF 预算、age 互操作及三端恢复需要单独的[运行验收](client-storage.md#11-验收与实施门槛)。
