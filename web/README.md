# Web 客户端

源码发行版本以[统一来源](../config/release.json)为准，规则见[统一发行版本](../spec/release-versioning.md)。Web 提供账号笔记的在线编辑与管理。每个官方或自建实例可单独启用同源入口 `/app/`。未提交文本可在同一账号下恢复，完整离线库和免登录本机空间另行评估。

行为、架构和开发验证分别见 [Web 首版契约](../spec/web-client.md)、[ADR-0026](../docs/adr/0026-web-client.md) 与 [开发计划](../docs/web-client-development.md)。原生桌面入口见 [desktop](../desktop/README.md)。

## 构建与验证

在仓库根目录运行以下命令。Svelte 编辑器与桌面共享源码，需要两份锁文件的依赖。

```bash
npm --prefix desktop ci
npm --prefix web ci
bash scripts/validate-local.sh web
```

构建输出为 `web/dist/`，含 Web 资源及 `THIRD_PARTY_NPM_NOTICES.txt`。在 Linux 用当前分支构建 Go 服务，按[服务端说明](../server/README.md#web-账号客户端)指向该目录并启动。启用图片或分享需要相应的实例能力配置。

在隔离实例中准备两个合成账号。设置 `DJHX_WEB_TEST_URL`、`DJHX_WEB_TEST_USER`、`DJHX_WEB_TEST_PASSWORD`、`DJHX_WEB_TEST_USER_B`、`DJHX_WEB_TEST_PASSWORD_B`，可用 `DJHX_WEB_TEST_INVITE` 增加一次性注册测试。浏览器测试覆盖删除、恢复和彻底删除的断网重试、明确拒绝后的回执清理及重新登录隔离。在已启用图片和分享的隔离实例设置 `DJHX_WEB_TEST_EXPECT_SHARING=1`，检查私有图片、公开链接、撤销后重新确认正文及轮换期间切换设置或丢失响应后的恢复。只在回环自签名测试实例使用 `DJHX_WEB_TEST_SELF_SIGNED=1`。从 `web/` 运行以下命令。

```bash
npx playwright install chromium firefox webkit
npm run test:e2e
```

开发热更新可从 `web/` 运行 `npm run dev`。可将 `DJHX_WEB_DEV_API` 指向隔离的 Go 监听地址，Go 使用 `--dev-http --web-origin http://127.0.0.1:4173`，浏览器访问 `http://127.0.0.1:4173/app/`。发布验收使用正式构建、HTTPS 与实际代理路由。

## 笔记内查找和替换

在源码视图打开查找，展开替换行。键盘可用 `Ctrl+F` 查找和 `Ctrl+H` 替换。支持区分大小写、整词、正则和数字捕获组（如 `$1`）。默认按字面匹配，替换内容留空可删除命中。全部替换只处理当前笔记，一次撤销恢复。见[查找契约](../spec/client/search.md)。
