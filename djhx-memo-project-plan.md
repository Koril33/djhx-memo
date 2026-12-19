# djhx-memo 项目计划

本文保留最初计划及按日期追加的历史状态，不作为当前发行版本来源；源码版本见[唯一来源](config/release.json)，规则见[统一发行版本](spec/release-versioning.md)，实际发布与部署见[发行记录](docs/releases/)。

## 0.3.11 编辑、图片和分享

本版覆盖桌面、Web 与 Android 的编辑、图片预览和单篇分享体验。首行仅作视觉强调，继续允许空行和图片。长文编辑与大纲、图片刷新、公开链接及 Android 系统收发见[产品规范](spec/client/experience-0.3.11.md)、[分轮验证](docs/client-0.3.11-development.md)和[发行前复核](docs/reviews/0.3.11-release.md)。正式制品与公开状态见[发行记录](docs/releases/0.3.11-validation.md)。

## 0.3.10 开发

编辑器支持批量插图，桌面和 Web 拖入时提示落点。各端缩短导出菜单。Android 修复设置页跳动与底部透出列表，精简编辑菜单，支持账号笔记列表下拉同步。详见[图片输入](spec/client/image-input.md)、[列表操作](spec/client/list-actions.md)、[原生设置](spec/client/native-settings.md)和[开发验证及交叉评审](docs/reviews/0.3.10-development.md)。

## 0.3.9 发行准备

本轮包含 mxm 首次同步、Linux 深色窗口白边、桌面空闲存储提示、桌面拖入图片和 Android 拍照、Android 分组设置，并配套调整官网字标和 CLI 下载弹窗。范围、已修正问题与验证边界见[独立交叉评审](docs/reviews/0.3.9-release.md)。CDN 方案另行评估。

## 历史发行范围

### 0.3.8

2026-12-15 确认 [0.3.8 范围与验收](docs/client-0.3.8-development.md)包含四端看图与同篇翻图、Windows 窗口缩放白边、[mxm 11 项修复](docs/mxm-stability-plan.md)。已完成 [CLI 设计交叉评审](docs/reviews/mxm-0.3.8-design-review.md)，已补齐原调查分支缺失的白边实现。[代码评审与修订](docs/reviews/0.3.8-release.md)和[CLI 验证](docs/verification/mxm-0.3.8.md)记录开发期检查，安装、升级与线上状态见[发行与验收记录](docs/releases/0.3.8-validation.md)。

### 0.3.7

实际交付见[发行记录](docs/releases/0.3.7-validation.md)。以下为当时计划。

候选范围包含站长初始化、日常配置、账号及服务管理、通知和运维回执，见[产品计划](docs/instance-admin-plan.md)、[行为规范](spec/instance-admin.md)与[自托管指南](docs/instance-admin-guide.md)。同时整合[四端笔记内替换](spec/client/search.md)与 [Web 交互修正](spec/web-client.md)。同步纳入[官网 CLI 下载](spec/website-home.md)和[生产跨版本迁移授权](docs/production-release.md)。实际结果以发行记录为准。

计划纳入[原生 Linux 编辑器选区修复](spec/client/editor.md#linux-光标绘制)。发行验收需用候选安装包核对源码与分屏的跨行选择、换行标记和切换笔记后的光标，见[桌面选区回归](docs/verification/linux-editor-selection.md)。

### 0.3.6

实际交付见[发行记录](docs/releases/0.3.6-validation.md)。以下为当时计划。

本次范围为 [Linux DEB 跨发行版更新](spec/linux-deb-updates.md)和 [#89 的发布后修正与测试](docs/reviews/0.3.5-boundaries.md)。前者尚未编码或验证，后者已有独立分支实现和部分实测。两者均待整合验收。见[实施计划与验收标准](docs/client-0.3.6-development.md)、[决策依据](docs/adr/0037-deb-update-capabilities.md)和[独立交叉评审](docs/reviews/client-0.3.6-scope-review.md)。

### 0.3.5

实际交付见[发行记录](docs/releases/0.3.5-validation.md)。以下为当时计划。

产品范围为[原生自动更新](spec/automatic-updates.md)与[桌面设置改版](spec/client/native-settings.md)。目标及覆盖范围见[开发计划与验收](docs/client-0.3.5-development.md)和[交叉评审](docs/reviews/client-0.3.5-scope-review.md)。

已经合入的[发行状态查询重试与公开附件分段核验](spec/automated-release-deployment.md)以及[按主题整理的规范](spec/README.md)随本版交付。发行前按[生产发行操作](docs/production-release.md)核对服务器部署工具版本与模块完整性，单独记录生产核验。制品、部署和设备验收分别记录。

### 0.3.3 与 0.3.4

桌面草稿首次保存修复、Web 笔记本和搜索改进、Windows/Linux 的 `mxm` 首版纳入 [0.3.3 范围](docs/history/release-scopes/client-0.3.3.md)。[整合验证](docs/releases/0.3.3-validation.md)后正式构建在 Windows CLI 补全验收处失败，后续修正见 [0.3.4 验证](docs/releases/0.3.4-validation.md)。

### 0.3.2 客户端发行范围

Linux DEB 应用内更新、桌面新建笔记进入编辑模式并聚焦正文，以及 Linux 选区高亮修复。见[发行范围](docs/history/release-scopes/client-0.3.2.md)、[开发与验收计划](docs/history/plans/client-0.3.2-development.md)和[生产恢复及验收记录](docs/releases/0.3.2-validation.md)。

### 0.3.0 客户端开发范围（历史计划）

维护者确定本次范围包含存储和应用身份重设计，以及桌面 TODO 对齐、预览勾选闪动和 Linux 光标绘制残影三项修复。按[发行契约](spec/client-0.3.0.md)与[开发验收计划](docs/client-0.3.0-development.md)实施。存储使用 `site.djhx.memo`，profiles 保留 JSON，v1 前可重建身份和布局，实施前先保全实际数据。以下历史版本中的旧 ID 与当时的身份保持约束保留原背景。

## 原始计划与历史增量

- 版本：v0.2，v1 实施基线
- 日期：2026-11-03
- 状态（2026-11-22更新）：0.2.2已实现/公开，官网、个人源镜像、latest DEB与签名current13已部署并核对；真实覆盖升级及完整v1矩阵独立验收，七天试用已由维护者确认完成
- 当前记录：[0.2.2发布/验证](docs/releases/0.2.2-validation.md)、[生产部署](docs/releases/0.2.2-deployment.md)、[开发文档](docs/client-0.2.2-development.md)及[规范](spec/client-0.2.2.md)；0.2.2纳入桌面lint/同步滚动、Linux最新DEB入口及个人服务器主下载/三端切源。Linux自动更新仍暂缓。下文此前准备/决策/未实施表述保留历史时间含义。
- 客户端增量（2026-11-08）：0.1.1 统一界面预览，服务端与 core 保持 0.1.0 行为；实际检查见[界面设计与验证入口](docs/ui-design.md)。
- 后续修正（2026-11-08）：0.1.2 验证并修正桌面原生下拉文字裁切及 Android 源码滚动，实际结果见[增量验证](docs/client-fixes-0.1.2-validation.md)。
- 本文替代 v0.1 草案；行为只在 [spec](spec/README.md) 中定义，历史草案可通过 Git 查看。

0.1.4 增量（2026-11-11）：维护者批准[单条彻底删除及桌面操作契约](spec/permanent-deletion.md)，先更新规范再实施；本轮只验证 Windows/Android，Linux 测试和打包交其他主机。独立同步/迁移评审另行完成。 后续发布轮的三端实际测试及已完成的独立评审见[0.1.4 发布验证](docs/releases/0.1.4-validation.md)，完整设备矩阵仍待完成；7 天试用已由维护者确认完成。

## 1. 目标与范围

Windows、Linux、Android 沿用原生三端验收矩阵。浏览器账号访问见 [Web 契约](spec/web-client.md)及[开发和验证计划](docs/web-client-development.md)。命令行使用独立的本机数据集，见 [mxm 契约](spec/cli-client.md)与[开发和验收计划](docs/cli-development-plan.md)。

让项目负责人在 Windows、Android、Linux 上日常记录 Markdown 笔记，本地断网可用，联网自动同步到自有服务器。面向个人与少数受邀朋友，不做公开社区服务。

v1 必须交付：三端客户端、桌面托盘、本地保存、邀请码注册登录、云同步、Markdown 源码编辑与预览、任务勾选、搜索、冲突副本、回收站、设备吊销、本地导出，以及服务端部署和恢复说明。具体流程和边界见 [产品规范](spec/product-v1.md)。

以下为 v1 三端基线当时暂缓的范围：独立 Web 客户端、Apple 客户端、全局快捷键、系统分享、开机自启、附件、多人协作、端到端加密、自动墓碑清理、完整版本历史 UI。后续专项或增量以各自规范为准。CI/CD 采用 GitHub Actions 做构建、测试自动化与发布草案（见 [ADR-0017](docs/adr/0017-github-actions-ci.md)）。

自动升级（2026-11-11）已按维护者要求进入[三端方案设计](docs/automatic-update-design.md)，完成[17 个 Rust GUI 软件调研](docs/research/rust-gui-auto-update-survey.md)。2026-11-12 已形成 [0.1.5 Windows/Android 实现](spec/automatic-updates.md)及[本机验证](docs/client-updates-0.1.5-validation.md)，2026-11-13 已完成[公开发行及 Windows 目录部署](docs/releases/0.1.5-validation.md)，Android 原证书正式包已在后续补齐；Linux DEB 已构建，自动安装仍为后续范围。

0.1.6增量（2026-11-13）：加入[多选、左滑、普通删除撤销与单个 Markdown 导入](spec/client-0.1.6.md)。维护者已授权本轮实现、三端测试/打包/发布及0.1.5升级验证，见[实际记录](docs/releases/0.1.6-validation.md)；Web继续暂缓。

0.1.8增量（2026-11-14）：完成[七项界面/官网下载整理](spec/client-0.1.8.md)，三端正式包、完整官网和签名更新目录已公开；保留0.1.7实时同步安装屏障修正。独立账号/平台评审与实际升级边界见[发布记录](docs/releases/0.1.8-validation.md)，core0.1.7/server0.1.4/协议及schema不变，完整v1仍未完成；7天试用已由维护者确认完成。

0.1.9/0.1.10增量（2026-11-14/15）：0.1.9为Android单端安装兼容补丁，Windows/Linux继续0.1.8；0.1.10统一sunrise品牌、中英文名称与单篇Markdown导出，server仍0.1.4。实际发行与升级记录见[0.1.9](docs/releases/0.1.9-validation.md)、[0.1.10](docs/releases/0.1.10-validation.md)；完整设备矩阵和v1清单仍未完成；7天试用已由维护者确认完成。

0.2.0 开发前准备（2026-11-16）：维护者已确定 M2 大笔记性能、Android 离线/联网交互、Markdown 编辑排版、jade-ivory 三端及官网图标、新装目录五项范围，见[目标规范草案](spec/client-0.2.0.md)及[可行性/决策/验收矩阵](docs/client-0.2.0-development.md)。允许大笔记简化高亮，保留 Markdown 语义与现有界面配色；图片仍暂缓。该文档基于当时0.1.10，仅完成准备，未编码或发布0.2.0，不自动并入0.1.13；完整v1未完成，7天试用已由维护者确认完成。

0.1.11/0.1.12增量（2026-11-20）：0.1.11已实现快捷键及两端搜索，追加0004使local schema升至4；0.1.12精简桌面列表头与Android搜索chips/高亮，三端/core 0.1.12、Android code13，server0.1.4/协议2保持。最新代码、提交与公开状态核对见[0.1.13 记录](docs/releases/0.1.13-validation.md)，设备验收不因版本公开而自动通过。

0.1.13开发前定稿（2026-11-20）：桌面空白页与两段式Ctrl+W、固定本机＋当前选中账号及普通回收站搜索、来源/结果布局、Android基础列表续写纳入目标；标题栏只记录。见[目标契约](spec/client-0.1.13.md)和[完整开发文档](docs/client-0.1.13-development.md)。本轮仅文档，未开发产品代码、升级版本或发版。

## 2. 已确定的技术方案

2026-11-21补记：0.1.13实际实现/Release已确认，设备与覆盖升级仍以[发布记录](docs/releases/0.1.13-validation.md)为准。0.2.0现以该版[重新复审](docs/reviews/client-0.2.0-plan-review.md)，保留五项范围及Q1–Q4待决策；维护者已确认新玉白母版并追加授权多端图标/官网favicon替换，已完成[资源接入与本地检查](docs/brand-jade-ivory-validation.md)，尚未部署或发新版，其他工作包仍待实施。

| 模块 | 方案 | 职责 |
|---|---|---|
| core | Rust + rusqlite + 随包 SQLite；UniFFI | 本地数据库、待发送操作、同步状态机、搜索、导出 |
| server | Go + SQLite WAL；SSE | 账号、设备凭据、权威版本、幂等、变化日志、通知 |
| Android | Kotlin + Jetpack Compose | 原生 UI、生命周期与后台任务适配 |
| Windows / Linux | Tauri 2 + Svelte + TypeScript + Vite；CodeMirror 6 | 编辑、预览、托盘、文件与窗口集成 |
| 协议 | HTTP JSON `/v1` + OpenAPI 3.1 | 跨语言行为契约 |
| 质量 | 本地自动检查 + 三端真机/系统验收记录；构建与可自动化测试由 GitHub Actions 承担 | 远程 CI 不替代真机验收 |

前端代码在 `desktop/` 内组织，v1 不提前建立共享 Web 包。Go module 使用 `git.djhx.site/koril/djhx-memo/server`，Rust crate 使用 `djhx-memo-core`，Android application ID 使用 `app.djhx.memo`。

关键取舍及依赖引入流程见 [ADR-0001](docs/adr/0001-v1-baseline.md)。具体依赖版本在工程初始化时复核、锁定；尚未选定的底层实现库不阻塞已确定的产品行为。

## 3. 实施顺序与验收关口

| 阶段 | 交付内容 | 通过条件 |
|---|---|---|
| M0 文档与技术验证 | 本轮文档基线；下一轮完成契约评审、工具链、绑定/托盘小验证与本地检查入口 | 明确失败用例；Android 调 core 读写 SQLite；Windows/Linux 显示可恢复窗口的托盘；记录工具版本 |
| M1 本地垂直流程 | core 本地 CRUD、迁移、搜索、回收站、导出；桌面与 Android 最小 UI | 三端未登录即可编辑；正常重启保留已提交内容；保存失败不显示成功 |
| M2 账号与同步 | Go 服务端、邀请注册/登录、设备管理、变化日志、core outbox、SSE 与重试 | 一致性场景通过；越权隔离通过；本机笔记导入可恢复、可重复执行 |
| M3 三端体验完成 | Markdown 预览与任务勾选、冲突提示、Windows/Linux 托盘、Android 后台恢复 | 三端功能对齐；中文输入法、关闭/退出、离线与登录过期流程通过 |
| M4 自用候选版本 | 安装包、Debian 部署、异地备份、恢复演练、全链路测试 | Windows 安装包、Linux `.deb`、Android APK 可安装；三端互通；恢复流程验证 |
| M5 日常试用与 v1 发布 | 连续 7 天实际使用（已由维护者确认完成），修复影响记录和同步的问题 | [验收清单](docs/validation.md) 完成，无未解决的数据丢失、串账号或不可恢复保存故障 |

M1 与 M2 可在契约评审后按模块分工推进；先贯通本地保存，再联调同步。Windows 的早期调试顺序不降低 Android、Linux 的首版验收要求。不得把空测试框架通过作为同步实现验收。

## 4. 当前实施进展（2026-11-19 更新）

Go 服务端、Rust 核心、Tauri 桌面与 Android 工程已经实现，提交锁文件和本地检查入口。Go 自动检查与本地 Debian 13 VM 部署/重启/恢复演练通过；核心单元与真实 Go 多库联调通过，独立评审发现的凭据竞态已修复。2026-11-05 恢复后已产出签名 Android APK、Linux deb 和 Windows 原生 NSIS 安装包，并完成模拟器/实际桌面的部分安装、编辑及重开验证；完整设备矩阵仍待验收。

实际证据以 [验证索引](docs/validation.md) 与各模块记录为准。M4 的三种安装包必须逐一安装；M5 的物理 arm64 Android、未覆盖桌面输入法/系统组合仍不能提前通过；连续 7 天使用已由维护者确认完成。2026-11-07 按项目负责人授权完成 `memo.djhx.site` Debian 12 候选服务部署与公网 TLS/同步/SSE 检查，证据见 [云部署记录](docs/cloud-deployment.md)；异地副本按其选择定时拉取到本机，关机限制见 [备份说明](docs/backup-local.md)。

## 5. 最初实施建议（保留为阶段顺序）

1. 逐条评审 [同步协议](spec/sync-protocol.md) 和 [一致性场景](spec/conformance/scenarios.md)，重点检查并发编辑、删除和备份恢复。
2. 验证本机 Rust/Go/JDK/Android SDK/Node 工具链，建立最小 Cargo、Go、Android 与 Tauri 工程，记录锁文件。
3. 优先验证三个风险：UniFFI 在 Android 上的 SQLite 读写与事件回调；Linux 实际桌面的托盘与中文输入法；Windows 关闭到托盘及退出落盘。
4. 再实现一个完整本地流程：未登录创建笔记 → 本地提交 → 退出重开 → 搜索 → 删除恢复 → 导出。此流程稳定后接入账号和同步。

## 6. 决策与实施边界

v0.2 文档基线轮次仅完善文档；随后已完成本机开发环境安装、仓库外探针与业务实现，见 [Linux 开发说明](docs/dev-setup-linux-portable.md) 和验证记录。规范中的“必须”仍是验收要求，代码存在不等于所有目标设备已通过。

后续以独立分支提交；GitHub Actions 承担构建与可自动化测试，本地检查、交叉评审与真实设备验收仍必须执行。同步、迁移、鉴权的高风险实现需独立评审后才能合并或投入真实数据使用。暂不需要项目负责人继续选择产品方案；实现中遇到与既定范围不兼容的限制时记录 ADR 并说明。
