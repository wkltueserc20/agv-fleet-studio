param(
    [switch]$SkipBuild,
    [string]$DeploymentFile = $env:RCS_DEPLOYMENT_FILE,
    [Alias('Services')][string[]]$SelectService,
    [string]$DataDirectory = (Join-Path $PSScriptRoot 'data')
)
$ErrorActionPreference = 'Stop'
$projectDir = $PSScriptRoot
Set-Location -LiteralPath $projectDir
$agvServices = @()
$fleetFile = Join-Path $DataDirectory 'fleet.json'
if (Test-Path -LiteralPath $fleetFile) {
    try {
        $fleetCfg = Get-Content -LiteralPath $fleetFile -Raw -Encoding UTF8 | ConvertFrom-Json
        $simIndex = 0
        foreach ($v in @($fleetCfg.vehicles)) {
            $mode = if ($v.mode) { ([string]$v.mode).ToUpperInvariant() } else { 'SIM' }
            $enabled = if ($null -eq $v.enabled) { $true } else { [bool]$v.enabled }
            if ($mode -eq 'SIM' -and $enabled) {
                $simIndex++
                $svcName = if ($v.vehicle_id -eq 'CT-SIM-01') { 'agv01' }
                           elseif ($v.vehicle_id -eq 'CT-SIM-02') { 'agv02' }
                           elseif ($v.vehicle_id -eq 'CT-SIM-03') { 'agv03' }
                           else { 'agv-' + (([string]$v.vehicle_id).ToLowerInvariant() -replace '[^a-z0-9_-]', '') }
                $agvServices += @{name=$svcName;role='agv';port=[int]$v.port;vehicle_id=[string]$v.vehicle_id}
            }
        }
    } catch {
        Write-Warning "Failed to parse $fleetFile ($_); falling back to default 3 SIM vehicles."
    }
}
if (-not $agvServices.Count -and -not (Test-Path -LiteralPath $fleetFile)) {
    $agvServices = @(
        @{name='agv01';role='agv';port=8212;vehicle_id='CT-SIM-01'},
        @{name='agv02';role='agv';port=8213;vehicle_id='CT-SIM-02'},
        @{name='agv03';role='agv';port=8214;vehicle_id='CT-SIM-03'}
    )
}
$services=@($agvServices) + @(
    @{name='rcs';role='rcs';port=8211;vehicle_id=$null},
    @{name='integration-service';role='central';port=8210;vehicle_id=$null},
    @{name='ecs';role='ecs';port=8216;vehicle_id=$null},
    @{name='wcs';role='wcs';port=8215;vehicle_id=$null}
)
if ($PSBoundParameters.ContainsKey('SelectService')) {
    foreach ($name in $SelectService) {
        if ($name -notin $services.name) { throw "Unknown service: $name" }
    }
    $services = @($services | Where-Object { $_.name -in $SelectService })
    if (-not $services.Count) { throw 'Select at least one service.' }
}
$configuration = $null
if ($DeploymentFile) {
    $env:RCS_DEPLOYMENT_FILE = (Resolve-Path -LiteralPath $DeploymentFile).Path
    $configuration = Get-Content -LiteralPath $env:RCS_DEPLOYMENT_FILE -Raw | ConvertFrom-Json
}
$runDir = Join-Path $projectDir 'run'
$pidFile = Join-Path $runDir 'pids.json'
if (Test-Path -LiteralPath $pidFile) {
    $existingPids = @()
    try { $existingPids = @(Get-Content -LiteralPath $pidFile -Raw | ConvertFrom-Json) } catch { Remove-Item -LiteralPath $pidFile -Force -ErrorAction SilentlyContinue }
    foreach ($entry in $existingPids) {
        $process = Get-Process -Id $entry.process_id -ErrorAction SilentlyContinue
        if ($process -and $process.Path -and $process.Path -eq $entry.binary) {
            throw 'Services from this project folder are already running. Use stop.ps1 before changing the service selection.'
        }
    }
}
foreach ($service in $services) {
    $address = [System.Net.IPAddress]::Loopback
    $port = $service.port
    $configured = if ($configuration.services) { $configuration.services.PSObject.Properties[[string]$port].Value } else { $null }
    if ($configured.listen) {
        if ($configured.listen -notmatch '^(?:\[([^\]]+)\]|([^:]+)):(\d+)$') { throw "Invalid listen address for $($service.name)." }
        $hostAddress = if ($Matches[1]) { $Matches[1] } else { $Matches[2] }
        $address = [System.Net.IPAddress]::Parse($hostAddress)
        $port = [int]$Matches[3]
        if ($port -lt 1 -or $port -gt 65535) { throw "Invalid listen port for $($service.name)." }
    }
    $probe = [System.Net.Sockets.TcpListener]::new($address, $port)
    try { $probe.Start() } catch { throw "Port $port is in use or its listen address is unavailable. Check the deployment setting or use stop.ps1." } finally { $probe.Stop() }
    $healthAddress = $address
    if ($address.Equals([System.Net.IPAddress]::Any)) { $healthAddress = [System.Net.IPAddress]::Loopback }
    if ($address.Equals([System.Net.IPAddress]::IPv6Any)) { $healthAddress = [System.Net.IPAddress]::IPv6Loopback }
    $service.health_url = 'http://' + [System.Net.IPEndPoint]::new($healthAddress, $port).ToString()
    $service.listen_port = $port
    $service.web_url = if ($configured.web_url) { $configured.web_url } elseif ($configured.connect) { 'http://' + $configured.connect } else { $service.health_url }
}
$runtimeDir = Join-Path $runDir 'bin'
$portableBinary = Join-Path $projectDir 'rust-rcs-lab.exe'
$launcherTarget = Join-Path $projectDir 'target\launcher'
$launcherBinary = Join-Path $launcherTarget 'debug\rust-rcs-lab.exe'
$buildOutput = $launcherBinary
if ($SkipBuild) {
    if (Test-Path -LiteralPath $portableBinary) {
        $buildOutput = $portableBinary
    } else {
        $buildOutput = Get-Item -LiteralPath @($launcherBinary, (Join-Path $projectDir 'target\debug\rust-rcs-lab.exe')) -ErrorAction SilentlyContinue |
            Sort-Object LastWriteTimeUtc -Descending |
            Select-Object -First 1 -ExpandProperty FullName
    }
}
if (-not $SkipBuild -or -not $buildOutput) {
    & (Join-Path $projectDir 'build.ps1') -Action build -TargetDirectory $launcherTarget
    if ($LASTEXITCODE -ne 0) { throw 'Rust build failed.' }
    $buildOutput = $launcherBinary
}

# Windows locks a running executable. Launch a copy and leave Cargo's output writable.
New-Item -ItemType Directory -Path $runtimeDir -Force | Out-Null
$hasher = [System.Security.Cryptography.SHA256]::Create()
$stream = [System.IO.File]::OpenRead($buildOutput)
try {
    $buildHash = [BitConverter]::ToString($hasher.ComputeHash($stream)).Replace('-', '')
} finally {
    $stream.Dispose()
    $hasher.Dispose()
}
$binary = Join-Path $runtimeDir "rust-rcs-lab-$buildHash.exe"
if (-not (Test-Path -LiteralPath $binary)) {
    Copy-Item -LiteralPath $buildOutput -Destination $binary
}
$started = @()
$env:RCS_DATA_DIR = [System.IO.Path]::GetFullPath($DataDirectory)
try {
    foreach ($service in $services) {
        $arguments=@('--role',$service.role)
        if ($service.vehicle_id) { $arguments+=@('--vehicle-id',$service.vehicle_id) }
        $process = Start-Process -FilePath $binary -ArgumentList $arguments -WorkingDirectory $projectDir -WindowStyle Hidden -PassThru -RedirectStandardOutput (Join-Path $runDir "$($service.name).log") -RedirectStandardError (Join-Path $runDir "$($service.name).error.log")
        $started += [pscustomobject]@{ role=$service.role; name=$service.name; vehicle_id=$service.vehicle_id; port=$service.listen_port; health_url=$service.health_url; web_url=$service.web_url; process_id=$process.Id; binary=$binary; data_dir=$env:RCS_DATA_DIR }
    }
    $tmpPidFile = Join-Path $runDir 'pids.tmp'
    ConvertTo-Json -InputObject @($started) | Set-Content -LiteralPath $tmpPidFile -Encoding UTF8
    if (Test-Path -LiteralPath $pidFile) { Remove-Item -LiteralPath $pidFile -Force }
    Move-Item -LiteralPath $tmpPidFile -Destination $pidFile -Force
    foreach ($entry in $started) {
        $ready = $false
        for ($attempt=0; $attempt -lt 20; $attempt++) {
            try {
                $health=Invoke-RestMethod -Uri "$($entry.health_url)/health" -TimeoutSec 1
                if ($health.role -eq $entry.role -and (-not $entry.vehicle_id -or $health.vehicle_id -eq $entry.vehicle_id)) { $ready=$true; break }
            } catch {}
            Start-Sleep -Milliseconds 200
        }
        if (-not $ready) { throw "Service $($entry.name) failed. See run/*.error.log." }
    }
    foreach ($entry in $started) { Write-Host "$($entry.name): $($entry.web_url)" }
} catch {
    foreach ($entry in $started) { Stop-Process -Id $entry.process_id -ErrorAction SilentlyContinue }
    throw
}
