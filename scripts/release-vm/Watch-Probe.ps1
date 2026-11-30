#Requires -Version 5.1
# Interactive task on the dedicated Windows test guest. Only fixed probes, never arbitrary commands.
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient, UIAutomationTypes, System.Windows.Forms
$directory = New-Item -ItemType Directory -Path (Join-Path $env:LOCALAPPDATA DjhxReleaseVm) -Force
function Notepad-Probe {
    $marker = 'DJHX release VM Windows UI probe'
    $path = Join-Path $directory.FullName (([guid]::NewGuid().ToString('N')) + '.txt')
    New-Item -ItemType File -Path $path | Out-Null
    $editor = Start-Process notepad.exe -ArgumentList ('"' + $path + '"') -PassThru
    $clock = [Diagnostics.Stopwatch]::StartNew()
    do {
        $editor.Refresh()
        if ($editor.MainWindowHandle -ne [IntPtr]::Zero) { break }
        Start-Sleep -Milliseconds 250
    } while ($clock.Elapsed.TotalSeconds -lt 15)
    if ($editor.MainWindowHandle -eq [IntPtr]::Zero) { throw 'Notepad window did not appear in the interactive desktop' }
    $window = [Windows.Automation.AutomationElement]::FromHandle($editor.MainWindowHandle)
    $conditions = @([Windows.Automation.ControlType]::Edit, [Windows.Automation.ControlType]::Document)
    $control = foreach ($type in $conditions) {
        $condition = [Windows.Automation.PropertyCondition]::new([Windows.Automation.AutomationElement]::ControlTypeProperty, $type)
        $match = $window.FindFirst([Windows.Automation.TreeScope]::Descendants, $condition)
        if ($match) { $match; break }
    }
    if (!$control) { throw 'UI Automation did not find the Notepad edit or document control' }
    $value = $null
    $text = $null
    $hasValue = $control.TryGetCurrentPattern([Windows.Automation.ValuePattern]::Pattern, [ref]$value)
    if ($hasValue -and !$value.Current.IsReadOnly) { $value.SetValue($marker) }
    else { $control.SetFocus(); [Windows.Forms.SendKeys]::SendWait($marker) }
    $actual = if ($control.TryGetCurrentPattern([Windows.Automation.TextPattern]::Pattern, [ref]$text)) { $text.DocumentRange.GetText(-1).TrimEnd() }
        elseif ($hasValue) { $value.Current.Value }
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
