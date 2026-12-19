# desktop

本分支的原生应用 ID 为 `site.djhx.memo`，开发包使用 `site.djhx.memo.debug`。Windows 通过系统 Known Folder 获取根，Linux 按 XDG 分层。[存储规范](../spec/client-storage.md#4-默认位置与路径解析)列出数据、配置、设备状态及缓存目录。首次使用新身份前先保全旧客户端的笔记和附件。[分阶段计划](../docs/client-storage-implementation.md)跟踪空间登记、目录迁移和备份恢复。

设置 → 偏好设置可导入和导出 JSON。导入预检通过后询问是否替换偏好，导出使用新文件名。设置 → 数据中的“检查本机存储”显示登记、待处理提交和待核验的数据库。

源码发行版本以[统一来源](../config/release.json)为准，规则见[统一发行版本](../spec/release-versioning.md)；公开、部署与验收事实见[发行记录](../docs/releases/)。下文旧版章节仅记录历史。

历史客户端 **0.1.10** 已公开发布，统一sunrise图形与中英文名称，支持当前笔记Markdown导出并调整删除留白；Windows日常0.1.8→0.1.10与Linux实际DEB覆盖升级通过，具体范围见[本轮记录](../docs/releases/0.1.10-validation.md)。Windows使用原签名更新目录，Linux继续DEB系统包管理。原0.1.7安装屏障与既有数据身份保持。

0.1.4 已公开发布，其三端验证、原发布签名和协议 2 部署记录见[发布验证](../docs/releases/0.1.4-validation.md)。

Windows / Linux Tauri 2 客户端。Rust 后端直接链接 core，本地前端在本目录内采用 Svelte + TypeScript + Vite，编辑器使用 CodeMirror 6；原生运行不依赖 Web 客户端部署。

可多选文件或从文件管理器拖入 1 至 9 张本地 JPEG 或 PNG 到源码编辑区或对照模式的源码侧。拖入时高亮目标区域，插入后可一次撤销整批。松开时按落点插入，不覆盖选区。保留选图与剪贴板粘贴。Windows 通过 WebView 文件事件接收图片，与粘贴共用有界传输。Linux 由 GTK 交付文件，前端使用一次性标识确认松手时的文档和落点。原生端校验并读取同一文件句柄，避免把文件路径当作正文写入。详见[图片插入与预览](../spec/client/image-input.md)。

此前 0.1.3 加入共享离线代码高亮，保留 0.1.2 控件修正、0.1.1 设计及 0.1.0 核心功能，包含托盘、未登录笔记、账号、Markdown、搜索、回收站、导出与同步。全局快捷键、开机自启继续暂缓；Windows 自动更新按 0.1.5 契约启用，Linux 当时暂缓自动安装更新。Windows 首先验收负责人当前的 Windows 10 22H2 x86_64，Windows 11 兼容性另行记录；Linux 默认 Ubuntu 24.04 x86_64，验证 Wayland/X11、输入法及 AppIndicator 环境。

在单篇笔记的分享面板中，可按导出权限选择纯文本、Markdown、PNG、PDF 或含图片的 ZIP。保存副本不会创建公开链接。已有链接到期或被撤销，也无法收回已经保存的副本。详见[单篇副本](../spec/client/note-transfer.md)和[公开链接](../spec/share.md)。

## 开发与构建

要求 Node 22.12+、Rust 1.99+；Linux 需要 GTK3、WebKitGTK 4.1、AppIndicator 开发包，Windows 需要 MSVC C++ 工具链与 WebView2。依赖版本及维护来源见 [ADR-0007](../docs/adr/0007-desktop-dependencies.md)。

```sh
cd desktop
npm ci
npm run format:check
npm run lint
npm run check
npm test
npm run build
npm run tauri dev
```

修改 Linux 编辑器绘制时，另跑[选区浏览器回归与 WebKitGTK 验收](../docs/verification/linux-editor-selection.md)。浏览器回归复用 Web 端的 Playwright 测试工具。

原生检查在 `desktop/src-tauri/` 执行 `cargo fmt --check`、`cargo check --locked`、`cargo clippy --locked -- -D warnings` 和 `cargo test --locked --release --bin djhx-memo`。Linux 打包：`npm run tauri build -- --config src-tauri/tauri.linux.conf.json --bundles deb`；Windows 原生环境打包：`npm run tauri build -- --bundles nsis`。生成物在 Cargo target 的 `release/bundle/deb/` 或 `release/bundle/nsis/`。Windows 安装器嵌入 WebView2 引导程序，缺失运行时时需要网络下载微软运行库。

Linux 包名为 `djhx-memo`，桌面按系统语言显示“阳墨随记”或“DJHX MEMO”；GNOME 托盘需启用 AppIndicator 扩展。托盘宿主无法确认时，窗口明确提示“关闭后退出”，不会隐藏到无法恢复的位置。

前端经 `core_invoke` 调用[笔记 JSON 桥接](../spec/core-bridge.md)，显示偏好经原生 `read_presentation` 和 `write_presentation` 读写。系统 keyring 按应用 ID 隔离，不可用时账号凭据仅驻留进程并有提示。编辑缓冲在提交成功前保留，保存失败可复制或另行导出 Markdown 救援。

见 [产品规范](../spec/product-v1.md)、[UI 接口](../spec/core-api.md)、[桌面验证记录](../docs/desktop-validation.md) 与 [三端验收](../docs/validation.md)。

安装包归档在仓库根目录 `dist/linux/` 和 `dist/windows/`，各有 `SHA256SUMS`。包内 `licenses/` 携带 core、桌面 Rust 与实际打入前端的 npm 依赖许可证原文；生成方法见 ADR-0007。当前验证环境和剩余验收项以桌面验证记录为准，候选包不代表 v1 发布验收已完成。

## 语言、外观与时间

设置 → 偏好设置提供“跟随系统 / 简体中文 / English”、外观“跟随系统 / 浅色 / 深色”与显示时区“上海 / UTC / 跟随系统”。默认语言和外观跟随系统，中文系统使用简体中文，其余语言回退英文；显示时区独立默认为 `Asia/Shanghai`。跟随系统动态响应语言和明暗变化。Linux GTK3/WebKit 对 GNOME 新外观设置的媒体查询可能不一致，因此原生层优先读取桌面 portal 的 `org.freedesktop.appearance/color-scheme`，无明确偏好时回退 GNOME `gsettings`；仅在跟随系统模式每 2 秒异步检查，与应用显式主题设置分离。其他平台采用系统 WebView 媒体查询。设置写入原生配置根的 `preferences.json`，重启有效，与账号同步和操作系统设置独立。

注册/登录表单首次默认地址为 `https://memo.djhx.site`，可输入其他 HTTPS 地址。切换外观或语言会保留正在填写的地址与已保存账号的归属。应用内中文名和窗口标题为 **阳墨随记**，英文为 **DJHX MEMO**。图标衍生资源及更换流程见[品牌设计说明](../docs/brand-guidelines.md)。

双语文案集中在 `src/lib/i18n.ts`，偏好解析与日期格式集中在 `src/lib/preferences.ts`；新增可见文案应补齐两个语言和相同插值参数。错误按 core 错误码及已知安全的外壳消息映射，不展示任意原始异常。账号与设备自定义名称、笔记内容和导出 UTC 时间保持原样。CodeMirror 通过 compartment 更新占位符和可访问名称，主题通过成对颜色变量更新，切换偏好不重建编辑器或清空撤销与组合输入。设置关闭使用固定 36×36 点击区域内的 20×20 SVG，避免不同平台字体基线和默认按钮内边距裁切图标。

Windows 安装器使用 `src-tauri/windows/installer.nsi`，基于已锁定版本的[上游模板](https://github.com/tauri-apps/tauri/blob/tauri-cli-v2.12.4/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi)（按 MIT 分发）。安装注册以应用 ID 区分，按用户默认安装到 `%LOCALAPPDATA%\Programs\site.djhx.memo`。新安装使用独立的开始菜单文件夹，卸载保留笔记、偏好和更新安全记录。Linux 继续使用名为 `djhx-memo` 的 DEB，系统包管理器可能替换旧程序，新程序使用独立的数据根。

## 0.1.1 界面预览

界面采用共享的纸白/炭灰与品牌绿语义色、系统字体及 4/8 间距。60px 导航保留新建、笔记、回收站和设置；列表顶部显示当前视图和空间。普通列表的更多菜单提供导入笔记和导出笔记 (ZIP)，回收站单独导出。账号管理从侧栏设置进入。编辑器更多菜单提供删除/恢复、复制与当前文字导出。底部紧凑状态可展开查看本地保存、云同步与最近同步时间，并保留手动同步入口；保存失败救援、凭据失效、冲突及恢复提示仍直接显示。

通用操作使用离线随包的 Lucide 线性图标，来源和许可见[共同界面设计说明](../docs/ui-design.md)；Markdown 任务标记也使用同一静态 `check` 图标，用户 Markdown 不能注入 SVG。普通图标目标至少 36px，具备双语可访问名称与悬停提示。源码、预览和对照切换只隐藏相应面板，保留 CodeMirror 实例及撤销/组合输入状态；切换笔记仍先保存。本轮仅修改展示，不改 core、同步、鉴权或数据目录。实际构建记录见[桌面界面预览验证](../docs/desktop-ui-preview-validation.md)。

0.1.1 的紧凑导航、图标和菜单入口见[界面设计](../docs/ui-design.md)，本轮实际检查见[预览验证](../docs/desktop-ui-preview-validation.md)。

0.1.2 修正原生下拉控件的垂直内边距；复现、安装包和实际验证见[控件与滚动修正验证](../docs/client-fixes-0.1.2-validation.md)。

0.1.3 Linux最终构建、代码高亮与实际安装回归见[发布验证](../docs/releases/0.1.3-linux-validation.md)；公开附件和统一校验值见[客户端发布](../docs/client-release.md)。

## 隔离 WebView 冒烟检查

`node scripts/native-smoke.mjs` 使用 Node 22 自带的 WebSocket/CDP 连接显式开启调试端口的原生 WebView2，验证实际 Svelte、CodeMirror、Tauri 桥接和 SQLite。须使用独立 identifier 的 debug 配置及空本机空间；脚本只清理自己创建的合成笔记，不连接账号。

在本机忽略的配置文件中设置独立 `identifier`、`productName`，以 `npm run tauri build -- --debug --no-bundle --config <绝对配置路径>` 构建隔离实例。仅在该进程设置 `WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS=--remote-debugging-port=9223` 后启动，再运行脚本。脚本默认连接回环 9223，可通过当前进程 `DJHX_WEBVIEW_TEST_URL` 指定其他回环端口；截图写入忽略的 `.local/version014/`。完成后退出隔离实例并撤销环境变量。不要给正式实例启用调试端口。

该检查不代替任务栏/托盘的真实鼠标点击和中文输入法验收。

## 0.1.10品牌与单笔记导出

[版本契约](../spec/client-0.1.10.md)规定编辑页菜单导出点击时的UTF-8 Markdown正文，包含未保存编辑；列表/设置仍导出空间ZIP。文件名由core纯函数生成，原生文件对话框取消不提示成功。品牌配置/旧资源恢复遵循[固定流程](../docs/brand-change-workflow.md)。Windows可运行`python scripts/check-brand-installer.py --help`查看真实NSIS助手组件测试参数；正式覆盖安装仍需单独验收。

## 0.2.2 编辑器与下载源

设置→编辑器：Markdown格式检查默认关闭，只给提示；对照同步滚动默认开，工具栏可随时关闭。检查在随包Worker运行，750ms停输调度、2秒超时、最多200条；超过128KiB暂停实时检查，可检查一次，正文上限仍为1MiB。关闭时不启动引擎，不读取`.markdownlint*`或重写正文。新增依赖/许可见[ADR0021](../docs/adr/0021-desktop-markdownlint.md)。

更新设置中的官网、GitHub 或自定义镜像决定安装包下载地址，签名目录由官网提供。Linux 0.3.1 及更早版本通过浏览器下载 DEB 并手动安装。0.3.2～0.3.5 的应用内更新只面向通过安装检查的 Ubuntu 24.04 amd64 正式包。旧版过渡见[用户指南](../docs/quick-start.md#linux-软件更新)。

## Linux DEB 更新渠道

桌面按[DEB 更新契约](../spec/linux-deb-updates.md)选择签名目标。正式构建通过 [Linux 配置](src-tauri/tauri.linux.conf.json)启用 `official-deb` 特性。普通开发构建默认关闭。正式版还需匹配应用 ID、架构与实际执行路径。发行版名称和版本不参与渠道判断。开发包、无标记包和外部托管渠道不自动接管。

无需安装工具即可按偏好检查和取包。包身份验证使用系统 `dpkg-deb`。核验通过后可以另存。只有系统具备安装条件且用户明确选择「重启并更新」才申请系统授权。[打包配置](src-tauri/tauri.linux.conf.json)把 `apt`、`pkexec` 和 `acl` 列为推荐包。检查制品时同时核对自动追加的运行依赖、助手、计划检查器与 PolicyKit 策略。

[验收范围](../docs/client-0.3.6-development.md#本版验收范围) · [下载源运行手册](../docs/download-mirror-deployment.md)

## 笔记内查找和替换

在源码视图打开查找，展开替换行。键盘可用 `Ctrl+F` 查找和 `Ctrl+H` 替换。支持区分大小写、整词、正则和数字捕获组（如 `$1`）。默认按字面匹配，替换内容留空可删除命中。全部替换只处理当前笔记，一次撤销恢复。见[查找契约](../spec/client/search.md)。
