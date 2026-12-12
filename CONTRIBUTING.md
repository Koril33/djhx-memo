# 贡献与交付流程

## 分支与提交

使用 `docs/`、`feat/`、`fix/` 等分支，提交遵循 Conventional Commits。先提交规范变化，再实施受影响模块；可以在一个分支内完成。维护者明确要求纯设计文档时，先提交标为待实施的规范和计划，不修改代码或把目标当作已有能力。Gitea保留私人开发分支与评审，GitHub公开主分支与Release；按[客户端发布流程](docs/client-release.md)同步审核后的main及指定tag，不批量公开私人开发分支。CI/CD 采用 GitHub Actions，见 [CI/CD 计划](docs/ci-cd-plan.md) 与 [ADR-0017](docs/adr/0017-github-actions-ci.md)。

推送分支不代表通过评审或发布。平台支持 PR 时使用 PR；不支持时，提供分支、提交范围和检查记录供人工或另一位协作者评审，再由维护者合并。不得以自写自审代替同步、迁移和鉴权的交叉评审。

## 提交说明内容

- 解决的问题、最终行为与引用的 spec 条目。
- 影响的目录和依赖方。
- 实际运行的检查、命令、平台与结果；未运行项目及原因。
- 数据迁移、回滚、恢复或依赖引入的影响。

## 本地检查

发行版本以 [config/release.json](config/release.json) 为唯一来源；四端、core、服务端统一编号，规则见 [release-versioning](spec/release-versioning.md)。版本准备只用 `python scripts/manage-version.py set VERSION --android-code CODE`，不要逐文件手改；交付检查用 `python scripts/manage-version.py check`，或 `bash scripts/validate-local.sh version`。历史记录保留原值。

检查标准见 [validation.md](docs/validation.md)。本地入口为 `bash scripts/validate-local.sh core|server|integration|desktop|android`，每次选择一个模块；真实目标系统/模拟器验收另见各模块 README 和验证记录。同时检查文档链接、OpenAPI 结构/引用和 `git diff --check`。

文档内的接口表、示例和验收场景均为契约，不得用假数据通过检查后宣称业务已完成。依赖版本与工具链记录在开发说明，锁文件纳入版本控制。

## 新机器与平台选择

先阅读[开发环境入口](docs/dev-setup.md)，再选[Linux](docs/dev-setup-linux-portable.md)或[Windows](docs/dev-setup-windows.md)。按贡献范围安装工具：纯桌面贡献不要求Go/Android，文档贡献不要求全套SDK。锁文件固定依赖；工具版本、Android JNI准备、代理和签名边界见各模块README。个人本机记录用于追溯历史，不是所有贡献者必须复制的路径或账号。

## 代码、注释与文档

- 一次改动围绕一个可验证问题，说明受影响模块。保存/同步/鉴权/迁移行为先改spec；依赖与重大架构取舍更新ADR。
- 遵守语言格式器和静态检查。公共API写Rustdoc、KDoc或GoDoc，描述行为、失败、所有权/线程等必要边界；注释说明“为什么”，不要重复显然的赋值、制造过时教程或以TODO替代交付。
- 示例使用合成数据、回环服务及开发者自有路径/账号，不能要求维护者VM、生产服务或私钥。文档使用简体中文，标识符、提交信息用英文；命令标注Shell和工作目录，Windows与Linux差异明确写出。
- 修正对应有效回归和真实目标验证，保留既有断言；明确跳过/未测项。纯样式修正以相关原生窗口实测为主，不能用镜像实现的测试冒充验证。
- AI协作者同样遵守[AI开发指南](docs/ai-development.md)，代码来源、测试与审阅责任由提交者承担。

## 安全与许可

贡献以 [MIT](LICENSE) 提供，不要求版权转让；只提交有权贡献的原创或合规复用材料。第三方代码、图标、模板和依赖仍保留自己的许可，见[许可说明](docs/licensing.md)。不要删除上游通知或把所有依赖统一改成MIT。

按 [SECURITY](SECURITY.md)执行本地源码/历史/提交元信息扫描，报告脱敏。发现真实凭据先联系维护者并轮换；不要把原值放进Issue或修复PR。不要擅自清理历史、强推、改仓库可见性或运行真实数据的破坏性验证。CI 只负责可自动化的构建/测试与发布草案；本地检查、独立评审与真实设备验收仍是交付条件。
