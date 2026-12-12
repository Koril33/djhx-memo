# 首次云同步引导：实现验证记录

2026-12-01，分支 `feat/sync-snapshot-bootstrap`。依据[正式契约](../../spec/sync-bootstrap.md)和 [ADR-0023](../adr/0023-sync-snapshot-bootstrap.md)。独立实现分支未合并、未发布；不使用生产账号、笔记、数据库、邀请或密钥。Go 继续使用服务端 schema 2；Rust 追加本机 schema 5，影响三端，禁止旧程序回写已升级库。服务器默认不广告能力。

## 复现入口和隔离要求

- 静态检查：`bash scripts/validate-local.sh core`、`bash scripts/validate-local.sh desktop`、`bash scripts/validate-local.sh server`（Go CLI/epoch 在 Linux 上），Android 按[原生构建](../../android/README.md)生成 JNI，再运行 Gradle JVM 测试、Lint、detekt 和 Debug 构建。依赖保持现有锁定版本。
- 真 HTTP：在 Linux 执行 `bash scripts/validate-local.sh integration`，以真实 Go 进程及独立 SQLite/epoch 运行 11 个 opt-in 测试。`first_sync_hides_partial_pages_cancels_and_chases_real_http` 使用第二页请求屏障，不依赖捕获 UI 的时间猜测；可选接入**隔离**合成账号和独立 writer 会话。不得通过命令行或报告明文打印凭据。
- 三端：专用 Ubuntu 24.04 GNOME、Windows 10 克隆与 Android `djhx-release-api35`，仅使用已验证的 VM/AVD 身份和 loopback。账号 A 含 55 个合成 ID、每条多版本、一个普通回收站条目和一个永久标记；B 不在能力允许列表。账号凭据使用一次性邀请码和随机口令。Debug 桌面使用单独的应用标识，Android 使用 `-PisolatedValidation`，不会覆盖正式数据。禁止把 Debug、宿主机或 HTTP 层的结果当成签名升级或 VM GUI 验收。

## 已运行与未覆盖

| 层 | 实际结果 |
|---|---|
| Go，Ubuntu 24.04 | Go 1.27.3，固定依赖 `go vet -mod=vendor` 与 `go test -mod=vendor -race ./...` 通过（含新两页、H 固定、幂等、允许列表、跨账号/设备/会话、过期清理、空账号与关闭测试）。本轮未运行 `golangci-lint`。 |
| Core | `cargo fmt`、严格 Clippy、62 个 Rust 单元测试通过（含 v4 → v5 保留正文、FTS、冻结 outbox 与迁移前备份）；真 Go/HTTP 个案用受控代理挂起第二页，确认 50 行仅在暂存，列表/导出/写入阻止、搜索隔离；取消后不提交，重试同作业并追赶额外写入，重启后正文、索引、shadow 保持，outbox 未产生。SQLite 事务注入复现安装中失败并覆盖回滚。Ubuntu 上实际 Go/Rust 全量联调 **11/11**；首轮 9/11 查出旧会话同步回执与导入前提的差异，保留旧会话桥接回执但隔离共享状态、在测试显式完成首启后重跑通过。 |
| 桌面 | 前端格式、ESLint、Svelte 类型检查、63 项 Vitest 和生产前端构建通过。Windows 原生 Clippy 通过。独立 Windows Debug 通过真实 WebView2/Tauri/core+隔离账号：保护未发布状态、完成后当前列表和普通回收站。**为宿主机证据**，不代表 Windows 10 来宾。Ubuntu 来宾在 GNOME/Wayland 上运行独立 Debug；原生登录并挂起第二页，AT-SPI 观察到初始化且列表未露出旧/当前标题、`0 notes` 或正常空态，放行后显示当前标题。Windows 宿主机在最终构建中也断言初始化时无笔记条目和计数。 |
| Android | 独立双 ABI JNI、JVM 测试、Lint、Debug APK 和 instrumentation APK 构建通过；API 35 x86_64 AVD 的 AccountSettingsTest 3/3。实际隔离账号原生 Compose 登录，挂起第二页期间显示初始化而非笔记或正常空态；放行后只显示当前标题。严格 detekt 仍失败：17 个既有规则发现，未放宽。 |

同一合成账号、同一 `H=445`，快照 57 行与日志重放逐 ID 全字段相等。真实 HTTP JSON 响应正文从 9 页 **114,687 B** 降至 manifest + 2 页 **15,261 B（−86.69%）**。该样本不含请求、TLS、压缩和排队，不是 p95 或写延迟测量；也不替代最坏大小验收。

### Windows 10 来宾补测：网络已恢复，安全告警阻断

- 维护者接通专用 `djhx-release-win10` 克隆的 NAT 网线后，已核对 VM UUID 与宿主机 `127.0.0.1:2223` 转发，SSH 公钥登录成功。来宾为 Windows 10 22H2（`19045.6466`），通过 loopback SSH 转发访问隔离 Ubuntu 测试服务，来宾 `/healthz` 返回 `200`，未使用 GuestControl 或修改 Windows 密码。
- 隔离 Debug 构建与宿主机构建的 SHA-256 一致（`4ce2cac53b57ee7b6e3f50fffcc17567d58fa387fc7ccc1804490b088c18d493`）。在来宾真实控制台启动 `djhx-bootstrap-qa.exe`，原生 WebView2 显示独立本机空间。登录合成账号前，进程退出且安全中心提示发现威胁。来宾 Defender Operational 日志按本次可执行文件过滤后，观察到事件 `1116`、`1117`：`Behavior:Win32/SuspClickFix.F`，动作 `Remove`，错误码 `0x00000000`。这是运行期告警和处置证据，不能据此判定恶意或误报；与 0.2.8 的 RH-02 为不同构建上的记录。
- 暂停 Windows 来宾 GUI 验收，已关闭本轮测试服务和转发、恢复克隆网卡隔离。未禁用 Defender、未添加排除项、未恢复处置对象，也未触碰原始 `Win10` 虚拟机。来宾上的快照分页、追赶及最终列表均**未执行**；之前的宿主机结果不替代来宾测试。

### 未完成的验收闸门

- 实现分支不可视为 [BOOT-01～10](../../spec/conformance/scenarios.md#首次云同步引导定稿未验收) 全通过：仍需覆盖新功能的磁盘满、服务端重启/epoch/关开、客户端进程杀死后的页级续传、覆盖降级拒绝、密集场景流量/首屏 p95、服务端写延迟/RSS/WAL/磁盘、长账号上限以及 Linux 和 Windows 虚拟机完整矩阵。
- Windows 10 来宾补测已越过控制通道问题，但当前构建在 Defender 保护下未能完成同步操作，须先独立核对产物及告警后再测。Android ARM64 真机未连接，x86_64 API 35 不代替该项。上一正式发版的豁免不延伸到本功能。
- 合并前仍需独立同步、鉴权、迁移交叉评审。启用和推广需维护者核准；不调整官网、正式服务器、Release 或更新目录。发版前需独立核对 schema 5 的升级/降级、更新目录兼容字段和旧更新器的实际行为；不沿用旧目录字段冒充已验证的 schema 5 安装路径。
