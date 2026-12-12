#Requires -RunAsAdministrator
# One-time setup for turzx-dashboard. Safe to re-run. From an elevated PowerShell, after `cargo build --release`:
#   powershell -ExecutionPolicy Bypass -File .\setup-turzx-dashboard.ps1
# It installs the PawnIO driver (CPU temperature), copies the exe to bin\, and registers a scheduled task
# that starts it elevated at logon. Later updates go through update-turzx-dashboard.ps1, without admin.

$ErrorActionPreference = 'Stop'
$Repo     = $PSScriptRoot
$TaskName = 'TURZX Dashboard'
$Built    = Join-Path $Repo 'target\release\turzx-dashboard.exe'
$Exe      = Join-Path $Repo 'bin\turzx-dashboard.exe'
$Log      = Join-Path $Repo 'bin\turzx-dashboard.log'

Write-Host "`n[1/5] Stopping the screen's bundled software, if any..." -ForegroundColor Cyan
# The TURZX app autostarts as the TempMonitor_8 task and holds the screen. Disabled, not deleted.
if (Get-ScheduledTask -TaskName 'TempMonitor_8' -ErrorAction SilentlyContinue) {
    Disable-ScheduledTask -TaskName 'TempMonitor_8' | Out-Null
    Write-Host '      disabled TempMonitor_8 (re-enable it any time to go back).'
} else { Write-Host '      none found.' }
Get-Process TURZX -ErrorAction SilentlyContinue | Stop-Process -Force

Write-Host "`n[2/5] Checking the PawnIO driver (for CPU temperature)..." -ForegroundColor Cyan
if (Get-Service PawnIO -ErrorAction SilentlyContinue) {
    Write-Host '      already installed.'
} else {
    winget install --id namazso.PawnIO -e --silent --accept-package-agreements --accept-source-agreements
}

Write-Host "`n[3/5] Installing the exe..." -ForegroundColor Cyan
Stop-ScheduledTask -TaskName $TaskName -ErrorAction SilentlyContinue
Get-Process turzx-dashboard -ErrorAction SilentlyContinue | Stop-Process -Force
Start-Sleep -Seconds 2
if (Test-Path $Built) {
    New-Item -ItemType Directory -Force (Split-Path $Exe) | Out-Null
    Copy-Item $Built $Exe -Force
    Write-Host "      copied to $Exe"
} elseif (-not (Test-Path $Exe)) {
    throw "No exe found. Run 'cargo build --release' first (or put turzx-dashboard.exe in bin\)."
}

Write-Host "`n[4/5] Checking the screen's display port..." -ForegroundColor Cyan
$display = Get-PnpDevice -PresentOnly -ErrorAction SilentlyContinue | Where-Object InstanceId -like 'USB\VID_0525&PID_A4A7*' | Select-Object -First 1
if (-not $display) {
    Write-Host '      screen not found right now; the dashboard will keep looking for it.'
} else {
    $port = (Get-CimInstance Win32_SerialPort | Where-Object PNPDeviceID -eq $display.InstanceId).DeviceID
    $ok = $false
    if ($port) {
        try { $sp = New-Object System.IO.Ports.SerialPort $port, 115200; $sp.Open(); $sp.Close(); $ok = $true } catch { }
    }
    if ($ok) { Write-Host "      $port opens fine." }
    else {
        Write-Host '      port is stuck: restarting the screen.'
        pnputil /restart-device "$($display.InstanceId)" | Write-Output
        Start-Sleep -Seconds 8
    }
}

Write-Host "`n[5/5] Registering and starting the '$TaskName' task (at logon, elevated, no window)..." -ForegroundColor Cyan
$action = New-ScheduledTaskAction -Execute $Exe -WorkingDirectory (Split-Path $Exe)
$logon = New-ScheduledTaskTrigger -AtLogOn -User "$env:USERDOMAIN\$env:USERNAME"
$logon.Delay = 'PT20S'
# Backstop: every 5 minutes, start it if it isn't running (a no-op otherwise, see IgnoreNew).
$every5 = New-ScheduledTaskTrigger -Once -At (Get-Date).AddMinutes(5) -RepetitionInterval (New-TimeSpan -Minutes 5)
$principal = New-ScheduledTaskPrincipal -UserId "$env:USERDOMAIN\$env:USERNAME" -LogonType Interactive -RunLevel Highest
$settings  = New-ScheduledTaskSettingsSet -AllowStartIfOnBatteries -DontStopIfGoingOnBatteries `
               -ExecutionTimeLimit ([TimeSpan]::Zero) -RestartCount 5 -RestartInterval (New-TimeSpan -Minutes 1) `
               -MultipleInstances IgnoreNew
Register-ScheduledTask -TaskName $TaskName -Action $action -Trigger @($logon, $every5) -Principal $principal -Settings $settings -Force | Out-Null
Start-ScheduledTask -TaskName $TaskName
Start-Sleep -Seconds 12
Write-Host "`nLast log lines ($Log):" -ForegroundColor Cyan
Get-Content $Log -Tail 12 -ErrorAction SilentlyContinue
Write-Host "`nDone. Settings: bin\turzx-dashboard.ini. If the screen stays blank, a reboot usually un-sticks it." -ForegroundColor Green
