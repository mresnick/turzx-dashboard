//! LCARS-style theme (`theme = lcars`): the same widgets as the default design, in a frame of
//! rounded elbows and coloured bars, with condensed uppercase text.

use crate::gfx::{Canvas, Font, Fonts, HAlign, Rect, Rgb};
use crate::layout::{text, Id, Kind, Labels, Widget, H, W};

pub const BG: Rgb = (0, 0, 0);
pub const ORANGE: Rgb = (255, 153, 0);
pub const SUN: Rgb = (255, 204, 153);
const LILAC: Rgb = (204, 153, 204);
const VIOLET: Rgb = (204, 153, 255);
const PERI: Rgb = (153, 153, 255);
const RED: Rgb = (204, 102, 102);
const TAN: Rgb = (255, 170, 144);
const ICE: Rgb = (153, 204, 255);
const GRID: Rgb = (52, 38, 56);
const TRACK: Rgb = (42, 32, 48);

/// Section colours: CPU, GPU, memory, time/network.
const COLORS: [Rgb; 4] = [ORANGE, LILAC, PERI, TAN];

// Frame geometry
const M: i32 = 6; // outer margin
const SIDE: i32 = 150; // sidebar width
const BAR: i32 = 34; // top/bottom bar height
const GAP: i32 = 6;
const ELBOW_W: i32 = 300; // how far each elbow reaches along its bar
const ELBOW_H: i32 = 114; // how far each elbow reaches along the sidebar
const R_OUT: i32 = 60;
const R_IN: f32 = 30.0;
const BOTTOM_Y: i32 = H - M - BAR;
const SEG0: i32 = M + ELBOW_W + GAP;
const CAP_X: i32 = 1878;

/// Content columns: CPU, GPU, memory, time/network.
const SECTIONS: [(i32, i32); 4] = [(176, 690), (712, 1226), (1248, 1532), (1554, 1900)];
/// Top bar segments, one over each section.
const TOP_SEGS: [(i32, i32); 4] = [(SEG0, 690), (696, 1226), (1232, 1532), (1538, CAP_X - GAP)];
/// Bottom bar segments (decorative).
const BOTTOM_SEGS: [(i32, i32, Rgb); 5] = [(SEG0, 520, SUN), (526, 1050, ORANGE), (1056, 1180, RED), (1186, 1532, LILAC), (1538, CAP_X - GAP, VIOLET)];
/// Sidebar blocks between the two elbows: (top, bottom, colour, number).
const SIDE_BLOCKS: [(i32, i32, Rgb, &str); 3] = [(126, 198, LILAC, "03-1987"), (204, 276, RED, "04-2412"), (282, 354, ICE, "05-7730")];

const GRAPH_Y: i32 = 262;
const GRAPH_H: i32 = 160;

pub fn widgets(_labels: &Labels) -> Vec<Widget> {
    use Font::*;
    use HAlign::*;
    let mut v = Vec::new();
    for i in 0..2 {
        let (x0, x1) = SECTIONS[i];
        let mx = x0 + 270;
        let ids = if i == 0 {
            [Id::CpuLoad, Id::CpuTemp, Id::CpuClock, Id::CpuGraph]
        } else {
            [Id::GpuLoad, Id::GpuTemp, Id::GpuVram, Id::GpuGraph]
        };
        v.push(text(ids[0], Rect::new(x0 - 2, 64, 260, 120), NarrowLight, 130, COLORS[i], Left));
        v.push(text(ids[1], Rect::new(mx, 98, x1 - mx, 56), Narrow, 52, SUN, Left));
        v.push(text(ids[2], Rect::new(mx, 192, x1 - mx, 50), Narrow, 46, SUN, Left));
        v.push(Widget { id: ids[3], rect: Rect::new(x0, GRAPH_Y, x1 - x0 + 1, GRAPH_H), kind: Kind::Graph { color: COLORS[i], glow: false, effect: false } });
    }
    let (x0, x1) = SECTIONS[2];
    let w = x1 - x0;
    v.push(text(Id::MemPct, Rect::new(x0 - 2, 64, w, 112), NarrowLight, 112, COLORS[2], Left));
    v.push(text(Id::MemUsed, Rect::new(x0, 184, w, 32), Narrow, 30, SUN, Left));
    v.push(Widget { id: Id::MemBar, rect: Rect::new(x0, 226, w + 1, 16), kind: Kind::Bar { color: COLORS[2], segment: 0, effect: false } });
    v.push(text(Id::DiskPct, Rect::new(x0, 300, 150, 54), NarrowLight, 54, SUN, Left));
    v.push(text(Id::DiskFree, Rect::new(x1 - 170, 310, 170, 36), Narrow, 34, SUN, Right));
    v.push(Widget { id: Id::DiskBar, rect: Rect::new(x0, 370, w + 1, 16), kind: Kind::Bar { color: LILAC, segment: 0, effect: false } });
    let (x0, x1) = SECTIONS[3];
    let w = x1 - x0;
    v.push(text(Id::Clock, Rect::new(x0, 60, w, 104), NarrowLight, 108, ORANGE, Center));
    v.push(text(Id::Date, Rect::new(x0, 170, w, 32), Narrow, 30, SUN, Center));
    v.push(text(Id::NetDown, Rect::new(x0, 262, w, 46), Narrow, 46, SUN, Left));
    v.push(text(Id::NetUp, Rect::new(x0, 340, w, 46), Narrow, 46, SUN, Left));
    v.push(text(Id::Ping, Rect::new(x0 + 120, 396, w - 120, 34), Narrow, 32, SUN, Right));
    v
}

/// An elbow: a sidebar piece joined to a bar, with a rounded outer corner and a rounded inner
/// cut. `top` = the top-left elbow, otherwise the bottom-left one.
fn elbow(cv: &mut Canvas, top: bool, c: Rgb) {
    let y = if top { M } else { H - M - ELBOW_H };
    cv.round_rect(Rect::new(M, y, ELBOW_W, ELBOW_H), R_OUT as f32, c, c);
    cv.rect(Rect::new(M + R_OUT, y, ELBOW_W - R_OUT, ELBOW_H), c); // square off the right corners
    let sq_y = if top { y + R_OUT } else { y };
    cv.rect(Rect::new(M, sq_y, SIDE, ELBOW_H - R_OUT), c); // and the corner along the sidebar
    // inner cut: black, with its rounded corner where sidebar meets bar
    let cut_y = if top { M + BAR } else { BOTTOM_Y - 300 };
    cv.round_rect(Rect::new(M + SIDE, cut_y, 400, 300), R_IN, BG, BG);
}

/// Right-hand end of a bar: a half-round cap.
fn cap(cv: &mut Canvas, y: i32, c: Rgb) {
    let r = BAR as f32 / 2.0;
    cv.rect(Rect::new(CAP_X, y, (W - M) - CAP_X - BAR / 2, BAR), c);
    cv.dot((W - M) as f32 - r, y as f32 + r, r, c);
}

pub fn draw_background(cv: &mut Canvas, f: &mut Fonts, labels: &Labels) {
    use Font::*;
    use HAlign::*;
    cv.fill(BG);
    elbow(cv, true, ORANGE);
    elbow(cv, false, PERI);
    let num = |cv: &mut Canvas, f: &mut Fonts, s: &str, bottom: i32| f.label(cv, Narrow, 20, s, (M + SIDE - 10) as f32, (bottom - 26) as f32, BG, 1.0, Right);
    num(cv, f, "01-4447", M + ELBOW_H);
    num(cv, f, "06-0219", H - M - R_OUT / 2 + 8);
    for (y0, y1, c, n) in SIDE_BLOCKS {
        cv.rect(Rect::new(M, y0, SIDE, y1 - y0), c);
        num(cv, f, n, y1);
    }

    // top bar: one segment per section, titled in black
    let titles = [format!("CPU  {}", labels.cpu), format!("GPU  {}", labels.gpu), "Memory".to_string(), "Time  /  Network".to_string()];
    for (i, (x0, x1)) in TOP_SEGS.into_iter().enumerate() {
        cv.rect(Rect::new(x0, M, x1 - x0, BAR), COLORS[i]);
        f.label(cv, Narrow, 24, &titles[i], (x1 - 12) as f32, (M + 3) as f32, BG, 2.0, Right);
    }
    cap(cv, M, ORANGE);
    for (x0, x1, c) in BOTTOM_SEGS {
        cv.rect(Rect::new(x0, BOTTOM_Y, x1 - x0, BAR), c);
    }
    cap(cv, BOTTOM_Y, PERI);

    let label = |cv: &mut Canvas, f: &mut Fonts, s: &str, x: i32, y: i32, c: Rgb, a: HAlign| f.label(cv, Narrow, 22, s, x as f32, y as f32, c, 2.0, a);
    for i in 0..2 {
        let (x0, x1) = SECTIONS[i];
        let mx = x0 + 270;
        label(cv, f, "Utilization", x0, 194, LILAC, Left);
        label(cv, f, "Temperature", mx, 66, LILAC, Left);
        label(cv, f, if i == 0 { "Clock" } else { "VRAM" }, mx, 160, LILAC, Left);
        label(cv, f, "Last 60 sec", x1, 236, LILAC, Right);
        for k in 0..5 {
            let y = GRAPH_Y + (GRAPH_H - 1) * k / 4;
            cv.hline(x0, x1, y, GRID);
        }
    }

    let (x0, x1) = SECTIONS[2];
    cv.rect(Rect::new(x0, 226, x1 - x0 + 1, 16), TRACK);
    label(cv, f, &format!("Storage  {}", labels.disk), x0, 268, LILAC, Left);
    label(cv, f, "Free", x1, 268, LILAC, Right);
    cv.rect(Rect::new(x0, 370, x1 - x0 + 1, 16), TRACK);

    let (x0, x1) = SECTIONS[3];
    cv.round_rect(Rect::new(x0, 212, x1 - x0 + 1, 8), 4.0, TAN, TAN);
    label(cv, f, "Downlink", x0, 234, TAN, Left);
    label(cv, f, "Uplink", x0, 312, LILAC, Left);
    label(cv, f, "Latency", x0, 402, LILAC, Left);
}
