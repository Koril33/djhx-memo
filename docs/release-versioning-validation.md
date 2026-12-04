# 统一发行版本治理验证

日期：2026-12-04（Asia/Shanghai）。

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

2026-12-04，将本次单一已扫描分支推至 GitHub；未合并 main。对提交 `046d3bd199bf647b55306812c25268689eca2322` 手动触发 [release run 47349768368](https://github.com/Koril33/djhx-memo/actions/runs/47349768368)，事件为 workflow_dispatch。版本前置 job 已通过，包括 Linux runner 的21项回归及文档检查；服务端、Web、Linux DEB 和 core/Go 测试通过；Windows 安装器构建通过但新增版本核验失败，Android 随后通过；首轮最终为 failure，Release job 按分支手动构建规则跳过。手动分支构建不会执行仅 tag 触发的 Release 创建步骤。

## 非预期问题

1. 官方工具资产直连下载长时间无进展，actionlint ZIP 留下0字节文件；中止该下载，读取当前系统已有本地代理并仅在子进程使用 `http://127.0.0.1:7897` 后下载完成。重新核对官方 SHA-256 通过，未关闭 TLS、未修改全局代理；首次失败不计通过。
2. 本机 PATH 无 actionlint、Gitleaks。临时下载官方固定版本：actionlint 如上；Gitleaks 使用 SECURITY 已规定的 **8.30.1**，Windows x64 ZIP SHA-256 `d29144deff3a68aa93ced33dddf84b7fdc26070add4aa0f4513094c8332afc4e`，官方 checksums 一致。`python scripts/check-secrets.py --gitleaks .local/versioning-validation/tools/gitleaks/gitleaks.exe` 退出0：893个源码文件、全部本地可达历史及提交元信息均0命中；不等于无漏洞保证。

3. 新建 `version-check.yml` 单独手动触发返回 HTTP 404（workflow not found on the default branch）。没有为绕过此限制提前合并或改默认分支；相同检查已在上述 release 前置 job 实跑。独立 workflow 的调度入口仍待合并后的验证，不能将复用步骤通过等同该入口已运行。

4. 本地下载 CI 服务端 artifact 时，`gh run download` 长时间无返回；中止后改用带45秒超时的 artifact ZIP API 请求，仍超时。两次均使用7897进程代理，没有关闭TLS；不计为下载成功。Web artifact 已下载并复核通过。服务端真实二进制及包一致性以已通过的 Linux job 为证，短超时重试仍只取得部分 ZIP；随后用标准 HTTPS Range 续传完成，并核对 GitHub artifact ZIP 摘要一致。临时下载辅助脚本漏建输出目录曾导致解包 FileNotFoundError，补建目录后从已验摘要的 ZIP 重新提取成功；不是项目构建脚本错误。

5. 首轮 Windows job `145098928864` 在 `Verify embedded Windows installer version` 失败，前面的构建/签名步骤通过。新增核验器把 FileVersion/ProductVersion 字符串强制当成四段格式，而安装器模板 `desktop/src-tauri/windows/installer.nsi:108` 使用 VERSIONWITHBUILD 作为固定版本，:112/:113 用 VERSION 作为字符串。已改为独立验证三段/补零四段字符串及四段固定字段，补充错误字符串/错误固定字段的拒绝回归；22项本地回归通过（11.991秒），工作流静态及文档复检通过。修复提交为 `465a0a93cee8e04ac3fd4c43f6973ea38c11d662`，触发 [第二轮 run 47351894958](https://github.com/Koril33/djhx-memo/actions/runs/47351894958)，最终 success。日志确认字符串 file/product 均为0.2.15，固定 file/product 字段均为[0,2,15,0]，核验通过；首次失败仍保留。
6. 首轮 job 日志有 Node.js 20 action 运行时弃用提示，runner 强制使用 Node.js 24（涉及 checkout@v4、setup-node@v4、setup-python@v5 等）；当前未观察到由该提示导致的失败，未为本次版本治理顺带升级 action。

## 制品复核与后续运行

- 首轮服务端 artifact ZIP SHA-256 与 GitHub digest 相同：`ee03d3690031e7fb90df19e673953f6d56a2461fc80682e7c3a5ad307db9660b`。本地检查 BUILD.txt 为 version=0.2.15、source_commit=046d3bd199bf647b55306812c25268689eca2322；tar.gz SHA-256 为 `14688778a958245759781c399bf54461891ddc32d9f4d413ad2e0ea601f0955c`。本机未执行 Linux 二进制，真实执行由对应 CI job 完成。
- 第二轮 Web artifact 已下载，并用 `release-artifacts.py verify --kind web` 通过复核；release.json 为 version=0.2.15、commit=465a0a93cee8e04ac3fd4c43f6973ea38c11d662；tar.gz SHA-256 为 `1b23c27b19ed286fe5f21206d1054d2d6568f5e0735d14d9a2ae261e99672cfe`。
- 两个变更的 Bash 入口分别执行 `bash -n scripts/package-server.sh`、`bash -n scripts/validate-local.sh`，均退出0；语法检查不代替 ShellCheck 或实际运行。
- job 日志读取时 GitHub CLI 阻止直接输出 ANSI 转义，改为允许保存到本地文件并过滤控制序列后阅读，没有直接渲染日志控制码。
- 第二轮最终 success：7个检查/构建 job 全部通过，Release 创建 job 因 workflow_dispatch 分支构建而按规则 skipped。没有为测试合并 main、创建发行 tag、Release 或部署。

## 最终 GitHub 结果

最终构建源码为 `465a0a93cee8e04ac3fd4c43f6973ea38c11d662`，并非后续仅记录结果的文档提交。事件为 workflow_dispatch，[run 47351894958](https://github.com/Koril33/djhx-memo/actions/runs/47351894958) 总结果 success。

| Job | 结果 | 实际覆盖 |
|---|---|---|
| version-check | success | 统一版本、前一标签、文档/OpenAPI结构；Linux runner 22项隔离回归，4.254秒 |
| test | success | core fmt/clippy/单元测试；Go格式/vet/race |
| server | success | 正式打包、BUILD.txt、包内/被执行二进制摘要一致及真实version输出 |
| web | success | Svelte检查、单元测试、构建、归档和release.json版本/提交核验 |
| linux-deb | success | DEB构建及包内版本核验 |
| windows-exe | success | NSIS构建、Tauri更新签名生成、字符串及固定PE版本核验 |
| android | success | 双ABI JNI/绑定及正式APK构建、包名/versionName/versionCode、有效签名核验 |
| release | skipped（预期） | 分支手动构建不创建Release |

下表为 GitHub API 返回的 artifact ZIP digest，不与解包后的单个文件SHA-256混用。5份构建artifact均已上传，按workflow配置保留14天；这不是正式Release资产或生产部署记录。

| Artifact | ID | ZIP字节数 | GitHub ZIP SHA-256 |
|---|---:|---:|---|
| android | 15850886363 | 17604261 | `831fd7677a9bc8f7a3278cce2f09142581dbb21d07a428b7c0297e54b469a7ab` |
| linux-deb | 15851050480 | 9230727 | `649124dcd0113d26b47e0ccdb53c653f4c9fc856af553f98bc7c625239b34e23` |
| server | 15849563838 | 6364579 | `fcfe9c03bc21e18d6098cd3da5c3e97099beb2c5a4739b2917cfbec745b8ac26` |
| web | 15848429091 | 447009 | `e83423b37150da600477aa416418269a9b07315732e87a1decdc11f8b0e53ba6` |
| windows-exe | 15851640335 | 8408699 | `f056062c8eb80f1c36fb3eae2e3795dcc255b903ba03b288790bb514a626b5ea` |

本次没有运行 catalog.yml 的签名目录/部署包流程，避免触及公开Release及生产推广；只做了静态检查。独立 version-check.yml 的手动调度仍受默认分支注册限制，不能声称该调度入口已通过；其相同检查命令已在release前置job实际通过。未做真实安装覆盖、arm64设备或完整v1设备矩阵验收。
