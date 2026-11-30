//! Full-color OpenType `COLR` v0/v1 glyph rasterizer backed by `cosmic_text::skrifa`.
//!
//! Modern Linux distributions ship `Noto Color Emoji` as a `COLR` v1 vector
//! color font (`Noto-COLRv1.ttf`), which `swash` does not render. This module
//! traverses the `COLR` paint graph via `skrifa::color::ColorPainter` and
//! rasterizes glyph outlines with analytical 4x supersampled anti-aliasing,
//! supporting solid fills, linear/radial/sweep gradients, nested clips,
//! transforms, and Porter-Duff / blend composite layers.

use cosmic_text::skrifa::color::{Brush, ColorGlyph, ColorPainter, ColorStop, CompositeMode, Extend, Transform};
use cosmic_text::skrifa::instance::{LocationRef, Size};
use cosmic_text::skrifa::outline::{DrawSettings, OutlinePen};
use cosmic_text::skrifa::raw::{TableProvider, types::BoundingBox};
use cosmic_text::skrifa::{FontRef, GlyphId, MetadataProvider};

/// Rasterized color glyph in straight-alpha sRGB RGBA8.
#[derive(Debug, Clone)]
pub struct ColrImage {
    pub left: i32,
    pub top: i32,
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// Renders a `COLR` v0/v1 glyph from `font_data` at `font_px` pixels per em.
/// Returns `None` if the font has no `COLR` entry for `glyph_id` or produces no
/// visible pixels.
pub fn render_colr_glyph(font_data: &[u8], face_index: u32, glyph_id: u16, font_px: f32) -> Option<ColrImage> {
    if !font_px.is_finite() || font_px < 1.0 {
        return None;
    }
    let font = FontRef::from_index(font_data, face_index).ok()?;
    let gid = GlyphId::from(glyph_id);
    let colr_glyph = font.color_glyphs().get(gid)?;
    let upem = f32::from(font.head().ok()?.units_per_em().max(1));
    let scale = font_px / upem;

    // Determine glyph bounds in pixel space (y-up font space -> y-down image space).
    let (x_min, y_min, x_max, y_max) = glyph_bounds(&font, &colr_glyph, scale)?;
    let pad = 2.0f32;
    let left = (x_min - pad).floor() as i32;
    let right = (x_max + pad).ceil() as i32;
    // y_max is the highest ascent above baseline (positive); top is pixels above baseline.
    let top = (y_max + pad).ceil() as i32;
    let bottom = (y_min - pad).floor() as i32;
    let width = (right - left).clamp(0, 2048) as usize;
    let height = (top - bottom).clamp(0, 2048) as usize;
    if width == 0 || height == 0 {
        return None;
    }

    let palette = load_palette(&font);
    let root = Mat2d {
        xx: scale,
        xy: 0.0,
        yx: 0.0,
        yy: -scale,
        dx: -(left as f32),
        dy: top as f32,
    };

    let mut painter = Painter::new(&font, &palette, width, height, root);
    let _ = colr_glyph.paint(LocationRef::default(), &mut painter);

    let buf = painter.finish();
    let mut any_visible = false;
    let mut rgba = vec![0u8; width * height * 4];
    for (i, p) in buf.iter().enumerate() {
        let a = p[3].clamp(0.0, 1.0);
        if a > 1e-4 {
            any_visible = true;
            // Buffer is premultiplied sRGB; convert to straight RGBA8.
            let o = i * 4;
            rgba[o] = ((p[0] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[o + 1] = ((p[1] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[o + 2] = ((p[2] / a).clamp(0.0, 1.0) * 255.0).round() as u8;
            rgba[o + 3] = (a * 255.0).round() as u8;
        }
    }
    if !any_visible {
        return None;
    }
    Some(ColrImage { left, top, width: width as u32, height: height as u32, rgba })
}

fn glyph_bounds(font: &FontRef<'_>, colr_glyph: &ColorGlyph<'_>, scale: f32) -> Option<(f32, f32, f32, f32)> {
    let font_px = scale * f32::from(font.head().ok()?.units_per_em().max(1));
    if let Some(bb) = colr_glyph.bounding_box(LocationRef::default(), Size::new(font_px))
        && bb.x_max > bb.x_min
        && bb.y_max > bb.y_min
    {
        return Some((bb.x_min, bb.y_min, bb.x_max, bb.y_max));
    }
    // Fall back to measuring all referenced clip outlines or font metrics.
    let mut meas = BoundsCollector::new(font, scale);
    let _ = colr_glyph.paint(LocationRef::default(), &mut meas);
    if meas.valid {
        return Some((meas.x_min, meas.y_min, meas.x_max, meas.y_max));
    }
    let m = font.metrics(Size::new(font_px), LocationRef::default());
    let h = (m.ascent - m.descent).max(font_px);
    Some((0.0, m.descent.min(-font_px * 0.2), h, m.ascent.max(font_px * 0.8)))
}

fn load_palette(font: &FontRef<'_>) -> Vec<[f32; 4]> {
    let Ok(cpal) = font.cpal() else { return Vec::new() };
    let Some(Ok(entries)) = cpal.color_records_array() else { return Vec::new() };
    let start = cpal.color_record_indices().first().map_or(0, |v| v.get() as usize);
    let count = usize::from(cpal.num_palette_entries());
    entries
        .get(start..start + count)
        .unwrap_or(entries)
        .iter()
        .map(|c| {
            [
                f32::from(c.red) / 255.0,
                f32::from(c.green) / 255.0,
                f32::from(c.blue) / 255.0,
                f32::from(c.alpha) / 255.0,
            ]
        })
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Mat2d {
    xx: f32,
    xy: f32,
    yx: f32,
    yy: f32,
    dx: f32,
    dy: f32,
}

impl Mat2d {
    fn from_transform(t: Transform) -> Self {
        Self { xx: t.xx, xy: t.xy, yx: t.yx, yy: t.yy, dx: t.dx, dy: t.dy }
    }

    fn mul(self, rhs: Self) -> Self {
        Self {
            xx: self.xx * rhs.xx + self.xy * rhs.yx,
            xy: self.xx * rhs.xy + self.xy * rhs.yy,
            yx: self.yx * rhs.xx + self.yy * rhs.yx,
            yy: self.yx * rhs.xy + self.yy * rhs.yy,
            dx: self.xx * rhs.dx + self.xy * rhs.dy + self.dx,
            dy: self.yx * rhs.dx + self.yy * rhs.dy + self.dy,
        }
    }

    fn apply(self, x: f32, y: f32) -> (f32, f32) {
        (self.xx * x + self.xy * y + self.dx, self.yx * x + self.yy * y + self.dy)
    }

    fn invert(self) -> Option<Self> {
        let det = self.xx * self.yy - self.xy * self.yx;
        if det.abs() < 1e-12 {
            return None;
        }
        let inv = 1.0 / det;
        let xx = self.yy * inv;
        let xy = -self.xy * inv;
        let yx = -self.yx * inv;
        let yy = self.xx * inv;
        let dx = -(xx * self.dx + xy * self.dy);
        let dy = -(yx * self.dx + yy * self.dy);
        Some(Self { xx, xy, yx, yy, dx, dy })
    }
}

/// First-pass bounds collector for COLRv0 glyphs (which have no clip box).
struct BoundsCollector<'a> {
    font: &'a FontRef<'a>,
    scale: f32,
    transforms: Vec<Mat2d>,
    x_min: f32,
    y_min: f32,
    x_max: f32,
    y_max: f32,
    valid: bool,
}

impl<'a> BoundsCollector<'a> {
    fn new(font: &'a FontRef<'a>, scale: f32) -> Self {
        Self {
            font,
            scale,
            transforms: vec![Mat2d { xx: scale, xy: 0.0, yx: 0.0, yy: scale, dx: 0.0, dy: 0.0 }],
            x_min: f32::INFINITY,
            y_min: f32::INFINITY,
            x_max: f32::NEG_INFINITY,
            y_max: f32::NEG_INFINITY,
            valid: false,
        }
    }

    fn include(&mut self, x: f32, y: f32) {
        self.x_min = self.x_min.min(x);
        self.y_min = self.y_min.min(y);
        self.x_max = self.x_max.max(x);
        self.y_max = self.y_max.max(y);
        self.valid = true;
    }

    fn cur(&self) -> Mat2d {
        self.transforms.last().copied().unwrap_or(Mat2d {
            xx: self.scale,
            xy: 0.0,
            yx: 0.0,
            yy: self.scale,
            dx: 0.0,
            dy: 0.0,
        })
    }
}

struct BoundsPen<'a> {
    mat: Mat2d,
    out: &'a mut (f32, f32, f32, f32, bool),
}

impl BoundsPen<'_> {
    fn pt(&mut self, x: f32, y: f32) {
        let (px, py) = self.mat.apply(x, y);
        self.out.0 = self.out.0.min(px);
        self.out.1 = self.out.1.min(py);
        self.out.2 = self.out.2.max(px);
        self.out.3 = self.out.3.max(py);
        self.out.4 = true;
    }
}

impl OutlinePen for BoundsPen<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        self.pt(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.pt(x, y);
    }
    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        self.pt(cx0, cy0);
        self.pt(x, y);
    }
    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        self.pt(cx0, cy0);
        self.pt(cx1, cy1);
        self.pt(x, y);
    }
    fn close(&mut self) {}
}

impl ColorPainter for BoundsCollector<'_> {
    fn push_transform(&mut self, transform: Transform) {
        let next = self.cur().mul(Mat2d::from_transform(transform));
        self.transforms.push(next);
    }
    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }
    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        if let Some(outline) = self.font.outline_glyphs().get(glyph_id) {
            let mut acc = (self.x_min, self.y_min, self.x_max, self.y_max, self.valid);
            let mut pen = BoundsPen { mat: self.cur(), out: &mut acc };
            let _ = outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut pen);
            (self.x_min, self.y_min, self.x_max, self.y_max, self.valid) = acc;
        }
    }
    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let m = self.cur();
        for (x, y) in [
            (clip_box.x_min, clip_box.y_min),
            (clip_box.x_max, clip_box.y_min),
            (clip_box.x_max, clip_box.y_max),
            (clip_box.x_min, clip_box.y_max),
        ] {
            let (px, py) = m.apply(x, y);
            self.include(px, py);
        }
    }
    fn pop_clip(&mut self) {}
    fn fill(&mut self, _brush: Brush<'_>) {}
    fn push_layer(&mut self, _composite_mode: CompositeMode) {}
}

/// Flattens glyph contours into line segments in pixel space.
struct EdgeCollector {
    mat: Mat2d,
    edges: Vec<(f32, f32, f32, f32)>,
    start: (f32, f32),
    cur: (f32, f32),
    has_cur: bool,
}

impl EdgeCollector {
    fn new(mat: Mat2d) -> Self {
        Self { mat, edges: Vec::with_capacity(64), start: (0.0, 0.0), cur: (0.0, 0.0), has_cur: false }
    }

    fn push_seg(&mut self, x0: f32, y0: f32, x1: f32, y1: f32) {
        if (y1 - y0).abs() > 1e-6 {
            self.edges.push((x0, y0, x1, y1));
        }
    }
}

impl OutlinePen for EdgeCollector {
    fn move_to(&mut self, x: f32, y: f32) {
        if self.has_cur && (self.cur.0 != self.start.0 || self.cur.1 != self.start.1) {
            self.push_seg(self.cur.0, self.cur.1, self.start.0, self.start.1);
        }
        let p = self.mat.apply(x, y);
        self.start = p;
        self.cur = p;
        self.has_cur = true;
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.mat.apply(x, y);
        if self.has_cur {
            self.push_seg(self.cur.0, self.cur.1, p.0, p.1);
        } else {
            self.start = p;
            self.has_cur = true;
        }
        self.cur = p;
    }

    fn quad_to(&mut self, cx0: f32, cy0: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let p1 = self.mat.apply(cx0, cy0);
        let p2 = self.mat.apply(x, y);
        // Wang's formula for flattening tolerance ~0.25 px.
        let d = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1);
        let steps = ((d * 2.0).sqrt().ceil() as usize).clamp(2, 64);
        let mut prev = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let nx = mt * mt * p0.0 + 2.0 * mt * t * p1.0 + t * t * p2.0;
            let ny = mt * mt * p0.1 + 2.0 * mt * t * p1.1 + t * t * p2.1;
            self.push_seg(prev.0, prev.1, nx, ny);
            prev = (nx, ny);
        }
        self.cur = p2;
    }

    fn curve_to(&mut self, cx0: f32, cy0: f32, cx1: f32, cy1: f32, x: f32, y: f32) {
        let p0 = self.cur;
        let p1 = self.mat.apply(cx0, cy0);
        let p2 = self.mat.apply(cx1, cy1);
        let p3 = self.mat.apply(x, y);
        let d1 = (p0.0 - 2.0 * p1.0 + p2.0).hypot(p0.1 - 2.0 * p1.1 + p2.1);
        let d2 = (p1.0 - 2.0 * p2.0 + p3.0).hypot(p1.1 - 2.0 * p2.1 + p3.1);
        let steps = ((d1.max(d2) * 3.0).sqrt().ceil() as usize).clamp(2, 64);
        let mut prev = p0;
        for i in 1..=steps {
            let t = i as f32 / steps as f32;
            let mt = 1.0 - t;
            let mt2 = mt * mt;
            let t2 = t * t;
            let nx = mt2 * mt * p0.0 + 3.0 * mt2 * t * p1.0 + 3.0 * mt * t2 * p2.0 + t2 * t * p3.0;
            let ny = mt2 * mt * p0.1 + 3.0 * mt2 * t * p1.1 + 3.0 * mt * t2 * p2.1 + t2 * t * p3.1;
            self.push_seg(prev.0, prev.1, nx, ny);
            prev = (nx, ny);
        }
        self.cur = p3;
    }

    fn close(&mut self) {
        if self.has_cur {
            self.push_seg(self.cur.0, self.cur.1, self.start.0, self.start.1);
            self.cur = self.start;
            self.has_cur = false;
        }
    }
}

/// Analytical 4x vertical + exact horizontal subpixel scanline rasterizer (NonZero winding).
fn rasterize_edges(edges: &[(f32, f32, f32, f32)], w: usize, h: usize) -> Vec<f32> {
    let mut mask = vec![0.0f32; w * h];
    if edges.is_empty() {
        return mask;
    }
    const SUB: usize = 4;
    let sub_h = h * SUB;
    let mut min_sy = sub_h;
    let mut max_sy = 0usize;
    // Normalized directed edges in subpixel-y space: (y_top, y_bot, x_at_top, dx_per_sy, dir).
    let mut active_edges: Vec<(f32, f32, f32, f32, i32)> = Vec::with_capacity(edges.len());
    for &(x0, y0, x1, y1) in edges {
        let sy0 = y0 * SUB as f32;
        let sy1 = y1 * SUB as f32;
        let (yt, yb, xt, xb, dir) = if sy0 < sy1 { (sy0, sy1, x0, x1, 1) } else { (sy1, sy0, x1, x0, -1) };
        if yb <= 0.0 || yt >= sub_h as f32 {
            continue;
        }
        let dy = yb - yt;
        if dy < 1e-6 {
            continue;
        }
        let y_lo = (yt.floor() as isize).clamp(0, sub_h as isize) as usize;
        let y_hi = (yb.ceil() as isize).clamp(0, sub_h as isize) as usize;
        min_sy = min_sy.min(y_lo);
        max_sy = max_sy.max(y_hi);
        active_edges.push((yt, yb, xt, (xb - xt) / dy, dir));
    }
    if min_sy >= max_sy {
        return mask;
    }
    let mut xs: Vec<(f32, i32)> = Vec::with_capacity(32);
    let sub_w = 1.0 / SUB as f32;
    for sy in min_sy..max_sy {
        let sample_y = sy as f32 + 0.5;
        xs.clear();
        for &(yt, yb, xt, dx, dir) in &active_edges {
            if sample_y >= yt && sample_y < yb {
                xs.push((xt + (sample_y - yt) * dx, dir));
            }
        }
        if xs.len() < 2 {
            continue;
        }
        xs.sort_by(|a, b| a.0.total_cmp(&b.0));
        let row = &mut mask[(sy / SUB) * w..(sy / SUB + 1) * w];
        let mut winding = 0i32;
        let mut i = 0;
        while i + 1 < xs.len() {
            winding += xs[i].1;
            if winding != 0 {
                let x_start = xs[i].0.clamp(0.0, w as f32);
                let x_end = xs[i + 1].0.clamp(0.0, w as f32);
                if x_end > x_start {
                    let ix0 = x_start.floor() as usize;
                    let ix1 = x_end.floor() as usize;
                    if ix0 == ix1 {
                        if ix0 < w {
                            row[ix0] += (x_end - x_start) * sub_w;
                        }
                    } else {
                        if ix0 < w {
                            row[ix0] += (1.0 - x_start.fract()) * sub_w;
                        }
                        for cell in row.iter_mut().take(ix1.min(w)).skip(ix0 + 1) {
                            *cell += sub_w;
                        }
                        if ix1 < w {
                            row[ix1] += x_end.fract() * sub_w;
                        }
                    }
                }
            }
            i += 1;
        }
    }
    for m in &mut mask {
        *m = m.clamp(0.0, 1.0);
    }
    mask
}

struct Layer {
    /// Premultiplied sRGB RGBA pixels.
    buf: Vec<[f32; 4]>,
    mode: CompositeMode,
}

struct Painter<'a> {
    font: &'a FontRef<'a>,
    palette: &'a [[f32; 4]],
    w: usize,
    h: usize,
    transforms: Vec<Mat2d>,
    clips: Vec<Vec<f32>>,
    layers: Vec<Layer>,
}

impl<'a> Painter<'a> {
    fn new(font: &'a FontRef<'a>, palette: &'a [[f32; 4]], w: usize, h: usize, root: Mat2d) -> Self {
        Self {
            font,
            palette,
            w,
            h,
            transforms: vec![root],
            clips: Vec::new(),
            layers: vec![Layer { buf: vec![[0.0; 4]; w * h], mode: CompositeMode::SrcOver }],
        }
    }

    fn finish(mut self) -> Vec<[f32; 4]> {
        while self.layers.len() > 1 {
            self.pop_layer();
        }
        self.layers.pop().map_or_else(|| vec![[0.0; 4]; self.w * self.h], |l| l.buf)
    }

    fn cur_transform(&self) -> Mat2d {
        self.transforms.last().copied().unwrap_or(Mat2d { xx: 1.0, xy: 0.0, yx: 0.0, yy: 1.0, dx: 0.0, dy: 0.0 })
    }

    fn push_mask(&mut self, mut mask: Vec<f32>) {
        if let Some(prev) = self.clips.last() {
            for (m, &p) in mask.iter_mut().zip(prev) {
                *m *= p;
            }
        }
        self.clips.push(mask);
    }
}

impl ColorPainter for Painter<'_> {
    fn push_transform(&mut self, transform: Transform) {
        let next = self.cur_transform().mul(Mat2d::from_transform(transform));
        self.transforms.push(next);
    }

    fn pop_transform(&mut self) {
        if self.transforms.len() > 1 {
            self.transforms.pop();
        }
    }

    fn push_clip_glyph(&mut self, glyph_id: GlyphId) {
        let mut col = EdgeCollector::new(self.cur_transform());
        if let Some(outline) = self.font.outline_glyphs().get(glyph_id) {
            let _ = outline.draw(DrawSettings::unhinted(Size::unscaled(), LocationRef::default()), &mut col);
            col.close();
        }
        let mask = rasterize_edges(&col.edges, self.w, self.h);
        self.push_mask(mask);
    }

    fn push_clip_box(&mut self, clip_box: BoundingBox<f32>) {
        let m = self.cur_transform();
        let corners = [
            m.apply(clip_box.x_min, clip_box.y_min),
            m.apply(clip_box.x_max, clip_box.y_min),
            m.apply(clip_box.x_max, clip_box.y_max),
            m.apply(clip_box.x_min, clip_box.y_max),
        ];
        let edges = [
            (corners[0].0, corners[0].1, corners[1].0, corners[1].1),
            (corners[1].0, corners[1].1, corners[2].0, corners[2].1),
            (corners[2].0, corners[2].1, corners[3].0, corners[3].1),
            (corners[3].0, corners[3].1, corners[0].0, corners[0].1),
        ];
        let mask = rasterize_edges(&edges, self.w, self.h);
        self.push_mask(mask);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn fill(&mut self, brush: Brush<'_>) {
        let (w, h) = (self.w, self.h);
        let cur_mat = self.cur_transform();
        let inv = cur_mat.invert();
        let mask_ptr = self.clips.last().map(Vec::as_slice);
        let Some(layer) = self.layers.last_mut() else { return };
        let dst_buf = &mut layer.buf;

        match brush {
            Brush::Solid { palette_index, alpha } => {
                let c = palette_color_slice(self.palette, palette_index, alpha);
                if c[3] <= 0.0 {
                    return;
                }
                for (i, dst) in dst_buf.iter_mut().enumerate() {
                    let cov = mask_ptr.map_or(1.0, |m| m[i]);
                    if cov > 0.0 {
                        let s = [c[0] * cov, c[1] * cov, c[2] * cov, c[3] * cov];
                        *dst = composite_px(*dst, s, CompositeMode::SrcOver);
                    }
                }
            }
            Brush::LinearGradient { p0, p1, color_stops, extend } => {
                let Some(inv) = inv else { return };
                let dx = p1.x - p0.x;
                let dy = p1.y - p0.y;
                let len2 = dx * dx + dy * dy;
                for y in 0..h {
                    let py = y as f32 + 0.5;
                    for x in 0..w {
                        let idx = y * w + x;
                        let cov = mask_ptr.map_or(1.0, |m| m[idx]);
                        if cov <= 0.0 {
                            continue;
                        }
                        let (lx, ly) = inv.apply(x as f32 + 0.5, py);
                        let t = if len2 > 1e-9 { ((lx - p0.x) * dx + (ly - p0.y) * dy) / len2 } else { 0.0 };
                        let c = eval_stops_slice(self.palette, color_stops, extend, t);
                        let s = [c[0] * cov, c[1] * cov, c[2] * cov, c[3] * cov];
                        dst_buf[idx] = composite_px(dst_buf[idx], s, CompositeMode::SrcOver);
                    }
                }
            }
            Brush::RadialGradient { c0, r0, c1, r1, color_stops, extend } => {
                let Some(inv) = inv else { return };
                let cdx = c1.x - c0.x;
                let cdy = c1.y - c0.y;
                let dr = r1 - r0;
                let a = cdx * cdx + cdy * cdy - dr * dr;
                for y in 0..h {
                    let py = y as f32 + 0.5;
                    for x in 0..w {
                        let idx = y * w + x;
                        let cov = mask_ptr.map_or(1.0, |m| m[idx]);
                        if cov <= 0.0 {
                            continue;
                        }
                        let (lx, ly) = inv.apply(x as f32 + 0.5, py);
                        let Some(t) = solve_radial(lx - c0.x, ly - c0.y, cdx, cdy, r0, dr, a) else { continue };
                        let c = eval_stops_slice(self.palette, color_stops, extend, t);
                        let s = [c[0] * cov, c[1] * cov, c[2] * cov, c[3] * cov];
                        dst_buf[idx] = composite_px(dst_buf[idx], s, CompositeMode::SrcOver);
                    }
                }
            }
            Brush::SweepGradient { c0, start_angle, end_angle, color_stops, extend } => {
                let Some(inv) = inv else { return };
                let span = end_angle - start_angle;
                if span.abs() < 1e-6 {
                    return;
                }
                for y in 0..h {
                    let py = y as f32 + 0.5;
                    for x in 0..w {
                        let idx = y * w + x;
                        let cov = mask_ptr.map_or(1.0, |m| m[idx]);
                        if cov <= 0.0 {
                            continue;
                        }
                        let (lx, ly) = inv.apply(x as f32 + 0.5, py);
                        // OpenType COLRv1 sweep angles: clockwise from +X in font space
                        // (skrifa already swaps direction per docs).
                        let mut deg = (ly - c0.y).atan2(lx - c0.x).to_degrees();
                        if deg < 0.0 {
                            deg += 360.0;
                        }
                        let t = (deg - start_angle) / span;
                        let c = eval_stops_slice(self.palette, color_stops, extend, t);
                        let s = [c[0] * cov, c[1] * cov, c[2] * cov, c[3] * cov];
                        dst_buf[idx] = composite_px(dst_buf[idx], s, CompositeMode::SrcOver);
                    }
                }
            }
        }
    }

    fn push_layer(&mut self, composite_mode: CompositeMode) {
        self.layers.push(Layer { buf: vec![[0.0; 4]; self.w * self.h], mode: composite_mode });
    }

    fn pop_layer(&mut self) {
        if self.layers.len() <= 1 {
            return;
        }
        let Some(top) = self.layers.pop() else { return };
        let Some(below) = self.layers.last_mut() else { return };
        for (dst, &src) in below.buf.iter_mut().zip(&top.buf) {
            *dst = composite_px(*dst, src, top.mode);
        }
    }
}

fn palette_color_slice(palette: &[[f32; 4]], idx: u16, alpha: f32) -> [f32; 4] {
    let base = if idx == 0xFFFF {
        [1.0, 1.0, 1.0, 1.0]
    } else {
        palette.get(usize::from(idx)).copied().unwrap_or([0.0, 0.0, 0.0, 1.0])
    };
    let a = (base[3] * alpha).clamp(0.0, 1.0);
    [base[0] * a, base[1] * a, base[2] * a, a]
}

fn eval_stops_slice(palette: &[[f32; 4]], stops: &[ColorStop], extend: Extend, t: f32) -> [f32; 4] {
    if stops.is_empty() {
        return [0.0; 4];
    }
    if stops.len() == 1 {
        return palette_color_slice(palette, stops[0].palette_index, stops[0].alpha);
    }
    let t = match extend {
        Extend::Repeat => t.rem_euclid(1.0),
        Extend::Reflect => {
            let m = t.rem_euclid(2.0);
            if m > 1.0 { 2.0 - m } else { m }
        }
        _ => t.clamp(0.0, 1.0),
    };
    if t <= stops[0].offset {
        return palette_color_slice(palette, stops[0].palette_index, stops[0].alpha);
    }
    let last = stops[stops.len() - 1];
    if t >= last.offset {
        return palette_color_slice(palette, last.palette_index, last.alpha);
    }
    for pair in stops.windows(2) {
        let (s0, s1) = (pair[0], pair[1]);
        if t <= s1.offset {
            let span = (s1.offset - s0.offset).max(1e-6);
            let f = ((t - s0.offset) / span).clamp(0.0, 1.0);
            let c0 = palette_color_slice(palette, s0.palette_index, s0.alpha);
            let c1 = palette_color_slice(palette, s1.palette_index, s1.alpha);
            return [
                c0[0] + (c1[0] - c0[0]) * f,
                c0[1] + (c1[1] - c0[1]) * f,
                c0[2] + (c1[2] - c0[2]) * f,
                c0[3] + (c1[3] - c0[3]) * f,
            ];
        }
    }
    palette_color_slice(palette, last.palette_index, last.alpha)
}

/// Solves two-circle radial gradient `|p - (c0 + t*cd)|^2 = (r0 + t*dr)^2` for the largest valid `t` with `r(t) >= 0`.
fn solve_radial(px: f32, py: f32, cdx: f32, cdy: f32, r0: f32, dr: f32, a: f32) -> Option<f32> {
    let b = -(px * cdx + py * cdy + r0 * dr);
    let c = px * px + py * py - r0 * r0;
    if a.abs() < 1e-7 {
        if b.abs() < 1e-7 {
            return None;
        }
        let t = -c / (2.0 * b);
        return (r0 + t * dr >= 0.0).then_some(t);
    }
    let disc = b * b - a * c;
    if disc < 0.0 {
        return None;
    }
    let s = disc.sqrt();
    let t1 = (-b + s) / a;
    let t2 = (-b - s) / a;
    let (hi, lo) = if t1 > t2 { (t1, t2) } else { (t2, t1) };
    if r0 + hi * dr >= 0.0 {
        Some(hi)
    } else if r0 + lo * dr >= 0.0 {
        Some(lo)
    } else {
        None
    }
}

/// Premultiplied sRGB compositing for COLRv1 `CompositeMode`.
fn composite_px(dst: [f32; 4], src: [f32; 4], mode: CompositeMode) -> [f32; 4] {
    let sa = src[3];
    let da = dst[3];
    let porter = |fa: f32, fb: f32| -> [f32; 4] {
        [
            (src[0] * fa + dst[0] * fb).clamp(0.0, 1.0),
            (src[1] * fa + dst[1] * fb).clamp(0.0, 1.0),
            (src[2] * fa + dst[2] * fb).clamp(0.0, 1.0),
            (sa * fa + da * fb).clamp(0.0, 1.0),
        ]
    };
    match mode {
        CompositeMode::Clear => [0.0; 4],
        CompositeMode::Src => src,
        CompositeMode::Dest => dst,
        CompositeMode::SrcOver => porter(1.0, 1.0 - sa),
        CompositeMode::DestOver => porter(1.0 - da, 1.0),
        CompositeMode::SrcIn => porter(da, 0.0),
        CompositeMode::DestIn => porter(0.0, sa),
        CompositeMode::SrcOut => porter(1.0 - da, 0.0),
        CompositeMode::DestOut => porter(0.0, 1.0 - sa),
        CompositeMode::SrcAtop => porter(da, 1.0 - sa),
        CompositeMode::DestAtop => porter(1.0 - da, sa),
        CompositeMode::Xor => porter(1.0 - da, 1.0 - sa),
        CompositeMode::Plus => porter(1.0, 1.0),
        _ => {
            if sa <= 1e-6 {
                return dst;
            }
            if da <= 1e-6 {
                return src;
            }
            let sr = [src[0] / sa, src[1] / sa, src[2] / sa];
            let dr = [dst[0] / da, dst[1] / da, dst[2] / da];
            let mut blended = [0.0f32; 3];
            for i in 0..3 {
                let s = sr[i].clamp(0.0, 1.0);
                let d = dr[i].clamp(0.0, 1.0);
                blended[i] = match mode {
                    CompositeMode::Screen => s + d - s * d,
                    CompositeMode::Multiply => s * d,
                    CompositeMode::Darken => s.min(d),
                    CompositeMode::Lighten => s.max(d),
                    CompositeMode::Overlay => {
                        if d < 0.5 {
                            2.0 * s * d
                        } else {
                            1.0 - 2.0 * (1.0 - s) * (1.0 - d)
                        }
                    }
                    CompositeMode::HardLight => {
                        if s < 0.5 {
                            2.0 * s * d
                        } else {
                            1.0 - 2.0 * (1.0 - s) * (1.0 - d)
                        }
                    }
                    CompositeMode::SoftLight => {
                        if s <= 0.5 {
                            d - (1.0 - 2.0 * s) * d * (1.0 - d)
                        } else {
                            let g = if d <= 0.25 { ((16.0 * d - 12.0) * d + 4.0) * d } else { d.sqrt() };
                            d + (2.0 * s - 1.0) * (g - d)
                        }
                    }
                    CompositeMode::ColorDodge => {
                        if d <= 0.0 {
                            0.0
                        } else if s >= 1.0 {
                            1.0
                        } else {
                            (d / (1.0 - s)).min(1.0)
                        }
                    }
                    CompositeMode::ColorBurn => {
                        if d >= 1.0 {
                            1.0
                        } else if s <= 0.0 {
                            0.0
                        } else {
                            1.0 - ((1.0 - d) / s).min(1.0)
                        }
                    }
                    CompositeMode::Difference => (d - s).abs(),
                    CompositeMode::Exclusion => d + s - 2.0 * d * s,
                    _ => s,
                };
            }
            let out_a = (sa + da - sa * da).clamp(0.0, 1.0);
            let mut out = [0.0, 0.0, 0.0, out_a];
            for i in 0..3 {
                out[i] = ((1.0 - da) * src[i] + (1.0 - sa) * dst[i] + sa * da * blended[i]).clamp(0.0, 1.0);
            }
            out
        }
    }
}
