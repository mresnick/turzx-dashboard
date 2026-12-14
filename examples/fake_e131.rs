//! Stream a moving test effect to the dashboard the way OpenRGB streams to an E1.31 device:
//! a rainbow wave travelling across a 32 x 8 grid.
//!
//!   cargo run --example fake_e131 -- 127.0.0.2:5568 4 30
//!
//! Arguments: address, first universe, frames per second.

use std::net::UdpSocket;
use std::time::{Duration, Instant};

const COLS: usize = 32;
const ROWS: usize = 8;

fn hue(h: f32) -> [u8; 3] {
    let x = |n: f32| {
        let k = (n + h.rem_euclid(360.0) / 60.0) % 6.0;
        (255.0 * (1.0 - k.min(4.0 - k).clamp(0.0, 1.0))) as u8
    };
    [x(5.0), x(3.0), x(1.0)]
}

fn packet(universe: u16, seq: u8, data: &[u8]) -> Vec<u8> {
    let mut p = vec![0u8; 126 + data.len()];
    let total = p.len();
    let len = |n: usize| (0x7000 | n as u16).to_be_bytes();
    p[0..2].copy_from_slice(&0x10u16.to_be_bytes());
    p[4..16].copy_from_slice(b"ASC-E1.17\0\0\0");
    p[16..18].copy_from_slice(&len(total - 16));
    p[18..22].copy_from_slice(&4u32.to_be_bytes());
    p[38..40].copy_from_slice(&len(total - 38));
    p[40..44].copy_from_slice(&2u32.to_be_bytes());
    p[44..54].copy_from_slice(b"fake_e131\0");
    p[108] = 100;
    p[111] = seq;
    p[113..115].copy_from_slice(&universe.to_be_bytes());
    p[115..117].copy_from_slice(&len(total - 115));
    p[117] = 2;
    p[118] = 0xa1;
    p[121..123].copy_from_slice(&1u16.to_be_bytes());
    p[123..125].copy_from_slice(&((data.len() + 1) as u16).to_be_bytes());
    p[126..].copy_from_slice(data);
    p
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let addr = args.first().cloned().unwrap_or_else(|| "127.0.0.2:5568".into());
    let universe: u16 = args.get(1).and_then(|s| s.parse().ok()).unwrap_or(4);
    let fps: u64 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(30);
    let sock = UdpSocket::bind("127.0.0.1:0").expect("bind");
    let start = Instant::now();
    let mut seq = 0u8;
    println!("sending a test effect to {addr}, universes from {universe}, {fps} fps");
    loop {
        let t = start.elapsed().as_secs_f32();
        let mut ch = Vec::with_capacity(COLS * ROWS * 3);
        for r in 0..ROWS {
            for c in 0..COLS {
                // a wave sweeping left to right, tilted a little
                ch.extend_from_slice(&hue(c as f32 * 8.0 + r as f32 * 6.0 - t * 60.0));
            }
        }
        // 510 channels per universe, as the dashboard's device is set up in OpenRGB
        for (i, part) in ch.chunks(510).enumerate() {
            let _ = sock.send_to(&packet(universe + i as u16, seq, part), &addr);
        }
        seq = seq.wrapping_add(1);
        std::thread::sleep(Duration::from_millis(1000 / fps.max(1)));
    }
}
