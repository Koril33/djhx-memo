#Requires -Version 5.1
#Requires -RunAsAdministrator
[CmdletBinding()]
param([Parameter(Mandatory)][string]$Username, [Parameter(Mandatory)][string]$PublicKeyPath, [switch]$Resume)
$ErrorActionPreference = 'Stop'
if ($Username -notmatch '^[a-z][a-z0-9_-]{0,19}$') { throw 'Invalid local GUI username' }
if ((Get-CimInstance Win32_OperatingSystem).BuildNumber -ne '19045') { throw 'Expected dedicated Windows 10 22H2 clone' }
if ((Read-Host 'Confirm this is the dedicated clone, not the source. Type djhx-release-win10') -cne 'djhx-release-win10') { throw 'Confirmation did not match' }
$key = (Get-Content -Raw -LiteralPath $PublicKeyPath).Trim()
if ($key -notmatch '^ssh-ed25519 [A-Za-z0-9+/=]+(?: [^\r\n]*)?$') { throw 'Expected one Ed25519 public key' }
$description = 'Dedicated release VM GUI probe'
$user = Get-LocalUser -Name $Username -ErrorAction SilentlyContinue
if ($user -and (!$Resume -or $user.Description -cne $description)) { throw 'An unconfirmed account already exists. Resume only a known release test account.' }
$password = Read-Host -AsSecureString 'Enter the local test account password (from host credentials.local.json)'
if ($user) { Set-LocalUser -InputObject $user -Password $password }
else {
    $user = New-LocalUser -Name $Username -Password $password -Description $description
    Add-LocalGroupMember -SID 'S-1-5-32-545' -Member $user
}
# Create the real profile first so the key lands in the same home directory SSH will use.
$profileKey = "HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\$($user.SID.Value)"
$existing = Get-ItemPropertyValue -LiteralPath $profileKey -Name ProfileImagePath -ErrorAction SilentlyContinue
if ($existing) { $homePath = [Environment]::ExpandEnvironmentVariables($existing) }
else {
Add-Type @'
using System.Runtime.InteropServices;
using System.Text;
public static class ReleaseProfile {
    [DllImport("userenv.dll", CharSet = CharSet.Unicode)]
    public static extern int CreateProfile(string sid, string name, StringBuilder path, uint length);
}
'@
    $profilePath = New-Object Text.StringBuilder 260
    $result = [ReleaseProfile]::CreateProfile($user.SID.Value, $Username, $profilePath, 260)
    if ($result -ne 0) { throw ('CreateProfile failed: 0x{0:X8}' -f $result) }
    $homePath = $profilePath.ToString()
}
$sshDir = New-Item -ItemType Directory -Path (Join-Path $homePath .ssh) -Force
$authorized = Join-Path $sshDir.FullName authorized_keys
Set-Content -Encoding Ascii -LiteralPath $authorized -Value $key
& icacls.exe $authorized /inheritance:r /grant:r "*$($user.SID):(F)" '*S-1-5-18:(F)' '*S-1-5-32-544:(F)' | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Could not set authorized_keys permissions' }
& icacls.exe $authorized /setowner "*$($user.SID)" | Out-Null
if ($LASTEXITCODE -ne 0) { throw 'Could not set authorized_keys owner' }

$driver = New-Item -ItemType Directory -Path 'C:\ProgramData\DjhxReleaseVm' -Force
foreach ($name in 'Watch-Probe.ps1', 'Request-Probe.ps1') { Copy-Item -LiteralPath (Join-Path $PSScriptRoot $name) -Destination $driver.FullName -Force }
$watcher = Join-Path $driver.FullName Watch-Probe.ps1
$action = New-ScheduledTaskAction -Execute 'powershell.exe' -Argument "-NoProfile -MTA -WindowStyle Hidden -ExecutionPolicy Bypass -File `"$watcher`""
$account = "$env:COMPUTERNAME\$Username"
$trigger = New-ScheduledTaskTrigger -AtLogOn -User $account
$principal = New-ScheduledTaskPrincipal -UserId $account -LogonType Interactive -RunLevel Limited
$settings = New-ScheduledTaskSettingsSet -ExecutionTimeLimit ([TimeSpan]::Zero) -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries
Register-ScheduledTask -TaskName DjhxReleaseVmProbe -Action $action -Trigger $trigger -Principal $principal -Settings $settings -Force | Out-Null

$logon = 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Winlogon'
Set-ItemProperty -LiteralPath $logon -Name DefaultUserName -Value $Username
Set-ItemProperty -LiteralPath $logon -Name DefaultDomainName -Value $env:COMPUTERNAME
Set-ItemProperty -LiteralPath $logon -Name DefaultPassword -Value ([pscredential]::new($Username, $password).GetNetworkCredential().Password)
Set-ItemProperty -LiteralPath $logon -Name AutoAdminLogon -Value '1'

# Only the host loopback NAT rule should forward SSH; do not use bridged mode.
$capability = Get-WindowsCapability -Online -Name 'OpenSSH.Server*' | Select-Object -First 1
if (!$capability) { throw 'Windows image does not expose the OpenSSH Server capability' }
if ($capability.State -ne 'Installed') { Add-WindowsCapability -Online -Name $capability.Name | Out-Null }
Set-Service sshd -StartupType Automatic
Start-Service sshd
if (!(Get-NetFirewallRule -Name OpenSSH-Server-In-TCP -ErrorAction SilentlyContinue)) {
    New-NetFirewallRule -Name OpenSSH-Server-In-TCP -DisplayName 'OpenSSH Server (dedicated NAT guest)' -Direction Inbound -Protocol TCP -LocalPort 22 -Action Allow | Out-Null
}
Write-Output 'Restart this test clone, then run the host Preflight and Probe. Remove the bootstrap share from the host after setup.'
