param(
    [string]$OutDir = (Join-Path $PSScriptRoot 'dist'),
    [string]$PackageName = ('ChingTech-AGV-Sim-' + (Get-Date -Format 'yyyyMMdd')),
    [switch]$SkipBuild
)
$ErrorActionPreference = 'Stop'
Set-Location -LiteralPath $PSScriptRoot

$releaseExe = Join-Path $PSScriptRoot 'target\release\rust-rcs-lab.exe'
if (-not $SkipBuild -or -not (Test-Path -LiteralPath $releaseExe)) {
    Write-Host 'Building release binary (cargo build --release --locked)...'
    & cargo build --release --locked
    if ($LASTEXITCODE -ne 0) { throw 'Release build failed.' }
}
if (-not (Test-Path -LiteralPath $releaseExe)) {
    throw "Release binary not found: $releaseExe"
}

New-Item -ItemType Directory -Path $OutDir -Force | Out-Null
$stageRoot = Join-Path $OutDir $PackageName
$zipPath = Join-Path $OutDir ($PackageName + '.zip')
if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
if (Test-Path -LiteralPath $zipPath) { Remove-Item -LiteralPath $zipPath -Force }
New-Item -ItemType Directory -Path $stageRoot -Force | Out-Null

# 1. Core executable & scripts
Copy-Item -LiteralPath $releaseExe -Destination (Join-Path $stageRoot 'rust-rcs-lab.exe')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'start.ps1') -Destination (Join-Path $stageRoot 'start.ps1')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot 'stop.ps1') -Destination (Join-Path $stageRoot 'stop.ps1')
Copy-Item -LiteralPath (Join-Path $PSScriptRoot '重設管理員密碼.cmd') -Destination (Join-Path $stageRoot '重設管理員密碼.cmd')

# Portable 啟動.cmd (passes -ExecutionPolicy Bypass and -SkipBuild so no Rust/Cargo is required)
$startCmd = @"
@echo off
chcp 65001 >nul
cd /d "%~dp0"
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0start.ps1" -SkipBuild
if errorlevel 1 (pause & exit /b 1)
start "" "http://127.0.0.1:8210"
"@
[System.IO.File]::WriteAllText((Join-Path $stageRoot '啟動.cmd'), $startCmd, (New-Object System.Text.UTF8Encoding($false)))

# Portable 停止.cmd (passes -ExecutionPolicy Bypass)
$stopCmd = @"
@echo off
chcp 65001 >nul
powershell -NoProfile -ExecutionPolicy Bypass -File "%~dp0stop.ps1"
pause
"@
[System.IO.File]::WriteAllText((Join-Path $stageRoot '停止.cmd'), $stopCmd, (New-Object System.Text.UTF8Encoding($false)))

# 2. Current simulation data (maps, fleet, ECS sources/templates, state, accounts, and runtime-required 3D models)
$dataSrc = Join-Path $PSScriptRoot 'data'
$dataDst = Join-Path $stageRoot 'data'
New-Item -ItemType Directory -Path $dataDst -Force | Out-Null

$jsonFiles = @(
    'fleet.json',
    'ecs-sources.json',
    'ecs.json',
    'rcs.json',
    'wcs.json',
    'api-clients.json',
    'missions-v1.json',
    'operators.json'
)
foreach ($f in $jsonFiles) {
    $src = Join-Path $dataSrc $f
    if (Test-Path -LiteralPath $src) {
        Copy-Item -LiteralPath $src -Destination (Join-Path $dataDst $f)
    }
}

$mapsSrc = Join-Path $dataSrc 'maps'
if (Test-Path -LiteralPath $mapsSrc) {
    Copy-Item -LiteralPath $mapsSrc -Destination (Join-Path $dataDst 'maps') -Recurse
}

# Only copy shared-models folders actually served at runtime (skip large backup/transfer archives)
$eq010Src = Join-Path $dataSrc 'shared-models\eq010'
if (Test-Path -LiteralPath $eq010Src) {
    New-Item -ItemType Directory -Path (Join-Path $dataDst 'shared-models') -Force | Out-Null
    Copy-Item -LiteralPath $eq010Src -Destination (Join-Path $dataDst 'shared-models\eq010') -Recurse
}
$r3File = Join-Path $dataSrc 'shared-models\r3\uph-library-previews.mjs'
if (Test-Path -LiteralPath $r3File) {
    New-Item -ItemType Directory -Path (Join-Path $dataDst 'shared-models\r3') -Force | Out-Null
    Copy-Item -LiteralPath $r3File -Destination (Join-Path $dataDst 'shared-models\r3\uph-library-previews.mjs')
}

# 3. Quick-start guide for recipient
$readme = @"
============================================================
  Ching Tech 擎添工業｜AGV 調度模擬工作台（免安裝可攜版）
============================================================

【系統需求】
- Windows 10 / 11（64 位元）
- 免安裝 Rust、Python、Node.js，解壓縮即可直接執行。
- 執行前請確認本機連接埠 8210–8216 未被其他程式佔用。

【使用步驟】
1. 將整個壓縮檔解壓縮到任意本機資料夾（例如 D:\ChingTech-AGV-Sim）。
   ※ 請勿直接在壓縮檔預覽視窗內雙擊執行，務必先解壓縮。
2. 雙擊「啟動.cmd」：
   - 會自動啟動 7 個本機服務（外部介接入口、RCS、WCS、ECS、3 台模擬 AGV），
     並自動開啟瀏覽器前往 http://127.0.0.1:8210 。
   - 若 Windows Defender / SmartScreen 跳出提示，請點「其他資訊 → 仍要執行」。
3. 使用完畢後，雙擊「停止.cmd」即可乾淨關閉全部背景服務。

【各服務入口網址】
- 外部介接入口（日常叫車／任務追蹤）：http://127.0.0.1:8210
- RCS 車隊調度與地圖管理：          http://127.0.0.1:8211
- WCS 整張搬運作業流程：            http://127.0.0.1:8215
- ECS 設備交接與訊號模擬：          http://127.0.0.1:8216
- 標準 API v1 整合工作台：          http://127.0.0.1:8210/v1

【帳號與權限（若已啟用登入）】
- 如需重設管理員（admin）密碼，請直接雙擊「重設管理員密碼.cmd」。
- 所有地圖、車隊設定、ECS 訊號模板與任務紀錄皆保存在本資料夾的 data\ 目錄內。
"@
[System.IO.File]::WriteAllText((Join-Path $stageRoot '使用說明.txt'), $readme, (New-Object System.Text.UTF8Encoding($true)))

# 4. Compress into a single ZIP file
Write-Host "Creating single zip package: $zipPath"
Compress-Archive -Path $stageRoot -DestinationPath $zipPath -CompressionLevel Optimal
Remove-Item -LiteralPath $stageRoot -Recurse -Force

$sizeMb = (Get-Item -LiteralPath $zipPath).Length / 1MB
Write-Host ("DONE: {0} ({1:N2} MB)" -f $zipPath, $sizeMb)
