# 本机图片、单篇带图导出与 schema 6 阶段验证

在 `feat/image-attachments` 上实现；图片分支保留服务端迁移 `003` 和 ADR `0024`，未修改并行的分享分支。以下均是开发候选、隔离测试和合成数据，不是 `v0.2.10` 签名发行验收。

## 已实现

- 桌面原生选图，使用 CodeMirror 选区、文档身份、笔记代次和 Core 选择锚点；回执处理不重复插入。预览只从主窗口的 `djhx-image` 通道取得由 Core 授权的图片，按 UTF-16 位置对应 Markdown 节点，最多保留四张、串行加载；原 Markdown 不能把任意 URL 变成通道授权。
- Android 使用 `ACTION_OPEN_DOCUMENT`，只接受 `content://`，有界复制到私有缓存，经 UniFFI 分块读入。Compose 以 CommonMark 的精确源位置与 Core 授权匹配，视口内串行解码、至多四个显示作业；外链和位置未证实的图片不读取。上传、账号图片插入和恢复空间图片均未启用。
- 本机**单篇**正常导出能生成附图 ZIP；同 digest 只写一次，`note.md` 的已打包图片用相对路径，定义同时被普通链接使用时不改定义；无法证明原始图片标签时用解析后的纯文本 alt。缺图/超预算不发布完整包，需确认后才写仅文字的 ZIP，manifest 分列确知缺失和省略；无附件仍写 `.md`，失败保存的纯文字救援仍在。桌面从原生作业分块写到用户目录、不覆盖已有文件；Android 通过 SAF 写入，不承诺提供者的原子替换。笔记集、回收站和服务器导出当前仍为原行为，尚不打包图片。
- schema 5→6 保留正式正文、cursor、shadow、冻结 outbox，退役旧索引并创建新索引。升级前 SQLite 备份在私有同目录文件完成后发布，不以部分备份名继续。每批最多 32 行、4 MiB，游标和 FTS 在同一事务推进；期间搜索报 `SEARCH_INDEX_NOT_READY`。应用关闭时等待回填 worker 退出，避免立即重开时仍持有实例锁。

## 实测

| 环境 | 结果 |
| --- | --- |
| 专用 Windows 10 22H2 虚拟机，WebView2，交互 Session 1 | 先复核来宾 SHA-256 `31aea360d1eb5e5e9ef08e132ad558d970464fba7491dfafc2864ebb53e81ef4` 的 Debug 程序和合成 PNG，Defender 保持启用。系统选择器保存一张 384×256 PNG；Core 列表出现一条笔记，WebView2 确实解码了 `djhx-image` 资源。重开进程再打开笔记后仍能解码，系统保存对话框导出的 ZIP 内三条记录、manifest v2、相对改写及对象 SHA-256 一致。 |
| 专用 Ubuntu 24.04 GNOME/Wayland 虚拟机，WebKitGTK 2.52.6 | 原生选择器导入同一合成图，检查原生 SQLite 笔记/对象/引用；WebKit 实际显示渐变。停止并重开隔离程序后再次预览，截图像素验证；原生对话框写出的 ZIP 经独立解包和 SHA-256 核验。使用绝对路径填入对话框时 GTK 返回了 `image-export.zip.zip`，按返回路径验证内容，不将此行为视为扩展名体验通过。 |
| `djhx-release-api35` x86_64 AVD | 隔离 Debug APK SHA-256 `4674dfe947f8ccb3b28e26ca477fd9cf19b611eb4e454cfa5188ab38e0ca55aa`；通过真实 DocumentsUI 打开 Downloads 中的合成 PNG。飞行模式中插入、Compose 实际显示、结束进程再开仍可预览，SAF 生成 ZIP 并按对象摘要和 manifest 校验。恢复飞行模式原值。3 项 JNI/SQLite/Keystore 回归通过；原生 `.md` picker 针对屏幕重建/笔记切换，在选定本机空间并显式启用场景后通过 1 项。 |
| Windows 宿主桌面前端 | Svelte Check、ESLint、66 项 Vitest、Vite build、Tauri Clippy/Debug 构建通过。测试包含代理 URL 无法由正文授权、UTF-16、跨行图片后任务行/源码偏移及网络/文件/data 地址拒绝。 |
| 最新 Core 源码 | Windows 宿主 Rust 库测试 82 项、Ubuntu 83 项通过（合成大库用例单跑）；Go–Rust 真实 HTTP 基线 11 项通过，**不含账号图片同步**。曾在回填线程未同步退出时观察到账户注销后立即重开失败；修复退出屏障后复跑全组通过。 |
| 最新 Android 源码构建 | 两种 ABI JNI 编译、JVM 测试、Lint、Debug APK 和测试 APK 构建通过。新增两项 JVM 测试覆盖 UTF-16 选区边界及含 CRLF、emoji、引用式节点的 CommonMark 位置。`detekt` 未通过；对开发前的源码另行复跑，同样有 17 项，未把已有违规作为本轮修复范围。 |
| Ubuntu Go 服务 | `go vet`、Go CLI 构建、全量 `-race` 通过；停写成套备份/核验/恢复及一次性接收证书加密传输、篡改拒绝见[离线运维](../operations/image-attachments-offline-operations.md)。 |

上述 GUI 运行使用最后一轮 schema 6 回填加固**之前**构建的程序；实际 v5 数据的加固逻辑由后续 Core 测试覆盖，不把旧 Debug 打包或 GUI 证据等同于最终候选覆盖升级。私有证据保留于主工作树 `.local/attachments-review/`，没有提交原始截图、APK、ZIP 或测试库。

### 合成大库

Ubuntu guest，25,000 条 v5 笔记（500 条含图片引用），Rust 调试测试直接驱动回填，不包含前台 worker 的批间退让或 UI 渲染。旧库备份 33,161,216 B，首开含备份 119.36 ms；782 批，单批 p95 13.09 ms、最大 54.04 ms；回填与校验合计约 5.70 s。验证全部 500 处 alt 可搜，digest 不出现在结果，FTS 完整性通过；另测大正文、事务回滚、重开续跑和实时写入。首开整库备份仍随数据增长、旧 FTS 暂占磁盘；没有生产样本、断电实测或真实设备性能对照。

## 未完成、不得据此发布

缺账号私有对象与独立持久上传/下载队列、两种引导路径的附件补齐、带图跨空间复制、批量/回收站及服务端带图导出、可发布的 Go 服务 schema 3 迁移/启用入口、权威服务端引用维护、实际异地恢复和鉴权/同步/迁移独立评审。尚未完成签名覆盖升级、物理 ARM64、低内存/长笔记、IME/旋转和失败矩阵。无 `v0.2.10` 发布标签、Release Draft、目录推广或生产部署；GC 保持关闭。
