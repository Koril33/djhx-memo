# ADR-0036 原生更新协调与桌面重开

0.3.5 采用。实际验证范围见[发行记录](../releases/0.3.5-validation.md)。延续 [ADR-0016](0016-automatic-updates.md)、[ADR-0033](0033-linux-deb-in-app-updates.md) 和[客户端存储](../../spec/client-storage.md)。目标见[自动更新规范](../../spec/automatic-updates.md)。

## 一份调度状态

- core 统一计算检查到期、候选有效性和自动取包资格。原生平台提供单调时钟、进程/前台生命周期、网络计费快照和变化通知。桌面只由原生进程调度，Android 只由应用级协调器在前台调度。页面挂载、多个视图和事件重连只读状态。
- 每个任务持有操作标识及本次策略、来源、可见性和网络代次。检查完成、传输启动、写入完整回执前重新判定。等待网络和校验不占用 UI 线程、数据库事务或编辑器保存屏障。取消请求与真实工作结束分开，旧回执不得覆盖新意图。切源和收紧自动策略须能越过普通忙判断，先提升意图代次并阻止旧任务提交，再发取消并等待，不与新的传输并发。策略与完整包提交采用同一顺序裁决，明确回报已持久化的结果。
- 扩展现有快照，带服务实例标识、单调递增的修订号、操作类型和是否结束、可用动作及等待/错误原因。版本与摘要共同标识用户批准的目标。前端启动和恢复时先订阅再取快照，切服务时丢弃旧实例事件。状态变化时发通知，后台仅按需更新进度，操作结束后补取权威快照。回执要区分已完成、被合并、忙和失败。不能把忙时的旧快照当成新偏好已保存。
- 安装采用独占操作，原生端与迁移、重启待决、清包、偏好导入、归档核验、备份和恢复从操作开始到收尾双向互斥。桌面原生层对待决窗口生命周期操作和安装意向原子择一受理，以标识配对回执，争用失败不排队重放。先取得安装意向并阻止新冲突操作，允许完成本次编辑保存；进入持久化安全点后才阻止业务写入。锁获取顺序固定，取消等待不持有被等待的锁。不得把普通检查和下载也升级为安装独占锁。

## 网络判断

首选系统现有接口，不扫描 SSID、不根据 Wi-Fi 类型猜测、不向第三方探测网络。流量政策针对自动取包，目录检查另受自动检查开关控制。离线等待，查询错误、服务缺失或未知状态按未知处理。检测须可取消或受时限约束，失效的旧结果不能恢复资格。Android 由默认网络事件触发。桌面由后台工作线程定期取样，空闲期约 10 秒，传输期间约 1 秒，自动取包前强制另取新样本。单次探测逾 2.5 秒按未知处理，不堆积探测线程。

| 平台 | 拟用实现 | 非计费的判据 |
|---|---|---|
| Windows | 在原生工作线程初始化 COM，用 [INetworkCostManager::GetCost](https://learn.microsoft.com/en-us/windows/win32/api/netlistmgr/nf-netlistmgr-inetworkcostmanager-getcost) 查询首选 Internet 连接 | 仅明确的 [UNRESTRICTED](https://learn.microsoft.com/en-us/windows/win32/api/netlistmgr/ne-netlistmgr-nlm_connection_cost) 且无额外风险标志。固定、按量、漫游、超额或其他限制不自动放行 |
| Ubuntu | 通过 GIO 的系统总线读取 NetworkManager 的全局 [Metered](https://networkmanager.pages.freedesktop.org/NetworkManager/NetworkManager/gdbus-org.freedesktop.NetworkManager.html) | [NMMetered](https://networkmanager.pages.freedesktop.org/NetworkManager/NetworkManager/nm-dbus-types.html) 的 NO 或 GUESS_NO。后者向用户标明系统估计。YES 和 GUESS_YES 视作计费，UNKNOWN 保持未知 |
| Android | 保留 [ConnectivityManager.isActiveNetworkMetered](https://developer.android.com/reference/android/net/ConnectivityManager#isActiveNetworkMetered())，监听默认网络变化 | 活动网络可用且明确返回非计费。无活动网络时等待，回前台重读 |

操作系统的判断可能与实际账单不同，尤其是热点、VPN 或多路由。保留「仅提醒」和「手动检查」。网络切换中停止后续传输，无法撤销已消费的字节。禁止为测量而修改用户的网络配置。

**依赖。** [桌面锁文件](../../desktop/src-tauri/Cargo.lock) 已含 [windows 0.62.2](https://docs.rs/crate/windows/0.62.2)（MIT OR Apache-2.0，[Microsoft 维护](https://github.com/microsoft/windows-rs)）。在 Windows 目标显式锁定同版并仅启用所需 COM 与 NetworkListManager 功能，避免手写 COM 虚表。Linux 复用 [gtk 0.18.2](https://docs.rs/gtk/0.18.2/gtk/) 重导出的 gio 0.18.4（MIT，[gtk-rs](https://github.com/gtk-rs/gtk-rs-core)），不另加 D-Bus 框架。GTK 3 绑定为既有栈，实施前复查上游维护状况、许可清单、告警和实际锁文件差异。Android 使用平台 API。决策以平台探针成功为前提，选型变动需更新此记录。

## 恢复与交接

**跨进程缓存。** 选择启动在线复查目录并复用已验证包，避免再维护一份离线签名目录或将不受信的缓存回执升级为授权。网络不可用时保留待核验提示。普通状态继续使用 `update-state.json`，不直接向严格解析的格式塞入新字段。新旧状态副本不可降低固定防回放锚。切源时核验原始来源，不能将旧 URL 改写为新下载历史。

**安装尝试。** 原生协调器为一次确认生成一个 UUID，绑定版本和包摘要。Linux 复用该 UUID 写现有 DEB 事务回执，不再另造一个。桌面端使用固定引导目录的 desktop-update-attempt.json，Android 在原生私有记录中关联 PackageInstaller 会话或兼容安装键。均排除于备份和迁移。尝试记录写不成不得交接，分步写入中断时依据平台事实恢复，不能依赖导航文件补全授权。桌面记录见[存储格式](../../spec/client-storage-s0.md)。

**原笔记恢复。** 桌面使用默认状态根的 `bootstrap/` 下独立的 `update-return.json`，仅设备内部访问，原子写、限制 4 KiB、拒绝链接和未知格式，排除于同步、偏好、归档和目录迁移。保存本次尝试 UUID、应用和上下文、目标版本及摘要、数据集与空间 ID、已保存笔记 ID、创建时间和格式号。仅在保存成功且即将交接时写入，最长 15 分钟，时间倒退或不可信则放弃。交接前失败、取消或恢复旧版时失效；自动启动链路须独立传递一次性标识，与平台尝试记录及导航文件三方匹配。只读文件或只对比版本无法证明自动重开。普通启动、并发抢占失败或不匹配即放弃。新实例核实原生目标、通过开库与访问检查后，在实际导航前原子消费。损坏、无法消费、数据集或空间身份改变、冲突改投或笔记不可用时回到欢迎页。标记只用于导航，不替代安装日志、安全锚、账号授权或 Linux 事务回执。禁止通过命令行传递笔记信息。可选导航文件写入失败只跳过返回原笔记，不阻断更新。

**Windows。** 继续使用锁定的 Tauri updater 2.14.1，交接前确保数据及记录已经落盘。只有一个重启发起方。须实测安装器退出、受控重启参数的一次性传递及清理。做不到时禁止猜测恢复原笔记，记为待评审偏差，不能依赖原进程的成功回调或还原任意旧启动参数。

**Linux。** 由旧进程以当前普通用户、当前图形会话启动刚安装的固定 `/usr/bin/djhx-memo`，以受限的等待模式进入。只在确认助手空闲、目标已配置且程序身份、路径和权限仍受信后启动。子进程在初始化单实例插件和访问数据前等待旧进程真正退出。使用继承的 Unix 域套接字校验尝试标识、确认子进程已受理，再等待父进程退出关闭端点。确认与等待均有时限。正常路径只尝试一次。不能靠睡眠猜测，不能让 root 助手拉起 GUI，不能转发任意可执行路径、环境注入参数或笔记 ID。新进程仍经过原有 `may_open`、单实例与锁检查。若无法确认交接可用，保留人工重开路径，不调用第二次 APT。结果不明先恢复系统状态。

## 交付核验

按[开发计划](../client-0.3.5-development.md)验证首次匹配重开、最小权限、网络估计和取消时序。只有验证后才接受具体 API 和重开机制。若自动重开无法安全实现，必须记录阻塞并重新评审发行范围，不能把人工重开标为目标通过。
