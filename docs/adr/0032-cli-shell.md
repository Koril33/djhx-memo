# ADR-0032　mxm 参数解析与平台适配

阶段 1 采用独立 Rust 二进制，直接链接仓库中的 core。命令层处理参数、进程、终端和文件边界，沿用 core 的笔记代次、搜索、回收站和分块导出。采用 clap 的派生定义，帮助、参数校验和后续补全可以共用同一棵子命令树。关闭默认颜色依赖，业务流可直接重定向。依赖固定在 CLI 的 Cargo.lock。

| 直接依赖 | 选择理由及上游维护项目 |
| --- | --- |
| clap 4.6.7 | 参数类型、帮助和冲突校验。[clap-rs/clap](https://github.com/clap-rs/clap) |
| serde_json 1.0.154、uuid 1.29.0、base64 0.22.1 | 复用 core 已采用的数据格式、UUID 及 Markdown 导入接口。[Serde](https://github.com/serde-rs/json) · [uuid-rs](https://github.com/uuid-rs/uuid) · [rust-base64](https://github.com/marshallpierce/rust-base64) |
| tempfile 3.27.0 | 私有编辑稿和同目录暂存文件，沿用存储模块已用版本。[tempfile](https://github.com/Stebalien/tempfile) |
| shlex 2.0.1 | Linux 解析带参数的编辑器设置，直接创建进程。[rust-shlex](https://github.com/comex/rust-shlex) |
| windows-sys 0.61.2 | Windows Known Folder API 与原生编辑器参数解析。[Microsoft windows-rs](https://github.com/microsoft/windows-rs) |

以上第三方库均由对应上游项目维护，所锁版本的包清单均允许 MIT 或 Apache-2.0。沿用 core 的锁定版本，包管理、凭据和更新依赖归相应实施阶段评审。开发构建的版本来源见[统一发行规范](../../spec/release-versioning.md)，分发时按[仓库许可流程](../licensing.md)生成与最终制品匹配的第三方声明。
