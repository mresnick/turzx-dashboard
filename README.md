# turzx-dashboard

A tiny system dashboard for the TURZX / Turing 8.8" USB screen inside a PC case.
CPU, GPU, memory, storage, network and clock, on one 1920×480 screen.

![preview](docs/preview.png)

Or with `theme = lcars`:

![LCARS preview](docs/preview-lcars.png)

Or `theme = picard`, the greyer Star Trek: Picard look (palette after [TheLCARS.com's Picard theme](https://www.thelcars.com/themes/picard.html)):

![Picard preview](docs/preview-picard.png)

> **Only for the 8.8" 1920×480 model** (Turing / TURZX "revision C"; it reports itself as `chs_88inch`).
> The layout is drawn for exactly that resolution, so other sizes and models (3.5", 5", 2.1", WeAct, …) won't work.
> For those, use [turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python).

One small Windows exe, about 8 MB of RAM and around 3% of one CPU core with smooth graphs (under 1% with `graph_fps = 1`).

## What it does

- Reads sensors once a second and redraws only what changed; the graphs scroll smoothly in between.
- Turns the screen off when the PC sleeps and reconnects when it wakes. If the screen's USB link gets stuck, it restarts that device itself.
- Shows a dim clock while the monitors are asleep, or keeps showing the dashboard.
- Reads sensors straight from Windows: no LibreHardwareMonitor, no NVIDIA library.
  CPU temperature comes from the [PawnIO](https://pawnio.eu) driver (AMD Zen only).

## Install

Needs Windows 10/11, the screen, and [Rust](https://rustup.rs) (`stable-x86_64-pc-windows-gnu` works without Visual Studio).

```powershell
cargo build --release
# once, as admin: installs PawnIO, registers a logon task that runs the exe elevated
powershell -ExecutionPolicy Bypass -File setup-turzx-dashboard.ps1
```

After code changes, rebuild and restart it with `update-turzx-dashboard.ps1`. It doesn't need admin.

## Configure

Edit `bin\turzx-dashboard.ini`, which is created on first run, then run `update-turzx-dashboard.ps1 -NoBuild`.
Each setting is commented in the file:

| Setting | Default | |
|---|---|---|
| `theme` | default | `default` (cards), `lcars` (classic Star Trek frame) or `picard` (Star Trek: Picard) |
| `graph_fps` | 10 | Graph frames per second; 1 = jump once a second (lightest) |
| `brightness`, `idle_brightness` | 35, 15 | Backlight %, for the dashboard and for the clock shown while monitors sleep (0 = off) |
| `startup_mode` | logo | What the screen shows when it powers on, until the dashboard draws: the maker's `logo`, or the `images` in the `img` folder of its memory card, in turn (put one black 480 x 1920 picture there for a dark start). The logo still flashes briefly first, while the screen itself boots. Stored in the screen, for its next power-on |
| `startup_brightness` | 18 | Backlight % stored in the screen for power-on. An 8.8" with ROM 1.90 still showed its logo with this at 0 |
| `monitors_off` | clock | While the monitors sleep: `clock` (the dim clock) or `dashboard` (keep showing it). The screen always turns off while the PC itself sleeps |
| `flip` | false | Screen mounted upside down |
| `net`, `ping`, `disk` | auto, 8.8.8.8, C:\ | Network adapter (auto = the one in use), host to ping, drive to show |
| `cpu_name`, `gpu_name` | auto | Card titles (auto = detected) |
| `clock_24h`, `temperature`, `net_bits` | false, C, false | 24-hour clock, °C or °F, Mb/s instead of MB/s |
| `cpu_color` … `network_color` | | Accent colours, as hex (default theme) |
| `openrgb` | off | Match the accents to the PC's RGB lighting: the address of [OpenRGB](https://openrgb.org)'s SDK server, usually `127.0.0.1:6742` (turn the server on in OpenRGB). Lighting that is off, white or a rainbow of every colour falls back to the colours above |
| `effect`, `effect_universe` | off, 4 | Take part in OpenRGB's lighting effects as one more RGB device, so they flow across the screen: the address to receive them on, such as `127.0.0.2`. OpenRGB needs it as a device: see [OpenRGB](#openrgb). Default theme only |
| `port` | auto | Serial port, if detection picks the wrong one |

The log is at `bin\turzx-dashboard.log`.

## OpenRGB

**Effects on the screen.** With `effect = 127.0.0.2` in the ini, the dashboard listens for lighting data like an RGB device (E1.31, UDP port 5568) and spreads it over the screen as a 32 x 8 grid. OpenRGB needs two things: the device, and its place in the Visual Map plugin's picture. Either do them in OpenRGB's windows, or edit its files with OpenRGB closed.

1. **The device.** In OpenRGB: Settings → E1.31 Devices → add one. Or in the config file (`%APPDATA%\OpenRGB\OpenRGB.json`, or `service_config\OpenRGB.json` in OpenRGB's folder when it runs as a service, which needs admin), add to `E131Devices.devices`:

   ```json
   { "name": "TURZX Dashboard", "ip": "127.0.0.2", "num_leds": 256, "start_universe": 4,
     "start_channel": 1, "universe_size": 510, "keepalive_time": 1000 }
   ```

   510 channels a universe keeps every LED within one universe; 256 LEDs then span universes 4 and 5, which is what `effect_universe = 4` expects. Use another address than an E1.31 receiver already on 127.0.0.1. Restart OpenRGB (and its service, if it has one) so it finds the device.

2. **Its place in the Visual Map.** In OpenRGB: Visual Map tab → add "TURZX Dashboard" to your map, give it a custom 32 x 8 shape (LED 0 top left, row by row) and move it to where the screen sits among your other devices. Or in the map's file (`%APPDATA%\OpenRGB\plugins\settings\virtual-controllers\<map name>`), add to `ctrl_zones`:

   ```json
   { "controller": { "name": "TURZX Dashboard", "vendor": "", "description": "E1.31 Streaming ACN Device",
                     "version": "", "serial": "", "location": "E1.31: Unicast 127.0.0.2, Universes 4, 5" },
     "custom_zone_name": "", "zone_idx": 0,
     "settings": { "shape": 2, "x": 94, "y": 0, "scale": 0.9, "led_spacing": 1, "reverse": false,
                   "custom_shape": { "w": 32, "h": 8, "led_positions": [
                       { "led_num": 0, "x": 0, "y": 0 }, { "led_num": 1, "x": 1, "y": 0 }, "... up to",
                       { "led_num": 255, "x": 31, "y": 7 } ] } } }
   ```

   `led_positions` lists all 256 LEDs: LED n at x = n mod 32, y = n div 32. `x`, `y` and `scale` place the grid on the map; copy them from a device next to the screen and adjust. The controller fields must match what OpenRGB reports for the device (the `--rgb` option prints its name). Restart the client running the Visual Map.

   Keep backups out of the `virtual-controllers` folder: the Visual Map loads every file there as a device, and a second copy of a map crashes OpenRGB's Shaders effect.

Check it: the log says "lighting effect: following it" once frames arrive, and `--rgb` lists TURZX Dashboard with 256 LEDs.

**Lighting themes** for the whole setup, dashboard included, are in the separate [openrgb-themes](https://github.com/mresnick/openrgb-themes) repository.

## Code

| File | Job |
|---|---|
| `src/main.rs` | Main loop, config, sleep/wake and display on/off, recovery |
| `src/sensors.rs` | Windows performance counters, PawnIO, D3DKMT, memory, disk, network, ping |
| `src/layout.rs` | Colours, card layout, the widgets: change this to rearrange the screen |
| `src/lcars.rs`, `src/picard.rs` | The two LCARS themes' frames and layouts |
| `src/gfx.rs` | Drawing, fonts, PNG output |
| `src/lcd.rs` | Serial port, the screen's protocol, finding the port, USB restart |
| `src/openrgb.rs` | OpenRGB SDK client: lighting colours to accent colours |
| `src/e131.rs` | Receives a lighting effect over E1.31 and spreads it over the screen |

Preview without the screen: `turzx-dashboard.exe --sim out.png` (dashboard) or `--sim-clock out.png` (idle clock). `--rgb` prints what OpenRGB reports and the palette made from it; `cargo run --example fake_openrgb` serves test colours. `--sim out.png --effect-demo` previews a made-up effect (`--frames 60` for an animation); `cargo run --example fake_e131` streams one to the live dashboard.
Print sensor readings: `--sensors`.
Screenshot of what is on the screen right now: create an empty `bin\screenshot.request`; within a second the dashboard saves `bin\screenshot.png`. Put a number N in the file instead to save the next N frames as drawn, graph scrolling included, to `bin\capture\frame-0000.png`... (10 a second), for making a video.
If the main loop ever stalls for 60 s, a watchdog logs where, saves a snapshot to `bin\hang-*.dmp` and restarts; `tools/readdump.py` lists what it was doing.

## Credits

The screen protocol was worked out from [turing-smart-screen-python](https://github.com/mathoudebine/turing-smart-screen-python) by Matthieu Houdebine (GPL-3.0, like this project).
`assets/AMDFamily17.bin` is a signed PawnIO module, as shipped by [LibreHardwareMonitor](https://github.com/LibreHardwareMonitor/LibreHardwareMonitor).
Roboto font under the Apache 2.0 license (`assets/LICENSE.txt`).
