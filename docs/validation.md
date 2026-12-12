# 本地质量检查与 v1 验收

源码发行版本见[唯一来源](../config/release.json)，版本检查规则见[统一发行版本](../spec/release-versioning.md)。公开状态、各平台实际验证和未验收项分别见[发行记录](releases/)；本清单不维护滚动版本元组。

0.3.0 的存储和桌面编辑器专项验收见[开发与验收计划](client-0.3.0-development.md)。实际结果随候选提交和制品另行记录。

2026-11-19 更新：维护者确认已完成连续 7 天日常使用，未发现阻断问题；按维护者决定，不再把该试用列为当前待办。仓库未保留逐日明细、设备覆盖与断网/冲突/导出专项记录，因此不据此宣称三端矩阵已独立验收；完整 v1 仍需三端发布清单和完整设备矩阵。

历史发布轮的实际检查与独立评审按日期保留：0.1.8 见[发布检查](releases/0.1.8-validation.md)与[独立评审](reviews/client-0.1.8-review.md)；0.1.5 见[发布检查](releases/0.1.5-validation.md)与[增量验证](client-updates-0.1.5-validation.md)；0.1.4 见[发布验证](releases/0.1.4-validation.md)、[交叉评审](reviews/client-0.1.4-review.md)与[增量验证](client-updates-0.1.4-validation.md)。这些记录不替代下列完整 v1 验收。

测试范围与边界的文字描述（不含测试代码）见 [测试用例描述](test-cases.md)。

## 1. 检查方式：本地验证 + GitHub Actions 构建自动化

构建与可自动化测试由 GitHub Actions 承担（见 [CI/CD 计划](ci-cd-plan.md) 与 [ADR-0017](adr/0017-github-actions-ci.md)），真实设备验收、签名与 Release 公开仍由维护者本地完成。提交人执行本地检查并记录：提交 SHA、平台、工具版本、命令、结果和未运行原因。另一位协作者评审同步、迁移与鉴权实现；没有评审或未通过必要检查的变更不能仅凭 CI 通过而直接投入真实数据。

业务工程已建立。入口为 `bash scripts/validate-local.sh core|server|integration|desktop|android`，每次选择一个模块；工具与原生构建前置条件见各模块 README。真实结果分别记录于 [core](core-validation.md)、[server](server-validation.md)、[desktop](desktop-validation.md)、[Android](android-validation.md)，独立评审见 [核心](reviews/core-review.md)、[服务端](reviews/server-review.md)、[桌面](reviews/desktop-review.md) 和 [Android](reviews/android-review.md)。云端实际检查另见 [部署记录](cloud-deployment.md) 与 [配置评审](reviews/deployment-review.md)。环境阶段的仓库外探针不等同于这些业务检查。

文档结构检查入口为 `python3 scripts/check-docs.py`（Markdown 本地目标、OpenAPI JSON/元数据/内部引用/operationId），再执行 `git diff --check`；该脚本不冒充完整 OpenAPI 3.1 语义校验或业务接口测试。

2026-11-08 的客户端 0.1.1 展示增量另见[桌面界面预览验证](desktop-ui-preview-validation.md)、[Android 界面预览验证](android-ui-preview-validation.md)及[独立复核](reviews/quiet-ui-review.md)。本轮服务端、core、协议和迁移没有变化，不以此前检查替代本轮界面验证，也不重复宣称完整三端发布清单已通过。

2026-11-08 的 0.1.2 下拉框文字与 Android 编辑滚动修正见[增量验证](client-fixes-0.1.2-validation.md)；既有验证按原日期保留，不将其当作本轮全部重新执行。

2026-11-09的0.1.3发布、分支核对与官网上线见[整合记录](website-deployment.md)，新安装包的[Android](releases/0.1.3-android-validation.md)/[Linux](releases/0.1.3-linux-validation.md)验证独立记录；公开Release有附件不代表完整v1验收通过。

## 2. 必需的本地检查

| 范围 | 格式/静态检查 | 行为验证 |
|---|---|---|
| core | rustfmt、clippy 拒绝警告 | 本地 CRUD、迁移、搜索、outbox、故障注入和一致性场景 |
| server | gofmt、go vet、选定 Go lint 工具 | go test -race；认证、越权、幂等、事务回滚和分页 |
| Android | Kotlin 格式、detekt、编译 | 单元测试、绑定测试、关键仪器测试和 arm64 真机 |
| desktop | prettier、eslint、TypeScript 检查，Tauri Rust 检查 | 编辑器测试、Windows/Linux 安装与托盘/输入法 |
| 集成 | 契约及数据格式检查 | 真实服务端 + 多个独立 core 数据库，重启/断网/恢复 |
| 文档 | 链接/锚点、OpenAPI 校验 | 命令与实际工程一致 |

`spec` 改动复核所有依赖模块；core 变化复核 Android 与桌面绑定；server 变化执行 core 联调。不同模块职责通过同一组场景的不同适配器断言，不把服务端单测等同于客户端可靠性。

## 3. 三端发布清单

候选安装包的虚拟机、模拟器操作与故障证据格式见 [三端发布前虚拟机验收实施手册](release-vm-validation.md)。真机和完整设备矩阵继续按本节记录。

笔记分享的编译、联调和隔离验证见[笔记分享开发验证](share-validation.md)。

每项记录 Windows / Android / Linux 的实际结果，目标设备与系统信息必须保留。禁止预先勾选。

- [ ] 未登录、断网启动和笔记 CRUD；已提交内容正常重启后完整保留。
- [ ] 中文输入法、emoji、长文、Markdown 预览、任务勾选和常规撤销/复制。
- [ ] 一字/两字中文、英文混合搜索，回收站过滤、删除恢复与本地 ZIP 导出。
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

### 3.1 0.3.0 存储专项（均待实施/验证）

行为见[存储规范](../spec/client-storage.md)，阶段与矩阵见[实施计划](client-storage-implementation.md)。旧包覆盖升级不作为本专项门槛，但不取消新装、数据保护及完整三端矩阵。

- [ ] 三端新 ID、目录解析、开发包隔离、JSON 登记/偏好与实际路径展示。
- [ ] 桌面迁移/打开/新建、跨卷与中断恢复；Android SAF 权限、目标失联及卸载说明。
- [ ] 一致数据库/附件归档、缺图报告、解析安全和加密互操作；三端各生成并在另两端恢复。
- [ ] 账号恢复重新认证、新设备绑定、旧 outbox 不重放、永久 ID 不复活；独立迁移/同步/鉴权及加密评审。
- [ ] 库内归属核验、恢复全空间 UUID 重映射、退役源/陌生目录不能激活旧操作；更新安全锚不能被空/旧状态根覆盖绕过。
- [ ] 按数据集绑定备份任务及轮换、SAF 持久授权/ledger、秘密分组清除、归档角色白名单/SQLite sidecar/跨平台路径及解压/KDF 限额。
- [ ] 分类清理、受影响共享模块的 Web 回归、性能与实际数据保全/人工导入。

## 4. 连续 7 天自用（已完成）

状态：已完成（2026-11-19 维护者确认）。维护者确认已连续 7 天日常使用，未发现阻断问题。本次以维护者确认为验收证据，仓库未保留逐日明细、设备覆盖与断网/冲突/导出专项记录；下列字段保留为后续版本回归的记录要求，不再作为当前未完成项重复追踪，也不能作为三端矩阵已通过的证据。

每天至少跨两个目标端编辑并同步，7 天内覆盖全部三端；实际包含一次断网编辑、一次冲突处理、一次导出核验。记录日期、构建 SHA、设备、触发步骤、预期/实际行为及修复结果，不记录敏感正文。

阻断发布：已提交内容丢失、静默覆盖、串账号、持续无法本地保存、不可恢复的同步卡死、无法找回主窗口。体验问题可分级排期，但不得用“多数情况可用”豁免这些故障。
