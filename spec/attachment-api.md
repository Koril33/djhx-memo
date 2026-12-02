# 图片附件 HTTP 契约

状态：0.2.10 候选契约。附件默认关闭，启动入口见[运维说明](../docs/image-attachments-offline-operations.md)。基线为 `v0.2.9`、core 0.2.4、服务端 0.1.5、同步协议 2。本文定义目标账号附件接口。客户端存储、引用索引与清理的一致性见 [附件规范](attachments.md)。机器可读接口见 [OpenAPI](openapi.yaml)。

## 1. 能力与认证

- 复用 0.2.9 `GET /v1/sync/status` 的可选 `capabilities` 字符串数组。服务端从同一处按当前已认证账号组合、去重：可无任何能力、仅广告 `bootstrap_snapshot_v1`、仅广告 `attachments_v1`，或同时广告两项；不得后一项覆盖前一项。两项开关独立。暂停上传时继续广告附件能力；全面撤回时不再广告。
- 0.2.10 客户端仅在身份、协议与 epoch 核对成功且看到 `attachments_v1` 后调用附件接口。缺字段、空数组或无此能力均表示附件未开放，不探测路由。忽略未知能力；类型错误不是确认未开放。登录注册响应、`protocol_version=2`、Note、Push/Pull 与 SSE 的格式及语义保持，此决定不承诺支持旧客户端。只暂停上传时仍可读取、校验、导出已有云端附件，是否接收新上传由 `limits.uploads_enabled` 表达。
- 所有附件端点使用现有 TLS、Bearer 认证、请求 ID 和账号隔离。目录、数据库和配额主体一律由已认证设备的 `user_id` 推导。URL、参数、请求正文均不接受 `space_id`、`user_id`、用户名或文件路径。设备换名、客户端切换显示名称均不改变归属。
- 每个请求包含且只包含一个 `X-Memo-Protocol: 2` 和一个 `X-Memo-Epoch: <当前 epoch>`。epoch 是小写规范 UUID v4，来自本轮有效的 `sync/status`。先验证认证，再检查协议、epoch 与端点可用性。缺失或格式不合法的 epoch 返回 `400 INVALID_REQUEST`，合法但不匹配返回 `409 SYNC_EPOCH_MISMATCH`。成功响应回显 `X-Memo-Epoch`。出现 409 时通过现有协商与恢复流程读取新状态，不能仅替换头后重放旧任务。恢复不得在旧实例仍服务时切换数据库或 epoch。参见 [同步协议](sync-protocol.md#6-epoch-与备份恢复) 与 [认证规范](auth.md)。
- 客户端任务绑定规范化服务器 URL、账号、`profile_id`、设备、实际会话及 epoch。发请求、提交结果、处理过期凭据前复核绑定。离线保存和新空间首次下载笔记不等待附件传输。退出、换号、重登或恢复后到达的旧响应不能更新其他空间、清除新凭据或替旧任务换账号。
- 服务端对 PUT 发布、PUT 幂等命中及 GC 的每次写入，在线性化的存储事务中重新验证实际使用的设备凭据、epoch 和能力开关。失效后丢弃当前操作的临时数据。GET/HEAD/exists 及显式附件导出按授权范围固定对应代次；成功响应开始前重新确认凭据、epoch 与能力仍有效，不能借存在性、配额、状态码或响应内容查询其他账号的对象。不承诺撤回已经发送的字节。未向该账号开放的附件接口与不存在的资源均返回 `404 NOT_FOUND`。

## 2. 路径、标识与通用编解码

| 操作 | 路径 | 成功响应 |
| --- | --- | --- |
| PUT | `/v1/attachments/sha256/{digest}` | 201 新增或补齐已缺失的对象，200 已存在。返回相同结构的元数据 |
| GET | `/v1/attachments/sha256/{digest}` | 200，完整二进制及元数据头 |
| HEAD | `/v1/attachments/sha256/{digest}` | 200，与 GET 相同的元数据头，空正文 |
| POST | `/v1/attachments/exists` | 200，本账号可用 digest 子集 |
| GET | `/v1/attachments/limits` | 200，本账号有效限制、用量与开关 |
| POST | `/v1/attachments/gc` | 200，预览候选或已回收的数量及字节数 |

`digest` 严格匹配整个 `[0-9a-f]{64}`，是传输的最终图片字节串的 SHA-256，不含 `sha256:` 前缀。唯一键为 `(user_id, digest)`，跨账号不复用，也不透露是否相同。路径只接受表中固定字面段及规范 digest，拒绝编码替代、额外路径段和查询参数。只靠该 digest 或附件 URI 无法访问资源。

通用请求／响应约定沿用 [HTTP 与 SSE 说明](api.md#1-通用约定)。JSON 请求使用 UTF-8 和 `Content-Type: application/json`，只接受下文明列字段；拒绝重复键、未知字段、类型错误及对象末尾多余内容。JSON 请求上限 64 KiB，读取时强制上限。响应可增加明确的可选字段。字节数、尺寸、计数及秒数使用 JSON 非负整数，范围限于可精确表示的 `0..9007199254740991`，字段的更小上限从各节。正文同步中的序号与版本仍使用现有十进制字符串。

附件响应，包括 `limits`、`exists`、HEAD 和错误，均使用 `Cache-Control: no-store`、`X-Content-Type-Options: nosniff` 及 `X-Request-ID`。代理不得公开缓存、转码或压缩图片响应。允许客户端按本地空间与已验证的 digest 维护专用缓存，仍须遵守会话、epoch 和恢复边界。GET/HEAD 忽略 `Range` 和 `If-Range`，不返回 206。条件读取不在本契约内，带 `If-Match`、`If-None-Match`、`If-Modified-Since` 或 `If-Unmodified-Since` 的附件读取以 `400 INVALID_REQUEST` 拒绝，不提供 ETag 或 304。其余约束依 [HTTP 语义](https://www.rfc-editor.org/rfc/rfc9110.html)。

## 3. 上传

### 3.1 请求和结果

PUT 正文是原始 JPEG 或 PNG 字节。要求单个 `Content-Length`，长度大于 0，`Content-Type` 必须为无参数的 `image/jpeg` 或 `image/png`；不用 JSON、multipart、Base64、HTTP 内容编码或 HTTP/1.1 chunked。服务端须按合法 HTTP 消息分帧处理，拒绝歧义分帧、非法或重复长度，不按声明长度直接分配内存。有效请求只在文件已成功发布可读后确认。

201 与 200 的 JSON 形状相同。

```json
{
  "digest": "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad",
  "mime": "image/jpeg",
  "size": 181204,
  "width": 1600,
  "height": 1200
}
```

示例中摘要仅展示字段格式。`size` 是对象实际长度，`width` 与 `height` 是编码后尺寸，均从已经验证的对象取得。服务端不接收调用方提供的尺寸或本机路径。客户端核对返回 digest、MIME、长度与发送数据一致后才确认上传；尺寸由经过验证的图片决定，不用正文 `w/h` 替代。

### 3.2 处理和幂等

1. 验证身份、能力、协议、epoch、写入开关、路径和请求头。写入暂停返回 `ATTACHMENTS_DISABLED`，对重复 PUT 同样适用；GET/HEAD/exists/limits 仍可用。
2. 预检硬上限、单文件限制、发布所需额度与在途预算。若已有有效的同 digest 对象且 MIME、长度一致，不受新增对象的逻辑额度和较低的部署上传上限影响，仍受 3 MiB 硬上限、流量、时间和在途预算约束；声明与已验证的元数据冲突则拒绝。记录存在但文件缺失、不可读或有已知异常的，不当作幂等命中。失败若在读取正文前返回，实际部署必须正确结束未读请求，不能把剩余字节解释为下一条请求。
3. **首版不做提前成功的 PUT。** 所有可能成功的请求都完整有界接收，计算实际长度和 SHA-256，核对声明和图片结构；必要时写暂存，不持 SQL 写锁。拒绝超限、截断、超时或取消，释放临时资源。重复传输会有至多一个合法对象大小的额外请求体；结果未知先用 HEAD 或批量 exists 核对，避免常态重传。以简化反代和客户端对成功的解释换取这项有界开销。
4. 从已验证的字节读取尺寸。在线性化发布点复核写入开关、当前设备会话、epoch、账号已用量、全局上限、可写空间与该对象当前状态。另一个请求已经成功发布同一有效对象时返回 200。本请求不能替换成功方的对象或多扣用量。否则按当前有效的上传限制发布字节及元数据，并根据本账号当前引用确定孤儿时间，与同期笔记写入、导出和 GC 保持一致。补齐缺失对象时按发布前后用量差额计费，元数据已记账的字节不能重复扣减。存储失败保留先前仍有效的对象，不留下可被确认的半成品。
5. 重试复用原来相同的 digest 和同一批字节。上传结果未知时，客户端可在相同身份、空间与 epoch 下先 HEAD，再以相同字节重试。服务器无需为附件另发 operation ID。单独上传不增加笔记 `head_seq`，不会自行产生笔记变更记录。

### 3.3 输出字节与服务端验证

客户端在上传前按附件处理管线完整解码、正确确定方向及色彩、重新编码，再对最终输出取摘要。服务端拒绝超出 3 MiB 的编码数据，检查每边正整数且长边不超过 2048、像素总数不超过 `2048 × 2048`。检查使用有界整数与长度算术，不根据文件声称的尺寸进行无界分配。包络扫描最多处理 65,536 个 PNG 块或 JPEG 段，JPEG 至多 64 次扫描。签名和结构须与声明 MIME 一致。服务端检查**完整结构外壳**，包括下列白名单和到达正常结束符后的实际 EOF。

| 格式 | 输出结构约束 |
| --- | --- |
| JPEG | 唯一 `SOI` 开始，紧随可选的标准 JFIF `APP0`，只含固定字段且无缩略图或 `JFXX`。仅接受 8 位、单帧的 baseline (`SOF0`) 或 progressive (`SOF2`) JPEG，组件为灰阶或三组件 JFIF 兼容颜色（按 `1` 或 `1,2,3` 编号），使用 8 位量化表。允许对应的 `DQT`、`DHT`、`DRI`、`SOS`、扫描内字节填充与重启标记。检查段长、帧头及扫描标记的边界。唯一 `EOI` 结束，无尾随字节或第二帧。拒绝其余 `APPn`、`COM`、EXIF、ICC、XMP、IPTC、MPO 附加图及附加视频。 |
| PNG | 签名后唯一 `IHDR`，有连续 `IDAT`，唯一空 `IEND` 正常结束。检查所有块长度、顺序和 CRC，无尾随字节。仅接受符合 PNG 结构的 `PLTE`、`tRNS` 及 `sRGB` 色彩标记。允许合法的 `gAMA`、`cHRM` 与标准 sRGB 参数一致，不接受可互相矛盾的色彩声明。拒绝 `acTL`、`fcTL`、`fdAT`（任何位置）、`eXIf`、`iCCP`、文本与其他非白名单块。 |

这里保留结构、透明度和受限色彩标记。服务端不做完整像素解码，也不声称验证了熵编码流或像素内容中的全部信息。下载方始终按不可信数据处理，验证 SHA-256、实际长度、MIME、编码尺寸并限量解码。允许的结构须用客户端真实编码产物及负面样本共同验收。格式依据 [JPEG 标准](https://www.itu.int/rec/T-REC-T.81/en)、[JFIF](https://ijg.org/files/jfif3.pdf) 和 [PNG 标准](https://www.w3.org/TR/png-3/)。

## 4. 读取与存在性核对

GET 和 HEAD 使用相同账号范围与存在性定义，只返回当前已发布、可读且无已知完整性异常的对象。存在性核对可以使用成功发布时记录的验证结果与当前对象状态，无需每次对整个对象重新做像素解码或对批量对象重新计算全部摘要。存储断开、临时读取失败与确认对象缺失要区分，暂时无法确认时返回可重试服务端错误。对确认缺失、非法引用和跨账号访问不给出归属线索。校验读到的元数据与已取得的文件实例，避免与回收或重新上传交错时读到不同文件。

成功元数据头为 `Content-Type`（对象 MIME）、`Content-Length`（实际完整字节数）、`X-Attachment-Width` 与 `X-Attachment-Height`（十进制整数）。GET 返回原始完整对象字节，HEAD 仅返回这些头。附件读取不受账号上传配额、上传开关或写入熔断限制。没有元数据记录的 `remote_only` 可直接 GET，从响应取得预期长度与尺寸，也可提前 HEAD。客户端独立执行 3 MiB 上限与有效像素上限，不只相信服务器头，核对实际数据，提交文件前不能用引用尺寸声明确认完整性。

`POST /v1/attachments/exists` 接收如下 JSON。数组最多 500 个，允许空数组。不接受重复 digest、非法 digest 或其他字段。服务端返回当前账号中可读的 digest，保持它们在输入中的相对顺序。

```json
{"digests":["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"]}
```

```json
{"exists":["ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"]}
```

存在性仅代表本次观察，即使在同 epoch 也可能失效。404 或未列入 `exists` 可发生在先传正文、之后上传图片时，单次观察不能证明永久丢失。下载占位按可见时限量、退避后再尝试，不改变正文游标。按[生命周期](attachment-lifecycle.md#4-独立传输及状态)在新增权威引用提交后对账、按原摘要补齐；不把较早的成功或失败观察当作较新引用的确认。

## 5. 限制、预留与清理

`GET /v1/attachments/limits` 返回账号当前有效配置和已发布用量。默认值如下。实际账号覆盖值、配置变化及开关以响应为准。

```json
{
  "uploads_enabled": true,
  "gc_enabled": false,
  "max_file_bytes": 3145728,
  "quota_bytes": 31457280,
  "stored_bytes": 0,
  "max_long_edge": 2048,
  "max_pixels": 4194304,
  "allowed_mime": ["image/jpeg", "image/png"],
  "grace_seconds": 604800
}
```

- 支持中的 JPEG/PNG 及尺寸上限固定，`max_file_bytes` 可为较低的部署上限。保留 3 MiB 协议硬上限以读取已接收的历史对象。较低的上传限制、账号额度变化均不删除已有对象。`stored_bytes` 含尚未清理的已发布孤儿；明确允许 `stored_bytes > quota_bytes`（例如下调限额后）。
- `limits` 不预留空间，也不保证下一次请求成功；`stored_bytes` 不含暂存、在途预留或其他账号数据。首次同步、离线插入和本机缓存不受云上传剩余额度约束。首次成功核对当前 epoch 与能力后才开始账号附件上传。获取限制失败只暂停或重试附件工作，不能阻塞正文同步。`uploads_enabled=false` 停止写入和入队重试的网络请求，但保留已有本地待传数据。
- 服务端默认单账号 30 MiB、全局已发布图片额度 2.5 GiB，配置可调整，每账号同 digest 仅记一次。按账号、全局限制在途并发、暂存字节与预留总量，覆盖慢速请求、未认证流量和代理暂存路径。任何预留在取消、失败、成功或进程恢复后都要释放或重建。提交时按将要落库的用量重新检查该账号有效额度和全局配置值，不能因并发插入突破。无额外发布字节的幂等命中不消耗新额度。
- 全局附件容量、剩余磁盘、暂存、备份、日志与文件或数据库存储开销都应纳入部署预算，为正文数据库和 WAL 保留真实空间。全局达上限或低于安全剩余空间时拒绝新增附件，不拦截正文 API。应用级上限无法在实际同盘耗尽后通过协议单独保证正文写入成功。

`POST /v1/attachments/gc` 仅对本账号的未引用对象生效。两个字段均必填、布尔类型。默认界面请求 `ignore_grace=false`，用户主动跳过宽限期时，客户端先展示离线设备可能需补传的后果并取得明确确认，再发送写请求。`dry_run=true` 只计算候选，不更改记录、文件或宽限期。

```json
{"dry_run":true,"ignore_grace":false}
```

```json
{"dry_run":true,"count":3,"bytes":1048576}
```

执行请求以 `dry_run=false` 返回实际逻辑回收的对象数和字节数。`bytes` 不承诺物理空间已即时释放。预览不锁定候选；执行在发布／删除锁或事务内复查最新引用、生命周期和有效宽限期，跳过已变化的对象。`ignore_grace` 仅跳过时间条件，仍禁止移除被引用、上传未发布或已由导出／备份固定的对象。返回成功时清理结果已持久提交。连接中断后可以刷新 `limits`，不自动重放破坏性 GC。并发同账号清理以 409 拒绝，索引未构建或不一致时拒绝清理。

端点与后台自动清理默认关闭，开启须通过引用、并发、崩溃恢复和备份校验。`gc_enabled=false` 时预览与执行均返回 `ATTACHMENT_GC_DISABLED`。`gc_enabled` 与上传开关独立，允许运维保持只读下载并暂停所有用户触发的清理。

## 6. 错误与重试

仍使用 [既有错误信封](error-codes.md)。`message` 可本地化，程序只判断大写 `code` 与状态。HEAD 无响应正文，Go 服务的 HEAD 错误通过 `X-Memo-Error-Code` 与 `X-Memo-Error-Retryable`（`true` 或 `false`）表达等价信息，保留 `X-Request-ID`。来自网络或反向代理的错误可能没有规范错误体或错误头，此时视状态安全降级，不能据此确认上传成功、解除凭据或标记图片永久丢失。

| HTTP | 稳定 code | `retryable` | 客户端行为 |
| --- | --- | --- | --- |
| 400 | `INVALID_REQUEST` | false | 参数、摘要、分帧、长度不一致或 epoch 格式错误。修正请求，停止当前自动重试 |
| 401 | `AUTH_REQUIRED` | false | 保留本地内容，只暂停实际失效的会话，重新登录 |
| 403 | `ATTACHMENT_QUOTA_EXCEEDED` | false | 保留本地，配额或用量变化或用户手动操作后再试，避免主动频繁轮询 |
| 404 | `NOT_FOUND` | false | 对已协商的活跃下载按可见性退避再查，不判定永久丢失。核对账号能力和 epoch |
| 408 | `ATTACHMENT_UPLOAD_TIMEOUT` | true | 以同一 digest 与字节退避重试 |
| 409 | `SYNC_EPOCH_MISMATCH` | false | 走现有保全恢复，不重放旧实例任务 |
| 409 | `ATTACHMENT_GC_IN_PROGRESS` / `ATTACHMENT_INDEX_UNAVAILABLE` | false | 清理中或索引不可靠，不自动重放 GC，等待现有清理结束或运维修复索引 |
| 411 | `ATTACHMENT_LENGTH_REQUIRED` | false | PUT 缺少长度，修正客户端分帧 |
| 413 | `ATTACHMENT_TOO_LARGE` | false | 超出可接收上限，保留原引用和数据，提示用户重新处理为新附件 |
| 415 | `ATTACHMENT_UNSUPPORTED_MEDIA_TYPE` | false | MIME、签名或内容编码不在上传范围或不一致 |
| 422 | `ATTACHMENT_DIGEST_MISMATCH` / `ATTACHMENT_INVALID_IMAGE` | false | 拒绝结果，核查本地副本。禁止原地改写同 digest 的图片 |
| 426 | `PROTOCOL_UNSUPPORTED` | false | 回到现有协议兼容处理 |
| 429 | `RATE_LIMITED` | true | 遵循 `Retry-After`，PUT/GET/HEAD/exists 等按预算退避 |
| 503 | `ATTACHMENTS_DISABLED` / `ATTACHMENT_GC_DISABLED` | false | 写入或清理已暂停，根据 limits 变化或显式操作恢复 |
| 503 | `SERVER_BUSY` | true | 有界退避。GC 由用户重新确认 |
| 507 | `ATTACHMENT_STORAGE_FULL` | true | 附件容量熔断，按较长间隔复查或遵循 `Retry-After` |
| 500 | `INTERNAL_ERROR` | true | 根据请求 ID 排障，保留本地数据 |

上传网络失败、408、429 和未另作规定的临时 5xx 使用有上限的指数退避与抖动；优先采用有效的 `Retry-After`，作用域仅限附件任务，不写入正文同步退避或首次引导状态。规范的 `AUTH_REQUIRED` 经确切会话复核后才清除失效凭据；无规范错误的代理 `401` 不直接清凭据。下载 404 的占位重试是客户端状态转换，与服务器 `retryable=false` 的单次 HTTP 响应语义分开。不得重试请求体、签名、格式或权限错误来绕过配额和校验。无论网络结果如何，历史 epoch 的任务都不能自动重放到新实例。

## 7. 云端导出

`GET /v1/export` 保留现有 `include_deleted`，增加显式参数 `attachments=complete` 或 `attachments=text`，仅可出现一次。显式模式需要附件能力、Bearer、`X-Memo-Protocol: 2` 和 `X-Memo-Epoch`。应用端调用支持附件的云导出时默认显式请求 `complete`，用户可主动选择 `text`。省略参数保留现有文字 ZIP 契约。暂停上传时仍可导出已存在的图片。

`complete` 在发送 200 前从一致的正文视图取得已验证的引用集合及对象代次的逻辑读租约，核实可读性，不同时打开全部对象。发现已知缺失或损坏的对象返回 `409 ATTACHMENT_EXPORT_INCOMPLETE`，`retryable=false`，错误信封不包含笔记或路径。暂时读失败使用 `503 SERVER_BUSY`。索引不可用时不得把部分识别结果当作完整图文包。`text` 按用户明确选择只提供正文，在 manifest 区分已知缺失与主动省略。成功 ZIP 遵循 [附件导出规则](attachments.md#导出)。显式模式每次最多 32 MiB 原文、25,000 篇笔记、25,000 个不同摘要。完整模式最多 128 MiB 图片，超出返回 413。正文快照和文件租约固定后释放数据库事务再输出。响应中断、ZIP 不完整或校验失败时客户端丢弃临时导出并显示失败。

## 8. 部署与验收边界

- 对附件路由单独配置请求体、读写期限、并行连接与限流。附件上传从进入受控接收起读完正文的硬期限默认 60 秒，需要同时对代理入口持续时间、请求缓冲和向上游转发作出有界约束；按同等准入限制处理代理错误。`proxy_buffering off` 仅关闭响应缓冲，配置需明确上传的 `proxy_request_buffering`。透传协议／epoch／请求 ID、附件元数据和 HEAD 错误头。要支持在 Go 鉴权后读取流，附件路径须禁用请求缓冲或在代理端另做受控接收与限额。现有 `/v1/sync/push` 8 MiB 上限、SSE 和 `/healthz` 保持生效。当前 Go 全局 30 秒读超时应与新路径预算统一，不能声称写了 60 秒配置就已经生效。参见 [Nginx 请求缓冲说明](https://nginx.org/en/docs/http/ngx_http_proxy_module.html#proxy_request_buffering)。
- 可配置每账号 PUT 限流（初始建议 30 次／分钟，桶突发容量 10），设置同时到达的请求与磁盘暂存预算。限制下载与批量查询并发，避免实际阻断正文、恢复与导出。账号已发布额度与每次请求并发预算分别核算。访问与诊断日志不用正文、认证头、令牌、文件内容或原始路径排障。
- 实现同批补 OpenAPI、稳定错误码、客户端与服务端共享测试、备份验证和部署配置。验收覆盖配套版本的四种能力组合、暂停上传与全面撤回、各路由的账号与会话／epoch 绑定、重复上传计费、超额并发、缺失／损坏对象误确认、结构格式负例、代理实际期限与限额、正文（包括首次引导）在附件限流时仍推进、代理 `401` 与真实吊销的区别，以及 GC 与上传、引用、读取和备份不会互相破坏。
