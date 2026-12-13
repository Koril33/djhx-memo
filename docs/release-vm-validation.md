# 三端发布前虚拟机验收实施手册

本手册供接手环境搭建与候选版本验收的 AI 协作者执行。平台现状表保留 2026-11-30 的首次探测结果。第一阶段复建命令、来宾配置、目标校验与系统应用探针见[本机入口](../scripts/release-vm/README.md)；实际结果见下文的第一阶段记录。每个候选包的业务结果另记于 `docs/releases/<版本>-validation.md`。

适用范围为从 GitHub Release 草稿取回的 Windows EXE、Ubuntu DEB 和签名 Android APK。以[发布流程](client-release.md)为入口，[产品规范](../spec/product-v1.md)、[同步协议](../spec/sync-protocol.md)、[一致性场景](../spec/conformance/scenarios.md)及目标版本 `spec` 提供业务判据。[现有本地检查与设备矩阵](validation.md)继续执行。

## 0. 接手任务与交付物

1. 从 Gitea 的 `codex/release-vm-validation` 取本文，按[项目协作规范](../AGENTS.md)使用独立分支。在宿主上先复核本文列出的环境，确认已有资产归属再选目标。旧 Vagrant 环境和 `Win10` 来源机都可能仍供用户使用。
2. 按第 3 节创建专用环境，完成第 4 节的第一阶段验收。先在无关系统应用里确认控件定位、可观察的操作结果及截图，再进入发布包。Windows、Ubuntu、Android 可分批搭建。同步服务尚缺时，继续运行能独立完成的桌面、安装包和证据检查。
3. 准备第 5 节的候选包、旧正式包及测试账号，按第 6 节跑三端业务用例。先通过一次手动或 AI 驱动的完整路径，再把稳定步骤交给脚本，逐步复用已有测试。
4. 交付可复跑的环境入口、三端结果和证据目录、本机实测记录、未通过项与具体阻塞条件。提交仓库的内容是可复用配置、脚本以及脱敏的版本记录。虚拟磁盘、运行状态、凭据、安装包、原始截图和日志存本机忽略目录。

工作前核对四类输入。需要可安全使用的 Windows 模板或安装介质、可读草稿的 GitHub 权限、独立测试 HTTPS 地址及其管理权限，以及各端可用的合成账号。现有 Windows 模板如含真实数据或需要关机才能克隆，先继续 Ubuntu、Android 和包校验，在报告标记 Windows 的具体阻塞条件。正式发布、生产服务和更新目录按[现有发布流程](client-release.md)由维护者处理。

## 1. 平台选择与本机现状

| 目标 | 首版选型 | 本机探测和待验证项 |
| --- | --- | --- |
| Windows | 用 VirtualBox 管理 Windows 10 22H2 x64 兼容性测试机。现有手工安装的 `Win10` 可作为起点，在专用克隆中配置测试用户和会话；无需迁入 Vagrant。后续加入 Windows 11 作为当前系统基线。 | `VBoxManage 7.0.12` 已读到运行中的 `Win10`、来宾版本 `10.0.19045` 和正在工作的 Guest Additions `7.0.12`。虚拟机 6 vCPU、8 GiB、NAT，未找到快照。交互式会话、WebView2 版本及输入法仍需在验收克隆中确认。 |
| Ubuntu | 用 Vagrant 声明 Ubuntu 24.04 amd64 配置，由 VirtualBox 启动。固定 box、桌面及预备脚本，使用 GNOME 登录到真实桌面，先测 Wayland，对受影响版本补 X11。 | Vagrant `2.4.9` 与 box `bento/ubuntu-24.04` `202510.26.0` 已在本机。`VBoxManage` 只列出 `Win10`；`C:/Project/vagrant` 保留旧项目，`vagrant global-status` 是缓存。本轮未启动 Ubuntu 或验证 GNOME。 |
| Android | 在 Windows 宿主上运行官方 Android Emulator，ADB 按序列号控制专用 AVD。首版用 API 35 x86_64，API 29 最低版本和 ARM64 真机另列。 | SDK 有 API 35 x86_64 镜像，AEHD 2.2 可用。`Win10` 保持运行时，临时 AVD 实际通过 ADB 打开系统设置，确认前台窗口并取得 720×1280 PNG。待验证 Ubuntu 也在线时的三端持续运行及真实同步。 |

这个组合适合先建立桌面验收。VirtualBox 提供生命周期、虚拟网卡和控制台，Vagrant 用来复建 Ubuntu。HashiCorp 列出的 VirtualBox 兼容系列包含 7.0，本机 7.0.12 发布于 2023 年。长期基线应另试受维护系列及匹配的 Guest Additions，再锁定通过探测的版本。Windows 10 22H2 常规支持已结束，保留它可验证现有用户升级，Windows 11 单独运行并记结果。[Vagrant 兼容说明](https://developer.hashicorp.com/vagrant/docs/providers/virtualbox) · [Oracle 7.0.12 手册](https://download.virtualbox.org/virtualbox/7.0.12/UserManual.pdf) · [Microsoft Windows 10 生命周期](https://learn.microsoft.com/en-us/lifecycle/announcements/windows-10-22h2-end-of-support-update)

宿主是 Windows 10 22H2、i5-12400、31.8 GiB 内存，盘剩约 258 GiB。`Win10` 运行时约有 9 GiB 空闲内存。以每次运行时的可用资源和启动健康检查决定能同时启动哪些目标。Android Emulator 在宿主运行。Google 公告 AEHD 于 2026-12-31 结束维护，Windows 后续可评估 WHPX。Oracle 记录了 Hyper-V 与 VirtualBox 共存的性能风险。变更宿主虚拟化设置前，优先在可回退环境验证。[Android 加速说明](https://developer.android.com/studio/run/emulator-acceleration) · [VirtualBox 与 Hyper-V 限制](https://docs.oracle.com/en/virtualization/virtualbox/7.2/user/Troubleshooting.html)

## 2. AI 如何进入三端

- **VirtualBox 控制层**使用 `VBoxManage` 查询指定 VM、读取状态、采集 `controlvm … screenshotpng … 0`、切换测试网卡链路和操作测试快照。控制台输入可以使用 VirtualBox 键盘接口，坐标点击可在可见控制台兜底。本机在临时无盘 VM 实际取得 720×400 PNG，控制台也接受了键盘事件。测试后已注销临时 VM。通过 Guest Additions 执行来宾命令需专用凭据，GUI 自动化需要已登录的交互式桌面会话。[Oracle VBoxManage 手册](https://docs.oracle.com/en/virtualization/virtualbox/7.0/user/vboxmanage.html)
- **Windows UI**在专用虚拟机内由已登录的测试用户启动 UI Automation 驱动。先按可访问名称、控件角色或 AutomationId 查找，验证安装器、应用窗口、文件选择器和托盘。遇到不可访问的 WebView 控件或系统弹窗，使用控制台截图、键鼠或人工处理并记录。复用[桌面原生冒烟测试](../desktop/README.md)加速前端回归，其调试构建单独记录。
- **Ubuntu UI**从 `vagrant ssh` 管理文件、依赖和执行命令。UI 驱动接入同一已登录 GNOME 会话，通过 AT-SPI 查找 GTK/WebKitGTK 控件；控制台键鼠用于选择器、输入法或托盘等场景。记录会话类型、缩放、语言、WebKitGTK 及托盘扩展版本，沿用[桌面原生验证经验](desktop-validation.md)。
- **Android UI**使用 `adb -s <序列号>`、UI Automator 无障碍树和原生输入事件操作已安装的 release APK，使用 `adb exec-out screencap -p` 保存 PNG。复用[设备端测试](../android/README.md)覆盖可直接执行的场景，区分 release 包外部操作、独立 debug 仪器测试和需要发布证书的仪器测试。[Android ADB 手册](https://developer.android.com/tools/adb)

首个能力探测应在测试桌面用无关应用验证「找到控件 → 执行键鼠 → UI 有可观察变化 → 出图」。通过后才进入产品场景。脚本按角色和稳定控件查找，先等待窗口及控件就绪，维护中英文定位。Android 冷启动探测首次超时，随后观察到启动属性就绪时活动查询仍可能断开，等待到系统设置可启动、前台可查询后才成功。预检应分别等待 ADB 连通、系统启动和应用活动可操作。安装器、IME 候选窗、布局裁切、触控可用性等由 AI 查看截图或观察，遇到权限或可访问性限制时明确记录受阻步骤。

## 3. 环境搭建顺序

### 3.1 宿主预检和目标绑定

从仓库根目录用 PowerShell 查询本机工具。以下 Windows 路径来自最近探测，换机器时用本机安装位置。VirtualBox 可能不在 PATH 中，优先查 `Get-Command VBoxManage.exe`，再查 `HKLM:\SOFTWARE\Oracle\VirtualBox` 中的 `InstallDir`。

```powershell
$vbox = 'C:\Software\VirtualBox\VBoxManage.exe'
$adb = (Get-Command adb.exe -ErrorAction Stop).Source
$sdk = Join-Path $env:LOCALAPPDATA 'Android\Sdk'
$emulator = Join-Path $sdk 'emulator\emulator.exe'

& $vbox --version
& $vbox list vms
& $vbox list runningvms
vagrant --version
vagrant box list
& $emulator -list-avds
& $emulator -accel-check
& $adb version
& $adb devices -l
```

在 `.local/release-vm/targets.local.json` 记录专用 Windows/Ubuntu VM 的名称、UUID、允许切换的网卡编号，以及 Android AVD 名称、验证时的 ADB 序列号和测试 HTTPS 根地址。工具临时路径或本机存储路径也放这里。每次执行安装、快照还原、离线切换或清理前，重新核对实际 VM UUID 或 `adb -s <序列号> emu avd name`。序列号可能随重启变化。发现目标与配置不匹配时，停止该目标上的写操作，其他目标可继续。

候选附件、运行记录和 Vagrant 工作状态放在 `.local/release-vm/`。可复用脚本、Vagrantfile 及无凭据的配置样例可位于 `scripts/release-vm/`，与运行状态分开。先单机测冷启动和交互，再测 Windows + Android，最后再试加 Ubuntu。记录可用内存和 VM 状态。出现设备反复断开或宿主频繁换页时，保留日志，切换为分批模式继续搭建。

### 3.2 Windows 10 专用虚拟机

1. 先确认可克隆的 Windows 模板仅含测试数据。若可从关机状态的模板制作完整克隆，指定新名称，例如 `djhx-release-win10`，将虚拟磁盘放到专用实验目录。完整克隆使用独立磁盘，模板保持原状态。若只有正在使用的 `Win10` 或无法确认其数据可用于验收，使用独立 Windows 安装介质新建测试机，或等维护者给可克隆模板。来源机保持运行时，可并行准备后续脚本。
2. 在专用 VM 中建立本地测试用户，以该用户实际登录桌面。准备 VirtualBox Guest Additions、正常工作的 WebView2 Runtime、中文输入法、清楚可见的分辨率与缩放。记录 Windows 版本、运行时版本、用户会话状态、语言与输入法。准备一个无产品数据的干净基线。传包用限定到本轮合成资料的临时共享目录或明确授权的文件通道，避免来宾访问整个宿主工作区。
3. 在该已登录桌面会话启动 GUI 驱动。例如先用 Windows PowerShell 的 `UIAutomationClient` / `UIAutomationTypes` 定位记事本的窗口及编辑控件，输入非敏感标记，通过控件文本或截图核对结果。宿主可用 `guestcontrol` 运行安装、哈希和查询命令。需要在可见会话启动驱动时，先在来宾会话中启动，或配置仅在该测试用户已登录时运行的任务，并验证该任务的结果能回传。
4. 由宿主从专用 VM 取控制台 PNG，确认画面与本次操作一致。记录 UAC、托盘溢出和系统对话框是否能观察，遇到权限桌面或驱动无法定位时保存现场并分别记录需人工介入的步骤。发布包后续通过交互式 NSIS 安装与应用内版本界面验收，另外记录 EXE 的 Authenticode 状态和安装器退出码。

已确认来源模板关机且仅含测试数据时，可用 `VBoxManage clonevm <模板UUID> --mode=machine --name=djhx-release-win10 --basefolder=<实验目录> --register` 注册完整克隆。以下 PowerShell 示例只适用于已确认的专用 VM。用 `--type gui` 启动可见控制台，截图目录要先建立。

```powershell
& $vbox showvminfo $testVmUuid --machinereadable
& $vbox startvm $testVmUuid --type gui
& $vbox controlvm $testVmUuid screenshotpng $pngPath 0
```

### 3.3 Ubuntu 24.04 GNOME

1. 在新的 Vagrant 项目目录建立 `Vagrantfile`，优先固定已缓存的 `bento/ubuntu-24.04` `202510.26.0`、amd64 和 VirtualBox provider。使用专用名称 `djhx-release-ubuntu2404`，关闭默认 `/vagrant` 同步目录。先让 provider 可独立启动及 SSH，再配置桌面，便于区分基础镜像和桌面安装失败。[Vagrant 共享目录配置](https://developer.hashicorp.com/vagrant/docs/synced-folders/basic_usage)
2. 写入可重跑的配置脚本，从 Ubuntu 24.04 软件源准备 GNOME 桌面（例如 `ubuntu-desktop-minimal`）、GDM、`python3-pyatspi`、测试用文本编辑器、CJK 字体、IBus 中文输入法、AppIndicator 扩展和正常的 Secret Service。保留 Vagrant 的管理用户，另建用于真实登录和 GUI 测试的专用普通用户。配置后核对桌面与包依赖，安装正式 DEB 时交给 `apt` 处理该包声明的依赖。GUI 和 SSH 各自做一次重启验证。
3. 通过 VirtualBox 控制台登录 GNOME。从 `loginctl list-sessions` 找到活跃会话，再以 `loginctl show-session <会话ID> -p Active -p Type -p Name -p Remote` 核对是本地活动会话，记录实际为 Wayland 或 X11。AT-SPI 驱动应由同一用户在该会话里启动，继承真实会话的 D-Bus 和运行目录。仅能 SSH 或只从独立 D-Bus 会话读到控件时，继续排查桌面会话绑定。
4. 打开文本编辑器，通过 AT-SPI 找到实际窗口和编辑控件，用虚拟键盘或支持的控件动作输入合成标记，取 VirtualBox 控制台 PNG 并核对。Wayland 下当输入模拟或剪贴板效果不可靠时，优先使用真实控件操作及控制台键鼠，记录回退路径。正式包后续通过 `sudo apt install ./<包名>.deb` 安装，以 `dpkg-query -W djhx-memo` 核对安装版本，再由普通用户启动应用。[历史原生 Ubuntu 操作记录](desktop-validation.md)

以下是 Vagrantfile 起点，配置脚本由实施时补齐。内存和 CPU 为起始值，按宿主实际空闲资源调整。

```ruby
Vagrant.configure("2") do |config|
  config.vm.box = "bento/ubuntu-24.04"
  config.vm.box_version = "202510.26.0"
  config.vm.box_check_update = false
  config.vm.synced_folder ".", "/vagrant", disabled: true
  config.vm.provider "virtualbox" do |vb|
    vb.name = "djhx-release-ubuntu2404"
    vb.gui = true
    vb.memory = 4096
    vb.cpus = 2
  end
end
```

在该 Vagrantfile 所在目录依次执行 `vagrant validate`、`vagrant up --provider=virtualbox`、`vagrant ssh -c "cat /etc/os-release"`。确认注册的 Ubuntu VM 与本地配置中的 UUID 一致后，再进行桌面配置和测试。基础环境确认无真实账号后记录干净基线。

### 3.4 Android API 35 专用模拟器

1. 用 Android Studio Device Manager，或 SDK 自带的 `avdmanager`，从现有 API 35 Google Play x86_64 镜像创建 `djhx-release-api35`，记录镜像版本、ABI、内存和分辨率。使用专用 AVD 数据目录，勿重用 `Medium_Phone_API_35` 或真机。基础镜像不绑定个人 Google 账号。首次启动采用冷启动，以便验证初次配置的可复现性。[Android AVD 工具说明](https://developer.android.com/tools/avdmanager)
2. 启动后从 `adb devices -l` 找到实际序列号，再用 `emu avd name` 核对名称。按顺序等待 ADB 状态为 `device`、`sys.boot_completed` 为 `1`、系统设置可启动且前台可查询。首次冷启动可先给 180 秒配置化上限，超时报告停在哪一步。历史探测中 ADB 有过短暂断开，成功轮在约 85 秒启动系统设置，可以据此为重试和日志保留时间。
3. 打开系统设置，通过 UI Automator 找到一个可见控件，例如搜索或设置条目。执行返回或页面切换，并验证标题或前台页面变化，再取 Android PNG。PNG 用 Python 子进程或支持原生字节重定向的 PowerShell 写盘，验证文件能解码。ADB 仍可控制设备时，合成截图和系统应用探测可继续独立于产品 APK 执行。
4. 正式包通过 `apksigner verify --print-certs` 验证证书并记录，核对 APK ABI、目标应用 ID 和 versionCode，再安装到专用 AVD。同一应用 ID 的覆盖阶段使用 `adb -s <序列号> install -r <APK>`。从历史 `app.djhx.memo` 切换到 0.3.0 的 `site.djhx.memo` 时执行新装并验证两包隔离，保留原应用和数据。若系统拒绝安装，记录真实错误、候选证书和版本。[Android 项目安装及测试说明](../android/README.md)

宿主 PowerShell 创建示例需先为本机设置可用的 Java 和 SDK 环境。已有同名专用 AVD 时，核对配置后复用或另选新名称。

```powershell
$avdManager = Join-Path $sdk 'cmdline-tools\latest\bin\avdmanager.bat'
'no' | & $avdManager create avd -n djhx-release-api35 `
  -k 'system-images;android-35;google_apis_playstore;x86_64'
& $emulator -avd djhx-release-api35 -no-snapshot-load -no-snapshot-save
```

在另一宿主终端已绑定 `$adb` 和该 AVD 的 `$serial` 后，执行就绪及操作验证。第二条返回 `1` 后，仍需等待第三、四条反映实际就绪。

```powershell
& $adb -s $serial emu avd name
& $adb -s $serial shell getprop sys.boot_completed
& $adb -s $serial shell am start -W -a android.settings.SETTINGS
& $adb -s $serial shell dumpsys activity activities
```

### 3.5 隔离同步服务与断网控制

1. 从测试候选对应的服务端版本取官方发布包或按[服务端文档](../server/README.md)在 Linux 构建。用单独的目录和进程运行，使用独立 SQLite、epoch 和合成账号。宿主当前环境使用独立 Linux 主机或可在客户端分批运行时保持在线的 Linux 环境。复用[Nginx 样例](../server/deploy/nginx.conf)时，从新配置和测试域名开始，确保 HTTPS 证书链由正式客户端内置根信任，API 与 SSE 路由可达，SSE 保持长连接且关闭代理缓冲。[Linux 运维和 TLS 步骤](operations.md)
2. 三端先访问测试域名根路径下的 `/healthz`，期待返回 HTTP 200。然后在正式应用 UI 显式填写该测试 HTTPS 根地址，确认当前账号和服务器确为测试目标。用同一合成账号分别登录三端，先让一个端的新建笔记在另一个端确实可见。Android 可用浏览器先检查 TLS 画面，最终以正式应用登录和同步为准。缺少授权域名或受信证书时，在阶段报告中标明服务接入受阻，继续离线本机场景。
3. 桌面在已确认的测试网卡上切换 VirtualBox 链路，可用 `VBoxManage controlvm <测试VM的UUID> setlinkstate<N> off`，其中 `<N>` 换为实际网卡编号。记录切换前状态，原本连接的网卡结束时用同一命令的 `on` 恢复。确认来宾访问同步服务失败，宿主控制台截图仍可用。Android 在专用 AVD 关闭 Wi-Fi 和移动数据，确认实际断网及 ADB 仍可用。客户端自身网络提示与对端收敛都应观察。先完整恢复网络，再运行下一个场景。命令退出时通过清理逻辑恢复本轮改变的链路。若异常退出，运行记录应指出哪条链路尚需恢复。
4. 仅服务器不可达的场景独立注入。优先用测试服务或代理的按客户端隔离入口，保留健康对照端以及宿主管理路径。若三个来宾经 NAT 共享同一出口，先确认代理确能区分客户端再注入，避免把全服务中断当作单端故障。

## 4. 第一阶段验收点

第一阶段验收环境与证据链。三个操作系统分别执行和记录，性能与三端应用业务场景移交第二阶段；涉及同步的第一阶段前置条件单独列状态。历史的临时虚拟机和 AVD 探测仅用于复用能力，下表在正式专用环境上从头执行。

| 验收点 | 执行动作 | 通过标准和证据 |
| --- | --- | --- |
| ENV-01 宿主预检 | 运行统一预检入口，列出虚拟化工具版本、目标 UUID / AVD、运行状态与可用资源。把一个无效 UUID 或错误 AVD 名称作为输入。 | 正常配置能读出三端目标。错误目标在任何写操作前报 `BLOCKED`，报告指出不匹配项。保留脱敏预检摘要。 |
| ENV-02 Windows 可操作 | 冷启动专用克隆，登录测试用户，在记事本定位控件并输入合成标记，保存控制台截图。 | 能报告已登录用户会话及 UI Automation 定位方式，截图可打开且显示预期变化。重开测试窗口并再次操作成功。 |
| ENV-03 Ubuntu 可复建 | 在独立目录通过 Vagrant 启动 24.04，SSH 检查系统，登录 GNOME，用 AT-SPI 找到编辑控件并输入标记，保存控制台截图。 | 记录 box 版本、VM UUID、实际桌面会话、AT-SPI 命中结果及可读截图。重启仍可 SSH，并可重新接入已登录图形会话。 |
| ENV-04 Android 可操作 | 冷启动专用 API 35 AVD，以限定序列号的 ADB 进入系统设置，再用 UI Automator 操作一个控件，保存截图。 | 名称、序列号、API 和 ABI 对得上。可记录操作前后页面变化，截图能解码。退出模拟器后重启可重新绑定目标。 |
| ENV-05 取证故障演练 | 三端各用一条故意不匹配的无害界面断言，例如要求测试标记以外的文本。不要让故障依赖断电或删除资料。 | 每端首次失败同一轮生成可读 PNG 和报告，报告包括平台、触发步骤、预期、实际及截图位置。重新执行不得覆盖首次截图或把失败改记为通过。演练用例与产品失败分开标注。 |
| ENV-06 网络和退出恢复 | 对三端专用设备逐一停用测试网络并验证设备本身不可达测试端点，再恢复。模拟脚本在网络关闭期间报错。 | 截图通道仍可用，退出时恢复链路，重新验证可达。若某端仍可通过其他网卡访问，修正后再验收。保留断网、恢复和清理结果。 |
| ENV-07 包与基线就绪 | 准备干净基线和旧正式包基线，下载并校验三端旧包与候选包，确认应用身份。 | 清单有发布标签、提交、附件哈希与平台身份。至少复跑一次从干净基线启动到可安装状态。安装与升级业务断言按 VM-01、VM-07 记录。 |
| ENV-08 测试服务可用 | 启动独立服务，完成三端 HTTPS 健康检查。记录单机或并行可用模式。用候选正式包做一次合成账号登录和跨端收发探测。 | HTTPS 和实际应用同步有证据；账号和数据均处于隔离实例。如果服务尚未具备所需权限或 TLS，标 `BLOCKED`，仍可交付各端已验证的环境和离线结果。 |
| ENV-09 可交接性 | 使用交付的配置和入口从基线重新跑一遍无害操作，输出统一 `results.json` 和 `report.md`。 | 另一位执行者能定位到入口、设备、截图及未验收项。目标状态可恢复，本机路径或账号替换点明确，无需翻找聊天历史。 |

三端均有 `ENV-02` 至 `ENV-05` 的实测证据，且预检、网络恢复、包基线、服务和复跑记录齐备后，可进入完整候选验收。任一项受阻时列出具体前提，例如 Windows 模板、草稿权限或测试 HTTPS，并继续可以独立完成的场景。三端同时在线是否通过按实测单列，分批能够跑通的场景仍分别记录结果。

### 第一阶段本机实施记录

- 在独立分支实施；Windows 和 Ubuntu 专用来宾各 4 GiB，管理入口仅绑定宿主回环。Windows 克隆使用独立 VDI，不修改来源机。Ubuntu 固定 box，不挂载仓库；Android 使用专用 API 35 Google Play x86_64 AVD，不复用个人 AVD 或真机。
- `Invoke-ReleaseVm.ps1` 提供 `Preflight`、`Probe` 和 `Network`。先校验目标再改来宾状态；每轮证据独立保留。错误 Windows UUID 和不存在的 AVD 名称已实测被拦截，均退出 2，未进入 UI 探针。
- `v0.2.7` 与 `v-candidate/0.2.8-2` 的三端附件已下载并通过 SHA-256 校验。两份 APK 的签名证书相同，包名为 `app.djhx.memo`、code 22 → 23，含 x86_64 和 arm64-v8a；两份 DEB 均为 `djhx-memo` amd64；两份 Windows EXE 的 Authenticode 状态均为 `NotSigned`。本机证据：`.local/release-vm/packages/artifacts.json`。附件就绪不等于干净/旧版来宾基线或覆盖升级已验收。
- Windows 10 22H2 专用完整克隆为 4 GiB/2 vCPU。管理员初始化后已验证普通测试用户自动登录、`127.0.0.1:2223` 免密 OpenSSH、记事本 UI Automation 和故障证据。此版本的传统编辑控件报告为 `Pane`，根据 `Edit` 类和 AutomationId `15` 定位，再通过 Win32 编辑控件写入并精确读回。WebView2 Runtime 为 `158.0.4370.45`，已配置 `en-US`、`zh-Hans-CN`；中文组合输入另验。观察到管理员 PowerShell 的 UAC 确认；不等于候选安装器、托盘和文件选择器已验证。回环断网使用 Guest Control 穿越控制台通道取证并恢复；初始化共享与临时 HTTP 服务已移除。已实装旧 NSIS 0.2.7，核对每用户注册与二进制版本，再恢复干净快照并复跑。这里的干净基线是未安装产品的专用测试账户，不是从 ISO 全新安装的系统。
- Ubuntu 24.04.3 已在 4 GiB/2 vCPU 的专用 VM 上完成 Vagrant SSH、普通用户免密 SSH 和 GNOME Wayland 登录；AT-SPI 定位 Mousepad `text` 控件并写入、读回合成标记，可见 PNG 已核对。初次桌面安装切换到 NetworkManager，旧 networkd 等待单元使第一次启动多等约 120 秒，现已在配置中有条件停用。回环断网演练验证了来宾独立观测 `online → offline → online`，并保留关网时的截图。WebKitGTK 4.1 为 `2.52.6-0ubuntu0.24.04.2`，AppIndicator 为 `58-1ubuntu24.04.1`，中文输入法组件已装，实际组合输入及钥匙环解锁另验。实装旧正式 DEB 0.2.7、建立干净/旧版快照，并已从干净快照恢复后重跑 SSH 和 GUI 探针。
- Android 已冷启动，`adb` 从 `emulator-5554` 重新绑定至 `emulator-5556`。在 Settings 以 UI Automator 定位搜索入口、点击并确认进入聚焦搜索框，目视核对 720×1280 PNG；预期故障有独立截图。回环断网演练确认 Wi-Fi/移动数据停用后夹具不可达，模拟报错后恢复可达。建立 `clean-20261130`、`old-0.2.7-20261130`，核实旧正式 APK 实装 code 22，并恢复到未安装产品的干净快照。未测试覆盖升级业务。
- 三端同时运行时，统一 `Probe -ExerciseFailure` 和 `Network` 均通过各自断言；宿主余约 6.3 GiB 内存。这是一次并行环境冒烟和证据复跑，不代表长期稳定性或三端产品同步。三端都已建立 `clean-20261130` 与 `old-0.2.7-20261130`，从干净环境重新接入未安装产品；未运行候选包业务与覆盖升级。
- 第一阶段当时的 `ENV-08` 为 `BLOCKED`：没有获授权的独立、受正式客户端信任的测试 HTTPS。`ENV-06` 回环 HTTP 夹具仅探测来宾断网和退出恢复，不计为 HTTPS、SSE 或三端同步通过。后续维护者授权本轮仅用合成账号接入 `memo.djhx.site`，三端 HTTPS 与实际收发已有证据；这不是 SQLite／epoch 隔离验证。候选安装、实测和未闭合项见[0.2.8 三端虚拟机验证](releases/0.2.8-vm-validation.md)。

## 5. 测试环境、网络与版本基线

首次建议使用已公开的 `v0.2.7` 和第二份 `0.2.8` 草稿 `v-candidate/0.2.8-2`。2026-11-30 已确认两份记录都有三端附件和 `SHA256SUMS`，标签分别指向 `2a01747eb333520ef8314db404c6702cf3fc248b` 和 `8453432318004940388569b6afa888d2acc268cc`。Android 预期由 code 22 升为 code 23。此后每次从当前公开基线和目标草稿重新确认版本。在宿主终端已登录 `gh` 时，用 `gh release view <tag> --repo Koril33/djhx-memo` 核对草稿及附件，下载到各自的独立目录。优先选择带版本的三端文件名，根据发行清单校验后再传入来宾。[GitHub 发布列表](https://github.com/Koril33/djhx-memo/releases)

下载可用 `gh release download <tag> --repo Koril33/djhx-memo --dir <专用目录> --pattern <附件名>`。为每端校验该实际文件在 `SHA256SUMS` 对应的条目，PowerShell 可用 `Get-FileHash -Algorithm SHA256`。资产访问受阻时记录具体草稿与缺失附件，也可由维护者提供同一草稿的已验真附件和校验清单。下载或哈希不匹配的文件暂停安装，其他平台继续。

1. **安装包**固定已公开旧版与待发草稿，记录 tag、源码提交、下载来源、平台版本、SHA-256 和运行编号。同一版本多份草稿按提交和哈希区分。Android 记录包名、versionCode、ABI 和新旧 APK 证书一致性。Windows 记录安装器签名实际状态，应用更新包另查更新签名。Ubuntu 记录 DEB 包名、架构、版本以及安装后的包状态。
2. **环境**为 Windows 克隆、Ubuntu 测试 VM 和专用 AVD 固定测试用户、语言、缩放和分辨率。准备干净系统基线与已安装旧版基线，分别跑干净安装和覆盖升级。在本次升级前通过旧版 UI 建数据，快照分支仅用于切换测试前置条件。在线恢复 VM 快照后使用新账号和测试数据，或同时恢复协调一致的客户端和测试服务状态，以免旧游标、待发送操作与已前进的服务端状态互相污染。
3. **测试服务**使用独立 Go 服务、SQLite、epoch 与测试账号，服务由可持续在线的 Linux 环境托管。优先使用独立于本机桌面 VM/AVD 启停的 Linux 主机，便于分批回归；若只能在本机跑服务，先验证服务在各切换阶段均可用。固定一个各端可达的测试 HTTPS 地址，证书的域名和信任链须通过正式包。core 使用内置 WebPKI 根，仅导入系统自签 CA 不能作为验收路径。建议在隔离网络上用合法域名和受信证书，或选择已授权的独立测试 HTTPS 实例。所有客户端在正式流程前完成实际登录和可同步探测。[服务端入口](../server/README.md) · [core TLS 配置](../core/src/lib.rs)
4. **网络**分别验证断开指定设备网络及仅同步服务不可达两类。桌面用 VirtualBox 断开测试网卡，Ubuntu 的 SSH 可能同时断开，继续使用控制台。Android 关闭该 AVD 的 Wi-Fi 和移动数据，确认 HTTPS 请求无法到达而宿主 ADB 仍可用。若使用管理网卡，独立确认没有绕过断网路径。仅服务不可达由隔离测试服务或代理按客户端可区分的入口注入，先验证同账号其他客户端仍可访问。记录断网前后探测、SSE 或后续同步结果，脚本退出时恢复对应链路。
5. **并行与分批**能稳定并行时用同一账号连接三端。资源或加速器不允许时，用持久在线测试服务传递阶段状态，设备轮换开机，每端保持本轮磁盘及账号状态。离线冲突可先在 A 离线提交，再在 B 在线保存，最后 A 联网并让 C 验证；记录时间线与各端何时在线。三端同时在线、实时传播和真正并发编辑仍作为独立场景。如需同时运行，优先用另一台机器或隔离 ARM64 测试机承载 Android，再考虑改变宿主虚拟化配置。
6. **数据**每轮使用合成账号 A/B 与唯一笔记标记。三端分别登录同一 A 账号形成真实设备会话。B 用于隔离检查。密码或一次性邀请码由本机私有渠道传给驱动，登录时禁止截图和无障碍树归档。升级前通过产品 UI 或导出记下合成正文哈希、回收站/冲突状态、偏好与可核对的 UUID。诊断可读导出、只读数据库快照或 API 结果，业务操作走正式 UI。

## 6. 第二阶段与每个候选必跑场景

稳定基线先验证以下场景。失败和未执行项按平台分别记录，共享用例记录发起端、接收端和在线状态。测试夹具注明涉及的既有规范用例，例如 VM-05 对应 `SYNC-02`、`SYNC-07`，VM-06 对应 `SYNC-10`，VM-07 对应 `MIGRATION-01`。完整清单、性能指标和版本增量见[原验收矩阵](validation.md)及该版本契约。

### 首轮执行顺序

1. 从干净基线分别做候选包安装和本机空间冒烟。每端用本次运行自己的标记，例如 `qa-<run-id>-win-local`，验证退出、重开和导出后再进入账号场景。确保产品进程真的重新启动，桌面关闭到托盘和退出分别观察。
2. 启动独立同步服务，用同一个测试账号登录三端。在每端分别创建一条合成笔记，再轮换到另一端追加内容，第三端复核，直到三端都确实有写入和接收。可用应用内交互、导出或受支持的只读观察核对文本与 UUID。记录发起端、接收端及在线先后。
3. 用不同笔记依次跑离线重连、冲突、删除恢复和永久删除，避免一个场景的回收站或冲突状态干扰下一个。离线期间记录发起端本机可重开、对端还没有对应更新，恢复联网后才判断是否收敛。对每次等待设置场景级超时，初次等自动同步；只有手动刷新才成功时单列。SSE、重试退避和前台性能目标以规范为准。
4. 在独立的旧正式包基线上执行覆盖升级。分别保留本机笔记、账号笔记、回收站、偏好、冲突副本和离线待发项的升级前证明。升级后先离线重开，核对安装仍为同一应用及数据保留，再联网验证不丢、不重传。记录旧版和新版同时使用同一测试服务的结果。
5. 收尾前按目标版的 `spec` 运行增量回归。首次若使用 `0.2.8` 草稿，定向覆盖本机与账号空间的导入提示、取消和真实文件选择、Android 离线横幅与列表头、桌面列表/回收站多选和行号栏。使用分批模式时同时标记哪些平台曾并行在线、哪些收敛通过轮换确认。

### 场景与结果判据

| 场景 | 执行与判据 |
| --- | --- |
| VM-01 干净安装及本机空间 | 三端从干净环境安装候选包，确认应用版本和安装身份。断网未登录创建合成笔记，等待本地保存，正常退出或关闭进程重开，验证正文、搜索和本机空间保留；走一次删除、回收站、恢复及导出。 |
| VM-02 注册、登录与空间隔离 | 在测试服务用邀请码创建账号 A，三端分别登录。核对设备与当前账号。测试本机笔记仍留在本机及显式复制到 A 后的结果。切到 B 或本机时，A 的笔记、设备列表和待发内容不能串空间。 |
| VM-03 三端同步 | 用 `Windows → Ubuntu → Android → Windows` 一轮跨端传递，每端在候选包 UI 上至少成功发出一次新建和一次追加，另两端核对各自接收结果、同一 ID 和精确内容。在前台健康网络下先等自动同步，若只有手动刷新才可见，记录为单独结果。 |
| VM-04 离线保存与重连 | 轮流让每个客户端离线，打开既有账号笔记再编辑，同时离线新建另一条。等待本机提交完成后重启并仍保持离线，验证两条可见而其他端尚无变化。结合可用的保存状态和重开验证，Android 列表头按目标版本显示。恢复网络后等自动同步，三端验证正文和数量，确认无重复项、离线提示和真实同步状态都恢复。 |
| VM-05 同步冲突与删除竞态 | 从同一已知版本出发，两端离线编辑，按规定顺序恢复。先同步的正文留在原笔记，后同步分支产生可见冲突副本，第三端也能核对两份内容。另用独立笔记按[一致性场景](../spec/conformance/scenarios.md)验证先删后编辑，原笔记留在回收站，新正文进入副本。轮换负责写入和冲突的客户端；可以用分批方式作有序冲突验证。 |
| VM-06 跨端删除和恢复 | 一端普通删除后，另两端的普通列表和常规搜索不再显示该笔记，回收站保留正文。由另一端恢复，三端核对原 ID、正文和数量。每端另走一次适用的多选、撤销、确认和取消。彻底删除只对另设的合成笔记，按该版本契约验证永久删除标记及旧客户端重连时不会复活。 |
| VM-07 覆盖升级 | 在独立基线上以旧正式包保存本机笔记、当前账号笔记、回收站条目、冲突副本、偏好及一条离线待发送编辑。断网执行覆盖升级，不卸载、不清数据。新版本首次打开仍离线，核对内容、空间、安装身份和偏好。随后连接服务，核对账号在预期情况下保持登录、待发送操作只生效一次，跨端可见。至少安排一轮旧、新客户端混用。 |
| VM-08 平台交互与本版增量 | Windows/Ubuntu 走托盘隐藏恢复、退出、系统文件选择和中文输入法；Ubuntu 记录 GNOME/Wayland，Android 走返回键、切后台/重开、输入法和文件选择器。三端检查 Markdown 导入导出、中文/emoji、浅深色及关键窗口尺寸。每次从本版 `spec` 增加定向回归，覆盖变更的空、加载、错误、重试与成功状态。 |

VM-07 的安装渠道单独记。Windows 用发布 EXE 覆盖，Ubuntu 用 DEB 包管理原包升级，Android 用同证书 APK `adb install -r` 验证更新身份，并另走原生安装器确认流程。只有在测试签名目录及策略能安全指向隔离目标时，才增加 Windows/Android 应用内更新验收，验证安装确认、取消和编辑保存屏障。若本版影响更新器而该路径未验证，报告标记阻塞。保持正式更新目录和公开 Release 的原有发布授权流程。[更新发布说明](update-publishing.md) · [自动更新契约](../spec/automatic-updates.md)

0.3.6 的 VM-07 还要按[隔离双版本升级](client-0.3.6-development.md#三条升级路径)验证 Ubuntu 24.04 amd64 应用内更新。记录源版本执行的助手、系统认证、APT 与 dpkg 审计、目标版本、重开次数和数据核对结果。手动安装成功不能替代这条路径。其他实装和真机缺项按[本版验收范围](client-0.3.6-development.md#本版验收范围)明确列为未验。

风险增量按改动补验。同步/鉴权补 SSE 丢失与兜底、服务端提交后丢响应、同步中继续输入、设备吊销与重登；迁移/数据补保存失败、迁移失败保护、崩溃恢复与旧库；平台补 X11、输入法不同组合、Android API 29、ARM64 真机和系统后台策略。压测按[产品规范](../spec/product-v1.md)的规模、前台/后台条件和样本要求独立测量，账本记录设备及资源情况。

## 7. 脚本、AI 观察与分工

首版用宿主 PowerShell 编排，来宾沿用 PowerShell、Shell 和当前 Android 工具。结构化结果和短报告用 `results.json` 和 `report.md`，与截图存到受 Git 忽略的 `.local/release-vm/<run-id>/`。先复用现有测试，正式安装包路径缺少能力时补来宾驱动。

| 顺序 | 固化为脚本 | 成功的最小证明 |
| --- | --- | --- |
| 1 | **预检和目标校验**。查 VBox/Vagrant/ADB/AVD、虚拟机和来宾身份、资源、屏幕、服务 HTTPS、安装包哈希及证书。仅操作明确绑定的专用 VM UUID 和 AVD 序列号，目标不符就报受阻。 | 能区分版本、缺依赖、会话未就绪、无可用设备和候选包错误。 |
| 2 | **环境和证据**。启停测试目标、获取状态、安装及读取真实版本、操控断网、生成合成数据、按 ID 存截图与受控日志。每步有超时和退出码，失败马上截图，异常退出恢复本次改动的链路。 | 每端都能运行一个可重复操作并产生可打开的截图。主动注入一次失败，检查证据和清理。 |
| 3 | **稳定业务步骤**。三端独立跑 VM-01，再用共享场景数据驱动 VM-03、VM-04、VM-06、VM-07。等待可观察状态，比较精确内容、笔记计数、UUID 或导出哈希，并记录受影响端和耗时。 | 同一旧包与候选包链路完整跑通。保留首次失败，单独记录重跑及其原因。 |
| 4 | **报告生成**。从结构化结果生成每个平台和每个共享场景一行的报告，并链接首个失败的截图。记录执行器、版本、预期和实际结果、重跑、日志摘要和阻塞项。 | AI 读取摘要即可定位目标平台与步骤，只打开失败截图和必要的日志片段。 |

AI 负责界面观感、裁切/焦点、中文输入法、系统弹窗等需要观察的步骤，以及分析失败、复现和撰写问题。已稳定的界面步骤逐个转为脚本；无障碍定位失败时先记录证据再观察，不能通过放宽业务断言给出通过。第一阶段完成条件是三端各自空环境一键预检、原生控件操作、截图验证和失败上报。第二阶段完成后，再把上述必跑路径作为候选验收入口。

脚本接口建议用一个 PowerShell 入口，接收阶段、目标、场景、运行编号和本机配置位置。动作先核验身份，设置超时，产出步骤结果，失败抓图，最后恢复本轮专用资源。先复用[本地模块检查](validation.md)、[桌面原生冒烟](../desktop/README.md)和[Android 设备测试](../android/README.md)，在报告标记哪些运行来自已发布安装包、哪些来自调试包。

## 8. 失败截图、问题描述与发布结果

- **触发时机**。断言失败、超时、安装错误或 AI 发现交互异常时，任何自动重试、关闭弹窗或恢复环境之前抓取现场。跨端问题分别记录发起、接收端截图。需要时保存输入前、失败后和恢复后截图。若画面黑屏、来宾未运行或设备已断开，保留截图命令错误与平台状态。
- **证据字段**。记录运行编号、场景/步骤、第一次失败时间、平台/系统/分辨率/输入法、旧版和候选包身份、网络状态、可复现步骤、预期、实际、用户影响和复现次数。证据名用 `<场景>-<步骤>-<平台>-<attempt>.png`。日志只附相应时间窗口和必要的脱敏摘要，不携带正文、账号凭据、邀请码或数据库。
- **结果分类**。`PASS` 为精确断言全部满足。`FAIL` 为可观察结果违背断言。`BLOCKED` 为环境、权限、操控或证据链阻止判断。`NOT RUN` 为该项本轮未执行，注明原因。已提交内容丢失、串账号、静默覆盖、不可恢复的保存/同步/升级故障按[发布阻断条件](validation.md)处理。核心用例出现 `FAIL` 或 `BLOCKED` 时向维护者标明剩余风险，由维护者决定是否公开。脚本不操作生产更新目录或发布状态。

以下模板用于记录可复现问题。

```text
标题：<平台/场景> <可见故障与触发条件>
版本与环境：<旧版本 → 候选版本，候选 SHA/包哈希，系统/输入法/网络>
步骤：<从哪个页面、哪种测试状态开始，逐步操作>
预期：<用户应看到什么，数据应处于什么状态>
实际：<看到了什么，哪端受影响，是否重开或恢复后仍存在>
影响与频率：<数据、流程或界面；首次失败、复现次数与重跑结果>
证据：<首个失败截图及关联端截图、日志摘要、本地相对路径>
```

按以下结构交接一轮结果。原始文件保存在本机忽略目录。单次运行结束前，逐个检查报告中的路径可打开。

```text
.local/release-vm/<run-id>/
  report.md                # 一页结论、三端矩阵、阻塞与证据索引
  results.json             # 每个目标、场景、步骤和尝试的结构化记录
  artifacts.json           # 新旧发布标签、提交、哈希与证书等包身份
  screenshots/             # 首次失败和必要的对照截图
  logs/                    # 脱敏后的有限日志片段
```

`results.json` 每条至少包含 `runId`、`platform`、`caseId`、`stepId`、`attempt`、`status`、`expected`、`actual`、`networkMode`、`durationMs`、`evidence` 和 `cleanupResult`。`report.md` 先列失败和阻塞，再列覆盖矩阵。环境演练失败标明是预期注入。真实失败需要区分候选包行为、驱动定位和虚拟化环境，列出确认所依据的截图、控件状态或最小日志。多个独立问题分别描述，复测引用原失败编号。

交付时附运行入口和命令、当前使用的专用 VM 或 AVD 配置、已跑与未跑的场景、每个阻塞项需要的输入。登记本轮新建的环境及保留状态，收尾确认网络已恢复，真实账号、来源虚拟机和生产配置未被纳入测试。更新对应版本验证记录，并保留 Windows 11、Ubuntu X11、Android API 29/ARM64 与全面真机验收的独立结果。
