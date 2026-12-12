# v1 产品与技术契约

源码发行版本见[唯一来源](../config/release.json)，管理规则见[统一发行版本](release-versioning.md)。协议和数据库迁移分别按各自契约演进；公开、部署与验收事实见[发行记录](../docs/releases/)，不由源码版本推断。

| 文档 | 定义内容 |
|---|---|
| [client-0.3.3.md](client-0.3.3.md) | 桌面草稿首次保存、Web 搜索与笔记位置恢复、mxm CLI 首发及发行验收 |
| [client-0.3.2.md](client-0.3.2.md) | 0.3.2 发行范围：Linux DEB 应用内更新、桌面新建草稿进入编辑并聚焦、Linux 选区高亮 |
| [client-0.3.0.md](client-0.3.0.md) | 0.3.0 发行范围：原生客户端存储、桌面任务对齐与勾选、Linux 光标绘制 |
| [client-storage.md](client-storage.md) | 0.3.0 存储规范：site.djhx.memo、JSON profiles、三端分层目录、访问/迁移/备份恢复及 v1 前兼容边界 |
| [client-storage-s0.md](client-storage-s0.md) / [client-storage-api.md](client-storage-api.md) | S0 契约：JSON Schema/样例、ZIP64/age、提交/恢复、资源上限与原生接口 |
| [release-versioning.md](release-versioning.md) | 统一发行来源、递增、开发构建、tag 和版本检查 |
| [automated-release-deployment.md](automated-release-deployment.md) | 自动发行、Go/Web受限部署、备份/租约/推广顺序；设施及隔离验证见[实施记录](../docs/release-automation-validation.md)，首次正式发行按实际结果验收 |
| [client-0.2.14.md](client-0.2.14.md) | 首次同步、设备记录删除、桌面切换稳定性；0.2.14仅准备Release draft，实际制品见发行记录 |
| [cli-client.md](cli-client.md) | **阶段 5 已编码，候选验收进行中**：mxm 首版范围、平台、数据隔离、写入与同步、归档及更新契约 |
| [web-client.md](web-client.md) / [web-openapi.yaml](web-openapi.yaml) | Web 专项首版：同源账号登录、权威笔记读写、浏览器交互和验收 |
| [client-0.2.13.md](client-0.2.13.md) | **已实现，验收/开放中**：Web 账号端加固（草稿会话隔离、回执持久化、分享确认绑定）与 server 0.1.10 导出/搜索/附件边界 |
| [client-0.2.12.md](client-0.2.12.md) | **候选分支已实现，仍在三端验收**：Android 图文排版、剪贴板插图、带图分享与空间设置改版 |
| [website-home.md](website-home.md) | 静态官网首页双语、下载入口和交互式应用示例 |
| [attachment-auto-gc.md](attachment-auto-gc.md) | 云图片离线无人值守回收：连续观察、成套备份、实例绑定与按代次删除 |
| [client-0.2.11.md](client-0.2.11.md) | 账号图片容量界面、显式全账号功能范围与生产上传放行边界 |
| [attachments.md](attachments.md) | 0.2.10 Markdown 图片草案，基于 `v0.2.9`，覆盖本机与账号同步，协议 2 独立扩展，待实现 |
| [client-0.2.8.md](client-0.2.8.md) | 0.2.8 候选界面：空间标识与多选工具行、导入导出、低干扰状态摘要、Android 编辑菜单、桌面行号槽 |
| [client-0.2.7.md](client-0.2.7.md) | 开发中：回收站多选＋批量彻底删除（core 新增 `batch_purge`）、桌面行号、两端标题目录、桌面登录设备加载状态、Android 预览美化；实际结果见版本验证记录 |
| [client-0.2.3.md](client-0.2.3.md) | 已实施、验收中：桌面设置说明按需展开、设置高度稳定、工具栏图标化、列表多选去重、两端破坏性菜单位置对齐；实际结果见版本验证记录 |
| [client-0.2.2.md](client-0.2.2.md) | 已接入：桌面可选lint/双向同步滚动，Linux最新DEB入口，个人服务器主源/GitHub备用与三端切源；实际平台/部署边界见验证记录 |
| [client-0.2.1.md](client-0.2.1.md) | 已实现/公开：桌面空白页精简/三个按钮，Android搜索区域水平约束；实际矩阵见发布记录 |
| [client-0.2.0.md](client-0.2.0.md) | 已实现/公开：大笔记、Android离线交互、排版、jade图标及Windows默认目录；完整矩阵仍以[实际记录](../docs/releases/0.2.0-validation.md)为准 |
| [client-0.1.13.md](client-0.1.13.md) | 已实现/公开：桌面空白页、两段式Ctrl+W、固定本机＋当前选中账号及普通回收站搜索/来源/布局、Android基础列表；验收状态见[实际记录](../docs/releases/0.1.13-validation.md) |
| [client-0.1.11.md](client-0.1.11.md) | 0.1.11快捷键（Ctrl+W关闭到托盘、Ctrl+F笔记内查找、Ctrl+Shift+F全局搜索）与本地全文搜索（相关性、高亮、片段、范围过滤）；设计见 [快捷键设计](../docs/shortcuts-design.md) 与 [搜索功能详细设计](../docs/search-design.md)，验证见 [0.1.11 记录](../docs/releases/0.1.11-validation.md) |
| [client-0.1.10.md](client-0.1.10.md) | 0.1.10品牌更新固定流程、sunrise图标与中英文名称、单篇Markdown导出、危险操作留白 |
| [android-install-compatibility.md](android-install-compatibility.md) | Android0.1.9系统安装器兼容入口、失败分类与恢复；该补丁发布时Windows/Linux仍0.1.8，0.1.10已统一三端 |
| [client-0.1.8.md](client-0.1.8.md) | 0.1.8操作语义、账号入口、状态与更新排版、官网直链 |
| [client-0.1.6.md](client-0.1.6.md) | 0.1.6 本轮实现契约：多选、左滑、撤销、单个 Markdown 文件导入 |
| [automatic-updates.md](automatic-updates.md) | Windows/Android 自动更新、安装屏障和签名目录 |
| [linux-deb-updates.md](linux-deb-updates.md) | Linux DEB 应用内检查、下载校验、系统授权与回退 |
| [permanent-deletion.md](permanent-deletion.md) | 0.1.4 单条彻底删除、协议 2、Windows 托盘与桌面列表折叠 |
| [product-v1.md](product-v1.md) | 三端范围、编辑、账号、本机导入、托盘和产品验收 |
| [sync-protocol.md](sync-protocol.md) | 版本校验、冲突、重试、分页、恢复代次和客户端状态机 |
| [sync-bootstrap.md](sync-bootstrap.md) | 首次账号空间的一致快照与增量追赶（0.2.9 已实现，协议 2 可选扩展；部署状态另见验证记录） |
| [data-model.md](data-model.md) | 实体、存储边界、约束、迁移和术语 |
| [auth.md](auth.md) | 邀请注册、登录、设备凭据、注销和授权 |
| [api.md](api.md) / [openapi.yaml](openapi.yaml) | HTTP/SSE 行为说明与机器可读 API |
| [core-api.md](core-api.md) | UI 与核心库的接口职责和事件 |
| [core-bridge.md](core-bridge.md) | 当前 UniFFI/桌面 JSON 包装、调用与返回类型 |
| [error-codes.md](error-codes.md) | 稳定错误码和重试行为 |
| [conformance/scenarios.md](conformance/scenarios.md) | 首批一致性场景及期望结果 |

产品流程以 product-v1 为准，冲突与游标语义以 sync-protocol 为准，字段与 wire 类型以 data-model 及 OpenAPI 为准。发现文档冲突时先修正规范，不自行选择另一种实现。所有行为变化同步修改相关契约与场景。

v0.1 规划中关于冲突策略、Web 范围、共享前端的旧表述已由本基线替代。CI/CD 基础设施的取舍见 [ADR-0017](../docs/adr/0017-github-actions-ci.md)；其余架构取舍见 [ADR-0001](../docs/adr/0001-v1-baseline.md)。

## 尚未启用的提案

- [账号笔记分享](share.md)：只读链接、服务端授权生命周期、三端管理及验收契约，默认关闭，待独立评审和试点。
- Linux 0.3.1 及更早 DEB 使用浏览器和系统手动安装。0.3.2 候选遵循[应用内更新契约](linux-deb-updates.md)，AppImage、跨协议/schema 更新和信任根桥接继续暂缓。

0.1.6 的行为扩展以 [下一版本规范](client-0.1.6.md) 为准，已在0.1.6实现，实际检查见发布记录。独立 Web 的后续范围见 [Web 首版契约](web-client.md)。

## 0.2.13 基线修复分支

[三项修复契约](client-fixes-0.2.13.md)：首次同步快照配置、已吊销设备记录移除、桌面笔记切换。实施/验收状态另见修复验证记录，不表示已发布。
