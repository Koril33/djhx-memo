#Requires -Version 5.1
# Interactive task on the dedicated Windows test guest. Only fixed probes, never arbitrary commands.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
using System.Text;
public static class ReleaseVmEdit {
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode, SetLastError=true)]
    public static extern IntPtr Read(IntPtr hwnd, uint msg, UIntPtr count, StringBuilder text,
        uint flags, uint timeout, out UIntPtr result);
    [DllImport("user32.dll", EntryPoint="SendMessageTimeoutW", CharSet=CharSet.Unicode, SetLastError=true)]
    public static extern IntPtr Write(IntPtr hwnd, uint msg, UIntPtr unused, string text,
        uint flags, uint timeout, out UIntPtr result);
}
'@
$directory = New-Item -ItemType Directory -Path (Join-Path $env:LOCALAPPDATA 'DjhxReleaseVm/ui-v2') -Force
function Notepad-Probe {
    $marker = 'DJHX release VM Windows UI probe'
    $path = Join-Path $directory.FullName (([guid]::NewGuid().ToString('N')) + '.txt')
    New-Item -ItemType File -Path $path | Out-Null
    $editor = Start-Process notepad.exe -ArgumentList ('"' + $path + '"') -PassThru
    $property = [Windows.Automation.AutomationElement]
    $classicEdit = [Windows.Automation.AndCondition]::new(
        [Windows.Automation.PropertyCondition]::new($property::ClassNameProperty, 'Edit'),
        [Windows.Automation.PropertyCondition]::new($property::AutomationIdProperty, '15'))
    $condition = [Windows.Automation.OrCondition]::new($classicEdit,
        [Windows.Automation.PropertyCondition]::new($property::ControlTypeProperty, [Windows.Automation.ControlType]::Edit),
        [Windows.Automation.PropertyCondition]::new($property::ControlTypeProperty, [Windows.Automation.ControlType]::Document))
    $clock = [Diagnostics.Stopwatch]::StartNew()
    $control = $null
    do {
        $editor.Refresh()
        if ($editor.MainWindowHandle -ne [IntPtr]::Zero) {
            $window = [Windows.Automation.AutomationElement]::FromHandle($editor.MainWindowHandle)
            $control = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
            if ($control) { break }
        }
        Start-Sleep -Milliseconds 250
    } while ($clock.Elapsed.TotalSeconds -lt 15)
    if (!$control) { throw 'UI Automation did not find the Notepad edit or document control' }
    $value = $null
    $text = $null
    $hasValue = $control.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$value)
    if ($hasValue -and !$value.Current.IsReadOnly) { $value.SetValue($marker) }
    elseif ($control.Current.ClassName -ceq 'Edit' -and $control.Current.AutomationId -ceq '15') {
        # This Windows 10 provider exposes the classic edit as a Pane with no writing pattern.
        $handle = [IntPtr]$control.Current.NativeWindowHandle
        $result = [UIntPtr]::Zero
        if ([ReleaseVmEdit]::Write($handle, 0x000C, [UIntPtr]::Zero, $marker, 2, 3000, [ref]$result) -eq [IntPtr]::Zero) { throw 'Classic Notepad edit did not accept WM_SETTEXT' }
    } else { $control.SetFocus(); [Windows.Forms.SendKeys]::SendWait($marker) }
    $actual = if ($control.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern, [ref]$text)) { $text.DocumentRange.GetText(-1).TrimEnd() }
        elseif ($hasValue) { $value.Current.Value }
        elseif ($handle) {
            $buffer = [Text.StringBuilder]::new(256)
            $result = [UIntPtr]::Zero
            if ([ReleaseVmEdit]::Read($handle, 0x000D, [UIntPtr]::new([uint32]256), $buffer, 2, 3000, [ref]$result) -eq [IntPtr]::Zero) { throw 'Classic Notepad edit did not answer WM_GETTEXT' }
            $buffer.ToString()
        }
    if ($actual -cne $marker) { throw 'Notepad UI Automation text readback did not match the marker' }
    $webview = @(Get-ChildItem "${env:ProgramFiles(x86)}\Microsoft\EdgeWebView\Application" -Directory -ErrorAction SilentlyContinue | Where-Object Name -match '^\d+\.')
    [ordered]@{ user = $env:USERNAME; session = (Get-Process -Id $PID).SessionId; automationId = $control.Current.AutomationId
        role = $control.Current.ControlType.ProgrammaticName; text = $actual; webView2 = @($webview.Name)
        languages = @((Get-WinUserLanguageList).LanguageTag) }
}
while ($true) {
    foreach ($file in (Get-ChildItem -LiteralPath $directory.FullName -Filter '*.request')) {
        if ($file.BaseName -notmatch '^[a-f0-9]{32}$') { continue }
        Remove-Item -LiteralPath $file.FullName
        $out = try { @{ ok = $true; result = (Notepad-Probe) } } catch { @{ ok = $false; error = $_.Exception.Message } }
        $pending = Join-Path $directory.FullName ($file.BaseName + '.pending')
        $out | ConvertTo-Json -Depth 4 -Compress | Set-Content -Encoding UTF8 -LiteralPath $pending
        Move-Item -LiteralPath $pending -Destination (Join-Path $directory.FullName ($file.BaseName + '.json'))
    }
    Start-Sleep -Milliseconds 500
}
