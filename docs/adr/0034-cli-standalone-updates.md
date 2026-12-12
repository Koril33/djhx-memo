# ADR-0034　mxm 独立包、命令补全与自更新

## 决定

Windows x64 ZIP 和 Linux x64 tar.gz 均包含启动器、活动指针、按 SHA-256 命名的 CLI、项目许可证与从 CLI 锁文件生成的第三方声明。将整个包解压到用户可写的独立目录，再把目录加入 PATH。固定启动器只接受同目录下由 64 位小写十六进制摘要指定的普通程序文件。Linux 使用 exec 保留管道和文件描述符，Windows 启动并等待子进程，传回退出码。

更新复用 core 的 minisign 验证、HTTPS 主机限制、重定向限制、签名有效期、长度、摘要校验和既有公钥。CLI 使用独立应用 ID 和 Release 资产 `mxm-current.json`。下载的 ZIP/tar.gz 另用制品公钥验签。程序检查归档成员和机器类型，启动候选的 `--version` 确认版本，在安装锁和目录序号锁下原子替换活动指针。旧进程可继续运行。格式 1 的更新只替换 CLI 程序，今后如需改变启动器契约，应提供新安装包和不兼容提示。已安装的旧程序文件保留在安装目录中。

防回放状态单独保存在 CLI 默认设备状态根的 `cli-update` 中。切换笔记目录、账号和恢复备份不会改变这个位置。相同序号只接受相同载荷摘要，提交前再次核对已接受目录。测试构建可从隔离目录读取测试制品，仍需匹配构建时的公钥。正式构建只访问固定 HTTPS 入口。WinGet 和 APT 渠道预留编译时归属标记，仅提供渠道升级提示。

## 依赖

| 锁定版本 | 用途、维护来源与许可 |
| --- | --- |
| clap_complete 4.6.12 | clap 项目维护，从既有命令树生成 Bash、Zsh、Fish、PowerShell 脚本，MIT 或 Apache-2.0。 |
| tar 0.4.46、flate2 1.1.11 | Rust tar 与 flate2 上游维护，读取并逐项检查 gzip/tar 的成员，无需调用系统解包命令。两者均为 MIT 或 Apache-2.0。 |
| zip 9.3.0、semver 1.0.28 | 沿用 core 锁定版本。zip-rs 采用 MIT，semver 采用 MIT 或 Apache-2.0，用于 ZIP 成员检查和稳定版本比较。 |

打包使用 Python 标准库和既有许可收集脚本。验收夹具使用 Python cryptography 的 Ed25519 接口，仅在测试机生成临时身份；签发发行目录和制品使用项目已有的 Tauri 签名工具。上游通知随每份归档生成。[CLI 规范](../../spec/cli-client.md)
