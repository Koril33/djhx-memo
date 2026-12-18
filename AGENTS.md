# djhx-memo 全局协作规范

## 阅读顺序与事实来源

- 阅读 [README](README.md)、[项目计划](djhx-memo-project-plan.md)、[spec 索引](spec/README.md)、[统一发行版本](spec/release-versioning.md) 及工作目录中的 `AGENTS.md`。
- `spec/` 是产品与实现行为的唯一事实来源。改行为先改规范，实施时规范与实现同批提交；维护者明确要求的纯文档设计阶段可先提交待实施规范，但必须标明目标、未编码及未验证，不得把计划、占位或历史状态当作已实现能力。
- 源码发行版本只读 [config/release.json](config/release.json)。公开、部署、签名包及设备验收分别查 [发行记录](docs/releases/)。源码版本、Release draft 和 CI 成功都不等于已经公开、部署或真实覆盖升级通过。
- 本文件不维护滚动版本摘要或逐版变更记录。既有发行事实、版本例外及独立评审保留在对应 spec、[发行记录](docs/releases/) 和 [评审记录](docs/reviews/) 中。

## 版本管理

- Windows、Linux、Android、Web、mxm CLI、core 和 Go 服务端共用发行版本；Android `versionCode` 独立严格递增。官网、开发工具、第三方依赖不跟随统一编号。
- 准备新发行使用 `python scripts/manage-version.py set VERSION --android-code CODE`；该命令管理唯一来源及明确列出的副本，不创建 tag、不构建、不发布。禁止独立手改组件版本、锁文件中的项目自身版本、OpenAPI `info.version` 或生成的服务端开发版本。
- 交付前运行 `python scripts/manage-version.py check`；版本递增及 tag 检查按[发行规范](spec/release-versioning.md)和[发行流程](docs/client-release.md)。用户明确要求暂缓运行时，只完成编写并标明未验证，不擅自演练 CI。
- 通信协议、API 路径、本机和服务端数据库 schema 分别演进。不得为统一软件版本重编号迁移、改变签名身份、更新信任根或重置防回放序号。
- 文档跟随对应发行，不设全仓文档版本。历史版本和测试基线保留上下文；当前入口链接来源，不复制“当前版本”元组。开发后缀、隔离测试覆盖和公开状态的边界见规范。

## 工作方式

- 按任务范围修改目录，跨模块改动说明影响面。文档使用简体中文，代码标识符和提交信息使用英文；提交遵循 Conventional Commits。
- 使用独立分支并推送远程；合并遵循[贡献流程](CONTRIBUTING.md)。Gitea 保留开发分支，GitHub 仅同步审核后的 main 和指定 tag；不批量公开私人分支。
- 同步、迁移与鉴权变更必须独立交叉评审。规范建立不代表已评审；提交说明注明实际检查及未验证项。
- CI/CD 使用 GitHub Actions，见 [ADR-0017](docs/adr/0017-github-actions-ci.md)、[ADR-0019](docs/adr/0019-update-catalog-website-ci.md) 与 [CI/CD 计划](docs/ci-cd-plan.md)。构建与可自动化检查由 CI 承担，真实设备验收、生产部署及 Release 公开仍按对应授权执行。
- CI workflow 改动须经维护者审阅后再打 tag，不得由同一提交者既改 workflow 又自行发版。既有版本的公开或部署授权不泛化到后续发行。
- 正式发行按[生产发行操作](docs/production-release.md)与[自动部署契约](spec/automated-release-deployment.md)执行；维护者在审阅合并后运行 `release.py publish` 创建的正式tag表示本次Go/Web部署、公开及目录推广授权。普通分支、PR、普通main推送和手动构建不部署生产；显式resume可用已审阅main的部署编排恢复固定旧tag制品，不改变原产品身份。不得通过旧交互脚本绕过部署租约。
- 本地检查入口为 `bash scripts/validate-local.sh <模块>`，构建入口见各模块 README；文档改动检查链接、契约引用和 Git 差异。不宣称未运行的检查通过。
- 引入依赖前查阅 ADR，说明理由、许可证、维护情况和锁定版本；新依赖或框架未被现有 ADR 覆盖时追加 ADR。

## README 维护规则

- 根 README 不写固定发行版本、变更记录、安装包文件名或带日期状态；版本用动态徽章，下载指向 `/releases/latest`。
- 根 README 不放构建步骤、仓库结构或验证记录，只保留一行 docs 入口；README.md 与 README.zh-CN.md 同结构、同批更新。
- 模块 README 可以保留构建说明、工具链版本及明确标识的历史上下文，不维护手写的当前软件版本或公开基线。
- 依赖产品现状的表述带 UPDATE 注释，发版复查；品牌变更遵循[固定流程](docs/brand-change-workflow.md)，不得通过更换应用标识刷新图标。

## 禁止事项

- 不用客户端时间判断笔记新旧，不以自增 ID 作为跨设备笔记标识。
- 普通删除保留正文和墓碑；单条及回收站批量彻底删除按[永久删除](spec/permanent-deletion.md)和[批量契约](spec/client-0.2.7.md)清除当前正文并保留永久标记，不扩展自动清理。
- 不在 UI 层实现同步或冲突规则，不用 `dirty` 布尔值代替可靠待发送操作。
- 不在日志或错误中输出正文、密码、邀请码或 token；凭据不得入仓库。
- 不修改已发布迁移，只追加版本化迁移并验证升级路径。不通过删除、弱化测试或宽泛屏蔽告警/密钥规则获得绿色结果；修改既有测试须有对应 spec 变化。
- v1 前兼容性及应用身份按[客户端存储规范](spec/client-storage.md)执行：维护者已允许重建身份、目录和格式，不以旧包兼容阻碍设计；实际用户数据必须先保全，不自动清库。普通品牌调整不隐式改身份；签名密钥、更新信任根和防回放状态不得借重设计清除。Linux 浏览器 DEB 入口不代表自动检查、下载或安装能力。

## 交付与产品边界

- 行为变化有对应规范、文档和有效测试；公共接口注释说明行为、边界和错误，平台/并发修正解释原因，不堆砌逐行翻译。
- core、server 按同一组声明式场景分别验证职责并运行联调。Windows、Linux、Android 均属于 v1，不以单端或公网下载替代该发行声明的实际安装/数据恢复验收和完整设备/性能矩阵；不要求兼容旧 ID 的专项不能据此宣称覆盖升级通过。
- 连续七天试用已由维护者确认完成，逐日明细未入库，不替代三端矩阵；实际验收仍见[验证清单](docs/validation.md)。
- Web 和 mxm 分别遵循 [Web 契约](spec/web-client.md)和 [CLI 契约](spec/cli-client.md)。Android 系统收发仅按[单篇副本规范](spec/client/note-transfer.md)开放。Apple、系统全局快捷键和桌面系统分享继续暂缓。
- 公共工具链入口是[开发环境](docs/dev-setup.md)，历史本机记录不是前提；AI 另读[AI 开发指南](docs/ai-development.md)。

## 安全与公开贡献

- 原创内容按根 [LICENSE](LICENSE) 的 MIT 授权；保留第三方许可和来源，见[许可说明](docs/licensing.md)。提交者对代码来源和 AI 辅助内容的可贡献性负责。
- 按 [SECURITY](SECURITY.md)检查待公开源码、可达历史和提交元信息，不据扫描结果宣称绝对无漏洞。维护者选择保留既有作者身份和完整历史，不擅自重写、强推或改变仓库可见性。
- 外部贡献者无原仓库写权限时使用 fork/PR；获授权协作者按独立分支提交推送。实际测试、评审、签名和发布记录必须与所交付源码或制品对应。
