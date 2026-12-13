# ADR-0033：Linux 应用内使用 APT 安装已验证的 DEB

> 本文保留首次引入时的依赖与验收范围。0.3.6 候选实现已调整渠道判断和安装依赖，见 [ADR-0037](0037-deb-update-capabilities.md)。

状态：0.3.2 采用 PolicyKit 和 APT。依据为 [Linux DEB 更新契约](../../spec/linux-deb-updates.md)和[实施计划](../linux-deb-updates-implementation.md)。正式制品的验收与推广分别记入[发行记录](../releases/)。

0.3.1 的 Linux 适配仅打开浏览器下载，当时的签名目录只给 Windows/Android 提供安装目标。[ADR-0016](0016-automatic-updates.md)保留共享更新信任链，[ADR-0022](0022-primary-download-source.md)保留现有传输和浏览器手动入口。Linux 新增独立 DEB 目标，沿用现有发布物、签名目录和安装身份。

系统 APT 接收本地 DEB 并从已有软件源解析必要依赖。固定的安装助手复用 core 锁定的签名、摘要、序号和有效期校验。系统认证后交接签名信封和包字节，特权端在自己的目录重新核验，使用文件 ACL 单独授予 `_apt` 对包的读取和目录的穿越权限。通过 `DPkg::Pre-Install-Pkgs` v2 在 APT 已取得系统锁时再次检查实际事务，要求目标是同一份暂存文件。支持安装新的必要依赖，额外升级既有依赖、处理其他待配置包或卸载的事务留给用户在系统包管理器审阅。[APT 钩子协议](https://manpages.debian.org/bookworm/apt/apt.conf.5.en.html) · [方案对比](../linux-deb-updates-implementation.md#1-安装方案对比)

Ubuntu 24.04 amd64 验证环境使用 APT `2.8.3`（GPL-2 系列）、dpkg `1.22.6ubuntu6.6`（GPL-2+）、pkexec/polkit `124-2ubuntu1.24.04.4`（主体 LGPL-2.0+）、acl `2.3.2-1build1.1`（工具 GPL-2+）。DEB 声明运行时需要的 apt、pkexec、acl，dpkg 属于系统基础工具。发行版负责提供这些程序及其安全更新，安装助手通过固定绝对路径调用。组件及附带文件的完整许可见各系统包的 copyright 和 [APT 许可](https://github.com/Debian/apt/blob/main/COPYING)、[Ubuntu pkexec 包](https://packages.ubuntu.com/noble/pkexec)。

Tauri updater 2.14.1 继续用于 Windows；它的 Linux DEB 分支使用 `dpkg -i`，还包含认证失败后转入图形密码或终端 sudo 的路径。若未来采用该分支，应先解决依赖解析、认证取消和密码处理约束。[上游固定版本](https://github.com/tauri-apps/plugins-workspace/blob/updater-v2.14.1/plugins/updater/src/updater.rs#L1329-L1407)

Ubuntu 24.04 amd64 发布前验收覆盖两版隔离更新及候选包手动覆盖，最终包按摘要复核或复测，后续正式版之间的实升另记。旧 DEB 保留手动入口，APT 仓库和 AppImage 延后。目录推广前需部署能够验证新目标和 Linux 制品的生产工具。
