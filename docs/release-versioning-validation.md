# 统一发行版本治理验证

## 范围与权限

验证分支为 `codex/unified-release-versioning`，起点 `f187dda`，未合并 main。维护者授权本地回归、CI 静态检查及 GitHub 测试分支上的手动构建；不打发行 tag、不公开 Release、不部署。现有 GitHub 登录有仓库写入和 workflow 权限，构建所需签名 Secrets 已配置；未读取或复制其值。

## 本地脚本测试

- `python scripts/manage-version.py check`、`check --base main` 均通过；`previous-tag` 返回 `v0.2.14`。
- `python scripts/check-docs.py` 通过，原生 OpenAPI 26 个 operation 的结构与引用通过；不代表 HTTP 行为测试。
- 第一轮 `python scripts/test-release-versioning.py`：18 项通过。测试使用临时文件和独立 Git fixture，不改正式版本、数据库或密钥；平台工具输出的 mock 测试与真实 SDK 制品检查分开。
- 补充基线回退、非祖先标签及 Windows 元数据路径传递回归后，共21项通过，耗时12.818秒；这是 Windows 宿主运行结果，Linux runner 结果另见下节。

## CI 静态检查

- 使用官方 actionlint **1.7.12**（MIT），Windows amd64 ZIP 的 SHA-256 为 `6e7241b51e6817ea6a047693d8e6fed13b31819c9a0dd6c5a726e1592d22f6e9`，与官方 checksums 一致。它是仓库外/忽略目录中的开发检查工具，不进入应用或依赖锁文件。
- `actionlint -shellcheck= -pyflakes= .github/workflows/version-check.yml .github/workflows/release.yml .github/workflows/catalog.yml`：初版退出0，无诊断。仅含 actionlint 内建语法、表达式和工作流检查；没有运行 ShellCheck/Pyflakes，不能据此声称 Shell/Python 静态检查覆盖完整。
- 加入回归命令后的三份 workflow 静态复检退出0，无诊断。原始工具日志保留于本机忽略目录 `.local/versioning-validation/`。

## GitHub 实际构建

待推送本次单一测试分支并通过既有 `release.yml` 的 workflow_dispatch 触发；完成后补充源码提交、run URL、各 job 和制品结果。新建的轻量检查 workflow 是否可在未合并默认分支时单独手动调度，将以实际 API 返回记录；其检查命令也已放进 release 的前置 job。

## 非预期问题

1. 官方工具资产直连下载长时间无进展，actionlint ZIP 留下0字节文件；中止该下载，读取当前系统已有本地代理并仅在子进程使用 `http://127.0.0.1:7897` 后下载完成。重新核对官方 SHA-256 通过，未关闭 TLS、未修改全局代理；首次失败不计通过。
2. 本机 PATH 无 actionlint、Gitleaks。临时下载官方固定版本：actionlint 如上；Gitleaks 使用 SECURITY 已规定的 **8.30.1**，Windows x64 ZIP SHA-256 `d29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e`，官方 checksums 一致。`python scripts/check-secrets.py --gitleaks .local/versioning-validation/tools/gitleaks/gitleaks.exe` 退出0：893个源码文件、全部本地可达历史及提交元信息均0命中；不等于无漏洞保证。
