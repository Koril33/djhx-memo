# ADR-0028：统一编排发行与受限自动部署

- 状态：接受；维护者已批准实施，代码与受限生产设施已建立。首次正式发行及真实客户端覆盖升级仍须单独验收。
- 行为规范：[自动发行与服务端部署](../../spec/automated-release-deployment.md)。
- 证据：[环境与隔离可行性验证](../research/release-automation-feasibility.md)。

## 决策

沿用GitHub托管runner构建和签名，用显式job依赖/可复用工作流编排draft、Go/Web部署、正式公开和更新目录最后推广。CI通过专用受限SSH钥使用koril账户，只调用root拥有的固定入口，不持有账户密码或通用免密root能力。

本决策替代ADR-0019中CI不得有服务器写权限及每次本机输入sudo密码的边界。保留发布意图、来源校验、成套备份、独立迁移审批、单调序号和失败恢复约束。

不引入新的运行时框架或生产CI runner。复用现有Python/Bash、OpenSSH、systemd、SQLite、OpenSSL及签名工具。部署账本与应用schema分离。日常发行一条命令；生产安装与权限变更须先审阅实现并完成隔离测试。
