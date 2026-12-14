//! Follow the PC's RGB lighting: read every device's LED colours from an OpenRGB SDK server and
//! turn them into the dashboard's four accent colours.
//!
//! A background thread polls the server about once a second. Each device gets an equal vote
//! (so a device with hundreds of LEDs doesn't drown out the rest), votes go into a hue
//! histogram, and the strongest one or two hues become the palette. When the lighting has no
//! dominant hue (off, white, or a rainbow spread across all colours), there is no palette and
//! the dashboard keeps its configured colours.

use std::io::{self, Read, Write};
use std::net::TcpStream;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::gfx::Rgb;

const REQUEST_CONTROLLER_COUNT: u32 = 0;
const REQUEST_CONTROLLER_DATA: u32 = 1;
const REQUEST_PROTOCOL_VERSION: u32 = 40;
const SET_CLIENT_NAME: u32 = 50;
/// The newest controller-data layout this parser understands.
const PROTOCOL: u32 = 4;

/// One device as the server describes it.
pub struct Device {
    pub name: String,
    pub colors: Vec<Rgb>,
}

pub struct Client {
    s: TcpStream,
    protocol: u32,
}

impl Client {
    pub fn connect(addr: &str) -> io::Result<Client> {
        let sock = addr.parse().map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, format!("bad OpenRGB address {addr}")))?;
        let s = TcpStream::connect_timeout(&sock, Duration::from_secs(2))?;
        s.set_read_timeout(Some(Duration::from_secs(3)))?;
        s.set_write_timeout(Some(Duration::from_secs(3)))?;
        s.set_nodelay(true)?;
        let mut c = Client { s, protocol: 0 };
        c.send(0, REQUEST_PROTOCOL_VERSION, &PROTOCOL.to_le_bytes())?;
        let (_, data) = c.recv(REQUEST_PROTOCOL_VERSION)?;
        let server = data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
        c.protocol = server.min(PROTOCOL);
        c.send(0, SET_CLIENT_NAME, b"turzx-dashboard\0")?;
        Ok(c)
    }

    fn send(&mut self, dev: u32, id: u32, data: &[u8]) -> io::Result<()> {
        let mut p = Vec::with_capacity(16 + data.len());
        p.extend_from_slice(b"ORGB");
        p.extend_from_slice(&dev.to_le_bytes());
        p.extend_from_slice(&id.to_le_bytes());
        p.extend_from_slice(&(data.len() as u32).to_le_bytes());
        p.extend_from_slice(data);
        self.s.write_all(&p)
    }

    /// Read packets until one with id `want` arrives (the server also sends unrequested
    /// "device list updated" notices, which are skipped).
    fn recv(&mut self, want: u32) -> io::Result<(u32, Vec<u8>)> {
        loop {
            let mut h = [0u8; 16];
            self.s.read_exact(&mut h)?;
            if &h[..4] != b"ORGB" {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "not an OpenRGB server"));
            }
            let u = |i: usize| u32::from_le_bytes(h[i..i + 4].try_into().unwrap());
            let (dev, id, len) = (u(4), u(8), u(12) as usize);
            if len > 64 << 20 {
                return Err(io::Error::new(io::ErrorKind::InvalidData, "OpenRGB packet too large"));
            }
            let mut data = vec![0u8; len];
            self.s.read_exact(&mut data)?;
            if id == want {
                return Ok((dev, data));
            }
        }
    }

    pub fn devices(&mut self) -> io::Result<Vec<Device>> {
        self.send(0, REQUEST_CONTROLLER_COUNT, &[])?;
        let (_, data) = self.recv(REQUEST_CONTROLLER_COUNT)?;
        let n = data.get(..4).map(|b| u32::from_le_bytes(b.try_into().unwrap())).unwrap_or(0);
        let mut out = Vec::new();
        for i in 0..n.min(256) {
            self.send(i, REQUEST_CONTROLLER_DATA, &self.protocol.to_le_bytes())?;
            let (_, data) = self.recv(REQUEST_CONTROLLER_DATA)?;
            match parse_device(&data, self.protocol) {
                Some(d) => out.push(d),
                None => return Err(io::Error::new(io::ErrorKind::InvalidData, format!("could not read OpenRGB device {i}"))),
            }
        }
        Ok(out)
    }
}

struct Cursor<'a> {
    b: &'a [u8],
    i: usize,
}

impl Cursor<'_> {
    fn take(&mut self, n: usize) -> Option<&[u8]> {
        let s = self.b.get(self.i..self.i.checked_add(n)?)?;
        self.i += n;
        Some(s)
    }
    fn u16(&mut self) -> Option<usize> {
        self.take(2).map(|b| u16::from_le_bytes([b[0], b[1]]) as usize)
    }
    fn u32(&mut self) -> Option<u32> {
        self.take(4).map(|b| u32::from_le_bytes(b.try_into().unwrap()))
    }
    fn skip(&mut self, n: usize) -> Option<()> {
        self.take(n).map(|_| ())
    }
    fn string(&mut self) -> Option<String> {
        let n = self.u16()?;
        let b = self.take(n)?;
        Some(String::from_utf8_lossy(b).trim_end_matches('\0').to_string())
    }
    fn colors(&mut self) -> Option<Vec<Rgb>> {
        let n = self.u16()?;
        let b = self.take(n * 4)?;
        Some(b.chunks_exact(4).map(|c| (c[0], c[1], c[2])).collect())
    }
}

/// Parse a controller description (OpenRGB SDK protocol versions 0-4).
fn parse_device(b: &[u8], protocol: u32) -> Option<Device> {
    let mut c = Cursor { b, i: 0 };
    c.u32()?; // total size
    c.u32()?; // device type
    let name = c.string()?;
    if protocol >= 1 {
        c.string()?; // vendor
    }
    for _ in 0..4 {
        c.string()?; // description, version, serial, location
    }
    let modes = c.u16()?;
    c.u32()?; // active mode
    for _ in 0..modes {
        c.string()?;
        c.skip(4 * 4)?; // value, flags, speed min/max
        if protocol >= 3 {
            c.skip(4 * 2)?; // brightness min/max
        }
        c.skip(4 * 3)?; // colours min/max, speed
        if protocol >= 3 {
            c.skip(4)?; // brightness
        }
        c.skip(4 * 2)?; // direction, colour mode
        c.colors()?;
    }
    let zones = c.u16()?;
    for _ in 0..zones {
        c.string()?;
        c.skip(4 * 4)?; // type, LEDs min/max/count
        let matrix = c.u16()?;
        c.skip(matrix)?;
        if protocol >= 4 {
            let segments = c.u16()?;
            for _ in 0..segments {
                c.string()?;
                c.skip(4 * 3)?;
            }
        }
    }
    let leds = c.u16()?;
    for _ in 0..leds {
        c.string()?;
        c.skip(4)?;
    }
    let colors = c.colors()?;
    Some(Device { name, colors })
}

// ---------------------------------------------------------------------------------------------
// Colours -> palette

const BINS: usize = 36;

/// (hue 0..360, saturation 0..1, value 0..1)
fn hsv((r, g, b): Rgb) -> (f32, f32, f32) {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    (h, if max == 0.0 { 0.0 } else { d / max }, max)
}

pub fn hsl_to_rgb(h: f32, s: f32, l: f32) -> Rgb {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = h.rem_euclid(360.0) / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    (f(r), f(g), f(b))
}

/// A readable accent on the dark dashboard for a lighting hue.
fn accent(h: f32) -> Rgb {
    hsl_to_rgb(h, 0.9, 0.68)
}

/// The dominant hues of the lighting, strongest first (at most two), or empty when there is
/// none: everything off or white, or colours spread evenly (a rainbow).
pub fn dominant_hues(devices: &[Device]) -> Vec<f32> {
    let mut hist = [0f32; BINS];
    let mut voters = 0;
    for d in devices {
        let mut h = [0f32; BINS];
        let mut total = 0.0;
        for &c in &d.colors {
            let (hue, s, v) = hsv(c);
            let w = s * v;
            if v < 0.08 || w < 0.05 {
                continue;
            }
            h[(hue / (360.0 / BINS as f32)) as usize % BINS] += w;
            total += w;
        }
        if total > 0.0 {
            voters += 1;
            for (a, b) in hist.iter_mut().zip(h) {
                *a += b / total;
            }
        }
    }
    if voters == 0 {
        return Vec::new();
    }
    let total = voters as f32;
    // share of the votes within +-2 bins (+-20 degrees) of bin i
    let window = |hist: &[f32; BINS], i: usize| (0..5).map(|k| hist[(i + BINS + k - 2) % BINS]).sum::<f32>();
    // circular mean hue of that window
    let mean = |hist: &[f32; BINS], i: usize| {
        let (mut x, mut y) = (0f32, 0f32);
        for k in 0..5 {
            let j = (i + BINS + k - 2) % BINS;
            let a = (j as f32 + 0.5) * (360.0 / BINS as f32);
            x += hist[j] * a.to_radians().cos();
            y += hist[j] * a.to_radians().sin();
        }
        y.atan2(x).to_degrees().rem_euclid(360.0)
    };
    let best = |hist: &[f32; BINS]| (0..BINS).max_by(|&a, &b| window(hist, a).total_cmp(&window(hist, b))).unwrap();
    let p1 = best(&hist);
    if window(&hist, p1) / total < 0.3 {
        return Vec::new();
    }
    let mut hues = vec![mean(&hist, p1)];
    let mut rest = hist;
    for k in 0..7 {
        rest[(p1 + BINS + k - 3) % BINS] = 0.0;
    }
    let p2 = best(&rest);
    if window(&rest, p2) / total >= 0.2 {
        hues.push(mean(&rest, p2));
    }
    hues
}

/// Four accents (CPU, GPU, memory, network) from the dominant hues.
pub fn palette(hues: &[f32]) -> Option<[Rgb; 4]> {
    match *hues {
        [] => None,
        [h] => Some([accent(h), accent(h + 30.0), accent(h - 30.0), accent(h + 60.0)]),
        [h1, h2, ..] => Some([accent(h1), accent(h2), accent(h1 + 25.0), accent(h2 + 25.0)]),
    }
}

// ---------------------------------------------------------------------------------------------
// Background polling

/// The latest palette from the lighting; None while there is none (or no server).
pub type Shared = Arc<Mutex<Option<[Rgb; 4]>>>;

pub fn start(addr: String) -> Shared {
    let shared: Shared = Arc::new(Mutex::new(None));
    let out = shared.clone();
    std::thread::spawn(move || {
        let mut client: Option<Client> = None;
        let mut follow = Follow::default();
        let mut changes = 0;
        let mut reported = String::new();
        let mut report = |msg: String| {
            if msg != reported {
                crate::log(&msg);
                reported = msg;
            }
        };
        loop {
            if client.is_none() {
                match Client::connect(&addr) {
                    Ok(c) => client = Some(c),
                    Err(e) => {
                        report(format!("OpenRGB not reachable at {addr} ({e}); using the configured colours"));
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = None;
                        std::thread::sleep(Duration::from_secs(10));
                        continue;
                    }
                }
            }
            match client.as_mut().unwrap().devices() {
                Ok(devs) => {
                    if let Some(hues) = follow.update(dominant_hues(&devs)) {
                        report(if hues.is_empty() {
                            "OpenRGB: lighting has no dominant colour; using the configured colours".to_string()
                        } else {
                            format!("OpenRGB: following the lighting ({} devices)", devs.len())
                        });
                        // a few examples in the log, to show it working; then quiet
                        if changes < 10 {
                            changes += 1;
                            let h: Vec<String> = hues.iter().map(|h| format!("{h:.0}")).collect();
                            crate::log(format!("OpenRGB: lighting hues [{}]", h.join(", ")));
                        }
                        *out.lock().unwrap_or_else(|e| e.into_inner()) = palette(&hues);
                    }
                }
                Err(e) => {
                    report(format!("OpenRGB connection lost ({e}); using the configured colours"));
                    *out.lock().unwrap_or_else(|e| e.into_inner()) = None;
                    client = None;
                    follow = Follow::default();
                    std::thread::sleep(Duration::from_secs(10));
                    continue;
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
    shared
}

/// Decides when the dashboard should take on new hues. Lighting effects animate, so only a
/// change that lasts a few polls is followed: the dashboard is redrawn now and then rather
/// than all the time.
#[derive(Default)]
struct Follow {
    published: Option<Vec<f32>>,
    pending: u32,
}

impl Follow {
    /// Feed one reading; returns the hues to show when they should change.
    fn update(&mut self, mut hues: Vec<f32>) -> Option<Vec<f32>> {
        let Some(published) = &self.published else {
            self.published = Some(hues.clone());
            return Some(hues);
        };
        // keep each accent on the hue it already follows when two swap strength
        if let ([a, b], [pa, _]) = (hues.as_slice(), published.as_slice()) {
            if hue_diff(*b, *pa) < hue_diff(*a, *pa) {
                hues.swap(0, 1);
            }
        }
        let changed = hues.len() != published.len() || hues.iter().zip(published).any(|(a, b)| hue_diff(*a, *b) > 15.0);
        self.pending = if changed { self.pending + 1 } else { 0 };
        if self.pending < 3 {
            return None;
        }
        self.pending = 0;
        self.published = Some(hues.clone());
        Some(hues)
    }
}

/// Distance between two hues in degrees (0..=180).
fn hue_diff(a: f32, b: f32) -> f32 {
    let d = (a - b).rem_euclid(360.0);
    d.min(360.0 - d)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dev(colors: Vec<Rgb>) -> Device {
        Device { name: String::new(), colors }
    }

    #[test]
    fn single_colour() {
        let h = dominant_hues(&[dev(vec![(255, 0, 0); 20]), dev(vec![(250, 10, 0); 5])]);
        assert_eq!(h.len(), 1);
        assert!(h[0] < 15.0 || h[0] > 345.0, "{h:?}");
    }

    #[test]
    fn two_colours() {
        let h = dominant_hues(&[dev(vec![(0, 0, 255); 10]), dev(vec![(255, 0, 255); 10])]);
        assert_eq!(h.len(), 2, "{h:?}");
    }

    #[test]
    fn follows_lasting_changes_only() {
        let mut f = Follow::default();
        assert_eq!(f.update(vec![270.0, 200.0]), Some(vec![270.0, 200.0]));
        // small drift and a brief flicker are ignored
        assert_eq!(f.update(vec![275.0, 190.0]), None);
        assert_eq!(f.update(vec![120.0]), None);
        assert_eq!(f.update(vec![272.0, 205.0]), None);
        // the same two colours with their order swapped are not a change
        for _ in 0..5 {
            assert_eq!(f.update(vec![200.0, 270.0]), None);
        }
        // a lasting change (lighting switched to red) is followed on the third reading
        assert_eq!(f.update(vec![0.0]), None);
        assert_eq!(f.update(vec![2.0]), None);
        assert_eq!(f.update(vec![1.0]), Some(vec![1.0]));
        // lights off
        for _ in 0..2 {
            assert_eq!(f.update(vec![]), None);
        }
        assert_eq!(f.update(vec![]), Some(vec![]));
    }

    #[test]
    fn rainbow_and_off_have_no_palette() {
        let rainbow: Vec<Rgb> = (0..360).step_by(5).map(|h| hsl_to_rgb(h as f32, 1.0, 0.5)).collect();
        assert!(dominant_hues(&[dev(rainbow)]).is_empty());
        assert!(dominant_hues(&[dev(vec![(0, 0, 0); 30]), dev(vec![(255, 255, 255); 30])]).is_empty());
    }
}
