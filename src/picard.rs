//! Picard-era LCARS (`theme = picard`): the greyer, slimmer 25th-century look. Palette and
//! proportions follow TheLCARS.com's Picard theme: grey frame and bars, light-grey buttons with
//! black text, dark slate panels, pale orange-red headings, blue and orange-red accents.
//! Graph lines glow softly and bars are segmented.

use crate::gfx::{Canvas, Font, Fonts, HAlign, Rect, Rgb};
use crate::layout::{text, Id, Kind, Labels, Widget, H, W};

// TheLCARS.com Picard palette
pub const ICE: Rgb = (243, 244, 247); // starlight: values
pub const SKY: Rgb = (158, 165, 186); // light gray: secondary values, buttons
const BG: Rgb = (0, 0, 0);
const DEEP: Rgb = (109, 116, 140); // primary gray: frame
const STEEL: Rgb = (82, 89, 110); // medium-dark gray
const SLATE: Rgb = (210, 213, 223); // ghost gray
const AMBER: Rgb = (255, 151, 123); // pale orange-red: headings, accents
const EMBER: Rgb = (231, 68, 42); // orange-red
const HOT: Rgb = (255, 103, 83); // light orange-red: highlighted values
const BLUE: Rgb = (55, 166, 209);
const BRIGHT_BLUE: Rgb = (65, 196, 247);
const PANEL: Rgb = (30, 35, 47); // a shade under dark gray #2f3749, so text stands out
const EDGE: Rgb = PANEL;
const GRID: Rgb = (50, 57, 75);
const TRACK: Rgb = (47, 55, 73);

// Frame geometry: a slimmer version of the classic frame
const M: i32 = 8;
const SIDE: i32 = 90; // sidebar width
const BAR: i32 = 16; // top/bottom bar height
const GAP: i32 = 4;
const ELBOW_W: i32 = 190;
const ELBOW_H: i32 = 80;
const R_OUT: i32 = 40;
const R_IN: f32 = 14.0;
const BOTTOM_Y: i32 = H - M - BAR;
const CAP_X: i32 = W - M - 24;

/// Glass panels: CPU, GPU, memory, time/network.
const PANELS: [(i32, i32); 4] = [(114, 662), (676, 1224), (1238, 1550), (1564, 1912)];
const PANEL_Y: i32 = 34;
const PANEL_B: i32 = 446;
const PAD: i32 = 20;

/// Sidebar blocks between the elbows: (top, bottom, colour, number).
const SIDE_BLOCKS: [(i32, i32, Rgb, &str); 4] = [(92, 172, SKY, "47-112"), (176, 226, EMBER, "2401"), (230, 318, SLATE, "06-3390"), (322, 388, STEEL, "09")];

const GRAPH_Y: i32 = 244;
const GRAPH_H: i32 = 180;

pub fn widgets(_labels: &Labels) -> Vec<Widget> {
    use Font::*;
    use HAlign::*;
    let mut v = Vec::new();
    for i in 0..2 {
        let (x0, x1) = PANELS[i];
        let lx = x0 + PAD;
        let mx = x0 + 300;
        let ids = if i == 0 {
            [Id::CpuLoad, Id::CpuTemp, Id::CpuClock, Id::CpuGraph]
        } else {
            [Id::GpuLoad, Id::GpuTemp, Id::GpuVram, Id::GpuGraph]
        };
        let line = if i == 0 { BRIGHT_BLUE } else { AMBER };
        v.push(text(ids[0], Rect::new(lx - 2, 58, 270, 116), NarrowLight, 124, ICE, Left));
        v.push(text(ids[1], Rect::new(mx, 86, x1 - PAD - mx, 50), Narrow, 48, HOT, Left));
        v.push(text(ids[2], Rect::new(mx, 176, x1 - PAD - mx, 44), Narrow, 42, ICE, Left));
        v.push(Widget { id: ids[3], rect: Rect::new(lx, GRAPH_Y, x1 - x0 - 2 * PAD, GRAPH_H), kind: Kind::Graph { color: line, glow: true, effect: false } });
    }
    let (x0, x1) = PANELS[2];
    let (lx, w) = (x0 + PAD, x1 - x0 - 2 * PAD);
    v.push(text(Id::MemPct, Rect::new(lx - 2, 58, w, 106), NarrowLight, 106, ICE, Left));
    v.push(text(Id::MemUsed, Rect::new(lx, 176, w, 28), Narrow, 26, SKY, Left));
    v.push(Widget { id: Id::MemBar, rect: Rect::new(lx, 216, w, 16), kind: Kind::Bar { color: BLUE, segment: 9, effect: false } });
    v.push(text(Id::DiskPct, Rect::new(lx, 300, 140, 52), NarrowLight, 52, ICE, Left));
    v.push(text(Id::DiskFree, Rect::new(x1 - PAD - 170, 310, 170, 32), Narrow, 30, SKY, Right));
    v.push(Widget { id: Id::DiskBar, rect: Rect::new(lx, 372, w, 16), kind: Kind::Bar { color: AMBER, segment: 9, effect: false } });
    let (x0, x1) = PANELS[3];
    let (lx, w) = (x0 + PAD, x1 - x0 - 2 * PAD);
    v.push(text(Id::Clock, Rect::new(x0, 56, x1 - x0, 104), NarrowLight, 108, ICE, Center));
    v.push(text(Id::Date, Rect::new(x0, 170, x1 - x0, 30), Narrow, 28, SKY, Center));
    v.push(text(Id::NetDown, Rect::new(lx, 258, w, 44), Narrow, 44, ICE, Left));
    v.push(text(Id::NetUp, Rect::new(lx, 338, w, 44), Narrow, 44, ICE, Left));
    v.push(text(Id::Ping, Rect::new(lx + 110, 398, w - 110, 32), Narrow, 30, HOT, Right));
    v
}

/// A slim elbow: sidebar piece joined to a bar, rounded outer corner, rounded inner cut.
fn elbow(cv: &mut Canvas, top: bool, c: Rgb) {
    let y = if top { M } else { H - M - ELBOW_H };
    cv.round_rect(Rect::new(M, y, ELBOW_W, ELBOW_H), R_OUT as f32, c, c);
    cv.rect(Rect::new(M + R_OUT, y, ELBOW_W - R_OUT, ELBOW_H), c);
    cv.rect(Rect::new(M, if top { y + R_OUT } else { y }, SIDE, ELBOW_H - R_OUT), c);
    let cut_y = if top { M + BAR } else { BOTTOM_Y - 200 };
    cv.round_rect(Rect::new(M + SIDE, cut_y, 200, 200), R_IN, BG, BG);
}

fn cap(cv: &mut Canvas, y: i32, c: Rgb) {
    let r = BAR as f32 / 2.0;
    cv.rect(Rect::new(CAP_X, y, (W - M) - CAP_X - BAR / 2, BAR), c);
    cv.dot((W - M) as f32 - r, y as f32 + r, r, c);
}

pub fn draw_background(cv: &mut Canvas, f: &mut Fonts, labels: &Labels) {
    use Font::*;
    use HAlign::*;
    cv.fill(BG);
    elbow(cv, true, DEEP);
    elbow(cv, false, DEEP);
    for (y0, y1, c, n) in SIDE_BLOCKS {
        cv.rect(Rect::new(M, y0, SIDE, y1 - y0), c);
        f.label(cv, Narrow, 16, n, (M + SIDE - 8) as f32, (y1 - 21) as f32, BG, 1.0, Right);
    }

    // Thin bars; each panel's title sits in a gap in the top bar, above its panel.
    let titles = [format!("CPU  {}", labels.cpu), format!("GPU  {}", labels.gpu), "Memory".to_string(), "Time  /  Network".to_string()];
    let seg_colors = [DEEP, SLATE, STEEL, SKY];
    let mut x = M + ELBOW_W + GAP;
    for (i, (x0, x1)) in PANELS.into_iter().enumerate() {
        let end = if i == 3 { CAP_X - GAP } else { x1 + (PANELS[i + 1].0 - x1) / 2 - GAP / 2 };
        cv.rect(Rect::new(x, M, end - x, BAR), seg_colors[i]);
        let tw = f.width(Narrow, 20, &titles[i].to_uppercase(), 2.0) as i32;
        let tx = x0 + PAD + 10;
        cv.rect(Rect::new(tx - 10, M, tw + 20, BAR), BG);
        f.label(cv, Narrow, 20, &titles[i], tx as f32, (M - 3) as f32, AMBER, 2.0, Left);
        x = end + GAP;
    }
    cap(cv, M, SKY);
    // bottom bar: segments with a few short "status" blocks
    let bottom: [(i32, i32, Rgb); 7] = [
        (M + ELBOW_W + GAP, 520, SLATE),
        (524, 560, EMBER),
        (564, 1100, STEEL),
        (1104, 1124, AMBER),
        (1128, 1560, DEEP),
        (1564, 1600, SKY),
        (1604, CAP_X - GAP, STEEL),
    ];
    for (x0, x1, c) in bottom {
        cv.rect(Rect::new(x0, BOTTOM_Y, x1 - x0, BAR), c);
    }
    cap(cv, BOTTOM_Y, SKY);

    // glass panels
    for (x0, x1) in PANELS {
        cv.round_rect(Rect::new(x0, PANEL_Y, x1 - x0, PANEL_B - PANEL_Y), 14.0, PANEL, EDGE);
    }

    let label = |cv: &mut Canvas, f: &mut Fonts, s: &str, x: i32, y: i32, a: HAlign| f.label(cv, Narrow, 18, s, x as f32, y as f32, SKY, 2.0, a);
    for i in 0..2 {
        let (x0, x1) = PANELS[i];
        let (lx, rx, mx) = (x0 + PAD, x1 - PAD, x0 + 300);
        label(cv, f, "Utilization", lx, 180, Left);
        label(cv, f, "Temperature", mx, 60, Left);
        label(cv, f, if i == 0 { "Clock" } else { "VRAM" }, mx, 150, Left);
        label(cv, f, "60 sec", rx, 220, Right);
        // grid: horizontal quarters plus a vertical line every 10 s
        for k in 0..5 {
            cv.hline(lx, rx, GRAPH_Y + (GRAPH_H - 1) * k / 4, GRID);
        }
        for k in 1..6 {
            let gx = lx + (rx - lx) * k / 6;
            cv.rect(Rect::new(gx, GRAPH_Y, 1, GRAPH_H), GRID);
        }
    }

    let (x0, x1) = PANELS[2];
    let (lx, rx) = (x0 + PAD, x1 - PAD);
    track(cv, lx, 216, rx - lx);
    label(cv, f, &format!("Storage  {}", labels.disk), lx, 266, Left);
    label(cv, f, "Free", rx, 266, Right);
    track(cv, lx, 372, rx - lx);

    let (x0, x1) = PANELS[3];
    let (lx, rx) = (x0 + PAD, x1 - PAD);
    cv.hline(lx, rx, 214, EDGE);
    label(cv, f, "Downlink", lx, 232, Left);
    label(cv, f, "Uplink", lx, 312, Left);
    label(cv, f, "Latency", lx, 404, Left);
}

/// Unlit blocks behind a segmented bar (same 9 px blocks, 3 px gaps).
fn track(cv: &mut Canvas, x0: i32, y: i32, w: i32) {
    let mut x = 0;
    while x + 9 <= w {
        cv.rect(Rect::new(x0 + x, y, 9, 16), TRACK);
        x += 12;
    }
}
