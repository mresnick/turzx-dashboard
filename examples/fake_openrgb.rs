//! A stand-in OpenRGB SDK server for testing the dashboard's colour following without touching
//! the real lighting. It serves one device whose LEDs all show a colour that changes over time.
//!
//!   cargo run --example fake_openrgb -- 6799 ff0000:20 00ff00:20 rainbow:20
//!
//! Each step is colour:seconds; "rainbow" spreads every hue across the LEDs. Loops forever.

use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Instant;

fn string(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as u16 + 1).to_le_bytes());
    out.extend_from_slice(s.as_bytes());
    out.push(0);
}

fn device(colors: &[[u8; 3]]) -> Vec<u8> {
    let mut d = Vec::new();
    d.extend_from_slice(&0i32.to_le_bytes()); // type
    string(&mut d, "Fake LEDs");
    string(&mut d, "Test"); // vendor
    for s in ["fake device", "1", "", "test"] {
        string(&mut d, s);
    }
    d.extend_from_slice(&0u16.to_le_bytes()); // modes
    d.extend_from_slice(&0i32.to_le_bytes()); // active mode
    d.extend_from_slice(&0u16.to_le_bytes()); // zones
    d.extend_from_slice(&0u16.to_le_bytes()); // LEDs
    d.extend_from_slice(&(colors.len() as u16).to_le_bytes());
    for c in colors {
        d.extend_from_slice(&[c[0], c[1], c[2], 0]);
    }
    let mut out = ((d.len() + 4) as u32).to_le_bytes().to_vec();
    out.extend(d);
    out
}

fn hue(h: f32) -> [u8; 3] {
    let x = |n: f32| {
        let k = (n + h / 60.0) % 6.0;
        (255.0 * (1.0 - (k.min(4.0 - k).clamp(0.0, 1.0)))) as u8
    };
    [x(5.0), x(3.0), x(1.0)]
}

fn colors_now(steps: &[(String, u64)], start: Instant) -> Vec<[u8; 3]> {
    let total: u64 = steps.iter().map(|s| s.1).sum();
    let mut t = start.elapsed().as_secs() % total.max(1);
    for (c, secs) in steps {
        if t < *secs {
            if c == "rainbow" {
                return (0..72).map(|i| hue(i as f32 * 5.0)).collect();
            }
            let n = u32::from_str_radix(c, 16).unwrap_or(0);
            return vec![[(n >> 16) as u8, (n >> 8) as u8, n as u8]; 40];
        }
        t -= secs;
    }
    vec![]
}

fn serve(mut s: TcpStream, steps: Vec<(String, u64)>, start: Instant) -> std::io::Result<()> {
    loop {
        let mut h = [0u8; 16];
        s.read_exact(&mut h)?;
        let id = u32::from_le_bytes(h[8..12].try_into().unwrap());
        let mut data = vec![0u8; u32::from_le_bytes(h[12..16].try_into().unwrap()) as usize];
        s.read_exact(&mut data)?;
        let reply = match id {
            0 => Some(1u32.to_le_bytes().to_vec()),
            1 => Some(device(&colors_now(&steps, start))),
            40 => Some(4u32.to_le_bytes().to_vec()),
            _ => None,
        };
        if let Some(r) = reply {
            let mut p = b"ORGB".to_vec();
            p.extend_from_slice(&h[4..12]);
            p.extend_from_slice(&(r.len() as u32).to_le_bytes());
            p.extend(r);
            s.write_all(&p)?;
        }
    }
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let port = args.first().cloned().unwrap_or_else(|| "6799".into());
    let steps: Vec<(String, u64)> = args
        .iter()
        .skip(1)
        .filter_map(|a| a.split_once(':').map(|(c, s)| (c.to_string(), s.parse().unwrap_or(20))))
        .collect();
    let l = TcpListener::bind(format!("127.0.0.1:{port}")).expect("bind");
    println!("fake OpenRGB on 127.0.0.1:{port}");
    let start = Instant::now();
    for s in l.incoming().flatten() {
        let steps = steps.clone();
        std::thread::spawn(move || serve(s, steps, start));
    }
}
