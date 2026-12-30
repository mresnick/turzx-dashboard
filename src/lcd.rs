//! Turing / TURZX "revision C" protocol for the earlier 8.8" (480x1920 panel) model,
//! ported from turing-smart-screen-python's lcd_comm_rev_c.py, over raw Win32 serial I/O.
//!
//! The screen enumerates as two USB serial ports on its own hub:
//!   * 1A86:CA88 "UsbMonitor" (serial CT88INCH) - wake controller only
//!   * 0525:A4A7 "Gadget Serial"                 - the actual display link (what we talk to)

use std::io;
use std::ptr::null_mut;

use windows_sys::Win32::Devices::Communication::*;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Storage::FileSystem::*;
use windows_sys::Win32::System::Registry::*;

use crate::gfx::{Canvas, Rect};
use crate::layout::{H, W};

const PANEL_W: usize = 480; // panel is portrait-native: 480 wide, 1920 tall

const HELLO: &[u8] = &[0x01, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0xc5, 0xd3];
/// Settings the screen stores and uses when it powers on, followed by five bytes: brightness (0-255),
/// start mode (0 = its built-in logo, 1 = stored images, 2 = stored video), 0, flip, and sleep timer
/// (minutes without traffic, 0 = never).
const OPTIONS: &[u8] = &[0x7d, 0xef, 0x69, 0x00, 0x00, 0x00, 0x05, 0x00, 0x00, 0x00];
const SET_BRIGHTNESS: &[u8] = &[0x7b, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00];
const STOP_VIDEO: &[u8] = &[0x79, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01];
const STOP_MEDIA: &[u8] = &[0x96, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01];
const QUERY_STATUS: &[u8] = &[0xcf, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01];
const PRE_UPDATE_BITMAP: &[u8] = &[0x86, 0xef, 0x69, 0x00, 0x00, 0x00, 0x01];
const START_DISPLAY_BITMAP: &[u8] = &[0x2c];
const UPDATE_BITMAP: &[u8] = &[0xcc, 0xef, 0x69, 0x00];
const DISPLAY_BITMAP_8INCH: &[u8] = &[0xc8, 0xef, 0x69, 0x00, 0x38, 0x40];

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

// ---------------------------------------------------------------------------------------------
// Serial port

pub struct Serial {
    h: HANDLE,
}

// The handle is only ever used from one thread at a time.
unsafe impl Send for Serial {}

impl Serial {
    pub fn open(port: &str) -> io::Result<Serial> {
        let path = wide(&format!(r"\\.\{port}"));
        unsafe {
            let h = CreateFileW(path.as_ptr(), GENERIC_READ | GENERIC_WRITE, 0, null_mut(), OPEN_EXISTING, 0, null_mut());
            if h == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let s = Serial { h };
            let mut dcb: DCB = std::mem::zeroed();
            dcb.DCBlength = std::mem::size_of::<DCB>() as u32;
            if GetCommState(h, &mut dcb) == 0 {
                return Err(io::Error::last_os_error());
            }
            dcb.BaudRate = 115200;
            dcb.ByteSize = 8;
            dcb.Parity = NOPARITY;
            dcb.StopBits = ONESTOPBIT;
            // fBinary | fOutxCtsFlow | fDtrControl=ENABLE | fRtsControl=HANDSHAKE  (= pyserial rtscts=True)
            dcb._bitfield = 1 | (1 << 2) | (1 << 4) | (2 << 12);
            if SetCommState(h, &dcb) == 0 {
                return Err(io::Error::last_os_error());
            }
            let t = COMMTIMEOUTS {
                ReadIntervalTimeout: 30,
                ReadTotalTimeoutMultiplier: 0,
                ReadTotalTimeoutConstant: 1000,
                WriteTotalTimeoutMultiplier: 0,
                WriteTotalTimeoutConstant: 10_000,
            };
            if SetCommTimeouts(h, &t) == 0 {
                return Err(io::Error::last_os_error());
            }
            PurgeComm(h, PURGE_RXCLEAR | PURGE_TXCLEAR);
            Ok(s)
        }
    }

    pub fn write_all(&mut self, mut data: &[u8]) -> io::Result<()> {
        while !data.is_empty() {
            let mut n = 0u32;
            let chunk = data.len().min(1 << 20) as u32;
            if unsafe { WriteFile(self.h, data.as_ptr(), chunk, &mut n, null_mut()) } == 0 {
                return Err(io::Error::last_os_error());
            }
            if n == 0 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "serial write timed out"));
            }
            data = &data[n as usize..];
        }
        Ok(())
    }

    /// Read whatever arrives within ~1 s (returns early once the sender goes quiet).
    pub fn read(&mut self, max: usize) -> io::Result<Vec<u8>> {
        let mut buf = vec![0u8; max];
        let mut n = 0u32;
        if unsafe { ReadFile(self.h, buf.as_mut_ptr(), max as u32, &mut n, null_mut()) } == 0 {
            return Err(io::Error::last_os_error());
        }
        buf.truncate(n as usize);
        Ok(buf)
    }

    pub fn purge_input(&mut self) {
        unsafe { PurgeComm(self.h, PURGE_RXCLEAR) };
    }
}

impl Drop for Serial {
    fn drop(&mut self) {
        unsafe { CloseHandle(self.h) };
    }
}

// ---------------------------------------------------------------------------------------------
// Finding the port (registry only: no SetupAPI)

unsafe fn reg_open(root: HKEY, path: &str) -> Option<HKEY> {
    let mut k: HKEY = null_mut();
    (RegOpenKeyExW(root, wide(path).as_ptr(), 0, KEY_READ, &mut k) == 0).then_some(k)
}

unsafe fn reg_string(k: HKEY, name: &str) -> Option<String> {
    let mut buf = [0u16; 256];
    let mut len = (buf.len() * 2) as u32;
    let mut ty = 0u32;
    if RegQueryValueExW(k, wide(name).as_ptr(), null_mut(), &mut ty, buf.as_mut_ptr() as *mut u8, &mut len) != 0 || ty != REG_SZ {
        return None;
    }
    let n = (len as usize / 2).min(buf.len());
    Some(String::from_utf16_lossy(&buf[..n]).trim_end_matches('\0').to_string())
}

/// COM ports that exist right now (HKLM\HARDWARE\DEVICEMAP\SERIALCOMM).
fn present_ports() -> Vec<String> {
    let mut out = Vec::new();
    unsafe {
        let Some(k) = reg_open(HKEY_LOCAL_MACHINE, r"HARDWARE\DEVICEMAP\SERIALCOMM") else { return out };
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut name_len = name.len() as u32;
            let mut data = [0u16; 64];
            let mut data_len = (data.len() * 2) as u32;
            let mut ty = 0u32;
            let r = RegEnumValueW(k, i, name.as_mut_ptr(), &mut name_len, null_mut(), &mut ty, data.as_mut_ptr() as *mut u8, &mut data_len);
            if r != 0 {
                break;
            }
            let n = (data_len as usize / 2).min(data.len());
            out.push(String::from_utf16_lossy(&data[..n]).trim_end_matches('\0').to_string());
        }
        RegCloseKey(k);
    }
    out
}

/// (instance id, COM port name) Windows has assigned to a USB VID/PID (present or not).
fn ports_for(vid_pid: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    unsafe {
        let base = format!(r"SYSTEM\CurrentControlSet\Enum\USB\{vid_pid}");
        let Some(k) = reg_open(HKEY_LOCAL_MACHINE, &base) else { return out };
        for i in 0.. {
            let mut name = [0u16; 256];
            let mut len = name.len() as u32;
            if RegEnumKeyExW(k, i, name.as_mut_ptr(), &mut len, null_mut(), null_mut(), null_mut(), null_mut()) != 0 {
                break;
            }
            let inst = String::from_utf16_lossy(&name[..len as usize]);
            if let Some(p) = reg_open(k, &format!(r"{inst}\Device Parameters")) {
                if let Some(port) = reg_string(p, "PortName") {
                    out.push((format!(r"USB\{vid_pid}\{inst}"), port));
                }
                RegCloseKey(p);
            }
        }
        RegCloseKey(k);
    }
    out
}

/// The display's data port, if it is connected.
pub fn find_display_port() -> Option<String> {
    let present = present_ports();
    ports_for("VID_0525&PID_A4A7").into_iter().map(|(_, p)| p).find(|p| present.contains(p))
}

fn pnputil_restart(id: &str) -> Result<(), String> {
    use std::os::windows::process::CommandExt;
    let out = std::process::Command::new("pnputil")
        .args(["/restart-device", id])
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .output()
        .map_err(|e| format!("pnputil: {e}"))?;
    let text = String::from_utf8_lossy(&out.stdout);
    // pnputil exits 0 even when it only scheduled the restart for the next reboot
    if out.status.success() && !text.contains("reboot") && !text.contains("Failed") {
        Ok(())
    } else {
        let why = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with("Microsoft PnP")).collect::<Vec<_>>().join(" / ");
        Err(why)
    }
}

/// Restart the display's USB device tree (needs admin): its hub first, then the display device
/// itself, then the hub's parent. This is what un-wedges the display port when it stops
/// answering, e.g. after the PC resumes from sleep. Windows refuses a restart for a device
/// still marked "pending reboot" from an earlier one, hence the fallbacks.
pub fn restart_usb_hub() -> Result<String, String> {
    use windows_sys::Win32::Devices::DeviceAndDriverInstallation::*;
    let present = present_ports();
    let (inst, _) = ports_for("VID_0525&PID_A4A7").into_iter().find(|(_, p)| present.contains(p)).ok_or("display not present")?;
    unsafe fn id_of(dn: u32) -> Option<String> {
        let mut buf = [0u16; 512];
        if CM_Get_Device_IDW(dn, buf.as_mut_ptr(), buf.len() as u32, 0) != CR_SUCCESS {
            return None;
        }
        let n = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..n]))
    }
    let mut chain = Vec::new();
    unsafe {
        let mut dn = 0u32;
        if CM_Locate_DevNodeW(&mut dn, wide(&inst).as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS {
            return Err(format!("device {inst} not found"));
        }
        let mut hub = 0u32;
        let mut grand = 0u32;
        let have_hub = CM_Get_Parent(&mut hub, dn, 0) == CR_SUCCESS;
        if have_hub {
            chain.extend(id_of(hub));
        }
        chain.push(inst.clone());
        if have_hub && CM_Get_Parent(&mut grand, hub, 0) == CR_SUCCESS {
            chain.extend(id_of(grand).filter(|id| id.starts_with("USB\\")));
        }
    }
    let mut errors = Vec::new();
    for id in chain {
        match pnputil_restart(&id) {
            Ok(()) => return Ok(id),
            Err(e) => errors.push(format!("{id}: {e}")),
        }
    }
    Err(errors.join("; "))
}

/// Poke the wake controller, the same way the vendor app / Python driver wakes a sleeping screen.
pub fn wake_screen() {
    let present = present_ports();
    for (_, p) in ports_for("VID_1A86&PID_CA88").into_iter().filter(|(_, p)| present.contains(p)) {
        for _ in 0..3 {
            drop(Serial::open(&p));
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Protocol

/// Backlight % to the 0-255 level the screen takes.
fn level(pct: u8) -> u8 {
    (pct.min(100) as u32 * 255 / 100) as u8
}

/// Pad a message to a multiple of 250 bytes, like the reference implementation.
fn padded(mut v: Vec<u8>, byte: u8) -> Vec<u8> {
    let r = v.len() % 250;
    if r != 0 {
        v.resize(v.len() + 250 - r, byte);
    }
    v
}

/// Inserts a 0x00 after every 249 payload bytes (the device's framing), streaming to the port.
struct Framer<'a> {
    s: &'a mut Serial,
    buf: Vec<u8>,
    in_chunk: usize,
    total: usize,
}

impl<'a> Framer<'a> {
    fn new(s: &'a mut Serial) -> Self {
        Framer { s, buf: Vec::with_capacity(64 * 1024), in_chunk: 0, total: 0 }
    }
    fn push(&mut self, bytes: &[u8]) -> io::Result<()> {
        for &b in bytes {
            if self.in_chunk == 249 {
                self.buf.push(0);
                self.total += 1;
                self.in_chunk = 0;
            }
            self.buf.push(b);
            self.total += 1;
            self.in_chunk += 1;
        }
        if self.buf.len() >= 60 * 1024 {
            self.s.write_all(&self.buf)?;
            self.buf.clear();
        }
        Ok(())
    }
    fn finish(mut self, trailer: &[u8]) -> io::Result<()> {
        self.buf.extend_from_slice(trailer);
        self.total += trailer.len();
        let r = self.total % 250;
        if r != 0 {
            self.buf.resize(self.buf.len() + 250 - r, 0);
        }
        self.s.write_all(&self.buf)
    }
}

pub struct Lcd {
    s: Serial,
    count: u32,
    /// Status queries in a row that got no reply (the screen stopped taking updates).
    silent: u32,
    /// Status replies in a row asking for a resend.
    resend: u32,
    /// The last status reply, and how many distinct ones were logged on this connection.
    last_reply: Vec<u8>,
    replies_logged: u32,
    /// Panel mounted upside down relative to the default landscape orientation.
    flip: bool,
    pub port: String,
    pub id: String,
}

impl Lcd {
    /// Connect and store what the screen does at its next power-on: the backlight level (%), and
    /// whether it shows the images on its memory card instead of its built-in logo.
    /// Doesn't turn the backlight up: send a frame first, so whatever the screen shows by itself
    /// (the maker's logo, after a power-on) stays dark.
    pub fn connect(port: &str, flip: bool, startup_brightness: u8, startup_images: bool) -> io::Result<Lcd> {
        let s = Serial::open(port)?;
        let mut lcd = Lcd { s, count: 0, silent: 0, resend: 0, last_reply: Vec::new(), replies_logged: 0, flip, port: port.to_string(), id: String::new() };
        lcd.id = lcd.hello()?;
        lcd.cmd(&[OPTIONS, &[level(startup_brightness), startup_images as u8, 0x00, 0x00, 0x00]].concat(), 0)?; // no HW flip, no sleep
        lcd.cmd(STOP_VIDEO, 0)?;
        lcd.cmd(STOP_MEDIA, 0)?;
        lcd.s.read(1024)?;
        Ok(lcd)
    }

    fn cmd(&mut self, bytes: &[u8], pad: u8) -> io::Result<()> {
        self.s.write_all(&padded(bytes.to_vec(), pad))
    }

    fn hello(&mut self) -> io::Result<String> {
        for _ in 0..5 {
            self.s.purge_input();
            self.cmd(HELLO, 0)?;
            let resp = self.s.read(23)?;
            let id: String = resp.iter().filter(|b| b.is_ascii_graphic()).map(|&b| b as char).collect();
            self.s.purge_input();
            if id.starts_with("chs_") {
                return Ok(id);
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        Err(io::Error::new(io::ErrorKind::InvalidData, "display did not answer HELLO"))
    }

    pub fn set_brightness(&mut self, pct: u8) -> io::Result<()> {
        self.cmd(&[SET_BRIGHTNESS, &[level(pct)]].concat(), 0)
    }

    /// Map a logical pixel row/column origin to the panel: returns (panel_row, logical X) iteration.
    /// Panel rows correspond to logical columns.
    #[inline]
    fn logical_x_for_panel_row(&self, r: usize) -> i32 {
        if self.flip { W - 1 - r as i32 } else { r as i32 }
    }

    #[inline]
    fn logical_y_for_panel_col(&self, c: usize) -> i32 {
        if self.flip { c as i32 } else { H - 1 - c as i32 }
    }

    /// Send a whole frame. `render` draws any logical rectangle; it is called strip by strip
    /// so no full-screen buffer is ever allocated.
    pub fn full_frame(&mut self, mut render: impl FnMut(Rect) -> Canvas) -> io::Result<()> {
        self.cmd(PRE_UPDATE_BITMAP, 0)?;
        self.cmd(START_DISPLAY_BITMAP, 0x2c)?;
        self.cmd(&[DISPLAY_BITMAP_8INCH, &(((PANEL_W * PANEL_W) / 64) as u16).to_be_bytes()].concat(), 0)?;

        const STRIP: i32 = 120;
        let flip = self.flip;
        let mut fr = Framer::new(&mut self.s);
        // Panel rows go 0..1920; each row is one logical column.
        for strip in 0..(W / STRIP) {
            let r0 = (strip * STRIP) as usize;
            // logical columns covered by panel rows r0..r0+STRIP
            let x_lo = if flip { W - (r0 as i32) - STRIP } else { r0 as i32 };
            let cv = render(Rect::new(x_lo, 0, STRIP, H));
            let mut row = Vec::with_capacity(PANEL_W * 4);
            for r in r0..r0 + STRIP as usize {
                let x = if flip { W - 1 - r as i32 } else { r as i32 };
                row.clear();
                for c in 0..PANEL_W {
                    let y = if flip { c as i32 } else { H - 1 - c as i32 };
                    let p = cv.get(x, y);
                    row.extend_from_slice(&[p.2, p.1, p.0, 0xff]);
                }
                fr.push(&row)?;
            }
        }
        fr.finish(&[])?;
        self.s.read(1024)?;
        // A full frame restarts the screen's count of partial updates: number them from 0 again,
        // or it asks for a resend of every one that follows.
        self.count = 0;
        self.query_status()
    }

    /// Ask for the screen's status after an update. A healthy screen always answers; one that has
    /// stopped taking updates may go quiet while writes still succeed, which would leave a frozen
    /// picture, so three silent replies in a row are an error (the caller then reconnects).
    /// Replies are logged when they change, to help diagnose a screen that answers but freezes.
    fn query_status(&mut self) -> io::Result<()> {
        self.cmd(QUERY_STATUS, 0)?;
        let reply = self.s.read(1024)?;
        if reply.is_empty() {
            self.silent += 1;
            if self.silent >= 3 {
                return Err(io::Error::new(io::ErrorKind::TimedOut, "screen stopped answering"));
            }
            return Ok(());
        }
        self.silent = 0;
        // The reply reads like "needReSend:0|renderCnt:0". A screen asking for a resend has
        // probably dropped updates: if it keeps asking, reconnect (which sends a full frame).
        if reply.windows(12).any(|w| w == b"needReSend:1") {
            self.resend += 1;
            if self.resend >= 3 {
                return Err(io::Error::other("screen asked for a resend"));
            }
        } else {
            self.resend = 0;
        }
        if reply != self.last_reply && self.replies_logged < 30 {
            self.replies_logged += 1;
            let text: String = reply.iter().take(96).map(|&b| if b.is_ascii_graphic() || b == b' ' { b as char } else { '.' }).collect();
            crate::log(format!("screen status ({} bytes): {}", reply.len(), text.trim_end_matches('.')));
            self.last_reply = reply;
        }
        Ok(())
    }

    /// Send a partial update for the canvas's rectangle.
    pub fn update(&mut self, cv: &Canvas) -> io::Result<()> {
        let Rect { x, y, w, h } = cv.rect;
        // Panel rows covered (= logical columns), and the panel column where each row starts.
        let row0 = if self.flip { W - x - w } else { x } as usize;
        let col0 = if self.flip { y } else { H - y - h } as usize;

        let mut raw = Vec::with_capacity(w as usize * (5 + h as usize * 4));
        for hh in 0..w as usize {
            let r = row0 + hh;
            let lx = self.logical_x_for_panel_row(r);
            let addr = (r * PANEL_W + col0) as u32;
            raw.extend_from_slice(&addr.to_be_bytes()[1..]);
            raw.extend_from_slice(&(h as u16).to_be_bytes());
            for c in col0..col0 + h as usize {
                let p = cv.get(lx, self.logical_y_for_panel_col(c));
                raw.extend_from_slice(&[p.2, p.1, p.0, 0xff]);
            }
        }

        let size = (raw.len() + 2) as u32;
        let mut header = UPDATE_BITMAP.to_vec();
        header.extend_from_slice(&size.to_be_bytes()[1..]);
        header.extend_from_slice(&[0, 0, 0]);
        header.extend_from_slice(&self.count.to_be_bytes());
        self.cmd(&header, 0)?;

        if raw.len() > 250 {
            let mut fr = Framer::new(&mut self.s);
            fr.push(&raw)?;
            fr.finish(&[0xef, 0x69])?;
        } else {
            raw.extend_from_slice(&[0xef, 0x69]);
            self.cmd(&raw, 0)?;
        }
        self.query_status()?;
        self.count = self.count.wrapping_add(1);
        Ok(())
    }
}
