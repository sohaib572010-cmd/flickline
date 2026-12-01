//! Thumbnails for the Effects / Transitions / Filters browsers, rendered by
//! the real GPU compositor (so a thumbnail always matches what the effect
//! does on the timeline — there is no second, approximate implementation).
//!
//! The source picture is a frame of the open project's own footage when it
//! has visual media, otherwise a procedurally generated sample scene (no
//! bundled stock imagery). Results are JPEGs cached on disk per source.

use crate::media::MediaResource;
use cl_core::{MediaId, Time};
use cl_model::{
    AspectPreset, Canvas, Clip, Command, EffectInstance, FilterInstance, MediaAsset, MediaKind, MediaStatus, ProbeInfo,
    Project, TrackTarget, Transition, apply,
};
use cl_render::{FrameProvider, FrameRequest, Lut3d, Quality, RenderOptions, Renderer, SourceData, SourceFrame};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::Arc;

pub const THUMB_W: u32 = 320;
pub const THUMB_H: u32 = 180;

/// What a thumbnail demonstrates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxKind {
    Effect,
    Transition,
    Filter,
}

impl FxKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "effect" => Some(Self::Effect),
            "transition" => Some(Self::Transition),
            "filter" => Some(Self::Filter),
            _ => None,
        }
    }
    fn tag(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Transition => "transition",
            Self::Filter => "filter",
        }
    }
}

/// Two RGBA8 pictures (A, B) at `THUMB_W`×`THUMB_H` plus a cache key.
#[derive(Debug, Clone)]
pub struct Sources {
    pub key: u64,
    pub a: Arc<Vec<u8>>,
    pub b: Arc<Vec<u8>>,
}

/// Decodes an encoded still and center-crops it to the thumbnail size.
pub fn picture_from_bytes(bytes: &[u8]) -> Option<Vec<u8>> {
    let img = image::load_from_memory(bytes).ok()?;
    let img = img.resize_to_fill(THUMB_W, THUMB_H, image::imageops::FilterType::Triangle);
    Some(img.to_rgba8().into_raw())
}

/// Procedural sample scenes (dusk landscape / night bokeh). Deterministic.
pub fn builtin_sources() -> Sources {
    let a = scene(|u, v| {
        // Mountain lake at dusk: textured enough that blurs, distortions and
        // grain effects read clearly in a 160 px tile.
        let horizon = 0.66;
        let sky_at = |vv: f32| lerp3([0.16, 0.32, 0.62], [1.0, 0.70, 0.42], (vv / horizon).clamp(0.0, 1.0).powf(1.8));
        let ridge = |uu: f32| {
            0.40 + 0.10 * (uu * 5.0 + 0.7).sin() + 0.05 * (uu * 13.0).sin().abs() + 0.025 * fbm(uu * 22.0, 3.0)
        };
        let near = |uu: f32| 0.55 + 0.05 * (uu * 9.0 + 2.0).sin() + 0.02 * fbm(uu * 40.0, 7.0);
        let land = |uu: f32, vv: f32| -> Option<[f32; 3]> {
            let (r, n) = (ridge(uu), near(uu));
            if vv > n {
                // Tree line: jagged dark band above the shore.
                return Some(lerp3([0.10, 0.16, 0.14], [0.05, 0.08, 0.08], fbm(uu * 90.0, vv * 30.0)));
            }
            if vv > r {
                let snow = (1.0 - ((vv - r) / 0.035)).clamp(0.0, 1.0) * (0.5 + 0.5 * fbm(uu * 60.0, vv * 60.0));
                let rock = lerp3([0.36, 0.33, 0.45], [0.22, 0.22, 0.32], fbm(uu * 30.0, vv * 25.0));
                return Some(lerp3(rock, [0.98, 0.90, 0.88], snow * 0.85));
            }
            None
        };
        let sun = |uu: f32, vv: f32| {
            let d = (((uu - 0.70) * 1.78).powi(2) + (vv - 0.27).powi(2)).sqrt();
            ((1.0 - d / 0.30).clamp(0.0, 1.0).powi(2) * 0.5, if d < 0.045 { 1.0 } else { 0.0 })
        };
        let shade = |uu: f32, vv: f32| -> [f32; 3] {
            if let Some(c) = land(uu, vv) {
                return c;
            }
            let (glow, disc) = sun(uu, vv);
            let c = add3(sky_at(vv), scale3([1.0, 0.82, 0.55], glow));
            lerp3(c, [1.0, 0.96, 0.85], disc)
        };
        let c = if v < horizon {
            shade(u, v)
        } else {
            // Lake: mirrored scene with horizontal ripples, darkened.
            let depth = (v - horizon) / (1.0 - horizon);
            let ripple = 0.006 * (v * 260.0).sin() + 0.004 * fbm(u * 25.0, v * 120.0);
            let mv = (2.0 * horizon - v).clamp(0.0, horizon - 0.001);
            let refl = shade((u + ripple).clamp(0.0, 1.0), mv);
            let streak = if (v * 180.0).sin() > 0.92 { 0.08 } else { 0.0 };
            add3(scale3(refl, 0.62 - depth * 0.25), [streak, streak, streak * 1.1])
        };
        let g = (hash(u * 977.0, v * 613.0) - 0.5) * 0.035;
        add3(c, [g, g, g])
    });
    let b = scene(|u, v| {
        let mut c = lerp3([0.04, 0.10, 0.16], [0.30, 0.08, 0.30], (u * 0.7 + v * 0.3).clamp(0.0, 1.0));
        // Bokeh discs.
        const DISCS: [(f32, f32, f32, [f32; 3]); 7] = [
            (0.18, 0.30, 0.10, [0.20, 0.85, 0.90]),
            (0.42, 0.62, 0.14, [0.95, 0.45, 0.70]),
            (0.70, 0.28, 0.09, [1.00, 0.80, 0.40]),
            (0.86, 0.70, 0.12, [0.40, 0.60, 1.00]),
            (0.30, 0.82, 0.07, [1.00, 0.60, 0.30]),
            (0.58, 0.18, 0.06, [0.50, 1.00, 0.70]),
            (0.95, 0.20, 0.08, [0.90, 0.30, 0.40]),
        ];
        for (x, y, r, col) in DISCS {
            let d = (((u - x) * 1.78).powi(2) + (v - y).powi(2)).sqrt();
            let k = (1.0 - ((d - r) / 0.015).clamp(0.0, 1.0)) * 0.55;
            c = lerp3(c, col, k);
        }
        c
    });
    Sources { key: 0, a: Arc::new(a), b: Arc::new(b) }
}

fn scene(f: impl Fn(f32, f32) -> [f32; 3]) -> Vec<u8> {
    let mut out = Vec::with_capacity((THUMB_W * THUMB_H * 4) as usize);
    for y in 0..THUMB_H {
        for x in 0..THUMB_W {
            let c = f(x as f32 / (THUMB_W - 1) as f32, y as f32 / (THUMB_H - 1) as f32);
            for ch in c {
                out.push((ch.clamp(0.0, 1.0) * 255.0).round() as u8);
            }
            out.push(255);
        }
    }
    out
}

fn hash(x: f32, y: f32) -> f32 {
    let h = (x * 127.1 + y * 311.7).sin() * 43_758.547;
    h - h.floor()
}

/// Smooth value noise in 0..1 (2 octaves).
fn fbm(x: f32, y: f32) -> f32 {
    let noise = |x: f32, y: f32| {
        let (ix, iy) = (x.floor(), y.floor());
        let (fx, fy) = (x - ix, y - iy);
        let (sx, sy) = (fx * fx * (3.0 - 2.0 * fx), fy * fy * (3.0 - 2.0 * fy));
        let a = hash(ix, iy) + (hash(ix + 1.0, iy) - hash(ix, iy)) * sx;
        let b = hash(ix, iy + 1.0) + (hash(ix + 1.0, iy + 1.0) - hash(ix, iy + 1.0)) * sx;
        a + (b - a) * sy
    };
    noise(x, y) * 0.65 + noise(x * 2.1 + 5.3, y * 2.1 + 1.7) * 0.35
}

fn lerp3(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    let t = t.clamp(0.0, 1.0);
    [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t, a[2] + (b[2] - a[2]) * t]
}
fn add3(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [a[0] + b[0], a[1] + b[1], a[2] + b[2]]
}
fn scale3(a: [f32; 3], k: f32) -> [f32; 3] {
    [a[0] * k, a[1] * k, a[2] * k]
}

/// Serves the two sample pictures; LUTs and stickers come from the engine.
struct ThumbProvider<'a> {
    inner: &'a dyn FrameProvider,
    frames: HashMap<MediaId, Arc<SourceFrame>>,
}

impl FrameProvider for ThumbProvider<'_> {
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        self.frames.get(&req.media).cloned()
    }
    fn sticker(&self, id: &str, time: Time, max_size: u32) -> Option<Arc<SourceFrame>> {
        self.inner.sticker(id, time, max_size)
    }
    fn lut(&self, id: &str) -> Option<Arc<Lut3d>> {
        self.inner.lut(id)
    }
    fn stabilization(&self, _req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        None
    }
    fn source_size(&self, media: MediaId) -> Option<(u32, u32)> {
        self.frames.contains_key(&media).then_some((THUMB_W, THUMB_H))
    }
}

fn still_asset(id: MediaId, name: &str) -> MediaAsset {
    MediaAsset {
        id,
        name: name.to_owned(),
        path: String::new(),
        rel_path: None,
        kind: MediaKind::Image,
        info: ProbeInfo { width: THUMB_W, height: THUMB_H, has_video: true, ..ProbeInfo::default() },
        content_hash: String::new(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
    }
}

/// Builds the two-clip demo project and the time at which to sample it.
fn demo_project(kind: FxKind, fx_id: &str, a: MediaId, b: MediaId) -> Option<(Project, Time)> {
    let mut p = cl_model::new_project("fx-thumb");
    p.settings.canvas = Canvas { width: THUMB_W, height: THUMB_H, preset: AspectPreset::Custom };
    let (asset_a, asset_b) = (still_asset(a, "a"), still_asset(b, "b"));
    apply(&mut p, &Command::ImportMedia { assets: vec![asset_a.clone(), asset_b.clone()] }).ok()?;
    let secs = Time::from_secs(3);
    let mut ca = Clip::from_media(&asset_a, Time::ZERO);
    ca.duration = secs;
    let mut cb = Clip::from_media(&asset_b, secs);
    cb.duration = secs;
    let ca_id = ca.id;
    if let Some(m) = ca.media_mut() {
        match kind {
            FxKind::Effect => m.effects.push(EffectInstance::new(fx_id)),
            FxKind::Filter => m.filter = Some(FilterInstance::new(fx_id)),
            FxKind::Transition => {}
        }
    }
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![ca, cb] }).ok()?;
    let at = match kind {
        FxKind::Transition => {
            let tr = Transition::new(fx_id, Time::from_secs(1));
            apply(&mut p, &Command::SetTransition { clip: ca_id, transition: Some(tr) }).ok()?;
            // Sample just past the transition midpoint, where both pictures show.
            let start = p.timeline.clips().find(|c| c.id == ca_id).map_or(secs, Clip::end);
            start - Time::from_millis(80)
        }
        FxKind::Effect => Time::from_millis(1200),
        FxKind::Filter => Time::from_millis(500),
    };
    Some((p, at))
}

fn frame_of(key: u64, rgba: &Arc<Vec<u8>>) -> Arc<SourceFrame> {
    Arc::new(SourceFrame {
        key,
        width: THUMB_W,
        height: THUMB_H,
        data: SourceData::Rgba8 { data: rgba.as_ref().clone() },
    })
}

/// Renders one thumbnail to JPEG bytes.
pub fn render(
    renderer: &mut Renderer,
    inner: &dyn FrameProvider,
    src: &Sources,
    kind: FxKind,
    fx_id: &str,
) -> Option<Vec<u8>> {
    let (a, b) = (MediaId::new(), MediaId::new());
    let (p, at) = demo_project(kind, fx_id, a, b)?;
    let mut frames = HashMap::new();
    frames.insert(a, frame_of(src.key ^ 0xA11CE, &src.a));
    frames.insert(b, frame_of(src.key ^ 0xB0B, &src.b));
    let provider = ThumbProvider { inner, frames };
    let eval = cl_model::eval::evaluate(&p, at);
    let opts = RenderOptions { width: THUMB_W, height: THUMB_H, quality: Quality::Export };
    let (w, h, rgba) = renderer.render_rgba8(&eval, &provider, opts).ok()?;
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).to_rgb8().write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    Some(out.into_inner())
}

/// Disk cache location for a thumbnail.
pub fn cache_path(root: &Path, src: &Sources, kind: FxKind, fx_id: &str) -> PathBuf {
    let safe: String =
        fx_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    root.join(format!("{:016x}", src.key)).join(format!("{}-{safe}.jpg", kind.tag()))
}

/// Stable key for a set of source assets.
pub fn source_key(parts: &[&str]) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    // Bump when the demo composition changes, to invalidate old caches.
    "fxthumb-v3".hash(&mut h);
    parts.hash(&mut h);
    h.finish() | 1
}

/// Wraps a cached or freshly rendered thumbnail.
pub fn resource(bytes: Vec<u8>) -> MediaResource {
    MediaResource { bytes, mime: "image/jpeg" }
}
