# Web 账号客户端验证记录

验证基于 `v0.2.12`（`b699ee9`）及其 Web 开发分支。Go 运行于专用 Ubuntu 24.04 VM，经真实 Nginx HTTPS 代理提供 `/app/` 与 `/web-api/`。Playwright 在 Windows 宿主访问 TLS 回环转发，使用一次性邀请、合成账号和图片。Web 默认关闭，测试环境显式开启附件上传和分享。[Web 契约](../spec/web-client.md) · [实施前验收清单](web-client-development.md)

## 实际检查

| 检查 | 结果 |
| --- | --- |
| Web 编译与单测 | `npm run check` 零错误、零警告，Vitest 4 项通过，生产构建成功并生成实际打包依赖的许可文本。主 JS 包约 0.79 MB，Vite 提示单块超过 500 kB。 |
| 浏览器端到端 | HTTPS 隔离环境 30 项通过。覆盖 Chromium、Firefox、WebKit 和 WebKit 的 iPhone 13 视口/触摸环境。交互包含编辑与任务、普通删除撤销、设备吊销、Markdown 导入导出、刷新恢复未确认操作，以及浏览器生成的 PNG 上传、私有预览、单篇带图 ZIP。API 覆盖邀请码、Cookie/会话/账号隔离、分页和中文字面搜索、跨协议读写、冲突与不可复活、图片及公开分享撤销。 |
| 部署与大笔记 | HTTPS `/app/` 返回 200 和 `no-store`，缺失资源返回 404。未配置 Web 的同一 Go 二进制上 `/app/` 与 `/web-api/session` 均返回 404。独立的 1 MiB 合成笔记按字节回读一致，尾部字面搜索返回正确片段，隔离环境单次查询耗时 33 ms。 |
| Go | Ubuntu Go 1.27.3 运行 `go vet -mod=vendor ./...`、`go test -mod=vendor -race -count=1 ./...`，通过。使用锁定版本在开发宿主生成 vendor 后送入隔离 VM。Web 专用测试覆盖 TLS 会话、准确吊销、双标签页 SSE、账号和游标约束、严格删除与选范围导出。 |
| Rust core 与 Go | Ubuntu release profile 的真实 HTTP 联调 14/14。新增用例用原生 `MemoApp` 创建、同步、更新笔记，Web 读取并写回同账号，迟到 Web 编辑生成冲突副本，原生端读取该副本。其余用例覆盖已有同步、批量删除、恢复、附件和分享契约。 |
| 桌面共享代码 | Windows 宿主执行桌面 Svelte 检查零错误、零警告，Vitest 69/69。 |
| Android 图形互通 | API 35 AVD、0.2.12 code 27 Debug QA 包。从 Web 实际创建笔记，在 Android 图形界面登录同一合成账号，打开并修改同一篇正文，Web 再次读取看到 Android 写入标记。 |
| 界面检查 | 实际 Chromium 渲染中文登录、桌面浅色和窄屏深色预览，核对导航、账号区、保存状态、列表和任务控件。 |

首轮浏览器发现云端保存文案和窄屏撤销不可见，复验修复。扩展图片套件发现 Firefox/WebKit 的 Canvas PNG 附带原生契约不接收的可选元数据，浏览器适配层已保留像素结构并清除这些元数据。带查询参数的导出请求也已补齐协议头。最终重跑前将 Go 编译输出与附件存储分离，恢复测试卷预留空间后，浏览器套件无跳过通过。

## 交叉复核与边界

PR #62 合并后的[账号态对齐评审](reviews/web-account-client-0.2.12.md)发现草稿持久性与公开分享确认阻断项；下述开发阶段测试通过不等于生产开放。

独立静态复核检查了账号作用域、Cookie 与原生凭据分流、Origin 和确切会话校验、严格删除的事务前置条件、SSE 旧会话关闭。复核反馈中的 HTTPS 传输与 Web 对外能力广告已修正。Web 与桌面使用同一 Markdown 安全渲染组件，浏览器附件适配按受信任账号接口获取字节，校验摘要和尺寸后显示。

现有 Android `ServerIntegrationTest` 在本分支和原样 `v0.2.12` Go 服务上均停于第 72 行。新账号处于首次引导时实际返回 `import_count=0`，旧测试在首次同步之前断言为 1。两个版本均完成注册。保留原测试断言，这一仪器用例记为基线未通过。[Android 用例](../android/app/src/androidTest/java/app/djhx/memo/ServerIntegrationTest.kt) · [首次引导契约](../spec/sync-bootstrap.md)

移动 WebKit 是浏览器引擎及移动视口回归。实体 Safari、Android 手机浏览器、不同平台的中文输入法和系统剪贴板组合仍需真机验收。Windows 和 Linux 原生窗口未逐端执行本轮同账号图形互通，签名安装包升级也未重验。本轮无生产部署、标签或发行操作。[设备与发行基线](releases/0.2.12-validation.md)

## 0.3.0 基线上的 Web 样式与搜索对齐

在 Windows 的本地 Web 页面运行 Playwright，用合成的会话、列表和详情响应隔离服务器数据。本次验证的是实际浏览器中的编辑器、样式和搜索交互。

搜索回归在 Chromium、Firefox、WebKit、移动 WebKit 配置各通过一次。用例检查普通列表无命中标记，搜索时标题和摘要显示服务端命中、计数可见，方向键移动焦点后按回车打开选中的笔记。[浏览器用例](../web/e2e/search-results.browser.spec.ts)

**源码编辑器切换实测**。使用 Chromium 桌面引擎，在无查询的列表打开 A（标题加 450 行正文），聚焦编辑器后按 Ctrl+End、Shift+Home 选中最后一行。打开 B，再打开 A，重新聚焦，读取 CodeMirror 滚动容器的 scrollTop 和 DOM 选区。窄屏通过返回列表按钮切换。基线与样式改动后均会丢失位置和选区。以下为改动后的测量，单位为 CSS 像素。

| 视口 | 离开 A 前 | 返回 A 后 |
| --- | --- | --- |
| 1440 × 800 | 10913 px，选中最后一行 | 0 px，选区为空 |
| 390 × 800 | 13003 px，选中最后一行 | 0 px，选区为空 |

Web 按文档键重新挂载编辑器。此轮记录切换行为；未实施文档视图缓存，也未测量预览模式和实体手机。
