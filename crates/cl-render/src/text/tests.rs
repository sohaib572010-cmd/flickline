use super::fonts::emoji_runs;
use super::*;
use cl_model::animations::{AnimSample, GlyphMode};
use cl_model::*;
use std::hash::{Hash, Hasher};
use std::path::Path;

fn draw(content: &str, style: &TextStyle, scale: f32, anim: &AnimSample) -> Option<TextRaster> {
    rasterize(&TextInput::new(content, style, (1920.0, 1080.0)), scale, anim)
}

#[test]
fn font_catalog_detects_scripts() {
    let cat = font_catalog();
    assert!(cat.len() > 3, "no system fonts found");
    // Families named for Arabic must be detected as covering Arabic.
    for f in cat.iter().filter(|f| f.family.contains("Arabic") || f.family.contains("Naskh")) {
        assert!(f.scripts.iter().any(|s| s == "arabic"), "{} not detected as Arabic: {:?}", f.family, f.scripts);
    }
    let mut names: Vec<_> = cat.iter().map(|f| f.family.clone()).collect();
    names.dedup();
    assert_eq!(names.len(), cat.len(), "families must be unique");
}

#[test]
fn imported_font_file_loads() {
    // Any installed TrueType font stands in for a user import.
    let Some(path) = ["/usr/share/fonts", "/usr/local/share/fonts"]
        .iter()
        .filter_map(|d| std::fs::read_dir(d).ok())
        .flat_map(std::iter::Iterator::flatten)
        .filter_map(|e| std::fs::read_dir(e.path()).ok())
        .flat_map(std::iter::Iterator::flatten)
        .map(|e| e.path())
        .find(|p| p.extension().is_some_and(|x| x == "ttf"))
    else {
        eprintln!("no .ttf font installed; skipping");
        return;
    };
    let fams = font_file_families(&path).expect("parse font");
    let first = fams.first().expect("at least one family").clone();
    assert!(font_file_families(Path::new("/etc/hostname")).is_err());
    let loaded = load_font_file(&path).expect("load font");
    assert_eq!(loaded, fams);
    assert!(font_families().contains(&first));
}

#[test]
fn raster_scale_never_below_display_scale() {
    for i in 1..400 {
        let raw = i as f32 * 0.02;
        let q = quantize_scale(raw);
        assert!(q >= raw.max(0.5) - 1e-3, "{raw} -> {q}");
        assert!(q <= raw.max(0.5) * 1.19 + 1e-3, "{raw} -> {q}");
    }
    assert_eq!(quantize_scale(1.0), 1.0);
    assert_eq!(quantize_scale(2.0), 2.0);
    assert_eq!(quantize_scale(f32::NAN), 1.0);
}

#[test]
fn empty_and_huge_text_do_not_panic() {
    let style = cl_model::TextStyle::default();
    let anim = cl_model::animations::AnimSample::default();
    let _ = draw("", &style, 1.0, &anim);
    let big = cl_model::TextStyle { font_size: 400.0, ..Default::default() };
    let _ = draw("WWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWWW", &big, 8.0, &anim);
}

#[test]
fn rasterizes_with_effects() {
    let mut s = TextStyle { font_size: 40.0, ..TextStyle::default() };
    let plain = draw("Hi", &s, 1.0, &AnimSample::default()).unwrap();
    assert!(plain.width > 20 && plain.height > 20);
    let coverage: u32 = plain.rgba.chunks(4).map(|p| u32::from(p[3] > 128)).sum();
    assert!(coverage > 50, "glyphs drawn: {coverage}");
    s.stroke.enabled = true;
    s.shadow.enabled = true;
    s.background.enabled = true;
    s.glow.enabled = true;
    let fancy = draw("Hi", &s, 1.0, &AnimSample::default()).unwrap();
    let cov2: u32 = fancy.rgba.chunks(4).map(|p| u32::from(p[3] > 128)).sum();
    assert!(cov2 > coverage);
    // Typewriter at 0 reveals nothing.
    let a = AnimSample { glyph: GlyphMode::Typewriter, reveal: 0.0, ..AnimSample::default() };
    let none = draw("Hi", &TextStyle { font_size: 40.0, ..TextStyle::default() }, 1.0, &a).unwrap();
    assert!(none.rgba.chunks(4).all(|p| p[3] == 0));
}

#[test]
fn emoji_runs_keep_sequences_together() {
    let r = emoji_runs("Hi 👋🏽 ✓ ❤️ 👨‍👩‍👧!");
    let e: Vec<&str> = r.iter().filter(|x| x.1).map(|x| x.0).collect();
    assert_eq!(e, vec!["👋🏽", "❤️", "👨‍👩‍👧"]);
    assert!(r.iter().any(|x| !x.1 && x.0.contains('✓')), "plain ✓ stays text");
}

#[test]
fn emoji_stickers_render_visible_color_pixels() {
    let s = TextStyle { font_size: 160.0, ..TextStyle::default() };
    for emoji in ["😀", "🔥", "🎉", "🍕", "⭐"] {
        let r = draw(emoji, &s, 1.0, &AnimSample::default()).unwrap();
        let pixels = r.rgba.as_chunks::<4>().0;
        let opaque: usize = pixels.iter().filter(|p| p[3] > 128).count();
        assert!(opaque > 500, "emoji {emoji} rendered too few pixels: {opaque}");
        // Verify color emoji actually has non-monochrome colorful pixels (R != B or R != G).
        let colorful: usize =
            pixels.iter().filter(|p| p[3] > 128 && (p[0].abs_diff(p[2]) > 20 || p[0].abs_diff(p[1]) > 20)).count();
        assert!(colorful > 200, "emoji {emoji} was not rendered in color: colorful={colorful}");
    }
}

#[test]
fn changing_fonts_including_bold_single_weight_produces_distinct_rasters() {
    let mut seen = std::collections::HashSet::new();
    for fam in ["Sans", "Serif", "Monospace", "Lobster", "Pacifico", "Bebas Neue", "Playfair Display"] {
        let s = TextStyle { font_family: fam.into(), font_size: 72.0, bold: true, ..TextStyle::default() };
        let r = draw("Hello World", &s, 1.0, &AnimSample::default()).unwrap();
        let opaque: usize = r.rgba.as_chunks::<4>().0.iter().filter(|p| p[3] > 128).count();
        assert!(opaque > 200, "font {fam} produced empty raster");
        let mut h = std::collections::hash_map::DefaultHasher::new();
        r.width.hash(&mut h);
        r.height.hash(&mut h);
        r.rgba.hash(&mut h);
        assert!(seen.insert(h.finish()), "font {fam} rendered identically to another family (fallback bug)");
    }
}

const HD: (f32, f32) = (1920.0, 1080.0);

fn styled(f: impl FnOnce(&mut TextStyle)) -> TextStyle {
    let mut s = TextStyle { font_family: "Inter".into(), font_size: 60.0, ..TextStyle::default() };
    f(&mut s);
    s
}

fn lay(content: &str, style: &TextStyle) -> TextLayout {
    layout(&TextInput::new(content, style, HD))
}

/// Every UTF-16 offset of the text is a caret stop or inside a cluster, once.
fn assert_covers(content: &str, l: &TextLayout) {
    let mut seen = vec![0u8; content.encode_utf16().count()];
    for line in &l.lines {
        assert!(line.start <= line.end);
        let mut x = f32::NEG_INFINITY;
        for c in &line.clusters {
            assert!(c.x >= x - 0.01, "clusters go left to right");
            x = c.x;
            assert!(c.start >= line.start && c.end <= line.end.max(c.start + 1), "{c:?} outside {line:?}");
            for i in c.start..c.end {
                seen[i as usize] += 1;
            }
        }
    }
    let mut at = 0;
    for ch in content.chars() {
        let want = u8::from(ch != '\n');
        assert_eq!(seen[at], want, "offset {at} ({ch:?}) of {content:?}");
        at += ch.len_utf16();
    }
}

#[test]
fn every_character_has_one_caret_box() {
    let wrapped = styled(|s| s.wrap_width = Some(0.3));
    let plain = styled(|_| {});
    for t in [
        "Hello world",
        "one two three four five six seven eight nine",
        "مرحبا بالعالم هذا نص طويل يمتد على أكثر من سطر",
        "Flickline محرر فيديو 2026 جديد",
        "日本語のテキストは単語の間に空白がありません",
        "Hi 👋🏽 family 👨‍👩‍👧 ❤️ flag 🇪🇬 end",
        "a\n\nb\n",
        "\n",
        "e\u{301}galite\u{301} office ffi",
        "trailing   ",
    ] {
        for s in [&plain, &wrapped] {
            let l = lay(t, s);
            assert_covers(t, &l);
            assert!(l.width > 0.0 && l.height > 0.0);
        }
        assert!(!lay(t, &plain).missing_glyphs, "{t}");
    }
}

#[test]
fn case_mapping_keeps_source_offsets() {
    let s = styled(|s| s.case = TextCase::Upper);
    let l = lay("straße x", &s);
    assert_covers("straße x", &l);
    let sharp = l.lines[0].clusters.iter().find(|c| c.start == 4).unwrap();
    let r = l.lines[0].clusters.iter().find(|c| c.start == 2).unwrap();
    assert!(sharp.end == 5 && sharp.w > r.w * 1.4, "SS is one stop: {sharp:?} {r:?}");
}

#[test]
fn wrapping_stays_inside_the_box_and_breaks_at_spaces() {
    let s = styled(|s| s.wrap_width = Some(0.25));
    let t = "The quick brown fox jumps over the lazy dog";
    let l = lay(t, &s);
    assert!(l.lines.len() >= 3);
    assert!(l.width <= 0.25 * 1920.0 + 0.5);
    for w in l.lines.windows(2) {
        assert_eq!(w[0].end, w[1].start);
        assert!(!w[0].hard_break);
        assert_eq!(&t[w[0].end as usize - 1..w[0].end as usize], " ");
    }
    // Same canvas share on a portrait canvas.
    let p = layout(&TextInput::new(t, &s, (1080.0, 1920.0)));
    assert!(p.width <= 0.25 * 1080.0 + 0.5);
    // A fixed box keeps width and height.
    let b = styled(|s| {
        s.wrap_width = Some(0.5);
        s.box_height = Some(0.5);
        s.valign = TextVAlign::Bottom;
    });
    let l = lay("one line", &b);
    assert!((l.width - 960.0).abs() < 0.5 && (l.height - 540.0).abs() < 0.5);
    let last = l.lines.last().unwrap();
    assert!((last.y + last.h - 270.0).abs() < 0.5);
}

#[test]
fn direction_and_alignment_place_lines() {
    let t = "a much longer first line\nshort";
    for (align, want) in [(TextAlign::Left, -1.0f32), (TextAlign::Center, 0.0), (TextAlign::Right, 1.0)] {
        let l = lay(t, &styled(|s| s.align = align));
        let (long, short) = (&l.lines[0], &l.lines[1]);
        let free = (long.w - short.w) * 0.5;
        let mid = short.x + short.w * 0.5;
        assert!((mid - want * free).abs() < 0.5, "{align:?}: {mid}");
        // The pixels follow: center of ink of the lower half.
        let r = draw(t, &styled(|s| s.align = align), 1.0, &AnimSample::default()).unwrap();
        let (mut sum, mut n) = (0f64, 0f64);
        for (i, p) in r.rgba.chunks(4).enumerate().skip((r.width * (r.height / 2 + 6)) as usize) {
            if p[3] > 128 {
                sum += (i as u32 % r.width) as f64 - f64::from(r.width) * 0.5;
                n += 1.0;
            }
        }
        assert!((sum / n - f64::from(want * free)).abs() < 8.0, "{align:?} ink at {}", sum / n);
    }
    let ltr = lay("abc", &styled(|s| s.direction = TextDirection::Rtl));
    assert!(ltr.lines[0].rtl);
    assert!(!lay("مرحبا", &styled(|s| s.direction = TextDirection::Ltr)).lines[0].rtl);
    assert!(lay("مرحبا abc", &styled(|_| {})).lines[0].rtl);
}

#[test]
fn trailing_newline_opens_an_empty_line() {
    let s = styled(|_| {});
    let one = lay("abc", &s);
    let two = lay("abc\n", &s);
    assert_eq!(two.lines.len(), 2);
    assert!(two.lines[0].hard_break && two.lines[1].clusters.is_empty());
    assert_eq!((two.lines[1].start, two.lines[1].end), (4, 4));
    assert!((two.height - one.height * 2.0).abs() < 0.5);
}

fn color_at(r: &TextRaster, f: impl Fn(&[u8]) -> bool) -> usize {
    r.rgba.chunks(4).filter(|p| p[3] > 200 && f(p)).count()
}

fn draw_input(i: &TextInput<'_>) -> TextRaster {
    rasterize(i, 1.0, &AnimSample::default()).unwrap()
}

#[test]
fn spans_color_and_scale_their_characters() {
    let s = styled(|_| {});
    let red = SpanStyle { color: Some(cl_core::Color::rgba(1.0, 0.0, 0.0, 1.0)), ..Default::default() };
    let spans = [TextSpan { start: 6, end: 11, style: red.clone() }];
    let r = draw_input(&TextInput { spans: &spans, ..TextInput::new("Hello world", &s, HD) });
    let is_red = |p: &[u8]| p[0] > 200 && p[1] < 60;
    let is_white = |p: &[u8]| p[0] > 200 && p[1] > 200;
    assert!(color_at(&r, is_red) > 300 && color_at(&r, is_white) > 300);
    // The first half has no red, the second no white.
    let half = |left: bool, f: &dyn Fn(&[u8]) -> bool| {
        r.rgba
            .chunks(4)
            .enumerate()
            .filter(|(i, p)| ((*i as u32 % r.width) < r.width * 2 / 5) == left && p[3] > 200 && f(p))
            .count()
    };
    assert_eq!(half(true, &is_red), 0);
    let big = [TextSpan { start: 0, end: 5, style: SpanStyle { font_scale: Some(2.0), ..Default::default() } }];
    let (a, b) = (lay("Hello world", &s), layout(&TextInput { spans: &big, ..TextInput::new("Hello world", &s, HD) }));
    assert!(b.height > a.height * 1.8 && b.width > a.width * 1.3);
    let mark = SpanStyle { background: Some(cl_core::Color::rgba(0.0, 0.0, 1.0, 1.0)), ..Default::default() };
    let spans = [TextSpan { start: 0, end: 5, style: mark }];
    let r = draw_input(&TextInput { spans: &spans, ..TextInput::new("Hello world", &s, HD) });
    assert!(color_at(&r, |p| p[2] > 200 && p[0] < 60) > 2000);
}

#[test]
fn second_outline_and_hollow_text() {
    let s = styled(|s| {
        s.stroke = StrokeStyle { enabled: true, color: cl_core::Color::rgba(1.0, 0.0, 0.0, 1.0), width: 6.0 };
        s.stroke2 = StrokeStyle { enabled: true, color: cl_core::Color::rgba(0.0, 0.0, 1.0, 1.0), width: 6.0 };
        s.text_opacity = 0.0;
    });
    let r = draw("O", &s, 1.0, &AnimSample::default()).unwrap();
    assert!(color_at(&r, |p| p[0] > 200 && p[2] < 60) > 200);
    assert!(color_at(&r, |p| p[2] > 200 && p[0] < 60) > 200);
    // The stem of an "l" is see-through.
    let l = draw("l", &TextStyle { font_size: 300.0, ..s.clone() }, 1.0, &AnimSample::default()).unwrap();
    let mid = (l.height / 2 * l.width + l.width / 2) as usize * 4;
    assert!(l.rgba[mid + 3] < 20, "{:?}", &l.rgba[mid..mid + 4]);
}

#[test]
fn gradient_follows_its_angle() {
    let s = styled(|s| {
        s.font_size = 200.0;
        s.gradient_angle = 0.0;
        s.gradient_stops = vec![
            GradientStop { pos: 0.0, color: cl_core::Color::rgba(1.0, 0.0, 0.0, 1.0) },
            GradientStop { pos: 1.0, color: cl_core::Color::rgba(0.0, 0.0, 1.0, 1.0) },
        ];
    });
    let r = draw("MMMM", &s, 1.0, &AnimSample::default()).unwrap();
    let w = r.width as usize;
    let avg = |from: usize, to: usize, ch: usize| {
        let v: Vec<f32> = r
            .rgba
            .chunks(4)
            .enumerate()
            .filter(|(i, p)| (from..to).contains(&(i % w)) && p[3] > 250)
            .map(|(_, p)| f32::from(p[ch]))
            .collect();
        v.iter().sum::<f32>() / v.len().max(1) as f32
    };
    assert!(avg(0, w / 4, 0) > 180.0 && avg(w * 3 / 4, w, 0) < 80.0);
}

#[test]
fn curves_bend_and_come_back() {
    let straight = lay("Around the world", &styled(|_| {}));
    for curve in [-100.0, -40.0, 25.0, 60.0, 100.0] {
        let s = styled(|s| s.curve = curve);
        let l = lay("Around the world", &s);
        assert!(l.height > straight.height, "{curve}");
        for (x, y) in [(-100.0, -20.0), (0.0, 0.0), (150.0, 25.0)] {
            let (px, py) = l.warp.apply(x, y);
            let (bx, by) = l.warp.invert(px, py);
            assert!((bx - x).abs() < 0.1 && (by - y).abs() < 0.1, "{curve}: {x},{y} -> {bx},{by}");
            assert!(px.abs() <= l.width * 0.5 + 1.0 && py.abs() <= l.height * 0.5 + 1.0);
        }
        let r = draw("Around the world", &s, 1.0, &AnimSample::default()).unwrap();
        assert!(color_at(&r, |_| true) > 2000, "{curve}");
    }
}

#[test]
fn stacked_text_runs_down() {
    let s = styled(|s| s.orientation = TextOrientation::Stacked);
    let l = lay("日本語\n縦", &s);
    assert_eq!(l.lines.len(), 4);
    assert!(l.lines[0].y < l.lines[1].y && l.lines[1].y < l.lines[2].y);
    assert!(l.lines[3].x < l.lines[0].x, "columns go right to left");
    assert!(color_at(&draw("日本語\n縦", &s, 1.0, &AnimSample::default()).unwrap(), |_| true) > 500);
    // Joined letters turn as a line instead.
    let l = lay("مرحبا", &s);
    assert_eq!(l.warp, Warp::Quarter);
    assert!(l.height > l.width);
    assert!(color_at(&draw("مرحبا", &s, 1.0, &AnimSample::default()).unwrap(), |_| true) > 300);
}

#[test]
fn every_bubble_shape_is_drawn_and_differs() {
    let s = styled(|_| {});
    let mut seen = std::collections::HashSet::new();
    for id in [
        "rounded",
        "pill",
        "speech",
        "speechLeft",
        "thought",
        "burst",
        "banner",
        "tag",
        "hexagon",
        "circle",
        "underline",
        "brackets",
    ] {
        let i = TextInput { bubble: Some(id), ..TextInput::new("Hello there", &s, HD) };
        let r = draw_input(&i);
        let bare = draw("Hello there", &s, 1.0, &AnimSample::default()).unwrap();
        assert!(color_at(&r, |_| true) > color_at(&bare, |_| true) + 500, "{id}");
        // Nothing may be cut off at the edge.
        let w = r.width as usize;
        let border = r
            .rgba
            .chunks(4)
            .enumerate()
            .filter(|(i, _)| i % w == 0 || i % w == w - 1 || i / w == 0 || i / w == r.height as usize - 1);
        assert!(border.clone().all(|(_, p)| p[3] < 40), "{id} is cut off");
        let mut h = std::collections::hash_map::DefaultHasher::new();
        r.rgba.hash(&mut h);
        assert!(seen.insert(h.finish()), "{id}");
        assert!(layout(&i).ink_margin > 10.0);
    }
}

#[test]
fn highlighted_word_stands_out() {
    let s = styled(|_| {});
    for mode in [HighlightMode::Karaoke, HighlightMode::Pop, HighlightMode::Box] {
        let style = WordHighlight { color: cl_core::Color::rgba(1.0, 0.0, 0.0, 1.0), mode, ..Default::default() };
        let i = TextInput {
            highlight: Some(ActiveWord { start: 4, end: 7, style }),
            ..TextInput::new("one two three", &s, HD)
        };
        assert!(color_at(&draw_input(&i), |p| p[0] > 200 && p[1] < 60) > 100, "{mode:?}");
        assert_eq!(layout(&i), lay("one two three", &s), "the text does not move");
    }
}

#[test]
fn very_long_text_is_drawn_smaller_not_dropped() {
    let s = styled(|s| s.font_size = 120.0);
    let t = "word ".repeat(100);
    let r = draw(&t, &s, 1.0, &AnimSample::default()).unwrap();
    assert!(r.width <= 8192 && r.scale < 1.0);
    assert!(color_at(&r, |_| true) > 5000);
    let l = lay(&t, &s);
    assert!((r.width as f32 / r.scale - l.width).abs() < 60.0);
}

#[test]
fn right_to_left_text_is_typed_from_the_right() {
    let s = styled(|_| {});
    let a = AnimSample { glyph: GlyphMode::Typewriter, reveal: 0.3, ..AnimSample::default() };
    let r = draw("مرحبا بالعالم", &s, 1.0, &a).unwrap();
    let w = r.width as usize;
    let left = r.rgba.chunks(4).enumerate().filter(|(i, p)| i % w < w / 2 && p[3] > 100).count();
    let right = r.rgba.chunks(4).enumerate().filter(|(i, p)| i % w >= w / 2 && p[3] > 100).count();
    assert!(right > 100 && left == 0, "{left} {right}");
}
