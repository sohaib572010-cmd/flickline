//! Declarative clip/text animation presets (§16.4 Animation tab, §17.6).
//!
//! Presets live in `assets/animations/*.json` and are embedded at compile time
//! so the evaluator (native and WASM) shares one definition.

use crate::anim::EasePreset;
use cl_core::Vec2;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum AnimKind {
    In,
    Out,
    Combo,
    Loop,
}

/// Per-glyph text animation mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum GlyphMode {
    #[default]
    None,
    Typewriter,
    Rise,
    Pop,
    Wave,
    Spread,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Key {
    t: f32,
    opacity: Option<f32>,
    scale: Option<f32>,
    scale_x: Option<f32>,
    scale_y: Option<f32>,
    x: Option<f32>,
    y: Option<f32>,
    rotation: Option<f32>,
    blur: Option<f32>,
    reveal: Option<f32>,
    phase: Option<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawPreset {
    id: String,
    name: String,
    kind: AnimKind,
    #[serde(default)]
    ease: EasePreset,
    #[serde(default)]
    mirror_out: bool,
    #[serde(default)]
    glyph: GlyphMode,
    keys: Vec<Key>,
}

#[derive(Deserialize)]
struct File {
    presets: Vec<RawPreset>,
}

/// Public preset description (for the UI grid).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AnimPresetInfo {
    pub id: String,
    pub name: String,
    pub kind: AnimKind,
    pub text_only: bool,
}

#[derive(Debug, Clone)]
struct Preset {
    info: AnimPresetInfo,
    ease: EasePreset,
    glyph: GlyphMode,
    reversed: bool,
    keys: Vec<Key>,
}

/// Sampled animation state, combined multiplicatively/additively.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AnimSample {
    pub opacity: f32,
    pub scale: Vec2,
    pub offset: Vec2,
    pub rotation: f32,
    pub blur: f32,
    /// Fraction of glyphs revealed (text).
    pub reveal: f32,
    pub glyph: GlyphMode,
    pub phase: f32,
}

impl Default for AnimSample {
    fn default() -> Self {
        Self {
            opacity: 1.0,
            scale: Vec2::ONE,
            offset: Vec2::ZERO,
            rotation: 0.0,
            blur: 0.0,
            reveal: 1.0,
            glyph: GlyphMode::None,
            phase: 0.0,
        }
    }
}

impl AnimSample {
    pub fn combine(self, o: Self) -> Self {
        Self {
            opacity: self.opacity * o.opacity,
            scale: Vec2::new(self.scale.x * o.scale.x, self.scale.y * o.scale.y),
            offset: self.offset + o.offset,
            rotation: self.rotation + o.rotation,
            blur: self.blur.max(o.blur),
            reveal: self.reveal.min(o.reveal),
            glyph: if o.glyph == GlyphMode::None { self.glyph } else { o.glyph },
            phase: self.phase + o.phase,
        }
    }

    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

struct Library {
    presets: Vec<Preset>,
    by_id: HashMap<String, usize>,
}

fn load(src: &str, text_only: bool, out: &mut Vec<Preset>) {
    let Ok(file) = serde_json::from_str::<File>(src) else { return };
    for r in file.presets {
        let base = Preset {
            info: AnimPresetInfo { id: r.id.clone(), name: r.name.clone(), kind: r.kind, text_only },
            ease: r.ease,
            glyph: r.glyph,
            reversed: false,
            keys: r.keys.clone(),
        };
        if r.mirror_out {
            out.push(Preset {
                info: AnimPresetInfo {
                    id: format!("{}Out", r.id),
                    name: r.name.clone(),
                    kind: AnimKind::Out,
                    text_only,
                },
                ease: r.ease,
                glyph: r.glyph,
                reversed: true,
                keys: r.keys,
            });
        }
        out.push(base);
    }
}

fn library() -> &'static Library {
    static LIB: OnceLock<Library> = OnceLock::new();
    LIB.get_or_init(|| {
        let mut presets = Vec::new();
        load(include_str!("../../../assets/animations/clip.json"), false, &mut presets);
        load(include_str!("../../../assets/animations/text.json"), true, &mut presets);
        // Stable order: In, Out, Combo, Loop.
        presets.sort_by_key(|p| match p.info.kind {
            AnimKind::In => 0,
            AnimKind::Out => 1,
            AnimKind::Combo => 2,
            AnimKind::Loop => 3,
        });
        let by_id = presets.iter().enumerate().map(|(i, p)| (p.info.id.clone(), i)).collect();
        Library { presets, by_id }
    })
}

/// All presets (In, Out, Combo, Loop).
pub fn list() -> Vec<AnimPresetInfo> {
    library().presets.iter().map(|p| p.info.clone()).collect()
}

pub fn exists(id: &str) -> bool {
    library().by_id.contains_key(id)
}

fn interp_field(keys: &[Key], t: f32, get: impl Fn(&Key) -> Option<f32>, default: f32) -> f32 {
    let pts: Vec<(f32, f32)> = keys.iter().filter_map(|k| get(k).map(|v| (k.t, v))).collect();
    let Some(first) = pts.first() else { return default };
    if t <= first.0 {
        return first.1;
    }
    for w in pts.windows(2) {
        let (a, b) = (w[0], w[1]);
        if t <= b.0 {
            let span = (b.0 - a.0).max(1e-6);
            return a.1 + (b.1 - a.1) * ((t - a.0) / span);
        }
    }
    pts.last().map_or(default, |l| l.1)
}

/// Samples preset `id` at linear progress `p ∈ [0,1]`.
pub fn sample(id: &str, p: f32) -> AnimSample {
    let lib = library();
    let Some(preset) = lib.by_id.get(id).and_then(|i| lib.presets.get(*i)) else { return AnimSample::default() };
    let p = p.clamp(0.0, 1.0);
    // Out presets are the time-reversed In curve.
    let t = if preset.reversed { preset.ease.apply(1.0 - p) } else { preset.ease.apply(p) };
    let k = &preset.keys;
    let s = interp_field(k, t, |k| k.scale, 1.0);
    AnimSample {
        opacity: interp_field(k, t, |k| k.opacity, 1.0).clamp(0.0, 1.0),
        scale: Vec2::new(s * interp_field(k, t, |k| k.scale_x, 1.0), s * interp_field(k, t, |k| k.scale_y, 1.0)),
        offset: Vec2::new(interp_field(k, t, |k| k.x, 0.0), interp_field(k, t, |k| k.y, 0.0)),
        rotation: interp_field(k, t, |k| k.rotation, 0.0),
        blur: interp_field(k, t, |k| k.blur, 0.0).clamp(0.0, 1.0),
        reveal: interp_field(k, t, |k| k.reveal, 1.0).clamp(0.0, 1.0),
        glyph: preset.glyph,
        phase: interp_field(k, t, |k| k.phase, 0.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_counts() {
        let all = list();
        let count = |kind, text| all.iter().filter(|p| p.kind == kind && p.text_only == text).count();
        assert!(count(AnimKind::In, false) >= 20);
        assert!(count(AnimKind::Out, false) >= 20);
        assert!(count(AnimKind::Combo, false) >= 15);
        assert!(all.iter().filter(|p| p.text_only).count() >= 20);
    }

    #[test]
    fn in_and_out_endpoints() {
        let a = sample("fade", 0.0);
        assert_eq!(a.opacity, 0.0);
        assert!(sample("fade", 1.0).is_identity());
        // Out starts at identity and ends transparent.
        assert!(sample("fadeOut", 0.0).is_identity());
        assert_eq!(sample("fadeOut", 1.0).opacity, 0.0);
        assert!(sample("unknown", 0.5).is_identity());
    }

    #[test]
    fn combos_loop_to_identity() {
        for p in list().into_iter().filter(|p| p.kind == AnimKind::Combo) {
            let a = sample(&p.id, 0.0);
            let b = sample(&p.id, 1.0);
            assert!((a.opacity - b.opacity).abs() < 1e-3, "{}", p.id);
        }
    }
}
