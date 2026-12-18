# v1 平台桥接接口

本文件细化 [core-api](core-api.md) 的语言包装，不改变同步协议。Rust 导出 UniFFI 对象 `MemoApp`，桌面 Rust 后端直接使用同一对象。所有调用在平台的后台线程执行。

## 账号图片容量

设置的「空间与账号」为支持附件的当前账号展示云图片空间和此设备待传空间的已用量／上限（字节换算），提供刷新；不以张数承诺容量。打开页面或手动刷新才查询，不在常规状态轮询中请求网络。本机空间不显示账号配额。响应只展示给发起查询的空间；离线或无法确认云端状态时显示未知，绝不按零用量推算。

`local_image_usage(profile_id)` 仅接受当前本机空间，返回 `{local_bytes}`：按本 profile 唯一的已登记本地文件代次校验并统计，不读云端，不包含临时文件、备份。错误不应作为零占用。预览节点的 `width/height` 是可信本地对象尺寸；尚无本地对象时可为零。

只读桥接 `attachment_usage(profile_id)` 要求当前可用账号，与附件工作器共用会话和 epoch 边界。返回 `{pending_bytes,pending_limit_bytes,cloud}`，`cloud` 为 `{stored_bytes,quota_bytes,uploads_enabled}` 或 `null`。本地计量与插图待传预算相同；云端数字来自当次认证 limits 请求，展示实际已用字节对应的十进制 MB，不因超额截断已用量，进度封顶。关闭上传时明确提示暂停；该视图不启动传输或改变凭据。

## 入口与凭据

CLI 在登录或注册成功后可对明确的当前账号空间发起 `sync(wait=true, bootstrap_only=true, profile_id)`。仅允许满足首次引导条件的空账号库，已就绪、暂停、失败或不符合首次资格时不能退化为常规增量收发。这条路径复用原同步结果，不改变桌面和 Android 桥接。详见 [mxm 首次同步](cli-client.md#039-首次同步)。

桌面和 Android 使用 `MemoApp.open_native(paths: StoragePaths, application_id: String, credentials: CredentialStore, allow_insecure_http: bool)`，先按[存储引导信息](client-storage.md)打开选定的数据集，再启动同步协调器。路径和应用身份由原生端提供，不能来自笔记正文或前端任意路径。发布构建传入 false，测试或调试构建可显式允许 HTTP。隔离目录构造器 `MemoApp.new(root, credentials, allow_insecure_http)` 不代替原生存储引导。

`CredentialStore` 提供 `load(key) -> String?`、`save(key, token) -> bool` 和 `remove(key)`。S2 由 core 以引导上下文、活动数据集、空间及设备组成不透明键，原生回调直接使用该键。保存失败时令牌只留在进程内，UI 提示该状态。桌面使用系统 keyring，Android 使用 Keystore 加密后持久化，UI 不接收秘密或系统凭据键。

`invoke(request_json: String) -> String` 接收 JSON 对象，以 `action` 区分操作。返回 `{"ok":true,"data":...}` 或 `{"ok":false,"error":{"code":"...","message":"...","retryable":false}}`。`LOCAL_STORAGE_FAILED` 允许附带[本机错误分类](error-codes.md#本地错误) `storage_cause`，调用方应兼容字段缺失。错误不含正文、密码或 token。

## 请求与结果

请求参数均与 action 同级；省略字段采用表中默认值。所有 generation/rev/seq 为十进制字符串。

| action | 参数 | data |
|---|---|---|
| state | 无 | `{profile,profiles,event_seq,sync,credential_persistent,local_import_count}` |
| list | query="", deleted=false | NoteView 数组 |
| search_notes | query, profile_id?, scope{kind: current\|all_local\|account\|local_and_current_account, space_ids?, include_deleted} | `{hits:[SearchHit],truncated,initializing_profile_ids?}`，固定范围必传 profile_id，见[搜索目标](#搜索目标) |
| get | id | NoteView |
| create | content, request_id（UUID） | NoteView；重试同 request_id 返回同笔记 |
| import_markdown | profile_id, filename, bytes_base64, request_id（UUID） | NoteView；UTF-8/BOM/行尾及大小由 core 校验，同请求幂等 |
| batch_set_deleted | profile_id, deleted, items: [{id,expected_generation}]（最多10000项） | `{results:[{id,ok,note? ,error?}]}`；逐项事务、严格原 ID/代次，不沿冲突映射重定向；重复 ID 仅首项执行 |
| batch_purge | profile_id, items: [{id,expected_generation}]（最多10000项） | `{results:[{id,ok,purge_state? ,error?}]}`（精简回执，不含正文/标题/冲突）；逐项复用 purge 语义、逐项事务、重复 ID 返回 `INVALID_REQUEST`；`purge_state` 为 `purged`/`pending` |
| save | id, expected_generation, content | NoteView |
| purge | id, expected_generation | NoteView；pending/purged 语义见增量契约 |
| set_deleted | id, expected_generation, deleted | NoteView |
| toggle_task | id, expected_generation, line（从 0 开始的源码行） | NoteView；核心只修改 CommonMark 任务标记，排除代码块 |
| highlight_code | source（当前 Markdown 缓冲） | `{source_spans,blocks}`，仅计算显示用的围栏代码着色 |
| export | include_deleted=false, deleted_only=false | `{filename,bytes_base64}`，ZIP 由核心生成；deleted_only=true 仅导出回收站，优先于 include_deleted |
| login | server_url, username, password, device_name | `{profile,import_count,credential_persistent}` |
| register | 同 login，加 invite_code | 同 login |
| switch | profile_id | ProfileInfo；`local` 是本机空间选择器。返回值使用该数据集实际空间 UUID |
| import | source_profile_id="local", ids（可省略，表示全部 active） | `{imported}`；当前目标必须为账号空间 |
| logout | 无 | `{remote_revoked}`；即使离线也清除凭据、回本机空间 |
| devices | 无 | 设备数组，字段同 OpenAPI Device |
| revoke_device | id | `{revoked:true}` |
| sync | wait=false，join_running=false | SyncInfo。默认只排队，wait=true 供后台任务、下拉刷新和测试等待本轮完成 |
| foreground | active=true | `{active}`；前后台与 WorkManager 共用实例 |

ProfileInfo：`id,kind,label,server_url,user_id,username,device_id,read_only`，非适用字段为 null。kind 为 local/account/recovery。

NoteView：`id,content,title,generation,deleted,purge_state,created_at,updated_at,conflict,save_state,sync_state`。purge_state 为 none/pending/rejected/purged；get 可返回已清空的永久标记，list 不返回 purged。conflict 结构同 OpenAPI；save_state 返回 saved 只表示事务已提交。sync_state 为 local/pending/synced/blocked。另可返回 `redirected_from` 供冲突后焦点迁移。

SyncInfo：`state,pending,last_success,error`。state 为 local/pending/syncing/synced/offline/auth_required/recovery_required/error；error 为可空的稳定错误对象。时间为 RFC3339 字符串或 null。

构造原生客户端状态时，只有会话检查明确返回 `AUTH_REQUIRED` 才据此显示 `auth_required`。读取登记、核验归属或存储恢复检查失败时，保留桥接错误及其分类，不将检查失败视为凭据失效，不清除会话。mxm 继续使用独立的会话状态查询。

Android 笔记列表下拉使用 `sync(profile_id, wait=true, join_running=true)`，仅适用于当前可写账号。若相同空间已有轮次（包含尚在获取服务状态、未展示同步中的阶段），等待该轮结束并使用该轮结果，不再追加下一轮，不改变该轮建立的自动重试限制。若没有正在执行的轮次，正常发起一次同步。两种情况下都返回该轮结束时的 `SyncInfo` 快照，后续轮次不得覆盖已完成的回执。普通手动、后台任务和 CLI 沿用原策略，服务端协议不变。

下拉等待期间切换空间（包括切走再切回）或重新登录则返回 `PROFILE_CHANGED`，不把旧结果报告给新会话。若该轮收到当前账号会话已失效的 `401 AUTH_REQUIRED`，仍选中同一账号且未更换会话时，保留图片授权失效处理，返回 `state=auth_required`、`error.code=AUTH_REQUIRED`。

同一账号重新登录后，新下拉请求只复用新会话的轮次。如果旧轮尚未结束，先等待其释放该空间的执行权，再加入新会话正在执行的轮次或发起一轮。新旧会话不得并行同步同一个空间。

sync 的 wait=true 仍返回成功桥接结果与 SyncInfo；认证、网络和协议失败记录于 SyncInfo.error，本地存储不可读等无法构造状态的错误才返回桥接错误。后台任务据此区分需要重试和需要重新登录。

## 代码着色

`source_spans` 为正文中的着色区间。`blocks` 为 `{language,code,spans}` 数组，`language` 是围栏信息字符串的首个词转为 ASCII 小写，`code` 为规范化换行后的解析器代码内容，`spans` 为相对该内容的着色区间。区间均为 `{start,end,kind}`，以 UTF-16 代码单元计数，包含起点、排除终点，按起点递增且不重叠。`kind` 为 `keyword`、`string`、`comment`、`number`、`name` 之一。

调用独立于空间和保存，仅在本地后台计算。正文超过 128 KiB、代码块超过 32 KiB 或代码块中的任一行超过 4 KiB 时，对应范围退回普通显示。UI 只将结果用于对应的正文快照，预览按语言与代码文本匹配。结果缺失或不匹配时仍正常显示 Markdown。

## UI 责任

UI 保留未提交编辑缓冲，300ms 防抖且最长 1 秒提交；切换、失焦、后台与关闭前等待保存。保存返回新 generation 后才能显示已保存。刷新列表、事件或同步状态不能覆盖未提交缓冲；LOCAL_GENERATION_CONFLICT 时保留缓冲并提供重试/复制救援。

create 的同 request_id 重试返回该笔记当前 NoteView，可能与本次发送缓冲不同（例如首次已提交但 UI 未收到确认，期间用户继续输入）。UI 只能按返回的 content/generation 确认本机基线；缓冲仍有差异时继续 save，不能将本次请求正文直接标为已保存。关闭/退出确认期间应先完成输入法组合并建立输入屏障，提交最终缓冲后再确认生命周期操作。

笔记读写、列表、导入和导出请求同时携带 UI 已读取的 `profile_id`。当前空间已变化时返回 PROFILE_CHANGED，不把旧空间缓冲写入新账号。state 可返回 `redirects` 对象（原笔记 ID → 冲突副本 ID）；UI 在 event_seq 更新时消费一次映射并迁移焦点，不能因此覆盖未提交缓冲。

Android 真实桥接验收须在隔离服务上覆盖同一设备的两个账号。断开连接后，已完成引导的账号仍可本地保存，显式同步报离线且待发送操作保留。关闭并重开桥后切到另一账号，原账号的延迟写入被拒绝，另一账号和本机列表不出现该笔记。恢复连接并切回原账号后，待发送内容只同步至原账号，第二设备可读且无重复。

`search_notes` 为**跨空间只读动作**，按 `scope` 枚举目标空间（既有模式经 `fixed_profile` 打开非选中库，不受 `profile()` 的 `PROFILE_CHANGED` 守卫约束；v1 范围跳过 `recovery` 空间）。它不修改笔记/凭据、不触发同步，正常开库校验/迁移机制保持；搜索期间空间被切换，本次结果按旧范围返回，UI 作废旧回执并按新上下文重查，不产生脏写。固定范围模式另有发起时的 selected 锚点校验，不能把既有模式的无守卫解释为允许新模式错搜账号。

state 的 event_seq 变化提示重新读取；前台可定期调用 state。不得在 UI 生成 base_rev/op_id、裁决冲突或从显示时间推导同步状态。导出 ZIP 的目标选择和原子落盘由平台完成。

## 搜索目标

固定范围请求使用 `search_notes(query, profile_id, scope{kind: local_and_current_account, include_deleted})`。字段与错误见[搜索接口](core-api.md#搜索目标扩展)。

- 新模式根 `profile_id` 必填；格式错误为 `INVALID_REQUEST`，与同一 registry 快照 selected 不同为 `PROFILE_CHANGED`。枚举全部本机＋selected 为账号时的该一个账号，不聚合其他账号，不包含 recovery。
- 不得同时传 `scope.space_ids`，混用为 `INVALID_REQUEST`。原生界面固定 `include_deleted=true`，旧模式仍默认 false。
- 除[首次引导](#首次云同步引导扩展)中跳过尚未发布的账号外，一库读取失败即整次查询失败。profile/note 复合身份、来源快照、请求失效与跳转规则见[客户端搜索](client/search.md#固定范围的本地全局搜索)。
- 仍经 JSON 桥接调用；不新增 UniFFI 方法，不触发云搜索或同步。UI 可丢弃过期回执，但不可声称因此终止了原生调用。

## 首次云同步引导扩展

初始化状态通过 JSON 桥接返回。[首次引导规范](sync-bootstrap.md)定义可见性与重试边界。

新账号注册或首次登录返回时，若账号空间尚未完成引导，回执的 `import_count` 与 `state.local_import_count` 均为 0。此时不自动导入，也不能据此推断本机没有可复制的笔记。完成引导后重新读取同一空间的 `state.local_import_count`，只在用户明确选择后执行复制导入。即使服务器未启用快照，引导也需等普通拉取路径完成。

联调应先在未调度同步的全新账号上验收未就绪的读写拒绝，再显式同步至 `sync.bootstrap` 消失。核实账号未被自动填充、本机可复制数量及重复导入幂等。多设备的写入与彻底删除验收须分别等待各设备自己的引导完成。

Android 离线多账号联调仅使用一次性测试数据和隔离的回环服务。未提供私有夹具文件时跳过该用例。读取文件后无论成功或失败都要尝试删除，删除失败即停止。仅接受 1 至 65535 的整数端口和两个不同的非空字符串邀请码。解析或字段校验失败时只报告固定错误，异常链、测试报告与日志不得携带原始内容。回环代理连接上游须设有限超时，服务未启动或重启时关闭对应连接，不得使测试进程崩溃；用同一代理重连后须能双向传输。上述约束仅用于测试，不改变客户端桥接协议。

- `SyncInfo` 可选 `bootstrap: {mode,phase}`。`mode` 为 `snapshot`、`legacy_pull`、`null`（尚未选路径）；`phase` 为 `preparing`、`downloading`、`catching_up`、`retry_wait`、`paused`、`failed`。仅对符合资格但尚未完成初始化的空间返回，完成后省略。错误用既有 `sync.error`，不得把初始化中的账号标作 `synced`。`state` 与 `sync` 使用同一 SyncInfo；不把会话指纹、远端作业标识或暂存正文返回 UI。
- 选中初始化中的账号时，`list`、`get`、导出和笔记读写（含复制导入）返回 `BOOTSTRAP_NOT_READY`，不能返回伪成功空列表或包含部分笔记的 ZIP。`search_notes` 按选定作用域跳过初始化中的账号，可用可选 `initializing_profile_ids` 提示被排除的 profile；不阻止独立本机结果。其他库的读取失败仍按原契约返回整次错误。
- `cancel_bootstrap(profile_id)` 返回 `{canceled: boolean}`：与发布事务串行。取消赢才清理未发布正文、持久暂停；发布先完成则 `canceled=false`、不得撤销提交。发起时非选中空间返回 `PROFILE_CHANGED`。UI 等确认后用现有 `switch(local)` 返回本机；不能把发出取消当已停止。
- `resume_bootstrap(profile_id)` 返回 `SyncInfo`：只在当前初始化中的账号显式解除暂停/失败，重置自动替换预算并合并调度；已经发布时只返回常规状态，不重置游标或再建快照。SSE、前台或背景任务及普通同步触发不自动解除显式暂停。`event_seq` 仍可提示重读加载状态，暂存阶段不能触发可见笔记出现；提交后再通知实际笔记变化。

## 图片附件原生接口

以下是本机、账号与恢复空间的原生图片桥接。账号插图需已发布首次引导并确认能力，恢复空间只读。Markdown 不得触发选图。

- `attachment_editor_anchor(profile_id)` 返回 `{selection_revision}`；平台另外捕获笔记或草稿及编辑会话身份。空间切走再切回也会改变这个进程内代次。重新打开进程后须重新获取，不能当成持久会话标识。
- `state.attachments` 返回 `insert` 和十进制字符串 `revision`。账号另返回待上传 `uploads`、待下载 `downloads` 和带退避或阻塞的 `stalled`。`attachment_retry_downloads(profile_id)` 重新调度已耗尽次数且仍有引用的下载。
- `import` 的 `attachments` 可选 `complete`（默认）或 `text`。返回 `imported`、未完整复制的 `blocked[{id,reason,digests}]` 和仅文本模式的 `omitted_attachments`。UI 可在原空间锚点下确认仅复制受影响笔记的文字。
- 原生 `prepare_note_set_export` 接受 `profile_id`、`selection_revision`、`include_deleted`、`deleted_only`、`text_only`，与单篇入口共用分块作业。无图片引用时使用[整空间文字导出的 ZIP 清单](client/list-actions.md#整空间文字导出)。
- 单图 UniFFI 入口为 `MemoApp.insert_local_image(request, input)`，桌面 Rust 等价入口为 `insert_local_image_from(request, reader)`。批量入口依次为 `insert_local_images(request, inputs)`、`insert_local_images_from(request, readers)`。一批包含 1 到 9 个按交付次序排列的 `AttachmentInput` 回调或 Rust `Read` 句柄，超出数量返回 `ATTACHMENT_BATCH_LIMIT`。按序读取，每张输入不超过 64 MiB。回调 `AttachmentInput.read_chunk(maximum)` 不得重入 core，返回至多请求长度的字节（最多 64 KiB），空数组表示 EOF，`None` 表示失败。
- 整批共用一份 JSON `request`，包括 `profile_id`、`selection_revision`、稳定 UUID `request_id`、`source`、UTF-8 半开区间 `start/end`，已有笔记还带 `id/expected_generation`。响应使用 JSON 信封，成功的 `data` 含 `note`、有序摘要 `digests`、首个摘要 `digest` 和整批色偏提示 `may_shift_color`，不含图片或路径。平台须独立锁定编辑会话或拒绝过期选择，旧笔记代次不会覆盖新正文。失败回滚、去重和幂等见[原生批量插入](attachments.md#原生批量插入)。
- `local_image_receipt(profile_id,selection_revision,request_id)` 可不重读图片就确认落盘结果。成功回执含 `committed:true,note_id,generation,may_shift_color`；只在原保存代次仍是活动笔记时返回 `note`，否则为 `null`，不得据此覆盖新编辑。尚无回执为 `{committed:false}`。
- `MemoApp.read_local_image(request)` 只返回与 `profile_id,selection_revision,id,expected_generation,digest` 一致的当前本机正文所引用且已校验的二进制 `LocalImage{bytes,mime,width,height}`，不会取网，也不返回文件路径。预览使用 `local_preview_nodes`（桌面 `prepare_local_preview`）：对已保存快照返回 UTF-16 `start/end`、纯文本 `alt` 和可空的不透明对象授权。`read_local_preview_object`（桌面 `read_preview_object`）复核确切文件代次；失败为 `ATTACHMENT_BUSY` 或 `ATTACHMENT_UNAVAILABLE`。平台还要绑定当前窗口和正文快照、精确匹配节点、限制可见图片并发，不按全局 digest 或 Markdown URL 暴露文件。
- `prepare_local_note_export(request)` 使用 `profile_id,selection_revision,id,expected_generation,content,text_only` 捕获本机单篇缓冲。草稿省略 `id/expected_generation`，已有笔记仍复核其保存代次，不要求缓冲已提交。返回 `{filename,zip,missing,omitted,over_budget,job}`；缺图或超预算的完整导出没有作业，只有用户显式确认才能用 `text_only` 重试。有作业时仅原生持有，`read_chunk()` 每次至多 64 KiB，空块为结束；取消可 `discard()` 或释放句柄。无附件时仍导出 Markdown；图片 ZIP 使用 manifest v2，不跨桥接传整包或文件路径。
- 写入归入既有更新屏障。搜索收到 `SEARCH_INDEX_NOT_READY` 时不得回退到原文目录筛选或全文搜索；正常打开和编辑笔记不受影响。

## 笔记分享

`state.share_session` 为当前已发布账号空间的临时绑定字符串，空值表示当前不可用。调用方绑定发出请求时的 `profile_id` 和 `share_session`，界面关闭、切空间、退出或换会话后丢弃旧结果。绑定只在进程内有效。0.3.11 的 GUI 在 state 同时返回 share_manage_only，只有管理能力时为 true。能力变化换绑，使旧回执作废。仅管理时允许读取和撤销，拒绝新建和重置。CLI 保留原有发布能力要求。

| action | 额外输入 | 返回 |
| --- | --- | --- |
| `share_get` | `note_id`，可选 `expected_generation` | `ShareState`。带代次时必须匹配已确认的本地版本与权威 rev。 |
| `share_list` | 无 | `{shares: ShareState[]}`，当前账号的有效分享。 |
| `share_write` | `note_id`、`operation`、`request_id`、`expected_version`。创建或重置另需 `expected_generation`、`expected_note_rev`、`expires_in`。 | `ShareState`，同 [HTTP 契约](share.md#4-认证-http-接口)。 |

状态中仅包含分享 URL，无设备凭据。UI 保留 URL 仅供本次交互显示及显式复制。分享调用使用独立退避，取消本地等待后以公开状态或再次查询的结果为准。

## 原生更新接口

更新独立于笔记 JSON action 和账号 HTTP 协议。`UpdateService(paths: StoragePaths, target, version, version_code, application_id)` 使用编译时公钥及本机引导信息。平台通过 `snapshot/check/download/cancel/preferences/defer` 查看状态或发起固定操作。`prepare_install` 返回的包路径和身份仅供可信原生安装适配器使用，不作为 WebView 可调用动作。[自动更新](automatic-updates.md)规定检查、下载和安装条件。

`MemoApp.pause_for_update()` 在 UI 最终保存后阻止新调用、等待已有工作并对可写空间执行 checkpoint，失败解除本次 core 暂停并返回 Storage。Linux 有并发替换迹象时，原生层仍须先完成[安装恢复检查](linux-deb-updates.md#4-失败与回退)。确认可安全恢复后，`resume_after_update()` 释放取消或失败的屏障。暂停期间普通 JSON action 返回 `UPDATE_BUSY`，不删除未发送操作。该接口由原生安装协调器使用，不能由 Markdown 触发。

## 原生更新意图

Android 在后台线程调用 UniFFI，离开设置页后仍跟踪在途的偏好请求。Tauri 的 `update_invoke` 只接受主窗口的固定操作。传输字段与错误见[core API](core-api.md#更新传输入口)。

- `source` 通过 `downloadSource` 选择 `memo` 或 `github`，也可提供 `customBaseUrl` 调用 `set_custom_download_base`。用户可配置镜像基础地址，不能指定待安装的资产 URL、文件路径、命令或公钥。
- `download_page` 使用 `manual_download_url()` 提供的 Linux 浏览器入口，`release_page` 打开固定 GitHub 发行页。无可用地址返回 `UPDATE_SOURCE`，浏览器打开失败返回 `UPDATE_BROWSER`。浏览器操作不进入安装屏障。
- `clear_cache` 只清理更新器拥有的安装包缓存。另存已验证包使用独立的 `export_verified_update` 命令，由原生端取得用户选择的目标。
- Windows 与正式 Linux DEB 仅由主窗口通过 [Tauri 安装交接](../desktop/src-tauri/src/update/handoff.rs)发起。先以 `begin_update_install(version, sha256)` 申请绑定候选的意向 UUID，保存失败用 `abandon_update_install(attempt_id)` 释放。准备期间有效期 120 秒。只有匹配的意向可被放弃或使用，不得越过其他窗口生命周期操作。
- 保存成功后调用 `install_update(version, sha256, attempt_id, profile_id?, note_id?)`。后两项仅用于受限的原笔记返回。核对同一未过期意向，消费一次，在线刷新并复核目标、摘要、缓存和本机条件后才可进入安装屏障。`can_install` 表示能否申请新意向，已持有者按自己的意向复核，不能被自己持有的互斥状态拒绝。实际交接后不因准备时限结束而解锁。Linux 的系统授权和恢复按[DEB 契约](linux-deb-updates.md)。

**Linux DEB（自 0.3.6 起）。** [更新快照](core-api.md#linux-更新快照)中的 `can_export` 控制另存，`can_install` 控制设置页和底部的安装。原生端执行命令时独立复核。另存开始时由原生端固定服务实例、渠道、版本、摘要、实际来源与选择代次。选择器返回时和发布文件前再次复核，变化时停止，不得以旧名导出新候选。仅向受管缓存外的用户目标无覆盖写入。

Linux 主窗口的更新页每次挂载生成一个临时 UUID，作为 `pageId` 传给 `export_verified_update`、`release_export` 和 `reveal_export`。原生端独立绑定候选与目标文件，页面标识仅用于限定本次引用。另存成功返回 `true`，取消选择返回 `false`，候选变化或文件错误则失败。以下三个 `update_invoke` 固定动作仅主窗口可用，均不接受路径、命令或授权状态。

- `recheck_install` 在普通权限下重新检测安装条件，合并并发探测，不触发取包、联网检查、申请授权或重启。包身份待验时仅在当前有效目录下复核本地内容，否则引导用户先检查更新。内容复核使用独立的本地操作，与取消、切源、清包和候选发布串行。发布前复核代次，禁止冒充下载任务或恢复已被清理的内容。
- `release_export` 在更新页离开或设置关闭时通知原生端，按本页会话标识注销引用和挂起选择。重复注销无副作用，不得影响新会话。原生端在窗口销毁时兜底注销。发布和注销串行裁决，离页后返回的选择结果不得发布文件或重新建立引用，之前已发布的用户文件保留。
- `reveal_export` 只允许打开本进程最近一次成功另存的 DEB 所在目录。原生端以当前主窗口和导出结果创建进程内引用，限定在本次更新页会话中。离页、重选、候选变化、窗口销毁、目录或文件身份改变后失效。不可用时提示用户按另存位置查找，不打开缓存、不执行文件、不接受 WebView 提供的任意目录。

## 已吊销设备记录移除

`forget_device` 输入 `{action:"forget_device",profile_id,id}`，成功 `{forgotten:true}`；仅当前账号空间可调用，UUID非法为 INVALID_REQUEST；服务端 DEVICE_NOT_REVOKED/NOT_FOUND/AUTH_REQUIRED 如实返回，不因移除记录清其他本地空间或凭据。设备数组可选 `can_remove:boolean`，旧服务缺字段表示不提供入口。

## CLI 单次会话

`MemoApp::open_cli` 绑定 CLI 身份和本次空间，不启动后台网络同步。账号本地事务在同一空间的 sync_state 登记写入代次；收到经过协议校验的确认后，原子更新回执并移除冻结操作。GUI 的常驻会话和服务端线协议沿用既有入口。备份恢复按恢复空间的隔离规则处理这些本地状态。

| CLI 动作 | 输入与结果 |
| --- | --- |
| write_receipt | 以空间、笔记 UUID、generation 和操作类型查持久结果；purge 可额外绑定 op_id。未知代次返回 RECEIPT_NOT_FOUND。普通接受返回 op_id 和 rev/seq；冲突使用权威原 rev 及 conflict_note_id、conflict_rev、conflict_seq。 |
| confirm_observed_purge | 已经观察到永久标记、已保存原请求指纹且 epoch 一致时，用相同 op_id 和 base_rev 重查服务器。成功须与本机权威墓碑的 UUID、rev、seq 匹配。仅观察到墓碑时报告 observed_purged。 |
| resolve_conflict | copy_id、target_id、original_generation、copy_generation、content。在单一写事务中核对关联、代次和写入资格，按实际目标返回 id、generation、original_id、copy_id。旧代次返回 LOCAL_GENERATION_CONFLICT。 |

### CLI 0.3.8 会话行为

- [全空间搜索](cli-stability.md#05-全空间搜索)采用 [`cli_logged_in`](core-api.md#搜索目标扩展)，仅对 CLI 单次会话开放。core 在同一登记快照中取本机与所有已登录账号，先校验范围再召回。不允许混入外部空间列表。既有 `all_local`、`local_and_current_account` 与原生界面回收站策略保持不变。
- [主动自吊销](cli-stability.md#06-主动吊销与远程失效)复用退出动作，校验会话并按持久默认空间决定是否切回本机。单次覆盖不得将已退出的默认账号写回。
- [跨进程状态](cli-stability.md#07-跨进程状态)及[等待信息](cli-stability.md#10-限流服务忙与断网)由 core 提供按会话隔离的事实。CLI 的新状态值只作用于 CLI 输出，既有原生桥接 `SyncInfo` 和服务端协议保持兼容。最近一次摘要不能作为写入代次已确认的依据。

- [凭据绑定](cli-stability.md#03-凭据后端随设备绑定)的归属解析须独立于凭据回调。`status`、检索和离线诊断不得在会话构造或读取状态时调用加载秘密的入口。写入重开后检查原目标和会话，不能借先前回调跨会话授权。

### CLI 图片与分享

- `cli_image_list(id)` 在已就绪的空间中按已保存正文解析每处引用，返回 UTF-8 字节范围、摘要、本地可读性和当前 epoch 的云端观察。CLI 的 `local_image_usage` 可计量当前账号的本机字节。原生路径插图响应提供处理后字节的 SHA-256，CLI 插图代次与本地图片编辑在同一事务登记。
- `cli_transfer(digest?)` 供短生命周期的进程显式驱动同一附件队列。传摘要时只处理该对象，使用既有会话、epoch、重试和完整性校验。仅当前 epoch 的成功观察且无待传需求时可返回 `verified`。未指定摘要时以最多 100 个任务和 30 秒的启动期限处理当前到期工作，单次网络请求沿用现有超时。
- `cli_share_session` 只读服务端同步状态，核对协议、当前账号、epoch 与能力后签发进程内绑定。随后复用 `share_list/get/write` 的现有校验。客户端在失败后用原绑定重新读取当前状态，不自动重发授权。

### CLI 备份恢复

- `native_storage_overview` 与 `native_dataset_choices` 返回本次安装的分类和登记项。加密凭据文件仅计入设备状态。
- `verify_native_backup` 在私有暂存区验证并持有归档，`NativeVerifiedBackup::zip_sha256` 返回该快照的 ZIP 字节摘要。`restore_cli_backup` 消费已验证句柄，校验登记版本、目标父目录身份与归档完整性，在独立子目录内恢复，成功后登记并按选择激活。
- CLI 从 `archive_restore` 账号空间复制时，调用者列出笔记 UUID。core 通过目标账号会话读取服务端状态，校验当前 epoch、账号及同步游标。来源 epoch 缺失或变化时返回 `RECOVERY_EPOCH_CHANGED` 与两端 epoch。只有明确接受当前 epoch 才继续。普通回收站另需 `from_trash`，复制结果在目标账号中为新的活动笔记。
