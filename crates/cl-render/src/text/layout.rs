//! Shaping, line layout and caret geometry.
//!
//! A text is shaped once, in reference pixels (canvas short side = 1080), and
//! both [`layout`] and the rasterizer read that one result, so what the editor
//! measures is what is drawn.

use super::fonts::{Engine, emoji_family, emoji_runs, engine, resolve_attrs};
use cl_core::Color;
use cl_model::spans::{ActiveWord, SpanStyle, TextSpan};
use cl_model::{BubbleStyle, TextAlign, TextDirection, TextOrientation, TextSource, TextStyle, TextVAlign};
use cosmic_text::{Attrs, Buffer, LayoutGlyph, Metrics, Shaping, Wrap};
use lru::LruCache;
use serde::Serialize;
use std::hash::{Hash, Hasher};
use std::num::NonZeroUsize;
use std::sync::{Arc, Mutex, OnceLock};
use unicode_segmentation::UnicodeSegmentation;

/// Everything that decides how a text looks at rest.
#[derive(Debug, Clone, Copy)]
pub struct TextInput<'a> {
    pub content: &'a str,
    pub style: &'a TextStyle,
    pub spans: &'a [TextSpan],
    pub bubble: Option<&'a str>,
    pub bubble_style: BubbleStyle,
    pub highlight: Option<ActiveWord>,
    /// Canvas size in canvas pixels.
    pub canvas: (f32, f32),
}

impl<'a> TextInput<'a> {
    pub fn new(content: &'a str, style: &'a TextStyle, canvas: (f32, f32)) -> Self {
        Self { content, style, spans: &[], bubble: None, bubble_style: BubbleStyle::default(), highlight: None, canvas }
    }

    pub fn of(src: &'a TextSource, canvas: (f32, f32)) -> Self {
        Self {
            content: &src.content,
            style: &src.style,
            spans: &src.spans,
            bubble: src.bubble.as_deref(),
            bubble_style: src.bubble_style,
            highlight: src.highlight,
            canvas,
        }
    }

    /// Canvas pixels per reference pixel.
    pub fn ref_k(&self) -> f32 {
        (self.canvas.0.min(self.canvas.1) / 1080.0).max(1e-4)
    }
}

/// One caret stop: a grapheme, or a group that cannot be split.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClusterBox {
    /// UTF-16 offsets into the source text.
    pub start: u32,
    pub end: u32,
    pub x: f32,
    pub w: f32,
    pub rtl: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LineBox {
    /// UTF-16 offsets into the source text, without the line break.
    pub start: u32,
    pub end: u32,
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub baseline: f32,
    pub rtl: bool,
    /// The line ends with a line break in the text.
    pub hard_break: bool,
    /// In visual order, left to right.
    pub clusters: Vec<ClusterBox>,
}

/// How the straight lines are bent into the drawn picture.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Warp {
    None,
    /// `(x, y)` → `(r·sin a + dx, radius − r·cos a + dy)` with `a = x / radius`,
    /// `r = radius − y`.
    Arc {
        radius: f32,
        dx: f32,
        dy: f32,
    },
    /// Turned by 90° clockwise: `(x, y)` → `(−y, x)`.
    Quarter,
}

impl Warp {
    /// Straight coordinates → drawn coordinates.
    pub fn apply(self, x: f32, y: f32) -> (f32, f32) {
        match self {
            Self::None => (x, y),
            Self::Quarter => (-y, x),
            Self::Arc { radius, dx, dy } => {
                let (s, c) = (x / radius).sin_cos();
                let r = radius - y;
                (r * s + dx, radius - r * c + dy)
            }
        }
    }

    /// Drawn coordinates → straight coordinates.
    pub fn invert(self, x: f32, y: f32) -> (f32, f32) {
        match self {
            Self::None => (x, y),
            Self::Quarter => (y, -x),
            Self::Arc { radius, dx, dy } => {
                let (px, py) = (x - dx, radius - (y - dy));
                let r = (px * px + py * py).sqrt();
                let sg = radius.signum();
                ((px * sg).atan2(py * sg) * radius, radius - r * sg)
            }
        }
    }
}

/// Geometry of a text in canvas pixels at scale 1; the origin is the center of
/// the content box, y down.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TextLayout {
    pub width: f32,
    pub height: f32,
    /// How far outline, shadow, glow and boxes reach outside the content box.
    pub ink_margin: f32,
    /// Straight lines; `warp` says where they are drawn.
    pub lines: Vec<LineBox>,
    pub warp: Warp,
    pub missing_glyphs: bool,
}

/// Looks of a run of characters.
#[derive(Debug, Clone, Default)]
pub(super) struct RunStyle {
    pub color: Option<Color>,
    pub background: Option<Color>,
    pub underline: bool,
    pub strikethrough: bool,
    pub faux_bold: bool,
}

pub(super) struct Glyph {
    pub g: LayoutGlyph,
    /// Added to the glyph's own x.
    pub dx: f32,
    pub baseline: f32,
    /// Source character.
    pub src: u32,
    /// Position in reading order.
    pub order: u32,
    pub run: usize,
}

/// A shaped text in reference pixels; the origin is the center of the straight box.
pub(super) struct Shaped {
    /// Drawn content box (after `warp`).
    pub w: f32,
    pub h: f32,
    /// Straight box.
    pub sw: f32,
    pub sh: f32,
    pub warp: Warp,
    pub lines: Vec<LineBox>,
    pub glyphs: Vec<Glyph>,
    pub runs: Vec<RunStyle>,
    pub missing: bool,
}

/// Width of the canvas-relative wrap in reference pixels.
fn wrap_px(input: &TextInput<'_>) -> Option<f32> {
    if input.style.orientation == TextOrientation::Stacked {
        return None;
    }
    input.style.wrap_width.map(|w| (w * input.canvas.0 / input.ref_k()).max(input.style.font_size.max(1.0) * 0.5))
}

fn shape_key(input: &TextInput<'_>) -> u64 {
    let s = input.style;
    let mut h = std::collections::hash_map::DefaultHasher::new();
    input.content.hash(&mut h);
    s.font_family.hash(&mut h);
    (s.bold, s.italic, s.underline, s.strikethrough, s.case, s.align, s.valign).hash(&mut h);
    (s.direction as u8, s.orientation as u8).hash(&mut h);
    for v in [
        s.font_size,
        s.letter_spacing,
        s.line_spacing,
        s.curve,
        wrap_px(input).unwrap_or(-1.0),
        s.box_height.map_or(-1.0, |b| b * input.canvas.1 / input.ref_k()),
    ] {
        v.to_bits().hash(&mut h);
    }
    if !input.spans.is_empty() {
        serde_json::to_string(input.spans).unwrap_or_default().hash(&mut h);
    }
    h.finish()
}

type Cache = Mutex<LruCache<u64, Arc<Shaped>>>;

fn cache() -> &'static Cache {
    static C: OnceLock<Cache> = OnceLock::new();
    C.get_or_init(|| Mutex::new(LruCache::new(NonZeroUsize::new(256).unwrap_or(NonZeroUsize::MIN))))
}

pub(super) fn clear_cache() {
    if let Ok(mut c) = cache().lock() {
        c.clear();
    }
}

pub(super) fn shape(input: &TextInput<'_>) -> Option<Arc<Shaped>> {
    let key = shape_key(input);
    if let Some(s) = cache().lock().ok()?.get(&key) {
        return Some(s.clone());
    }
    let shaped = Arc::new(shape_now(&mut *engine().lock().ok()?, input));
    cache().lock().ok()?.put(key, shaped.clone());
    Some(shaped)
}

const NO_SRC: u32 = u32::MAX;

/// A paragraph as it is shaped: case-mapped, without control characters.
#[derive(Default)]
struct Para {
    text: String,
    /// Source character of every byte of `text`.
    src: Vec<u32>,
    /// Source characters covered, without the line break.
    start: u32,
    end: u32,
}

impl Para {
    fn push(&mut self, s: &str, src: u32) {
        self.text.push_str(s);
        self.src.resize(self.text.len(), src);
    }
}

fn paragraphs(content: &str, style: &TextStyle) -> Vec<Para> {
    let mark = match style.direction {
        TextDirection::Auto => "",
        TextDirection::Ltr => "\u{200E}",
        TextDirection::Rtl => "\u{200F}",
    };
    let open = |at: u32| {
        let mut p = Para { start: at, end: at, ..Para::default() };
        p.push(mark, NO_SRC);
        p
    };
    let mut out = Vec::new();
    let mut cur = open(0);
    let mut word_start = true;
    let mut buf = String::new();
    let mut it = content.chars().enumerate().peekable();
    while let Some((i, ch)) = it.next() {
        let i = i as u32;
        let crlf = ch == '\r' && it.peek().is_some_and(|n| n.1 == '\n');
        match ch {
            '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' if !crlf => {
                word_start = true;
                out.push(std::mem::replace(&mut cur, open(i + 1)));
                continue;
            }
            '\t' => cur.push("\t", i),
            c if c.is_control() => {
                // Nothing to draw; a "\r\n" pair counts as part of the break.
                if crlf {
                    continue;
                }
            }
            c => {
                buf.clear();
                style.case.map_char(c, &mut word_start, &mut buf);
                cur.push(&buf, i);
            }
        }
        cur.end = i + 1;
    }
    out.push(cur);
    for p in &mut out {
        // An empty line still has a height.
        if p.text.len() == mark.len() {
            p.push(" ", NO_SRC);
        }
    }
    out
}

/// Scripts whose letters join: stacking them one by one would break words.
fn joins(c: char) -> bool {
    matches!(u32::from(c), 0x0600..=0x07FF | 0x0840..=0x08FF | 0x1800..=0x18AF | 0xFB50..=0xFDFF | 0xFE70..=0xFEFC)
}

fn is_cjk(c: char) -> bool {
    matches!(u32::from(c), 0x2E80..=0x9FFF | 0xAC00..=0xD7AF | 0xF900..=0xFAFF | 0xFF00..=0xFFEF | 0x20000..=0x3FFFF)
}

fn shape_now(eng: &mut Engine, input: &TextInput<'_>) -> Shaped {
    let style = input.style;
    let fonts = &mut eng.fonts;
    let font_px = style.font_size.max(1.0);
    let line_px = font_px * style.line_spacing.max(0.5);
    let paras = paragraphs(input.content, style);
    let utf16: Vec<u32> = std::iter::once(0)
        .chain(input.content.chars().scan(0u32, |n, c| {
            *n += c.len_utf16() as u32;
            Some(*n)
        }))
        .collect();
    let u16_at = |i: u32| utf16.get(i as usize).or(utf16.last()).copied().unwrap_or(0);

    // Run 0 is the text's own style, run i+1 is span i.
    let base = SpanStyle::default();
    let styles: Vec<&SpanStyle> = std::iter::once(&base).chain(input.spans.iter().map(|s| &s.style)).collect();
    let mut runs: Vec<RunStyle> = Vec::with_capacity(styles.len());
    let span_text_styles: Vec<TextStyle> = styles
        .iter()
        .map(|s| TextStyle {
            font_family: s.font_family.clone().unwrap_or_else(|| style.font_family.clone()),
            bold: s.bold.unwrap_or(style.bold),
            italic: s.italic.unwrap_or(style.italic),
            letter_spacing: style.letter_spacing,
            ..TextStyle::default()
        })
        .collect();
    let mut attrs: Vec<Attrs<'_>> = Vec::with_capacity(styles.len());
    for (i, (s, ts)) in styles.iter().zip(&span_text_styles).enumerate() {
        let (mut a, faux_bold) = resolve_attrs(fonts.db(), ts);
        a = a.metadata(i);
        if let Some(k) = s.font_scale {
            a = a.metrics(Metrics::new(font_px * k, line_px * k));
        }
        attrs.push(a);
        runs.push(RunStyle {
            color: s.color,
            background: s.background,
            underline: s.underline.unwrap_or(style.underline),
            strikethrough: s.strikethrough.unwrap_or(style.strikethrough),
            faux_bold,
        });
    }
    let run_of = |src: u32| -> usize {
        if src == NO_SRC {
            return 0;
        }
        let i = input.spans.partition_point(|s| s.end <= src);
        if input.spans.get(i).is_some_and(|s| s.start <= src) { i + 1 } else { 0 }
    };
    let emoji = emoji_family(fonts.db());

    // Pieces of equal attributes over the joined paragraphs.
    let mut pieces: Vec<(String, Attrs<'_>)> = Vec::new();
    for (pi, p) in paras.iter().enumerate() {
        if pi > 0 {
            pieces.push(("\n".into(), attrs[0].clone()));
        }
        let mut at = 0;
        for (seg, is_emoji) in emoji_runs(&p.text) {
            let mut from = at;
            let mut run = run_of(p.src[at]);
            let mut flush = |a: usize, b: usize, run: usize| {
                let mut at = attrs[run].clone();
                if is_emoji && let Some(f) = emoji {
                    at = at.family(cosmic_text::Family::Name(f));
                }
                pieces.push((p.text[a..b].to_owned(), at));
            };
            for (o, _) in seg.char_indices().skip(1) {
                let r = run_of(p.src[at + o]);
                if r != run {
                    flush(from, at + o, run);
                    from = at + o;
                    run = r;
                }
            }
            at += seg.len();
            flush(from, at, run);
        }
    }
    let wrap = wrap_px(input);
    let mut buffer = Buffer::new(fonts, Metrics::new(font_px, line_px));
    buffer.set_wrap(if wrap.is_some() { Wrap::WordOrGlyph } else { Wrap::None });
    buffer.set_size(wrap, None);
    buffer.set_rich_text(
        pieces.iter().map(|(t, a)| (t.as_str(), a.clone())),
        &attrs[0],
        Shaping::Advanced,
        Some(cosmic_text::Align::Left),
    );
    buffer.shape_until_scroll(fonts, false);

    let mut lines: Vec<LineBox> = Vec::new();
    let mut glyphs: Vec<Glyph> = Vec::new();
    let mut missing = false;
    let mut rows = buffer.layout_runs().peekable();
    let mut text_h = 0f32;
    let mut first_of_para = true;
    while let Some(run) = rows.next() {
        let Some(p) = paras.get(run.line_i) else { break };
        let last_of_para = rows.peek().is_none_or(|n| n.line_i != run.line_i);
        // Blanks at a wrap hang over the edge and do not shift the line.
        let end_byte = run.glyphs.iter().map(|g| g.end).max().unwrap_or(0);
        let solid_end = if last_of_para { end_byte } else { p.text[..end_byte.min(p.text.len())].trim_end().len() };
        let real = |g: &LayoutGlyph| p.src.get(g.start).is_some_and(|s| *s != NO_SRC);
        let (mut x0, mut x1) = (f32::INFINITY, f32::NEG_INFINITY);
        for g in run.glyphs.iter().filter(|g| real(g) && g.start < solid_end) {
            x0 = x0.min(g.x);
            x1 = x1.max(g.x + g.w);
            missing |= g.glyph_id == 0 && !p.text[g.start..g.end].chars().all(|c| c.is_whitespace() || c.is_control());
        }
        if x1 < x0 {
            x0 = run.glyphs.iter().map(|g| g.x).fold(f32::INFINITY, f32::min);
            x0 = if x0.is_finite() { x0 } else { 0.0 };
            x1 = x0;
        }
        let mut line = LineBox {
            start: if first_of_para {
                p.start
            } else {
                run.glyphs.iter().filter(|g| real(g)).map(|g| p.src[g.start]).min().unwrap_or(p.end)
            },
            end: p.end,
            x: 0.0,
            y: run.line_top,
            w: x1 - x0,
            h: run.line_height,
            baseline: run.line_y,
            rtl: run.rtl,
            hard_break: last_of_para && run.line_i + 1 < paras.len(),
            clusters: clusters(p, run.glyphs, x0),
        };
        if !first_of_para && let Some(prev) = lines.last_mut() {
            prev.end = line.start;
            // The blank a line was broken at is not drawn but can hold the caret.
            let from = prev.clusters.iter().map(|c| c.end).max().unwrap_or(prev.start);
            for i in from..prev.end {
                let (at, x) = if prev.rtl {
                    (0, prev.clusters.first().map_or(0.0, |c| c.x))
                } else {
                    (prev.clusters.len(), prev.clusters.last().map_or(0.0, |c| c.x + c.w))
                };
                prev.clusters.insert(at, ClusterBox { start: i, end: i + 1, x, w: 0.0, rtl: prev.rtl });
            }
        }
        first_of_para = last_of_para;
        text_h = text_h.max(run.line_top + run.line_height);
        let first = glyphs.len();
        for g in run.glyphs.iter().filter(|g| real(g)) {
            glyphs.push(Glyph {
                dx: -x0,
                baseline: run.line_y,
                src: p.src[g.start],
                order: 0,
                run: g.metadata.min(runs.len() - 1),
                g: g.clone(),
            });
        }
        // Reading order inside the line (right-to-left text reveals from the right).
        let mut by_pos: Vec<usize> = (first..glyphs.len()).collect();
        by_pos.sort_by_key(|i| glyphs[*i].g.start);
        for (n, i) in by_pos.into_iter().enumerate() {
            glyphs[i].order = (first + n) as u32;
        }
        line.w = line.w.max(0.0);
        lines.push(line);
    }
    let mut text_w = lines.iter().map(|l| l.w).fold(0.0, f32::max);
    if text_w <= 0.0 {
        text_w = font_px * 0.3;
    }

    let mut warp = Warp::None;
    if style.orientation == TextOrientation::Stacked && !input.content.chars().any(joins) {
        let pitch = font_px * 1.08 + font_px * style.letter_spacing / 100.0;
        (text_w, text_h) = stack(style, &mut lines, &mut glyphs, input.content, pitch.max(font_px * 0.2), line_px);
    } else {
        if style.orientation == TextOrientation::Stacked {
            warp = Warp::Quarter;
        }
        let lines_h = text_h;
        if let (Some(b), Warp::None) = (style.box_height, warp) {
            // A fixed box keeps its size; longer text makes it taller.
            text_h = text_h.max(b * input.canvas.1 / input.ref_k());
            text_w = wrap.map_or(text_w, |w| text_w.max(w));
        }
        let off_y = match style.valign {
            TextVAlign::Top => 0.0,
            TextVAlign::Middle => (text_h - lines_h) * 0.5,
            TextVAlign::Bottom => text_h - lines_h,
        } - text_h * 0.5;
        let mut gi = glyphs.iter_mut().peekable();
        for l in &mut lines {
            let x = match style.align {
                TextAlign::Left => 0.0,
                TextAlign::Center => (text_w - l.w) * 0.5,
                TextAlign::Right => text_w - l.w,
            } - text_w * 0.5;
            let row = l.baseline;
            while let Some(g) = gi.next_if(|g| g.baseline == row) {
                g.dx += x;
                g.baseline += off_y;
            }
            l.x = x;
            l.y += off_y;
            l.baseline += off_y;
            for c in &mut l.clusters {
                c.x += x;
            }
        }
    }
    let (mut w, mut h) = (text_w, text_h);
    match warp {
        Warp::Quarter => (w, h) = (h, w),
        _ if style.curve.abs() >= 0.5 => {
            let theta = style.curve / 100.0 * std::f32::consts::TAU;
            // The innermost edge must not pass the center of the circle.
            let radius = (text_w / theta.abs()).max(text_h * 0.5 + font_px * 0.1) * theta.signum();
            let arc = Warp::Arc { radius, dx: 0.0, dy: 0.0 };
            let (mut lo, mut hi) = ((f32::MAX, f32::MAX), (f32::MIN, f32::MIN));
            for i in 0..=96 {
                let x = (i as f32 / 96.0 - 0.5) * text_w;
                for y in [-text_h * 0.5, text_h * 0.5] {
                    let p = arc.apply(x, y);
                    lo = (lo.0.min(p.0), lo.1.min(p.1));
                    hi = (hi.0.max(p.0), hi.1.max(p.1));
                }
            }
            (w, h) = (hi.0 - lo.0, hi.1 - lo.1);
            warp = Warp::Arc { radius, dx: -f32::midpoint(lo.0, hi.0), dy: -f32::midpoint(lo.1, hi.1) };
        }
        _ => {}
    }
    for l in &mut lines {
        l.start = u16_at(l.start);
        l.end = u16_at(l.end).max(l.start);
        for c in &mut l.clusters {
            c.start = u16_at(c.start);
            c.end = u16_at(c.end);
        }
    }
    Shaped { w, h, sw: text_w, sh: text_h, warp, lines, glyphs, runs, missing }
}

/// Caret stops of a line, in source characters, relative to the line's left edge.
fn clusters(p: &Para, glyphs: &[LayoutGlyph], x0: f32) -> Vec<ClusterBox> {
    let mut out: Vec<ClusterBox> = Vec::new();
    let mut i = 0;
    while i < glyphs.len() {
        let g = &glyphs[i];
        let (mut a, mut b) = (g.x, g.x + g.w);
        let mut n = i + 1;
        while glyphs.get(n).is_some_and(|o| o.start == g.start) {
            a = a.min(glyphs[n].x);
            b = b.max(glyphs[n].x + glyphs[n].w);
            n += 1;
        }
        i = n;
        let rtl = g.level.is_rtl();
        // Source ranges of the graphemes in this cluster ("ß" → "SS" is one).
        let mut parts: Vec<(u32, u32)> = Vec::new();
        for (o, s) in p.text[g.start..g.end].grapheme_indices(true) {
            let at = g.start + o;
            let range = p.src[at..at + s.len()].iter().filter(|s| **s != NO_SRC);
            let (Some(s0), Some(s1)) = (range.clone().min(), range.max()) else { continue };
            match parts.last_mut() {
                Some(l) if *s0 < l.1 => l.1 = l.1.max(s1 + 1),
                _ => parts.push((*s0, s1 + 1)),
            }
        }
        if parts.is_empty() {
            continue;
        }
        let w = (b - a) / parts.len() as f32;
        if rtl {
            parts.reverse();
        }
        for (k, (s, e)) in parts.into_iter().enumerate() {
            let x = a + w * k as f32 - x0;
            match out.last_mut() {
                // A case mapping that spread over several glyphs.
                Some(l) if l.start == s => {
                    let right = (l.x + l.w).max(x + w);
                    l.x = l.x.min(x);
                    l.w = right - l.x;
                    l.end = l.end.max(e);
                }
                _ => out.push(ClusterBox { start: s, end: e, x, w, rtl }),
            }
        }
    }
    // Right-to-left runs come in reading order.
    out.sort_by(|a, b| a.x.total_cmp(&b.x));
    out
}

/// Rearranges the lines into columns of upright letters. Every letter becomes
/// its own line box. Returns the size of the block.
fn stack(
    style: &TextStyle,
    lines: &mut Vec<LineBox>,
    glyphs: &mut [Glyph],
    content: &str,
    pitch: f32,
    line_px: f32,
) -> (f32, f32) {
    let rtl = content.chars().any(is_cjk);
    let columns = std::mem::take(lines);
    let blank: Vec<bool> = content.chars().map(char::is_whitespace).collect();
    let step = |c: &ClusterBox| if blank.get(c.start as usize) == Some(&true) { pitch * 0.5 } else { pitch };
    let height = |l: &LineBox| l.clusters.iter().map(step).sum::<f32>();
    let h = columns.iter().map(height).fold(pitch, f32::max);
    let w = line_px * columns.len() as f32;
    let mut from = 0;
    for (ci, col) in columns.iter().enumerate() {
        let slot = if rtl { columns.len() - 1 - ci } else { ci };
        let cx = line_px * (slot as f32 + 0.5) - w * 0.5;
        let mut y = match style.align {
            TextAlign::Left => 0.0,
            TextAlign::Center => (h - height(col)) * 0.5,
            TextAlign::Right => h - height(col),
        } - h * 0.5;
        // Half of ascent minus descent: puts the letters in the middle of a row.
        let drop = col.baseline - col.y - col.h * 0.5;
        let to = from + glyphs[from..].iter().take_while(|g| g.baseline == col.baseline).count();
        let mut letters = col.clusters.clone();
        letters.sort_by_key(|c| c.start);
        for c in &letters {
            let row = step(c);
            let baseline = y + row * 0.5 + drop;
            for g in glyphs[from..to].iter_mut().filter(|g| (c.start..c.end).contains(&g.src)) {
                g.dx += cx - (c.x + c.w * 0.5);
                g.baseline = baseline;
            }
            lines.push(LineBox {
                start: c.start,
                end: c.end,
                x: cx - c.w * 0.5,
                y,
                w: c.w,
                h: row,
                baseline,
                rtl: false,
                hard_break: false,
                clusters: vec![ClusterBox { x: cx - c.w * 0.5, rtl: false, ..c.clone() }],
            });
            y += row;
        }
        if letters.is_empty() {
            lines.push(LineBox { x: cx, y, w: 0.0, h: pitch, baseline: y + pitch * 0.5 + drop, ..col.clone() });
        } else if let Some(l) = lines.last_mut() {
            l.hard_break = col.hard_break;
        }
        from = to;
    }
    (w, h)
}

/// How far the decoration reaches outside the content box, in reference pixels.
pub(super) fn decoration_reach(style: &TextStyle) -> f32 {
    let on = |s: &cl_model::StrokeStyle| if s.enabled { s.width.max(0.0) } else { 0.0 };
    let outline = on(&style.stroke) + on(&style.stroke2);
    let glow = if style.glow.enabled { style.glow.radius } else { 0.0 };
    let shadow =
        if style.shadow.enabled { outline + style.shadow.distance.abs() + style.shadow.blur * 2.0 } else { 0.0 };
    outline.max(glow).max(shadow)
}

/// Lays a text out: size, lines and caret positions in canvas pixels.
pub fn layout(input: &TextInput<'_>) -> TextLayout {
    let k = input.ref_k();
    let Some(s) = shape(input) else {
        return TextLayout {
            width: 1.0,
            height: 1.0,
            ink_margin: 0.0,
            lines: Vec::new(),
            warp: Warp::None,
            missing_glyphs: false,
        };
    };
    let bg = &input.style.background;
    let boxed = if bg.enabled { bg.padding_x.max(bg.padding_y) } else { 0.0 };
    let bubble = super::bubble::Bubble::new(input, s.w * 0.5, s.h * 0.5, 1.0)
        .map_or(0.0, |b| (b.reach.0 - s.w * 0.5).max(b.reach.1 - s.h * 0.5));
    let lines = s
        .lines
        .iter()
        .map(|l| LineBox {
            x: l.x * k,
            y: l.y * k,
            w: l.w * k,
            h: l.h * k,
            baseline: l.baseline * k,
            clusters: l.clusters.iter().map(|c| ClusterBox { x: c.x * k, w: c.w * k, ..c.clone() }).collect(),
            ..l.clone()
        })
        .collect();
    TextLayout {
        width: s.w * k,
        height: s.h * k,
        ink_margin: decoration_reach(input.style).max(boxed).max(bubble) * k,
        lines,
        warp: match s.warp {
            Warp::Arc { radius, dx, dy } => Warp::Arc { radius: radius * k, dx: dx * k, dy: dy * k },
            w => w,
        },
        missing_glyphs: s.missing,
    }
}
