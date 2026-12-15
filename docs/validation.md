# 本地质量检查与设备验收

[本地检查](#2-必需的本地检查) · [三端发布清单](#3-三端发布清单) · [测试用例](test-cases.md)

一次验收需记录源码提交、实际安装的制品、设备、操作和结果。各次交付见[发行记录](releases/)，专项检查见[验证材料](verification/)。
维护者的[七天试用记录](verification/daily-use.md)单独保存。

## 1. 检查方式：本地验证 + GitHub Actions 构建自动化

构建与可自动化测试由 GitHub Actions 承担（见 [CI/CD 计划](ci-cd-plan.md) 与 [ADR-0017](adr/0017-github-actions-ci.md)）。维护者审阅并合并源码、确认发行授权后，通过[生产发行入口](production-release.md)发布正式 tag。发行工作流执行签名、Go/Web 部署、Release 公开及更新目录推广。各阶段结果分别核实，真实设备验收单独记录。提交人执行本地检查并记录：提交 SHA、平台、工具版本、命令、结果和未运行原因。另一位协作者评审同步、迁移与鉴权实现；没有评审或未通过必要检查的变更不能仅凭 CI 通过而直接投入真实数据。

本地入口为 `bash scripts/validate-local.sh <模块>`，参数可选 `version`、`core`、`server`、`integration`、`desktop`、`android`、`web` 或 `cli`。工具与原生构建前置条件见各模块 README。模块验证记录与计划分别见 [core](verification/core-validation.md)、[server](server-validation.md)、[desktop](desktop-validation.md)、[Android](verification/android-validation.md)、[Web](verification/web-client-validation.md) 和 [CLI](cli-development-plan.md)，独立评审见 [核心](reviews/core-review.md)、[服务端](reviews/server-review.md)、[桌面](reviews/desktop-review.md) 和 [Android](reviews/android-review.md)。云端实际检查另见 [部署记录](cloud-deployment.md) 与 [配置评审](reviews/deployment-review.md)。环境阶段的仓库外探针不等同于这些业务检查。

交付前运行 `python3 scripts/manage-version.py check`、`python3 scripts/check-docs.py` 和 `git diff --check`。文档脚本检查 Markdown 本地文件目标以及原生 `spec/openapi.yaml` 的 JSON、元数据、内部引用和 operationId。另行检查标题锚点、[Web OpenAPI](../spec/web-openapi.yaml) 的跨文件引用和实际接口行为。

2026-11-08 的客户端 0.1.1 展示增量另见[桌面界面预览验证](verification/desktop-ui-preview-validation.md)、[Android 界面预览验证](verification/android-ui-preview-validation.md)及[独立复核](reviews/quiet-ui-review.md)。该次检查未涉及服务端、core、协议和迁移，不能据此认定完整三端发布清单已通过。

2026-11-08 的 0.1.2 下拉框文字与 Android 编辑滚动修正见[增量验证](verification/client-fixes-0.1.2-validation.md)；既有验证按原日期保留，不将其当作本轮全部重新执行。

2026-11-09的0.1.3发布、分支核对与官网上线见[整合记录](operations/website-deployment.md)，新安装包的[Android](releases/0.1.3-android-validation.md)/[Linux](releases/0.1.3-linux-validation.md)验证独立记录；公开Release有附件不代表完整v1验收通过。

## 2. 必需的本地检查

mxm 的 [0.3.7 双平台实测](verification/mxm-0.3.7.md)记录了默认登录和扩展场景的 11 项问题。下一版按[逐项验收](mxm-stability-plan.md#逐项验收)和[平台与完整流程](mxm-stability-plan.md#平台与完整流程)复测，分别保留默认交互、脚本、升级与 GUI 共存证据。候选结果待验证。

| 范围 | 格式/静态检查 | 行为验证 |
|---|---|---|
| core | rustfmt、clippy 拒绝警告 | 本地 CRUD、迁移、搜索、outbox、故障注入和一致性场景 |
| server | gofmt、go vet、选定 Go lint 工具 | go test -race；认证、越权、幂等、事务回滚和分页 |
| Android | Kotlin 格式、detekt、编译 | 单元测试、绑定测试、关键仪器测试和 arm64 真机 |
| desktop | prettier、eslint、TypeScript 检查，Tauri Rust 检查 | 编辑器测试、Windows/Linux 安装与托盘/输入法 |
| Web | svelte-check、单元测试和正式构建 | 隔离实例的登录、搜索、草稿恢复、会话边界与编辑器回归，按 [Web README](../web/README.md) 另跑浏览器端到端测试 |
| CLI | rustfmt、Clippy 拒绝警告、Rust 测试 | [mxm](../cli/README.md) 的跨进程读写、数据与凭据隔离、同步回执、完整独立包安装与签名更新 |
| 集成 | 契约及数据格式检查 | 真实服务端 + 多个独立 core 数据库，重启/断网/恢复 |
| 文档 | 链接/锚点、OpenAPI 校验 | 命令与实际工程一致 |

`spec` 改动复核所有依赖模块；core 变化复核 Android、桌面绑定及 CLI 调用方；共享编辑组件变化复核桌面和 Web；server 变化执行 core 联调。不同模块职责通过同一组场景的不同适配器断言，不把服务端单测等同于客户端可靠性。

## 3. 三端发布清单

[0.3.8 联合验收](client-0.3.8-development.md#联合验收)覆盖四端图片操作、Windows 窗口底色和 mxm 11 项修复。当前为待实施计划，候选结果另记。

[0.3.6 实施与验收](client-0.3.6-development.md)补充 Linux 跨发行版矩阵、不同来源版本的升级验证，以及 #89 的跨端回归。维护者于 2026-12-13 确认[本版验收范围](client-0.3.6-development.md#本版验收范围)。Linux 实装以 Ubuntu 24.04 amd64 真实升级为发布前必验项，其他列明的发行版、Android 真机及真实输入法保留未验。自动化与独立评审须通过，安全和数据完整性阻断须解决。详见[本次验收](releases/0.3.6-validation.md)及[代码评审](reviews/client-0.3.6-code-review.md)。历史分支结果不计入本次通过数，完整三端清单继续保留。

候选安装包的虚拟机、模拟器操作与故障证据格式见 [三端发布前虚拟机验收实施手册](release-vm-validation.md)。真机和完整设备矩阵继续按本节记录。

笔记分享的编译、联调和隔离验证见[笔记分享开发验证](verification/share-validation.md)。

每项记录 Windows / Android / Linux 的实际结果，目标设备与系统信息必须保留。禁止预先勾选。

- [ ] 未登录、断网启动和笔记 CRUD；已提交内容正常重启后完整保留。
- [ ] 中文输入法、emoji、长文、Markdown 预览、任务勾选和常规撤销/复制。
- [ ] 一字/两字中文、英文混合搜索，本机与当前账号范围、回收站来源标识、删除恢复与本地 ZIP 导出。
- [ ] 邀请注册、登录、本机笔记可选导入、注销重登与账号隔离。
- [ ] 三端互相编辑同步，前台性能达到产品目标。
- [ ] 冲突、同时删除编辑、响应丢失重试、分页中断和通知丢失。
- [ ] 同步期间继续输入、服务端先提交但客户端未知、进程崩溃后的 outbox。
- [ ] 设备吊销、过期凭据、安全凭据服务不可用。
- [ ] Windows/Linux 托盘打开、新建、同步、退出及关闭窗口行为。
- [ ] Linux Wayland 与 X11 冒烟，fcitx/ibus 与托盘不可用时的退化行为。
- [ ] Android 后台调度、进程结束、断网恢复与重新前台同步。
- [ ] 磁盘满/只读、迁移失败/升级、高版本数据库保护。
- [ ] Debian 重启、SSE 反向代理、异地备份和旧备份恢复演练。
- [ ] 三种安装包可安装、升级，卸载/数据目录行为明确。
- [ ] 实测依赖许可证、锁文件和应用版本完整，日志无正文/凭据。

性能条件、数据规模和 P95 指标见 [产品规范](../spec/product-v1.md)，每组测量至少 30 次并记录样本及设备；无法达到时先定位并更新实现，不擅自降低目标。

### 3.1 存储专项

行为见[存储规范](../spec/client-storage.md)，阶段与矩阵见[实施计划](client-storage-implementation.md)。以下清单供逐次验收使用，已有结果见[发行记录](releases/)。0.3.0 变更应用身份时不要求跨旧 ID 覆盖升级，新装、数据保护、同 ID 升级和完整三端矩阵仍需分别记录。

- [ ] 三端新 ID、目录解析、开发包隔离、JSON 登记/偏好与实际路径展示。
- [ ] 桌面迁移/打开/新建、跨卷与中断恢复；Android SAF 权限、目标失联及卸载说明。
- [ ] 一致数据库/附件归档、缺图报告、解析安全和加密互操作；三端各生成并在另两端恢复。
- [ ] 账号恢复重新认证、新设备绑定、旧 outbox 不重放、永久 ID 不复活；独立迁移/同步/鉴权及加密评审。
- [ ] 库内归属核验、恢复全空间 UUID 重映射、退役源/陌生目录不能激活旧操作；更新安全锚不能被空/旧状态根覆盖绕过。
- [ ] 按数据集绑定备份任务及轮换、SAF 持久授权/ledger、秘密分组清除、归档角色白名单/SQLite sidecar/跨平台路径及解压/KDF 限额。
- [ ] 分类清理、受影响共享模块的 Web 回归、性能与实际数据保全/人工导入。
