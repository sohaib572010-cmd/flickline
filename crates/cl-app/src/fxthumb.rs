//! Dedicated thumbnails for the Effects / Transitions / Filters / Animation
//! browsers, rendered by the real GPU compositor (so every preview accurately
//! demonstrates what the effect, transition, filter, or animation produces).
//!
//! Instead of sampling a random frame of the user's open video, thumbnails are
//! rendered against curated, high-contrast dedicated reference scenes matched
//! to each category (golden alpine daylight, vivid neon night skyline, vibrant
//! tabletop food still-life, and a clean studio grid for animations). Results
//! are cached globally on disk across all projects.

use crate::media::MediaResource;
use cl_core::{ClipId, Color, MediaId, Time, TrackId, Vec2};
use cl_model::animations::{self, AnimKind, GlyphMode};
use cl_model::eval::{FrameEval, Layer, LayerSource, LayerTransform, TextSource, VisualLayer};
use cl_model::{
    AspectPreset, BlendMode, Canvas, CanvasFill, Clip, Command, Crop, EffectInstance, FilterInstance, MediaAsset,
    MediaKind, MediaStatus, ProbeInfo, Project, ShadowStyle, TextStyle, TrackTarget, Transition, apply,
};
use cl_render::{FrameProvider, FrameRequest, Lut3d, Quality, RenderOptions, Renderer, SourceData, SourceFrame};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

pub const THUMB_W: u32 = 320;
pub const THUMB_H: u32 = 180;

/// Cache namespace — bump whenever the reference scenes or demo compositions change.
const CACHE_VERSION: &str = "v4-dedicated";

/// What a thumbnail demonstrates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FxKind {
    Effect,
    Transition,
    Filter,
    Animation,
}

impl FxKind {
    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "effect" => Some(Self::Effect),
            "transition" => Some(Self::Transition),
            "filter" => Some(Self::Filter),
            "animation" => Some(Self::Animation),
            _ => None,
        }
    }
    fn tag(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Transition => "transition",
            Self::Filter => "filter",
            Self::Animation => "animation",
        }
    }
}

/// Curated RGBA8 reference scenes at `THUMB_W`×`THUMB_H`.
#[derive(Debug, Clone)]
pub struct DedicatedScenes {
    /// Golden-hour alpine lake (broad dynamic range, sky/water/foliage/snow).
    pub daylight: Arc<Vec<u8>>,
    /// Vivid neon waterfront cityscape at night (dark shadows + glowing highlights).
    pub night: Arc<Vec<u8>>,
    /// Warm sunlit still-life tabletop with vivid berries, citrus, and herbs.
    pub food: Arc<Vec<u8>>,
    /// Clean dark editorial studio backdrop with subtle geometric guide lines.
    pub studio_bg: Arc<Vec<u8>>,
    /// Framed miniature of `daylight` with a crisp bright rim for clip animations.
    pub card: Arc<Vec<u8>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScenePick {
    Daylight,
    Night,
    Food,
}

impl DedicatedScenes {
    fn get(&self, pick: ScenePick) -> (&Arc<Vec<u8>>, u64) {
        match pick {
            ScenePick::Daylight => (&self.daylight, 0xD41_1647_0001),
            ScenePick::Night => (&self.night, 0xD41_1647_0002),
            ScenePick::Food => (&self.food, 0xD41_1647_0003),
        }
    }
}

/// Returns the deterministic curated reference scenes (generated once per process).
pub fn dedicated_scenes() -> &'static DedicatedScenes {
    static SCENES: OnceLock<DedicatedScenes> = OnceLock::new();
    SCENES.get_or_init(|| {
        let daylight = Arc::new(render_daylight_scene());
        let night = Arc::new(render_night_scene());
        let food = Arc::new(render_food_scene());
        let studio_bg = Arc::new(render_studio_bg());
        let card = Arc::new(render_framed_card(&daylight));
        DedicatedScenes { daylight, night, food, studio_bg, card }
    })
}

/// Selects the reference scene that best showcases a filter.
fn scene_for_filter(id: &str) -> ScenePick {
    match id {
        "lut.savory" | "lut.crisp" | "lut.honey" | "lut.berry" | "lut.citrus" => ScenePick::Food,
        "lut.nightcity" | "lut.neon" | "lut.moonlight" | "lut.midnight" | "lut.cyber" => ScenePick::Night,
        _ => ScenePick::Daylight,
    }
}

/// Selects the reference scene that best showcases a shader effect.
fn scene_for_effect(id: &str) -> ScenePick {
    match id {
        // Light, glow, particles, rain/snow, and RGB glitch read most vividly
        // against the dark, high-contrast neon waterfront skyline.
        "fx.glow" | "fx.flare" | "fx.flash" | "fx.lightleak" | "fx.rainbow" | "fx.strobe" | "fx.bokeh"
        | "fx.sparkles" | "fx.fireworks" | "fx.confetti" | "fx.hearts" | "fx.snow" | "fx.rain" | "fx.rgbsplit"
        | "fx.blockglitch" | "fx.shakergb" | "fx.digitalnoise" => ScenePick::Night,
        _ => ScenePick::Daylight,
    }
}

// ---------------------------------------------------------------------------
// Dedicated procedural scenes

fn render_daylight_scene() -> Vec<u8> {
    scene(|u, v| {
        let horizon = 0.63;
        let sky_at = |uu: f32, vv: f32| {
            let t = (vv / horizon).clamp(0.0, 1.0);
            let mut c = lerp3([0.11, 0.34, 0.72], [0.99, 0.67, 0.38], t.powf(1.55));
            // Soft sunlit clouds for midtone & highlight color-grading response.
            let cl = fbm(uu * 6.5 + 1.2, vv * 14.0 + 0.5);
            let band = (1.0 - ((vv - 0.25) / 0.22).abs()).clamp(0.0, 1.0);
            let cloud = ((cl - 0.48) * 3.2).clamp(0.0, 1.0) * band * 0.65;
            c = lerp3(c, [1.0, 0.94, 0.86], cloud);
            c
        };
        let ridge = |uu: f32| {
            0.35 + 0.11 * (uu * 5.2 + 0.6).sin() + 0.055 * (uu * 13.5).sin().abs() + 0.03 * fbm(uu * 24.0, 3.0)
        };
        let mid_hill = |uu: f32| 0.51 + 0.045 * (uu * 8.5 + 2.1).sin() + 0.025 * fbm(uu * 38.0, 7.0);
        let shore = |uu: f32| 0.60 + 0.02 * (uu * 12.0 + 0.4).sin();

        let shade_above = |uu: f32, vv: f32| -> [f32; 3] {
            let (r, m, s) = (ridge(uu), mid_hill(uu), shore(uu));
            if vv > s {
                // Warm sunlit foreground meadow & pine shore.
                let n = fbm(uu * 60.0, vv * 40.0);
                return lerp3([0.16, 0.38, 0.20], [0.48, 0.52, 0.22], n);
            }
            if vv > m {
                // Rich evergreen treeline.
                let n = fbm(uu * 95.0, vv * 35.0);
                return lerp3([0.07, 0.20, 0.16], [0.15, 0.32, 0.22], n);
            }
            if vv > r {
                // Faceted snow-capped peaks (bright sunlit side + cool shadow side).
                let slope = ridge(uu + 0.008) - ridge(uu - 0.008);
                let lit = (0.5 - slope * 14.0).clamp(0.0, 1.0);
                let rock = lerp3([0.20, 0.23, 0.36], [0.56, 0.45, 0.48], lit);
                let snow = (1.0 - ((vv - r) / 0.055)).clamp(0.0, 1.0) * (0.55 + 0.45 * fbm(uu * 50.0, vv * 50.0));
                let snow_col = lerp3([0.74, 0.80, 0.92], [1.0, 0.96, 0.91], lit);
                return lerp3(rock, snow_col, (snow * 1.1).clamp(0.0, 1.0));
            }
            let d = (((uu - 0.72) * 1.78).powi(2) + (vv - 0.23).powi(2)).sqrt();
            let glow = (1.0 - d / 0.34).clamp(0.0, 1.0).powi(2) * 0.6;
            let disc = (1.0 - ((d - 0.042) / 0.012).clamp(0.0, 1.0)).clamp(0.0, 1.0);
            let c = add3(sky_at(uu, vv), scale3([1.0, 0.82, 0.50], glow));
            lerp3(c, [1.0, 0.98, 0.88], disc)
        };

        if v < horizon {
            shade_above(u, v)
        } else {
            let depth = (v - horizon) / (1.0 - horizon);
            let ripple = 0.007 * (v * 240.0).sin() + 0.004 * fbm(u * 26.0, v * 110.0);
            let mv = (2.0 * horizon - v).clamp(0.0, horizon - 0.001);
            let refl = shade_above((u + ripple).clamp(0.0, 1.0), mv);
            let water_tint = lerp3([0.10, 0.44, 0.52], [0.05, 0.18, 0.28], depth);
            let mut c = lerp3(scale3(refl, 0.78 - depth * 0.22), water_tint, 0.28 + depth * 0.18);
            // Sun sparkle path across the lake.
            let sun_band = (1.0 - ((u - 0.72) / (0.08 + depth * 0.12)).abs()).clamp(0.0, 1.0);
            let glint = ((v * 170.0 + u * 40.0).sin() * 0.5 + 0.5).powi(4) * sun_band * 0.42;
            c = add3(c, [glint, glint * 0.85, glint * 0.55]);
            c
        }
    })
}

fn render_night_scene() -> Vec<u8> {
    scene(|u, v| {
        let horizon = 0.68;
        // Deep midnight indigo sky with a subtle cyan/magenta horizon glow.
        let sky = |uu: f32, vv: f32| {
            let t = (vv / horizon).clamp(0.0, 1.0);
            let mut c = lerp3([0.03, 0.05, 0.14], [0.16, 0.09, 0.26], t.powf(1.4));
            let neon_haze = (1.0 - ((uu - 0.52) / 0.42).abs()).clamp(0.0, 1.0) * t.powi(2);
            c = add3(c, scale3([0.06, 0.24, 0.34], neon_haze));
            // Crisp pin-point stars in the upper sky.
            let gx = (uu * 90.0).floor();
            let gy = (vv * 50.0).floor();
            let h = hash(gx * 13.7, gy * 29.3);
            if h > 0.978 && vv < 0.42 {
                let fx = (uu * 90.0).fract() - 0.5;
                let fy = (vv * 50.0).fract() - 0.5;
                let d = (fx * fx + fy * fy).sqrt();
                let s = (1.0 - d * 3.5).clamp(0.0, 1.0) * (1.0 - vv / 0.45);
                c = add3(c, [s, s * 0.96, s * 1.1]);
            }
            c
        };

        // Procedural city skyline buildings with lit window grids.
        let shade_city = |uu: f32, vv: f32| -> [f32; 3] {
            let b_idx = (uu * 14.0).floor();
            let b_local = (uu * 14.0).fract();
            let b_top = 0.26 + hash(b_idx, 3.1) * 0.30;
            let gap = b_local < 0.07 || b_local > 0.93;
            if !gap && vv > b_top {
                let mut col = lerp3([0.04, 0.05, 0.09], [0.09, 0.10, 0.16], (vv - b_top) / (horizon - b_top + 0.01));
                // Neon rooftop accent bar on select towers.
                if vv - b_top < 0.016 && hash(b_idx, 11.7) > 0.45 {
                    let accent = if (b_idx as i32) % 2 == 0 { [0.15, 0.92, 0.98] } else { [0.98, 0.25, 0.65] };
                    return accent;
                }
                // Lit window grid.
                let wx = ((b_local - 0.12) / 0.76 * 4.0).floor();
                let wy = ((vv - b_top - 0.03) * 38.0).floor();
                let lx = ((b_local - 0.12) / 0.76 * 4.0).fract();
                let ly = ((vv - b_top - 0.03) * 38.0).fract();
                if (0.0..4.0).contains(&wx) && wy >= 0.0 && lx > 0.22 && lx < 0.78 && ly > 0.24 && ly < 0.76 {
                    let wh = hash(b_idx * 19.0 + wx, wy * 7.0 + 1.0);
                    if wh > 0.56 {
                        col = if wh > 0.88 {
                            [0.35, 0.90, 1.0]
                        } else if wh > 0.76 {
                            [1.0, 0.50, 0.72]
                        } else {
                            [1.0, 0.82, 0.44]
                        };
                    }
                }
                return col;
            }
            sky(uu, vv)
        };

        let mut c = if v < horizon {
            shade_city(u, v)
        } else {
            let depth = (v - horizon) / (1.0 - horizon);
            let ripple = 0.009 * (v * 200.0).sin() + 0.006 * fbm(u * 30.0, v * 90.0);
            let mv = (2.0 * horizon - v).clamp(0.0, horizon - 0.001);
            let refl = shade_city((u + ripple).clamp(0.0, 1.0), mv);
            lerp3(scale3(refl, 0.66 - depth * 0.20), [0.02, 0.04, 0.10], 0.25)
        };

        // Soft luminous neon bokeh accents for glow/night LUT richness.
        const BOKEH: [(f32, f32, f32, [f32; 3]); 5] = [
            (0.14, 0.24, 0.07, [0.16, 0.88, 0.96]),
            (0.84, 0.22, 0.08, [0.98, 0.34, 0.66]),
            (0.64, 0.78, 0.06, [1.0, 0.78, 0.32]),
            (0.28, 0.84, 0.07, [0.35, 0.62, 1.0]),
            (0.90, 0.76, 0.05, [0.42, 0.96, 0.72]),
        ];
        for (x, y, r, col) in BOKEH {
            let d = (((u - x) * 1.78).powi(2) + (v - y).powi(2)).sqrt();
            let k = (1.0 - ((d - r * 0.45) / (r * 0.85)).clamp(0.0, 1.0)).powi(2) * 0.32;
            c = add3(c, scale3(col, k));
        }
        c
    })
}

fn render_food_scene() -> Vec<u8> {
    scene(|u, v| {
        // Warm sunlit wooden tabletop with subtle grain.
        let grain = (v * 46.0 + fbm(u * 10.0, v * 28.0) * 2.4).sin() * 0.5 + 0.5;
        let sun_grad = (1.0 - ((u - 0.25).powi(2) + (v - 0.20).powi(2)).sqrt() * 0.7).clamp(0.35, 1.0);
        let mut c = scale3(lerp3([0.36, 0.22, 0.13], [0.54, 0.36, 0.22], grain * 0.65), sun_grad);

        // Aspect-corrected coordinates centered on the ceramic plate.
        let ax = (u - 0.50) * 1.78;
        let ay = v - 0.52;
        let pr = (ax * ax + ay * ay).sqrt();

        // Soft drop shadow under the plate.
        let sh = (((ax - 0.04).powi(2) + (ay - 0.05).powi(2)).sqrt() - 0.40) / 0.08;
        if sh < 1.0 {
            c = scale3(c, 0.55 + 0.45 * sh.clamp(0.0, 1.0));
        }

        // Cream ceramic plate with subtle inner rim.
        if pr < 0.41 {
            let rim = (1.0 - ((pr - 0.34).abs() / 0.03)).clamp(0.0, 1.0);
            let light = (1.0 - (ax * 0.35 + ay * 0.35)).clamp(0.75, 1.05);
            c = scale3(lerp3([0.95, 0.93, 0.89], [0.84, 0.81, 0.76], rim * 0.55), light);
        }

        // Golden honey-glazed pastry / warm bread center-left.
        let bx = ax + 0.11;
        let by = ay + 0.03;
        let br = (bx * bx / 0.042 + by * by / 0.028).sqrt();
        if br < 1.0 {
            let shade = (1.0 - br * br).sqrt();
            let crumb = fbm(u * 40.0, v * 40.0);
            let base = lerp3([0.72, 0.40, 0.12], [0.96, 0.72, 0.30], (shade * 0.85 + crumb * 0.2).clamp(0.0, 1.0));
            let glaze = (1.0 - ((bx + 0.05).powi(2) + (by + 0.05).powi(2)).sqrt() / 0.11).clamp(0.0, 1.0).powi(2);
            c = add3(base, scale3([0.45, 0.36, 0.18], glaze));
        }

        // Sunny citrus slice (upper right of plate) with crisp radial segments.
        let cx = ax - 0.15;
        let cy = ay + 0.10;
        let cr = (cx * cx + cy * cy).sqrt();
        if cr < 0.145 {
            if cr > 0.122 {
                c = [0.98, 0.62, 0.08]; // orange rind
            } else if cr > 0.108 {
                c = [0.99, 0.96, 0.88]; // pith
            } else {
                let ang = cy.atan2(cx);
                let seg = ((ang * 4.0).sin().abs()).powf(0.35);
                c = lerp3([0.99, 0.95, 0.82], [1.0, 0.74, 0.12], seg);
            }
        }

        // Vibrant emerald basil leaves (right & bottom).
        for (lx, ly, ang, rx, ry) in [
            (0.04_f32, -0.17_f32, 0.45_f32, 0.11_f32, 0.055_f32),
            (-0.18, 0.18, -0.6, 0.10, 0.05),
            (0.18, 0.14, 0.8, 0.095, 0.048),
        ] {
            let dx = ax - lx;
            let dy = ay - ly;
            let (sa, ca) = ang.sin_cos();
            let ux = (dx * ca + dy * sa) / rx;
            let uy = (-dx * sa + dy * ca) / ry;
            let lr = (ux * ux + uy * uy).sqrt();
            if lr < 1.0 {
                let vein = (1.0 - (uy.abs() * 7.0).clamp(0.0, 1.0)) * 0.22;
                let leaf = lerp3([0.12, 0.56, 0.22], [0.28, 0.76, 0.30], (1.0 - lr) * 0.7 + vein);
                c = leaf;
            }
        }

        // Vivid ruby berries / cherry tomatoes with glossy specular highlights.
        for (rx, ry, rad, col) in [
            (0.06_f32, 0.15_f32, 0.082_f32, [0.90, 0.14, 0.18]),
            (-0.07, 0.20, 0.068, [0.82, 0.10, 0.22]),
            (0.19, -0.02, 0.062, [0.94, 0.22, 0.16]),
            (-0.26, -0.14, 0.056, [0.46, 0.18, 0.56]), // dark plum/blueberry accent
        ] {
            let dx = ax - rx;
            let dy = ay - ry;
            let d = (dx * dx + dy * dy).sqrt();
            if d < rad {
                let z = (1.0 - (d / rad).powi(2)).sqrt();
                let lit = (0.45 + 0.55 * z).clamp(0.0, 1.0);
                let spec = (1.0 - (((dx + rad * 0.30).powi(2) + (dy + rad * 0.30).powi(2)).sqrt() / (rad * 0.36)))
                    .clamp(0.0, 1.0)
                    .powi(3);
                c = add3(scale3(col, lit), [spec * 0.85, spec * 0.85, spec * 0.85]);
            }
        }

        c
    })
}

fn render_studio_bg() -> Vec<u8> {
    scene(|u, v| {
        let dx = (u - 0.5) * 1.4;
        let dy = v - 0.5;
        let r = (dx * dx + dy * dy).sqrt();
        let mut c = lerp3([0.14, 0.16, 0.21], [0.06, 0.07, 0.10], (r * 1.15).clamp(0.0, 1.0));
        // Subtle studio grid so transparency/fade/motion reads cleanly.
        let gx = (u * 16.0).fract();
        let gy = (v * 9.0).fract();
        if gx < 0.045 || gy < 0.045 {
            c = add3(c, [0.028, 0.032, 0.042]);
        }
        // Subtle center guide crosshair.
        if (u - 0.5).abs() < 0.0025 || (v - 0.5).abs() < 0.0045 {
            c = add3(c, [0.03, 0.045, 0.055]);
        }
        c
    })
}

/// Adds a crisp 4px rounded light frame around `src` so animated clip edges,
/// scales, rotations, and flips stand out sharply on the studio backdrop.
fn render_framed_card(src: &[u8]) -> Vec<u8> {
    let mut out = src.to_vec();
    let w = THUMB_W as i32;
    let h = THUMB_H as i32;
    let border = 5;
    for y in 0..h {
        for x in 0..w {
            let edge = x < border || x >= w - border || y < border || y >= h - border;
            if edge {
                let idx = ((y * w + x) * 4) as usize;
                if idx + 3 < out.len() {
                    out[idx] = 242;
                    out[idx + 1] = 246;
                    out[idx + 2] = 252;
                    out[idx + 3] = 255;
                }
            }
        }
    }
    out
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

// ---------------------------------------------------------------------------
// Frame provider & compositions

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
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    }
}

fn frame_of(key: u64, rgba: &Arc<Vec<u8>>) -> Arc<SourceFrame> {
    Arc::new(SourceFrame {
        key,
        width: THUMB_W,
        height: THUMB_H,
        data: SourceData::Rgba8 { data: rgba.as_ref().clone() },
    })
}

/// Builds the two-clip demo project and sample time for Effect / Transition / Filter.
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
            FxKind::Transition | FxKind::Animation => {}
        }
    }
    apply(
        &mut p,
        &Command::InsertClips {
            at: Time::ZERO,
            track: TrackTarget::Main,
            clips: vec![ca, cb],
            mode: Default::default(),
        },
    )
    .ok()?;
    let at = match kind {
        FxKind::Transition => {
            let tr = Transition::new(fx_id, Time::from_secs(1));
            apply(&mut p, &Command::SetTransition { clip: ca_id, transition: Some(tr) }).ok()?;
            let cut = p.timeline.clips().find(|c| c.id == ca_id).map_or(secs, Clip::end);
            // Dip/flash transitions peak at the cut (all black/white); offset slightly
            // so both the dip/flash and the image remain clearly legible.
            if matches!(fx_id, "tr.dipblack" | "tr.dipwhite" | "tr.flash") {
                cut - Time::from_millis(180)
            } else {
                cut - Time::from_millis(40)
            }
        }
        FxKind::Effect => Time::from_millis(1200),
        FxKind::Filter => Time::from_millis(500),
        FxKind::Animation => Time::ZERO,
    };
    Some((p, at))
}

fn plain_layer(source: LayerSource, transform: LayerTransform, opacity: f32, blur: f32) -> Layer {
    Layer::Visual(VisualLayer {
        clip: ClipId::new(),
        track: TrackId::new(),
        source,
        transform,
        opacity: opacity.clamp(0.0, 1.0),
        blend: BlendMode::Normal,
        crop: Crop::default(),
        flip_h: false,
        flip_v: false,
        rotate90: 0,
        blur,
        effects: Vec::new(),
        filter: None,
        adjust: None,
        masks: Vec::new(),
        matte: None,
        corners: None,
        look: None,
        chroma: None,
        time_in_clip: 0.5,
        clip_duration: 1.0,
        motion: Vec::new(),
        stabilize: None,
    })
}

fn media_source(media: MediaId) -> LayerSource {
    LayerSource::Media { media, kind: MediaKind::Image, source_time: Time::ZERO, frame_blend: false, smooth: false }
}

fn demo_text_style() -> TextStyle {
    TextStyle {
        font_family: "Inter".into(),
        font_size: 270.0,
        bold: true,
        color: Color::WHITE,
        shadow: ShadowStyle {
            enabled: true,
            color: Color::rgba(0.0, 0.0, 0.0, 1.0),
            opacity: 0.75,
            blur: 14.0,
            distance: 8.0,
            angle: 135.0,
        },
        ..TextStyle::default()
    }
}

/// Checks if a preset changes only opacity (no spatial/scale/rotation/blur/glyph motion).
fn is_opacity_only(id: &str) -> bool {
    for i in 0..=8 {
        let s = animations::sample(id, i as f32 / 8.0);
        if s.offset.length() > 1e-3
            || (s.scale.x - 1.0).abs() > 1e-3
            || (s.scale.y - 1.0).abs() > 1e-3
            || s.rotation.abs() > 0.1
            || s.blur > 1e-3
            || s.glyph != GlyphMode::None
        {
            return false;
        }
    }
    true
}

/// Checks if a preset uses blur as its primary visual cue.
fn is_blur_preset(id: &str) -> bool {
    (0..=8).any(|i| animations::sample(id, i as f32 / 8.0).blur > 0.05)
}

/// Builds a multi-exposure `FrameEval` demonstrating an animation preset
/// against the studio backdrop using the real `cl_model::animations::sample`.
fn eval_animation_thumb(fx_id: &str, bg_id: MediaId, card_id: MediaId) -> Option<FrameEval> {
    let info = animations::list().into_iter().find(|p| p.id == fx_id)?;
    let mut layers = vec![plain_layer(
        media_source(bg_id),
        LayerTransform { position: Vec2::ZERO, scale: Vec2::ONE, rotation: 0.0 },
        1.0,
        0.0,
    )];

    if info.text_only {
        let style = demo_text_style();
        let probe = animations::sample(fx_id, 0.45);
        if probe.glyph != GlyphMode::None {
            // Per-glyph text animations (Typewriter, Letter Rise, Letter Pop, Wave, Spread):
            // sample where eased progress is ~0.55–0.70 so letters are visibly mid-motion.
            let p = match info.kind {
                AnimKind::In => {
                    if probe.glyph == GlyphMode::Typewriter {
                        0.55
                    } else {
                        0.30
                    }
                }
                AnimKind::Out => {
                    if probe.glyph == GlyphMode::Typewriter {
                        0.45
                    } else {
                        0.70
                    }
                }
                AnimKind::Combo | AnimKind::Loop => 0.35,
            };
            let sample = animations::sample(fx_id, p);
            let content = if probe.glyph == GlyphMode::Typewriter { "Hello|" } else { "Hello" };
            layers.push(plain_layer(
                LayerSource::Text(TextSource { anim: sample, ..TextSource::new(content, style) }),
                LayerTransform { position: Vec2::ZERO, scale: Vec2::ONE, rotation: 0.0 },
                sample.opacity.max(0.88),
                sample.blur,
            ));
        } else if is_opacity_only(fx_id) {
            // Fade / Flicker text: 3 horizontal staggered opacity steps.
            let steps: [(f32, f32); 3] = match info.kind {
                AnimKind::Out => [(-0.46, 0.98), (0.0, 0.52), (0.46, 0.18)],
                _ => [(-0.46, 0.18), (0.0, 0.52), (0.46, 0.98)],
            };
            for (x, op) in steps {
                let mut st = style.clone();
                st.font_size = 210.0;
                layers.push(plain_layer(
                    LayerSource::Text(TextSource::new("Ab", st)),
                    LayerTransform { position: Vec2::new(x, 0.0), scale: Vec2::ONE, rotation: 0.0 },
                    op,
                    0.0,
                ));
            }
        } else if is_blur_preset(fx_id) {
            let s = animations::sample(fx_id, if info.kind == AnimKind::Out { 0.68 } else { 0.32 });
            layers.push(plain_layer(
                LayerSource::Text(TextSource::new("Abc", style)),
                LayerTransform { position: Vec2::ZERO, scale: Vec2::ONE, rotation: 0.0 },
                0.95,
                s.blur.max(0.45),
            ));
        } else {
            // Motion-trail stroboscope for spatial/scale/rotation text animations.
            let samples: &[(f32, f32)] = match info.kind {
                AnimKind::In => &[(0.12, 0.25), (0.34, 0.55), (0.64, 1.0)],
                AnimKind::Out => &[(0.88, 0.25), (0.66, 0.55), (0.36, 1.0)],
                AnimKind::Combo | AnimKind::Loop => &[(0.0, 0.28), (0.25, 0.55), (0.75, 0.55), (0.50, 1.0)],
            };
            let subtle = (0..=8).all(|i| {
                let s = animations::sample(fx_id, i as f32 / 8.0);
                s.offset.length() < 0.15 && (s.scale.x - 1.0).abs() < 0.25 && s.rotation.abs() < 15.0
            });
            let amp = if subtle { 2.4 } else { 1.0 };
            for &(p, weight) in samples {
                let s = animations::sample(fx_id, p);
                let sx = (1.0 + (s.scale.x - 1.0) * amp).clamp(0.18, 1.85);
                let sy = (1.0 + (s.scale.y - 1.0) * amp).clamp(0.18, 1.85);
                let pos = Vec2::new(
                    (s.offset.x * 0.62 * amp).clamp(-0.75, 0.75),
                    (s.offset.y * 0.62 * amp).clamp(-0.65, 0.65),
                );
                layers.push(plain_layer(
                    LayerSource::Text(TextSource::new("Abc", style.clone())),
                    LayerTransform { position: pos, scale: Vec2::new(sx, sy), rotation: s.rotation * amp },
                    weight,
                    s.blur,
                ));
            }
        }
    } else {
        // Clip animations: framed scenic card rendered across motion-trail steps on `studio_bg`.
        let base_scale = 0.58;
        if is_opacity_only(fx_id) {
            // Fade In / Fade Out / Flicker: 3 overlapping staggered frames clearly showing opacity direction.
            let steps: [(f32, f32); 3] = match info.kind {
                AnimKind::Out => [(-0.34, 0.98), (0.0, 0.52), (0.34, 0.20)],
                AnimKind::Combo | AnimKind::Loop => [(-0.34, 0.95), (0.0, 0.32), (0.34, 0.95)],
                AnimKind::In => [(-0.34, 0.20), (0.0, 0.52), (0.34, 0.98)],
            };
            for (x, op) in steps {
                layers.push(plain_layer(
                    media_source(card_id),
                    LayerTransform { position: Vec2::new(x, 0.0), scale: Vec2::splat(0.46), rotation: 0.0 },
                    op,
                    0.0,
                ));
            }
        } else if is_blur_preset(fx_id) {
            let p_blur = if info.kind == AnimKind::Out { 0.68 } else { 0.30 };
            let s = animations::sample(fx_id, p_blur);
            layers.push(plain_layer(
                media_source(card_id),
                LayerTransform { position: Vec2::ZERO, scale: Vec2::splat(0.76), rotation: 0.0 },
                0.96,
                s.blur.max(0.55),
            ));
        } else {
            // Draw fainter motion echoes first, then the crisp key frame on top so
            // direction (In vs Out) and trajectory (slide, zoom, bounce, spin, flip, sway, orbit) read at a glance.
            let samples: &[(f32, f32)] = match info.kind {
                AnimKind::In => &[(0.10, 0.25), (0.30, 0.55), (0.60, 1.0)],
                AnimKind::Out => &[(0.90, 0.25), (0.70, 0.55), (0.40, 1.0)],
                AnimKind::Combo | AnimKind::Loop => &[(0.0, 0.26), (0.25, 0.54), (0.75, 0.54), (0.50, 1.0)],
            };
            let subtle = (0..=8).all(|i| {
                let s = animations::sample(fx_id, i as f32 / 8.0);
                s.offset.length() < 0.16 && (s.scale.x - 1.0).abs() < 0.22 && s.rotation.abs() < 14.0
            });
            let amp = if subtle { 2.2 } else { 1.0 };
            for &(p, weight) in samples {
                let s = animations::sample(fx_id, p);
                let sx = (base_scale * (1.0 + (s.scale.x - 1.0) * amp)).clamp(0.08, 1.15);
                let sy = (base_scale * (1.0 + (s.scale.y - 1.0) * amp)).clamp(0.08, 1.15);
                let pos = Vec2::new(
                    (s.offset.x * 0.42 * amp).clamp(-0.78, 0.78),
                    (s.offset.y * 0.42 * amp).clamp(-0.68, 0.68),
                );
                layers.push(plain_layer(
                    media_source(card_id),
                    LayerTransform { position: pos, scale: Vec2::new(sx, sy), rotation: s.rotation * amp },
                    weight,
                    s.blur,
                ));
            }
        }
    }

    Some(FrameEval {
        time: Time::from_millis(500),
        width: THUMB_W,
        height: THUMB_H,
        background: CanvasFill::Color { color: Color::rgba(0.06, 0.07, 0.10, 1.0) },
        layers,
    })
}

/// Renders one thumbnail to JPEG bytes using the dedicated reference scenes.
pub fn render(renderer: &mut Renderer, inner: &dyn FrameProvider, kind: FxKind, fx_id: &str) -> Option<Vec<u8>> {
    let scenes = dedicated_scenes();
    let mut frames = HashMap::new();
    let eval = match kind {
        FxKind::Animation => {
            let (bg_id, card_id) = (MediaId::new(), MediaId::new());
            frames.insert(bg_id, frame_of(0xA414_0001, &scenes.studio_bg));
            frames.insert(card_id, frame_of(0xA414_0002, &scenes.card));
            eval_animation_thumb(fx_id, bg_id, card_id)?
        }
        FxKind::Transition => {
            let (a, b) = (MediaId::new(), MediaId::new());
            let (p, at) = demo_project(kind, fx_id, a, b)?;
            let (img_a, key_a) = scenes.get(ScenePick::Daylight);
            let (img_b, key_b) = scenes.get(ScenePick::Night);
            frames.insert(a, frame_of(key_a, img_a));
            frames.insert(b, frame_of(key_b, img_b));
            cl_model::eval::evaluate(&p, at)
        }
        FxKind::Filter | FxKind::Effect => {
            let (a, b) = (MediaId::new(), MediaId::new());
            let (p, at) = demo_project(kind, fx_id, a, b)?;
            let pick = match kind {
                FxKind::Filter => scene_for_filter(fx_id),
                FxKind::Effect => scene_for_effect(fx_id),
                _ => ScenePick::Daylight,
            };
            let (img_a, key_a) = scenes.get(pick);
            let (img_b, key_b) = scenes.get(ScenePick::Night);
            frames.insert(a, frame_of(key_a, img_a));
            frames.insert(b, frame_of(key_b, img_b));
            cl_model::eval::evaluate(&p, at)
        }
    };
    let provider = ThumbProvider { inner, frames };
    let opts = RenderOptions { width: THUMB_W, height: THUMB_H, quality: Quality::Export };
    let (w, h, rgba) = renderer.render_rgba8(&eval, &provider, opts).ok()?;
    let img = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut out = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(img).to_rgb8().write_to(&mut out, image::ImageFormat::Jpeg).ok()?;
    Some(out.into_inner())
}

/// Global disk cache location for a dedicated thumbnail.
pub fn cache_path(root: &Path, kind: FxKind, fx_id: &str) -> PathBuf {
    let safe: String =
        fx_id.chars().map(|c| if c.is_ascii_alphanumeric() || c == '.' || c == '-' { c } else { '_' }).collect();
    root.join(CACHE_VERSION).join(format!("{}-{safe}.jpg", kind.tag()))
}

/// Wraps a cached or freshly rendered thumbnail.
pub fn resource(bytes: Vec<u8>) -> MediaResource {
    MediaResource { bytes, mime: "image/jpeg" }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_all_kinds() {
        assert_eq!(FxKind::parse("effect"), Some(FxKind::Effect));
        assert_eq!(FxKind::parse("transition"), Some(FxKind::Transition));
        assert_eq!(FxKind::parse("filter"), Some(FxKind::Filter));
        assert_eq!(FxKind::parse("animation"), Some(FxKind::Animation));
        assert_eq!(FxKind::parse("other"), None);
    }

    #[test]
    fn dedicated_scenes_have_expected_dimensions() {
        let s = dedicated_scenes();
        let expected = (THUMB_W * THUMB_H * 4) as usize;
        assert_eq!(s.daylight.len(), expected);
        assert_eq!(s.night.len(), expected);
        assert_eq!(s.food.len(), expected);
        assert_eq!(s.studio_bg.len(), expected);
        assert_eq!(s.card.len(), expected);
        assert_ne!(&*s.daylight, &*s.night);
        assert_ne!(&*s.daylight, &*s.food);
    }

    #[test]
    fn animation_eval_covers_every_preset() {
        let (bg, card) = (MediaId::new(), MediaId::new());
        for preset in animations::list() {
            let eval = eval_animation_thumb(&preset.id, bg, card);
            assert!(eval.is_some(), "missing eval for {}", preset.id);
            let eval = eval.unwrap_or_else(|| unreachable!());
            assert!(eval.layers.len() >= 2, "expected backdrop + animated layers for {}", preset.id);
        }
    }

    #[test]
    fn scene_selection_uses_multiple_dedicated_images() {
        assert_eq!(scene_for_filter("lut.savory"), ScenePick::Food);
        assert_eq!(scene_for_filter("lut.neon"), ScenePick::Night);
        assert_eq!(scene_for_filter("lut.tealorange"), ScenePick::Daylight);
        assert_eq!(scene_for_effect("fx.fireworks"), ScenePick::Night);
        assert_eq!(scene_for_effect("fx.swirl"), ScenePick::Daylight);
    }
}
