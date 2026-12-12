# Rebuild the Rust dashboard and swap it in. No admin / UAC needed: the scheduled task belongs
# to this user, so it can be stopped and started without elevation, and it still runs elevated.
# (Only setup-turzx-dashboard.ps1, which (re)registers the task, needs admin.)
#   powershell -ExecutionPolicy Bypass -File .\update-turzx-dashboard.ps1
param([switch]$NoBuild)

$ErrorActionPreference = 'Stop'
$Repo     = $PSScriptRoot
$TaskName = 'TURZX Dashboard'
$Built    = Join-Path $Repo 'target\release\turzx-dashboard.exe'
$Exe      = Join-Path $Repo 'bin\turzx-dashboard.exe'
$Log      = Join-Path $Repo 'bin\turzx-dashboard.log'

if (-not $NoBuild) {
    $env:Path += ";$env:USERPROFILE\.cargo\bin"
    Push-Location $Repo
    try { cargo build --release; if ($LASTEXITCODE) { throw 'build failed' } } finally { Pop-Location }
}

Stop-ScheduledTask -TaskName $TaskName
for ($i = 0; $i -lt 20 -and (Get-Process turzx-dashboard -ErrorAction SilentlyContinue); $i++) { Start-Sleep -Milliseconds 250 }
New-Item -ItemType Directory -Force (Split-Path $Exe) | Out-Null
Copy-Item $Built $Exe -Force
Start-ScheduledTask -TaskName $TaskName
Start-Sleep -Seconds 4
Get-Content $Log -Tail 3
