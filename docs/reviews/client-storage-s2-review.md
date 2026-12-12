# 0.3.0 S2 数据集、设备状态与偏好文件

S2 同批实现与[存储规范](../../spec/client-storage.md)对应。开始使用新身份和布局前按[实施计划](../client-storage-implementation.md)保全实际数据。

## 实现与评审

- 固定 `locations.json` 提交首个数据集。SQLite schema 8 增加空间归属。空间登记按 UUID 派生数据库和附件路径，账号、设备绑定和选择分别按本机引导上下文及数据集核对。普通设备状态使用独立 `device-state.json`，系统凭据使用上下文、数据集、空间和设备组合出的查找键。
- 独立核心复核覆盖提交前后重启、操作 ID、跨库归属、固定退役记录、权限和会话切换。修订了 Windows 落盘句柄、Unix 暂存目录权限、SQLite 同连接先验归属、凭据更新的失效顺序，以及旧 epoch 原库与旧登记回退的检查。上一份登记和不可识别的文件可由只读诊断列出。
- 独立平台复核覆盖主窗口和 Activity 持有系统选择器、确认同一份限量快照、不覆盖导出、Android 读回复核、导入后的配置与更新器状态。修订了导入确认期间的写入协调、损坏原件的留存，以及未支持的镜像不进入下载流程。完整备份归档、用户目录迁移和陌生数据集激活依对应阶段推进。

## 验证

| 范围 | 实际结果 |
|---|---|
| Windows core | 完整单测 98 项通过，1 项大规模索引测量按前置条件跳过。一次并行执行的既有 SSE 用例超时，单项与全套单线程复跑通过。 |
| Ubuntu core / Go | core 单测 100 项通过，1 项跳过。以本地构建的 Linux Go 服务执行 14 项真实 HTTP 联调，全部通过，含 epoch 切换、离线未同步内容保全、旧请求隔离与重新导入、凭据吊销、附件传输及首次引导。单独依赖外部测试地址和邀请码的永久删除场景未纳入该轮。 |
| Windows / Ubuntu 桌面 | Windows Rust 单测 5 项通过，签名包用例忽略。Ubuntu Rust 单测 6 项通过。两个系统都启动过隔离原生应用并核对实际布局。Windows 实际输出的 Storage、Profiles、DeviceState、Locations、Preferences 均通过 Schema，SQLite 单行归属与路径一致。Ubuntu GNOME Wayland 在独立 XDG 根中生成一致的数据集。 |
| Android | `testDebugUnitTest` 44 项通过，`lintDebug`、`assembleDebug` 和 `assembleDebugAndroidTest` 通过。隔离包 7 项仪器测试通过，4 项签名更新夹具用例按前置条件跳过。 |
| 前端及静态校验 | 桌面 Svelte 检查、Lint、构建及 76 项测试通过。Web Svelte 检查、构建及 4 项测试通过。Rust 格式、Windows core/desktop Clippy 通过，存储 Schema 的 45 条正例、10 条反例与预期一致。 |

Android 验证采用 API 35 x86_64 专用模拟器的只读运行模式和 `site.djhx.memo.validation014`。首轮发现 Android 系统路径别名和独立构造器缓存准备两处差异。修订后在原隔离包数据中恢复了中断的初始提交，用新增 instrumentation 检查 SQLite 归属、目录、JSON 偏好往返，以及设备和安全锚字节不受导入影响。Detekt 报告 14 项既有问题，规则和阈值未调整。

签名正式包、arm64 真机及 Android 外部文档提供者矩阵仍待验收。本轮使用合成数据和隔离目录。
