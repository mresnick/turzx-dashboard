# Make the dashboard one more device in OpenRGB, so lighting effects flow across the screen.
#
#  1. Adds an E1.31 device "TURZX Dashboard" to the OpenRGB service's config: 256 LEDs (the
#     dashboard's 32 x 8 grid) sent to 127.0.0.2 (UDP 5568), universes 4 and 5.
#  2. Places it in a Visual Map virtual controller (default "Case"), at -X/-Y with -Scale, as
#     a 32 x 8 grid. Adjust it afterwards in OpenRGB's Visual Map tab if it is off.
#  3. Restarts the OpenRGB service and the "OpenRGB Effects" task so both pick it up.
#
# Needs admin (the service's config is under Program Files). Backups are made of both files.
# Then set `effect = 127.0.0.2` in bin\turzx-dashboard.ini and restart the dashboard.
#
#   powershell -ExecutionPolicy Bypass -File tools\openrgb-add-dashboard.ps1
#
# -ServiceConfig / -VisualMap point it at other files (for a dry run on copies); -NoRestart
# skips step 3.
param(
    [string]$ServiceConfig = 'C:\Program Files\OpenRGB\service_config\OpenRGB.json',
    [string]$VisualMap = "$env:APPDATA\OpenRGB\plugins\settings\virtual-controllers\Case",
    [double]$X = 94,
    [double]$Y = 0,
    [double]$Scale = 0.9,
    [string]$Address = '127.0.0.2',
    [int]$Universe = 4,
    [switch]$NoRestart
)

$ErrorActionPreference = 'Stop'
$Name = 'TURZX Dashboard'
$Cols = 32; $Rows = 8; $Leds = $Cols * $Rows
# 510 channels per universe, so no LED is split between two universes
$UniverseSize = 510
$Universes = [math]::Ceiling($Leds * 3 / $UniverseSize)
$UniverseList = ($Universe..($Universe + $Universes - 1)) -join ', '
$Location = "E1.31: Unicast $Address, Universe$(if ($Universes -gt 1) { 's' }) $UniverseList"

function Save-WithBackup($path, $text) {
    $bak = "$path.bak-before-turzx"
    if (-not (Test-Path $bak)) { Copy-Item $path $bak }
    [IO.File]::WriteAllText($path, $text, (New-Object Text.UTF8Encoding $false))
}

# --- 1. the E1.31 device ----------------------------------------------------------------------
$svc = [IO.File]::ReadAllText($ServiceConfig)
if ($svc.Contains("""name"": ""$Name""")) {
    Write-Host "OpenRGB already has an E1.31 device called $Name"
} else {
    $m = [regex]::Match($svc, '"E131Devices"\s*:\s*\{\s*"devices"\s*:\s*\[')
    if (-not $m.Success) { throw "no E131Devices list in ${ServiceConfig}: add the device in OpenRGB's E1.31 settings instead" }
    $dev = @"

            {
                "ip": "$Address",
                "keepalive_time": 1000,
                "name": "$Name",
                "num_leds": $Leds,
                "start_channel": 1,
                "start_universe": $Universe,
                "universe_size": $UniverseSize
            },
"@
    # an empty list needs no comma after the new entry
    $rest = $svc.Substring($m.Index + $m.Length)
    if ($rest.TrimStart().StartsWith(']')) { $dev = $dev.TrimEnd(',') + "`n        " }
    $svc = $svc.Insert($m.Index + $m.Length, $dev)
    Save-WithBackup $ServiceConfig $svc
    Write-Host "Added E1.31 device $Name ($Leds LEDs, $Location)"
}

# --- 2. its place in the Visual Map -----------------------------------------------------------
if (Test-Path $VisualMap) {
    $vm = [IO.File]::ReadAllText($VisualMap)
    if ($vm.Contains("""name"": ""$Name""")) {
        Write-Host "The Visual Map already has $Name"
    } else {
        $m = [regex]::Match($vm, '"ctrl_zones"\s*:\s*\[')
        if (-not $m.Success) { throw "no ctrl_zones list in $VisualMap" }
        $pos = for ($i = 0; $i -lt $Leds; $i++) { "{ ""led_num"": $i, ""x"": $($i % $Cols), ""y"": $([math]::Floor($i / $Cols)) }" }
        $inv = [Globalization.CultureInfo]::InvariantCulture
        $zone = @"

        {
            "controller": {
                "name": "$Name",
                "vendor": "",
                "description": "E1.31 Streaming ACN Device",
                "version": "",
                "serial": "",
                "location": "$Location"
            },
            "custom_zone_name": "",
            "zone_idx": 0,
            "settings": {
                "shape": 2,
                "x": $($X.ToString($inv)),
                "y": $($Y.ToString($inv)),
                "scale": $($Scale.ToString($inv)),
                "led_spacing": 1,
                "reverse": false,
                "custom_shape": {
                    "w": $Cols,
                    "h": $Rows,
                    "led_positions": [
                        $($pos -join ",`n                        ")
                    ]
                }
            }
        },
"@
        $rest = $vm.Substring($m.Index + $m.Length)
        if ($rest.TrimStart().StartsWith(']')) { $zone = $zone.TrimEnd(',') + "`n    " }
        $vm = $vm.Insert($m.Index + $m.Length, $zone)
        Save-WithBackup $VisualMap $vm
        Write-Host "Placed $Name in the Visual Map at x=$X y=$Y scale=$Scale"
    }
} else {
    Write-Host "No Visual Map at ${VisualMap}: place $Name by hand in OpenRGB's Visual Map tab"
}

# --- 3. restart OpenRGB -----------------------------------------------------------------------
if ($NoRestart) { return }
Write-Host 'Restarting the OpenRGB service and the effects client...'
Stop-ScheduledTask -TaskName 'OpenRGB Effects' -ErrorAction SilentlyContinue
Get-Process OpenRGB -ErrorAction SilentlyContinue | Where-Object { $_.SessionId -ne 0 } | Stop-Process -Force
Restart-Service OpenRGB
# wait for the SDK server, which only answers once detection is done
for ($i = 0; $i -lt 60; $i++) {
    try { (New-Object Net.Sockets.TcpClient('127.0.0.1', 6742)).Close(); break } catch { Start-Sleep 1 }
}
Start-Sleep 15
Start-ScheduledTask -TaskName 'OpenRGB Effects'
Write-Host 'Done. Effects should now reach the dashboard (with effect = 127.0.0.2 in its ini).'
