//! Color math: sRGB transfer, YCbCr matrices, hex parsing.

use serde::{Deserialize, Serialize};

/// A color with linear-light f32 components (alpha straight, not premultiplied)
/// when used in rendering. In the model we store *sRGB-encoded* components
/// (what the user picks), see [`Color::to_linear`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Default for Color {
    fn default() -> Self {
        Self::BLACK
    }
}

impl Color {
    pub const BLACK: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 1.0 };
    pub const WHITE: Self = Self { r: 1.0, g: 1.0, b: 1.0, a: 1.0 };
    pub const TRANSPARENT: Self = Self { r: 0.0, g: 0.0, b: 0.0, a: 0.0 };

    pub const fn rgba(r: f32, g: f32, b: f32, a: f32) -> Self {
        Self { r, g, b, a }
    }

    /// Parses `#rgb`, `#rrggbb` or `#rrggbbaa` (sRGB encoded).
    pub fn from_hex(s: &str) -> Option<Self> {
        let h = s.trim().trim_start_matches('#');
        let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok().map(|v| f32::from(v) / 255.0);
        let nib = |i: usize| u8::from_str_radix(h.get(i..=i)?, 16).ok().map(|v| f32::from(v * 17) / 255.0);
        match h.len() {
            3 => Some(Self::rgba(nib(0)?, nib(1)?, nib(2)?, 1.0)),
            6 => Some(Self::rgba(byte(0)?, byte(2)?, byte(4)?, 1.0)),
            8 => Some(Self::rgba(byte(0)?, byte(2)?, byte(4)?, byte(6)?)),
            _ => None,
        }
    }

    pub fn to_hex(&self) -> String {
        let q = |v: f32| (v.clamp(0.0, 1.0) * 255.0).round() as u8;
        if self.a >= 1.0 {
            format!("#{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b))
        } else {
            format!("#{:02x}{:02x}{:02x}{:02x}", q(self.r), q(self.g), q(self.b), q(self.a))
        }
    }

    /// Converts sRGB-encoded components to linear light.
    pub fn to_linear(&self) -> Self {
        Self::rgba(srgb_to_linear(self.r), srgb_to_linear(self.g), srgb_to_linear(self.b), self.a)
    }

    /// Premultiplied linear RGBA array, as used by the GPU.
    pub fn to_linear_premul(&self) -> [f32; 4] {
        let l = self.to_linear();
        [l.r * l.a, l.g * l.a, l.b * l.a, l.a]
    }
}

/// sRGB EOTF (decode).
pub fn srgb_to_linear(v: f32) -> f32 {
    if v <= 0.040_45 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
}

/// sRGB inverse EOTF (encode).
pub fn linear_to_srgb(v: f32) -> f32 {
    if v <= 0.003_130_8 { v * 12.92 } else { 1.055 * v.powf(1.0 / 2.4) - 0.055 }
}

/// YCbCr matrix coefficients.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum YuvMatrix {
    Bt601,
    #[default]
    Bt709,
    Bt2020,
}

impl YuvMatrix {
    /// `(Kr, Kb)` luma coefficients.
    pub const fn kr_kb(self) -> (f32, f32) {
        match self {
            Self::Bt601 => (0.299, 0.114),
            Self::Bt709 => (0.2126, 0.0722),
            Self::Bt2020 => (0.2627, 0.0593),
        }
    }

    /// Row-major 3x3 RGB(non-linear) -> Y'CbCr (full range, Cb/Cr centered at 0).
    pub fn rgb_to_ycbcr(self) -> [[f32; 3]; 3] {
        let (kr, kb) = self.kr_kb();
        let kg = 1.0 - kr - kb;
        [
            [kr, kg, kb],
            [-0.5 * kr / (1.0 - kb), -0.5 * kg / (1.0 - kb), 0.5],
            [0.5, -0.5 * kg / (1.0 - kr), -0.5 * kb / (1.0 - kr)],
        ]
    }

    /// Row-major 3x3 Y'CbCr (full range, centered) -> RGB.
    pub fn ycbcr_to_rgb(self) -> [[f32; 3]; 3] {
        let (kr, kb) = self.kr_kb();
        let kg = 1.0 - kr - kb;
        [
            [1.0, 0.0, 2.0 - 2.0 * kr],
            [1.0, -(2.0 - 2.0 * kb) * kb / kg, -(2.0 - 2.0 * kr) * kr / kg],
            [1.0, 2.0 - 2.0 * kb, 0.0],
        ]
    }
}

/// Sample range of encoded video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum ColorRange {
    #[default]
    Limited,
    Full,
}

/// Transfer characteristics of encoded video.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum Transfer {
    #[default]
    Bt709,
    Srgb,
    Pq,
    Hlg,
    Linear,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hex() {
        let c = Color::from_hex("#00c3cc").unwrap();
        assert_eq!(c.to_hex(), "#00c3cc");
        assert_eq!(Color::from_hex("#fff").unwrap(), Color::WHITE);
        assert_eq!(Color::from_hex("#00000080").unwrap().to_hex(), "#00000080");
        assert!(Color::from_hex("#12").is_none());
        assert!(Color::from_hex("#zzzzzz").is_none());
    }

    #[test]
    fn srgb_roundtrip() {
        for i in 0..=255 {
            let v = i as f32 / 255.0;
            assert!((linear_to_srgb(srgb_to_linear(v)) - v).abs() < 1e-5);
        }
    }

    #[test]
    fn matrices_invert() {
        for m in [YuvMatrix::Bt601, YuvMatrix::Bt709, YuvMatrix::Bt2020] {
            let a = m.rgb_to_ycbcr();
            let b = m.ycbcr_to_rgb();
            for (i, row) in b.iter().enumerate() {
                #[allow(clippy::needless_range_loop)]
                for j in 0..3 {
                    let v: f32 = (0..3).map(|k| row[k] * a[k][j]).sum();
                    let expect = if i == j { 1.0 } else { 0.0 };
                    assert!((v - expect).abs() < 1e-5, "{m:?} {i} {j} {v}");
                }
            }
        }
    }
}
