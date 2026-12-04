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

2026-12-04，将本次单一已扫描分支推至 GitHub；未合并 main。对提交 `046d3bd199bf647b55306812c25268689eca2322` 手动触发 [release run 47349768368](https://github.com/Koril33/djhx-memo/actions/runs/47349768368)，事件为 workflow_dispatch。版本前置 job 已通过，包括 Linux runner 的21项回归及文档检查；服务端、Web、Linux DEB 和 core/Go 测试通过；Windows 安装器构建通过但新增版本核验失败，Android 尚在构建，最终结果后补。手动分支构建不会执行仅 tag 触发的 Release 创建步骤。

## 非预期问题

1. 官方工具资产直连下载长时间无进展，actionlint ZIP 留下0字节文件；中止该下载，读取当前系统已有本地代理并仅在子进程使用 `http://127.0.0.1:7897` 后下载完成。重新核对官方 SHA-256 通过，未关闭 TLS、未修改全局代理；首次失败不计通过。
2. 本机 PATH 无 actionlint、Gitleaks。临时下载官方固定版本：actionlint 如上；Gitleaks 使用 SECURITY 已规定的 **8.30.1**，Windows x64 ZIP SHA-256 `d29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e`，官方 checksums 一致。`python scripts/check-secrets.py --gitleaks .local/versioning-validation/tools/gitleaks/gitleaks.exe` 退出0：893个源码文件、全部本地可达历史及提交元信息均0命中；不等于无漏洞保证。

3. 新建 `version-check.yml` 单独手动触发返回 HTTP 404（workflow not found on the default branch）。没有为绕过此限制提前合并或改默认分支；相同检查已在上述 release 前置 job 实跑。独立 workflow 的调度入口仍待合并后的验证，不能将复用步骤通过等同该入口已运行。

4. 本地下载 CI 服务端 artifact 时，`gh run download` 长时间无返回；中止后改用带45秒超时的 artifact ZIP API 请求，仍超时。两次均使用7897进程代理，没有关闭TLS；不计为下载成功。Web artifact 已下载并复核通过。服务端真实二进制及包一致性以已通过的 Linux job 为证，本机尚未完成服务端 artifact 下载。

5. 首轮 Windows job `145098928864` 在 `Verify embedded Windows installer version` 失败，前面的构建/签名步骤通过。新增核验器把 FileVersion/ProductVersion 字符串强制当成四段格式，而安装器模板 `desktop/src-tauri/windows/installer.nsi:108` 使用 VERSIONWITHBUILD 作为固定版本，:112/:113 用 VERSION 作为字符串。已改为独立验证三段/补零四段字符串及四段固定字段，补充错误字符串/错误固定字段的拒绝回归；22项本地回归通过（11.991秒），工作流静态及文档复检通过。等待新提交实跑确认，不将首次失败抹去。
6. 首轮 job 日志有 Node.js 20 action 运行时弃用提示，runner 强制使用 Node.js 24（涉及 checkout@v4、setup-node@v4、setup-python@v5 等）；当前未观察到由该提示导致的失败，未为本次版本治理顺带升级 action。
