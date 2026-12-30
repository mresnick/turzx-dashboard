//! turzx-dashboard: a tiny always-on system dashboard for the TURZX/Turing 8.8" USB screen.
//!
//! Usage:
//!   turzx-dashboard.exe              run (normally started at logon by the scheduled task)
//!   turzx-dashboard.exe --sim a.png  render one frame to a PNG instead of the screen
//!   turzx-dashboard.exe --sensors    print sensor readings for a few seconds
//!
//! Config: turzx-dashboard.ini next to the exe (created with defaults on first run).
//! Log:    turzx-dashboard.log next to the exe.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod gfx;
mod layout;
mod lcars;
mod picard;
mod lcd;
mod e131;
mod openrgb;
mod sensors;

use std::collections::VecDeque;
use std::io::Write;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, AtomicU64, AtomicU8, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use gfx::{Canvas, Fonts};
use layout::{Id, Kind, Labels, Value, Widget, GRAPH_POINTS};

// ---------------------------------------------------------------------------------------------
// Paths, logging

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_else(|| ".".into())
}

fn log(msg: impl AsRef<str>) {
    let path = exe_dir().join("turzx-dashboard.log");
    let t = sensors::now();
    let stamp = format!("{} {}", t.date, t.clock);
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(&path) {
        let _ = writeln!(f, "[{stamp}:{:02}] {}", t.second, msg.as_ref());
    }
}

fn trim_log() {
    let path = exe_dir().join("turzx-dashboard.log");
    if let Ok(meta) = std::fs::metadata(&path) {
        if meta.len() > 256 * 1024 {
            if let Ok(s) = std::fs::read_to_string(&path) {
                let keep = &s[s.len() - 32 * 1024..];
                let keep = keep.find('\n').map(|i| &keep[i + 1..]).unwrap_or(keep);
                let _ = std::fs::write(&path, keep);
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Config

struct Config {
    port: String,
    brightness: u8,
    idle_brightness: u8,
    startup_brightness: u8,
    /// Power on showing the images on the screen's memory card instead of its logo.
    startup_images: bool,
    /// Show the clock while the monitors are asleep (else the dashboard stays up).
    idle_clock: bool,
    flip: bool,
    net: String,
    ping: String,
    disk: String,
    cpu_name: String,
    gpu_name: String,
    theme: layout::Theme,
    clock_24h: bool,
    graph_fps: u32,
    fahrenheit: bool,
    bits: bool,
    accent: [gfx::Rgb; 4],
    /// OpenRGB SDK server to take accent colours from, or empty for none.
    openrgb: String,
    /// Address to receive a lighting effect on as an E1.31 device, or empty for none.
    effect: String,
    effect_universe: u16,
}

fn yes(v: &str) -> bool {
    matches!(v.to_ascii_lowercase().as_str(), "true" | "yes" | "1" | "on")
}

/// "#5ac8fa" or "5ac8fa" -> (90, 200, 250)
fn hex_color(v: &str) -> Option<gfx::Rgb> {
    let h = v.trim().trim_start_matches('#');
    if h.len() != 6 {
        return None;
    }
    let n = u32::from_str_radix(h, 16).ok()?;
    Some(((n >> 16) as u8, (n >> 8) as u8, n as u8))
}

const DEFAULT_CONFIG: &str = r#"# turzx-dashboard settings. Restart the dashboard after editing.

# Display data port: auto, or a fixed port like COM6
port = auto
# Backlight brightness, 0-100
brightness = 35
# While the monitors are asleep: clock (a dim clock), or dashboard (keep showing it).
# The screen always turns off while the PC itself sleeps.
monitors_off = clock
# Brightness of that clock (0 = screen off instead)
idle_brightness = 15
# What the screen itself shows when it powers on, until the dashboard starts drawing: logo (the
# maker's), or images (those in the img folder of its memory card, in turn: put one black
# 480 x 1920 picture there for a dark start; the logo still flashes first). Stored in the screen.
startup_mode = logo
# Backlight brightness to store for power-on (some screens ignore it)
startup_brightness = 18
# Screen mounted upside down?
flip = false

# Network interface to show: auto (the one carrying internet traffic), or its name as in
# Windows network settings, e.g. Ethernet or Wi-Fi
net = auto
# IPv4 address to ping
ping = 8.8.8.8
# Drive for the storage panel
disk = C:\

# Look: default (cards), lcars (classic Star Trek frame) or picard (Star Trek: Picard)
theme = default

# Names shown in the card headers: auto (detected), or any text
cpu_name = auto
gpu_name = auto

# Graph frames per second: they scroll smoothly between the once-a-second readings.
# 1 = jump once a second (lightest); 10 costs about 1-2% of one CPU core more.
graph_fps = 10

# 24-hour clock?
clock_24h = false
# Temperature unit: C or F
temperature = C
# Network speed in bits (Mb/s) instead of bytes (MB/s)?
net_bits = false

# Accent colours, as hex
cpu_color = #5ac8fa
gpu_color = #7ee787
memory_color = #c3a6ff
network_color = #ffb86b

# Match the accent colours to the PC's RGB lighting, read from OpenRGB's SDK server: off, or
# its address, usually 127.0.0.1:6742 (turn the server on in OpenRGB). When the lighting is
# off, white or a rainbow of every colour, the colours above are used. Only the default theme
# has accent colours.
openrgb = off

# Take part in OpenRGB's lighting effects as one more RGB device, so they flow across the
# screen: off, or the address to receive them on, such as 127.0.0.2 (UDP port 5568). In
# OpenRGB, add an E1.31 device with 256 LEDs (a 32 x 8 grid, row by row from the top left)
# sent to that address from this first universe, and place it in the Visual Map.
effect = off
effect_universe = 4
"#;

impl Config {
    fn load() -> Config {
        let path = exe_dir().join("turzx-dashboard.ini");
        let text = std::fs::read_to_string(&path).unwrap_or_else(|_| {
            let _ = std::fs::write(&path, DEFAULT_CONFIG);
            DEFAULT_CONFIG.to_string()
        });
        let get = |key: &str, default: &str| -> String {
            text.lines()
                .filter(|l| !l.trim_start().starts_with('#'))
                .filter_map(|l| l.split_once('='))
                .find(|(k, _)| k.trim().eq_ignore_ascii_case(key))
                .map(|(_, v)| v.trim().to_string())
                .unwrap_or_else(|| default.to_string())
        };
        Config {
            port: get("port", "auto"),
            brightness: get("brightness", "35").parse().unwrap_or(35),
            idle_brightness: get("idle_brightness", "15").parse().unwrap_or(15),
            startup_brightness: get("startup_brightness", "18").parse().unwrap_or(18),
            startup_images: get("startup_mode", "logo").eq_ignore_ascii_case("images"),
            idle_clock: !get("monitors_off", "clock").eq_ignore_ascii_case("dashboard"),
            flip: yes(&get("flip", "false")),
            net: get("net", "auto"),
            ping: get("ping", "8.8.8.8"),
            disk: get("disk", r"C:\"),
            cpu_name: get("cpu_name", "auto"),
            gpu_name: get("gpu_name", "auto"),
            theme: match get("theme", "default").trim().to_ascii_lowercase().as_str() {
                "lcars" => layout::Theme::Lcars,
                "picard" => layout::Theme::Picard,                _ => layout::Theme::Default,
            },
            clock_24h: yes(&get("clock_24h", "false")),
            graph_fps: get("graph_fps", "10").parse::<u32>().unwrap_or(10).clamp(1, 30),
            fahrenheit: get("temperature", "C").trim().eq_ignore_ascii_case("F"),
            bits: yes(&get("net_bits", "false")),
            accent: {
                let d = layout::ACCENTS;
                let c = |k: &str, i: usize| hex_color(&get(k, "")).unwrap_or(d[i]);
                [c("cpu_color", 0), c("gpu_color", 1), c("memory_color", 2), c("network_color", 3)]
            },
            openrgb: match get("openrgb", "off").trim() {
                v if v.is_empty() || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no") => String::new(),
                v => v.to_string(),
            },
            effect: match get("effect", "off").trim() {
                v if v.is_empty() || v.eq_ignore_ascii_case("off") || v.eq_ignore_ascii_case("false") || v.eq_ignore_ascii_case("no") => String::new(),
                v => v.to_string(),
            },
            effect_universe: get("effect_universe", "4").parse().unwrap_or(4),
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Sensor sampling -> widget values

struct Sensors {
    cpu: Option<sensors::Cpu>,
    temp: Option<sensors::CpuTemp>,
    temp_retry: Instant,
    gpu: Option<sensors::Gpu>,
    gpu_last: Option<sensors::GpuReading>,
    net: sensors::Net,
    ping: Option<Arc<AtomicU32>>,
    disk_root: String,
    fahrenheit: bool,
    bits: bool,
    cpu_hist: VecDeque<f32>,
    gpu_hist: VecDeque<f32>,
    tick: u64,
    // slower-changing readings, refreshed on their own cadence
    cpu_temp: Option<f32>,
    cpu_ghz: Option<f32>,
    mem: Option<sensors::Memory>,
    disk: Option<sensors::Disk>,
}

impl Sensors {
    fn new(cfg: &Config) -> Sensors {
        let cpu = sensors::Cpu::new();
        if cpu.is_none() {
            log("CPU counters unavailable");
        }
        let temp = match sensors::CpuTemp::new() {
            Ok(t) => Some(t),
            Err(e) => {
                log(format!("CPU temperature unavailable: {e}"));
                None
            }
        };
        let gpu = match sensors::Gpu::new() {
            Ok(g) => Some(g),
            Err(e) => {
                log(format!("GPU unavailable: {e}"));
                None
            }
        };
        Sensors {
            cpu,
            temp,
            temp_retry: Instant::now() + Duration::from_secs(300),
            gpu,
            gpu_last: None,
            net: sensors::Net::new(&cfg.net),
            ping: sensors::start_ping(&cfg.ping, Duration::from_secs(5)),
            disk_root: cfg.disk.clone(),
            fahrenheit: cfg.fahrenheit,
            bits: cfg.bits,
            cpu_hist: VecDeque::from(vec![f32::NAN; GRAPH_POINTS]),
            gpu_hist: VecDeque::from(vec![f32::NAN; GRAPH_POINTS]),
            tick: 0,
            cpu_temp: None,
            cpu_ghz: None,
            mem: None,
            disk: None,
        }
    }

    /// Sample everything due this tick and return a value for every widget (in widget order).
    fn sample(&mut self, widgets: &[Widget]) -> Vec<Value> {
        let t = self.tick;
        self.tick += 1;

        let (cpu_util, ghz) = self.cpu.as_mut().map(|c| c.sample()).unwrap_or((None, None));
        if t % 2 == 0 || self.cpu_ghz.is_none() {
            self.cpu_ghz = ghz;
        }
        if self.temp.is_none() && Instant::now() >= self.temp_retry {
            self.temp = sensors::CpuTemp::new().ok();
            self.temp_retry = Instant::now() + Duration::from_secs(300);
        }
        if t % 2 == 0 || self.cpu_temp.is_none() {
            self.cpu_temp = self.temp.as_ref().and_then(|s| s.read());
        }
        self.gpu_last = self.gpu.as_ref().map(|g| g.sample());
        let gpu = self.gpu_last.as_ref();
        if t % 2 == 0 || self.mem.is_none() {
            self.mem = sensors::memory();
        }
        if t % 30 == 0 || self.disk.is_none() {
            self.disk = sensors::disk(&self.disk_root);
        }
        let net = self.net.sample();
        let now = sensors::now();

        push(&mut self.cpu_hist, cpu_util);
        push(&mut self.gpu_hist, gpu.and_then(|g| g.util));

        let pct = |v: Option<f32>| v.map(|v| format!("{v:.0}%")).unwrap_or_else(dash);
        let f = self.fahrenheit;
        let temp = |v: Option<f32>| {
            v.map(|c| if f { format!("{:.0}°F", c * 1.8 + 32.0) } else { format!("{c:.0}°C") }).unwrap_or_else(dash)
        };
        let bits = self.bits;
        widgets
            .iter()
            .map(|w| match w.id {
                Id::CpuLoad => Value::Text(pct(cpu_util)),
                Id::CpuTemp => Value::Text(temp(self.cpu_temp)),
                Id::CpuClock => Value::Text(self.cpu_ghz.map(|g| format!("{g:.2} GHz")).unwrap_or_else(dash)),
                Id::CpuGraph => Value::Graph(self.cpu_hist.iter().copied().collect()),
                Id::GpuLoad => Value::Text(pct(gpu.and_then(|g| g.util))),
                Id::GpuTemp => Value::Text(temp(gpu.and_then(|g| g.temp))),
                Id::GpuVram => Value::Text(pct(gpu.and_then(|g| g.vram_pct))),
                Id::GpuGraph => Value::Graph(self.gpu_hist.iter().copied().collect()),
                Id::MemPct => Value::Text(pct(self.mem.as_ref().map(|m| m.pct))),
                Id::MemUsed => Value::Text(self.mem.as_ref().map(|m| format!("{:.1} / {:.0} GB", m.used_gib, m.total_gib)).unwrap_or_else(dash)),
                Id::MemBar => Value::Bar(self.mem.as_ref().map(|m| m.pct).unwrap_or(0.0)),
                Id::DiskPct => Value::Text(pct(self.disk.as_ref().map(|d| d.pct))),
                Id::DiskFree => Value::Text(self.disk.as_ref().map(|d| format!("{:.0} GB", d.free_gb)).unwrap_or_else(dash)),
                Id::DiskBar => Value::Bar(self.disk.as_ref().map(|d| d.pct).unwrap_or(0.0)),
                Id::Clock => Value::Text(now.clock.clone()),
                Id::Date => Value::Text(now.date.clone()),
                Id::NetDown => Value::Text(net.map(|n| rate(n.0, bits)).unwrap_or_else(dash)),
                Id::NetUp => Value::Text(net.map(|n| rate(n.1, bits)).unwrap_or_else(dash)),
                Id::Ping => Value::Text(match self.ping.as_ref().map(|p| p.load(Ordering::Relaxed)) {
                    Some(ms) if ms != u32::MAX => format!("{ms} ms"),
                    _ => dash(),
                }),
            })
            .collect()
    }
}

fn dash() -> String {
    "--".to_string()
}

fn push(h: &mut VecDeque<f32>, v: Option<f32>) {
    h.pop_front();
    h.push_back(v.unwrap_or(f32::NAN));
}

/// Bytes per second -> "4.2 MB/s", or in bits (decimal, like ISPs quote) "35.2 Mb/s".
fn rate(bytes_per_s: f64, bits: bool) -> String {
    let (v, k, u) = if bits { (bytes_per_s * 8.0, 1000.0, "b/s") } else { (bytes_per_s, 1024.0, "B/s") };
    if v < k {
        format!("{v:.0} {u}")
    } else if v < k * k {
        format!("{:.1} K{u}", v / k)
    } else if v < k * k * k {
        format!("{:.1} M{u}", v / k / k)
    } else {
        format!("{:.2} G{u}", v / k / k / k)
    }
}

// ---------------------------------------------------------------------------------------------
// Rendering helpers

fn render_rect(fonts: &mut Fonts, labels: &Labels, widgets: &[Widget], values: &[Value], rect: gfx::Rect) -> Canvas {
    let mut cv = Canvas::new(rect);
    layout::draw_background(&mut cv, fonts, labels);
    for (w, v) in widgets.iter().zip(values) {
        let r = w.rect;
        if r.x < rect.x + rect.w && rect.x < r.x + r.w && r.y < rect.y + rect.h && rect.y < r.y + r.h {
            layout::draw_widget(&mut cv, fonts, w, v);
        }
    }
    cv
}

// ---------------------------------------------------------------------------------------------
// Sleep / resume
//
// Windows calls `power_callback` on its own thread just before suspending and after resuming.
// Before suspend we ask the main loop to blank the backlight and wait (briefly) until it has;
// after resume the main loop reconnects from scratch, since the USB link rarely survives.
// It also reports the monitors turning off/on (GUID_CONSOLE_DISPLAY_STATE), and the screen
// follows them, the way RGB lighting software does.

struct PowerState {
    suspending: bool,
    blanked: bool,
    resumed: bool,
    /// Monitors are on (or dimmed), as last reported by Windows.
    display_on: bool,
    /// `display_on` changed and the main loop hasn't acted on it yet.
    display_changed: bool,
}

static POWER: std::sync::Mutex<PowerState> =
    std::sync::Mutex::new(PowerState { suspending: false, blanked: false, resumed: false, display_on: true, display_changed: false });
static POWER_CV: std::sync::Condvar = std::sync::Condvar::new();

const PBT_APMSUSPEND: u32 = 4;
const PBT_APMRESUMESUSPEND: u32 = 7;
const PBT_APMRESUMEAUTOMATIC: u32 = 0x12;
const PBT_POWERSETTINGCHANGE: u32 = 0x8013;
/// GUID_CONSOLE_DISPLAY_STATE: data is 0 = off, 1 = on, 2 = dimmed.
const GUID_CONSOLE_DISPLAY_STATE: windows_sys::core::GUID = windows_sys::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);

/// POWERBROADCAST_SETTING: which setting changed, followed by its data.
#[repr(C)]
struct PowerSetting {
    guid: windows_sys::core::GUID,
    len: u32,
    data: [u8; 4],
}

unsafe extern "system" fn power_callback(_ctx: *const std::ffi::c_void, kind: u32, setting: *const std::ffi::c_void) -> u32 {
    let Ok(mut st) = POWER.lock() else { return 0 };
    match kind {
        PBT_APMSUSPEND => {
            st.suspending = true;
            st.blanked = false;
            st.resumed = false;
            POWER_CV.notify_all();
            let _ = POWER_CV.wait_timeout_while(st, Duration::from_millis(1500), |s| !s.blanked);
        }
        PBT_APMRESUMESUSPEND | PBT_APMRESUMEAUTOMATIC => {
            st.resumed = true;
            POWER_CV.notify_all();
        }
        PBT_POWERSETTINGCHANGE if !setting.is_null() => {
            let ps = &*(setting as *const PowerSetting);
            let g = &ps.guid;
            let c = &GUID_CONSOLE_DISPLAY_STATE;
            if (g.data1, g.data2, g.data3, g.data4) == (c.data1, c.data2, c.data3, c.data4) && ps.len >= 4 {
                let on = u32::from_le_bytes(ps.data) != 0; // dimmed still counts as on
                if on != st.display_on {
                    st.display_on = on;
                    st.display_changed = true;
                    POWER_CV.notify_all();
                }
            }
        }
        _ => {}
    }
    0
}

fn register_power_notifications() {
    use windows_sys::Win32::System::Power::*;
    static PARAMS: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    PARAMS.get_or_init(|| {
        let params = Box::leak(Box::new(DEVICE_NOTIFY_SUBSCRIBE_PARAMETERS { Callback: Some(power_callback), Context: std::ptr::null_mut() }));
        let mut handle = std::ptr::null_mut();
        let r = unsafe { PowerRegisterSuspendResumeNotification(2 /* DEVICE_NOTIFY_CALLBACK */, params as *mut _ as _, &mut handle) };
        if r != 0 {
            log(format!("could not register for sleep notifications ({r})"));
        }
        // Monitors on/off. Windows reports the current state right away, then every change.
        let h = unsafe {
            windows_sys::Win32::System::Power::RegisterPowerSettingNotification(params as *mut _ as _, &GUID_CONSOLE_DISPLAY_STATE, 2 /* DEVICE_NOTIFY_CALLBACK */)
        };
        if h == 0 {
            log(format!("could not register for display on/off notifications: {}", std::io::Error::last_os_error()));
        }
        0
    });
}

enum Wake {
    Tick,
    Suspend,
    /// The monitors turned off (false) or back on (true).
    Display(bool),
}

/// Wait until the next frame (`frame_ms` steps, aligned to the wall-clock second), or until
/// Windows is about to suspend or the monitors turn off/on.
fn wait_tick(frame_ms: u64) -> Wake {
    let mut t = unsafe { std::mem::zeroed::<windows_sys::Win32::Foundation::SYSTEMTIME>() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let now = t.wMilliseconds as u64;
    let next = ((now / frame_ms + 1) * frame_ms).min(1000);
    // land just after a second boundary, so that frame takes the new second's readings
    let ms = (next - now).max(5) + if next == 1000 { 5 } else { 0 };
    let st = POWER.lock().unwrap_or_else(|e| e.into_inner());
    let (mut st, _) = POWER_CV.wait_timeout_while(st, Duration::from_millis(ms), |s| !s.suspending && !s.display_changed).unwrap_or_else(|e| e.into_inner());
    if st.suspending {
        Wake::Suspend
    } else if st.display_changed {
        st.display_changed = false;
        Wake::Display(st.display_on)
    } else {
        Wake::Tick
    }
}

fn displays_on() -> bool {
    POWER.lock().map(|s| s.display_on).unwrap_or(true)
}

/// Blank the screen, tell the power callback, then block until the PC has resumed.
fn handle_suspend(lcd: &mut lcd::Lcd) {
    let _ = lcd.set_brightness(0);
    let mut st = POWER.lock().unwrap_or_else(|e| e.into_inner());
    st.blanked = true;
    POWER_CV.notify_all();
    // If the resume notification never comes, fall back after an hour (any time jump also counts).
    let (mut st, _) = POWER_CV.wait_timeout_while(st, Duration::from_secs(3600), |s| !s.resumed).unwrap_or_else(|e| e.into_inner());
    st.suspending = false;
    st.blanked = false;
    st.resumed = false;
}

// ---------------------------------------------------------------------------------------------
// Watchdog: if the main loop stops making progress (a driver call that never returns, say),
// log what it was doing and start a fresh copy of the program.

/// Seconds since START when the main loop last made progress; 0 = not being watched
/// (connecting, or waiting for the PC to resume, both of which may legitimately take long).
static HEARTBEAT: AtomicU64 = AtomicU64::new(0);
/// What the main loop is doing right now, for the log.
static STAGE: AtomicU8 = AtomicU8::new(0);
static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
const STAGES: [&str; 6] = ["waiting", "sampling sensors", "drawing the dashboard", "drawing the clock", "setting brightness", "updating"];
const WATCHDOG_SECS: u64 = 60;

fn stage(n: u8) {
    STAGE.store(n, Ordering::Relaxed);
}

fn heartbeat() {
    let start = START.get_or_init(Instant::now);
    HEARTBEAT.store(start.elapsed().as_secs().max(1), Ordering::Relaxed);
}

fn unwatch() {
    HEARTBEAT.store(0, Ordering::Relaxed);
}

/// Save a minidump of this process (every thread's stack, loaded modules) next to the exe,
/// so the place it got stuck can be found later. Keeps the newest 3.
fn write_snapshot() -> std::io::Result<PathBuf> {
    use windows_sys::Win32::Storage::FileSystem::*;
    use windows_sys::Win32::System::Diagnostics::Debug::*;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, GetCurrentProcessId};
    let dir = exe_dir();
    let mut old: Vec<PathBuf> = std::fs::read_dir(&dir)?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.file_name().and_then(|n| n.to_str()).is_some_and(|n| n.starts_with("hang-") && n.ends_with(".dmp")))
        .collect();
    old.sort();
    while old.len() >= 3 {
        let _ = std::fs::remove_file(old.remove(0));
    }
    let mut t: windows_sys::Win32::Foundation::SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { windows_sys::Win32::System::SystemInformation::GetLocalTime(&mut t) };
    let path = dir.join(format!("hang-{:04}{:02}{:02}-{:02}{:02}{:02}.dmp", t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond));
    let wide: Vec<u16> = path.as_os_str().to_string_lossy().encode_utf16().chain([0]).collect();
    unsafe {
        let h = CreateFileW(wide.as_ptr(), windows_sys::Win32::Foundation::GENERIC_WRITE, 0, std::ptr::null(), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut());
        if h == windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE {
            return Err(std::io::Error::last_os_error());
        }
        let kind = MiniDumpNormal | MiniDumpWithThreadInfo | MiniDumpWithUnloadedModules | MiniDumpWithIndirectlyReferencedMemory;
        let ok = MiniDumpWriteDump(GetCurrentProcess(), GetCurrentProcessId(), h, kind, std::ptr::null(), std::ptr::null(), std::ptr::null());
        let err = std::io::Error::last_os_error();
        windows_sys::Win32::Foundation::CloseHandle(h);
        if ok == 0 {
            return Err(err);
        }
    }
    Ok(path)
}

fn start_watchdog() {
    START.get_or_init(Instant::now);
    std::thread::spawn(|| loop {
        std::thread::sleep(Duration::from_secs(5));
        let hb = HEARTBEAT.load(Ordering::Relaxed);
        let now = START.get().map(|s| s.elapsed().as_secs()).unwrap_or(0);
        if hb != 0 && now.saturating_sub(hb) > WATCHDOG_SECS {
            let what = STAGES.get(STAGE.load(Ordering::Relaxed) as usize).copied().unwrap_or("?");
            log(format!("stuck for over {WATCHDOG_SECS} s while {what}: restarting the program"));
            match write_snapshot() {
                Ok(path) => log(format!("snapshot of the stuck program saved to {}", path.display())),
                Err(e) => log(format!("could not save a snapshot: {e}")),
            }
            if let Ok(exe) = std::env::current_exe() {
                let _ = std::process::Command::new(exe).arg("--relaunched").spawn();
            }
            std::process::exit(3);
        }
    });
}

// ---------------------------------------------------------------------------------------------
// Main loop

const RESUMED: &str = "resumed from sleep";
const DISPLAYS_ON: &str = "displays on";

/// Drive a connected screen until an I/O error occurs.
///
/// Two modes: the dashboard, and (while the monitors are asleep, if `monitors_off = clock`) a
/// dim full-screen clock.
fn run(lcd: &mut lcd::Lcd, sens: &mut Sensors, fonts: &mut Fonts, labels: &mut Labels, widgets: &mut Vec<Widget>, cfg: &Config, light: &mut Lighting) -> std::io::Result<()> {
    heartbeat();
    stage(1);
    let rgb = light.palette.clone();
    let rgb = rgb.as_ref();
    recolor(labels, widgets, cfg, rgb);
    follow_effect(light);
    let mut last = sens.sample(widgets);
    // The clock text currently on screen in clock mode; None = showing the dashboard.
    let mut clock_shown: Option<String> = None;
    if displays_on() || !cfg.idle_clock {
        stage(2);
        lcd.full_frame(|r| render_rect(fonts, labels, widgets, &last, r))?;
        stage(4);
        lcd.set_brightness(cfg.brightness)?;
    } else {
        clock_shown = Some(show_clock(lcd, fonts, labels, cfg)?);
    }
    log(format!("drawing on {} ({})", lcd.port, lcd.id));
    if clock_shown.is_some() {
        log("displays off: showing clock");
    }
    let mut errors_in_a_row = 0;
    let mut prev = Instant::now();
    // Readings are taken once a second; in between, only the graphs are redrawn (scrolling).
    let frame_ms = 1000 / cfg.graph_fps.max(1) as u64;
    let mut last_second = sensors::now().second;
    let (mut timed_frames, mut frame_ms_total, mut frame_ms_max) = (0u32, 0f32, 0f32);
    loop {
        stage(0);
        heartbeat();
        let wake = wait_tick(if clock_shown.is_some() { 1000 } else { frame_ms });
        heartbeat();
        match wake {
            Wake::Suspend => {
                log("PC going to sleep: screen blanked");
                unwatch();
                handle_suspend(lcd);
                return Err(std::io::Error::other(RESUMED));
            }
            Wake::Display(on) if !cfg.idle_clock => {
                log(if on { "displays on" } else { "displays off: keeping the dashboard" });
            }
            Wake::Display(false) if clock_shown.is_none() => {
                log("displays off: showing clock");
                clock_shown = Some(show_clock(lcd, fonts, labels, cfg)?);
            }
            Wake::Display(true) if clock_shown.is_some() => {
                // Reconnect from scratch rather than just redrawing: after a long spell of clock
                // mode the screen sometimes showed the first dashboard frame and then ignored
                // every update (while still answering), until the program was restarted.
                log("displays on: reconnecting to show the dashboard");
                return Err(std::io::Error::other(DISPLAYS_ON));
            }
            _ => {}
        }
        // A big gap between ticks means the PC slept without telling us: start over.
        if prev.elapsed() > Duration::from_secs(15) {
            return Err(std::io::Error::other(RESUMED));
        }
        prev = Instant::now();
        let now = sensors::now();
        let new_second = now.second != last_second;
        last_second = now.second;
        let phase = now.millis as f32 / 1000.0;
        // The lighting changed colour: redraw everything in the new accents (unless an effect
        // is being followed, which colours the accents itself).
        if new_second && clock_shown.is_none() && recolor(labels, widgets, cfg, rgb) && !gfx::effect_active() {
            stage(2);
            lcd.full_frame(|r| render_rect(fonts, labels, widgets, &last, r))?;
        }
        // The effect moved on: the graphs pick that up as they scroll, the headers are redrawn.
        let effect_moved = clock_shown.is_none() && follow_effect(light);
        let tick_start = Instant::now();
        let tick = catch_unwind(AssertUnwindSafe(|| -> std::io::Result<()> {
            if !new_second {
                // between readings: just scroll the graphs
                if clock_shown.is_none() {
                    stage(2);
                    draw_graphs(lcd, fonts, labels, widgets, &last, phase)?;
                    if effect_moved {
                        draw_effect_areas(lcd, fonts, labels, widgets, &last)?;
                    }
                    capture_frame(fonts, labels, widgets, &last, phase);
                }
                return Ok(());
            }
            // Keep sampling in clock mode too, so the graphs have no gap when the dashboard returns.
            stage(1);
            let values = sens.sample(widgets);
            stage(5);
            if let Some(shown) = clock_shown.as_mut() {
                let now = sensors::now();
                let text = format!("{}|{}", now.clock, now.date);
                if *shown != text {
                    // A whole frame, not a partial update: the screen sometimes keeps answering
                    // but ignores partial updates for hours, while full frames still show.
                    lcd.full_frame(|r| layout::render_clock(fonts, labels, r, &now.clock, &now.date))?;
                    *shown = text;
                }
                return Ok(());
            }
            for (i, w) in widgets.iter().enumerate() {
                if matches!(w.kind, Kind::Graph { .. }) {
                    last[i] = values[i].clone();
                } else if values[i] != last[i] {
                    let cv = layout::render_box(fonts, labels, w, &values[i]);
                    lcd.update(&cv)?;
                    last[i] = values[i].clone();
                }
            }
            draw_graphs(lcd, fonts, labels, widgets, &last, phase)?;
            if effect_moved {
                draw_effect_areas(lcd, fonts, labels, widgets, &last)?;
            }
            save_screenshot_if_requested(fonts, labels, widgets, &last);
            capture_frame(fonts, labels, widgets, &last, phase);
            Ok(())
        }));
        // Once per connection, how long a frame takes while following an effect: it redraws more,
        // and a frame that outgrows its time slot makes the graphs stutter.
        if effect_moved && timed_frames < 200 {
            let ms = tick_start.elapsed().as_secs_f32() * 1000.0;
            timed_frames += 1;
            frame_ms_total += ms;
            frame_ms_max = frame_ms_max.max(ms);
            if timed_frames == 200 {
                log(format!("lighting effect: a frame takes {:.0} ms on average, {:.0} ms at most (time slot {frame_ms} ms)", frame_ms_total / 200.0, frame_ms_max));
            }
        }
        match tick {
            Ok(Ok(())) => errors_in_a_row = 0,
            Ok(Err(e)) => return Err(e),
            Err(_) => {
                // a bug, not an I/O problem: log it and carry on with a fresh frame
                errors_in_a_row += 1;
                log("internal error during update (recovered)");
                if errors_in_a_row > 5 {
                    return Err(std::io::Error::other("repeated internal errors"));
                }
                last.iter_mut().for_each(|v| *v = Value::Text(String::from("\u{0}")));
                if let Some(shown) = clock_shown.as_mut() {
                    shown.clear();
                }
            }
        }
    }
}

/// Where the accent colours come from, besides the config.
struct Lighting {
    /// A palette from the lighting's main colours (OpenRGB SDK).
    palette: Option<openrgb::Shared>,
    /// A live effect streamed to the dashboard as if it were an RGB device.
    effect: Option<Arc<e131::Receiver>>,
    /// The effect frame now on screen; None while not following one.
    effect_seq: Option<u64>,
}

/// Take the newest effect frame for drawing. Returns whether what should be on screen changed
/// (a new frame, or the effect started or stopped).
fn follow_effect(light: &mut Lighting) -> bool {
    let Some(rx) = &light.effect else { return false };
    match rx.field() {
        Some((seq, field)) => {
            if light.effect_seq == Some(seq) {
                return false;
            }
            if light.effect_seq.is_none() {
                log("lighting effect: following it");
            }
            gfx::set_effect(Some(field));
            light.effect_seq = Some(seq);
            true
        }
        None => {
            if light.effect_seq.is_none() {
                return false;
            }
            log("lighting effect: stopped; using the accent colours");
            gfx::set_effect(None);
            light.effect_seq = None;
            true
        }
    }
}

/// Redraw the parts of the background drawn in the effect's colours.
fn draw_effect_areas(lcd: &mut lcd::Lcd, fonts: &mut Fonts, labels: &Labels, widgets: &[Widget], values: &[Value]) -> std::io::Result<()> {
    for r in layout::effect_areas(labels) {
        lcd.update(&render_rect(fonts, labels, widgets, values, r))?;
    }
    Ok(())
}

/// Set the accents to the lighting's palette (or the configured colours when there is none).
/// Returns whether they changed; the widgets are rebuilt to match.
fn recolor(labels: &mut Labels, widgets: &mut Vec<Widget>, cfg: &Config, rgb: Option<&openrgb::Shared>) -> bool {
    let want = rgb.and_then(|r| *r.lock().unwrap_or_else(|e| e.into_inner())).unwrap_or(cfg.accent);
    if want == labels.accent {
        return false;
    }
    labels.accent = want;
    *widgets = layout::widgets(labels);
    true
}

/// Frames still to capture (see `save_screenshot_if_requested`), and the next frame's number.
static CAPTURE_LEFT: AtomicU32 = AtomicU32::new(0);
static CAPTURE_NEXT: AtomicU32 = AtomicU32::new(0);

/// If `screenshot.request` exists next to the exe, save the current dashboard (exactly what is
/// on the screen, upright) as `screenshot.png` and remove the request. If the request holds a
/// number N, instead save the next N frames as they are drawn, graph scrolling included, to
/// `capture\frame-0000.png`... (graph_fps frames a second), for making a video.
fn save_screenshot_if_requested(fonts: &mut Fonts, labels: &Labels, widgets: &[Widget], values: &[Value]) {
    let req = exe_dir().join("screenshot.request");
    let frames: u32 = std::fs::read_to_string(&req).ok().and_then(|s| s.trim().parse().ok()).unwrap_or(0);
    if std::fs::remove_file(&req).is_err() {
        return;
    }
    if frames > 0 {
        let dir = exe_dir().join("capture");
        let _ = std::fs::create_dir_all(&dir);
        if let Ok(old) = std::fs::read_dir(&dir) {
            for f in old.flatten().filter(|f| f.file_name().to_string_lossy().starts_with("frame-")) {
                let _ = std::fs::remove_file(f.path());
            }
        }
        CAPTURE_NEXT.store(0, Ordering::Relaxed);
        CAPTURE_LEFT.store(frames.min(3000), Ordering::Relaxed);
        log(format!("capturing {} frames to {}", frames.min(3000), dir.display()));
        return;
    }
    let cv = render_rect(fonts, labels, widgets, values, gfx::Rect::new(0, 0, layout::W, layout::H));
    let out = exe_dir().join("screenshot.png");
    match gfx::write_png(&out, &cv) {
        Ok(()) => log(format!("screenshot saved to {}", out.display())),
        Err(e) => log(format!("screenshot failed: {e}")),
    }
}

/// While a capture is running, save the frame just drawn (graphs at their scroll phase).
fn capture_frame(fonts: &mut Fonts, labels: &Labels, widgets: &[Widget], values: &[Value], phase: f32) {
    if CAPTURE_LEFT.load(Ordering::Relaxed) == 0 {
        return;
    }
    let mut cv = render_rect(fonts, labels, widgets, values, gfx::Rect::new(0, 0, layout::W, layout::H));
    for (w, v) in widgets.iter().zip(values) {
        if let (Kind::Graph { .. }, Value::Graph(vals)) = (&w.kind, v) {
            let g = layout::render_graph(fonts, labels, w, vals, phase);
            for y in 0..g.rect.h {
                let src = (y * g.rect.w) as usize;
                let dst = ((g.rect.y + y) * layout::W + g.rect.x) as usize;
                cv.px[dst..dst + g.rect.w as usize].copy_from_slice(&g.px[src..src + g.rect.w as usize]);
            }
        }
    }
    let n = CAPTURE_NEXT.fetch_add(1, Ordering::Relaxed);
    let _ = gfx::write_png(&exe_dir().join("capture").join(format!("frame-{n:04}.png")), &cv);
    if CAPTURE_LEFT.fetch_sub(1, Ordering::Relaxed) == 1 {
        log(format!("capture done: {} frames", n + 1));
    }
}

/// Redraw both graphs at a scroll phase (0..1 through the current second).
fn draw_graphs(lcd: &mut lcd::Lcd, fonts: &mut Fonts, labels: &Labels, widgets: &[Widget], values: &[Value], phase: f32) -> std::io::Result<()> {
    for (w, v) in widgets.iter().zip(values) {
        if let (Kind::Graph { .. }, Value::Graph(vals)) = (&w.kind, v) {
            lcd.update(&layout::render_graph(fonts, labels, w, vals, phase))?;
        }
    }
    Ok(())
}

/// Switch the whole screen to the dim clock; returns the text now shown.
fn show_clock(lcd: &mut lcd::Lcd, fonts: &mut Fonts, labels: &Labels, cfg: &Config) -> std::io::Result<String> {
    let now = sensors::now();
    stage(3);
    lcd.full_frame(|r| layout::render_clock(fonts, labels, r, &now.clock, &now.date))?;
    stage(4);
    lcd.set_brightness(cfg.idle_brightness)?;
    Ok(format!("{}|{}", now.clock, now.date))
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let cfg = Config::load();
    let auto = |v: &str| v.eq_ignore_ascii_case("auto");
    let mut labels = Labels {
        cpu: if auto(&cfg.cpu_name) { sensors::cpu_name().unwrap_or_else(|| "CPU".into()) } else { cfg.cpu_name.clone() },
        gpu: if auto(&cfg.gpu_name) { sensors::Gpu::new().ok().and_then(|g| g.name()).unwrap_or_else(|| "GPU".into()) } else { cfg.gpu_name.clone() },
        disk: cfg.disk.trim_end_matches('\\').to_string(),
        accent: cfg.accent,
        theme: cfg.theme,
    };
    sensors::CLOCK_24H.store(cfg.clock_24h, Ordering::Relaxed);
    let mut widgets = layout::widgets(&labels);
    let mut fonts = Fonts::load();

    if let Some(i) = args.iter().position(|a| a == "--sim-clock") {
        let path = PathBuf::from(args.get(i + 1).map(String::as_str).unwrap_or("clock.png"));
        let now = sensors::now();
        let cv = layout::render_clock(&mut fonts, &labels, gfx::Rect::new(0, 0, layout::W, layout::H), &now.clock, &now.date);
        gfx::write_png(&path, &cv).expect("write png");
        return;
    }

    if let Some(i) = args.iter().position(|a| a == "--sim") {
        let out = args.get(i + 1).cloned().unwrap_or_else(|| "sim.png".into());
        if args.iter().any(|a| a == "--effect-demo") {
            // a made-up effect: a rainbow sweeping diagonally across the screen
            let mut leds = [(0u8, 0u8, 0u8); e131::COLS * e131::ROWS];
            for (i, l) in leds.iter_mut().enumerate() {
                let (c, r) = (i % e131::COLS, i / e131::COLS);
                *l = openrgb::hsl_to_rgb((c * 9 + r * 12) as f32, 1.0, 0.3);
            }
            gfx::set_effect(Some(e131::Field::new(&leds)));
        }
        if !cfg.openrgb.is_empty() && cfg.theme == layout::Theme::Default {
            if let Some(p) = openrgb::Client::connect(&cfg.openrgb).and_then(|mut c| c.devices()).ok().and_then(|d| openrgb::palette(&openrgb::dominant_hues(&d))) {
                labels.accent = p;
                widgets = layout::widgets(&labels);
            }
        }
        let mut sens = Sensors::new(&cfg);
        let mut values = sens.sample(&widgets);
        std::thread::sleep(Duration::from_millis(1100));
        values = sens.sample(&widgets).into_iter().zip(values).map(|(a, _)| a).collect();
        // fake a minute of history so the graphs are visible in the preview
        for (w, v) in widgets.iter().zip(values.iter_mut()) {
            if matches!(w.id, Id::CpuGraph | Id::GpuGraph) {
                let k = if w.id == Id::CpuGraph { 0.21 } else { 0.13 };
                *v = Value::Graph((0..GRAPH_POINTS).map(|i| 35.0 + 25.0 * ((i as f32) * k).sin() + 10.0 * ((i as f32) * k * 3.7).cos()).collect());
            }
        }
        // `--frames N` with --effect-demo: N frames (10 a second) of the demo effect moving,
        // written as out-0000.png, out-0001.png, ...
        let frames: usize = args.iter().position(|a| a == "--frames").and_then(|i| args.get(i + 1)).and_then(|n| n.parse().ok()).unwrap_or(0);
        if frames > 0 {
            let stem = out.trim_end_matches(".png");
            for n in 0..frames {
                let mut leds = [(0u8, 0u8, 0u8); e131::COLS * e131::ROWS];
                for (i, l) in leds.iter_mut().enumerate() {
                    let (c, r) = (i % e131::COLS, i / e131::COLS);
                    *l = openrgb::hsl_to_rgb(c as f32 * 9.0 + r as f32 * 12.0 - n as f32 * 6.0, 1.0, 0.3);
                }
                gfx::set_effect(Some(e131::Field::new(&leds)));
                let cv = render_rect(&mut fonts, &labels, &widgets, &values, gfx::Rect::new(0, 0, layout::W, layout::H));
                gfx::write_png(std::path::Path::new(&format!("{stem}-{n:04}.png")), &cv).expect("write png");
            }
            println!("wrote {frames} frames {stem}-NNNN.png");
            return;
        }
        let cv = render_rect(&mut fonts, &labels, &widgets, &values, gfx::Rect::new(0, 0, layout::W, layout::H));
        gfx::write_png(std::path::Path::new(&out), &cv).expect("write png");
        println!("wrote {out}");
        return;
    }

    if args.iter().any(|a| a == "--bench") {
        // Average CPU time of each per-second step, measured on this thread.
        // CPU cycles used by this thread, shown as "ms at 4.5 GHz" (precise, unlike thread times).
        fn thread_cpu() -> f64 {
            let mut c = 0u64;
            unsafe { windows_sys::Win32::System::WindowsProgramming::QueryThreadCycleTime(windows_sys::Win32::System::Threading::GetCurrentThread(), &mut c) };
            c as f64 / 4.5e6
        }
        let n = 20;
        let time = |name: &str, f: &mut dyn FnMut()| {
            let t0 = thread_cpu();
            for _ in 0..n {
                f();
                std::thread::sleep(Duration::from_millis(250));
            }
            println!("{name:<14} {:7.2} ms/call", (thread_cpu() - t0) / n as f64);
        };
        let mut cpu = sensors::Cpu::new().unwrap();
        time("cpu", &mut || { let _ = cpu.sample(); });
        let gpu = sensors::Gpu::new().unwrap();
        time("gpu (all)", &mut || { let _ = gpu.sample(); });
        let mut net = sensors::Net::new(&cfg.net);
        time("net", &mut || { let _ = net.sample(); });
        time("memory", &mut || { let _ = sensors::memory(); });
        time("clock", &mut || { let _ = sensors::now(); });
        let mut sens = Sensors::new(&cfg);
        time("sample()", &mut || { let _ = sens.sample(&widgets); });
        let vals = sens.sample(&widgets);
        let gi = widgets.iter().position(|w| w.id == Id::CpuGraph).unwrap();
        time("render graph", &mut || { let _ = layout::render_box(&mut fonts, &labels, &widgets[gi], &vals[gi]); });
        let ti = widgets.iter().position(|w| w.id == Id::CpuLoad).unwrap();
        time("render text", &mut || { let _ = layout::render_box(&mut fonts, &labels, &widgets[ti], &vals[ti]); });
        return;
    }

    if args.iter().any(|a| a == "--mem-probe") {
        fn mem() -> String {
            use windows_sys::Win32::System::ProcessStatus::*;
            let mut c: PROCESS_MEMORY_COUNTERS_EX = unsafe { std::mem::zeroed() };
            c.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
            unsafe { K32GetProcessMemoryInfo(windows_sys::Win32::System::Threading::GetCurrentProcess(), &mut c as *mut _ as *mut _, c.cb) };
            format!("ws {:.1} MB, private {:.1} MB", c.WorkingSetSize as f64 / 1048576.0, c.PrivateUsage as f64 / 1048576.0)
        }
        println!("start:   {}", mem());
        let cpu = sensors::Cpu::new();
        println!("+pdh:    {}", mem());
        let gpu = sensors::Gpu::new();
        println!("+gpu:    {} {}", mem(), gpu.as_ref().map(|g| g.debug()).unwrap_or_else(|e| e.clone()));
        let _t = sensors::CpuTemp::new();
        println!("+pawnio: {}", mem());
        let _n = sensors::Net::new(&cfg.net).sample();
        let _p = sensors::start_ping(&cfg.ping, Duration::from_secs(5));
        println!("+net:    {}", mem());
        let mut sens = Sensors::new(&cfg);
        let vals = sens.sample(&widgets);
        let _ = render_rect(&mut fonts, &labels, &widgets, &vals, gfx::Rect::new(0, 0, 120, layout::H));
        println!("+render: {}", mem());
        drop((cpu, gpu));
        return;
    }

    if args.iter().any(|a| a == "--rgb") {
        let addr = if cfg.openrgb.is_empty() { "127.0.0.1:6742".to_string() } else { cfg.openrgb.clone() };
        let mut c = openrgb::Client::connect(&addr).expect("connect to OpenRGB");
        for _ in 0..5 {
            let t = Instant::now();
            let devs = c.devices().expect("read devices");
            let ms = t.elapsed().as_millis();
            for d in &devs {
                let lit = d.colors.iter().filter(|c| **c != (0, 0, 0)).count();
                let first: Vec<String> = d.colors.iter().take(4).map(|c| format!("{:02x}{:02x}{:02x}", c.0, c.1, c.2)).collect();
                println!("  {:<40} {:>5} LEDs ({lit} lit)  {}", d.name, d.colors.len(), first.join(" "));
            }
            let hues = openrgb::dominant_hues(&devs);
            println!("read in {ms} ms; hues {hues:?} -> palette {:?}\n", openrgb::palette(&hues));
            std::thread::sleep(Duration::from_secs(1));
        }
        return;
    }

    if args.iter().any(|a| a == "--sensors") {
        let mut sens = Sensors::new(&cfg);
        for _ in 0..4 {
            let v = sens.sample(&widgets);
            for (w, val) in widgets.iter().zip(&v) {
                if let Value::Text(s) = val {
                    print!("{:?}={s}  ", w.id);
                }
            }
            println!();
            std::thread::sleep(Duration::from_secs(1));
        }
        return;
    }

    // Simulate a hung main loop, to check the watchdog (it relaunches the exe it belongs to).
    if args.iter().any(|a| a == "--hang-test") {
        start_watchdog();
        heartbeat();
        stage(2);
        std::thread::sleep(Duration::from_secs(WATCHDOG_SECS + 30));
        log("hang test: watchdog did not fire");
        return;
    }

    // Only one copy may drive the screen.
    let name: Vec<u16> = "Local\\turzx-dashboard\0".encode_utf16().collect();
    // A copy started by the watchdog waits for the stuck one to finish exiting.
    let relaunched = args.iter().any(|a| a == "--relaunched");
    let mut tries = 0;
    let _mutex = loop {
        let m = unsafe { windows_sys::Win32::System::Threading::CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        if unsafe { windows_sys::Win32::Foundation::GetLastError() } != windows_sys::Win32::Foundation::ERROR_ALREADY_EXISTS {
            break m;
        }
        unsafe { windows_sys::Win32::Foundation::CloseHandle(m) };
        tries += 1;
        if !relaunched || tries > 30 {
            return;
        }
        std::thread::sleep(Duration::from_secs(1));
    };

    trim_log();
    log(format!("turzx-dashboard {} starting", env!("CARGO_PKG_VERSION")));
    let mut sens = Sensors::new(&cfg);
    // Only the default theme has accent colours to follow the lighting with.
    let rgb = (!cfg.openrgb.is_empty() && cfg.theme == layout::Theme::Default).then(|| openrgb::start(cfg.openrgb.clone()));
    let effect = if cfg.effect.is_empty() || cfg.theme != layout::Theme::Default {
        None
    } else {
        match e131::Receiver::start(&cfg.effect, cfg.effect_universe) {
            Ok(r) => {
                log(format!("lighting effect: listening on {} from universe {}", cfg.effect, cfg.effect_universe));
                Some(r)
            }
            Err(e) => {
                log(format!("lighting effect: cannot listen on {}: {e}", cfg.effect));
                None
            }
        }
    };
    let mut light = Lighting { palette: rgb, effect, effect_seq: None };
    register_power_notifications();
    start_watchdog();
    let mut backoff = 2u64;
    let mut quiet = false;
    let mut failing_since: Option<Instant> = None;
    let mut last_hub_restart: Option<Instant> = None;
    // After a resume the display port is almost always wedged, so don't wait long to restart it.
    let mut just_resumed = false;
    let mut needs_reboot = false;
    loop {
        if failing_since.is_some() {
            // The display port often answers again once the wake controller is poked.
            lcd::wake_screen();
        }
        let port = if cfg.port.eq_ignore_ascii_case("auto") {
            lcd::find_display_port().or_else(|| {
                lcd::wake_screen();
                lcd::find_display_port()
            })
        } else {
            Some(cfg.port.clone())
        };
        let result = match &port {
            None => Err(std::io::Error::new(std::io::ErrorKind::NotFound, "screen not connected")),
            Some(p) => lcd::Lcd::connect(p, cfg.flip, cfg.startup_brightness, cfg.startup_images).and_then(|mut l| {
                backoff = 2;
                quiet = false;
                failing_since = None;
                just_resumed = false;
                let r = run(&mut l, &mut sens, &mut fonts, &mut labels, &mut widgets, &cfg, &mut light);
                unwatch();
                r
            }),
        };
        let Err(e) = result else { continue };
        if e.to_string() == DISPLAYS_ON {
            continue;
        }
        if e.to_string() == RESUMED {
            log("PC woke up: reconnecting");
            // give USB a moment to come back, then reconnect straight away
            std::thread::sleep(Duration::from_secs(3));
            backoff = 2;
            quiet = false;
            failing_since = Some(Instant::now());
            just_resumed = true;
            continue;
        }
        // log the first failure of a streak, then stay quiet until something changes
        if !quiet {
            log(format!("screen unavailable on {}: {e}; retrying", port.as_deref().unwrap_or("?")));
            quiet = true;
        }
        let since = *failing_since.get_or_insert_with(Instant::now);
        // Still wedged after ~45 s: restart the screen's USB hub (at most every 10 minutes).
        // Never when another program has the port open ("Access is denied"): the screen is fine,
        // and restarting a device that is in use leaves it needing a reboot.
        let in_use = e.raw_os_error() == Some(5);
        let patience = if just_resumed { Duration::ZERO } else { Duration::from_secs(45) };
        if port.is_some() && !in_use && !needs_reboot && since.elapsed() >= patience && (just_resumed || last_hub_restart.map_or(true, |t| t.elapsed() > Duration::from_secs(600))) {
            last_hub_restart = Some(Instant::now());
            just_resumed = false;
            match lcd::restart_usb_hub() {
                Ok(dev) => log(format!("restarted USB device {dev}")),
                Err(err) => {
                    // Windows won't restart these devices again until a reboot; stop trying.
                    needs_reboot = err.contains("reboot");
                    log(format!("USB restart failed{}: {err}", if needs_reboot { " (reboot needed; not retrying)" } else { "" }));
                }
            }
            std::thread::sleep(Duration::from_secs(8));
            backoff = 2;
            continue;
        }
        std::thread::sleep(Duration::from_secs(backoff));
        backoff = (backoff * 2).min(30);
    }
}
