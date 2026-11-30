# 发布虚拟机：第一阶段本机入口

本目录只包含可复用配置和系统应用探针，不启动产品、生产服务，不修改 Release。完整验收定义见[实施手册](../../docs/release-vm-validation.md)。从 Windows 宿主的仓库根目录执行，需 PowerShell 7.2+、OpenSSH 客户端、VirtualBox；按平台准备 Vagrant 或 Android SDK。包校验另需 Python 3.11+、Windows `tar.exe`、Android Build Tools/JDK。

## 初始化一次

```powershell
$lab = New-Item -ItemType Directory -Force .local/release-vm
New-Item -ItemType Directory -Force "$lab/ssh", "$lab/ubuntu", "$lab/android"
Copy-Item scripts/release-vm/targets.example.json "$lab/targets.local.json"
ssh-keygen -t ed25519 -f "$lab/ssh/id_ed25519" -C djhx-release-vm
```

对专用本机自动化密钥可留空 passphrase。另在该忽略目录建 `credentials.local.json`，结构为 `{"windows":{"username":"<测试用户>","password":"<本机口令>"},"ubuntu":{"username":"<测试用户>","password":"<本机口令>"}}`，与配置中的用户名一致。不要从生产复用口令，不进入日志、截图、Git 或共享目录；不把来宾桥接到 LAN。记录实际的 VM UUID，Ubuntu 的 SSH 端口可能因占用而改变。`tools` 留空时用 PATH、VirtualBox 注册表和 Android SDK 默认位置；有多套 SDK 时显式填写。

### Ubuntu 24.04

```powershell
Copy-Item scripts/release-vm/Vagrantfile "$lab/ubuntu/"
Push-Location "$lab/ubuntu"
vagrant validate
vagrant up --provider=virtualbox
vagrant ssh-config  # 用 HostName=127.0.0.1 的 Port；不提交输出
vagrant ssh -c 'lsb_release -ds'
# 核对 .vagrant/machines/default/virtualbox/id 与 VBoxManage showvminfo 后写入 targets.local.json。
$gui = (Get-Content -Raw ../credentials.local.json | ConvertFrom-Json).ubuntu
if ($gui.username -notmatch '^[a-z][a-z0-9_-]{0,30}$') { throw 'Bad GUI username' }
$source = (Get-Content -Raw ../../../scripts/release-vm/provision-ubuntu.sh) -replace "`r`n", "`n"
$source | vagrant ssh -c "sudo bash -s -- $($gui.username)"
if ($LASTEXITCODE -ne 0) { throw 'Ubuntu desktop provisioning failed' }
"$($gui.username):$($gui.password)" | vagrant ssh -c 'sudo chpasswd'
$u = $gui.username
(Get-Content -Raw ../ssh/id_ed25519.pub).Trim() | vagrant ssh -c "sudo -u $u install -d -m 700 /home/$u/.ssh && sudo -u $u tee /home/$u/.ssh/authorized_keys >/dev/null && sudo -u $u chmod 600 /home/$u/.ssh/authorized_keys"
vagrant reload
Pop-Location
```

`vagrant ssh` 是管理通道；探针以普通 GUI 用户通过同一回环转发登录，并由该用户的 GNOME systemd 会话运行 AT-SPI。GDM 自动登录不会解锁需要口令的登录钥匙环；测试涉及 Secret Service 时，若弹出解锁提示，用 VirtualBox 控制台手动用测试用户登录并单独记录，不将自动登录等同于钥匙环已验证。

### Windows 10 22H2

按[手册 §3.2](../../docs/release-vm-validation.md#32-windows-10-专用虚拟机)从**关机且维护者确认可复制**的模板做完整克隆，用 `showvminfo` 确认新 UUID/独立磁盘后，只改专用克隆。示例中 `2223` 应是宿主未占用端口，模板原有共享目录和 NAT 转发必须先清理；不可改原机。

```powershell
& $vbox modifyvm $testVmUuid --memory 4096 --cpus 2 --nic1 nat --nat-pf1 'release-ssh,tcp,127.0.0.1,2223,,22' --clipboard-mode disabled --drag-and-drop disabled
$boot = New-Item -ItemType Directory -Force "$lab/windows-bootstrap"
Copy-Item scripts/release-vm/Initialize-WindowsGuest.ps1,scripts/release-vm/Watch-Probe.ps1,scripts/release-vm/Request-Probe.ps1,"$lab/ssh/id_ed25519.pub" $boot
& $vbox sharedfolder add $testVmUuid --name release-bootstrap --hostpath $boot.FullName --readonly
& $vbox startvm $testVmUuid --type gui
```

在克隆里用模板管理员登录一次，用**来宾内**管理员 PowerShell 执行下列命令；口令由来宾安全提示读取。检查已安装 Guest Additions，否则先安装。先确保 NAT 能访问所需的 Windows 组件源；来宾 OpenSSH Server 已有时不重新下载。新建测试用户不加入管理员组。UAC 确认不要通过宿主 SSH 跳过。

```powershell
$share = '\\VBOXSVR\release-bootstrap'
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$share\Initialize-WindowsGuest.ps1" -Username koril -PublicKeyPath "$share\id_ed25519.pub"
```

若来宾看不到 `\\VBOXSVR\release-bootstrap`，可把上述四个非敏感文件打包，经仅绑定宿主 `127.0.0.1` 的临时 HTTP 服务传入来宾（VirtualBox NAT 中通常为 `10.0.2.2`）；比较宿主、来宾的 `Get-FileHash` 后在来宾解包执行，随即关闭临时服务。不要分享整个工作区或凭据目录。

重启克隆后检查已进入普通测试用户桌面；首次登录有隐私设置界面时，为专用测试用户关闭非必要选项并完成初始化。持久 bootstrap 共享要在克隆正常关机后从宿主移除：`& $vbox sharedfolder remove $testVmUuid --name release-bootstrap`。自动登录口令只保存在本机忽略目录和克隆的 Winlogon 配置中。探针通过宿主回环 SSH 发送固定请求，由来宾交互会话中的任务用 UI Automation 操作记事本。检查 WebView2、中文输入法、UAC、托盘和文件选择器时不得用宿主桌面代替。

已初始化的克隆可在普通测试用户的 `%LOCALAPPDATA%\DjhxReleaseVm\Drivers` 下成对更新 `Watch-Probe.ps1` 和 `Request-Probe.ps1`，并仅从该用户的交互登录启动更新后的 watcher（用 `powershell.exe -NoProfile -MTA -WindowStyle Hidden -ExecutionPolicy Bypass -File <完整文件路径>`）。宿主优先使用这份专用配置；没有用户覆盖才使用 `C:\ProgramData\DjhxReleaseVm` 下的初始化版本。不要在同一登录会话启动两个使用相同请求目录的 watcher。

若初始化在创建测试账户后中断，先检查错误；仅确认是本脚本创建的专用账户时才用 `-Resume` 重试，脚本会检查账户描述并复用已有配置文件。Windows 可选 OpenSSH 功能首次安装时可能等待 Windows Update；如失败，保留错误码，不把 NAT 转发端口打开等同于 SSH 已启动。

### Android API 35

```powershell
$sdk = Join-Path $env:LOCALAPPDATA Android/Sdk
# 需要 Java 和 system-images;android-35;google_apis_playstore;x86_64 镜像。
'no' | & "$sdk/cmdline-tools/latest/bin/avdmanager.bat" create avd -n djhx-release-api35 -k 'system-images;android-35;google_apis_playstore;x86_64' -p "$lab/android/djhx-release-api35.avd"
```

只操作新的专用 AVD。关机时可在其 `config.ini` 固定 `hw.lcd.width=720`、`hw.lcd.height=1280`、`hw.lcd.density=240`、`hw.ramSize=3072`、`hw.cpu.ncore=3`。`& "$sdk/emulator/emulator.exe" -avd djhx-release-api35 -no-snapshot-load -no-snapshot-save` 冷启动。可将配置中的 `serial` 留空，通过控制台的 AVD 名称安全重绑；显式序列号与名称不匹配时停止。用 `adb -s <已核对序列号> emu kill` 停专用 AVD，不用关闭全局 ADB 服务。连续开机前先分批验收，出现 ADB 掉线或系统应用无响应要保留失败证据。

## 重跑与取证

```powershell
pwsh -NoProfile -File scripts/release-vm/Invoke-ReleaseVm.ps1 -Action Preflight
pwsh -NoProfile -File scripts/release-vm/Invoke-ReleaseVm.ps1 -Action Probe -Platform ubuntu -ExerciseFailure
pwsh -NoProfile -File scripts/release-vm/Invoke-ReleaseVm.ps1 -Action Probe -Platform windows -ExerciseFailure
pwsh -NoProfile -File scripts/release-vm/Invoke-ReleaseVm.ps1 -Action Probe -Platform android -ExerciseFailure
pwsh -NoProfile -File scripts/release-vm/Invoke-ReleaseVm.ps1 -Action Network -Platform android
```

每次产生独立的 `results.json`、`report.md` 和 PNG。状态 `BLOCKED` 返回 2；故障演练中的预期 `FAIL` 单列，不视为产品故障。用错误 UUID 或错误 AVD 的**配置副本**跑一次 `Probe`；该目标应在身份检查阶段被拦截，无来宾 UI 操作。探针仅操作桌面系统编辑器和 Android 系统设置；目视核对 PNG 中确有标记，不把文件能解码当作内容已检查。

`Network` 只探测宿主随机端口的回环 HTTP 夹具，不能替代隔离 HTTPS 服务。Windows 用 Guest Additions 在断网时运行探测；Ubuntu 预先启动同一来宾的有时限观察器，恢复 SSH 后读取连通序列。两端均要求配置中的网卡为 NAT；若 `10.0.2.2` 无法到达宿主回环，先查本机 NAT 设置，不临时改用生产站点。断网时不要强杀脚本；如果外部强制中止导致来宾未恢复，根据配置核对身份后恢复原网卡链路或 AVD 的 Wi-Fi/移动数据，再验证可达。只在各端独立通过后测试长时间并行；三端开机、三端 GUI 可操作、同步是三个不同结果。

[`check-packages.py`](check-packages.py) 校验本地附件及包身份，例如 `python scripts/release-vm/check-packages.py --build-tools <路径> --release <目录> <标签> <提交> <版本> <Android-code> --output <新的-artifacts.json>`；重复 `--release` 可对比旧版和草稿的 APK 签名证书。不会安装任何包。实测快照、恢复、测试账号或正式包业务结果按手册另记，不能由入口存在推定为通过。
