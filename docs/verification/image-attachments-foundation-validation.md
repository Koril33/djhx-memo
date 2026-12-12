# 0.2.10 图片附件基础：实现与验证

开发基线：[`v0.2.9`](../releases/0.2.9-validation.md) + [`b3454c5` 契约](../../spec/attachments.md)。本轮交付底层图像处理、Markdown 引用提取和 Go 格式校验，**没有可交互的图片功能，也没有新网络路由或数据库迁移**。不写生产实例、不改变更新目录。

| 已实现 | 运行边界 |
| --- | --- |
| Core 静态 JPEG／PNG 处理 | 以字节签名识别，限输入、维度、像素与工作集估算。拒绝 APNG，先旋转或镜像再缩放，保留透明度，去除原始元数据和 JPEG 附属字节，重新编码后计算摘要。暂未做 ICC 转换：可解码时返回色偏提示标志，不能处理的颜色模式明确失败。不发布对象或保存正文。 |
| Core Markdown 图片节点 | 解析实体、反斜杠和引用定义后校验完整 URI，返回原文 UTF-8 范围、alt、摘要及可选尺寸提示。代码、普通链接、外链及 HTML 不提取为图片引用；提取超预算返回失败，不返回可用于回收的部分集合。无 UI 句柄、搜索投影、引用持久化或导出改写。 |
| Go 编码包络校验 | 限字节、尺寸和块／段数，检查 PNG CRC 和 JPEG/PNG 结构白名单及正常结尾。用 Rust 实际生成的合成 PNG 和 JPEG 验证交界；校验只证明结构，不做熵解码、不提供附件访问、不影响正文请求。 |

## 实际检查

| 环境 | 命令、结果与限制 |
| --- | --- |
| Windows 10 22H2 专用来宾 `djhx-release-win10` | 核对 UUID、回环 SSH 主机密钥、来宾版本 `19045.6466` 和 Rust 测试二进制 SHA-256；执行 `core-tests.exe attachments:: --test-threads=1`，8/8。清理临时传入文件；未修改 Defender 或运行 Tauri GUI。 |
| Ubuntu 24.04 专用来宾 `djhx-release-ubuntu2404` | 从隔离源码目录运行 `cargo test --offline --locked --lib attachments:: -- --test-threads=1`，8/8。首次打包缺少 `config/update-trust.json` 导致编译失败；补入相同基线的公开更新信任配置后通过。未运行 WebKitGTK 预览。 |
| Android API 35 x86_64 专用 AVD `djhx-release-api35` | NDK `30.0.16248370`、API 23 linker 构建 Rust 测试可执行文件，经 ADB 在已核对的 AVD 上真实执行，8/8；清理私有测试目录。`aarch64-linux-android` core 库交叉编译通过，未在 arm64 真机或 Compose/JNI 测试。 |
| Windows 宿主 | Core `cargo fmt --check`、锁定 offline Clippy `--all-targets -- -D warnings`、`cargo test --locked --offline --lib -- --test-threads=1`、桌面原生 `cargo check --offline --bin djhx-memo`。Core 首轮 69/70，既有 `healthy_sse_does_not_block_install_or_apply_signals_while_paused` 的夹具等待超时，未改测试即复跑 70/70，未确认超时原因。 |
| Go 1.27.3 / Ubuntu 来宾 | 原锁文件、相同锁定依赖的已准备 vendor 下 `go vet -mod=vendor ./...` 与 `go test -race -count=1 -mod=vendor ./...` 通过。首次 `-mod=readonly` 在下载依赖时超时，不计通过。另以 Windows 和 Ubuntu 的 Go 标准库单独测试图片文件，包含负例、逐字节截断和两份 Rust 实际编码样例。 |
| 依赖核对 | 记录锁定版本和许可；两份 Rust 分发许可由现有脚本重新生成。OSV 对本轮 core 锁文件新增的 10 个具体 crate/version 查询未返回条目；这不是所有依赖或图像输入的安全证明。 |

## 后续交付门槛

1. 本机 schema 6 和私有文件代次发布，正文、引用、编辑回执和搜索投影原子保存；验证 0.2.9 数据迁移、断电/重启、切空间、保存失败及带图导出。
2. 三端原生选图与预览通道，使用原生 WebView2、WebKitGTK 和 Compose 验收实际选图、编辑、退出重开、外链拦截、同摘要跨空间隔离及低内存；补齐 arm64 真机。现有三端结果只证明原生底层 Rust 路径，不是此门槛已过。
3. Go 对象和客户端队列、两种首启与补传、额度、独立交叉评审（同步、鉴权、迁移）、停写成套备份和恢复及隔离性能验收。在这之前没有可部署的图片后端。
