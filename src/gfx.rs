//! Minimal software renderer.
//!
//! There is no full-screen framebuffer: every update renders just the box being sent
//! (background + widget) into a small `Canvas`, so steady-state memory stays tiny.
//! All drawing functions take logical (landscape, 1920x480) coordinates and clip to the canvas.

use std::collections::HashMap;

pub type Rgb = (u8, u8, u8);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Self {
        Rect { x, y, w, h }
    }
    fn intersect(&self, o: &Rect) -> Option<Rect> {
        let x0 = self.x.max(o.x);
        let y0 = self.y.max(o.y);
        let x1 = (self.x + self.w).min(o.x + o.w);
        let y1 = (self.y + self.h).min(o.y + o.h);
        (x1 > x0 && y1 > y0).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// A window onto the logical screen, backed by its own RGB buffer.
pub struct Canvas {
    pub rect: Rect,
    pub px: Vec<Rgb>,
}

impl Canvas {
    pub fn new(rect: Rect) -> Self {
        Canvas { rect, px: vec![(0, 0, 0); (rect.w * rect.h) as usize] }
    }

    #[inline]
    pub fn get(&self, x: i32, y: i32) -> Rgb {
        self.px[((y - self.rect.y) * self.rect.w + (x - self.rect.x)) as usize]
    }

    #[inline]
    fn blend(&mut self, x: i32, y: i32, c: Rgb, a: f32) {
        if a <= 0.0 {
            return;
        }
        let r = &self.rect;
        if x < r.x || y < r.y || x >= r.x + r.w || y >= r.y + r.h {
            return;
        }
        let i = ((y - r.y) * r.w + (x - r.x)) as usize;
        if a >= 1.0 {
            self.px[i] = c;
            return;
        }
        let d = self.px[i];
        let m = |s: u8, d: u8| (d as f32 + (s as f32 - d as f32) * a + 0.5) as u8;
        self.px[i] = (m(c.0, d.0), m(c.1, d.1), m(c.2, d.2));
    }

    /// Pixels of `area` (clipped to this canvas) to iterate over.
    fn clip(&self, area: Rect) -> Option<Rect> {
        self.rect.intersect(&area)
    }

    pub fn fill(&mut self, c: Rgb) {
        self.px.iter_mut().for_each(|p| *p = c);
    }

    /// Solid rectangle, `w` x `h` pixels.
    pub fn rect(&mut self, area: Rect, c: Rgb) {
        if let Some(r) = self.clip(area) {
            for y in r.y..r.y + r.h {
                for x in r.x..r.x + r.w {
                    self.blend(x, y, c, 1.0);
                }
            }
        }
    }

    pub fn hline(&mut self, x0: i32, x1: i32, y: i32, c: Rgb) {
        self.rect(Rect::new(x0, y, x1 - x0 + 1, 1), c);
    }

    /// Anti-aliased filled rounded rectangle with a 1px outline.
    pub fn round_rect(&mut self, area: Rect, radius: f32, fill: Rgb, edge: Rgb) {
        let Some(r) = self.clip(area) else { return };
        let (cx, cy) = (area.x as f32 + area.w as f32 / 2.0, area.y as f32 + area.h as f32 / 2.0);
        let (hx, hy) = (area.w as f32 / 2.0 - radius, area.h as f32 / 2.0 - radius);
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let px = (x as f32 + 0.5 - cx).abs() - hx;
                let py = (y as f32 + 0.5 - cy).abs() - hy;
                let out = (px.max(0.0).hypot(py.max(0.0))) + px.max(py).min(0.0) - radius;
                let outer = (0.5 - out).clamp(0.0, 1.0);
                let inner = (0.5 - (out + 1.0)).clamp(0.0, 1.0);
                if outer > 0.0 {
                    self.blend(x, y, edge, outer);
                    self.blend(x, y, fill, inner);
                }
            }
        }
    }

    /// Anti-aliased panel with its top-left and bottom-right corners cut off at 45 degrees
    /// (`cut` pixels along each side), filled, with an outline `edge_w` pixels wide.
    pub fn chamfer_rect(&mut self, area: Rect, cut: f32, fill: Rgb, edge: Rgb, edge_w: f32) {
        let Some(r) = self.clip(area) else { return };
        let (x0, y0) = (area.x as f32, area.y as f32);
        let (x1, y1) = (x0 + area.w as f32, y0 + area.h as f32);
        let k = std::f32::consts::FRAC_1_SQRT_2;
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
                // signed distance to the outline (negative inside): box sides and the two cuts
                let d = (x0 - px)
                    .max(px - x1)
                    .max(y0 - py)
                    .max(py - y1)
                    .max((cut - (px - x0) - (py - y0)) * k)
                    .max((cut - (x1 - px) - (y1 - py)) * k);
                let outer = (0.5 - d).clamp(0.0, 1.0);
                if outer > 0.0 {
                    let inner = (0.5 - (d + edge_w)).clamp(0.0, 1.0);
                    self.blend(x, y, edge, outer);
                    self.blend(x, y, fill, inner);
                }
            }
        }
    }

    /// Anti-aliased filled circle.
    pub fn dot(&mut self, cx: f32, cy: f32, radius: f32, c: Rgb) {
        let area = Rect::new((cx - radius - 1.0) as i32, (cy - radius - 1.0) as i32, (radius * 2.0 + 3.0) as i32, (radius * 2.0 + 3.0) as i32);
        let Some(r) = self.clip(area) else { return };
        for y in r.y..r.y + r.h {
            for x in r.x..r.x + r.w {
                let d = (x as f32 + 0.5 - cx).hypot(y as f32 + 0.5 - cy) - radius;
                self.blend(x, y, c, (0.5 - d).clamp(0.0, 1.0));
            }
        }
    }

    /// Anti-aliased polyline of the given thickness, clipped to `area`.
    pub fn polyline(&mut self, pts: &[(f32, f32)], thickness: f32, c: Rgb, area: Rect) {
        self.stroke(pts, thickness, c, area, None);
    }

    /// A soft halo around a polyline: `strength` at the line, fading to nothing at `radius`.
    pub fn glow(&mut self, pts: &[(f32, f32)], radius: f32, c: Rgb, area: Rect, strength: f32) {
        self.stroke(pts, radius * 2.0, c, area, Some(strength));
    }

    fn stroke(&mut self, pts: &[(f32, f32)], thickness: f32, c: Rgb, area: Rect, glow: Option<f32>) {
        let Some(r) = self.clip(area) else { return };
        if pts.len() < 2 {
            if let Some(&(x, y)) = pts.first() {
                self.dot(x, y, thickness / 2.0, c);
            }
            return;
        }
        let half = thickness / 2.0;
        // Distance from each pixel to the nearest segment, filling only each segment's
        // neighbourhood (much cheaper than testing every segment for every pixel).
        let (rw, rh) = (r.w as usize, r.h as usize);
        let mut best = vec![f32::MAX; rw * rh];
        let reach = half + 1.0;
        for s in pts.windows(2) {
            let ((ax, ay), (bx, by)) = (s[0], s[1]);
            let x0 = ((ax.min(bx) - reach).floor() as i32).max(r.x);
            let x1 = ((ax.max(bx) + reach).ceil() as i32).min(r.x + r.w - 1);
            let y0 = ((ay.min(by) - reach).floor() as i32).max(r.y);
            let y1 = ((ay.max(by) + reach).ceil() as i32).min(r.y + r.h - 1);
            let (dx, dy) = (bx - ax, by - ay);
            let len2 = dx * dx + dy * dy;
            for y in y0..=y1 {
                let py = y as f32 + 0.5;
                for x in x0..=x1 {
                    let px = x as f32 + 0.5;
                    let t = if len2 > 0.0 { (((px - ax) * dx + (py - ay) * dy) / len2).clamp(0.0, 1.0) } else { 0.0 };
                    let d = (px - (ax + t * dx)).hypot(py - (ay + t * dy));
                    let b = &mut best[(y - r.y) as usize * rw + (x - r.x) as usize];
                    if d < *b {
                        *b = d;
                    }
                }
            }
        }
        for y in 0..rh {
            for x in 0..rw {
                let d = best[y * rw + x];
                if d < reach {
                    let a = match glow {
                        Some(k) => k * (1.0 - d / reach).powi(2),
                        None => (half + 0.5 - d).clamp(0.0, 1.0),
                    };
                    self.blend(r.x + x as i32, r.y + y as i32, c, a);
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Text

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub enum Font {
    Light,
    Regular,
    Medium,
    /// Horizontally squeezed Light / Medium, for the condensed LCARS look.
    NarrowLight,
    Narrow,
}

/// How much the Narrow fonts are squeezed horizontally.
const NARROW: f32 = 0.7;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum HAlign {
    Left,
    Center,
    Right,
}

struct Glyph {
    /// Offset of the bitmap's top-left from the pen position on the baseline.
    left: i32,
    top: i32,
    w: usize,
    h: usize,
    bitmap: Vec<u8>,
    advance: f32,
}

/// Fonts are parsed lazily by ab_glyph: glyphs are only rasterised when first drawn, and cached.
pub struct Fonts {
    fonts: [ab_glyph::FontRef<'static>; 3],
    cache: HashMap<(Font, u32, char), Glyph>,
}

impl Fonts {
    pub fn load() -> Self {
        let f = |b: &'static [u8]| ab_glyph::FontRef::try_from_slice(b).expect("embedded font");
        Fonts {
            fonts: [
                f(include_bytes!("../assets/Roboto-Light.ttf")),
                f(include_bytes!("../assets/Roboto-Regular.ttf")),
                f(include_bytes!("../assets/Roboto-Medium.ttf")),
            ],
            cache: HashMap::new(),
        }
    }

    fn font(&self, f: Font) -> &ab_glyph::FontRef<'static> {
        match f {
            Font::NarrowLight => &self.fonts[0],
            Font::Narrow => &self.fonts[2],
            _ => &self.fonts[f as usize],
        }
    }

    /// `size` is the em size in pixels (like Pillow / CSS); ab_glyph scales by line height.
    fn scale(&self, f: Font, size: u32) -> ab_glyph::PxScale {
        use ab_glyph::Font as _;
        let font = self.font(f);
        let upem = font.units_per_em().unwrap_or(2048.0);
        let s = ab_glyph::PxScale::from(size as f32 * font.height_unscaled() / upem);
        match f {
            Font::NarrowLight | Font::Narrow => ab_glyph::PxScale { x: s.x * NARROW, y: s.y },
            _ => s,
        }
    }

    fn glyph(&mut self, f: Font, size: u32, ch: char) -> &Glyph {
        use ab_glyph::{Font as _, ScaleFont as _};
        if !self.cache.contains_key(&(f, size, ch)) {
            // keep the cache bounded (sizes/characters are a small fixed set in practice)
            if self.cache.len() > 1000 {
                self.cache.clear();
            }
            let scale = self.scale(f, size);
            let font = self.font(f);
            let id = font.glyph_id(ch);
            let advance = font.as_scaled(scale).h_advance(id);
            let mut g = Glyph { left: 0, top: 0, w: 0, h: 0, bitmap: Vec::new(), advance };
            if let Some(og) = font.outline_glyph(id.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0))) {
                let b = og.px_bounds();
                g.left = b.min.x as i32;
                g.top = b.min.y as i32;
                g.w = b.width() as usize;
                g.h = b.height() as usize;
                g.bitmap = vec![0; g.w * g.h];
                og.draw(|x, y, c| {
                    if let Some(p) = g.bitmap.get_mut(y as usize * g.w + x as usize) {
                        *p = (c.clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                    }
                });
            }
            self.cache.insert((f, size, ch), g);
        }
        &self.cache[&(f, size, ch)]
    }

    pub fn width(&mut self, f: Font, size: u32, text: &str, spacing: f32) -> f32 {
        let n = text.chars().count();
        let w: f32 = text.chars().map(|c| self.glyph(f, size, c).advance).sum();
        w + spacing * n.saturating_sub(1) as f32
    }

    /// Distance from the top of capital letters/digits to the baseline.
    fn cap_height(&mut self, f: Font, size: u32) -> f32 {
        -(self.glyph(f, size, 'H').top as f32)
    }

    fn ascent(&self, f: Font, size: u32) -> f32 {
        use ab_glyph::{Font as _, ScaleFont as _};
        self.font(f).as_scaled(self.scale(f, size)).ascent()
    }

    /// Draw `text` with its baseline at `baseline`, starting at `x`.
    fn draw_run(&mut self, cv: &mut Canvas, f: Font, size: u32, text: &str, x: f32, baseline: f32, c: Rgb, spacing: f32) {
        let mut pen = x;
        let base = baseline.round() as i32;
        for ch in text.chars() {
            let g = self.glyph(f, size, ch);
            let gx = pen.round() as i32 + g.left;
            let gy = base + g.top;
            for row in 0..g.h {
                for col in 0..g.w {
                    let a = g.bitmap[row * g.w + col];
                    if a > 0 {
                        cv.blend(gx + col as i32, gy + row as i32, c, a as f32 / 255.0);
                    }
                }
            }
            pen += g.advance + spacing;
        }
    }

    /// Letter-spaced uppercase label; `y` is the top of the line (Pillow's "la"/"ra" anchors).
    pub fn label(&mut self, cv: &mut Canvas, f: Font, size: u32, text: &str, x: f32, y: f32, c: Rgb, spacing: f32, align: HAlign) {
        let text = text.to_uppercase();
        let w = self.width(f, size, &text, spacing);
        let x = match align {
            HAlign::Left => x,
            HAlign::Center => x - w / 2.0,
            HAlign::Right => x - w,
        };
        let baseline = y + self.ascent(f, size);
        self.draw_run(cv, f, size, &text, x, baseline, c, spacing);
    }

    /// Value text inside a box; the top of digits sits at the box top (Pillow's "lt"/"mt"/"rt").
    pub fn value(&mut self, cv: &mut Canvas, f: Font, size: u32, text: &str, area: Rect, c: Rgb, align: HAlign) {
        let w = self.width(f, size, text, 0.0);
        let x = match align {
            HAlign::Left => area.x as f32,
            HAlign::Center => area.x as f32 + (area.w as f32 - w) / 2.0,
            HAlign::Right => (area.x + area.w) as f32 - w,
        };
        let baseline = area.y as f32 + self.cap_height(f, size);
        self.draw_run(cv, f, size, text, x, baseline, c, 0.0);
    }
}

// ---------------------------------------------------------------------------------------------
// PNG writer (uncompressed deflate) for --sim output; no dependencies needed.

pub fn write_png(path: &std::path::Path, cv: &Canvas) -> std::io::Result<()> {
    fn crc32(data: &[u8]) -> u32 {
        let mut c = 0xFFFF_FFFFu32;
        for &b in data {
            c ^= b as u32;
            for _ in 0..8 {
                c = if c & 1 != 0 { 0xEDB8_8320 ^ (c >> 1) } else { c >> 1 };
            }
        }
        !c
    }
    fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let mut body = kind.to_vec();
        body.extend_from_slice(data);
        out.extend_from_slice(&body);
        out.extend_from_slice(&crc32(&body).to_be_bytes());
    }
    let (w, h) = (cv.rect.w as usize, cv.rect.h as usize);
    let mut raw = Vec::with_capacity(h * (w * 3 + 1));
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let p = cv.px[y * w + x];
            raw.extend_from_slice(&[p.0, p.1, p.2]);
        }
    }
    let mut z = vec![0x78, 0x01];
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in &raw {
        a = (a + byte as u32) % 65521;
        b = (b + a) % 65521;
    }
    for (i, block) in raw.chunks(65535).enumerate() {
        let last = (i + 1) * 65535 >= raw.len();
        z.push(last as u8);
        z.extend_from_slice(&(block.len() as u16).to_le_bytes());
        z.extend_from_slice(&(!(block.len() as u16)).to_le_bytes());
        z.extend_from_slice(block);
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());

    let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut out, b"IHDR", &ihdr);
    chunk(&mut out, b"IDAT", &z);
    chunk(&mut out, b"IEND", &[]);
    std::fs::write(path, out)
}
