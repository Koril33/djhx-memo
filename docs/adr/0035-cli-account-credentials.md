# ADR-0035　mxm 的设备凭据与一次性同步

CLI 直接使用 core 的账号、设备、首次同步和冲突协议。桌面 GUI 继续使用自动同步。CLI 独立打开数据集，只在显式同步或远程业务调用时联网，外部编辑期间释放数据集锁。单次空间覆盖使用进程内的选择，写入设备登记时保留原默认空间。

0.3.9 将[首次初始化](../../spec/cli-client.md#039-首次同步)纳入登录和注册的前台调用。凭据确认后在安装锁内重核目标，执行一轮首同步；已有可用空间继续手动同步。这样新账号可以直接查询，查询命令仍可离线使用，CLI 无需守护进程。需要维持仅认证行为的脚本可显式延后初始化。

Windows 使用 Credential Manager 的通用凭据 API；Linux 桌面调用 libsecret 的 `secret-tool` 访问 Secret Service。桌面用户需要可用的会话总线、已解锁的密钥环和该系统工具。程序通过独立 stdin/stdout 交换设备 token，只将 CLI 命名空间和不透明绑定摘要用作检索属性。Secret Service 的错误不会触发明文降级。无桌面后端独立运行，无需启动 D-Bus 或桌面守护进程。

Linux 加密后端将每个设备绑定分别保存为 age 文件。解锁秘密来自隐藏终端、独立继承的 FD 或 systemd 的 `mxm-unlock` 凭据；口令由调用方保管。密文包含绑定标识，读取时再核对。文件采用私有目录和同目录临时文件，完成加密、刷盘后替换并同步目录。重新登录前先验证口令和已知目标绑定，以便在可能轮换服务器 token 前报告本机解密错误。

| 依赖 | 用途与维护来源 |
| --- | --- |
| age 0.13.0 | Linux 设备凭据加密。沿用现有 scrypt 参数，上限和写入均为 logN 16。[age 依赖决策](0031-storage-contract-dependencies.md) |
| sha2 0.10.9 | 不透明绑定摘要，复用 core 锁定版本。MIT 或 Apache-2.0。[RustCrypto](https://github.com/RustCrypto/hashes) |
| libc 0.2.191 | Linux 使用 fcntl 为继承的解锁 FD 设置 close-on-exec。MIT 或 Apache-2.0。[rust-lang/libc](https://github.com/rust-lang/libc) |
| windows-sys 0.61.2 | 使用既有依赖的凭据、控制台 API，见 [CLI 参数与平台适配](0032-cli-shell.md)。 |

普通写入、服务端确认和彻底删除回执使用现有空间数据库的 sync_state 键值表。写入代次在业务事务内登记，权威结果与删除已确认 outbox 或安装永久标记同事务持久化。回执只保存标识、代次、版本和结果。数据库 schema、设备身份和服务端 API 保持原有兼容性。具体行为见[桥接契约](../../spec/core-bridge.md)。
