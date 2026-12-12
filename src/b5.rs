//! Babylon 5-style theme (`theme = b5`): an Earthforce-console look. Angular panels with cut
//! corners and fine cyan outlines, amber headers, HUD corner brackets, faint scanlines, glowing
//! graph lines and segmented bars.

use crate::gfx::{Canvas, Font, Fonts, HAlign, Rect, Rgb};
use crate::layout::{text, Id, Kind, Labels, Widget, H, W};

pub const ICE: Rgb = (196, 234, 255); // values
pub const CYAN: Rgb = (92, 182, 228); // secondary values, lines
const BG: Rgb = (3, 7, 12);
const SCAN: Rgb = (6, 12, 20);
const PANEL: Rgb = (6, 15, 26);
const EDGE: Rgb = (44, 116, 160);
const DIM: Rgb = (78, 128, 164); // labels
const AMBER: Rgb = (255, 178, 64);
const GRID: Rgb = (16, 40, 60);
const TRACK: Rgb = (14, 32, 48);

const CUT: f32 = 22.0;
/// Panels: CPU, GPU, memory, time/network.
const PANELS: [(i32, i32); 4] = [(14, 640), (652, 1278), (1290, 1590), (1602, 1906)];
const PANEL_Y: i32 = 46;
const PANEL_B: i32 = 466;
const PAD: i32 = 30;
const GRAPH_Y: i32 = 272;
const GRAPH_H: i32 = 166;

pub fn widgets(_labels: &Labels) -> Vec<Widget> {
    use Font::*;
    use HAlign::*;
    let mut v = Vec::new();
    for i in 0..2 {
        let (x0, x1) = PANELS[i];
        let (lx, mx, rx) = (x0 + PAD, x0 + 330, x1 - PAD);
        let ids = if i == 0 {
            [Id::CpuLoad, Id::CpuTemp, Id::CpuClock, Id::CpuGraph]
        } else {
            [Id::GpuLoad, Id::GpuTemp, Id::GpuVram, Id::GpuGraph]
        };
        v.push(text(ids[0], Rect::new(lx - 2, 92, 290, 118), NarrowLight, 122, ICE, Left));
        v.push(text(ids[1], Rect::new(mx, 120, rx - mx, 50), Narrow, 48, AMBER, Left));
        v.push(text(ids[2], Rect::new(mx, 212, rx - mx, 44), Narrow, 42, ICE, Left));
        let line = if i == 0 { CYAN } else { AMBER };
        v.push(Widget { id: ids[3], rect: Rect::new(lx, GRAPH_Y, rx - lx, GRAPH_H), kind: Kind::Graph { color: line, glow: true } });
    }
    let (x0, x1) = PANELS[2];
    let (lx, w) = (x0 + PAD, x1 - x0 - 2 * PAD);
    v.push(text(Id::MemPct, Rect::new(lx - 2, 92, w, 106), NarrowLight, 106, ICE, Left));
    v.push(text(Id::MemUsed, Rect::new(lx, 206, w, 28), Narrow, 26, CYAN, Left));
    v.push(Widget { id: Id::MemBar, rect: Rect::new(lx, 246, w, 14), kind: Kind::Bar { color: CYAN, segment: 9 } });
    v.push(text(Id::DiskPct, Rect::new(lx, 320, 140, 52), NarrowLight, 52, ICE, Left));
    v.push(text(Id::DiskFree, Rect::new(x1 - PAD - 170, 330, 170, 30), Narrow, 28, CYAN, Right));
    v.push(Widget { id: Id::DiskBar, rect: Rect::new(lx, 394, w, 14), kind: Kind::Bar { color: AMBER, segment: 9 } });
    let (x0, x1) = PANELS[3];
    let (lx, w) = (x0 + PAD, x1 - x0 - 2 * PAD);
    v.push(text(Id::Clock, Rect::new(x0, 100, x1 - x0, 100), NarrowLight, 100, ICE, Center));
    v.push(text(Id::Date, Rect::new(x0, 206, x1 - x0, 30), Narrow, 26, CYAN, Center));
    v.push(text(Id::NetDown, Rect::new(lx, 282, w, 44), Narrow, 42, ICE, Left));
    v.push(text(Id::NetUp, Rect::new(lx, 360, w, 44), Narrow, 42, ICE, Left));
    v.push(text(Id::Ping, Rect::new(lx + 110, 418, w - 110, 30), Narrow, 28, AMBER, Right));
    v
}

/// HUD corner brackets around a rectangle.
fn brackets(cv: &mut Canvas, r: Rect, len: i32, c: Rgb) {
    let (x0, y0, x1, y1) = (r.x, r.y, r.x + r.w - 2, r.y + r.h - 2);
    for (x, y, dx, dy) in [(x0, y0, 1, 1), (x1, y0, -1, 1), (x0, y1, 1, -1), (x1, y1, -1, -1)] {
        let hx = if dx > 0 { x } else { x - len + 2 };
        cv.rect(Rect::new(hx, y, len, 2), c);
        let vy = if dy > 0 { y } else { y - len + 2 };
        cv.rect(Rect::new(x, vy, 2, len), c);
    }
}

/// Unlit blocks behind a segmented bar (9 px blocks, 3 px gaps).
fn track(cv: &mut Canvas, x0: i32, y: i32, w: i32, h: i32) {
    let mut x = 0;
    while x + 9 <= w {
        cv.rect(Rect::new(x0 + x, y, 9, h), TRACK);
        x += 12;
    }
}

pub fn draw_background(cv: &mut Canvas, f: &mut Fonts, labels: &Labels) {
    use Font::*;
    use HAlign::*;
    cv.fill(BG);
    // faint scanlines
    for y in (0..H).step_by(3) {
        cv.rect(Rect::new(0, y, W, 1), SCAN);
    }

    // header strip
    f.label(cv, Narrow, 22, "Earthforce  //  Systems Status", 22.0, 10.0, AMBER, 4.0, Left);
    let hx = 22 + f.width(Narrow, 22, "EARTHFORCE  //  SYSTEMS STATUS", 4.0) as i32 + 18;
    cv.rect(Rect::new(hx, 22, 1700 - hx, 2), EDGE);
    cv.rect(Rect::new(1700, 18, 60, 10), AMBER);
    cv.rect(Rect::new(1766, 18, 20, 10), EDGE);
    f.label(cv, Narrow, 18, "EA-2262", (W - 16) as f32, 13.0, DIM, 3.0, Right);

    // panels, each with an amber title and a numbered tag
    let titles = [format!("CPU  //  {}", labels.cpu), format!("GPU  //  {}", labels.gpu), "Memory".to_string(), "Time  //  Comms".to_string()];
    for (i, (x0, x1)) in PANELS.into_iter().enumerate() {
        cv.chamfer_rect(Rect::new(x0, PANEL_Y, x1 - x0, PANEL_B - PANEL_Y), CUT, PANEL, EDGE, 2.0);
        let tx = x0 + PAD + 4;
        f.label(cv, Narrow, 20, &titles[i], tx as f32, (PANEL_Y + 12) as f32, AMBER, 3.0, Left);
        let tw = f.width(Narrow, 20, &titles[i].to_uppercase(), 3.0) as i32;
        let tag = format!("{:02}", i + 1);
        cv.rect(Rect::new(tx + tw + 14, PANEL_Y + 22, (x1 - 60) - (tx + tw + 14), 1), EDGE);
        f.label(cv, Narrow, 18, &tag, (x1 - 24) as f32, (PANEL_Y + 13) as f32, DIM, 2.0, Right);
    }

    let label = |cv: &mut Canvas, f: &mut Fonts, s: &str, x: i32, y: i32, a: HAlign| f.label(cv, Narrow, 18, s, x as f32, y as f32, DIM, 3.0, a);
    for i in 0..2 {
        let (x0, x1) = PANELS[i];
        let (lx, mx, rx) = (x0 + PAD, x0 + 330, x1 - PAD);
        label(cv, f, "Utilization", lx, 216, Left);
        label(cv, f, "Temperature", mx, 94, Left);
        label(cv, f, if i == 0 { "Clock" } else { "VRAM" }, mx, 186, Left);
        label(cv, f, "T-60 s", rx - 22, 252, Right);
        for k in 1..4 {
            cv.hline(lx, rx, GRAPH_Y + GRAPH_H * k / 4, GRID);
        }
        // tick marks along the bottom, one every 10 s
        for k in 0..=6 {
            let gx = lx + (rx - lx - 2) * k / 6;
            cv.rect(Rect::new(gx, GRAPH_Y + GRAPH_H - 8, 2, 8), EDGE);
        }
        brackets(cv, Rect::new(lx - 6, GRAPH_Y - 6, rx - lx + 12, GRAPH_H + 12), 16, CYAN);
    }

    let (x0, x1) = PANELS[2];
    let (lx, rx) = (x0 + PAD, x1 - PAD);
    track(cv, lx, 246, rx - lx, 14);
    label(cv, f, &format!("Storage  {}", labels.disk), lx, 290, Left);
    label(cv, f, "Free", rx, 290, Right);
    track(cv, lx, 394, rx - lx, 14);

    let (x0, x1) = PANELS[3];
    let (lx, rx) = (x0 + PAD, x1 - PAD);
    cv.rect(Rect::new(lx, 244, rx - lx, 1), EDGE);
    label(cv, f, "Downlink", lx, 256, Left);
    label(cv, f, "Uplink", lx, 334, Left);
    label(cv, f, "Latency", lx, 422, Left);
}
