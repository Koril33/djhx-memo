# ADR-0033：Linux 应用内使用 APT 安装已验证的 DEB

状态：0.3.2 采用 APT 路线，待实施、特权实现独立评审及制品验收。依据为 [Linux DEB 更新契约](../../spec/linux-deb-updates.md)和[实施计划](../linux-deb-updates-implementation.md)。

现有 Linux 适配仅打开浏览器下载，签名目录只给 Windows/Android 提供安装目标。[ADR-0016](0016-automatic-updates.md)保留共享更新信任链，[ADR-0022](0022-primary-download-source.md)保留现有传输和浏览器手动入口。Linux 新增独立 DEB 目标，沿用现有发布物、签名目录和安装身份。

首期选择本地 DEB 加系统 PolicyKit/APT。APT 可解析必要依赖且无需为项目单建仓库。新增的 Linux 原生安装程序及 PolicyKit action 需要特权输入、包锁、认证取消及中断回执的独立评审。复用锁定的 Rust 验签依赖与发行版的现有包管理工具；系统依赖与可用平台在隔离验收时记录。两条实现路线的取舍见[方案对比](../linux-deb-updates-implementation.md#1-安装方案对比)。

Tauri updater 2.14.1 继续用于 Windows；它的 Linux DEB 分支使用 `dpkg -i`，还包含认证失败后转入图形密码或终端 sudo 的路径。若未来采用该分支，应先解决依赖解析、认证取消和密码处理约束。[上游固定版本](https://github.com/tauri-apps/plugins-workspace/blob/updater-v2.14.1/plugins/updater/src/updater.rs#L1329-L1407)

Ubuntu 24.04 amd64 发布前验收覆盖两版隔离更新及候选包手动覆盖，最终包按摘要复核或复测，后续正式版之间的实升另记。旧 DEB 保留手动入口，APT 仓库和 AppImage 延后。目录推广前需部署能够验证新目标和 Linux 制品的生产工具。
