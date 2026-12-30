//! Golden-image tests (§21.1): deterministic scenes rendered headless and
//! compared to PNG goldens with PSNR ≥ 40 dB. `UPDATE_GOLDENS=1` regenerates.
//! Missing goldens are written on first run. Every scene also carries
//! golden-independent pixel assertions.
#![allow(clippy::expect_used)]

use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{Color, MediaId, Time, Vec2};
use cl_model::eval::evaluate;
use cl_model::*;
use cl_render::effects::{ShaderDef, ShaderKind, ShaderLibrary};
use cl_render::*;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};

const W: u32 = 320;
const H: u32 = 180;

/// SMPTE-ish 8 bars + a luma ramp, as limited-range BT.709 I420.
fn bars(w: u32, h: u32, key: u64) -> SourceFrame {
    let colors: [[f32; 3]; 8] = [
        [0.75, 0.75, 0.75],
        [0.75, 0.75, 0.0],
        [0.0, 0.75, 0.75],
        [0.0, 0.75, 0.0],
        [0.75, 0.0, 0.75],
        [0.75, 0.0, 0.0],
        [0.0, 0.0, 0.75],
        [0.0, 0.0, 0.0],
    ];
    let m = YuvMatrix::Bt709.rgb_to_ycbcr();
    let px = |x: u32, y: u32| -> [f32; 3] {
        if y > h * 3 / 4 {
            let v = x as f32 / w as f32;
            [v, v, v]
        } else {
            colors[((x * 8) / w).min(7) as usize]
        }
    };
    let ycc = |c: [f32; 3]| -> [f32; 3] {
        let f = |r: &[f32; 3]| r[0] * c[0] + r[1] * c[1] + r[2] * c[2];
        [f(&m[0]), f(&m[1]), f(&m[2])]
    };
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    let mut y = vec![0u8; (w * h) as usize];
    let mut u = vec![0u8; (cw * ch) as usize];
    let mut v = vec![0u8; (cw * ch) as usize];
    for j in 0..h {
        for i in 0..w {
            let c = ycc(px(i, j));
            y[(j * w + i) as usize] = (16.0 + 219.0 * c[0]).round() as u8;
        }
    }
    for j in 0..ch {
        for i in 0..cw {
            let c = ycc(px(i * 2, j * 2));
            u[(j * cw + i) as usize] = (128.0 + 224.0 * c[1]).round() as u8;
            v[(j * cw + i) as usize] = (128.0 + 224.0 * c[2]).round() as u8;
        }
    }
    SourceFrame {
        key,
        width: w,
        height: h,
        data: SourceData::Yuv420 {
            y,
            u,
            v,
            y_stride: w,
            c_stride: cw,
            matrix: YuvMatrix::Bt709,
            range: ColorRange::Limited,
            transfer: Transfer::Bt709,
        },
    }
}

/// Solid-color RGBA image with a transparent border.
fn solid(w: u32, h: u32, c: [u8; 3], key: u64) -> SourceFrame {
    let mut data = vec![0u8; (w * h * 4) as usize];
    for j in 0..h {
        for i in 0..w {
            let inside = i >= 4 && j >= 4 && i < w - 4 && j < h - 4;
            let o = ((j * w + i) * 4) as usize;
            if inside {
                data[o..o + 4].copy_from_slice(&[c[0], c[1], c[2], 255]);
            }
        }
    }
    SourceFrame { key, width: w, height: h, data: SourceData::Rgba8 { data } }
}

const NEXT: Time = Time(i64::MAX);

struct Synth {
    frames: HashMap<MediaId, Arc<SourceFrame>>,
}

impl FrameProvider for Synth {
    fn stabilization(&self, _req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        None
    }
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        // Halfway to the next picture: that one is the image.
        let media = if req.time == NEXT { MediaId::from_u128(2) } else { req.media };
        self.frames.get(&media).cloned()
    }
    fn next_frame(&self, _req: &FrameRequest) -> Option<(Time, f32)> {
        Some((NEXT, 0.5))
    }
    fn source_size(&self, media: MediaId) -> Option<(u32, u32)> {
        self.frames.get(&media).map(|f| (f.width, f.height))
    }
    fn lut(&self, id: &str) -> Option<Arc<Lut3d>> {
        // "invert" test LUT.
        (id == "test.invert").then(|| {
            let mut l = cl_render::lut::identity(9);
            for c in &mut l.data {
                *c = [1.0 - c[0], 1.0 - c[1], 1.0 - c[2]];
            }
            Arc::new(l)
        })
    }
}

fn library() -> ShaderLibrary {
    ShaderLibrary::new([
        ShaderDef {
            id: "transition.mix".into(),
            name: "Mix".into(),
            category: "Basic".into(),
            kind: ShaderKind::Transition,
            params: vec![],
            colors: vec![],
            default_duration: 0.5,
            wgsl:
                "fn transition(uv: vec2<f32>) -> vec4<f32> { return mix(sample_src(uv), sample_to(uv), fx.progress); }"
                    .into(),
        },
        ShaderDef {
            id: "test.invert".into(),
            name: "Invert".into(),
            category: "Basic".into(),
            kind: ShaderKind::Effect,
            params: vec![],
            colors: vec![],
            default_duration: 3.0,
            wgsl:
                "fn effect(uv: vec2<f32>) -> vec4<f32> { let c = sample_src(uv); return vec4<f32>(1.0 - c.rgb, c.a); }"
                    .into(),
        },
    ])
}

fn renderer() -> Option<&'static Mutex<Renderer>> {
    static R: OnceLock<Option<Mutex<Renderer>>> = OnceLock::new();
    R.get_or_init(|| {
        let ctx = GpuContext::new(&AdapterPref::Auto).ok()?;
        eprintln!("golden tests on {} ({})", ctx.info.name, ctx.info.backend);
        Renderer::new(ctx, library()).ok().map(Mutex::new)
    })
    .as_ref()
}

fn asset(id: MediaId, kind: MediaKind, w: u32, h: u32) -> MediaAsset {
    MediaAsset {
        id,
        name: "s".into(),
        path: "/synthetic".into(),
        rel_path: None,
        kind,
        info: ProbeInfo { duration: Time::from_secs(10), width: w, height: h, has_video: true, ..Default::default() },
        content_hash: "s".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    }
}

struct Scene {
    project: Project,
    provider: Synth,
}

fn base_scene() -> (Scene, MediaId, MediaId) {
    let mut p = new_project("golden");
    p.settings.canvas = Canvas { width: 1920, height: 1080, preset: AspectPreset::R16x9 };
    let bars_id = MediaId::from_u128(1);
    let red_id = MediaId::from_u128(2);
    for a in [asset(bars_id, MediaKind::Video, 320, 180), asset(red_id, MediaKind::Image, 160, 160)] {
        p.media.insert(a.id, a);
    }
    let mut frames = HashMap::new();
    frames.insert(bars_id, Arc::new(bars(320, 180, 1)));
    frames.insert(red_id, Arc::new(solid(160, 160, [230, 40, 30], 2)));
    (Scene { project: p, provider: Synth { frames } }, bars_id, red_id)
}

fn add(p: &mut Project, clip: Clip, target: TrackTarget) -> cl_core::ClipId {
    let id = clip.id;
    let at = clip.start;
    apply(p, &Command::InsertClips { at, track: target, clips: vec![clip], mode: Default::default() }).expect("insert");
    id
}

fn media_clip(id: MediaId, start: i64, dur: i64) -> Clip {
    let mut c = Clip::new("c", Time::from_secs(start), Time::from_secs(dur), ClipKind::Media(MediaClip::new(id)));
    c.id = cl_core::ClipId::new();
    c
}

fn render(scene: &Scene, t: Time) -> Option<Vec<u8>> {
    let r = renderer()?;
    let mut r = r.lock().ok()?;
    let f = evaluate(&scene.project, t);
    let (w, h, data) =
        r.render_rgba8(&f, &scene.provider, RenderOptions { width: W, height: H, quality: Quality::Full }).ok()?;
    assert_eq!((w, h), (W, H));
    if let Ok(dir) = std::env::var("FLICKLINE_DUMP") {
        static N: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let n = N.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let _ = image::save_buffer(
            format!("{dir}/render_{n}_{}.png", std::thread::current().name().unwrap_or("x").replace("::", "_")),
            &data,
            W,
            H,
            image::ExtendedColorType::Rgba8,
        );
    }
    Some(data)
}

fn px(img: &[u8], x: u32, y: u32) -> [u8; 4] {
    let o = ((y * W + x) * 4) as usize;
    [img[o], img[o + 1], img[o + 2], img[o + 3]]
}

fn close(a: [u8; 4], b: [u8; 3], tol: i32) -> bool {
    (0..3).all(|i| (i32::from(a[i]) - i32::from(b[i])).abs() <= tol)
}

fn psnr(a: &[u8], b: &[u8]) -> f64 {
    let mse: f64 = a.iter().zip(b).map(|(x, y)| (f64::from(*x) - f64::from(*y)).powi(2)).sum::<f64>() / a.len() as f64;
    if mse == 0.0 { 99.0 } else { 10.0 * (255.0f64 * 255.0 / mse).log10() }
}

fn check_golden(name: &str, img: &[u8]) {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/goldens");
    let path = dir.join(format!("{name}.png"));
    let update = std::env::var("UPDATE_GOLDENS").is_ok_and(|v| v == "1");
    if update || !path.exists() {
        image::save_buffer(&path, img, W, H, image::ExtendedColorType::Rgba8).expect("write golden");
        eprintln!("wrote golden {}", path.display());
        return;
    }
    let golden = image::open(&path).expect("read golden").to_rgba8();
    let p = psnr(img, golden.as_raw());
    if p < 40.0 {
        let _ = image::save_buffer(dir.join(format!("{name}.actual.png")), img, W, H, image::ExtendedColorType::Rgba8);
    }
    assert!(p >= 40.0, "{name}: PSNR {p:.2} dB < 40 dB");
}

macro_rules! need_gpu {
    ($e:expr) => {
        match $e {
            Some(v) => v,
            None => {
                eprintln!("no GPU adapter available; skipping");
                return;
            }
        }
    };
}

#[test]
fn bars_fullframe_decode_is_accurate() {
    let (mut s, bars_id, _) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    // 75% white bar, yellow, cyan ... (sRGB 191).
    assert!(close(px(&img, 10, 40), [191, 191, 191], 4), "{:?}", px(&img, 10, 40));
    assert!(close(px(&img, 60, 40), [191, 191, 0], 4), "{:?}", px(&img, 60, 40));
    assert!(close(px(&img, 100, 40), [0, 191, 191], 4), "{:?}", px(&img, 100, 40));
    assert!(close(px(&img, 300, 40), [0, 0, 0], 4));
    check_golden("bars", &img);
}

#[test]
fn transform_opacity_over_background() {
    let (mut s, _, red) = base_scene();
    s.project.settings.background = CanvasFill::Color { color: Color::from_hex("#204080").unwrap_or_default() };
    let mut c = media_clip(red, 0, 5);
    if let Some(v) = c.visual_mut() {
        v.scale = Animatable::constant(Vec2::splat(0.5));
        v.rotation = Animatable::constant(30.0);
        v.opacity = Animatable::constant(0.5);
        v.position = Animatable::constant(Vec2::new(0.4, 0.0));
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    // Background visible at the left.
    assert!(close(px(&img, 20, 90), [0x20, 0x40, 0x80], 2), "{:?}", px(&img, 20, 90));
    // Center of the moved square: 50% red over blue (blend in linear light).
    let c = px(&img, (W as f32 * 0.7) as u32, 90);
    assert!(c[0] > 150 && c[2] > 60 && c[2] < 120, "{c:?}");
    check_golden("transform", &img);
}

#[test]
fn blend_modes_multiply_and_screen() {
    for (mode, name) in [
        (BlendMode::Multiply, "blend_multiply"),
        (BlendMode::Screen, "blend_screen"),
        (BlendMode::Difference, "blend_difference"),
    ] {
        let (mut s, bars_id, red) = base_scene();
        add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
        let mut c = media_clip(red, 0, 5);
        if let Some(v) = c.visual_mut() {
            v.blend_mode = mode;
            v.scale = Animatable::constant(Vec2::splat(1.5));
        }
        add(&mut s.project, c, TrackTarget::Auto);
        let img = need_gpu!(render(&s, Time::from_secs(1)));
        let centre = px(&img, 160, 40);
        match mode {
            // Multiply of red (230,40,30) over the cyan-ish/green bars darkens.
            BlendMode::Multiply => assert!(centre[1] < 60, "{centre:?}"),
            BlendMode::Screen => assert!(centre[0] > 220, "{centre:?}"),
            _ => {}
        }
        check_golden(name, &img);
    }
}

#[test]
fn text_layer_renders_with_stroke() {
    let (mut s, bars_id, _) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    let mut t = TextClip::new("Cutline");
    // A bundled font (assets/fonts/inter): identical on every machine, unlike
    // the generic "Sans", which resolves to whatever the system provides.
    t.style.font_family = "Inter".into();
    t.style.font_size = 300.0;
    t.style.bold = true;
    t.style.stroke.enabled = true;
    t.style.stroke.width = 30.0;
    t.style.color = Color::WHITE;
    let mut clip = Clip::new("t", Time::ZERO, Time::from_secs(5), ClipKind::Text(t));
    clip.id = cl_core::ClipId::new();
    add(&mut s.project, clip, TrackTarget::Auto);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    // Somewhere in the text band there must be pure-white fill and black stroke.
    let row: Vec<[u8; 4]> =
        (20..300).flat_map(|x| (70..110).map(move |y| (x, y))).map(|(x, y)| px(&img, x, y)).collect();
    assert!(row.iter().any(|p| close(*p, [255, 255, 255], 8)), "no white fill");
    assert!(row.iter().any(|p| close(*p, [0, 0, 0], 20)), "no stroke");
    check_golden("text", &img);
}

#[test]
fn mask_chroma_lut_effect() {
    let (mut s, bars_id, red) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    // Red square keyed out by chroma (key = its own red) -> invisible.
    let mut c = media_clip(red, 0, 5);
    if let Some(m) = c.media_mut() {
        m.chroma_key = Some(ChromaKey {
            color: Color::rgba(230.0 / 255.0, 40.0 / 255.0, 30.0 / 255.0, 1.0),
            intensity: 40.0,
            edge_feather: 5.0,
            ..ChromaKey::default()
        });
        m.visual.position = Animatable::constant(Vec2::new(-0.6, 0.0));
    }
    add(&mut s.project, c, TrackTarget::Auto);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    // Where the keyed square sits we see the underlying bars (white bar at x≈64*0.2).
    assert!(
        close(px(&img, 64, 90), [191, 191, 0], 10) || close(px(&img, 64, 90), [191, 191, 191], 10),
        "{:?}",
        px(&img, 64, 90)
    );
    check_golden("chroma", &img);

    // Circle mask + invert LUT + invert effect cancel to the original inside the circle.
    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(m) = c.media_mut() {
        m.mask = Some(Mask::new(MaskShape::Circle));
        m.filter = Some(FilterInstance::new("test.invert"));
        m.effects.push(EffectInstance::new("test.invert"));
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    assert!(close(px(&img, 180, 80), [191, 0, 191], 6), "{:?}", px(&img, 180, 80));
    assert!(close(px(&img, 5, 5), [0, 0, 0], 2), "outside the mask is the black background");
    check_golden("mask_lut_effect", &img);
}

#[test]
fn transition_mix_midpoint() {
    let (mut s, bars_id, red) = base_scene();
    let a = add(&mut s.project, media_clip(bars_id, 0, 4), TrackTarget::Main);
    let mut b = media_clip(red, 4, 4);
    if let Some(v) = b.visual_mut() {
        v.scale = Animatable::constant(Vec2::splat(3.0));
    }
    add(&mut s.project, b, TrackTarget::Main);
    apply(
        &mut s.project,
        &Command::SetTransition { clip: a, transition: Some(Transition::new("transition.mix", Time::from_secs(2))) },
    )
    .expect("transition");
    let img = need_gpu!(render(&s, Time::from_secs(4)));
    // Midpoint: roughly 50/50 of bars and red.
    let p = px(&img, 300, 40);
    assert!(p[0] > 90 && p[0] < 170, "{p:?}");
    check_golden("transition_mix", &img);
}

#[test]
fn adjustments_change_pixels() {
    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(m) = c.media_mut() {
        m.adjustment.saturation = Animatable::constant(-100.0);
        m.adjustment.contrast = Animatable::constant(20.0);
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    let p = px(&img, 60, 40);
    // Fully desaturated yellow bar -> grey.
    assert!((i32::from(p[0]) - i32::from(p[2])).abs() < 6, "{p:?}");
    check_golden("adjust", &img);
}

#[test]
fn i420_readback_roundtrip() {
    let (mut s, bars_id, _) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    let r = need_gpu!(renderer());
    let mut r = r.lock().expect("lock");
    let f = evaluate(&s.project, Time::from_secs(1));
    let tex = r.render(&f, &s.provider, RenderOptions { width: W, height: H, quality: Quality::Full }).expect("render");
    let i420 = r.read_i420(&tex).expect("i420");
    assert_eq!(i420.width, W);
    // Y of the 75% white bar ≈ 16 + 219*0.75 = 180.
    let y = i420.data[(40 * i420.y_stride + 10) as usize];
    assert!((i32::from(y) - 180).abs() <= 3, "Y={y}");
    // Black bar Y ≈ 16.
    let y = i420.data[(40 * i420.y_stride + 300) as usize];
    assert!((i32::from(y) - 16).abs() <= 2, "Y={y}");
}

#[test]
fn motion_blur_smears_along_movement() {
    // A red square crossing the canvas in one second (~640 px/s at 1080p
    // scale). Without motion blur the edges are hard; with a 360° shutter the
    // leading and trailing edges fade over the distance moved in one frame.
    let scene = |shutter: f32| {
        let (mut s, _, red) = base_scene();
        s.project.settings.background = CanvasFill::Color { color: Color::from_hex("#0000ff").unwrap_or_default() };
        let mut c = media_clip(red, 0, 2);
        if let Some(v) = c.visual_mut() {
            v.scale = Animatable::constant(Vec2::splat(0.3));
            v.position.set_keyframe(Time::ZERO, Vec2::new(-0.8, 0.0), Interp::Linear);
            v.position.set_keyframe(Time::from_secs(1), Vec2::new(0.8, 0.0), Interp::Linear);
            v.motion_blur = shutter;
        }
        add(&mut s.project, c, TrackTarget::Main);
        s
    };
    let t = Time::from_millis(500);
    let sharp = need_gpu!(render(&scene(0.0), t));
    let blurred = need_gpu!(render(&scene(1.0), t));
    let y = H / 2;
    // Pixels that are neither background blue nor solid red: the smear.
    let partial = |img: &[u8]| {
        (0..W)
            .filter(|&x| {
                let p = px(img, x, y);
                !close(p, [0, 0, 255], 12) && !close(p, [230, 40, 30], 12)
            })
            .count()
    };
    let (ps, pb) = (partial(&sharp), partial(&blurred));
    assert!(ps <= 4, "sharp render should have hard edges, got {ps} partial pixels");
    // One frame at 30 fps moves 1.6/30 of the half-width-normalized canvas:
    // ~8.5 px at 320 px wide on each edge.
    assert!(pb >= 10, "motion blur should smear the edges, got {pb} partial pixels");
    // The square's center stays solid red.
    assert!(close(px(&blurred, W / 2, y), [230, 40, 30], 6), "{:?}", px(&blurred, W / 2, y));
    // A static layer with motion blur on renders exactly like without it.
    let still = |shutter: f32| {
        let (mut s, _, red) = base_scene();
        let mut c = media_clip(red, 0, 2);
        if let Some(v) = c.visual_mut() {
            v.motion_blur = shutter;
        }
        add(&mut s.project, c, TrackTarget::Main);
        s
    };
    let a = need_gpu!(render(&still(0.0), t));
    let b = need_gpu!(render(&still(1.0), t));
    assert!(psnr(&a, &b) >= 60.0);
}

#[test]
fn dropped_or_cancelled_pending_readback_reuses_staging_buffers() {
    let (mut s, bars_id, _) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    let r = need_gpu!(renderer());
    let mut r = r.lock().expect("lock");
    let f = evaluate(&s.project, Time::from_secs(1));
    let opts = RenderOptions { width: W, height: H, quality: Quality::Full };

    // Drop in-flight readbacks without waiting (simulating early return / error)
    // and cancel in-flight readbacks (simulating user-initiated cancel).
    for _ in 0..4 {
        let tex = r.render(&f, &s.provider, opts).expect("render");
        let pending = r.read_i420_async(&tex).expect("async read");
        drop(pending);
    }
    for _ in 0..4 {
        let tex = r.render(&f, &s.provider, opts).expect("render");
        let pending = r.read_i420_async(&tex).expect("async read");
        pending.cancel(r.context());
    }

    let (_, _, _, _, expected_len) = cl_render::I420Frame::layout(W, H);
    // Wrap around the 3-slot staging buffer ring several times: every wait must
    // succeed without "buffer map failed".
    for _ in 0..6 {
        let tex = r.render(&f, &s.provider, opts).expect("render");
        let pending = r.read_i420_async(&tex).expect("async read");
        let bytes = pending.wait(r.context()).expect("staging buffer should map cleanly");
        assert_eq!(bytes.len(), expected_len);
    }
}

fn shape(kind: ShapeKind, color: &str, at: (f32, f32)) -> Clip {
    let mut s = ShapeClip::new(kind);
    s.fill = Some(Fill::Solid { color: Color::from_hex(color).unwrap_or_default() });
    s.visual.position = Animatable::constant(Vec2::new(at.0, at.1));
    Clip::new("s", Time::ZERO, Time::from_secs(5), ClipKind::Shape(s))
}

fn on_top(p: &mut Project, clip: Clip) {
    let id = p.timeline.tracks[0].id;
    add(p, clip, TrackTarget::NewAbove { id });
}

const GREY: [u8; 3] = [0x80, 0x80, 0x80];

fn on_grey() -> Scene {
    let (mut s, ..) = base_scene();
    s.project.settings.background = CanvasFill::Color { color: Color::from_hex("#808080").unwrap_or_default() };
    s
}

#[test]
fn shapes_have_their_form() {
    let mut s = on_grey();
    let kinds = [
        ShapeKind::Rectangle,
        ShapeKind::Ellipse,
        ShapeKind::Triangle,
        ShapeKind::Polygon,
        ShapeKind::Star,
        ShapeKind::Heart,
        ShapeKind::Line,
        ShapeKind::Arrow,
    ];
    for (i, k) in kinds.into_iter().enumerate() {
        let at = (-0.72 + 0.48 * (i % 4) as f32, if i < 4 { -0.45 } else { 0.45 });
        on_top(&mut s.project, shape(k, "#ff0000", at));
    }
    let img = need_gpu!(render(&s, Time::ZERO));
    // 320 reference px = 53 px in the picture, centred on these points.
    let mid = |i: u32| (45 + 77 * (i % 4), if i < 4 { 49 } else { 131 });
    for i in 0..8 {
        let (x, y) = mid(i);
        assert!(close(px(&img, x, y), [255, 0, 0], 3), "{i}: {:?}", px(&img, x, y));
    }
    // Only the rectangle reaches into the corners of its box.
    for i in 0..8 {
        let (x, y) = mid(i);
        assert_eq!(close(px(&img, x - 24, y - 24), GREY, 3), i != 0, "{i}: {:?}", px(&img, x - 24, y - 24));
    }
    // The triangle points up, the arrow right, the star has a tip on top.
    let (x, y) = mid(2);
    assert!(close(px(&img, x - 21, y + 23), [255, 0, 0], 3) && close(px(&img, x - 21, y - 15), GREY, 3));
    let (x, y) = mid(4);
    assert!(close(px(&img, x, y - 22), [255, 0, 0], 3) && close(px(&img, x, y + 22), GREY, 3));
    check_golden("shapes", &img);
}

#[test]
fn stickers_get_outline_shadow_and_tint() {
    let mut s = on_grey();
    let red = MediaId::from_u128(2);
    let mut c = StickerClip::new("x");
    c.media = Some(red);
    c.visual.scale = Animatable::constant(Vec2::ONE);
    c.tint = Some(Tint { color: Color::from_hex("#00ff00").unwrap_or_default(), amount: 1.0 });
    c.outline = Some(StrokeStyle { enabled: true, color: Color::WHITE, width: 24.0 });
    c.shadow =
        Some(ShadowStyle { enabled: true, color: Color::BLACK, opacity: 1.0, blur: 0.0, distance: 60.0, angle: 0.0 });
    on_top(&mut s.project, Clip::new("s", Time::ZERO, Time::from_secs(5), ClipKind::Sticker(c)));
    let img = need_gpu!(render(&s, Time::ZERO));
    check_golden("sticker_look", &img);
    // The square is 72 px wide with a clear border of 2: x = 126 .. 194.
    assert!(close(px(&img, 160, 90), [0, 255, 0], 3), "{:?}", px(&img, 160, 90));
    assert!(close(px(&img, 196, 90), [255, 255, 255], 3), "{:?}", px(&img, 196, 90));
    assert!(close(px(&img, 203, 90), [0, 0, 0], 3), "{:?}", px(&img, 203, 90));
    assert!(close(px(&img, 215, 90), GREY, 3) && close(px(&img, 119, 90), GREY, 3));
}

#[test]
fn a_matte_shows_the_layer_below_through_the_one_above() {
    for (mode, inside, outside) in [
        (MatteMode::Alpha, true, false),
        (MatteMode::AlphaInverted, false, true),
        (MatteMode::Luma, true, false),
        (MatteMode::LumaInverted, false, true),
    ] {
        let mut s = on_grey();
        let mut below = shape(ShapeKind::Rectangle, "#0000ff", (0.0, 0.0));
        let above = shape(ShapeKind::Ellipse, "#ffffff", (0.0, 0.0));
        if let Some(v) = below.visual_mut() {
            v.scale = Animatable::constant(Vec2::splat(2.0));
            v.matte = Some(mode);
        }
        on_top(&mut s.project, below);
        on_top(&mut s.project, above);
        let img = need_gpu!(render(&s, Time::ZERO));
        check_golden(&format!("matte_{mode:?}"), &img);
        assert_eq!(close(px(&img, 160, 90), [0, 0, 255], 3), inside, "{mode:?} {:?}", px(&img, 160, 90));
        assert_eq!(close(px(&img, 160, 50), [0, 0, 255], 3), outside, "{mode:?} {:?}", px(&img, 160, 50));
        assert!(!close(px(&img, 160, 90), [255, 255, 255], 10), "the matte itself is not drawn");
    }
}

#[test]
fn masks_combine_and_can_be_drawn() {
    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(m) = c.media_mut() {
        let mut path = Mask::new(MaskShape::Path);
        path.size = Animatable::constant(Vec2::ONE);
        path.feather = Animatable::constant(0.0);
        let p = |x: f32, y: f32| PathPoint { point: Vec2::new(x, y), tangent_in: Vec2::ZERO, tangent_out: Vec2::ZERO };
        path.path = vec![p(-0.8, -0.4), p(0.8, -0.4), p(0.8, 0.4), p(-0.8, 0.4)];
        let mut hole = Mask::new(MaskShape::Circle);
        hole.size = Animatable::constant(Vec2::splat(0.2));
        hole.feather = Animatable::constant(0.0);
        hole.mode = MaskMode::Subtract;
        m.mask = Some(path);
        m.more_masks = vec![hole];
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("masks_path_subtract", &img);
    assert!(close(px(&img, 60, 40), [191, 191, 0], 5), "inside the outline {:?}", px(&img, 60, 40));
    assert!(close(px(&img, 5, 90), [0, 0, 0], 2) && close(px(&img, 60, 8), [0, 0, 0], 2), "outside");
    assert!(close(px(&img, 165, 90), [0, 0, 0], 2), "cut out {:?}", px(&img, 165, 90));
}

#[test]
fn a_masked_adjustment_changes_only_its_part() {
    let (mut s, bars_id, _) = base_scene();
    add(&mut s.project, media_clip(bars_id, 0, 5), TrackTarget::Main);
    let mut mask = Mask::new(MaskShape::Rectangle);
    mask.center = Animatable::constant(Vec2::new(-1.0, 0.0));
    mask.size = Animatable::constant(Vec2::new(1.0, 2.0));
    mask.feather = Animatable::constant(0.0);
    let a = AdjustmentClip {
        adjustment: ColorAdjust::default(),
        effects: vec![EffectInstance::new("test.invert")],
        mask: Some(mask),
    };
    let c = Clip::new("a", Time::ZERO, Time::from_secs(5), ClipKind::Adjustment(a));
    add(&mut s.project, c, TrackTarget::Auto);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("masked_adjustment", &img);
    assert!(close(px(&img, 60, 40), [64, 64, 255], 5), "{:?}", px(&img, 60, 40));
    assert!(close(px(&img, 140, 40), [0, 191, 0], 5), "{:?}", px(&img, 140, 40));
}

#[test]
fn corners_can_be_pinned_and_pictures_straightened() {
    let mut s = on_grey();
    let mut c = shape(ShapeKind::Rectangle, "#ff0000", (0.0, 0.0));
    if let ClipKind::Shape(sh) = &mut c.kind {
        sh.size = Vec2::splat(600.0);
        // The top edge shrinks to a third around its middle.
        sh.visual.corner_pin = Some(CornerPin {
            tl: Animatable::constant(Vec2::new(1.0 / 3.0, 0.0)),
            tr: Animatable::constant(Vec2::new(-1.0 / 3.0, 0.0)),
            ..CornerPin::default()
        });
    }
    on_top(&mut s.project, c);
    let img = need_gpu!(render(&s, Time::ZERO));
    check_golden("corner_pin", &img);
    // 100 px square around the centre.
    assert!(close(px(&img, 115, 135), [255, 0, 0], 3) && close(px(&img, 160, 45), [255, 0, 0], 3));
    assert!(close(px(&img, 125, 45), GREY, 3) && close(px(&img, 195, 45), GREY, 3));

    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(v) = c.visual_mut() {
        v.crop.rect = cl_core::Rect { x: 0.3, y: 0.3, w: 0.4, h: 0.4 };
        v.crop.rotation = 90.0;
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("straighten", &img);
    // Vertical bars now lie across: along a row the color stays the same.
    let (a, b) = (px(&img, 80, 40), px(&img, 280, 40));
    assert!(close(a, [b[0], b[1], b[2]], 6), "{a:?} {b:?}");
    assert!(!close(px(&img, 160, 20), [px(&img, 160, 160)[0], px(&img, 160, 160)[1], px(&img, 160, 160)[2]], 30));
}

#[test]
fn every_layer_has_its_own_curves() {
    let mut s = on_grey();
    let bars_id = MediaId::from_u128(1);
    for (at, y) in [(-0.5, 1.0), (0.5, 0.0)] {
        let mut c = media_clip(bars_id, 0, 5);
        if let Some(m) = c.media_mut() {
            m.visual.scale = Animatable::constant(Vec2::splat(0.4));
            m.visual.position = Animatable::constant(Vec2::new(at, 0.0));
            m.adjustment.curves.luma = vec![Vec2::new(0.0, y), Vec2::new(1.0, y)];
        }
        on_top(&mut s.project, c);
    }
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("curves", &img);
    // White bars: one raised to full brightness, the other pulled to black.
    assert!(px(&img, 22, 80)[0] > 240, "{:?}", px(&img, 22, 80));
    assert!(px(&img, 182, 80)[0] < 15, "{:?}", px(&img, 182, 80));
}

#[test]
fn canvas_fills_and_compounds() {
    let (mut s, _, red) = base_scene();
    s.project.settings.background = CanvasFill::Image { media: red };
    let img = need_gpu!(render(&s, Time::ZERO));
    check_golden("canvas_image", &img);
    assert!(close(px(&img, 20, 90), [230, 40, 30], 4), "{:?}", px(&img, 20, 90));
    let (from, to) = (Color::from_hex("#000000").unwrap_or_default(), Color::from_hex("#ffffff").unwrap_or_default());
    s.project.settings.background = CanvasFill::Gradient { from, to, angle: 0.0 };
    let img = need_gpu!(render(&s, Time::ZERO));
    check_golden("canvas_gradient", &img);
    assert!(px(&img, 4, 90)[0] < 10 && px(&img, 315, 90)[0] > 245);
    assert!((i32::from(px(&img, 160, 90)[0]) - 128).abs() < 6, "{:?}", px(&img, 160, 90));

    // A compound clip shrunk to a quarter with an effect of its own.
    let mut s = on_grey();
    let id = add(&mut s.project, media_clip(MediaId::from_u128(1), 0, 4), TrackTarget::Main);
    apply(&mut s.project, &Command::CreateCompound { ids: vec![id] }).expect("compound");
    let main = s.project.timeline.main_index().expect("main");
    if let ClipKind::Compound(c) = &mut s.project.timeline.tracks[main].clips[0].kind {
        c.visual.scale = Animatable::constant(Vec2::splat(0.25));
        c.effects.push(EffectInstance::new("test.invert"));
    }
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("compound_effect", &img);
    assert!(close(px(&img, 20, 20), GREY, 2));
    // Yellow bar, inverted.
    assert!(close(px(&img, 135, 80), [64, 64, 255], 6), "{:?}", px(&img, 135, 80));
}

#[test]
fn masks_can_limit_effects_or_colour() {
    let half = |target| {
        let mut m = Mask::new(MaskShape::Rectangle);
        m.center = Animatable::constant(Vec2::new(-1.0, 0.0));
        m.size = Animatable::constant(Vec2::new(1.0, 2.0));
        m.feather = Animatable::constant(0.0);
        m.target = target;
        m
    };
    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(m) = c.media_mut() {
        m.effects.push(EffectInstance::new("test.invert"));
        m.adjustment.saturation = Animatable::constant(-100.0);
        m.mask = Some(half(MaskTarget::Effects));
    }
    let id = add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("mask_effects", &img);
    let (left, right) = (px(&img, 60, 40), px(&img, 140, 40));
    // All of it is grey, the left half also inverted.
    assert!(left[0].abs_diff(left[2]) < 4 && right[0].abs_diff(right[2]) < 4, "{left:?} {right:?}");
    assert!(left[0] < 110 && right[0] > 110, "{left:?} {right:?}");

    if let Some(m) = s.project.timeline.clip_mut(id).and_then(Clip::media_mut) {
        m.effects.clear();
        m.mask = Some(half(MaskTarget::Color));
    }
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("mask_color", &img);
    let (left, right) = (px(&img, 60, 40), px(&img, 140, 40));
    assert!(left[0].abs_diff(left[2]) < 4, "{left:?}");
    assert!(close(right, [0, 191, 0], 4), "{right:?}");
}

#[test]
fn frames_can_be_blended() {
    let (mut s, bars_id, _) = base_scene();
    let mut c = media_clip(bars_id, 0, 5);
    if let Some(m) = c.media_mut() {
        m.frame_blend = true;
    }
    add(&mut s.project, c, TrackTarget::Main);
    let img = need_gpu!(render(&s, Time::from_secs(1)));
    check_golden("frame_blend", &img);
    // Half of the green bar and half of red (230, 40, 30), in linear light.
    let p = px(&img, 140, 40);
    assert!(close(p, [171, 141, 21], 5), "{p:?}");
}
