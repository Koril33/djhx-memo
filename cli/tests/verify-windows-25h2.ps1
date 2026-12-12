# Run inside an extracted phase-5 acceptance kit with Python 3.11+ on PATH.
$ErrorActionPreference = 'Stop'
$os = Get-CimInstance Win32_OperatingSystem
$version = (Get-ItemProperty 'HKLM:\SOFTWARE\Microsoft\Windows NT\CurrentVersion').DisplayVersion
if ($version -ne '25H2' -or $os.Caption -notmatch 'Windows 11' -or
    $os.ProductType -ne 1 -or [System.Runtime.InteropServices.RuntimeInformation]::OSArchitecture -ne 'X64') {
    throw 'This acceptance target requires Windows 11 25H2 x64.'
}
Write-Output "$($os.Caption) $version build $($os.BuildNumber)"
$packages = Join-Path $PSScriptRoot 'packages'
python "$PSScriptRoot/update_workflow.py" $packages
if ($LASTEXITCODE) { exit $LASTEXITCODE }
$temp = Join-Path ([IO.Path]::GetTempPath()) ("mxm-completions-" + [guid]::NewGuid())
try {
    $fixture = Get-Content "$packages/windows/fixture.json" -Raw | ConvertFrom-Json
    Expand-Archive -LiteralPath "$packages/mxm-$($fixture.new)-windows-x64.zip" -DestinationPath $temp
    python "$PSScriptRoot/completion_workflow.py" "$temp/mxm.exe"
    if ($LASTEXITCODE) { exit $LASTEXITCODE }
} finally {
    if ((Split-Path $temp -Parent) -eq [IO.Path]::GetTempPath().TrimEnd('\') -and
        (Split-Path $temp -Leaf) -match '^mxm-completions-[0-9a-f-]{36}$') {
        Remove-Item -Recurse -LiteralPath $temp
    }
}
