//! Draws a shaped text: letters, then outline, shadow, glow, boxes and fill in
//! one pass over the pixels.

use super::bubble::{Bubble, rounded_rect};
use super::effects::{blur, distance_field, over, par_rows};
use super::fonts::{Engine, engine, get_colr_image};
use super::layout::{Shaped, TextInput, Warp, decoration_reach, shape};
use cl_core::Color;
use cl_model::animations::{AnimSample, GlyphMode};
use cl_model::spans::{ActiveWord, HighlightMode};
use cl_model::{StrokeStyle, TextSource, TextStyle};
use cosmic_text::SwashContent;
use std::hash::{Hash, Hasher};

/// A rasterized text block. Its center is the center of the content box.
#[derive(Debug, Clone)]
pub struct TextRaster {
    pub width: u32,
    pub height: u32,
    /// Straight-alpha sRGB.
    pub rgba: Vec<u8>,
    /// Pixels per reference pixel of this raster (lower than asked for when
    /// the text would not fit into a texture).
    pub scale: f32,
}

/// Largest texture side and area of one text.
const MAX_SIDE: f32 = 8192.0;
const MAX_AREA: f32 = 24e6;

/// Cache key for a raster.
pub fn raster_key(input: &TextInput<'_>, scale: f32, anim: &AnimSample) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    input.content.hash(&mut h);
    let look = (input.style, input.spans, input.bubble.map(|b| (b, input.bubble_style)), input.highlight);
    serde_json::to_string(&look).unwrap_or_default().hash(&mut h);
    (input.canvas.0.to_bits(), input.canvas.1.to_bits()).hash(&mut h);
    ((scale * 64.0).round() as i64).hash(&mut h);
    if anim.glyph != GlyphMode::None {
        ((anim.reveal * 240.0).round() as i64).hash(&mut h);
        ((anim.phase * 240.0).round() as i64).hash(&mut h);
        (anim.glyph as u8).hash(&mut h);
    }
    h.finish()
}

/// Rounds the raster scale *upwards* to quarter-octave steps
/// (…, 0.84, 1.0, 1.19, 1.41, …) so interactive scaling reuses cached GPU
/// textures, while text is always rasterized at or above its display size and
/// only ever downsampled (by at most ~19%) — never stretched and blurred.
/// Small text is supersampled from at least 0.5 for smoother anti-aliasing.
pub fn quantize_scale(raw: f32) -> f32 {
    let raw = if raw.is_finite() { raw.clamp(0.5, 16.0) } else { 1.0 };
    let q = (raw.log2() * 4.0 - 1e-4).ceil() / 4.0;
    (2f32.powf(q) * 1000.0).round() / 1000.0
}

/// The letters before any effect.
struct Layers {
    w: usize,
    h: usize,
    /// Coverage of the letters.
    mask: Vec<f32>,
    /// Palette entry per pixel; empty when all letters share one color.
    owner: Vec<u8>,
    /// Opacity of the letter owning a pixel; empty when all are opaque.
    fade: Vec<f32>,
    /// Color emoji.
    color: Vec<[f32; 4]>,
    /// Markers and word boxes under the letters.
    under: Vec<[f32; 4]>,
}

/// Where one glyph goes.
struct Placed {
    index: usize,
    offset: (f32, f32),
    scale: f32,
    alpha: f32,
    paint: u8,
}

fn rgb(c: Color) -> [f32; 3] {
    [c.r, c.g, c.b]
}

/// Per-glyph animation: (opacity, dx, dy) in output pixels.
fn glyph_motion(anim: &AnimSample, i: f32, n: f32, font_px: f32) -> (f32, f32, f32) {
    match anim.glyph {
        GlyphMode::None => (1.0, 0.0, 0.0),
        GlyphMode::Typewriter => (if i < (anim.reveal * n).floor() { 1.0 } else { 0.0 }, 0.0, 0.0),
        GlyphMode::Rise | GlyphMode::Pop => {
            let p = (anim.reveal * (n + 2.0) - i).clamp(0.0, 1.0);
            let e = 1.0 - (1.0 - p).powi(3);
            let dy = if anim.glyph == GlyphMode::Rise { (1.0 - e) * font_px * 0.4 } else { 0.0 };
            (e, 0.0, dy)
        }
        GlyphMode::Wave => (1.0, 0.0, (anim.phase * std::f32::consts::TAU + i * 0.6).sin() * font_px * 0.15),
        GlyphMode::Spread => (1.0, (1.0 - anim.reveal) * font_px * 0.5 * (i - (n - 1.0) * 0.5), 0.0),
    }
}

/// A box around part of one line in straight reference pixels.
struct Marker {
    x0: f32,
    x1: f32,
    y0: f32,
    y1: f32,
    r: f32,
    color: Color,
}

/// Boxes behind the glyphs for which `color` answers, joined along each line.
fn markers(s: &Shaped, font_px: f32, pad: (f32, f32), color: impl Fn(usize) -> Option<Color>) -> Vec<Marker> {
    let mut out: Vec<Marker> = Vec::new();
    let mut line = f32::NAN;
    for (i, g) in s.glyphs.iter().enumerate() {
        let Some(c) = color(i) else {
            line = f32::NAN;
            continue;
        };
        let (a, b) = (g.g.x + g.dx, g.g.x + g.dx + g.g.w);
        let size = g.g.font_size / font_px;
        let (y0, y1) = (g.baseline - font_px * 0.86 * size, g.baseline + font_px * 0.26 * size);
        match out.last_mut() {
            Some(m) if g.baseline == line && m.color == c => {
                m.x0 = m.x0.min(a - pad.0);
                m.x1 = m.x1.max(b + pad.0);
                m.y0 = m.y0.min(y0 - pad.1);
                m.y1 = m.y1.max(y1 + pad.1);
            }
            _ => out.push(Marker {
                x0: a - pad.0,
                x1: b + pad.0,
                y0: y0 - pad.1,
                y1: y1 + pad.1,
                r: font_px * 0.14,
                color: c,
            }),
        }
        line = g.baseline;
    }
    out
}

/// Center of the highlighted word, for scaling it in place.
fn word_center(s: &Shaped, w: &ActiveWord, font_px: f32) -> Option<(f32, f32)> {
    let mut b: Option<(f32, f32, f32)> = None;
    for g in s.glyphs.iter().filter(|g| (w.start..w.end).contains(&g.src)) {
        let (x0, x1) = (g.g.x + g.dx, g.g.x + g.dx + g.g.w);
        match &mut b {
            // A word broken over two lines grows on its first line only.
            Some(b) if b.2 == g.baseline => (b.0, b.1) = (b.0.min(x0), b.1.max(x1)),
            Some(_) => {}
            None => b = Some((x0, x1, g.baseline)),
        }
    }
    b.map(|(x0, x1, y)| (f32::midpoint(x0, x1), y - font_px * 0.33))
}

struct Image<'a> {
    left: i32,
    top: i32,
    w: i32,
    h: i32,
    data: &'a [u8],
    kind: SwashContent,
}

fn glyph_image<'a>(eng: &'a mut Engine, s: &Shaped, p: &Placed) -> Option<Image<'a>> {
    let g = &s.glyphs[p.index];
    let phys = g.g.physical(p.offset, p.scale);
    let key = phys.cache_key;
    let px = f32::from_bits(key.font_size_bits);
    let Engine { fonts, cache, colr_cache } = eng;
    // Full-color COLR v1/v0 glyphs first (Noto-COLRv1.ttf emoji).
    if let Some(c) = get_colr_image(fonts, colr_cache, key.font_id, key.glyph_id, px) {
        return Some(Image {
            left: phys.x + c.left,
            top: phys.y - c.top,
            w: c.width as i32,
            h: c.height as i32,
            data: &c.rgba,
            kind: SwashContent::Color,
        });
    }
    let i = cache.get_image(fonts, key).as_ref()?;
    Some(Image {
        left: phys.x + i.placement.left,
        top: phys.y - i.placement.top,
        w: i.placement.width as i32,
        h: i.placement.height as i32,
        data: &i.data,
        kind: i.content,
    })
}

impl Layers {
    fn new(w: usize, h: usize, owner: bool, fade: bool) -> Self {
        let n = w * h;
        Self {
            w,
            h,
            mask: vec![0.0; n],
            owner: if owner { vec![0; n] } else { Vec::new() },
            fade: if fade { vec![1.0; n] } else { Vec::new() },
            color: Vec::new(),
            under: Vec::new(),
        }
    }

    fn ink(&mut self, i: usize, cov: f32, p: &Placed) {
        if cov <= 0.0 {
            return;
        }
        // The stronger letter owns an edge pixel shared by two.
        let leads = cov >= self.mask[i];
        if leads && !self.owner.is_empty() {
            self.owner[i] = p.paint;
        }
        if leads && !self.fade.is_empty() {
            self.fade[i] = p.alpha;
        }
        self.mask[i] = (self.mask[i] + cov).min(1.0);
    }

    fn blit(&mut self, img: &Image<'_>, p: &Placed, faux_bold: usize) {
        let (w, h) = (self.w as i32, self.h as i32);
        let (stride, lane) = match img.kind {
            SwashContent::Mask => (1, 0),
            SwashContent::SubpixelMask => (4, 0),
            SwashContent::Color => (4, 3),
        };
        let at = |x: i32, y: i32| -> f32 {
            if x < 0 || x >= img.w {
                return 0.0;
            }
            f32::from(img.data.get(((y * img.w + x) * stride + lane) as usize).copied().unwrap_or(0)) / 255.0
        };
        if img.kind == SwashContent::Color && self.color.is_empty() {
            self.color = vec![[0.0; 4]; self.mask.len()];
        }
        for yy in 0..img.h {
            let y = img.top + yy;
            if y < 0 || y >= h {
                continue;
            }
            for xx in 0..img.w + faux_bold as i32 {
                let x = img.left + xx;
                if x < 0 || x >= w {
                    continue;
                }
                let i = (y * w + x) as usize;
                if img.kind == SwashContent::Color {
                    let a = at(xx, yy) * p.alpha;
                    if a > 0.0 {
                        let o = ((yy * img.w + xx) * 4) as usize;
                        let c = [0, 1, 2].map(|k| f32::from(img.data[o + k]) / 255.0);
                        over(&mut self.color[i], c, a);
                    }
                    continue;
                }
                let mut a = at(xx, yy);
                // Fonts without a bold face get slightly thicker stems.
                for d in 1..=faux_bold as i32 {
                    a = a.max(at(xx - d, yy) * 0.85);
                }
                self.ink(i, a, p);
            }
        }
    }

    /// A box with soft edges in pixel coordinates.
    fn bar(&mut self, x0: f32, y0: f32, x1: f32, y1: f32, p: &Placed) {
        let span = |a: f32, b: f32, i: usize| (b.min(i as f32 + 1.0) - a.max(i as f32)).clamp(0.0, 1.0);
        for y in y0.max(0.0) as usize..(y1.ceil().max(0.0) as usize).min(self.h) {
            for x in x0.max(0.0) as usize..(x1.ceil().max(0.0) as usize).min(self.w) {
                self.ink(y * self.w + x, span(x0, x1, x) * span(y0, y1, y), p);
            }
        }
    }

    fn marker(&mut self, m: &Marker, k: f32, ox: f32, oy: f32) {
        if self.under.is_empty() {
            self.under = vec![[0.0; 4]; self.mask.len()];
        }
        let (cx, cy) = (f32::midpoint(m.x0, m.x1) * k + ox, f32::midpoint(m.y0, m.y1) * k + oy);
        let (hx, hy) = ((m.x1 - m.x0) * 0.5 * k, (m.y1 - m.y0) * 0.5 * k);
        for y in (cy - hy - 1.0).max(0.0) as usize..((cy + hy + 2.0).max(0.0) as usize).min(self.h) {
            for x in (cx - hx - 1.0).max(0.0) as usize..((cx + hx + 2.0).max(0.0) as usize).min(self.w) {
                let d = rounded_rect(x as f32 + 0.5 - cx, y as f32 + 0.5 - cy, hx, hy, m.r * k);
                over(&mut self.under[y * self.w + x], rgb(m.color), (0.5 - d).clamp(0.0, 1.0) * m.color.a);
            }
        }
    }

    /// Bends the drawn letters. `k`: pixels per reference pixel of `self`,
    /// `out_k`: of the result, which measures `w`×`h`.
    fn warp(&self, warp: Warp, k: f32, out_k: f32, w: usize, h: usize) -> Self {
        let place = |x: usize, y: usize| {
            let (sx, sy) =
                warp.invert((x as f32 + 0.5 - w as f32 * 0.5) / out_k, (y as f32 + 0.5 - h as f32 * 0.5) / out_k);
            (sx * k + self.w as f32 * 0.5 - 0.5, sy * k + self.h as f32 * 0.5 - 0.5)
        };
        // Averages the source pixels one output pixel covers.
        let taps = (k / out_k).round().max(1.0) as i32;
        let index = |x: i32, y: i32| {
            (x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32).then(|| y as usize * self.w + x as usize)
        };
        let sample4 = |src: &[[f32; 4]], fx: f32, fy: f32| {
            let mut acc = [0f32; 4];
            for ty in 0..taps {
                for tx in 0..taps {
                    let o = |t: i32| (t as f32 + 0.5) - taps as f32 * 0.5;
                    let (x, y) = (fx + o(tx), fy + o(ty));
                    let (x0, y0) = (x.floor(), y.floor());
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let weight = (1.0 - (x - x0 - dx as f32).abs()) * (1.0 - (y - y0 - dy as f32).abs());
                        if let Some(i) = index(x0 as i32 + dx, y0 as i32 + dy) {
                            let c = src[i];
                            acc[3] += c[3] * weight;
                            for (a, v) in acc.iter_mut().zip(&c[..3]) {
                                *a += v * c[3] * weight;
                            }
                        }
                    }
                }
            }
            if acc[3] > 1e-5 {
                for i in 0..3 {
                    acc[i] /= acc[3];
                }
                acc[3] /= (taps * taps) as f32;
            } else {
                acc = [0.0; 4];
            }
            acc
        };
        let sample1 = |src: &[f32], fx: f32, fy: f32| {
            let mut acc = 0f32;
            for ty in 0..taps {
                for tx in 0..taps {
                    let o = |t: i32| (t as f32 + 0.5) - taps as f32 * 0.5;
                    let (x, y) = (fx + o(tx), fy + o(ty));
                    let (x0, y0) = (x.floor(), y.floor());
                    for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                        let weight = (1.0 - (x - x0 - dx as f32).abs()) * (1.0 - (y - y0 - dy as f32).abs());
                        acc += index(x0 as i32 + dx, y0 as i32 + dy).map_or(0.0, |i| src[i]) * weight;
                    }
                }
            }
            acc / (taps * taps) as f32
        };
        // The strongest pixel around decides who owns an edge.
        let owner_at = |fx: f32, fy: f32| {
            let (x, y) = (fx.round() as i32, fy.round() as i32);
            (-1..=1)
                .flat_map(|dy| (-1..=1).map(move |dx| (x + dx, y + dy)))
                .filter_map(|(x, y)| index(x, y))
                .max_by(|a, b| self.mask[*a].total_cmp(&self.mask[*b]))
        };
        let mut out = Self::new(w, h, !self.owner.is_empty(), !self.fade.is_empty());
        par_rows(&mut out.mask, w, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                let (fx, fy) = place(x, y);
                *v = sample1(&self.mask, fx, fy);
            }
        });
        if !self.owner.is_empty() {
            par_rows(&mut out.owner, w, |y, row| {
                for (x, v) in row.iter_mut().enumerate() {
                    let (fx, fy) = place(x, y);
                    *v = owner_at(fx, fy).map_or(0, |i| self.owner[i]);
                }
            });
        }
        if !self.fade.is_empty() {
            par_rows(&mut out.fade, w, |y, row| {
                for (x, v) in row.iter_mut().enumerate() {
                    let (fx, fy) = place(x, y);
                    *v = owner_at(fx, fy).map_or(1.0, |i| self.fade[i]);
                }
            });
        }
        for (src, dst) in [(&self.color, &mut out.color), (&self.under, &mut out.under)] {
            if !src.is_empty() {
                *dst = vec![[0.0; 4]; w * h];
                par_rows(dst, w, |y, row| {
                    for (x, v) in row.iter_mut().enumerate() {
                        let (fx, fy) = place(x, y);
                        *v = sample4(src, fx, fy);
                    }
                });
            }
        }
        out
    }
}

/// Fill of the letters along the gradient direction.
struct Fill {
    stops: Vec<(f32, Color)>,
    dir: (f32, f32),
    len: f32,
}

impl Fill {
    fn new(style: &TextStyle, w: f32, h: f32) -> Self {
        let stops = if style.gradient_stops.len() >= 2 {
            style.gradient_stops.iter().map(|s| (s.pos, s.color)).collect()
        } else {
            match style.gradient {
                Some(g) => vec![(0.0, style.color), (1.0, g)],
                None => vec![(0.0, style.color)],
            }
        };
        let (s, c) = style.gradient_angle.to_radians().sin_cos();
        Self { stops, dir: (c, s), len: (w * c.abs() + h * s.abs()).max(1.0) }
    }

    /// Color at a point relative to the center.
    fn at(&self, x: f32, y: f32) -> Color {
        if self.stops.len() == 1 {
            return self.stops[0].1;
        }
        let t = (x * self.dir.0 + y * self.dir.1) / self.len + 0.5;
        let i = self.stops.partition_point(|s| s.0 <= t);
        if i == 0 {
            return self.stops[0].1;
        }
        let Some(b) = self.stops.get(i) else { return self.stops[i - 1].1 };
        let a = self.stops[i - 1];
        let k = (t - a.0) / (b.0 - a.0).max(1e-6);
        let mix = |a: f32, b: f32| a + (b - a) * k;
        Color::rgba(mix(a.1.r, b.1.r), mix(a.1.g, b.1.g), mix(a.1.b, b.1.b), mix(a.1.a, b.1.a))
    }
}

/// How the highlighted word differs from the rest.
const POP_SCALE: f32 = 1.14;

/// Rasterizes a text. `scale` = output pixels per reference pixel.
pub fn rasterize(input: &TextInput<'_>, scale: f32, anim: &AnimSample) -> Option<TextRaster> {
    if input.content.trim().is_empty() && input.bubble.is_none() && !input.style.background.enabled {
        return None;
    }
    let s = shape(input)?;
    let style = input.style;
    let mut scale = scale.clamp(0.02, 16.0);
    // Lower the scale of texts too large for a texture before drawing them.
    let reach = decoration_reach(style) * 2.0 + 8.0;
    let (rw, rh) = (s.w + reach, s.h + reach);
    let straight = (s.sw + reach) * (s.sh + reach);
    scale = scale.min(MAX_SIDE / (rw.max(rh) * 1.02)).min((MAX_AREA / (rw * rh).max(straight)).sqrt());
    for _ in 0..12 {
        match draw(input, &s, scale, anim) {
            Ok(r) => return r,
            Err(k) => scale *= k,
        }
    }
    None
}

/// The text an emoji or symbol sticker is drawn as.
pub fn glyph_sticker(glyph: &str) -> TextSource {
    TextSource::new(glyph, TextStyle { font_size: 320.0, ..TextStyle::default() })
}

/// Pixel size of [`glyph_sticker`]; only its shape matters.
pub fn glyph_sticker_size(glyph: &str) -> Option<(u32, u32)> {
    let src = glyph_sticker(glyph);
    let r = rasterize(&TextInput::of(&src, (1920.0, 1080.0)), 1.0, &AnimSample::default())?;
    Some((r.width, r.height))
}

/// `Err(factor)`: does not fit, try again at `scale * factor`.
fn draw(input: &TextInput<'_>, s: &Shaped, scale: f32, anim: &AnimSample) -> Result<Option<TextRaster>, f32> {
    let style = input.style;
    let font_ref = style.font_size.max(1.0);
    let count = s.glyphs.len().max(1) as f32;

    // Palette: 0 is the text's own fill.
    let mut palette: Vec<Color> = vec![style.color];
    let mut paint_of = |c: Option<Color>| -> u8 {
        let Some(c) = c else { return 0 };
        if let Some(i) = palette.iter().skip(1).position(|p| *p == c) {
            return i as u8 + 1;
        }
        if palette.len() > 255 {
            return 0;
        }
        palette.push(c);
        (palette.len() - 1) as u8
    };
    let word = input.highlight.filter(|w| w.start < w.end);
    let in_word = |src: u32| word.is_some_and(|w| (w.start..w.end).contains(&src));
    let pop = word.filter(|w| w.style.mode == HighlightMode::Pop).and_then(|w| word_center(s, &w, font_ref));

    // Straight text is drawn at double size when it gets bent afterwards.
    let bent = matches!(s.warp, Warp::Arc { .. });
    let k = if bent && s.sw * s.sh * scale * scale < 5e6 && s.sw * scale < 4000.0 { scale * 2.0 } else { scale };
    let mut placed: Vec<Placed> = Vec::with_capacity(s.glyphs.len());
    for (index, g) in s.glyphs.iter().enumerate() {
        let (alpha, dx, dy) = glyph_motion(anim, g.order as f32, count, font_ref * k);
        if alpha <= 0.0 {
            continue;
        }
        let color = if in_word(g.src) { word.map(|w| w.style.color) } else { s.runs[g.run].color };
        let grow = if in_word(g.src) { pop } else { None };
        let (gk, cx, cy) = grow.map_or((1.0, 0.0, 0.0), |c| (POP_SCALE, c.0, c.1));
        placed.push(Placed {
            index,
            offset: ((cx * (1.0 - gk) + g.dx * gk) * k + dx, (cy * (1.0 - gk) + g.baseline * gk) * k + dy),
            scale: k * gk,
            alpha,
            paint: paint_of(color),
        });
    }
    let mut boxes = markers(s, font_ref, (font_ref * 0.06, 0.0), |i| s.runs[s.glyphs[i].run].background);
    if let Some(w) = word.filter(|w| w.style.mode == HighlightMode::Box) {
        let line = |s: &StrokeStyle| if s.enabled { s.width } else { 0.0 };
        let edge = line(&style.stroke) + line(&style.stroke2);
        boxes.extend(markers(s, font_ref, (font_ref * 0.14 + edge, font_ref * 0.04 + edge), |i| {
            in_word(s.glyphs[i].src).then_some(w.style.background)
        }));
    }

    let mut layers = {
        let mut guard = engine().lock().map_err(|_| 0.5f32)?;
        let eng = &mut *guard;
        if eng.cache.image_cache.len() > 6000 {
            eng.cache.image_cache.clear();
        }
        // Letters may reach outside their line box (scripts, italics, tight lines).
        let mut half = (s.sw * 0.5 * k, s.sh * 0.5 * k);
        for p in &placed {
            if let Some(i) = glyph_image(eng, s, p) {
                half.0 = half.0.max(-i.left as f32).max((i.left + i.w) as f32 + 3.0);
                half.1 = half.1.max(-i.top as f32).max((i.top + i.h) as f32);
            }
        }
        for m in &boxes {
            half.0 = half.0.max(m.x0.abs() * k).max(m.x1.abs() * k);
            half.1 = half.1.max(m.y0.abs() * k).max(m.y1.abs() * k);
        }
        let pad = if s.warp == Warp::None { decoration_reach(style) * k } else { 0.0 } + 2.0;
        let mut size = (half.0 + pad, half.1 + pad);
        if s.warp == Warp::None {
            let (bx, by) = frame_reach(input, s, scale);
            size = (size.0.max(bx), size.1.max(by));
        }
        // Even sizes keep the center on a pixel corner, so animated text does not shimmer.
        let (w, h) = ((size.0.ceil() as usize).max(1) * 2, (size.1.ceil() as usize).max(1) * 2);
        let limit = if s.warp == Warp::None { MAX_SIDE } else { MAX_SIDE * 2.0 };
        if w.max(h) as f32 > limit || (w * h) as f32 > MAX_AREA * 1.5 {
            return Err((limit / w.max(h) as f32).min((MAX_AREA * 1.4 / (w * h) as f32).sqrt()).min(0.95));
        }
        let (ox, oy) = (w as f32 * 0.5, h as f32 * 0.5);
        let fading = placed.iter().any(|p| p.alpha < 1.0);
        let mut l = Layers::new(w, h, placed.iter().any(|p| p.paint != 0), fading);
        for m in &boxes {
            l.marker(m, k, ox, oy);
        }
        for p in &mut placed {
            p.offset.0 += ox;
            p.offset.1 += oy;
            let run = &s.runs[s.glyphs[p.index].run];
            let faux = if run.faux_bold { (font_ref * k * 0.024).round().clamp(1.0, 3.0) as usize } else { 0 };
            if let Some(i) = glyph_image(eng, s, p) {
                l.blit(&i, p, faux);
            }
            if run.underline || run.strikethrough {
                let g = &s.glyphs[p.index];
                let size = g.g.font_size * p.scale;
                let x0 = p.offset.0 + g.g.x * p.scale;
                let x1 = x0 + g.g.w * p.scale;
                let th = (size * 0.06).max(1.0).round();
                let mut bar = |dy: f32| {
                    let y0 = (p.offset.1 + dy * size).round();
                    l.bar(x0, y0, x1, y0 + th, p);
                };
                if run.underline {
                    bar(0.12);
                }
                if run.strikethrough {
                    bar(-0.3);
                }
            }
        }
        l
    };
    // The font engine is free again: the rest is plain pixel work.

    if s.warp != Warp::None {
        // Room for letters that reach outside the straight box.
        let over_x = (layers.w as f32 / k - s.sw).max(0.0) * 0.5;
        let over_y = (layers.h as f32 / k - s.sh).max(0.0) * 0.5;
        let (ex, ey) =
            if s.warp == Warp::Quarter { (over_y, over_x) } else { (over_x.max(over_y), over_x.max(over_y)) };
        let pad = decoration_reach(style) * scale + 2.0;
        let (bx, by) = frame_reach(input, s, scale);
        let w = ((((s.w * 0.5 + ex) * scale + pad).max(bx)).ceil() as usize).max(1) * 2;
        let h = ((((s.h * 0.5 + ey) * scale + pad).max(by)).ceil() as usize).max(1) * 2;
        if w.max(h) as f32 > MAX_SIDE || (w * h) as f32 > MAX_AREA * 1.5 {
            return Err((MAX_SIDE / w.max(h) as f32).min((MAX_AREA * 1.4 / (w * h) as f32).sqrt()).min(0.95));
        }
        layers = layers.warp(s.warp, k, scale, w, h);
    }
    Ok(Some(composite(input, s, &layers, &palette, scale)))
}

/// Half extents of the background box and bubble, in pixels.
fn frame_reach(input: &TextInput<'_>, s: &Shaped, scale: f32) -> (f32, f32) {
    let (hx, hy) = (s.w * 0.5 * scale, s.h * 0.5 * scale);
    let bg = &input.style.background;
    let mut r = (0f32, 0f32);
    if bg.enabled {
        r = (hx + bg.padding_x * scale + 2.0, hy + bg.padding_y * scale + 2.0);
    }
    if let Some(b) = Bubble::new(input, hx, hy, scale) {
        r = (r.0.max(b.reach.0 + 2.0), r.1.max(b.reach.1 + 2.0));
    }
    r
}

fn composite(input: &TextInput<'_>, s: &Shaped, l: &Layers, palette: &[Color], scale: f32) -> TextRaster {
    let style = input.style;
    let (w, h) = (l.w, l.h);
    let (cx, cy) = (w as f32 * 0.5, h as f32 * 0.5);
    let (hx, hy) = (s.w * 0.5 * scale, s.h * 0.5 * scale);
    let width = |s: &StrokeStyle| if s.enabled { s.width.max(0.0) * scale } else { 0.0 };
    let (sw1, sw2) = (width(&style.stroke), width(&style.stroke2));
    let glow = &style.glow;
    let need_df = sw1 + sw2 > 0.0 || glow.enabled;
    let df = if need_df { distance_field(&l.mask, w, h) } else { Vec::new() };
    let fade_at = |i: usize| l.fade.get(i).copied().unwrap_or(1.0);
    // Coverage of the letters grown by `r` pixels.
    let grown = |i: usize, r: f32| -> f32 {
        if r <= 0.0 {
            return l.mask[i] * fade_at(i);
        }
        let (d, seed) = df[i];
        (r + 0.5 - d).clamp(0.0, 1.0).max(l.mask[i]) * fade_at(seed as usize)
    };
    let shadow = style.shadow.enabled.then(|| {
        let mut sil = vec![0f32; w * h];
        par_rows(&mut sil, w, |y, row| {
            for (x, v) in row.iter_mut().enumerate() {
                let i = y * w + x;
                *v = grown(i, sw1 + sw2).max(l.color.get(i).map_or(0.0, |c| c[3]));
            }
        });
        let a = style.shadow.angle.to_radians();
        let dist = style.shadow.distance * scale;
        ((a.cos() * dist).round() as i64, (a.sin() * dist).round() as i64, blur(sil, w, h, style.shadow.blur * scale))
    });
    let bubble = Bubble::new(input, hx, hy, scale);
    let bg = &style.background;
    let bg_half = (hx + bg.padding_x * scale, hy + bg.padding_y * scale);
    let bg_r = bg.roundness.clamp(0.0, 1.0) * bg_half.0.min(bg_half.1);
    let fill = Fill::new(style, hx * 2.0, hy * 2.0);
    let ink = style.text_opacity.clamp(0.0, 1.0);
    let glow_r = (glow.radius * scale).max(1.0);
    // Transparent pixels carry the color of the outermost layer, so filtering
    // at the edges does not mix in black.
    let edge = if let Some(b) = &bubble {
        if b.stroke_w > 0.0 { b.stroke } else { b.fill }
    } else if bg.enabled {
        bg.color
    } else if style.shadow.enabled {
        style.shadow.color
    } else if glow.enabled {
        glow.color
    } else if sw2 > 0.0 {
        style.stroke2.color
    } else if sw1 > 0.0 {
        style.stroke.color
    } else {
        style.color
    };
    let byte = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
    let empty = [byte(edge.r), byte(edge.g), byte(edge.b), 0];
    let mut rgba = vec![0u8; w * h * 4];
    par_rows(&mut rgba, w * 4, |y, row| {
        let py = y as f32 + 0.5 - cy;
        for (x, o) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            let i = y * w + x;
            let px = x as f32 + 0.5 - cx;
            let mut c = [0f32; 4];
            if let Some(b) = &bubble {
                let (line, area) = b.coverage(px, py);
                over(&mut c, rgb(b.fill), area * b.fill.a);
                over(&mut c, rgb(b.stroke), line * b.stroke.a);
            }
            if bg.enabled {
                let d = rounded_rect(px, py, bg_half.0, bg_half.1, bg_r);
                over(&mut c, rgb(bg.color), (0.5 - d).clamp(0.0, 1.0) * bg.opacity * bg.color.a);
            }
            if let Some(u) = l.under.get(i) {
                over(&mut c, [u[0], u[1], u[2]], u[3]);
            }
            if let Some((sx, sy, soft)) = &shadow {
                let (qx, qy) = (x as i64 - sx, y as i64 - sy);
                if qx >= 0 && qy >= 0 && qx < w as i64 && qy < h as i64 {
                    let a = soft[qy as usize * w + qx as usize];
                    over(&mut c, rgb(style.shadow.color), a * style.shadow.opacity * style.shadow.color.a);
                }
            }
            if glow.enabled {
                let (d, seed) = df[i];
                let a = (1.0 - d / glow_r).clamp(0.0, 1.0).powi(2) * glow.intensity.clamp(0.0, 2.0) * glow.color.a;
                over(&mut c, rgb(glow.color), a.min(1.0) * fade_at(seed as usize));
            }
            let m = l.mask[i] * fade_at(i);
            // See-through letters show the picture, not their own outline.
            let hole = 1.0 - l.mask[i] * (1.0 - ink);
            if sw2 > 0.0 {
                over(&mut c, rgb(style.stroke2.color), grown(i, sw1 + sw2) * style.stroke2.color.a * hole);
            }
            if sw1 > 0.0 {
                over(&mut c, rgb(style.stroke.color), grown(i, sw1) * style.stroke.color.a * hole);
            }
            if m > 0.0 {
                let paint = l.owner.get(i).map_or(0, |p| *p as usize);
                let f = if paint == 0 { fill.at(px, py) } else { palette[paint] };
                over(&mut c, rgb(f), m * f.a * ink);
            }
            if let Some(e) = l.color.get(i) {
                over(&mut c, [e[0], e[1], e[2]], e[3] * ink);
            }
            *o = if c[3] <= 0.0 { empty } else { c.map(byte) };
        }
    });
    TextRaster { width: w as u32, height: h as u32, rgba, scale }
}
