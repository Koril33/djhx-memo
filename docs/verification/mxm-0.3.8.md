# mxm 0.3.8 候选验证

2026-12-15。在 `codex/release-0.3.8` 的隔离数据目录中验证，源分支基于 `5964a7a`。以下记录开发构建结果。对应[行为契约](../../spec/cli-stability.md)、[平台计划](../mxm-stability-plan.md)、[独立评审](../reviews/0.3.8-release.md)。本次不要求 Windows 11、Debian 13 或 Android ARM64 真机。

## 环境与制品

- Windows 10 22H2 x64、MSVC Rust 1.99.1、Python 3.11、PowerShell 和 Windows Credential Manager。Ubuntu 24.04 x86_64、Rust 1.99.1、Python 3、GNOME Keyring 独立 D-Bus 会话、加密文件、独立 FD 和 systemd。未向生产实例写入测试账号或笔记。
- 回环 Go 实例使用专属数据库和 epoch。CLI 通过调试构建连接，仅故障注入用代理或模拟服务。正式版只用于不需要明文 HTTP 的旧数据试验。真实 HTTPS、正式签名和线上目录推广需另验。
- 更新测试在隔离源码副本注入临时公钥配置。用 `update_fixtures.py` 生成签名与异常目录，`package-mxm.py` 制包，`update_workflow.py` 驱动真实启动器。测试私钥不进入源码、远端或发行制品。

| 实测程序或归档 | SHA-256 |
| --- | --- |
| Windows 调试引擎 | `4cc0530e540c0a55c2eb0941516dbe58632f187f9abf739bb7bc7a99691346c2` |
| Linux 调试引擎 | `4ebde12421f04ffd54ba9ecd5b7a4b473b6ab1285d52bf7fd706f201edc2b48d` |
| Go 0.3.8 Linux 回环服务器 | `d03ba9dcac968e591bf84b5fbc30ca869617683fae378ed1576730f54e64fe1d` |
| Windows 更新测试 ZIP | `f85becd37d0bb02a9a19247a47cf8670619a78e9cd28cd8664c5056cd028372f` |
| Linux 更新测试 tar.gz | `7c285b0bff55ba5d1d3124ffb99313b21c45511c6801ead70ca97563b97f7950` |

## 逐项证据

代码基于 `c147223`，版本由 `44c020d` 统一。另见[双平台 29 个命令入口](mxm-0.3.8-calls.md)，含成功与预期拒绝、两代 PowerShell 的中文补全及初始代码页恢复。

下表的“通过”限所列场景。所有负例按预期错误和退出码判定。测试位于 [cli/tests](../../cli/tests/)，只使用合成资料。

| 编号 | 已通过的操作及断言 |
| --- | --- |
| 01 | `windows_console.py` 运行独立 Win32 控制台，测试隐藏输入、无附着控制台、重定向 stdin 未被误读、取消和超长行后的模式恢复。模拟服务上注册、重登、退出，加密归档创建、校验、预检和恢复均成功。 |
| 02 | `credential_workflow.py` 替身覆盖缺工具、无总线、无服务、锁定和可用。独立 GNOME Secret Service 实测旧系统凭据接管、同步和清理。 |
| 03 | `legacy_workflow.py` 由 v0.3.7 源码产生加密登录、待发和旧版回写。复开设备未变，原代次只发送一次。设备私有登记单测覆盖缺失、损坏、中断、旧版多次推进和同键新会话。已确认缺失与暂时锁定分别断言。 |
| 04 | `pipe_workflow.py` 和字节流单测验证单前缀、双前缀、内部 U+FEFF、空输入、无效 UTF-8、CRLF、8192 字节和保留开关。Windows 带 BOM 注册，Linux 同密码登录。Linux 正式旧启动器创建带 U+FEFF 口令的归档，候选显式保留后校验成功。 |
| 05 | 本机选择下跨空间命中账号，普通检索保持本机。错误解锁口令不影响本地查询。主动注销、被动失效后排除对应账号，显式单空间仍可读取。冲突范围退出 2 且 stdout 为空。 |
| 06 | 自吊销、吊销其他设备、客户端收到失效、指定空间保留默认、清理失败后重试、HTTP 200 伪确认和真实 204。Windows 和 Ubuntu 使用不同设备 ID 双向同步。定向退出 Linux 后，Windows 仍可继续。 |
| 07 | `account_workflow.py` 跨进程核对上次成功、待发、错误、初始化和解锁失败。无效历史或旧版改写不复用成功结论。冲突保留上一次成功时间。 |
| 08 | FD、systemd 加密凭据、错误口令、无交互、首次解锁与已有密文测试通过。受限环境不消费不相关输入。 |
| 09 | 离线诊断核对工具、服务、来源和未初始化目录。`doctor` 不读取秘密、不创建未用数据集。 |
| 10 | 真实服务前置代理注入 429、503、其他 5xx、错误状态配对、HTTP 200 缺状态、重复和非法等待头、断网、响应丢失、冲突及永久删除确认限流。提前重试不再发受限请求，原操作标识保留。达到真实图片配额时正文已确认、附件独立待传。 |
| 11 | 补全、嵌套命令、未知 UUID、空根和已建本机均覆盖。用法错误退出 2，无输出或建库副作用。业务失败退出 1，已提交结果仍可重查。 |

## 组合验证

- Windows 和 Linux 使用临时签名目录从 0.3.7 升至 0.3.8。验证错误签名、防回放、架构错配、截断、升级进程被终止、旧进程继续保存，以及笔记、图片、数据集和 PATH 保留。PowerShell、Bash、Fish、Zsh 原生补全均通过。两端安装脚本的损坏包、来源选择、同名冲突与重复安装通过。
- `backup_account_workflow.py`、`media_account_workflow.py`、`--fill-quota`、`backup_workflow.py` 分别验证只读恢复、旧 epoch 拒绝、加密归档、损坏附件、图片与 ZIP、分享和真实配额。已修复本机图片用量误取密及空输入多留草稿。Windows 首轮并发构建时安装回归超时，同一超时设置复跑通过。
- Windows 与 Ubuntu 的 CLI、core Clippy 以 `-D warnings` 通过。Windows 和 Ubuntu 均运行 CLI 单测和进程测试，每端 9 项通过。Ubuntu 缺少 rustfmt，格式检查在 Windows 的同版 Rust 上执行。Ubuntu 与 Go 的 15 项联调、回环服务冒烟通过。另跑 Ubuntu 25,000 条合成旧库回填，782 批，批次 P95 为 14.86 ms。未变更服务端 schema 或客户端迁移。
- 两个平台分别实测桌面与 CLI 共享账号，详见 [Windows 的原生桥](gui-image-native-0.3.8.md#windows-gui-与-mxm-同账号并行)和 [Linux 图形端](gui-image-linux-0.3.8.md#linux-桌面与-cli-并行使用同一账号)。

## 边界

Windows 10 上另以 Windows Terminal 1.25.3131.0 新建独占会话，先验证 `WT_SESSION` 存在、控制台内只有探针自身，再执行 `windows_console.py` 的交互与无控制台分支，隐藏输入、取消、溢出、凭据和备份回归通过。未核对所有终端宿主。真实系统 API 强制恢复失败、所有历史写入中断点、各端 GUI 与 CLI 同账号同时运行的所有组合、正式签名升级均未在此表确认。首次桌面密钥环分支的受控替身测试和独立 GNOME 实测需分开理解。正式发布状态以[发行记录](../releases/)为准。
