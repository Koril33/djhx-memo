# 0.3.0 S1 应用身份与默认路径验证

本记录对应同批提交的 S1 开发源码。版本元数据见[统一来源](../../config/release.json)，完整行为和分阶段条件见[存储规范](../../spec/client-storage.md)与[实施计划](../client-storage-implementation.md)。

## 实现边界

- 三端正式应用 ID 为 `site.djhx.memo`，普通开发包为 `site.djhx.memo.debug`。Windows 安装注册、桌面凭据服务和 Android FileProvider 使用对应身份。Linux 的 DEB 包名与二进制名为 `djhx-memo`。Android 的 Kotlin 类仍使用既有命名空间。
- Windows 使用 Local/Roaming Known Folder，Linux 使用 XDG，Android 使用 Context。共享 core 在打开笔记库之前检查默认根、归属和引导定位。显示偏好与更新策略位于配置根，普通更新状态和固定防回放锚位于状态根，更新包位于缓存根。
- 数据根下的 SQLite、附件及 profiles 此阶段沿用当前 core 布局。S2 引入新的数据集、空间归属和普通设备状态格式。Android 系统安装会话及现有恢复日志仍由平台安装流程管理，安装恢复记录的统一和镜像入口按后续阶段验收。

## 独立交叉评审

评审覆盖新旧安装身份隔离、固定锚写入顺序、旧签名目录身份校验、Linux XDG 变化、Windows 私有目录与 NSIS、Android 更新入口及测试包身份。修订包括 Windows ACL 检查、数据根归属记录与缺失拦截、NSIS 禁止自动承接旧 WiX 安装、Android 更新存储错误处理和端到端测试入口更名。桌面为新安全上下文提供显式确认，路径或定位失败显示原生错误提示。core 用例覆盖已知数据根缺失或为空、路径重叠、Linux 链接、损坏偏好、丢失普通更新状态及同序号异摘要等场景。

## 实际验证

| 范围 | 验证 |
|---|---|
| 共享 core | Windows 92 项、Ubuntu 94 项单测通过，各有 1 项依赖外部目录的单测忽略。测试覆盖存储引导、偏好原子保存、身份核对、更新缓存与固定锚隔离。Windows 首轮并行执行有一项既有 SSE 测试超时，单项重跑及两线程全套复测通过。依赖外部服务的用例按前置条件跳过。 |
| Windows 桌面 | 原生 Rust 单测 5 项通过，签名 NSIS 夹具用例忽略。用 `site.djhx.memo.s1validation` 隔离启动，检查 Local/Roaming 文件和私有 ACL。切换笔记列表显示后核对 JSON 写入。未签名 NSIS 隔离新装、卸载、数据保留通过，分别验证拒绝覆盖已有主程序或无关 `uninstall.exe`。 |
| Ubuntu 24.04 桌面 | 原生 Rust 单测 6 项通过，core 94 项通过、1 项忽略。构建带 `tauri/custom-protocol` 的原生程序，在 GNOME Wayland 使用独立的四个 XDG 根启动。取消首次设置后未生成上下文。确认后核对实际 SQLite、JSON、更新缓存和权限。暂时移走合成数据根，再启动时显示存储错误且未创建替代目录。 |
| 桌面前端 | `npm --prefix desktop run check` 无错误和告警，`npm --prefix desktop test` 76 项通过，`lint` 和 `build` 通过。Vite 构建报告体积提示。 |
| Android | `testDebugUnitTest` 44 项通过，`lintDebug`、`assembleDebug`、`assembleDebugAndroidTest` 通过。API 35 x86_64 模拟器新装并冷启动，核对 `site.djhx.memo.debug`、FileProvider authority、双 ABI 和实际四类目录。`CoreBindingTest` 与 `UpdatePlatformTest` 共 6 项通过，4 项依赖独立的安装候选包或覆盖场景，按前置条件跳过。 |
| 发行工具 | `python scripts/test-release-versioning.py` 22 项通过，`python scripts/generate-brand-assets.py --check`、`python scripts/manage-version.py check` 通过。 |
| 其他检查 | Windows core 和桌面 Clippy、文档链接检查与提交变更的 Gitleaks 扫描通过。Go 变更限于 Android 测试入口。原生 Windows 无 Go 服务端所需的 Unix syscall，改用 `GOOS=linux GOARCH=amd64 go test -c` 交叉编译该测试包，通过。 |

`detekt` 的 18 项报告均位于本批未改动的源文件。本次没有修改静态检查配置。

签名正式包的安装及更新、Windows Known Folder 重定向和 NSIS 覆盖场景、Linux DEB 系统替换、Android 真机与多用户目录仍需目标制品验证。隔离测试使用应用新建的合成数据；维护者真实数据的保全与导入按实施计划另行验收。
