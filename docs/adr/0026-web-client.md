# ADR-0026 首版 Web 采用同源账号在线架构

## 0.3.11 桌面与 Web 交互一致性

开发分支采用以下设计，详见[试用记录](../verification/0.3.11-preview.md)。按[共同体验](../../spec/client/experience-0.3.11.md)复用编辑、预览、分享与状态交互。浏览器在同源会话内协调分区导航、查询、分页游标和地址栏，保留账号在线模型和草稿恢复机制。目标列表加载失败时不能先丢弃原文档。单篇副本见 [ADR-0040](0040-note-transfer.md)。无需引入桌面原生桥或修改服务端会话协议。

## 0.3.10 图片输入补充

Web 和桌面复用编辑器的文件落点检测、反馈和引用编辑行为。浏览器通过 File 逐张调用现有同源接口，整批成功后提交一次正文编辑，避免引入额外的批量上传协议。已传对象的回收仍由服务端管理。原生文件句柄和拖放授权留在桌面进程。

- 状态：本专项实施方案，待实现和交叉评审。
- 行为契约见 [Web 首版](../../spec/web-client.md)，历史方案比较见 [Web 可行性评估](../research/web-client-feasibility.md)。

## 背景

在 0.2.12 基线上增加第四个客户端。原生客户端由 Rust core 在本地 SQLite 内处理笔记、索引、待发送队列和同步。浏览器无法直接使用 Tauri 桥、平台凭据库或原生 SQLite。当前 Go 服务已有权威笔记、账号会话、同步与附件能力，HTTP Pull 面向有本地库的客户端，返回不可变变化日志。

## 决策

1. 同一个 Go 实例提供可独立启用的 `/app/` 与 `/web-api/`。官网、公开分享和原生 API 保持独立路由。自建用户把 Web 部署到自己的服务来源，每个实例各自建立浏览器会话。
2. Web 登录适配同一套设备认证、邀请注册和吊销语义。浏览器只持有 `HttpOnly`、`Secure`、`SameSite` 的会话 Cookie 和用于绑定请求的 `session_tag`。仅浏览器端点读取 Cookie；写入复核确切 Origin、会话和 epoch。原生 API 保持自己的 Bearer 凭据和 HTTP 契约。浏览器 SSE 响应在会话失效时关闭。
3. Svelte、CodeMirror、Markdown 展示和样式按稳定边界复用。平台交互通过浏览器适配；保留现有 native 构建、桌面运行期集成和 Android 原生编辑器。业务裁决沿用 Go Store，Web HTTP 层增加权威分页、详情和搜索读模型，以及显式白名单适配。写入复用现有事务、版本、幂等和事件规则。
4. 浏览器只保存必要草稿和待确认状态供人工恢复，账号正文以服务端为权威。先保证在线编辑与失败保全，再在单独立项中衡量完整离线空间。SQLite WASM/OPFS 会增加持久性、清理、跨标签并发及存储迁移的浏览器验证成本。
5. 复用 Go 标准库、项目既有 Svelte/Vite/TypeScript/CodeMirror 和安全 Markdown 组件。具体版本沿用当前锁定，构建同时生成随附许可。任何新增运行或测试依赖须先记录锁定版本、许可、维护来源和用途，参考 [Go 依赖决策](0006-server-dependencies.md)与[桌面依赖决策](0007-desktop-dependencies.md)。

## 影响

Web 的同源账号体验可逐步覆盖现有云功能。若服务断开，已打开正文和草稿需要保全；完整浏览、检索和提交依赖实例在线。Web API 加入后需要单独验证会话边界、账号隔离、权威搜索负载、长连接和资源限额。以禁用配置撤回 Web，隔离环境实际验证原生端和公开分享不被撤回操作影响。

## 依赖与许可

- Svelte、Vite、CodeMirror、Marked 和 markdownlint 沿用桌面锁定基线及许可证。Web 发布物带实际打包依赖的上游许可文本。 [桌面依赖 ADR](0007-desktop-dependencies.md) · [Markdown lint ADR](0021-desktop-markdownlint.md)
- 新增 `highlight.js` 11.11.1（BSD-3-Clause，Highlight.js 维护者的正式 release）在浏览器预览端高亮指定语言的 fenced code，保留普通文本回退。只打包 common 语言子集。 [上游发行](https://github.com/highlightjs/highlight.js/releases/tag/11.11.1) · [上游许可证](https://github.com/highlightjs/highlight.js/blob/11.11.1/LICENSE)
- 新增测试专用 `@playwright/test` 1.65.2（Apache-2.0，Microsoft Playwright 维护），同一套交互回归覆盖 Chromium、Firefox 和 WebKit，不随生产构建分发。 [上游浏览器文档](https://playwright.dev/docs/browsers) · [上游许可证](https://github.com/microsoft/playwright/blob/v1.65.2/LICENSE)

## 实例体验补充

账号下拉菜单与实例欢迎页分工，前者处理当前账号操作，后者只展示站长明确公开的信息。Web 与桌面共用 CodeMirror 查找替换及样式，移动原生编辑沿用 Android 的 Editable。继续由服务端授权公开分享，暂停时单独提供撤销能力。
