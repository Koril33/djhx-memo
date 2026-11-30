#Requires -Version 5.1
$ErrorActionPreference = 'Stop'
$directory = New-Item -ItemType Directory -Path (Join-Path $env:LOCALAPPDATA 'DjhxReleaseVm/ui-v2') -Force
$id = [guid]::NewGuid().ToString('N')
$request = Join-Path $directory.FullName "$id.request"
$response = Join-Path $directory.FullName "$id.json"
New-Item -ItemType File -Path $request | Out-Null
try {
    $clock = [Diagnostics.Stopwatch]::StartNew()
    while (!(Test-Path -LiteralPath $response)) {
        if ($clock.Elapsed.TotalSeconds -ge 25) { throw 'No response from interactive task; check that the GUI test user is logged in and the task is running' }
        Start-Sleep -Milliseconds 250
    }
    $payload = Get-Content -Raw -LiteralPath $response | ConvertFrom-Json
    if (!$payload.ok) { throw $payload.error }
    $payload.result | ConvertTo-Json -Compress -Depth 4
} finally { Remove-Item -LiteralPath $request, $response -ErrorAction SilentlyContinue }
