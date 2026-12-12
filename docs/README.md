# 项目文档

源码发行版本见[唯一来源](../config/release.json)，规则见[统一发行版本](../spec/release-versioning.md)。公开、部署与验收事实见[发行记录](releases/)；产品行为以[spec](../spec/README.md)为准，协作规则见[AGENTS](../AGENTS.md)。

## 入口

- [0.3.3 发行范围](../spec/client-0.3.3.md)、[整合候选验证](releases/0.3.3-validation.md)和 [mxm 使用说明](../cli/README.md)。
- [0.3.4 候选验证](releases/0.3.4-validation.md)记录 Windows PowerShell 5.1 补全脚本的编码修复。

- 0.3.2：[三项发行契约](../spec/client-0.3.2.md) · [实施顺序与验收矩阵](client-0.3.2-development.md) · [范围评审](reviews/client-0.3.2-scope-review.md) · [实施交叉评审](reviews/client-0.3.2-implementation.md) · [发行与候选验证](releases/0.3.2-validation.md)。

- 0.3.0 开发：[发行范围与编辑器契约](../spec/client-0.3.0.md)、[开发与验收计划](client-0.3.0-development.md)。

- 存储专项：[存储规范](../spec/client-storage.md)、[分阶段实施计划](client-storage-implementation.md)、[ADR-0030](adr/0030-client-storage.md)、[设计交叉评审与修订复核](reviews/client-storage-0.3.0-review.md)。
- S0 契约与评审：[格式/预算](../spec/client-storage-s0.md)、[原生接口](../spec/client-storage-api.md)、[独立复核](reviews/client-storage-s0-review.md)。
- S1 应用身份与默认目录：[实现评审与验证](reviews/client-storage-s1-review.md)。
- S2 数据集、设备状态与偏好文件：[实现评审与验证](reviews/client-storage-s2-review.md)。

- 使用：[quick-start](quick-start.md)　安装、离线使用与接入自有服务器。
- 0.2.9 候选：[首次云同步修复与发布验证](releases/0.2.9-validation.md)。
- 客户端界面整理：[client-0.2.8-development](client-0.2.8-development.md)　讨论依据、改动前截图及[验证记录](releases/0.2.8-validation.md)。
- 开发：[dev-setup](dev-setup.md)　公共工具链入口（[Linux](dev-setup-linux-portable.md) / [Windows](dev-setup-windows.md)）。
- 架构：[architecture](architecture.md)　模块、数据流与跨端边界。
- 验收：[validation](validation.md)　本地检查与三端 v1 清单，[三端发布前虚拟机验收实施手册](release-vm-validation.md)。
- 运维：[operations](operations.md)　部署、备份、恢复；[云部署](cloud-deployment.md)；[下载镜像运行手册](download-mirror-deployment.md)。
- 版本：[统一发行规范](../spec/release-versioning.md)与[发行流程](client-release.md)。
- 版本治理验证：[脚本、CI 与构建记录](release-versioning-validation.md)。
- 自动生产发行：[操作入口](production-release.md)、[完整契约](../spec/automated-release-deployment.md)与[前期可行性验证](release-automation-feasibility.md)。
- 自动化实施：[脚本、GitHub、服务器隔离与安装记录](release-automation-validation.md)。
- Linux DEB 应用内更新：[产品契约](../spec/linux-deb-updates.md) · [方案对比与实施计划](linux-deb-updates-implementation.md)。
- CI/CD：[ci-cd-plan](ci-cd-plan.md)　GitHub Actions（决策见 [ADR-0017](adr/0017-github-actions-ci.md)）。
- 品牌：[brand-guidelines](brand-guidelines.md)　母版与尺寸；[brand-change-workflow](brand-change-workflow.md)　变更流程。
- 合规：[licensing](licensing.md)　[安全政策](../SECURITY.md)　[开源准备](open-source-readiness.md)　[AI 开发指南](ai-development.md)。

## 产品与实现契约（spec）

产品行为、同步、数据、接口与一致性场景只在 [spec](../spec/README.md) 定义，改行为先改规范。核心契约：产品范围 [product-v1](../spec/product-v1.md)、同步 [sync-protocol](../spec/sync-protocol.md)、数据 [data-model](../spec/data-model.md)、鉴权 [auth](../spec/auth.md)、接口 [api](../spec/api.md) 与 [openapi](../spec/openapi.yaml)、core 桥接 [core-api](../spec/core-api.md) / [core-bridge](../spec/core-bridge.md)、错误码 [error-codes](../spec/error-codes.md)、一致性场景 [scenarios](../spec/conformance/scenarios.md)。

## 版本事实记录

发布验证与独立评审按日期保留于 [releases](releases/) 与 [reviews](reviews/) 目录；历史记录不代表当前。近期版本：0.2.2、0.2.1、0.2.0、0.1.13、0.1.11、0.1.10、0.1.9、0.1.8、0.1.6、0.1.5、0.1.4、0.1.3。发布流程见 [client-release](client-release.md)。

## 设计与决策

- 架构决策：[adr/README](adr/README.md)，以各条目标明的接受/提议状态为准。
- 云同步首次引导：[设计定稿](sync-snapshot-bootstrap-design.md)、[ADR-0023](adr/0023-sync-snapshot-bootstrap.md)、[正式规范](../spec/sync-bootstrap.md)、[验证计划](sync-snapshot-bootstrap-validation.md)与[0.2.9 候选发布记录](releases/0.2.9-validation.md)。
- 首次同步性能：[0.2.13 调查与修复前建议](research/first-sync-0.2.13.md)（生产允许名单只读核对、历史回放/快照的 Windows 与 Android 隔离实测）。
- 三项问题审核/实施：[0.2.13 统一交接入口](research/client-0.2.13-fix-handoff.md)（首次同步、已吊销设备记录删除、桌面笔记切换闪动，含原型证据与未验收边界）。
- Markdown 图片附件与笔记分享：[附件规范](../spec/attachments.md)、[分享规范](../spec/share.md)、[0.2.10 合并候选验证](releases/0.2.10-validation.md)、[本机图片阶段验证](image-attachments-native-validation.md)及[配对离线运维](image-attachments-offline-operations.md)。
- 0.2.15 编辑器调查：[TODO 对齐/勾选闪动](research/todo-preview-0.2.15.md)、[Linux 光标残影](research/linux-caret-0.2.15.md)、[草稿首次保存光标归零](research/draft-first-save-caret-0.2.15.md)、[桌面新建草稿的显示模式](research/new-note-source-mode-0.2.15.md)。新建草稿显示模式已列入[0.3.2 发行范围](../spec/client-0.3.2.md)。
- 搜索与快捷键：[search-design](search-design.md) / [shortcuts-design](shortcuts-design.md)。
- Web 专项：[可行性评估](research/web-client-feasibility.md)、[Web 首版契约](../spec/web-client.md)、[开发与验证计划](web-client-development.md)。
- 独立 Web 客户端：[可行性评估](research/web-client-feasibility.md)、[开发计划](web-client-development.md)、[验证记录](web-client-validation.md)。
- 自动更新：[automatic-update-design](automatic-update-design.md)、[update-publishing](update-publishing.md) 与 [调研](research/rust-gui-auto-update-survey.md)。
- CLI 专项（已实现本机笔记、账号同步、图片、分享、备份恢复、补全与独立包更新）：[本地命令与示例](../cli/README.md)、[首版规范](../spec/cli-client.md)、[分阶段开发与验收矩阵](cli-development-plan.md)、[前期设计记录](cli-client-design.md)。
