$ErrorActionPreference = 'Stop'
$binary = Join-Path $PSScriptRoot 'target\debug\rust-rcs-lab.exe'
$pidFile = Join-Path $PSScriptRoot 'run\pids.json'
$runtimeDir = Join-Path $PSScriptRoot 'run\bin'
$runtimePattern = '^' + [regex]::Escape($runtimeDir + '\rust-rcs-lab-') + '[0-9a-f]{64}\.exe$'
if (Test-Path -LiteralPath $pidFile) {
    $entries = @()
    try { $entries = @(Get-Content -LiteralPath $pidFile -Raw | ConvertFrom-Json) } catch {
        Write-Warning 'pids.json was corrupted; removing it and stopping any lingering rust-rcs-lab processes.'
    }
    foreach ($entry in $entries) {
        $running = Get-CimInstance Win32_Process -Filter "ProcessId=$($entry.process_id)" -ErrorAction SilentlyContinue
        if (-not $running) { continue }
        $image = $running.ExecutablePath
        $isRuntimeCopy = $image -match $runtimePattern -and $image -eq $entry.binary
        $isLegacyPreview = $entry.role -eq 'rcs' -and $image -in @(
            (Join-Path $PSScriptRoot 'target\shared-frame\debug\rust-rcs-lab.exe'),
            (Join-Path $PSScriptRoot 'target\model-library\debug\rust-rcs-lab.exe')
        )
        if (($image -eq $binary -or $isRuntimeCopy -or $isLegacyPreview) -and $running.CommandLine -match "--role\s+$($entry.role)(\s|$)") {
            Stop-Process -Id $entry.process_id -Force -ErrorAction SilentlyContinue
            Write-Host "Stopped $($entry.role)."
        }
    }
    Remove-Item -LiteralPath $pidFile -Force -ErrorAction SilentlyContinue
}
$lingering = @(Get-Process -Name 'rust-rcs-lab*' -ErrorAction SilentlyContinue | Where-Object { $_.Path -and $_.Path.StartsWith($PSScriptRoot, [System.StringComparison]::OrdinalIgnoreCase) })
foreach ($proc in $lingering) {
    Stop-Process -Id $proc.Id -Force -ErrorAction SilentlyContinue
    Write-Host "Stopped lingering process $($proc.Id)."
}
Write-Host 'Task history is preserved in this project: data\rcs.json.'
