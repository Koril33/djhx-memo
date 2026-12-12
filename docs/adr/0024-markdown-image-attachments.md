# ADR-0024：Markdown 图片作为独立内容寻址对象

- 日期：2026-12-01。
- 状态：0.2.10 草案，待实现和交叉评审。
- 基线：`v0.2.9`（`5c71c62`），core 0.2.4 / schema 5、server 0.1.5 / schema 2、协议 2，Go 单实例 SQLite WAL，Rust core 每 profile 一个 SQLite。
- 依据：[初版审核与实测反例](https://git.djhx.site/koril/djhx-memo/src/commit/6ed9fff76de1f8d4a3c2a2403daac4215e61bed0/docs/reviews/client-0.2.10-attachments-contract-review.md)是历史证据；其中旧客户端混用与更早版本直升的建议由本稿的前 v1 策略取代。

## 决定

正文仍是普通 Markdown。引用使用 `djhx:attachment/sha256/<hex>`，摘要由安全重新编码后的字节计算。云端由 Bearer token 推导账号归属，本机由 core 以 profile 隔离。附件使用独立的协议 2 扩展接口，共用既有鉴权和 epoch 规则，不共享正文的退避与解码副作用。笔记同步不等待图像；首次快照和暂存 Pull 都只在 `C` 原子发布正文及附件派生状态，图片之后按需取得。两个能力独立开启。

首版以 SQLite 元数据加私有不可变文件落地。用文件代次、事务、持久清理意图及扫描对账覆盖崩溃与重复上传。生产先验收停写成套备份、恢复和异地拉取；上传和 GC 独立放行，不实现本机缓存淘汰。详细不变量见[附件开发契约](../../spec/attachments.md)和[生命周期](../../spec/attachment-lifecycle.md)。

**前 v1 不承诺旧端兼容。** 保留协议 2 不等于依靠它阻止旧端访问：不设混用、早于基线的直升或旧端读新库为门槛；仍验证 0.2.9 数据安全迁移。若后续决定引入确切的版本准入，或有必须统一提交/重放的业务语义，再按实际收益评估协议切换及切换窗口，不为了版本轮转本身另造同步链路。

## 备选方案与取舍

| 方案 | 评估 |
| --- | --- |
| 将图片 Base64 写入正文 | 会放大正文、变化日志、冻结 outbox 和备份。与 1 MiB 正文上限及图片独立重试冲突。 |
| 协议 3 拒绝旧端，或扩展笔记变化流统一同步 | 单升版本可明确拒绝旧端，但不能提升吞吐或简化对象事务。把字节写入变化流会放大 Pull、首次引导和日志；仅将清单放入变化流也要额外定义一致性与重放行为。当前允许文字先到、图片后到，独立 API 成本更低。 |
| 将 BLOB 放入同一个服务端 SQLite | 可原子提交元数据和字节，易于沿用一致的数据库快照。单连接下仍需实测大量 BLOB 对文字同步延迟、WAL、磁盘回收和备份的影响。可隔离压测后提议替代，不能把第二个附加数据库当作 WAL 下的等价原子方案。 |
| 私有文件与 SQLite 元数据（选用） | 图片字节不进入正文库 WAL，长流可在事务外，代价是代次与文件协调。停写备份减少跨进程协调成本，但有明确停机成本；若实测窗口不可接受，先延期云端开放，再评估在线方案。 |
| 保留任意历史进度／启动时重解析整个库 | 迁移时只重建未发布引导暂存，比兼容旧派生数据简单；可能多一次拉取，代价限制在尚未完成的首次引导。正式游标及业务数据保留；派生索引按有界回填处理，不用全库解析锁住启动或首屏发布。 |

## 编解码初版选择

- 共用 Rust 处理，而不是三端分别调用系统编解码器。锁定 [`image` 0.25.10](https://github.com/image-rs/image/releases/tag/v0.25.10)（MIT OR Apache-2.0），只开 JPEG／PNG 特性，用于像素变换与重编码。直用其同版本锁定的 [`png` 0.18.1](https://docs.rs/png/0.18.1/png/struct.Decoder.html)（MIT OR Apache-2.0）以跳过原文本与 ICC 解压；直用 [`zune-jpeg` 0.5.15](https://docs.rs/zune-jpeg/0.5.15/zune_jpeg/) / `zune-core` 0.5.3（MIT OR Apache-2.0 OR Zlib）以从同一借用缓冲区启用严格 JPEG 解码，不再复制整个原文件。锁文件、上游维护来源与许可原文随 [core 通知](../../core/THIRD_PARTY_NOTICES.txt)、[桌面通知](../../desktop/THIRD_PARTY_RUST_NOTICES.txt) 维护。
- 初版不做 ICC 转换。解码可用时去除描述并返回可能色偏的标志，拒绝不支持的颜色模式；输出 PNG 保持 PNG（包括透明度），不做可选的 PNG→JPEG 试编码。JPEG 渐进输入可解码，输出由编码器产生 8 位 baseline。Go 只走标准库验证包络、元数据边界和尺寸，不承担解码成本，也不把结构通过当作像素有效。
- 输入字节数、头部维度/面积与保守的每作业内存估算先于像素分配；平台仍须有总预留和后台任务限制。估算不能替代真机 RSS/PSS 测量。Go Markdown 提取器、实际平台预算与编码性能须另行选型/实测。

见[基础实现与验证记录](../verification/image-attachments-foundation-validation.md)。发布门槛仍以[附件验收场景](../../spec/conformance/attachments.md)为准。

## 本机代次文件的原生设施

- 优先复用已锁定的 `rustix=1.1.6`（Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT；[上游](https://github.com/bytecodealliance/rustix)）和 `windows-sys=0.61.2`（MIT OR Apache-2.0；[上游](https://github.com/microsoft/windows-rs)）。两者已是锁文件/许可证通知中的传递依赖，此处转为直接平台依赖，不新增包。需用目录句柄及不跟随符号链接的读写，避免仅在字符串路径上事前检查。Windows 的隐私继承应用数据目录 ACL。
- Linux/Android 同目录使用 `RENAME_NOREPLACE`，Windows 使用不带 replace 选项的 `MoveFileExW` 请求写穿。Android 专用 AVD 的 shell 标签拒绝创建硬链接；不在目标系统报错时回退到覆盖式 rename。文件与可持久提交的目录项先于 SQLite 发布；断电及实际旧 API / 文件系统仍须实测。
- 0.2.12 桌面沿用同一锁定版本的 `tempfile` 和现有许可通知，用匿名临时文件接收有界、分块的剪贴板数据；应用层不接受前端提供的真实文件路径。
- 将已在锁文件和许可通知中的 [`tempfile` 3.27.0](https://crates.io/crates/tempfile/3.27.0)（MIT OR Apache-2.0，[上游](https://github.com/Stebalien/tempfile)）转为直接依赖。单篇 ZIP 使用 Core 数据目录内仅由句柄持有的临时文件；5→6 SQLite 备份用同目录临时文件与不替换发布，避免稳定备份名下留有中断的部分数据。不引入新的 crate 或变更锁定版本。
