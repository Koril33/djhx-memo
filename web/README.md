# Web 客户端

源码发行版本以[统一来源](../config/release.json)为准，规则见[统一发行版本](../spec/release-versioning.md)。Web 提供账号笔记的在线编辑与管理。每个官方或自建实例可单独启用同源入口 `/app/`。未提交文本可在同一账号下恢复，完整离线库和免登录本机空间另行评估。

行为、架构和开发验证分别见 [Web 首版契约](../spec/web-client.md)、[ADR-0026](../docs/adr/0026-web-client.md) 与 [开发计划](../docs/web-client-development.md)。原生桌面入口见 [desktop](../desktop/README.md)。

在单篇笔记的分享面板中，可按导出权限选择纯文本、Markdown、PNG、PDF 或含图片的 ZIP。保存副本不会创建公开链接。已有链接到期或被撤销，也无法收回已经保存的副本。详见[单篇副本](../spec/client/note-transfer.md)和[公开链接](../spec/share.md)。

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

## 插入笔记图片

账号开启附件上传后，在源码或对照模式的源码侧拖入、或使用图片按钮多选 1 至 9 张静态 JPEG 或 PNG。拖放指示线显示实际插入位置，松开不会覆盖已有选区。文件按顺序上传并一次插入，撤销一次即可移除整批引用。中途失败保留正文，已成功上传的图片仍按实例的附件策略处理。

## 查看笔记图片

登录后，在预览或对照模式点击已加载的图片，或聚焦后按 Enter。长图默认完整显示，双击细节放大，双击再次适应窗口。左右键在适应时翻图，放大后平移，PageUp 和 PageDown 可直接翻图。Esc 依次关闭菜单、信息和查看器。

复制需要浏览器允许写入图片剪贴板。支持文件保存窗口时可选择保存位置，取消后不会触发下载。其他浏览器显示「下载图片」，由浏览器决定保存路径。两种方式均保留笔记附件的原始 JPEG 或 PNG 字节。测试覆盖带链接图片、同图多次引用、屏幕外图片、文件内容和焦点恢复。

## 笔记内查找和替换

在源码视图打开查找，展开替换行。键盘可用 `Ctrl+F` 查找和 `Ctrl+H` 替换。支持区分大小写、整词、正则和数字捕获组（如 `$1`）。默认按字面匹配，替换内容留空可删除命中。全部替换只处理当前笔记，一次撤销恢复。见[查找契约](../spec/client/search.md)。
