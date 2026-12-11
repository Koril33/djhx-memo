# CLI 客户端前期设计记录

**历史草案。** 已确认的产品范围与行为以 [mxm 首版规范](../spec/cli-client.md) 为准，阶段与出口见[开发与验收计划](cli-development-plan.md)。下文保留立项前的取舍及来源，其中“后续”是当时的分类。

本提案以 0.3.0 源码为基线，面向 Windows 和 Linux 的终端用户。首个完整版本的目标是用编辑器和管道处理 Markdown，离线保存，在用户要求时完成一次账号同步。可执行文件名为 `mxm`（Windows 为 `mxm.exe`）。实施及验收见[分阶段计划](cli-development-plan.md)。

## 架构与数据归属

建立独立 Rust 可执行程序，直接链接 core。命令层负责参数解析、标准流、编辑器进程、凭据适配和退出码。笔记 ID、搜索、代次检查、待发队列、冲突副本及彻底删除继续由 core 管理。账号通过现有原生协议与 GUI、Web 互通。历史原型在三个 x86_64 系统验证了本地创建、读取、列表与导出；登录、跨端并发编辑及无桌面密钥环场景仍须验证。[原型记录](research/cli-cross-platform-survey.md) · [历史命令草案](research/cli-design.md)

CLI 拟使用独立设备身份、凭据项和默认数据集，遵循[存储规范](../spec/client-storage.md)与[原生存储接口](../spec/client-storage-api.md)。立项时确定 CLI 应用身份及各平台路径。默认本机空间与桌面本机空间相互独立；同账号的笔记经同步互见。`status` 显示活动空间、数据位置、凭据持久性及待同步状态。第二个 CLI 进程按数据集锁规则等待有限时间或报告占用，不能因锁失败另开空库。外部编辑期间避免长期占锁；回写时重新核验数据集、空间、笔记及代次。

## 命令与语义

| 用途 | 命令方案 | 行为 |
| --- | --- | --- |
| 浏览 | `status`、`list [--deleted]`、`show ID` | UUID 标识笔记；默认 show 输出原始 Markdown，list 支持查看回收站 |
| 检索 | `search TERM [--include-deleted]` | 默认在当前空间调用 search_notes；输出空间、UUID、标题、摘要和命中数，保留初始化中、索引未就绪等反馈 |
| 写作 | `new`、`edit ID` | 管道传入时 new 读取 UTF-8 stdin；在终端启动外部编辑器。edit 从读取时的 generation 保存，冲突或编辑器异常退出保留受限权限的恢复文件并提示路径 |
| 删除 | `delete ID...`、`restore ID...`、`purge ID --yes` | 默认删除进回收站；彻底删除要求交互确认或显式 --yes。逐项报告结果，区分本地待确认与服务端已确认 |
| 文件交换 | `import FILE.md`、`export --output PATH [--deleted] [--text-only]` | 单篇 UTF-8 导入调用 import_markdown；空间与回收站 ZIP 使用 core 的分块导出。先写临时文件，完成后交付。缺附件时说明缺失，纯文字由用户选择 |
| 账号 | `login`、`register`、`logout`、`sync`、`copy --from SPACE` | 登录支持自建实例，密码与邀请码隐藏输入。copy 调用空间复制接口，列出受阻条目。sync 等待本轮完成并检查 SyncInfo.error、初始化阶段和待发状态 |
| 设备 | `devices list`、`devices revoke ID`、`devices forget ID` | 显示当前设备；吊销前确认，按服务端 can_remove 能力移除已吊销记录 |
| 后续 | 分享管理、图片导入、补全、man page | 进入后续阶段前分别确认使用需求和分发方式 |

## 命令名与更新

已确认存在同名命令。罗技 MX Master 鼠标配置工具安装为 `mxm`，同样提供 `mxm list`；npm 同名包的 latest 元数据没有 bin 声明。可执行文件采用 mxm，发行包使用项目品牌区分。安装时如 PATH 已有其他 mxm，报告其位置并提供按绝对路径调用本程序的方式；更新只替换本程序已确认归属的安装目标。[鼠标工具安装说明](https://github.com/p-chan/mxm) · [npm 元数据](https://registry.npmjs.org/mxm/latest)

拟在首版交付阶段支持 `mxm update --check` 查询当前及可用版本，`mxm update` 更新 CLI 程序。独立安装使用对应平台和架构的正式制品，验证签名目录、版本及制品摘要后再替换；失败保留可执行旧版，Windows 验证运行中文件的延迟替换。包管理器维护的安装输出原渠道升级命令。该命令独立于笔记同步，执行检查无需打开数据集。参考 Deno 的独立二进制升级和 rustup 的包管理器边界。[Deno 升级](https://docs.deno.com/runtime/reference/cli/upgrade/) · [rustup 自更新](https://github.com/rust-lang/rustup/blob/main/src/cli/self_update.rs)

## 终端契约

- `mxm new < minutes.md` 默认输出新建 UUID；`mxm show ID > minutes.md` 保留原文换行。人类提示、进度和脱敏错误走 stderr，stdout 可直接接管道；非交互环境禁用颜色与隐式确认。
- `--json` 提供稳定字段。代次、rev 和 seq 使用十进制字符串；批量结果包含每个 UUID 的状态与错误码。退出码拟定为成功 0、业务或部分失败 1、用法错误 2。本地提交成功与同步完成分别显示。
- 外部编辑器按 VISUAL、EDITOR、平台默认值选择。单独处理路径空格、等待进程完成、取消与异常退出；正文只通过受限临时文件交付编辑器。
- 持久凭据经 CredentialStore 接入各平台密钥环。无密钥环时先告知短进程无法跨命令保持登录，再决定是否进行一次性会话。无人值守的凭据提供方式单独设计。诊断输出不得包含正文、密码、邀请码或 token。
- 遵循[桥接契约](../spec/core-bridge.md)和[同步协议](../spec/sync-protocol.md)。结果未知时沿用已有操作身份核对；收到冲突副本时保留其 ID。首次同步未完成须清楚告知当前阶段，不能把未就绪显示为空库。
