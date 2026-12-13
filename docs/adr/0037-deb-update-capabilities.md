# ADR-0037 Linux DEB 取包与安装分别判断

0.3.6 设计决定，尚未编码或完成跨发行版验证。补充 [ADR-0033](0033-linux-deb-in-app-updates.md) 的安装条件与 [ADR-0036](0036-update-coordination.md) 的调度。行为以 [DEB 更新契约](../../spec/linux-deb-updates.md)为准。

## 原因

首批提权安装只在 Ubuntu 24.04 amd64 上验收。0.3.5 把系统版本、已安装包、助手和认证程序合并为一次渠道判断，失败便只给浏览器入口。即使修改桌面渠道，[core 的包校验](../../core/src/update_catalog.rs)仍要求本机包可升级，[特权助手](../../core/src/bin/install-deb/linux.rs)仍会拒绝其他系统。环境验收范围和软件支持条件需要分开记录。

## 取舍

1. 使用官方发行渠道与架构选择签名目标。普通权限下独立完成目录检查、传输、包身份校验与另存。参考 [Tauri 分步下载与安装](https://v2.tauri.app/plugin/updater/)，保留项目现有目录签名和 DEB 交接流程。发行版清单、继承关系和版本比较均无法证明当前会话具备系统授权或安全安装能力。
2. 继续由用户触发 [PolicyKit](https://polkit.pages.freedesktop.org/polkit/pkexec.1.html) 和系统 APT。桌面预检仅供交互选择，授权后重新核对受信文件和安装条件。[APT 模拟](https://manpages.debian.org/trixie/apt/apt-get.8.en.html)缺少实际事务的锁，不能取代[解包前计划检查](https://manpages.debian.org/trixie/apt/apt.conf.5.en.html)。对协议或执行保证不确定的系统保留手动处理。沿用 #89 的触发器与审计边界。
3. 保留独立 DEB。像 [VS Code](https://code.visualstudio.com/docs/setup/linux) 一样接入仓库需增加仓库运维、签名及软件源变更。当前不增加此职责，也不自动调用其他安装后端。
4. 按 [Debian 包关系](https://www.debian.org/doc/debian-policy/ch-relationships.html#binary-dependencies-depends-recommends-suggests-enhances-pre-depends-breaks)区分必要和推荐依赖。0.3.5 包把 `apt`、`pkexec`、`acl` 列入 `Depends`。逐项核实仅用于应用内安装后改为 `Recommends`，保留现有 `gnome-keyring` 推荐关系。若发行版提供者名称有差异，核实实际文件、包归属和可满足的依赖表达式。继续随包提供受信助手、计划检查器和授权策略。dpkg 仍是 DEB 基础设施，GTK、WebKitGTK、托盘及其他启动所需依赖不能因放宽安装条件被移除。核查打包器自动追加项，最终以制品控制字段和实机装包为准。

没有新增随包第三方库或信任根。系统工具继续由发行版维护，既有许可基线见 ADR-0033。实测时记录各环境真实版本、提供包、许可与行为差异。采用新依赖或新的提权路径须另行评审。

## 后果

可以在精简系统继续检查下载。需要展示包状态、安装限制和有效的手动路径，维护多发行版实测及双版本升级验证。Linux 构建基线、实际设备验收和运行时能力各自记录。缺少运行库导致应用根本不能启动时，按[发行验收](../client-0.3.6-development.md)记录兼容性阻塞。
