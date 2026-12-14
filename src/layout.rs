//! The dashboard design: background (cards + static labels) and live widgets.
//! Coordinates are logical landscape pixels (1920x480), ported from the original Python theme.

use crate::gfx::{Canvas, Font, Fonts, HAlign, Rect, Rgb};

pub const W: i32 = 1920;
pub const H: i32 = 480;

const BG: Rgb = (10, 12, 15);
const CARD: Rgb = (18, 21, 26);
const CARD_EDGE: Rgb = (30, 34, 41);
const GRID: Rgb = (28, 32, 39);
const TRACK: Rgb = (34, 39, 47);
const LABEL: Rgb = (122, 130, 142);
const VALUE: Rgb = (236, 239, 243);
const SUB: Rgb = (170, 177, 188);
/// Default accent colours: CPU, GPU, memory, network.
pub const ACCENTS: [Rgb; 4] = [(90, 200, 250), (126, 231, 135), (195, 166, 255), (255, 184, 107)];

const TOP: i32 = 20;
const BOTTOM: i32 = 460;
const CARDS: [(i32, i32); 4] = [(20, 640), (656, 1276), (1292, 1612), (1628, 1900)];

/// Graph points: one per second, covering the last 60 s. The graph is drawn one second behind
/// real time so it can scroll smoothly between samples: it only ever interpolates between two
/// real readings. Two extra points fill the edges while scrolling.
pub const HISTORY: usize = 60;
pub const GRAPH_POINTS: usize = HISTORY + 2;

/// The configurable parts of the design: header names and accent colours.
pub struct Labels {
    pub cpu: String,
    pub gpu: String,
    pub disk: String,
    /// CPU, GPU, memory, network (default theme)
    pub accent: [Rgb; 4],
    pub theme: Theme,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    /// Rounded cards (layout.rs)
    Default,
    /// Classic LCARS frame (lcars.rs)
    Lcars,
    /// Slim 25th-century LCARS with glass panels (picard.rs)
    Picard,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Id {
    CpuLoad,
    CpuTemp,
    CpuClock,
    CpuGraph,
    GpuLoad,
    GpuTemp,
    GpuVram,
    GpuGraph,
    MemPct,
    MemUsed,
    MemBar,
    DiskPct,
    DiskFree,
    DiskBar,
    Clock,
    Date,
    NetDown,
    NetUp,
    Ping,
}

pub enum Kind {
    Text { font: Font, size: u32, color: Rgb, align: HAlign },
    /// `glow`: a soft halo under the line. `effect`: drawn in the lighting effect's colours
    /// while one is being followed (see e131.rs).
    Graph { color: Rgb, glow: bool, effect: bool },
    /// `segment`: if > 0, the fill is cut into blocks this many pixels wide.
    Bar { color: Rgb, segment: i32, effect: bool },
}

pub struct Widget {
    pub id: Id,
    pub rect: Rect,
    pub kind: Kind,
}

#[derive(Clone, PartialEq, Debug)]
pub enum Value {
    Text(String),
    /// Oldest first; NaN = no sample yet.
    Graph(Vec<f32>),
    /// 0..=100
    Bar(f32),
}

pub(crate) const fn text(id: Id, rect: Rect, font: Font, size: u32, color: Rgb, align: HAlign) -> Widget {
    Widget { id, rect, kind: Kind::Text { font, size, color, align } }
}

pub fn widgets(labels: &Labels) -> Vec<Widget> {
    match labels.theme {
        Theme::Default => default_widgets(labels),
        Theme::Lcars => crate::lcars::widgets(labels),
        Theme::Picard => crate::picard::widgets(labels),    }
}

/// Draw the static background, clipped to the canvas.
pub fn draw_background(cv: &mut Canvas, f: &mut Fonts, labels: &Labels) {
    match labels.theme {
        Theme::Default => default_background(cv, f, labels),
        Theme::Lcars => crate::lcars::draw_background(cv, f, labels),
        Theme::Picard => crate::picard::draw_background(cv, f, labels),    }
}

fn default_widgets(labels: &Labels) -> Vec<Widget> {
    let [cpu_c, gpu_c, mem_c, _] = labels.accent;
    use Font::*;
    use HAlign::*;
    let mut v = Vec::new();
    for (i, (x0, x1)) in [CARDS[0], CARDS[1]].into_iter().enumerate() {
        let (lx, rx, mx) = (x0 + 32, x1 - 32, x0 + 352);
        let color = if i == 0 { cpu_c } else { gpu_c };
        let ids = if i == 0 {
            [Id::CpuLoad, Id::CpuTemp, Id::CpuClock, Id::CpuGraph]
        } else {
            [Id::GpuLoad, Id::GpuTemp, Id::GpuVram, Id::GpuGraph]
        };
        v.push(text(ids[0], Rect::new(lx - 4, 86, 300, 130), Light, 128, VALUE, Left));
        v.push(text(ids[1], Rect::new(mx, 128, rx - mx, 56), Regular, 50, VALUE, Left));
        v.push(text(ids[2], Rect::new(mx, 226, rx - mx, 46), Regular, 40, VALUE, Left));
        v.push(Widget { id: ids[3], rect: Rect::new(lx, 304, rx - lx + 1, 122), kind: Kind::Graph { color, glow: false, effect: true } });
    }
    let (lx, rx) = (CARDS[2].0 + 32, CARDS[2].1 - 32);
    v.push(text(Id::MemPct, Rect::new(lx - 3, 86, rx - lx, 112), Light, 104, VALUE, Left));
    v.push(text(Id::MemUsed, Rect::new(lx, 206, rx - lx, 30), Regular, 24, SUB, Left));
    v.push(Widget { id: Id::MemBar, rect: Rect::new(lx, 250, rx - lx + 1, 9), kind: Kind::Bar { color: mem_c, segment: 0, effect: true } });
    v.push(text(Id::DiskPct, Rect::new(lx, 334, 130, 50), Light, 44, VALUE, Left));
    v.push(text(Id::DiskFree, Rect::new(rx - 140, 360, 140, 26), Regular, 22, SUB, Right));
    v.push(Widget { id: Id::DiskBar, rect: Rect::new(lx, 404, rx - lx + 1, 9), kind: Kind::Bar { color: LABEL, segment: 0, effect: false } });
    let (lx, rx) = (CARDS[3].0 + 28, CARDS[3].1 - 28);
    let cw = rx - lx;
    v.push(text(Id::Clock, Rect::new(lx, 52, cw, 92), Light, 88, VALUE, Center));
    v.push(text(Id::Date, Rect::new(lx, 152, cw, 30), Regular, 22, SUB, Center));
    v.push(text(Id::NetDown, Rect::new(lx, 252, cw, 42), Regular, 36, VALUE, Left));
    v.push(text(Id::NetUp, Rect::new(lx, 340, cw, 42), Regular, 36, SUB, Left));
    v.push(text(Id::Ping, Rect::new(lx + 90, 406, cw - 90, 30), Regular, 24, SUB, Right));
    v
}

fn default_background(cv: &mut Canvas, f: &mut Fonts, labels: &Labels) {
    use Font::*;
    use HAlign::*;
    let [cpu_c, gpu_c, mem_c, net_c] = labels.accent;
    cv.fill(BG);
    for (x0, x1) in CARDS {
        cv.round_rect(Rect::new(x0, TOP, x1 - x0 + 1, BOTTOM - TOP + 1), 22.0, CARD, CARD_EDGE);
    }
    let dot = |cv: &mut Canvas, x: i32, y: i32, c: Rgb| cv.dot(x as f32 + 5.5, y as f32 + 5.5, 5.5, c);

    for (i, (x0, x1)) in [CARDS[0], CARDS[1]].into_iter().enumerate() {
        let (lx, rx, mx) = (x0 + 32, x1 - 32, x0 + 352);
        let (title, model, color, second) = if i == 0 {
            ("CPU", labels.cpu.as_str(), cpu_c, "Clock")
        } else {
            ("GPU", labels.gpu.as_str(), gpu_c, "VRAM")
        };
        cv.effect(true);
        dot(cv, lx, 52, color);
        f.label(cv, Medium, 19, title, (lx + 20) as f32, 48.0, color, 2.0, Left);
        cv.effect(false);
        f.label(cv, Regular, 16, model, rx as f32, 50.0, LABEL, 1.2, Right);
        f.label(cv, Medium, 17, "Utilization", lx as f32, 222.0, LABEL, 2.0, Left);
        f.label(cv, Medium, 17, "Temperature", mx as f32, 98.0, LABEL, 2.0, Left);
        f.label(cv, Medium, 17, second, mx as f32, 196.0, LABEL, 2.0, Left);
        for (k, frac) in [0.0f32, 0.25, 0.5, 0.75, 1.0].into_iter().enumerate() {
            let y = 302 + (126.0 * frac) as i32;
            cv.hline(lx, rx, y, if k == 0 || k == 4 { CARD_EDGE } else { GRID });
        }
        f.label(cv, Regular, 14, "Last 60 s", rx as f32, 280.0, LABEL, 1.0, Right);
    }

    let (lx, rx) = (CARDS[2].0 + 32, CARDS[2].1 - 32);
    cv.effect(true);
    dot(cv, lx, 52, mem_c);
    f.label(cv, Medium, 19, "Memory", (lx + 20) as f32, 48.0, mem_c, 2.0, Left);
    cv.effect(false);
    cv.rect(Rect::new(lx, 250, rx - lx + 1, 9), TRACK);
    cv.hline(lx, rx, 286, CARD_EDGE);
    dot(cv, lx, 312, LABEL);
    f.label(cv, Medium, 17, &format!("Storage  {}", labels.disk), (lx + 20) as f32, 308.0, SUB, 2.0, Left);
    f.label(cv, Regular, 14, "Free", rx as f32, 338.0, LABEL, 1.0, Right);
    cv.rect(Rect::new(lx, 404, rx - lx + 1, 9), TRACK);

    let (lx, rx) = (CARDS[3].0 + 28, CARDS[3].1 - 28);
    cv.hline(lx, rx, 202, CARD_EDGE);
    cv.effect(true);
    dot(cv, lx, 230, net_c);
    f.label(cv, Medium, 16, "Download", (lx + 20) as f32, 226.0, net_c, 2.0, Left);
    cv.effect(false);
    dot(cv, lx, 318, LABEL);
    f.label(cv, Medium, 16, "Upload", (lx + 20) as f32, 314.0, LABEL, 2.0, Left);
    f.label(cv, Medium, 16, "Ping", lx as f32, 412.0, LABEL, 2.0, Left);
}

/// The parts of the background drawn in the lighting effect's colours (the card headers), which
/// are redrawn as the effect moves. The graphs and memory bar follow it on their own.
pub fn effect_areas(labels: &Labels) -> Vec<Rect> {
    if labels.theme != Theme::Default {
        return Vec::new();
    }
    vec![
        Rect::new(CARDS[0].0 + 31, 44, 92, 28),
        Rect::new(CARDS[1].0 + 31, 44, 92, 28),
        Rect::new(CARDS[2].0 + 31, 44, 150, 28),
        Rect::new(CARDS[3].0 + 27, 222, 140, 24),
        // the memory bar
        Rect::new(CARDS[2].0 + 32, 250, CARDS[2].1 - CARDS[2].0 - 63, 9),
    ]
}

/// Draw one widget's value on top of an already-drawn background.
pub fn draw_widget(cv: &mut Canvas, f: &mut Fonts, w: &Widget, v: &Value) {
    match (&w.kind, v) {
        (Kind::Text { font, size, color, align }, Value::Text(s)) => {
            if !s.is_empty() {
                f.value(cv, *font, *size, s, w.rect, *color, *align);
            }
        }
        (Kind::Bar { color, segment, effect }, Value::Bar(pct)) => {
            cv.effect(*effect);
            let fill = ((pct.clamp(0.0, 100.0) / 100.0) * w.rect.w as f32).round() as i32;
            if *segment > 0 {
                // LED-style blocks with 3 px gaps; a block lights once the fill reaches its middle
                let mut x = 0;
                while x + *segment <= w.rect.w {
                    if fill >= x + *segment / 2 {
                        cv.rect(Rect::new(w.rect.x + x, w.rect.y, *segment, w.rect.h), *color);
                    }
                    x += *segment + 3;
                }
            } else if fill > 0 {
                cv.rect(Rect::new(w.rect.x, w.rect.y, fill, w.rect.h), *color);
            }
            cv.effect(false);
        }
        (Kind::Graph { color, glow, effect }, Value::Graph(vals)) => {
            cv.effect(*effect);
            draw_graph(cv, w.rect, *color, *glow, vals, 0.0);
            cv.effect(false);
        }
        _ => {}
    }
}

/// Draw a scrolling line graph. `phase` (0..1) is how far we are into the current second:
/// at 0 the newest point is one step past the right edge, at 1 it has reached it.
pub fn draw_graph(cv: &mut Canvas, r: Rect, color: Rgb, glow: bool, vals: &[f32], phase: f32) {
    let n = vals.len();
    if n < 2 {
        return;
    }
    let (top, bot) = (r.y as f32 + 2.5, (r.y + r.h) as f32 - 2.5);
    let dx = (r.w as f32 - 3.0) / HISTORY as f32;
    let right = (r.x + r.w) as f32 - 1.5;
    let shift = (1.0 - phase.clamp(0.0, 1.0)) * dx;
    // draw each run of consecutive real samples
    let mut run: Vec<(f32, f32)> = Vec::with_capacity(n);
    for (i, &v) in vals.iter().enumerate() {
        if v.is_nan() {
            if !run.is_empty() {
                line(cv, &run, color, glow, r);
                run.clear();
            }
            continue;
        }
        let x = right - (n - 1 - i) as f32 * dx + shift;
        let y = bot - (v.clamp(0.0, 100.0) / 100.0) * (bot - top);
        run.push((x, y));
    }
    if !run.is_empty() {
        line(cv, &run, color, glow, r);
    }
}

fn line(cv: &mut Canvas, pts: &[(f32, f32)], color: Rgb, glow: bool, r: Rect) {
    if glow {
        cv.glow(pts, 9.0, color, r, 0.35);
        cv.polyline(pts, 2.5, color, r);
    } else {
        cv.polyline(pts, 3.0, color, r);
    }
}

/// Render a graph's box (background + line) at a scroll phase.
pub fn render_graph(f: &mut Fonts, labels: &Labels, w: &Widget, vals: &[f32], phase: f32) -> Canvas {
    let mut cv = Canvas::new(w.rect);
    draw_background(&mut cv, f, labels);
    if let Kind::Graph { color, glow, effect } = w.kind {
        cv.effect(effect);
        draw_graph(&mut cv, w.rect, color, glow, vals, phase);
        cv.effect(false);
    }
    cv
}

/// Render a widget's box from scratch (background + value).
// ---------------------------------------------------------------------------------------------
// Idle clock (shown while the monitors are asleep)

/// Draw the part of the idle-clock screen inside `rect`: big time, date underneath, on black.
pub fn render_clock(f: &mut Fonts, labels: &Labels, rect: Rect, clock: &str, date: &str) -> Canvas {
    let mut cv = Canvas::new(rect);
    cv.fill((0, 0, 0));
    let (big, small, time_c, date_c) = match labels.theme {
        Theme::Default => (Font::Light, Font::Regular, VALUE, SUB),
        Theme::Lcars => (Font::NarrowLight, Font::Narrow, crate::lcars::ORANGE, crate::lcars::SUN),
        Theme::Picard => (Font::NarrowLight, Font::Narrow, crate::picard::ICE, crate::picard::SKY),    };
    f.value(&mut cv, big, 300, clock, Rect::new(0, 95, W, 230), time_c, HAlign::Center);
    f.label(&mut cv, small, 40, date, W as f32 / 2.0, 355.0, date_c, 3.0, HAlign::Center);
    cv
}

pub fn render_box(f: &mut Fonts, labels: &Labels, w: &Widget, v: &Value) -> Canvas {
    let mut cv = Canvas::new(w.rect);
    draw_background(&mut cv, f, labels);
    draw_widget(&mut cv, f, w, v);
    cv
}
