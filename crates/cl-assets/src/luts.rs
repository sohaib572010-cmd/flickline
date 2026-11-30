//! Procedural filter LUTs (§20): parametric color recipes baked into 33³
//! LUTs. `gen-luts` writes them as `.cube` files to `assets/luts/`.

use cl_render::Lut3d;
use serde::{Deserialize, Serialize};

/// A parametric grade. All values are small offsets around identity.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recipe {
    pub id: &'static str,
    pub name: &'static str,
    pub category: &'static str,
    /// -1..1 warm/cool.
    pub temperature: f32,
    pub tint: f32,
    /// Multiplier around 1.
    pub saturation: f32,
    /// -1..1 S-curve strength.
    pub contrast: f32,
    pub shadows: [f32; 3],
    pub highlights: [f32; 3],
    /// Lifted blacks (matte), 0..0.2.
    pub fade: f32,
    /// Hue rotation in turns.
    pub hue: f32,
    pub mono: bool,
    pub exposure: f32,
}

const fn r(id: &'static str, name: &'static str, category: &'static str) -> Recipe {
    Recipe {
        id,
        name,
        category,
        temperature: 0.0,
        tint: 0.0,
        saturation: 1.0,
        contrast: 0.0,
        shadows: [0.0; 3],
        highlights: [0.0; 3],
        fade: 0.0,
        hue: 0.0,
        mono: false,
        exposure: 0.0,
    }
}

/// All built-in recipes (≥ 36, grouped like the Filters panel).
pub fn recipes() -> Vec<Recipe> {
    vec![
        Recipe { saturation: 1.1, contrast: 0.15, ..r("lut.clean", "Clean", "Featured") },
        Recipe { saturation: 1.35, contrast: 0.25, ..r("lut.pop", "Pop", "Featured") },
        Recipe {
            temperature: 0.35,
            saturation: 1.1,
            highlights: [0.04, 0.02, -0.02],
            ..r("lut.warmglow", "Warm Glow", "Featured")
        },
        Recipe {
            temperature: -0.35,
            tint: -0.05,
            shadows: [-0.02, 0.0, 0.04],
            ..r("lut.coolbreeze", "Cool Breeze", "Featured")
        },
        Recipe { fade: 0.08, saturation: 0.85, contrast: -0.1, ..r("lut.softmatte", "Soft Matte", "Featured") },
        Recipe { saturation: 1.5, contrast: 0.1, exposure: 0.05, ..r("lut.vivid", "Vivid", "Featured") },
        Recipe { temperature: 0.1, saturation: 1.05, exposure: 0.06, ..r("lut.daylight", "Daylight", "Life") },
        Recipe {
            temperature: 0.55,
            saturation: 1.15,
            highlights: [0.06, 0.03, -0.03],
            shadows: [0.02, 0.0, -0.02],
            ..r("lut.goldenhour", "Golden Hour", "Life")
        },
        Recipe {
            saturation: 0.7,
            fade: 0.1,
            exposure: 0.08,
            highlights: [0.02, 0.0, 0.03],
            ..r("lut.pastel", "Pastel", "Life")
        },
        Recipe { tint: -0.1, saturation: 1.15, exposure: 0.04, ..r("lut.fresh", "Fresh", "Life") },
        Recipe { temperature: 0.15, tint: 0.12, saturation: 1.05, fade: 0.04, ..r("lut.bloom", "Bloom", "Life") },
        Recipe {
            temperature: -0.15,
            saturation: 0.95,
            fade: 0.05,
            exposure: 0.05,
            ..r("lut.breeze", "Breeze", "Life")
        },
        Recipe { temperature: 0.3, saturation: 1.25, contrast: 0.2, ..r("lut.savory", "Savory", "Food") },
        Recipe { saturation: 1.2, contrast: 0.3, exposure: 0.03, ..r("lut.crisp", "Crisp", "Food") },
        Recipe {
            temperature: 0.45,
            saturation: 1.1,
            highlights: [0.05, 0.03, -0.04],
            fade: 0.03,
            ..r("lut.honey", "Honey", "Food")
        },
        Recipe { tint: 0.15, saturation: 1.2, shadows: [0.03, -0.02, 0.03], ..r("lut.berry", "Berry", "Food") },
        Recipe { temperature: 0.2, tint: -0.1, saturation: 1.3, ..r("lut.citrus", "Citrus", "Food") },
        Recipe {
            contrast: 0.2,
            shadows: [-0.04, 0.02, 0.06],
            highlights: [0.07, 0.03, -0.05],
            saturation: 1.1,
            ..r("lut.tealorange", "Teal & Orange", "Movies")
        },
        Recipe {
            contrast: 0.35,
            saturation: 0.45,
            highlights: [0.05, 0.03, -0.02],
            ..r("lut.noirgold", "Noir Gold", "Movies")
        },
        Recipe {
            contrast: 0.3,
            saturation: 1.15,
            shadows: [-0.03, 0.0, 0.05],
            temperature: 0.1,
            ..r("lut.blockbuster", "Blockbuster", "Movies")
        },
        Recipe {
            fade: 0.09,
            saturation: 0.8,
            contrast: 0.05,
            shadows: [0.0, 0.02, 0.03],
            ..r("lut.indiefade", "Indie Fade", "Movies")
        },
        Recipe {
            temperature: 0.5,
            saturation: 0.85,
            contrast: 0.15,
            fade: 0.04,
            ..r("lut.desert", "Desert", "Movies")
        },
        Recipe {
            temperature: -0.5,
            saturation: 0.75,
            contrast: 0.1,
            exposure: 0.04,
            ..r("lut.arctic", "Arctic", "Movies")
        },
        Recipe {
            temperature: 0.3,
            saturation: 0.75,
            fade: 0.12,
            highlights: [0.04, 0.03, -0.03],
            ..r("lut.film70", "Film 70s", "Retro")
        },
        Recipe {
            tint: 0.08,
            saturation: 1.1,
            fade: 0.08,
            shadows: [0.02, 0.0, 0.05],
            ..r("lut.polar80", "Polar 80s", "Retro")
        },
        Recipe {
            contrast: 0.25,
            saturation: 1.3,
            shadows: [0.0, 0.03, 0.08],
            highlights: [0.05, 0.06, -0.06],
            ..r("lut.crossprocess", "Cross Process", "Retro")
        },
        Recipe {
            mono: true,
            temperature: 0.6,
            highlights: [0.06, 0.03, -0.02],
            shadows: [0.02, 0.0, -0.02],
            fade: 0.04,
            ..r("lut.sepiatone", "Sepia Tone", "Retro")
        },
        Recipe { contrast: 0.4, saturation: 1.25, exposure: -0.03, ..r("lut.lomo", "Lomo", "Retro") },
        Recipe { hue: 0.02, saturation: 0.9, fade: 0.06, temperature: 0.2, ..r("lut.polaroid", "Instant", "Retro") },
        Recipe { mono: true, ..r("lut.mono", "Mono", "Mono") },
        Recipe { mono: true, contrast: 0.45, ..r("lut.monocontrast", "Mono Contrast", "Mono") },
        Recipe { mono: true, temperature: -0.2, fade: 0.05, exposure: 0.05, ..r("lut.silver", "Silver", "Mono") },
        Recipe { mono: true, contrast: 0.6, exposure: -0.06, ..r("lut.ink", "Ink", "Mono") },
        Recipe { mono: true, fade: 0.12, contrast: -0.1, ..r("lut.monofade", "Mono Fade", "Mono") },
        Recipe {
            temperature: -0.3,
            tint: 0.1,
            contrast: 0.2,
            saturation: 1.2,
            shadows: [0.0, 0.0, 0.05],
            ..r("lut.nightcity", "Night City", "Night")
        },
        Recipe {
            tint: 0.25,
            saturation: 1.45,
            contrast: 0.25,
            shadows: [0.04, -0.02, 0.06],
            ..r("lut.neon", "Neon", "Night")
        },
        Recipe { temperature: -0.6, saturation: 0.6, exposure: -0.04, ..r("lut.moonlight", "Moonlight", "Night") },
        Recipe {
            temperature: -0.45,
            contrast: 0.15,
            shadows: [-0.02, 0.0, 0.07],
            ..r("lut.midnight", "Midnight Blue", "Night")
        },
        Recipe {
            tint: -0.15,
            hue: -0.03,
            saturation: 1.3,
            shadows: [0.0, 0.04, 0.06],
            highlights: [0.05, -0.02, 0.05],
            ..r("lut.cyber", "Cyber", "Night")
        },
    ]
}

fn luma(c: [f32; 3]) -> f32 {
    0.2126 * c[0] + 0.7152 * c[1] + 0.0722 * c[2]
}

fn rotate_hue(c: [f32; 3], turns: f32) -> [f32; 3] {
    if turns == 0.0 {
        return c;
    }
    // Rotation around the grey axis (Rodrigues).
    let a = turns * std::f32::consts::TAU;
    let (s, co) = a.sin_cos();
    let k = 1.0 / 3.0f32.sqrt();
    let v = c;
    let dot = (v[0] + v[1] + v[2]) * k;
    let cross = [k * (v[2] - v[1]), k * (v[0] - v[2]), k * (v[1] - v[0])];
    let mut out = [0.0; 3];
    for i in 0..3 {
        out[i] = v[i] * co + cross[i] * s + k * dot * (1.0 - co);
    }
    out
}

/// Applies a recipe to an sRGB-encoded color.
pub fn grade(r: &Recipe, c: [f32; 3]) -> [f32; 3] {
    let mut c = c.map(|v| v * (1.0 + r.exposure));
    // White balance.
    c[0] *= 1.0 + 0.12 * r.temperature;
    c[2] *= 1.0 - 0.12 * r.temperature;
    c[1] *= 1.0 - 0.08 * r.tint;
    let l = luma(c);
    if r.mono {
        c = [l; 3];
    } else {
        c = c.map(|v| l + (v - l) * r.saturation);
    }
    c = rotate_hue(c, r.hue);
    // Contrast S-curve around mid grey.
    if r.contrast != 0.0 {
        let k = r.contrast;
        c = c.map(|v| {
            let x = v.clamp(0.0, 1.0);
            let s = x * x * (3.0 - 2.0 * x);
            x + (s - x) * k * 1.5
        });
    }
    // Split toning by luminance.
    let l = luma(c).clamp(0.0, 1.0);
    let sh = (1.0 - l).powi(2);
    let hi = l.powi(2);
    for i in 0..3 {
        c[i] += r.shadows[i] * sh + r.highlights[i] * hi;
    }
    // Fade (matte blacks).
    c = c.map(|v| v * (1.0 - r.fade) + r.fade);
    c.map(|v| v.clamp(0.0, 1.0))
}

/// Bakes a recipe into a `size³` LUT.
pub fn bake(r: &Recipe, size: u32) -> Lut3d {
    let mut l = cl_render::lut::identity(size);
    for c in &mut l.data {
        *c = grade(r, *c);
    }
    l
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recipes_valid_and_distinct() {
        let all = recipes();
        assert!(all.len() >= 36);
        for cat in ["Featured", "Life", "Food", "Movies", "Retro", "Mono", "Night"] {
            assert!(all.iter().any(|r| r.category == cat), "{cat}");
        }
        let probe = [0.8, 0.4, 0.2];
        let outs: Vec<[f32; 3]> = all.iter().map(|r| grade(r, probe)).collect();
        for (i, a) in outs.iter().enumerate() {
            for b in &outs[i + 1..] {
                assert!(a.iter().zip(b).any(|(x, y)| (x - y).abs() > 1e-3), "two recipes identical");
            }
        }
        let mono = all.iter().find(|r| r.id == "lut.mono").map_or_default(|r| grade(r, probe));
        assert!((mono[0] - mono[2]).abs() < 1e-6);
        let lut = bake(&all[0], 9);
        assert_eq!(lut.data.len(), 729);
    }
}
