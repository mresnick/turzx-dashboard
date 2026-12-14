//! Hardware sensors, read straight from Windows APIs (no .NET, no helper processes).
//! Every reader degrades to `None` instead of failing, so a missing sensor just shows "--".

use std::ffi::c_void;
use std::ptr::null_mut;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::NetworkManagement::IpHelper::*;
use windows_sys::Win32::NetworkManagement::Ndis::NET_LUID_LH;
use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Performance::*;
use windows_sys::Win32::System::IO::DeviceIoControl;
use windows_sys::Win32::System::SystemInformation::*;

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

unsafe fn proc_addr<T>(lib: HMODULE, name: &str) -> Option<T> {
    let cname = format!("{name}\0");
    GetProcAddress(lib, cname.as_ptr()).map(|f| std::mem::transmute_copy(&f))
}

// ---------------------------------------------------------------------------------------------
// CPU utilisation + effective clock (same counters Task Manager uses)

pub struct Cpu {
    query: isize,
    util: isize,
    freq: isize,
    perf: isize,
}

impl Cpu {
    pub fn new() -> Option<Cpu> {
        unsafe {
            let mut query = 0isize;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut query) != 0 {
                return None;
            }
            let add = |path: &str| {
                let mut c = 0isize;
                (PdhAddEnglishCounterW(query, wide(path).as_ptr(), 0, &mut c) == 0).then_some(c).unwrap_or(0)
            };
            let cpu = Cpu {
                query,
                util: add(r"\Processor Information(_Total)\% Processor Utility"),
                freq: add(r"\Processor Information(_Total)\Processor Frequency"),
                perf: add(r"\Processor Information(_Total)\% Processor Performance"),
            };
            PdhCollectQueryData(query);
            Some(cpu)
        }
    }

    fn value(&self, c: isize) -> Option<f64> {
        if c == 0 {
            return None;
        }
        unsafe {
            let mut v: PDH_FMT_COUNTERVALUE = std::mem::zeroed();
            (PdhGetFormattedCounterValue(c, PDH_FMT_DOUBLE | 0x0000_8000 /* PDH_FMT_NOCAP100 */, null_mut(), &mut v) == 0 && v.CStatus == 0)
                .then(|| v.Anonymous.doubleValue)
        }
    }

    /// Call once per tick; returns (utilisation %, effective GHz).
    pub fn sample(&mut self) -> (Option<f32>, Option<f32>) {
        unsafe { PdhCollectQueryData(self.query) };
        let util = self.value(self.util).map(|v| v.clamp(0.0, 100.0) as f32);
        let ghz = match (self.value(self.freq), self.value(self.perf)) {
            (Some(mhz), Some(perf)) => Some((mhz * perf / 100.0 / 1000.0) as f32),
            _ => None,
        };
        (util, ghz)
    }
}

impl Drop for Cpu {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.query) };
    }
}

// ---------------------------------------------------------------------------------------------
// CPU temperature: AMD Zen Tctl via the PawnIO driver (needs admin + PawnIO installed),
// using the same signed AMDFamily17 module LibreHardwareMonitor uses.

// Talks to the driver directly (\\.\PawnIO) rather than through PawnIOLib.dll, which would
// otherwise map a private copy of ntoskrnl.exe (~6 MB) into this process.
const IOCTL_PIO_LOAD_BINARY: u32 = 0xA1B2_2084;
const IOCTL_PIO_EXECUTE_FN: u32 = 0xA1B2_2104;

pub struct CpuTemp {
    h: HANDLE,
}

unsafe impl Send for CpuTemp {}

const THM_TCON_CUR_TMP: u64 = 0x0005_9800;

impl CpuTemp {
    pub fn new() -> Result<CpuTemp, String> {
        use windows_sys::Win32::Storage::FileSystem::{CreateFileW, OPEN_EXISTING};
        unsafe {
            let h = CreateFileW(wide(r"\\.\PawnIO").as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null_mut(), OPEN_EXISTING, 0, null_mut());
            if h == INVALID_HANDLE_VALUE {
                let e = std::io::Error::last_os_error();
                return Err(match e.raw_os_error() {
                    Some(2) => "PawnIO driver not installed".into(),
                    Some(5) => "access denied to PawnIO (needs admin)".into(),
                    _ => format!("cannot open PawnIO: {e}"),
                });
            }
            let t = CpuTemp { h };
            let blob = include_bytes!("../assets/AMDFamily17.bin");
            let mut n = 0u32;
            if DeviceIoControl(h, IOCTL_PIO_LOAD_BINARY, blob.as_ptr() as *const c_void, blob.len() as u32, null_mut(), 0, &mut n, null_mut()) == 0 {
                return Err(format!("loading PawnIO module failed: {}", std::io::Error::last_os_error()));
            }
            t.read().ok_or("SMN read failed")?;
            Ok(t)
        }
    }

    fn execute(&self, func: &str, args: &[u64], out: &mut [u64]) -> Option<usize> {
        // input: function name in a 32-byte zero-padded field, then the u64 arguments
        let mut input = vec![0u8; 32 + args.len() * 8];
        let name = func.as_bytes();
        input[..name.len().min(31)].copy_from_slice(&name[..name.len().min(31)]);
        for (i, a) in args.iter().enumerate() {
            input[32 + i * 8..40 + i * 8].copy_from_slice(&a.to_le_bytes());
        }
        let mut n = 0u32;
        let ok = unsafe {
            DeviceIoControl(self.h, IOCTL_PIO_EXECUTE_FN, input.as_ptr() as *const c_void, input.len() as u32, out.as_mut_ptr() as *mut c_void, (out.len() * 8) as u32, &mut n, null_mut())
        };
        (ok != 0).then_some(n as usize / 8)
    }

    pub fn read(&self) -> Option<f32> {
        let mut out = [0u64; 1];
        if self.execute("ioctl_read_smn", &[THM_TCON_CUR_TMP], &mut out)? < 1 {
            return None;
        }
        let v = out[0] as u32;
        let mut t = ((v >> 21) & 0x7ff) as f32 / 8.0;
        if v & (1 << 19) != 0 {
            t -= 49.0; // "range select": reading is offset by -49 °C
        }
        (0.0..150.0).contains(&t).then_some(t)
    }
}

impl Drop for CpuTemp {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.h) };
    }
}

// ---------------------------------------------------------------------------------------------
// GPU: the same sources Task Manager uses, so no vendor library (NVML costs ~21 MB) is loaded.
//   * temperature: D3DKMT adapter perf data (graphics kernel, WDDM 2.4+)
//   * utilisation: "GPU Engine" perf counters (max over engines of the per-engine sum)
//   * VRAM:        "GPU Adapter Memory" Dedicated Usage / dedicated segment size

#[repr(C)]
struct D3dkmtOpenAdapterFromLuid {
    luid_low: u32,
    luid_high: i32,
    h_adapter: u32,
}

#[repr(C)]
struct D3dkmtQueryAdapterInfo {
    h_adapter: u32,
    kind: i32,
    data: *mut c_void,
    size: u32,
}

#[repr(C)]
#[derive(Default)]
struct D3dkmtSegmentSizeInfo {
    dedicated_video: u64,
    dedicated_system: u64,
    shared_system: u64,
}

#[repr(C)]
#[derive(Default)]
struct D3dkmtAdapterPerfData {
    physical_adapter_index: u32,
    memory_frequency: u64,
    max_memory_frequency: u64,
    max_memory_frequency_oc: u64,
    memory_bandwidth: u64,
    pcie_bandwidth: u64,
    fan_rpm: u32,
    power: u32,
    temperature: u32, // tenths of a degree C
    power_state_override: u8,
}

const KMTQAITYPE_GETSEGMENTSIZE: i32 = 3;
const KMTQAITYPE_ADAPTERPERFDATA: i32 = 62;
const KMTQAITYPE_ADAPTERREGISTRYINFO: i32 = 8;

/// D3DKMT_ADAPTERREGISTRYINFO: the adapter's name strings, as in Device Manager.
#[repr(C)]
struct D3dkmtAdapterRegistryInfo {
    adapter_string: [u16; 260],
    bios_string: [u16; 260],
    dac_type: [u16; 260],
    chip_type: [u16; 260],
}

type OpenAdapterFromLuid = unsafe extern "system" fn(*mut D3dkmtOpenAdapterFromLuid) -> i32;
type QueryAdapterInfo = unsafe extern "system" fn(*mut D3dkmtQueryAdapterInfo) -> i32;

pub struct Gpu {
    h_adapter: u32,
    query_info: QueryAdapterInfo,
    luid_tag: String, // "luid_0x00000000_0x0000abcd", as it appears in perf counter instance names
    vram_total: u64,
    pdh: isize,
    engines: isize,
    mem_used: isize,
}

unsafe impl Send for Gpu {}

pub struct GpuReading {
    pub util: Option<f32>,
    pub temp: Option<f32>,
    pub vram_pct: Option<f32>,
}

impl Gpu {
    pub fn new() -> Result<Gpu, String> {
        unsafe {
            let gdi = LoadLibraryW(wide("gdi32.dll").as_ptr());
            let open_luid: OpenAdapterFromLuid = proc_addr(gdi, "D3DKMTOpenAdapterFromLuid").ok_or("D3DKMTOpenAdapterFromLuid missing")?;
            let query_info: QueryAdapterInfo = proc_addr(gdi, "D3DKMTQueryAdapterInfo").ok_or("D3DKMTQueryAdapterInfo missing")?;

            let mut pdh = 0isize;
            if PdhOpenQueryW(std::ptr::null(), 0, &mut pdh) != 0 {
                return Err("PdhOpenQuery failed".into());
            }
            let add = |path: &str| {
                let mut c = 0isize;
                (PdhAddEnglishCounterW(pdh, wide(path).as_ptr(), 0, &mut c) == 0).then_some(c).unwrap_or(0)
            };
            let mut g = Gpu {
                h_adapter: 0,
                query_info,
                luid_tag: String::new(),
                vram_total: 0,
                pdh,
                engines: add(r"\GPU Engine(*)\Utilization Percentage"),
                mem_used: add(r"\GPU Adapter Memory(*)\Dedicated Usage"),
            };
            PdhCollectQueryData(pdh);

            // Adapters as the perf counters name them ("luid_0x<high>_0x<low>_phys_0"); the discrete
            // GPU is the one with the most dedicated video memory.
            for (name, _) in g.array(g.mem_used) {
                let lower = name.to_ascii_lowercase();
                let parts: Vec<&str> = lower.split('_').collect();
                let (Some(hi), Some(lo)) = (parts.get(1), parts.get(2)) else { continue };
                let (Ok(hi), Ok(lo)) = (u32::from_str_radix(hi.trim_start_matches("0x"), 16), u32::from_str_radix(lo.trim_start_matches("0x"), 16)) else { continue };
                let mut open = D3dkmtOpenAdapterFromLuid { luid_low: lo, luid_high: hi as i32, h_adapter: 0 };
                if open_luid(&mut open) != 0 {
                    continue;
                }
                let mut seg = D3dkmtSegmentSizeInfo::default();
                let mut q = D3dkmtQueryAdapterInfo { h_adapter: open.h_adapter, kind: KMTQAITYPE_GETSEGMENTSIZE, data: &mut seg as *mut _ as *mut c_void, size: std::mem::size_of::<D3dkmtSegmentSizeInfo>() as u32 };
                if query_info(&mut q) == 0 && seg.dedicated_video > g.vram_total {
                    g.vram_total = seg.dedicated_video;
                    g.h_adapter = open.h_adapter;
                    g.luid_tag = format!("luid_0x{hi:08x}_0x{lo:08x}");
                }
            }
            if g.vram_total == 0 {
                return Err("no discrete GPU found".into());
            }
            Ok(g)
        }
    }

    /// Formatted values of a wildcard counter as (instance name, value).
    fn array(&self, counter: isize) -> Vec<(String, f64)> {
        let mut out = Vec::new();
        if counter == 0 {
            return out;
        }
        unsafe {
            let (mut size, mut count) = (0u32, 0u32);
            PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, null_mut());
            if size == 0 {
                return out;
            }
            let mut buf = vec![0u64; (size as usize).div_ceil(8)];
            let items = buf.as_mut_ptr() as *mut PDH_FMT_COUNTERVALUE_ITEM_W;
            if PdhGetFormattedCounterArrayW(counter, PDH_FMT_DOUBLE, &mut size, &mut count, items) != 0 {
                return out;
            }
            for i in 0..count as usize {
                let it = &*items.add(i);
                if it.FmtValue.CStatus != 0 {
                    continue;
                }
                let mut len = 0;
                while *it.szName.add(len) != 0 {
                    len += 1;
                }
                let name = String::from_utf16_lossy(std::slice::from_raw_parts(it.szName, len));
                out.push((name, it.FmtValue.Anonymous.doubleValue));
            }
        }
        out
    }

    pub fn debug(&self) -> String {
        unsafe { PdhCollectQueryData(self.pdh) };
        let e = self.array(self.engines);
        let m = self.array(self.mem_used);
        format!("tag={} engines={} (first {:?}) mem={:?}", self.luid_tag, e.len(), e.first(), m)
    }

    /// Marketing name of the GPU, shortened for the card header (e.g. "GeForce RTX 4080").
    pub fn name(&self) -> Option<String> {
        let mut info: D3dkmtAdapterRegistryInfo = unsafe { std::mem::zeroed() };
        let mut q = D3dkmtQueryAdapterInfo {
            h_adapter: self.h_adapter,
            kind: KMTQAITYPE_ADAPTERREGISTRYINFO,
            data: &mut info as *mut _ as *mut c_void,
            size: std::mem::size_of::<D3dkmtAdapterRegistryInfo>() as u32,
        };
        if unsafe { (self.query_info)(&mut q) } != 0 {
            return None;
        }
        let n = info.adapter_string.iter().position(|&c| c == 0).unwrap_or(260);
        let name = String::from_utf16_lossy(&info.adapter_string[..n]);
        Some(short_name(&name, &["NVIDIA", "AMD", "Intel(R)", "Intel"])).filter(|s| !s.is_empty())
    }

    fn temperature(&self) -> Option<f32> {
        let mut perf = D3dkmtAdapterPerfData::default();
        let mut q = D3dkmtQueryAdapterInfo { h_adapter: self.h_adapter, kind: KMTQAITYPE_ADAPTERPERFDATA, data: &mut perf as *mut _ as *mut c_void, size: std::mem::size_of::<D3dkmtAdapterPerfData>() as u32 };
        (unsafe { (self.query_info)(&mut q) } == 0 && perf.temperature > 0).then(|| perf.temperature as f32 / 10.0)
    }

    pub fn sample(&self) -> GpuReading {
        unsafe { PdhCollectQueryData(self.pdh) };
        let tag = self.luid_tag.as_str();
        // Engine instances look like "pid_123_luid_0x..._0x..._phys_0_eng_3_engtype_3D":
        // sum per engine across processes, then take the busiest engine (what Task Manager shows).
        let mut per_engine: Vec<(String, f64)> = Vec::new();
        for (name, v) in self.array(self.engines) {
            let lower = name.to_ascii_lowercase();
            let Some(i) = lower.find(tag) else { continue };
            let key = lower[i..].split("_engtype").next().unwrap_or("").to_string();
            match per_engine.iter_mut().find(|(k, _)| *k == key) {
                Some(e) => e.1 += v,
                None => per_engine.push((key, v)),
            }
        }
        let util = (self.engines != 0).then(|| per_engine.iter().map(|e| e.1).fold(0.0, f64::max).min(100.0) as f32);
        let used: f64 = self.array(self.mem_used).iter().filter(|(n, _)| n.to_ascii_lowercase().contains(tag)).map(|e| e.1).sum();
        GpuReading {
            util,
            temp: self.temperature(),
            vram_pct: (self.mem_used != 0).then(|| (used * 100.0 / self.vram_total as f64) as f32),
        }
    }
}

impl Drop for Gpu {
    fn drop(&mut self) {
        unsafe { PdhCloseQuery(self.pdh) };
    }
}

// ---------------------------------------------------------------------------------------------
// Memory, disk

pub struct Memory {
    pub pct: f32,
    pub used_gib: f32,
    pub total_gib: f32,
}

pub fn memory() -> Option<Memory> {
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        if GlobalMemoryStatusEx(&mut m) == 0 {
            return None;
        }
        let gib = 1024.0f64.powi(3);
        let used = m.ullTotalPhys - m.ullAvailPhys;
        Some(Memory {
            pct: (used as f64 * 100.0 / m.ullTotalPhys as f64) as f32,
            used_gib: (used as f64 / gib) as f32,
            total_gib: (m.ullTotalPhys as f64 / gib) as f32,
        })
    }
}

pub struct Disk {
    pub pct: f32,
    pub free_gb: f64,
}

pub fn disk(root: &str) -> Option<Disk> {
    unsafe {
        let (mut avail, mut total, mut free) = (0u64, 0u64, 0u64);
        if GetDiskFreeSpaceExW(wide(root).as_ptr(), &mut avail, &mut total, &mut free) == 0 || total == 0 {
            return None;
        }
        Some(Disk { pct: ((total - free) as f64 * 100.0 / total as f64) as f32, free_gb: avail as f64 / 1e9 })
    }
}

// ---------------------------------------------------------------------------------------------
// Names for the card headers

/// Drop vendor words and trademark noise: "AMD Ryzen 7 7800X3D 8-Core Processor" -> "Ryzen 7 7800X3D".
fn short_name(full: &str, vendors: &[&str]) -> String {
    let cleaned = full.replace("(R)", "").replace("(TM)", "").replace("(tm)", "");
    let cleaned = cleaned.split(" CPU").next().unwrap_or("").split(" @").next().unwrap_or("");
    cleaned
        .split_whitespace()
        .filter(|w| !vendors.iter().any(|v| v.eq_ignore_ascii_case(w)))
        .filter(|w| !w.eq_ignore_ascii_case("Processor") && !w.to_ascii_lowercase().ends_with("-core"))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The CPU's name from the registry, shortened (e.g. "Ryzen 7 7800X3D", "Core i7-14700K").
pub fn cpu_name() -> Option<String> {
    use windows_sys::Win32::System::Registry::*;
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let r = unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            wide(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0").as_ptr(),
            wide("ProcessorNameString").as_ptr(),
            RRF_RT_REG_SZ,
            null_mut(),
            buf.as_mut_ptr() as *mut c_void,
            &mut len,
        )
    };
    if r != 0 {
        return None;
    }
    let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    Some(short_name(&String::from_utf16_lossy(&buf[..n]), &["AMD", "Intel"])).filter(|s| !s.is_empty())
}

// ---------------------------------------------------------------------------------------------
// Network throughput for one interface: by its Windows name (e.g. "Ethernet"), or "auto" for
// whichever interface currently carries internet traffic.

pub struct Net {
    alias: Option<Vec<u16>>,
    last: Option<(Instant, u64, u64)>,
}

impl Net {
    pub fn new(alias: &str) -> Net {
        let alias = (!alias.eq_ignore_ascii_case("auto") && !alias.is_empty()).then(|| wide(alias));
        Net { alias, last: None }
    }

    fn luid(&self) -> Option<NET_LUID_LH> {
        unsafe {
            let mut luid: NET_LUID_LH = std::mem::zeroed();
            match &self.alias {
                Some(a) => (ConvertInterfaceAliasToLuid(a.as_ptr(), &mut luid) == 0).then_some(luid),
                None => {
                    // The interface Windows would route 1.1.1.1 through: re-checked each sample, so
                    // switching between Ethernet and Wi-Fi is followed.
                    let mut index = 0u32;
                    let dest = u32::from_le_bytes([1, 1, 1, 1]);
                    (GetBestInterface(dest, &mut index) == 0 && ConvertInterfaceIndexToLuid(index, &mut luid) == 0).then_some(luid)
                }
            }
        }
    }

    fn octets(&self) -> Option<(u64, u64)> {
        let luid = self.luid()?;
        unsafe {
            let mut row: MIB_IF_ROW2 = std::mem::zeroed();
            row.InterfaceLuid = luid;
            (GetIfEntry2(&mut row) == 0).then_some((row.InOctets, row.OutOctets))
        }
    }

    /// (download, upload) in bytes per second.
    pub fn sample(&mut self) -> Option<(f64, f64)> {
        let now = Instant::now();
        let (rx, tx) = self.octets()?;
        let out = self.last.and_then(|(t, prx, ptx)| {
            let dt = now.duration_since(t).as_secs_f64();
            (dt > 0.05).then(|| (rx.saturating_sub(prx) as f64 / dt, tx.saturating_sub(ptx) as f64 / dt))
        });
        self.last = Some((now, rx, tx));
        out
    }
}

// ---------------------------------------------------------------------------------------------
// Ping (ICMP echo on a background thread; result in ms, u32::MAX = no answer)

pub fn start_ping(target: &str, every: Duration) -> Option<Arc<AtomicU32>> {
    let parts: Vec<u8> = target.split('.').filter_map(|p| p.parse().ok()).collect();
    if parts.len() != 4 {
        return None;
    }
    let ip = u32::from_le_bytes([parts[0], parts[1], parts[2], parts[3]]); // network byte order in memory
    let result = Arc::new(AtomicU32::new(u32::MAX));
    let out = result.clone();
    std::thread::Builder::new()
        .name("ping".into())
        .stack_size(64 * 1024)
        .spawn(move || unsafe {
            let h = IcmpCreateFile();
            if h == INVALID_HANDLE_VALUE {
                return;
            }
            let payload = *b"turzx-dashboard!";
            let mut reply = [0u8; std::mem::size_of::<ICMP_ECHO_REPLY>() + 64];
            loop {
                let n = IcmpSendEcho(h, ip, payload.as_ptr() as *const c_void, payload.len() as u16, null_mut(), reply.as_mut_ptr() as *mut c_void, reply.len() as u32, 1000);
                let ms = if n > 0 {
                    // the byte buffer has no particular alignment
                    let r = std::ptr::read_unaligned(reply.as_ptr() as *const ICMP_ECHO_REPLY);
                    if r.Status == 0 { r.RoundTripTime } else { u32::MAX }
                } else {
                    u32::MAX
                };
                out.store(ms, Ordering::Relaxed);
                std::thread::sleep(every);
            }
        })
        .ok()?;
    Some(result)
}

// ---------------------------------------------------------------------------------------------
// Local time

pub struct Now {
    pub clock: String,
    pub date: String,
    pub second: u16,
    pub millis: u16,
}

/// Set once at startup from the config.
pub static CLOCK_24H: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

pub fn now() -> Now {
    const DAYS: [&str; 7] = ["Sunday", "Monday", "Tuesday", "Wednesday", "Thursday", "Friday", "Saturday"];
    const MONTHS: [&str; 12] = ["Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec"];
    let mut t: SYSTEMTIME = unsafe { std::mem::zeroed() };
    unsafe { GetLocalTime(&mut t) };
    let h12 = match t.wHour % 12 {
        0 => 12,
        h => h,
    };
    Now {
        clock: if CLOCK_24H.load(Ordering::Relaxed) {
            format!("{:02}:{:02}", t.wHour, t.wMinute)
        } else {
            format!("{h12}:{:02}", t.wMinute)
        },
        date: format!("{}, {} {}", DAYS[t.wDayOfWeek as usize % 7], MONTHS[(t.wMonth as usize + 11) % 12], t.wDay),
        second: t.wSecond,
        millis: t.wMilliseconds,
    }
}
