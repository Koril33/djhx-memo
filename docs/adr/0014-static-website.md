# ADR-0014 静态官网构建

官网位于 [website/](../../website/README.md)，使用原生 HTML、CSS、SVG 和 ES 模块。交互范围见[首页契约](../../spec/website-home.md)。构建复用桌面前端已采用的 Vite 8.3.5，将资源打包为带内容哈希的静态文件。Vite 由 [Vite 团队](https://github.com/vitejs/vite)维护，采用 MIT 许可，确切传递版本由 npm 锁文件固定。

主标题改用系统无衬线字体，与导航和应用示例保持一致，移除先前自托管的 Noto Serif SC 子集。品牌图标使用本地资源，示意界面由 HTML、CSS 和内联 SVG 绘制。窗口切换遵循 `prefers-reduced-motion`。语言和主题偏好保存在本机 `localStorage`，主题默认跟随系统 `prefers-color-scheme`，并在 `<head>` 内初始化以减少首屏闪色。各平台链接的 `href` 由构建时生成，关闭 JavaScript 仍能访问安装包和 GitHub Release。命令行入口通过原生 `dialog` 展示安装步骤，复用静态 `details` 中的两平台链接。

构建后从根 LICENSE、统一图标许可和锁定 Vite 包复制随站许可。官网与同步服务共享域名，由 Nginx 将 `/v1` 及 `/healthz` 保持原样代理。缺失静态文件返回 404。示例内容仅在当前页面的内存中维护，随刷新重置。

仓库入口旁的 GitHub 标记属于 GitHub 品牌，来源及使用要求见[官方 Logos](https://github.com/logos)；项目 MIT 与 Lucide 许可不重新授予该商标权，也不表示 GitHub 背书。
