# ADR-0031：S0 存储格式校验与备份依赖

- 状态：0.3.0 S0 选型，已完成[独立复核](../reviews/client-storage-s0-review.md)；S4 将 age 0.13.0 接入 core、桌面锁文件及对应许可清单，Android 随 core 构建。平台互操作和资源测量按发行验收记录确认。
- 日期：2026-12-10。
- 契约：[S0 格式与预算](../../spec/client-storage-s0.md)、[接口](../../spec/client-storage-api.md)；上层决策见[ADR-0030](0030-client-storage.md)。

## 决策与版本

| 用途 | 确切选型 / 特性 | 许可、来源与理由 |
|---|---|---|
| age 口令封装 | 锁定 `age = "=0.13.0"`，`default-features=false`；不启用 CLI/SSH/plugin/armor/async | MIT OR Apache-2.0；[官方包元数据](https://crates.io/api/v1/crates/age/0.13.0)、[维护仓库](https://github.com/str4d/rage)。2026-12-01 发布、未 yank、MSRV 1.87；提供流式 finish/完整认证及显式 scrypt 工作因子上限，不自制密码协议 |
| ZIP/ZIP64 | 复用 `zip = "=9.3.0"`、`default-features=false`，只用 STORE | MIT；[官方仓库](https://github.com/zip-rs/zip2)。现有清单/锁已包含；附件本已压缩，不为 S0 新增 DEFLATE 后端 |
| JSON 运行时 | 复用 `serde = "=1.0.229"`（derive）、`serde_json = "=1.0.154"` | MIT OR Apache-2.0；[Serde](https://serde.rs/)、[serde_json](https://github.com/serde-rs/json)。边界解析与显式语义校验，不在运行包引入通用 Rust Schema 引擎 |
| SQLite 一致快照 | 复用 `rusqlite = "=0.41.1"` 的 bundled/backup/functions/limits | MIT；[rusqlite](https://github.com/rusqlite/rusqlite)。不为归档另引数据库框架，启用 SQLite 连接级限额；归档核验连接禁用扩展和自动迁移 |
| 私有暂存与原子文件设施 | 复用 `tempfile = "=3.27.0"`、Unix `rustix = "=1.1.6"`、Windows `windows-sys = "=0.61.2"` | tempfile 为 MIT OR Apache-2.0；rustix 为 Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT；windows-sys 为 MIT OR Apache-2.0。已有锁/通知覆盖，增加所需 API feature 时仍复查对应模块 |
| 桌面原生口令输入 | 将 Tauri 已锁定的 `gtk = "=0.18.2"` 与 `windows-sys = "=0.61.2"` 声明为平台直接依赖，后者启用 `Win32_UI_WindowsAndMessaging` | gtk 为 MIT，windows-sys 为 MIT OR Apache-2.0。复用现有 GTK 3 与 User32，不引进外部命令、WebView 口令表单或新的依赖包。使用所有者窗口模态输入。 [GTK Dialog](https://gtk-rs.org/gtk3-rs/stable/0.18/docs/gtk/struct.Dialog.html) · [Win32 DialogBoxIndirectParamW](https://learn.microsoft.com/en-us/windows/win32/api/winuser/nf-winuser-dialogboxindirectparamw) |
| Schema 开发工具 | `jsonschema==4.26.0`，Draft 2020-12，不装 format extras | MIT；[官方 PyPI](https://pypi.org/project/jsonschema/4.26.0/)、[校验行为](https://python-jsonschema.readthedocs.io/en/v4.26.0/validate/)。仅隔离 Python 工具环境，不进入原生/Web 发行包；Python ≥3.11（整组固定依赖的共同下限） |

开发工具依赖一并固定：`attrs==26.1.0`、`jsonschema-specifications==2025.9.1`、`referencing==0.37.0`、`rpds-py==2026.9.1`（均 MIT），以及 Python <3.13 所需 `typing-extensions==4.16.0`（**PSF-2.0**，不是 MIT）。rpds-py 2026.9.1 要求 Python ≥3.11；本批工具验证使用 Python 3.11，禁止省略该项或依赖未记录的全局环境。其官方版本与许可证分别查对应 PyPI 项目版本页。

官方 age 包 SHA-256：`95f35d5e320f07d2c0119da5394661991ec1044b79501ba52df3605b3da22b28`；jsonschema 4.26.0 wheel SHA-256：`d489f15263b8d200f8387e64b4c3a75f06629559fb73deb8fdfb525f2dab50ce`。这些校验用于本轮来源核对，不代替后续锁文件及许可证通知生成。

## 必须遵循的库边界

1. age 显式配置 logN=16、接受上限 16，并在库调用前检查配置允许范围。`scrypt::Recipient::set_work_factor` 与 `Identity::set_max_work_factor` 代替默认“约 16 秒”接受策略。构造/估计也不在 UI 线程执行。
2. r=8,p=1 时主工作内存约 `1024*2^logN` 字节；logN16 约 64 MiB，另有库/流开销。单次 scrypt 没有强制中断接口，取消是检查点语义。不能通过降低因子满足性能或虚构即时取消。
3. `StreamWriter::finish` 及解密 final chunk/EOF 必须完整成功。ZIP 可读或 hash 已算完不等于 age 尾部已认证。
4. 先使用私有 seekable ZIP 暂存，再 age 流式输出；解密同样限量落 seekable 私有文件。虽然 zip 有 `new_stream`，其回写/abort 限制不适合本轮取消/恢复策略，不混用两套发布语义。
5. zip 9.3 的读取配置没有业务条目/中心目录预算；构造 ZipArchive 会分配索引。先做有界 EOCD/ZIP64 预检，再交给库，不能仅在构造后检查 len。
6. [tempfile persist](https://docs.rs/tempfile/3.27.0/tempfile/struct.NamedTempFile.html) 不自动 fsync 文件/目录，persist_noclobber 也不是跨平台原子事务。Windows [ReplaceFileW](https://learn.microsoft.com/en-us/windows/win32/api/winbase/nf-winbase-replacefilew) 的 WRITE_THROUGH 标志不受支持；持久性由 S0 的同步/恢复协议与实际故障验证保证。
7. JSON Schema 不处理重复键、UTF-8 字节预算、全部路径/URI/日期语义或跨库归属。Python 默认 json.loads 会吞重复键，format 默认也不执行；开发工具显式拒绝重复键，禁止网络引用，额外语义检查单独记录。不为启用所有 format 引入不必要的可选许可分支。

## 未采用的方案

- 不自写密码格式；服务端现有 CMS/SSH 备份保持 [ADR-0009](0009-backup-tools.md)，不随客户端口令备份替换。
- 不为了缩小文本归档体积启用新压缩器；STORE 明确排除压缩炸弹路径，但仍需限制索引、条目数量、SQLite 和 KDF。
- 不引入 Rust jsonschema 运行库或 UI 文件系统插件；运行时 typed serde + 语义规则，设置操作走受限原生服务。
- 不把候选库“可移植源码”当作 Windows/Linux/Android 已编译。新 age 依赖的三端编译、最低 Android API、许可证/传递依赖、RSS/KDF 与第三方 age 解密互操作必须在 S1/S4 实测。

## 本批交付与后续门槛

本批只写入规范、声明式 Schema/样例和选型；不改 Cargo/npm/Gradle 清单、锁文件或产品源码。隔离开发工具的安装/样例验证不代表 age 已接入，TODO 原生调查构建也不是新存储实现构建。后续版本/特性变更须重查来源、许可证和预算，再同批更新 ADR、锁及通知。
