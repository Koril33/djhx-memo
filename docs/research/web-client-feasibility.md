# 独立 Web 客户端可行性评估

评估基于主线 `b699ee9`。`v0.2.12` 标签指向同一提交，对照 Windows/Linux 桌面、Android code 27、core 0.2.7 和服务端打包版本 0.1.9。版本验证文档记录的是隔离候选检查，仍有三端验收项。本文为静态评估，架构与首版范围属于提案。[0.2.12 验证记录](../releases/0.2.12-validation.md) · [0.2.12 规范](../history/release-scopes/client-0.2.12.md)

**结论：可以先做登录后使用的 Web 客户端。** 建议以现有 Go 服务的账号数据为权威来源，复用桌面的 Markdown 编辑组件，并在 Go 服务补齐浏览器会话及在线读取接口。首版覆盖账号空间内的完整工作流，暂缓未登录本机空间和关闭浏览器后继续离线编辑。后续若需要账号离线或纯本机空间，再验证浏览器持久化。平台顺序为 Windows、Linux、Android → Web → CLI，CLI 保留现有调研成果，等 Web 完成后启动。

## 现有文档核查

递归核查了基线中 `docs/` 的全部 140 个受跟踪文件，其中 133 篇 Markdown、1 份研究来源 JSON、6 张验证图片。现有文档已明确独立 Web 的范围和未来抽取组件的方向，尚无独立 Web 需求规范、浏览器存储设计、账号会话设计或验收方案。

| 文档组 | 已记录的范围 |
| --- | --- |
| 独立 Web | v1 暂缓，`web/` 只有 README 和协作说明。未来先定规范和 ADR，再抽取桌面稳定组件。[架构](../architecture.md) · [ADR-0001](../adr/0001-v1-baseline.md) · [快速入门](../quick-start.md) · [v1 测试范围](../test-cases.md) · [web 说明](../../web/README.md) · [web 协作规范](../../web/AGENTS.md) |
| 桌面 WebView | Svelte、TypeScript、Vite、CodeMirror 跑在 Tauri 内。已有浏览器回归使用合成的 Tauri IPC，证据覆盖桌面前端行为。[桌面架构](../../desktop/README.md) · [0.2.3 回归记录](../releases/0.2.3-validation.md) |
| 静态官网和公开分享 | `website/` 提供官网与下载，反代同步 API。`/s/` 提供限期、单篇、只读分享，0.2.12 新链接在授权条件满足时可展示已上传图片。[官网部署](../operations/website-deployment.md) · [ADR-0014](../adr/0014-static-website.md) · [ADR-0025](../adr/0025-public-note-sharing.md) · [分享规范](../../spec/share.md) |
| CLI | 有子命令和跨平台原型调研，产品 CLI 尚未实现。旧文档的“第四个薄壳”描述当时的规划。五端路线将 CLI 排第五。[CLI 设计草案](cli-design.md) · [跨平台调研](cli-cross-platform-survey.md) |

初始提交 `ede675b` 的根项目计划 §3.4 已比较账号在线 Web 与 SQLite WASM + OPFS，建议先做在线版。可用 `git show ede675b:djhx-memo-project-plan.md` 查看，现行规范索引明确该草案的 Web 范围已被替代。[规范索引](../../spec/README.md)

现行产品规范、项目计划和协作说明仍写着 v1 暂缓 Web。启动实现时，先新增 Web 专项 spec 和 ADR，并更新相关范围入口。保留已有三端 v1 记录与当前发行事实，新客户端可用后再更新双语 README。[产品规范](../../spec/product-v1.md) · [项目计划](../../djhx-memo-project-plan.md) · [根协作规范](../../AGENTS.md)

## 账号版的功能对照

各行描述账号版正式交付时的覆盖目标。内部验证可以分批，图片、分享、回收站和导出全部纳入账号功能对齐。

| 现有体验 | Web 目标和工作量来源 |
| --- | --- |
| 笔记列表、创建、编辑、预览 | 可抽取 Svelte/CodeMirror 编辑器、任务勾选、标题目录、行号、源码与预览对照滚动、可选 Markdown lint、主题和中英文文案。代码高亮产物目前来自 Rust core，浏览器需单独适配并对照现有样例。桌面 `invoke`、文件对话框和本机附件地址由浏览器服务接口替换。[编辑器](../../desktop/src/Editor.svelte) · [预览渲染](../../desktop/src/lib/markdown.ts) · [桌面桥接](../../desktop/src/lib/bridge.ts) · [core 高亮](../../core/src/highlight.rs) |
| 搜索 | 笔记内查找可复用 CodeMirror。账号全局搜索由服务端做账号隔离和分页，覆盖普通回收站、命中片段、高亮、中文单字/双字和字面匹配，排除永久删除项。遵守附件搜索投影，匹配图片替代文字并隐藏私有引用，索引未完成时给出明确状态。先测与真实规模相当的合成语料，再决定是否加 FTS5 索引及版本化迁移。[搜索规范](../history/release-scopes/client-0.1.13.md) · [搜索数据模型](../../spec/data-model.md) · [core 搜索](../../core/src/search.rs) |
| 保存、并发、同步状态 | 在线自动保存以服务端确认为准，同步到另三端。新建空白草稿在首次非空白正文前不提交。复用 `base_rev`、不可变 `op_id` 和 `epoch`，保留冲突副本和较新的编辑。刷新当前账号时复核会话与版本，正在编辑时保留编辑起始版本，标题目录和实时通知也不能干扰 IME 组合输入。[产品规范](../../spec/product-v1.md) · [同步协议](../../spec/sync-protocol.md) · [服务端写入](../../server/store.go) |
| 回收站和批量操作 | 对齐普通删除、恢复、按确认快照批量操作、逐项回执、代次受控撤销及彻底删除。服务端已有单条永久删除语义，Web 批处理可复用单条事务；规范要定义 stale revision、结果未知和部分失败的反馈。原 ID 永久标记保持不可复活。[彻底删除](../../spec/permanent-deletion.md) · [批量行为](../history/release-scopes/client-0.2.7.md) · [服务端 purge](../../server/purge.go) |
| 导入导出 | 用浏览器文件选择器导入单个 Markdown，提供单篇 Markdown 和账号 ZIP 下载。账号全量 ZIP 可复用 `/v1/export`，该接口支持活动笔记及可选附带回收站，附件区分完整或纯文本模式。补按笔记或回收站范围导出，保留原生单篇带图 ZIP 及回收站专用导出体验。原生本机笔记可由原生客户端显式复制到账号后在 Web 查看。[导入契约](../history/release-scopes/client-0.1.6.md) · [服务端导出](../../server/export.go) · [附件导出](../../spec/attachment-api.md) |
| 私有图片、容量、分享 | 支持文件选择与剪贴板粘贴、图片响应式预览、云端配额和失败反馈。在 Web 入口适配 PNG/JPEG 规范化、大小/像素预算、摘要验证，以及粘贴时锚定目标笔记和选区。在线版可在确认上传后提交引用，断网或上传关停时保留编辑内容并明确反馈。按能力开放账号分享管理，保留过期、撤销、重新生成和图片授权的现有规则。[附件 API](../../spec/attachment-api.md) · [附件生命周期](../../spec/attachment-lifecycle.md) · [0.2.12 规范](../history/release-scopes/client-0.2.12.md) · [W3C 剪贴板](https://www.w3.org/TR/clipboard-apis/) |
| 账号和设备 | 保留邀请码注册（由实例配置决定）、登录/退出、切换账号、浏览器设备记录与吊销。自建用户访问自己部署的同源 Web 入口，账号和笔记归该实例。桌面式的任意服务器地址切换另案评估。[鉴权规范](../../spec/auth.md) · [自建部署](../operations.md) |
| 平台适配 | 窄屏、触控菜单、中文输入法、键盘导航和主题需要浏览器实测；应用提供显式关闭笔记及查找入口。托盘、原生自动安装、系统文件路径、Android WorkManager 和浏览器保留的关闭标签页快捷键沿用各平台原有机制。[平台行为](../../spec/product-v1.md) · [快捷键](shortcuts-design.md) · [自动更新](../../spec/automatic-updates.md) |

## 路线比较

| 方案 | 可行性与代价 |
| --- | --- |
| 同源 Web 前端 + Go 的浏览器 API（推荐） | 直接按账号访问权威列表、单笔详情和搜索结果，适合登录在线使用。浏览器无须先下载整个账号库。Go 需要新增读接口、会话层和跨端一致性验证；业务写入继续调用现有事务。 |
| 浏览器维护内存镜像，复用 `/v1` | 有限定账号的能力开关时，可从 bootstrap 快照加 Pull 追赶，否则需重放分页变化日志。浏览器刷新会重建镜像，并承担全库正文、图片和搜索的资源开销；还需要解决浏览器鉴权。适合小范围比较首屏和内存成本。 |
| IndexedDB，或 SQLite WASM + OPFS | 可以做浏览器本地存储。要实现原生级能力，仍需移植或拆分原生数据库、文件、同步传输与附件流程，并处理标签页并发、配额、清理、升级及恢复。官方 SQLite OPFS 方案在 Worker 中运行，具体 VFS 的跨标签页并发和部署响应头要求不同。[core 依赖](../../core/Cargo.toml) · [SQLite 持久化文档](https://sqlite.org/wasm/doc/trunk/persistence.md) · [WHATWG 存储标准](https://storage.spec.whatwg.org/#storage-pressure) |

## 推荐方案需要解决的四个问题

1. **浏览器会话。** 现有 Go 入口在设备认证前拒绝非空 `Origin`，同源 POST 也会发送它。原生设备凭据通过 Bearer 传输，默认有效 90 天。建议新增独立的同源浏览器入口，由 Go 关联可吊销设备与服务端会话，设备身份按账号与部署区分。会话 Cookie 设 `HttpOnly`、`Secure` 和适当的 `SameSite`，写请求校验 `Origin` 与 CSRF 凭据。保留原生 `/v1` 的边界，私有浏览器响应按 `no-store` 处理。前端、附件响应与 Markdown 渲染需验证内容隔离，防止切号、吊销、过期时旧请求或缓存跨会话可见。[Go 请求入口](../../server/http.go) · [鉴权规范](../../spec/auth.md) · [Fetch 的 Origin 规则](https://fetch.spec.whatwg.org/#http-origin-header) · [HTTP Cookie 规范草案](https://httpwg.org/http-extensions/draft-ietf-httpbis-rfc6265bis.html)

2. **在线查询与通知。** 现有 `/v1` 提供状态、日志分页、可选首次引导和导出，日常读模型缺分页列表、单笔读取及全文检索。补有明确账号范围的读接口，用服务端序号、版本与 `epoch` 确定刷新范围。当前 SSE 只有变更信号，需要 `Authorization` 与协议头，同一设备 ID 的新连接会顶掉旧连接。首个验证流程可用前台轮询／恢复焦点时刷新，再验证同源会话 SSE、多标签页、代理禁缓冲、掉线补读和设备吊销。[接口清单](../../spec/api.md) · [首次引导](../../spec/sync-bootstrap.md) · [SSE 实现](../../server/http.go) · [WHATWG EventSource](https://html.spec.whatwg.org/multipage/server-sent-events.html#the-eventsource-interface)

3. **未确认内容与恢复。** 每次提交固定账号、会话、`epoch`、版本和操作 ID。同页保存结果未知时先核对服务器状态或以原 ID 和原内容重试，旧回执不能确认随后输入。内部原型可在当前页保留未确认内容，允许复制或下载草稿。对外前建议验证用有限的 IndexedDB 保留账号隔离的未确认文本和重试记录，确认后清理，覆盖共享浏览器、退出、禁存储和清理策略。附件是否也跨刷新保留单独定契约。服务器恢复触发 `epoch` 变化时，暂停旧写请求并重读账号，允许用户取回仍可恢复的草稿，原生客户端的完整恢复空间留作后续。[同步及备份恢复](../../spec/sync-protocol.md) · [WHATWG 存储标准](https://storage.spec.whatwg.org/)

4. **附件与部署隔离。** 浏览器脚本不能手工设置 `Content-Length`，现有原生上传接口要求定长原始 PNG/JPEG。用目标浏览器及代理验明对定长 `Blob` 的传输；若采用 Web 上传适配层，限定请求与像素预算并复用现有验证和落盘。账号应用和 Web API 保持同源，可选专用应用域与静态官网、公开 `/s/` 分开。分享继续用现有公开路由及其独立授权。自建安装的代理文档应覆盖 HTTPS、实际上传分帧、私有响应禁缓存与流式通知。[附件 API](../../spec/attachment-api.md) · [分享规范](../../spec/share.md) · [官网部署](../operations/website-deployment.md) · [Fetch 请求头规则](https://fetch.spec.whatwg.org/#forbidden-request-header)

## 启动顺序与验收门槛

1. **先定契约。** 新增登录在线范围、失效/失败/关页交互、搜索和导出语义、同源部署方式与 Web 鉴权 ADR。复核其与原生 `/v1`、数据模型、分享和现有客户端的兼容性。涉及鉴权、同步、删除或迁移的变更走交叉评审。
2. **验证一条跨端闭环。** 在隔离环境接通登录 → 读列表 → 打开 → 保存，确认原生三端能看到 Web 写入，再从原生编辑回到 Web。覆盖 Web 和原生并发编辑出现冲突副本、请求已提交但响应中断、同账户多个标签页、设备被吊销、切号后的迟到回执、恢复 `epoch` 改变。使用现有一致性场景联调，补 Web 会话和读模型场景。[一致性场景](../../spec/conformance/scenarios.md) · [测试入口](../validation.md)
3. **完成账号功能和浏览器矩阵。** 补搜索、回收站、Markdown 导入导出、图片配额及粘贴、分享撤销；覆盖大笔记和大账号首屏、移动端输入法及键盘、浏览器权限受限、弱网和磁盘/配额失败路径。建议核验 Chromium、Firefox、Safari 的桌面或移动目标组合，重点实测 Android Chrome 与 iOS Safari。Web 验证与原生三端安装、覆盖升级和设备验收分别记录。[性能与交互基线](../history/release-scopes/client-0.2.0.md) · [0.2.12 验收项](../releases/0.2.12-validation.md)

本轮已核对仓库文档、源码路由、依赖和浏览器标准。浏览器原型、服务端启动、浏览器实机与四端联调安排在实现阶段验证。
