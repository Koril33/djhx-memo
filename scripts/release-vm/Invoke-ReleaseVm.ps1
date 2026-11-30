#Requires -Version 7.2
[CmdletBinding()]
param(
    [ValidateSet('Preflight', 'Probe', 'Network')][string]$Action = 'Preflight',
    [ValidateSet('all', 'windows', 'ubuntu', 'android')][string]$Platform = 'all',
    [string]$Config = (Join-Path $PSScriptRoot '../../.local/release-vm/targets.local.json'),
    [switch]$ExerciseFailure
)
$ErrorActionPreference = 'Stop'
$configPath = (Resolve-Path -LiteralPath $Config).Path
$local = Split-Path $configPath
$targets = Get-Content -Raw -LiteralPath $configPath | ConvertFrom-Json
$runId = (Get-Date -Format 'yyyyMMdd-HHmmss-fff') + '-' + [guid]::NewGuid().ToString('N').Substring(0, 6)
$run = New-Item -ItemType Directory -Path (Join-Path $local $runId)
$shots = New-Item -ItemType Directory -Path (Join-Path $run.FullName screenshots)
$results = [Collections.Generic.List[object]]::new()

function Tool($program, [string[]]$argv, [int]$timeout = 25, [string]$outputPath, [string]$inputText) {
    $start = [Diagnostics.ProcessStartInfo]::new($program)
    $start.UseShellExecute = $false
    $start.RedirectStandardOutput = $true
    $start.RedirectStandardError = $true
    $start.RedirectStandardInput = $PSBoundParameters.ContainsKey('inputText')
    foreach ($arg in $argv) { $start.ArgumentList.Add($arg) }
    $p = [Diagnostics.Process]::Start($start)
    $stream = [IO.MemoryStream]::new()
    try {
        $output = $p.StandardOutput.BaseStream.CopyToAsync($stream)
        $errors = $p.StandardError.ReadToEndAsync()
        if ($start.RedirectStandardInput) { $p.StandardInput.Write($inputText); $p.StandardInput.Close() }
        if (!$p.WaitForExit($timeout * 1000)) { $p.Kill($true); throw "Timed out: $program (${timeout}s)" }
        $null = $output.GetAwaiter().GetResult()
        $stderr = $errors.GetAwaiter().GetResult().Trim()
        $bytes = $stream.ToArray()
        $text = [Text.Encoding]::UTF8.GetString($bytes).Trim()
        if ($p.ExitCode -ne 0) {
            $detail = if ($stderr) { $stderr } else { $text }
            throw "$(Split-Path -Leaf $program) exited $($p.ExitCode): $($detail.Substring(0, [Math]::Min(500, $detail.Length)))"
        }
        if ($outputPath) { [IO.File]::WriteAllBytes($outputPath, $bytes) } else { $text }
    } finally { $stream.Dispose(); $p.Dispose() }
}
function Resolve-Tool([string]$override, [string]$exe, [string]$fallback) {
    if ($override) { return (Resolve-Path -LiteralPath $override).Path }
    $command = Get-Command $exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) { return $command.Source }
    if ($fallback -and (Test-Path -LiteralPath $fallback)) { return $fallback }
    throw "Tool not found: $exe (set tools override in local config)"
}
$sdk = if ($targets.tools.sdk) { $targets.tools.sdk } elseif ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { Join-Path $env:LOCALAPPDATA 'Android/Sdk' }
function VBox {
    $install = (Get-ItemProperty 'HKLM:\SOFTWARE\Oracle\VirtualBox' -ErrorAction SilentlyContinue).InstallDir
    $fallback = if ($install) { Join-Path $install VBoxManage.exe }
    Resolve-Tool $targets.tools.vbox VBoxManage.exe $fallback
}
function Adb { Resolve-Tool $targets.tools.adb adb.exe (Join-Path $sdk 'platform-tools/adb.exe') }
function Find-Desktop($name) {
    $target = $targets.$name
    $id = [guid]::Empty
    if (!$target.uuid -or ![guid]::TryParse($target.uuid, [ref]$id) -or $id -eq [guid]::Empty) { throw "Missing or invalid $name UUID" }
    if ($target.name -notmatch '^djhx-release-[A-Za-z0-9_-]+$') { throw "Invalid dedicated $name VM name" }
    $info = Tool (VBox) @('showvminfo', "$id", '--machinereadable')
    if (($info -split '\r?\n') -notcontains ('name="' + $target.name + '"') -or
        ($info -split '\r?\n') -notcontains ('UUID="' + $id + '"')) { throw "$name name/UUID mismatch" }
    $info
}
function Find-Android([switch]$AllowOffline) {
    if ($targets.android.avd -notmatch '^djhx-release-[A-Za-z0-9_-]+$') { throw 'Invalid dedicated AVD name' }
    $emulator = Join-Path $sdk 'emulator/emulator.exe'
    if ((Tool $emulator @('-list-avds')) -split '\r?\n' -notcontains $targets.android.avd) { throw 'Configured AVD is not installed' }
    $adb = Adb
    $serials = @(foreach ($line in ((Tool $adb @('devices')) -split '\r?\n')) {
        if ($line -match '^(emulator-\d+)\s+(device|offline)$' -and ($Matches[2] -eq 'device' -or $AllowOffline)) { $Matches[1] }
    })
    if ($targets.android.serial) { $serials = @($serials | Where-Object { $_ -ceq $targets.android.serial }) }
    $matching = @(foreach ($serial in $serials) {
        if ((Tool $adb @('-s', $serial, 'emu', 'avd', 'name')) -split '[\r\n]+' -ccontains $targets.android.avd) { $serial }
    })
    if ($matching.Count -ne 1) { throw 'No unique online emulator matches the configured AVD name and optional serial' }
    $matching[0]
}
function Android([string[]]$argv, [int]$timeout = 25, [string]$outputPath) {
    Tool (Adb) (@('-s', (Find-Android)) + $argv) $timeout $outputPath
}
function Desktop-Ssh($name, [string]$command, [int]$timeout = 35, [string]$inputText) {
    $info = Find-Desktop $name
    if ($info -notmatch '(?m)^VMState="running"\r?$') { throw "$name VM is not running" }
    $target = $targets.$name
    if ($target.username -notmatch '^[a-z][a-z0-9_-]{0,30}$' -or $target.sshPort -notin 1024..65535) { throw 'Invalid SSH target' }
    # Never trust a loopback port without checking the bound VM's NAT rule.
    if ($info -notmatch "(?m)^Forwarding\(\d+\)=`"[^,`"]+,tcp,127\.0\.0\.1,$($target.sshPort),[^,]*,22`"\r?$") { throw "$name loopback SSH rule does not match the configuration" }
    $argsList = @('-T', '-o', 'BatchMode=yes', '-o', 'ConnectTimeout=5', '-o', 'StrictHostKeyChecking=accept-new',
        '-o', ('UserKnownHostsFile="' + (Join-Path $local ssh/known_hosts).Replace('\','/') + '"'),
        '-i', (Join-Path $local ssh/id_ed25519), '-p', "$($target.sshPort)", "$($target.username)@127.0.0.1", $command)
    $opts = @{}
    if ($PSBoundParameters.ContainsKey('inputText')) { $opts.inputText = $inputText }
    Tool (Resolve-Tool '' ssh.exe '') $argsList $timeout @opts
}
function Capture($name, $step) {
    $relative = "screenshots/$step-$name-1.png"
    $png = Join-Path $run.FullName $relative
    if ($name -eq 'android') { Android @('exec-out', 'screencap', '-p') -outputPath $png }
    else {
        $info = Find-Desktop $name
        if ($info -notmatch '(?m)^VMState="running"\r?$') { throw "$name VM is not running" }
        $null = Tool (VBox) @('controlvm', $targets.$name.uuid, 'screenshotpng', $png, '0')
    }
    Add-Type -AssemblyName System.Drawing
    $image = [Drawing.Image]::FromFile($png, $false)
    try { if ($image.Width -lt 1 -or $image.Height -lt 1 -or $image.RawFormat.Guid -ne [Drawing.Imaging.ImageFormat]::Png.Guid) { throw 'Invalid PNG' } }
    finally { $image.Dispose() }
    $relative
}
function Record($name, $case, $step, $status, $expected, $actual, $elapsed, $evidence = @(),
    $cleanup = 'No VM network or product data changed', $network = 'unchanged') {
    $results.Add([ordered]@{ runId = $runId; platform = $name; caseId = $case; stepId = $step; attempt = 1
        status = $status; expected = $expected; actual = $actual; networkMode = $network; durationMs = $elapsed
        evidence = @($evidence); cleanupResult = $cleanup })
}
function Android-Tree {
    $xmlPath = '/data/local/tmp/djhx-release-window.xml'
    $null = Android @('shell', 'uiautomator', 'dump', $xmlPath)
    [xml](Android @('shell', 'cat', $xmlPath))
}
function Probe-Android {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        try {
            if ((Android @('shell', 'getprop', 'sys.boot_completed')) -eq '1') {
                $null = Android @('shell', 'input', 'keyevent', 'KEYCODE_WAKEUP')
                $null = Android @('shell', 'wm', 'dismiss-keyguard')
                # FLAG_ACTIVITY_NEW_TASK | FLAG_ACTIVITY_CLEAR_TASK; supported by the API 35 shell.
                $start = Android @('shell', 'am', 'start', '-S', '-W', '-f', '0x10008000', '-a', 'android.settings.SETTINGS')
                if ($start -match '(?m)^Status: ok' -and (Android @('shell', 'dumpsys', 'window')) -match 'mCurrentFocus[^\r\n]+ com\.android\.settings/') { break }
                $last = 'Settings launch did not reach the focused foreground window'
            }
        } catch { $last = $_.Exception.Message }
        Start-Sleep -Seconds 2
        if ($clock.Elapsed.TotalSeconds -ge 180) { throw "Android did not reach Settings after ADB binding: $last" }
    } while ($true)
    if ((Android @('shell', 'getprop', 'ro.build.version.sdk')) -ne '35' -or (Android @('shell', 'getprop', 'ro.product.cpu.abi')) -ne 'x86_64') { throw 'Wrong Android API or ABI' }
    $tree = Android-Tree
    $button = $tree.SelectSingleNode("//node[@resource-id='com.android.settings:id/search_action_bar']")
    if (!$button) { $button = $tree.SelectSingleNode("//node[@text='Search settings' or @content-desc='Search settings']") }
    if (!$button -or $button.bounds -notmatch '^\[(\d+),(\d+)\]\[(\d+),(\d+)\]$') { throw 'UI Automator could not locate Settings search' }
    $x = ([int]$Matches[1] + [int]$Matches[3]) -shr 1
    $y = ([int]$Matches[2] + [int]$Matches[4]) -shr 1
    $field = "//node[@class='android.widget.EditText' and @focused='true']"
    if ($tree.SelectSingleNode($field)) { throw 'Settings unexpectedly began on an editable search page' }
    $null = Android @('shell', 'input', 'tap', "$x", "$y")
    $edit = $null
    for ($i = 0; $i -lt 3 -and !$edit; $i++) { $edit = (Android-Tree).SelectSingleNode($field) }
    if (!$edit -or ($edit.GetAttribute('resource-id') -notlike '*:id/open_search_view_edit_text' -and $edit.GetAttribute('text') -cne 'Search settings')) {
        throw 'Settings overview did not transition to a focused search field'
    }
    "API 35 x86_64; Settings overview -> focused search field ($($edit.GetAttribute('resource-id')))"
}

function Probe-Network($name) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $listener = [Net.Sockets.TcpListener]::new([Net.IPAddress]::Loopback, 0)
    $job = $null
    $passwordFile = Join-Path $run.FullName '.guestcontrol-password'
    $expected = 'Loopback test fixture reachable, unreachable offline, restored after forced error'
    $image = @()
    $cleanup = 'No network change made'
    $token = 'djhx-loopback-' + [guid]::NewGuid().ToString('N')
    try {
        $listener.Start()
        $port = $listener.LocalEndpoint.Port
        $job = Start-ThreadJob -ArgumentList $listener, $token -ScriptBlock {
            param($server, $marker)
            $bytes = [Text.Encoding]::ASCII.GetBytes("HTTP/1.0 200 OK`r`nContent-Length: $($marker.Length)`r`nConnection: close`r`n`r`n$marker")
            while ($true) {
                $connection = $server.AcceptTcpClient()
                try {
                    $stream = $connection.GetStream()
                    $stream.ReadTimeout = 2000
                    $request = [IO.StreamReader]::new($stream)
                    # Consume the fixture request before closing, avoiding a TCP reset on unread input.
                    for ($lineCount = 0; $lineCount -lt 32; $lineCount++) { if (!$request.ReadLine()) { break } }
                    $stream.Write($bytes, 0, $bytes.Length)
                    $stream.Flush()
                } catch [IO.IOException] {} finally { $connection.Dispose() }
            }
        }
        if ($name -eq 'android') {
            $wifi = Android @('shell', 'settings', 'get', 'global', 'wifi_on')
            $mobile = Android @('shell', 'settings', 'get', 'global', 'mobile_data')
            if ($wifi -notin '0','1' -or $mobile -notin '0','1') { throw 'Could not read restorable Android Wi-Fi/mobile data state' }
        } else {
            $info = Find-Desktop $name
            $nic = $targets.$name.nic
            if ($nic -notin 1..8 -or $info -notmatch "(?m)^nic$nic=`"nat`"\r?$" -or
                $info -notmatch "(?m)^cableconnected$nic=`"on`"\r?$") { throw 'Expected designated connected VirtualBox NAT NIC' }
            if ($name -eq 'windows') {
                $cred = (Get-Content -Raw -LiteralPath (Join-Path $local credentials.local.json) | ConvertFrom-Json).windows
                if (!$cred.password -or $cred.username -cne $targets.windows.username) { throw 'Missing local dedicated guest credentials' }
                [IO.File]::WriteAllText($passwordFile, $cred.password + [Environment]::NewLine)
            }
        }
        function Reachable {
            if ($name -eq 'android') {
                $cmd = "printf 'GET / HTTP/1.0\r\n\r\n' | toybox nc -w 3 10.0.2.2 $port || true"
                return ((Android @('shell', $cmd) 10) -like "*$token*")
            }
            $url = "http://10.0.2.2:$port/"
            if ($name -eq 'ubuntu') {
                return ((Desktop-Ssh ubuntu "curl -sS --noproxy '*' --max-time 3 $url || true" 12) -ceq $token)
            }
            $null = Find-Desktop $name
            $exe = 'C:\Windows\System32\WindowsPowerShell\v1.0\powershell.exe'
            $source = "curl.exe -sS --noproxy '*' --max-time 3 '$url'; Write-Output GUEST_END"
            $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($source))
            $arguments = @('-NoProfile', '-NonInteractive', '-EncodedCommand', $encoded)
            $reply = Tool (VBox) (@('guestcontrol', $targets.$name.uuid, 'run', '--exe', $exe, '--username', $cred.username,
                '--passwordfile', $passwordFile, '--timeout', '8000', '--', $exe) + $arguments) 12
            if ($reply -notlike '*GUEST_END*') { throw 'Guest reachability probe did not complete' }
            return ($reply -like "*$token*")
        }
        if (!(Reachable)) { throw 'Baseline local loopback fixture not reachable via guest NAT (check localhost NAT setting)' }
        if ($name -eq 'ubuntu') {
            # Record from the guest itself while the sole management link is off; read after restore.
            $guestLog = "/tmp/$token.log"
            $observer = ('while :; do if [ "$(curl -fsS --noproxy "*" --max-time 2 http://10.0.2.2:{0}/ 2>/dev/null)" = "{1}" ]; then echo online; else echo offline; fi >> "{2}"; sleep 1; done' -f $port, $token, $guestLog)
            $null = Desktop-Ssh ubuntu "systemd-run --user --quiet --collect --unit $token --property RuntimeMaxSec=80 /bin/sh -c '$observer'"
            Start-Sleep -Seconds 2
            if ((Desktop-Ssh ubuntu "head -n 1 $guestLog") -cne 'online') { throw 'Guest observer did not record the online baseline' }
        }
        try {
            if ($name -eq 'android') {
                $null = Android @('shell', 'svc', 'wifi', 'disable')
                $null = Android @('shell', 'svc', 'data', 'disable')
            } else {
                $null = Find-Desktop $name
                $null = Tool (VBox) @('controlvm', $targets.$name.uuid, "setlinkstate$nic", 'off')
            }
            if ($name -eq 'ubuntu') { Start-Sleep -Seconds 8 }
            else {
                Start-Sleep -Seconds 3
                if (Reachable) { throw 'Network isolation failed: guest still reaches fixture' }
            }
            $image = @(Capture $name 'network-offline')
            throw [OperationCanceledException]::new('Injected exit while the network is off')
        } catch [OperationCanceledException] {
            $actual = 'Fixture reachable before isolation and unreachable while offline; simulated error triggered cleanup'
        } catch {
            if (!$image) { try { $image = @(Capture $name 'network-before-restoration') } catch {} }
            throw
        } finally {
            $cleanup = 'RESTORE REQUIRED: automatic restoration did not finish'
            if ($name -eq 'android') {
                $null = Android @('shell', 'svc', 'data', $(if ($mobile -eq '1') { 'enable' } else { 'disable' }))
                $null = Android @('shell', 'svc', 'wifi', $(if ($wifi -eq '1') { 'enable' } else { 'disable' }))
            } else {
                $null = Find-Desktop $name
                $null = Tool (VBox) @('controlvm', $targets.$name.uuid, "setlinkstate$nic", 'on')
            }
            $cleanup = 'Link restored; fixture reachability verification pending'
            $reachable = $false
            for ($i = 0; $i -lt 6; $i++) {
                try { if (Reachable) { $reachable = $true; break } } catch { if ($i -eq 5) { throw } }
                Start-Sleep -Seconds 2
            }
            if (!$reachable) { throw 'Restored network could not reach loopback fixture' }
            $cleanup = 'Original network settings restored and guest reachability confirmed'
        }
        if ($name -eq 'ubuntu') {
            Start-Sleep -Seconds 3
            $recording = Desktop-Ssh ubuntu "systemctl --user stop $token; cat $guestLog; rm -f $guestLog"
            $states = $recording -split '\r?\n'
            if (($states | Where-Object { $_ -notin 'online','offline' }) -or
                ($states -join ',') -notmatch '^online(?:,online)*,offline(?:,offline)*,online(?:,online)*$') {
                throw 'Guest observer did not record online -> offline -> online'
            }
        }
        Record $name ENV-06 link-cycle PASS $expected $actual $clock.ElapsedMilliseconds $image $cleanup 'loopback-fixture'
    } catch {
        $errorText = $_.Exception.Message
        if (!$image) {
            try { $image = @(Capture $name 'network-blocked') } catch { $errorText += "; capture: $($_.Exception.Message)" }
        }
        Record $name ENV-06 link-cycle BLOCKED $expected $errorText $clock.ElapsedMilliseconds $image $cleanup 'loopback-fixture'
    } finally {
        if ($guestLog) { try { $null = Desktop-Ssh ubuntu "systemctl --user stop $token 2>/dev/null; rm -f $guestLog" 8 } catch {} }
        if (Test-Path -LiteralPath $passwordFile) { Remove-Item -LiteralPath $passwordFile -Force }
        $listener.Stop()
        if ($job) { Remove-Job -Job $job -Force }
    }
}

$platforms = if ($Platform -eq 'all') { @('windows', 'ubuntu', 'android') } else { @($Platform) }
foreach ($name in $platforms) {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $expected = 'Dedicated target identity and tool availability'
    try {
        if ($name -eq 'android') {
            $adbVersion = ((Tool (Adb) @('version')) -split '\r?\n')[0]
            $serial = Find-Android -AllowOffline:($Action -eq 'Probe')
            $actual = "$($targets.android.avd) @ $serial; $adbVersion"
        } else {
            $version = Tool (VBox) @('--version')
            $info = Find-Desktop $name
            $state = ($info -split '\r?\n' | Where-Object { $_ -like 'VMState=*' })
            $actual = "$($targets.$name.name) $($targets.$name.uuid); $state; VirtualBox $version"
            if ($name -eq 'ubuntu') {
                $vagrant = Resolve-Tool '' vagrant.exe ''
                $idFile = Join-Path $local 'ubuntu/.vagrant/machines/default/virtualbox/id'
                if (!(Test-Path -LiteralPath $idFile) -or (Get-Content -Raw -LiteralPath $idFile).Trim() -ne $targets.ubuntu.uuid) { throw 'Ubuntu Vagrant UUID differs from the bound VirtualBox target' }
                $actual += '; ' + (Tool $vagrant @('--version'))
            }
        }
        Record $name ENV-01 identity PASS $expected $actual $clock.ElapsedMilliseconds
    } catch {
        Record $name ENV-01 identity BLOCKED $expected $_.Exception.Message $clock.ElapsedMilliseconds
        continue
    }
    if ($Action -eq 'Network') { Probe-Network $name; continue }
    if ($Action -ne 'Probe') { continue }
    $clock.Restart()
    $case = @{ windows = 'ENV-02'; ubuntu = 'ENV-03'; android = 'ENV-04' }[$name]
    $expected = if ($name -eq 'android') { 'Native Settings control tap changes page and PNG decodes' }
        else { 'Native control interaction, exact marker readback and decoded PNG' }
    try {
        $actual = switch ($name) {
            android { Probe-Android }
            ubuntu {
                $session = Desktop-Ssh ubuntu 'for s in $(loginctl show-user "$USER" -p Sessions --value); do p=$(loginctl show-session "$s" -p Active -p Type -p Remote); if echo "$p" | grep -qx Active=yes && echo "$p" | grep -qx Remote=no && echo "$p" | grep -Eq "^Type=(wayland|x11)$"; then echo "$p"; exit 0; fi; done; exit 1'
                $null = Desktop-Ssh ubuntu 'systemd-run --user --wait --pipe --collect gsettings set org.gnome.desktop.interface toolkit-accessibility true'
                $source = (Get-Content -Raw (Join-Path $PSScriptRoot probe-ubuntu.py)) -replace "`r`n", "`n"
                $probe = Desktop-Ssh ubuntu 'systemd-run --user --wait --pipe --collect /usr/bin/python3 -' -inputText $source
                "$($session -replace '\r?\n', '; '); $probe"
            }
            windows {
                $request = '$ProgressPreference="SilentlyContinue"; try { $path = Join-Path $env:LOCALAPPDATA "DjhxReleaseVm/Drivers/Request-Probe.ps1"; if (!(Test-Path -LiteralPath $path)) { $path = "C:\ProgramData\DjhxReleaseVm\Request-Probe.ps1" }; & $path } catch { [Console]::Error.WriteLine($_.Exception.Message); exit 1 }'
                $encoded = [Convert]::ToBase64String([Text.Encoding]::Unicode.GetBytes($request))
                $reply = Desktop-Ssh windows "powershell.exe -NoProfile -ExecutionPolicy Bypass -EncodedCommand $encoded"
                $value = $reply | ConvertFrom-Json
                if ($value.user -ine $targets.windows.username -or $value.session -lt 1 -or $value.text -cne 'DJHX release VM Windows UI probe') { throw 'Windows interactive user, session or exact marker did not match' }
                $reply
            }
        }
        $image = Capture $name 'native-ui'
        Record $name $case native-ui PASS $expected $actual $clock.ElapsedMilliseconds @($image)
        if ($ExerciseFailure) {
            $clock.Restart()
            try {
                $impossible = 'intentionally-different-fixture-marker'
                if ($actual -like "*$impossible*") { throw 'Fault fixture unexpectedly matched' }
                $failureImage = Capture $name 'injected-mismatch'
                Record $name ENV-05 injected-mismatch FAIL "Injected: actual contains $impossible" $actual $clock.ElapsedMilliseconds @($failureImage)
                Record $name ENV-05 evidence PASS 'Intentional mismatch reports FAIL and saves a separate PNG' 'See the injected-mismatch record; not a product failure' $clock.ElapsedMilliseconds @($failureImage)
            } catch { Record $name ENV-05 evidence BLOCKED 'Capture the intentional mismatch' $_.Exception.Message $clock.ElapsedMilliseconds }
        }
    } catch {
        $errorText = $_.Exception.Message
        $image = @()
        try { $image = @(Capture $name 'native-ui-blocked') } catch { $errorText += "; capture: $($_.Exception.Message)" }
        Record $name $case native-ui BLOCKED $expected $errorText $clock.ElapsedMilliseconds $image
    }
}
$results | ConvertTo-Json -Depth 6 -AsArray | Set-Content (Join-Path $run.FullName results.json)
$os = Get-CimInstance Win32_OperatingSystem
$memory = "Host free RAM: $([math]::Round($os.FreePhysicalMemory / 1MB, 1)) GiB of $([math]::Round($os.TotalVisibleMemorySize / 1MB, 1)) GiB."
$summary = @("# Release VM $runId", '', $memory, '')
$summary += foreach ($row in ($results | Sort-Object @{Expression = { $_.status -eq 'PASS' }})) {
    $evidence = foreach ($file in $row.evidence) { "[$file]($file)" }
    '- **{0}** {1}/{2}/{3}: {4} {5} {6}' -f $row.status, $row.platform, $row.caseId, $row.stepId, ($row.actual -replace '\s+', ' '), ($evidence -join ' '), $(if ($row.caseId -eq 'ENV-06') { $row.cleanupResult })
}
$summary | Set-Content (Join-Path $run.FullName report.md)
Write-Output (Join-Path $run.FullName report.md)
if ($results.status -contains 'BLOCKED') { exit 2 }
