# 笔记分享开发验证

2026-12-01，分支 `codex/docs-share-spec`，基线 `v0.2.9`。以下分享验证使用独立分支原编号；合并版本将分享迁移置于图片 `003` 之后，重编号为 `004`。行为以[分享契约](../../spec/share.md)为准。本轮使用合成账号、临时数据库和独立客户端配置。分享默认关闭，未部署正式实例或推广更新目录。

## 运行入口

- 服务端在 Linux 执行 `go vet ./...` 与 `go test -race ./...`。实际 Go 进程可用临时库、独立 epoch、回环监听、`--dev-http` 和合成 HTTPS `--share-origin` 启用。真实 TLS 代理使用另一份临时库和正常 TLS 检查。
- Core 执行 `cargo test --locked --manifest-path core/Cargo.toml --lib` 与严格 Clippy。Linux 进程联调设置 `DJHX_SERVER_BIN` 后运行 `cargo test --locked --manifest-path core/Cargo.toml --test server_integration -- --ignored`。只跑分享用例时，也可连接独立测试 Go 进程，以 `DJHX_SHARE_TEST_URL` 和 `DJHX_SHARE_TEST_INVITE` 提供测试连接，运行 `share_lifecycle_through_core_and_go`。
- 桌面执行类型、格式、ESLint、Vitest 和生产前端构建。按[桌面原生测试说明](../../desktop/README.md#隔离-webview-冒烟检查)用独立应用标识启动。Android 按[Android 测试说明](../../android/README.md#测试)构建双 ABI JNI、APK 和仪器 APK，再在专用 AVD 上运行 `ShareWorkflowTest`。此测试只读取应用私有文件 `files/share-integration-fixture.json` 中独立测试实例的 `server` 和一次性 `invite`，用毕清除，不能传入生产凭据。

## 已验证

| 层 | 实际检查 |
| --- | --- |
| Go / Ubuntu 24.04 虚拟机 | Go 1.27.3，`go test -mod=vendor -race ./...` 通过。覆盖 schema 2→3、迁移失败回滚及高版本保护、租户隔离、到期、并发重置、事务失败回滚、撤销阻止迟到创建、普通删除与冲突、备份恢复 epoch、会话吊销、渲染容量 503、Markdown 白名单与复杂度回退。宿主对 Linux 目标运行 `go vet ./...` 通过。 |
| Nginx / Ubuntu 24.04 虚拟机 | 在独立目录运行 Nginx 1.24.0 和随机生成的单次测试证书。验证仓库代理路径经 TLS 访问，网站根页面与 healthz 可用。1 MiB 合成 Markdown 返回 200。核对安全响应头、HEAD、405、撤销后带条件访问仍返回 404、超频 429、HTTP 入口不回显分享路径，以及代理和应用日志没有分享凭据。 |
| Rust core | Windows 宿主 62 项单测及严格 Clippy 通过。Ubuntu 虚拟机的真实 Go/Rust HTTP 测试 12/12 通过。分享用例验证了创建与重试、跨设备编辑更新、原子重置、删除与恢复和旧会话绑定拒绝，另在 Windows core 连接 Ubuntu Go 的组合上复跑通过。 |
| Windows / Linux 桌面 | 类型检查、ESLint、63 项 Vitest 和生产前端构建通过。Windows 宿主在独立 Debug 实例中验证 WebView2/Tauri/core 的笔记菜单创建、复制调用及撤销，测试拦截剪贴板写入以保全宿主内容。Ubuntu 24.04 虚拟机以 Rust 1.99.1 构建独立 Tauri 客户端，在 GNOME/Wayland 的 WebKitGTK 中登录合成账号，通过 AT-SPI 验证笔记菜单、创建、重置、撤销及新旧链接的 200/404。 |
| Android | ARM64 和 x86_64 JNI 构建、JVM 测试、Android Lint、独立 Debug APK 与仪器 APK 构建通过。API 35 x86_64 AVD 上实际 Compose/JNI/Go 的创建、系统剪贴板复制和撤销用例通过，恢复原剪贴板。严格 detekt 仍报告基线已有的 17 项发现。 |

Ubuntu 虚拟机还运行了已有的服务端 CLI 烟测，验证注册、幂等 Push/Pull、ZIP、备份、运行期 epoch 锁、停服恢复与旧写入拒绝。文档链接和 OpenAPI 本地引用检查通过。

## 上线前仍需验证

- 同步删除、鉴权和迁移须完成独立交叉评审。正式实例启用及试点由维护者确认。
- 真实 ARM64 Android、正式签名包覆盖升级、Windows 10 来宾和完整三端矩阵没有在上述宿主或 Debug 测试中确认。
- 1 MiB 页面的单次验证不等同压测。需另测目标部署的公开访问与 Push/Pull/SSE 并发、持续负载和慢连接，以及所有 [SHARE](../../spec/share.md#8-实现验收场景) 场景在试点拓扑上的表现。
