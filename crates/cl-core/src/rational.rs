//! Normalized rational numbers and frame-rate presets.

use serde::{Deserialize, Serialize};
use std::fmt;

/// Greatest common divisor (always non-negative).
pub const fn gcd(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        let t = a % b;
        a = b;
        b = t;
    }
    a
}

/// A normalized rational `num/den` with `den > 0` and `gcd(num, den) == 1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Rational {
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub num: i64,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub den: i64,
}

#[derive(Deserialize)]
struct RawRational {
    num: i64,
    den: i64,
}

impl<'de> Deserialize<'de> for Rational {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let r = RawRational::deserialize(d)?;
        Rational::new(r.num, r.den).map_err(serde::de::Error::custom)
    }
}

/// Error creating a rational.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RationalError {
    #[error("rational denominator must not be zero")]
    ZeroDenominator,
}

impl Rational {
    pub const ZERO: Self = Self { num: 0, den: 1 };
    pub const ONE: Self = Self { num: 1, den: 1 };

    /// Creates a normalized rational.
    pub const fn new(num: i64, den: i64) -> Result<Self, RationalError> {
        if den == 0 {
            return Err(RationalError::ZeroDenominator);
        }
        let g = gcd(num, den);
        let sign = if den < 0 { -1 } else { 1 };
        Ok(Self { num: sign * num / g, den: sign * den / g })
    }

    /// Creates a rational from an integer.
    pub const fn from_int(v: i64) -> Self {
        Self { num: v, den: 1 }
    }

    pub fn as_f64(self) -> f64 {
        self.num as f64 / self.den as f64
    }

    /// Reciprocal. Returns `None` for zero.
    pub fn recip(self) -> Option<Self> {
        Self::new(self.den, self.num).ok()
    }

    /// Best rational approximation of a float with a bounded denominator,
    /// snapping to well-known NTSC rates when close.
    pub fn approximate(value: f64, max_den: i64) -> Self {
        for preset in FrameRate::PRESETS {
            if (preset.as_f64() - value).abs() < 1e-3 {
                return preset;
            }
        }
        // Continued fraction expansion.
        let (mut h0, mut h1, mut k0, mut k1) = (0_i64, 1_i64, 1_i64, 0_i64);
        let mut x = value;
        for _ in 0..32 {
            let a = x.floor();
            let ai = a as i64;
            let h2 = ai.saturating_mul(h1).saturating_add(h0);
            let k2 = ai.saturating_mul(k1).saturating_add(k0);
            if k2 > max_den || k2 <= 0 {
                break;
            }
            (h0, h1, k0, k1) = (h1, h2, k1, k2);
            let frac = x - a;
            if frac.abs() < 1e-12 {
                break;
            }
            x = 1.0 / frac;
        }
        Self::new(h1, k1.max(1)).unwrap_or(Self::ONE)
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.den == 1 { write!(f, "{}", self.num) } else { write!(f, "{}/{}", self.num, self.den) }
    }
}

impl Default for Rational {
    fn default() -> Self {
        FrameRate::FPS_30
    }
}

/// Frame-rate presets (as rationals).
#[derive(Debug)]
pub struct FrameRate;

impl FrameRate {
    pub const FPS_23_976: Rational = Rational { num: 24000, den: 1001 };
    pub const FPS_24: Rational = Rational { num: 24, den: 1 };
    pub const FPS_25: Rational = Rational { num: 25, den: 1 };
    pub const FPS_29_97: Rational = Rational { num: 30000, den: 1001 };
    pub const FPS_30: Rational = Rational { num: 30, den: 1 };
    pub const FPS_48: Rational = Rational { num: 48, den: 1 };
    pub const FPS_50: Rational = Rational { num: 50, den: 1 };
    pub const FPS_59_94: Rational = Rational { num: 60000, den: 1001 };
    pub const FPS_60: Rational = Rational { num: 60, den: 1 };
    pub const FPS_120: Rational = Rational { num: 120, den: 1 };

    pub const PRESETS: [Rational; 10] = [
        Self::FPS_23_976,
        Self::FPS_24,
        Self::FPS_25,
        Self::FPS_29_97,
        Self::FPS_30,
        Self::FPS_48,
        Self::FPS_50,
        Self::FPS_59_94,
        Self::FPS_60,
        Self::FPS_120,
    ];

    /// True for 29.97 and 59.94, which use drop-frame timecode.
    pub fn is_drop_frame(rate: Rational) -> bool {
        rate == Self::FPS_29_97 || rate == Self::FPS_59_94
    }

    /// Nominal integer frames per second used by timecode (e.g. 30 for 29.97).
    pub fn nominal(rate: Rational) -> i64 {
        (rate.num + rate.den - 1) / rate.den
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes() {
        let r = Rational::new(60, -2).unwrap();
        assert_eq!(r, Rational { num: -30, den: 1 });
        assert_eq!(Rational::new(30000, 1001).unwrap(), FrameRate::FPS_29_97);
        assert!(Rational::new(1, 0).is_err());
    }

    #[test]
    fn approximates() {
        assert_eq!(Rational::approximate(29.97, 1001), FrameRate::FPS_29_97);
        assert_eq!(Rational::approximate(25.0, 1001), FrameRate::FPS_25);
        assert_eq!(Rational::approximate(0.5, 100), Rational::new(1, 2).unwrap());
    }

    #[test]
    fn serde_rejects_zero_den() {
        assert!(serde_json::from_str::<Rational>(r#"{"num":1,"den":0}"#).is_err());
        let r: Rational = serde_json::from_str(r#"{"num":60,"den":2}"#).unwrap();
        assert_eq!(r, FrameRate::FPS_30);
    }

    #[test]
    fn nominal_and_drop() {
        assert_eq!(FrameRate::nominal(FrameRate::FPS_29_97), 30);
        assert_eq!(FrameRate::nominal(FrameRate::FPS_23_976), 24);
        assert!(FrameRate::is_drop_frame(FrameRate::FPS_59_94));
        assert!(!FrameRate::is_drop_frame(FrameRate::FPS_30));
    }
}
