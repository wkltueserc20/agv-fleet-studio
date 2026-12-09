$ErrorActionPreference = 'Stop'
$binary = Join-Path $PSScriptRoot 'target\debug\rust-rcs-lab.exe'
$pidFile = Join-Path $PSScriptRoot 'run\pids.json'
$runtimeDir = Join-Path $PSScriptRoot 'run\bin'
$runtimePattern = '^' + [regex]::Escape($runtimeDir + '\rust-rcs-lab-') + '[0-9a-f]{64}\.exe$'
if (-not (Test-Path -LiteralPath $pidFile)) { Write-Host 'No project process records.'; exit 0 }
foreach ($entry in (Get-Content -LiteralPath $pidFile -Raw | ConvertFrom-Json)) {
    $running = Get-CimInstance Win32_Process -Filter "ProcessId=$($entry.process_id)" -ErrorAction SilentlyContinue
    if (-not $running) { continue }
    $image = $running.ExecutablePath
    $isRuntimeCopy = $image -match $runtimePattern -and $image -eq $entry.binary
    $isLegacyPreview = $entry.role -eq 'rcs' -and $image -in @(
        (Join-Path $PSScriptRoot 'target\shared-frame\debug\rust-rcs-lab.exe'),
        (Join-Path $PSScriptRoot 'target\model-library\debug\rust-rcs-lab.exe')
    )
    if (($image -eq $binary -or $isRuntimeCopy -or $isLegacyPreview) -and $running.CommandLine -match "--role\s+$($entry.role)(\s|$)") {
        Stop-Process -Id $entry.process_id
        Write-Host "Stopped $($entry.role)."
    }
}
Write-Host 'Task history is preserved in this project: data\rcs.json.'
