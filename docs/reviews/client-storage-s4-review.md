# 0.3.0 备份归档实现评审与 Windows 验证

2026-12-11 在存储开发分支核验 S4 归档、S5 恢复边界及 Windows 原生界面。依据[归档和资源契约](../../spec/client-storage-s0.md)、[存储接口](../../spec/client-storage-api.md)及[依赖选型](../adr/0031-storage-contract-dependencies.md)。

## 实现与复核

- 备份通过 core 协调屏障固定登记、SQLite 和附件，SQLite 每批最多 256 页。独立副本排除 WAL、SHM 和设备状态；输出使用 STORE，必要时使用 ZIP64。输出关闭及回读核验后才发布新文件。
- 验证在创建 ZIP 索引前检查中心目录、局部条目、ZIP64 和流式描述符的边界。声明清单和展开文件逐项满足角色、大小、CRC32、字节摘要及数据库归属要求。SQLite 先限制 schema 树的大小和对象数，再对照本机 migrations 及规范 schema，只读打开。新增表和触发器不能借合法迁移记录进入恢复流程。SQLite 源码格式依据 [SQLite Database File Format](https://www.sqlite.org/fileformat2.html)。
- age 0.13.0 的依赖清单、core / 桌面锁文件及第三方许可证已更新。读取在 KDF 前限制头部和 recipient、要求 scrypt logN=16，并认证至文件结尾。错误或取消时保留先前输出。
- 复核原生恢复发现 Windows 只读文件句柄不能可靠执行 `sync_all`，且重新打开已验证库若不复用防御配置会丢失 SQLite 值长与缓存限制。复核还发现用户选定目录中的恢复暂存应显式建私有 ACL。实现已改用可同步的句柄、受限的快照读取入口及应用拥有的恢复暂存目录。
- 桌面口令由 Win32 / GTK 原生对话框捕获，主窗口桥接只发操作意图。原生恢复确认绑定已验证的私有载荷，桌面旁路读取或手改路径不会取得恢复能力。

## 自动化

| 检查 | Windows 结果 |
| --- | --- |
| `cargo test --locked --manifest-path core/Cargo.toml --lib backup::tests -- --test-threads=1` | 普通往返、无覆盖写入、取消、显式不完整、额外 SQLite 对象拒绝、ZIP64 与流式描述符、口令错误 / 缺失、密文截断 / 尾部额外字节通过。本次匹配范围也覆盖了已验证源恢复、隔离旧 outbox 的原生测试 |
| 核验期补充的 WAL 与附件用例 | `backup::tests::backs_up_exact_attachment_generation_and_committed_wal` 通过。读取同一库最新已提交的 WAL 正文与登记代次，排除未登记暂存文件，破损代次按不完整结果报告 |
| 第三方 age 互操作 | 本机临时合成程序用 [filippo.io/age v1.2.1](https://pkg.go.dev/filippo.io/age@v1.2.1) 解开 Rust 生成的归档，再以相同格式加密交回 Rust 验证。双向得到相同 ZIP manifest。互操作程序在本机测试目录，生产构建不引入 Go age |
| Windows 原生调试构建 | `npm --prefix desktop run build` 与 `cargo build --locked --manifest-path desktop/src-tauri/Cargo.toml --features tauri/custom-protocol` 通过。测试包元数据为 0.2.15，编译时限定应用 ID 为 `site.djhx.memo.s7validation` |

## Windows WebView2 隔离实测

原生 EXE SHA-256 为 `97992f23b85dad73658408444436747cfa12c6600301719705749c9011a3c372`。独立 ID 首启经确认初始化，原正式客户端继续运行。下表全部使用合成笔记和独立目录。

| 场景 | 观察与核验 |
| --- | --- |
| Windows 目录分层 | 首次打开为 0 条记录。存储总览呈现 LocalAppData 下 data/state/cache、RoamingAppData 下 config 及固定 bootstrap；页面区分备份覆盖范围 |
| TODO 对齐与勾选 | 在对照视图确认勾选框与首行文本垂直对齐，勾选后源码和预览更新为完成。切换纯预览后取消勾选，原预览文档、列表项、复选框和文本的辅助功能节点索引保持稳定，显示位置与保存状态正常。该观察为关键操作前后的帧，未测每个合成帧 |
| 普通归档 | 从设置通过 Windows 保存对话框选择目标，经应用写入与回读成功。独立 ZIP 检查确认 STORE、CRC 和 manifest SHA-256 一致，角色为 storage、profiles、database 和可选 preferences。文件 SHA-256 为 `53a7fafa305da8bf7b7fe98c2590eee4a17410aa5820196078568a81cb43745e` |
| 原生恢复 | 打开普通归档，确认页显示 1 个空间、0 个缺失附件及隔离目标。显示确认页后更换了该测试输入路径下的文件，恢复仍消费已验证的原快照。新 dataset/profile UUID 与原值不同，普通笔记内容一致，原库证据一份、来源 ZIP 摘要与原值一致，新库 outbox 与 sync_state 为空，原数据集仍处于活动状态 |
| 加密归档 | Windows 原生弹窗两次遮蔽输入合成口令，经应用创建和回读。Go age 独立解密了实际生成的密文，ZIP 中 4 个声明载荷及 CRC 均核验通过。密文 SHA-256 为 `539fa0567321105a4b36e3a408b30782968532e3495cb0308fe1839663deff6e` |


## Windows 0.3.0 隔离候选补验

统一版本检查确认 Windows 等源码组件为 0.3.0，Android versionCode 为 31。本节使用 `site.djhx.memo.s7validation`，调试 NSIS 的显示名称为 `DJHX MEMO S7 Validation`。重新构建前端和 `tauri/custom-protocol` 桌面程序后，隔离候选打开同一套既有合成数据。定期备份设置与到期发布分别使用以下两次 0.3.0 构建。

| 场景 | 实测结果 |
| --- | --- |
| 定期备份设置 | 真实 WebView2 中从系统选择器授权专用本机测试目录，启用每天一个计划。保存的任务绑定原合成 dataset，设置为 24 小时、保留计划 7 份、无密码，界面显示 2026-12-12 16:39:24 到期。EXE SHA-256 为 `ae3752c50f6175a8606cca3d62ffc843ba6b229b4403abfbcd08e8edb561f11d` |
| 启动补跑与登记 | 停止隔离进程后，只在其测试任务文件设置了已到期的 `next_due_at`。修正前端后台忙态处理后的候选启动时，复用了原平台授权并写出一份 203163 字节的完整归档。核验 STORE、CRC、载荷 SHA-256，并确认 ledger 的任务、数据集、备份 ID、文件大小、归档及 manifest 摘要与文件一致。成功时间为 2026-12-11 16:43:35，下一次到期为次日同一时刻。再次启动后仍有一份归档且 ledger 摘要一致。EXE SHA-256 为 `a43336caa9813c1ccbd6e94caa5c255bf075507453fa71947e2a7cf0ca2919da` |
| 匹配版本的明文归档 | 归档 manifest 的来源版本为 0.3.0，包含 storage、profiles 和 database。SHA-256 为 `fac478dec29a3b311ae213360a6283321e8ce0c625cd1ac59c24c4466eb62e97`。该合成归档已交给 Linux 和 Android 验收使用 |
| 隔离 NSIS | 用相同 EXE 生成 x64 调试 NSIS，产品元数据为 0.3.0，Authenticode 状态为 `NotSigned`。安装包 SHA-256 为 `09df04835c325c393106396a8cb4709517b838df2e88ce8fc714d29cb6fbc694`。本轮仅构建安装包 |


## Windows 隔离安装烟测

基于前一节已验收的 EXE 重新生成调试 NSIS。测试模板保存在本机隔离目录，沿用当前用户安装逻辑及 `site.djhx.memo.s7validation`，将产品、显示名称和开始菜单文件夹都设为 `DJHX MEMO S7 Install Smoke`。使用专用安装目录和无快捷方式参数，测试包跳过 WebView2 安装，使用机器现有运行时。展开的模板确认安装和卸载注册键以测试 ID 派生，包内 EXE 名为 `djhx-memo-s7-030.exe`。

- 未签名测试安装包的 SHA-256 为 `59f834163eadfd64ded539bfbc3c384c4ccf5536ed3e963aec2d2fa5b577fa7b`。安装程序退出码为 0，HKCU 的 `Uninstall\site.djhx.memo.s7validation` 记录版本 0.3.0，产品显示名、安装目录和卸载器指向本机独立测试根。厂商路径和安装目录相符，落盘 EXE 与候选摘要一致，包含 7 个许可文件。对照了已知旧卸载键和日用程序文件摘要。
- 启动安装后的 EXE，隔离 WebView2 与主窗口初始化并响应，装载原先的合成数据集及 1 条测试笔记，现有成功备份记录一致。测试进程随后已停止，隔离安装注册保留供复测。

## Android SQLite 路径的静态交叉复核

备份目标库的写入及归档库的只读打开通用同一条路径处理。它解析由应用创建或核验的私有父目录，使 Android 系统别名先转换为实路径，叶文件仍按 SQLite 的 `NOFOLLOW` 打开。归档文件名在展开前经过白名单核验并在独占暂存中创建，恢复消费同一暂存的内容。该修正与现有 Dataset 打开策略一致。设备运行证据单独记录在 Android 验收。

## 剩余关口

- 加密归档实测中，应用曾同时显示后台通用失败提示和备份成功。前端已使定时状态刷新静默处理协调屏障返回的暂时忙态。后续 0.3.0 启动补跑通过，仍需在包含大数据集的真实界面重验备份中的提示。
- 初轮归档检查只比较附件摘要和登记。后续已验证编码头、登记尺寸及静态 PNG 容器，64 KiB 分块读取并检查取消。Windows 专项用实际 PNG 复核匹配尺寸，以及内容摘要一致但登记尺寸有误时拒绝生成完整归档。归档检查不执行整图像素解码。
- 本记录范围为 Windows 隔离的未签名开发构建、调试 NSIS、独立安装和启动。还需以正式候选身份核验实际制品安装与数据恢复，核验 Linux 光标以及 Windows、Linux、Android 归档交叉矩阵、SAF 目标故障及 KDF 时延和峰值内存。未操作真实笔记、账号、旧安装或生产发布流程。
