//! Let the dashboard take part in OpenRGB's lighting effects as if it were one more RGB device.
//!
//! OpenRGB streams colours to E1.31 (sACN) devices over UDP. Set up an E1.31 device in OpenRGB
//! with 256 LEDs (a 32 x 8 grid, row by row from the top left) sent to this program's address,
//! and place it where the screen sits in the case in the Visual Map plugin: effects then flow
//! across the screen with the rest of the case. The accents are drawn from that grid, each pixel
//! taking the effect's colour at its own place on the screen (see `Field`).

use std::net::UdpSocket;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::gfx::Rgb;

/// The grid of "LEDs" the screen is divided into.
pub const COLS: usize = 32;
pub const ROWS: usize = 8;
const LEDS: usize = COLS * ROWS;

/// Frames older than this mean the effect stopped (or OpenRGB went away).
const STALE: Duration = Duration::from_secs(3);

struct Frame {
    leds: [Rgb; LEDS],
    seq: u64,
    at: Option<Instant>,
}

pub struct Receiver {
    frame: Mutex<Frame>,
}

impl Receiver {
    /// Listen on `addr` (ip:port, port defaulting to 5568) for universes starting at `universe`.
    pub fn start(addr: &str, universe: u16) -> std::io::Result<Arc<Receiver>> {
        let addr = if addr.contains(':') { addr.to_string() } else { format!("{addr}:5568") };
        let sock = UdpSocket::bind(&addr)?;
        let rx = Arc::new(Receiver { frame: Mutex::new(Frame { leds: [(0, 0, 0); LEDS], seq: 0, at: None }) });
        let me = rx.clone();
        std::thread::Builder::new()
            .name("e131".into())
            .spawn(move || {
                let mut buf = [0u8; 1144];
                // channels per universe, as the sender splits them (learnt from the first universe)
                let mut stride = 0usize;
                loop {
                    let Ok(n) = sock.recv(&mut buf) else {
                        std::thread::sleep(Duration::from_millis(100));
                        continue;
                    };
                    let Some((u, data)) = parse(&buf[..n]) else { continue };
                    if u < universe {
                        continue;
                    }
                    if u == universe {
                        stride = data.len();
                    }
                    if stride == 0 {
                        continue;
                    }
                    // channels run on from one universe to the next
                    let first = (u - universe) as usize * stride;
                    let mut f = me.frame.lock().unwrap_or_else(|e| e.into_inner());
                    for (i, &v) in data.iter().enumerate() {
                        let ch = first + i;
                        let led = ch / 3;
                        if led >= LEDS {
                            break;
                        }
                        let p = &mut f.leds[led];
                        match ch % 3 {
                            0 => p.0 = v,
                            1 => p.1 = v,
                            _ => p.2 = v,
                        }
                    }
                    f.seq += 1;
                    f.at = Some(Instant::now());
                }
            })?;
        Ok(rx)
    }

    /// The latest effect colours, or None when nothing has arrived lately.
    pub fn field(&self) -> Option<(u64, Field)> {
        let f = self.frame.lock().unwrap_or_else(|e| e.into_inner());
        if f.at?.elapsed() > STALE {
            return None;
        }
        Some((f.seq, Field::new(&f.leds)))
    }
}

/// The DMX data of an E1.31 data packet: (universe, channel values). None for anything else,
/// including a stream's "terminated" notice.
fn parse(b: &[u8]) -> Option<(u16, &[u8])> {
    if b.len() < 126 || &b[4..16] != b"ASC-E1.17\0\0\0" {
        return None;
    }
    let u32_at = |i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    // root vector: data; framing vector: DMP; options: not "stream terminated"; start code 0
    if u32_at(18) != 4 || u32_at(40) != 2 || b[112] & 0x40 != 0 || b[117] != 2 || b[125] != 0 {
        return None;
    }
    let universe = u16::from_be_bytes([b[113], b[114]]);
    let count = u16::from_be_bytes([b[123], b[124]]) as usize; // includes the start code
    let end = (125 + count).min(b.len());
    Some((universe, &b[126..end]))
}

/// The effect's colours spread over the screen, made bright enough to read on the dark
/// background: each LED keeps its hue and saturation at a fixed lightness, like the accents.
pub struct Field {
    leds: [(f32, f32, f32); LEDS],
}

impl Field {
    pub fn new(leds: &[Rgb; LEDS]) -> Field {
        let mut out = [(0.0, 0.0, 0.0); LEDS];
        for (o, &c) in out.iter_mut().zip(leds) {
            let (r, g, b) = readable(c);
            *o = (r as f32, g as f32, b as f32);
        }
        Field { leds: out }
    }

    /// The colour at logical screen pixel (x, y), blended smoothly between neighbouring LEDs.
    #[inline]
    pub fn at(&self, x: i32, y: i32) -> Rgb {
        let fx = ((x as f32 + 0.5) * COLS as f32 / crate::layout::W as f32 - 0.5).clamp(0.0, (COLS - 1) as f32);
        let fy = ((y as f32 + 0.5) * ROWS as f32 / crate::layout::H as f32 - 0.5).clamp(0.0, (ROWS - 1) as f32);
        let (x0, y0) = (fx as usize, fy as usize);
        let (x1, y1) = ((x0 + 1).min(COLS - 1), (y0 + 1).min(ROWS - 1));
        let (tx, ty) = (fx - x0 as f32, fy - y0 as f32);
        let l = |c: usize, r: usize| self.leds[r * COLS + c];
        let mix = |a: (f32, f32, f32), b: (f32, f32, f32), t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t, a.2 + (b.2 - a.2) * t);
        let top = mix(l(x0, y0), l(x1, y0), tx);
        let bot = mix(l(x0, y1), l(x1, y1), tx);
        let c = mix(top, bot, ty);
        (c.0 as u8, c.1 as u8, c.2 as u8)
    }
}

/// An LED colour as a readable accent: same hue, saturation kept, fixed lightness. Unlit LEDs
/// give a neutral grey.
fn readable((r, g, b): Rgb) -> Rgb {
    let (r, g, b) = (r as f32 / 255.0, g as f32 / 255.0, b as f32 / 255.0);
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    if max < 0.04 {
        return (150, 156, 166);
    }
    let h = if d == 0.0 {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = d / max;
    crate::openrgb::hsl_to_rgb(h, 0.9 * s, 0.68)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn packet(universe: u16, data: &[u8]) -> Vec<u8> {
        let mut p = vec![0u8; 126 + data.len()];
        p[0..2].copy_from_slice(&0x10u16.to_be_bytes());
        p[4..16].copy_from_slice(b"ASC-E1.17\0\0\0");
        p[18..22].copy_from_slice(&4u32.to_be_bytes());
        p[40..44].copy_from_slice(&2u32.to_be_bytes());
        p[113..115].copy_from_slice(&universe.to_be_bytes());
        p[117] = 2;
        p[123..125].copy_from_slice(&((data.len() + 1) as u16).to_be_bytes());
        p[126..].copy_from_slice(data);
        p
    }

    #[test]
    fn parses_data_packets() {
        let p = packet(4, &[1, 2, 3]);
        assert_eq!(parse(&p), Some((4, &[1u8, 2, 3][..])));
        let mut t = packet(4, &[1, 2, 3]);
        t[112] = 0x40; // stream terminated
        assert_eq!(parse(&t), None);
    }

    #[test]
    fn field_is_smooth_and_readable() {
        let mut leds = [(0, 0, 0); LEDS];
        for r in 0..ROWS {
            for c in 0..COLS {
                leds[r * COLS + c] = if c < COLS / 2 { (200, 0, 0) } else { (0, 0, 200) };
            }
        }
        let f = Field::new(&leds);
        let left = f.at(10, 240);
        let right = f.at(1910, 240);
        let mid = f.at(960, 240);
        assert!(left.0 > 200 && left.2 < 150, "{left:?}");
        assert!(right.2 > 200 && right.0 < 150, "{right:?}");
        // halfway between a red and a blue LED: a blend of both
        assert!(mid.0 > 120 && mid.2 > 120, "{mid:?}");
    }
}
