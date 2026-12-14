# 阳墨随记 / DJHX MEMO 静态官网

面向访客的单屏产品介绍、桌面和手机交互示例及安装入口。站点使用 HTML、CSS、SVG 和原生 ES 模块，入口为 `app.js`。架构见 [ADR-0014](../docs/adr/0014-static-website.md)。

## 页面与交互

- 左栏为衬线标题与拆分下载按钮，右栏展示可编辑的桌面和手机界面示例。窗口之间可切换前后顺序，编辑、计数、预览和笔记选中项共享。宽度 ≤ 880px 时为可滚动的单列布局，保留桌面示例和笔记切换。
- 「命令行 mxm」按平台显示 Linux 和 Windows 安装命令、脚本及归档链接。官网与 GitHub 来源可以切换。构建使用统一发行清单，根路径安装脚本由部署控制器从发行镜像核验后装入站点。
- 语言提供简体中文和英文，语言和主题选择保存在 `localStorage`。主题默认跟随系统，窗口和菜单动画遵循减少动态效果偏好。
- 下载按钮默认匹配当前系统。三端安装包通过个人源直接下载，菜单底部链接到当前版本的 GitHub Release。Vite 从 `downloads.json` 生成页面中的版本、地址及同名静态清单。关闭 JavaScript 时可直接访问菜单链接。
- 产品行为见[首页契约](../spec/website-home.md)。标题使用 [Google Fonts 的 Noto Serif SC](https://fonts.google.com/noto/specimen/Noto+Serif+SC) 2.003，600 字重。随站提供 Google Fonts 生成的 1640 字节 WOFF2 子集（`text=DJHX%20MEMO`），按 [OFL 1.1](fonts/OFL.txt) 分发。该文件的 SHA-256 为 `bef28b93fc81a3662f03f15af9f532f70310d19664324f292b4ae5b04926466d`。

在本目录使用 Node.js 22.12+ 和 npm：

```sh
npm ci
npm run dev -- --host 127.0.0.1
npm run build
npm run preview -- --host 127.0.0.1
```

将 `dist/` 中的文件交给静态文件服务器即可。`npm run build` 同时从规范来源生成 `dist/licenses/` 的项目、图标、字体和 Vite 许可。静态产物使用相对资源路径，可以在域名根目录或子目录托管。发布时保留同步 API 与健康检查的路由。步骤与回退见[运维](../docs/operations.md)及[实际部署记录](../docs/website-deployment.md)。品牌图标源自[品牌母版](../assets/brand/master.svg)。

安装包通过个人源和 [GitHub Releases](https://github.com/Koril33/djhx-memo/releases) 分发。发布新版本时，先上传并验证各平台附件与 SHA256SUMS，再更新页面的版本和下载地址。各平台可独立指定版本。官网 Logo 由统一品牌生成器维护。包名和校验流程见[客户端发布](../docs/client-release.md)。

## 下载回归与部署

构建后在仓库根目录执行 `python scripts/check-website-downloads.py --exercise-controls`。脚本用隔离的 Chromium/Edge 配置执行 JavaScript，核对版本、个人源附件、GitHub Release、语言和主题切换、菜单键盘操作及示例编辑。可用 `--browser <浏览器绝对路径>`、`--language zh-CN --dark` 选择主机配置。线上渲染检查使用 `--url https://memo.djhx.site/`。匿名下载与哈希独立核验。

部署必须包含同一次构建的整个 `dist/`，包括 HTML、哈希脚本/样式、下载清单和许可；使用新发行目录并原子切换站点链接，同时保留原 `updates/` 及 API 路由。不能仅替换 HTML 中的版本字符串：旧脚本仍可能重写下载地址。0.1.8 已复现这一历史问题，修正及实际线上检查见[验证记录](../docs/releases/0.1.8-validation.md)。服务器目录和连接参数属于发行主机配置。
