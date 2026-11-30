//! Integer "flick" time (ADR-0006).
//!
//! One flick is 1/705 600 000 of a second. Every common video frame rate
//! (including NTSC 1001-denominator rates) and audio sample rate divides a
//! second into an integer number of flicks, so frame/sample positions never
//! drift. Values are `i64`; one hour is ~2.5e12 flicks, well within the
//! 2^53 range that JavaScript numbers represent exactly.

use crate::rational::Rational;
use serde::{Deserialize, Deserializer, Serialize, Serializer, de};
use std::fmt;
use std::ops::{Add, AddAssign, Neg, Sub, SubAssign};

/// Flicks per second.
pub const FLICKS_PER_SECOND: i64 = 705_600_000;

/// A point in time or a duration, in flicks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct Time(#[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))] pub i64);

impl Serialize for Time {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(self.0)
    }
}

impl<'de> Deserialize<'de> for Time {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct TimeVisitor;
        impl de::Visitor<'_> for TimeVisitor {
            type Value = Time;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an integer or finite floating-point flick count")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(Time(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                i64::try_from(v).map(Time).map_err(|_| E::custom("time out of i64 range"))
            }
            fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
                if !v.is_finite() {
                    return Err(E::custom("non-finite time value"));
                }
                Ok(Time(v.round() as i64))
            }
        }
        d.deserialize_any(TimeVisitor)
    }
}

impl Time {
    pub const ZERO: Self = Self(0);
    pub const MAX: Self = Self(i64::MAX / 4);

    pub const fn from_flicks(f: i64) -> Self {
        Self(f)
    }

    pub const fn flicks(self) -> i64 {
        self.0
    }

    pub const fn from_secs(s: i64) -> Self {
        Self(s * FLICKS_PER_SECOND)
    }

    pub const fn from_millis(ms: i64) -> Self {
        Self(ms * (FLICKS_PER_SECOND / 1000))
    }

    /// From floating seconds (rounded to the nearest flick). Display/input only.
    pub fn from_secs_f64(s: f64) -> Self {
        Self((s * FLICKS_PER_SECOND as f64).round() as i64)
    }

    pub fn as_secs_f64(self) -> f64 {
        self.0 as f64 / FLICKS_PER_SECOND as f64
    }

    /// Duration of one frame at `fps`, in flicks (exact for all presets).
    pub fn frame_duration(fps: Rational) -> Self {
        // FLICKS_PER_SECOND * den / num
        Self(mul_div(FLICKS_PER_SECOND, fps.den, fps.num))
    }

    /// Time of frame `n` at `fps` (exact for all presets).
    pub fn from_frames(n: i64, fps: Rational) -> Self {
        Self(mul_div(n, FLICKS_PER_SECOND * fps.den, fps.num))
    }

    /// Index of the frame containing this time (floor).
    pub fn to_frame_floor(self, fps: Rational) -> i64 {
        div_floor_i128(i128::from(self.0) * i128::from(fps.num), i128::from(FLICKS_PER_SECOND) * i128::from(fps.den))
    }

    /// Index of the nearest frame boundary.
    pub fn to_frame_round(self, fps: Rational) -> i64 {
        let num = i128::from(self.0) * i128::from(fps.num);
        let den = i128::from(FLICKS_PER_SECOND) * i128::from(fps.den);
        div_floor_i128(2 * num + den, 2 * den)
    }

    /// Snaps to the nearest frame boundary at `fps`.
    pub fn snap_to_frame(self, fps: Rational) -> Self {
        Self::from_frames(self.to_frame_round(fps), fps)
    }

    /// Snaps down to the start of the containing frame.
    pub fn floor_to_frame(self, fps: Rational) -> Self {
        Self::from_frames(self.to_frame_floor(fps), fps)
    }

    /// Time of audio sample `n` at `rate` Hz.
    pub fn from_samples(n: i64, rate: u32) -> Self {
        Self(mul_div(n, FLICKS_PER_SECOND, i64::from(rate)))
    }

    /// Sample index containing this time (floor).
    pub fn to_samples(self, rate: u32) -> i64 {
        div_floor_i128(i128::from(self.0) * i128::from(rate), i128::from(FLICKS_PER_SECOND))
    }

    /// Multiplies by a float factor (used for speed scaling), rounding.
    pub fn scale_f64(self, k: f64) -> Self {
        Self((self.0 as f64 * k).round() as i64)
    }

    pub fn abs(self) -> Self {
        Self(self.0.abs())
    }

    pub fn clamp_to(self, lo: Self, hi: Self) -> Self {
        if hi < lo { lo } else { self.clamp(lo, hi) }
    }

    pub const fn is_negative(self) -> bool {
        self.0 < 0
    }
}

fn div_floor_i128(a: i128, b: i128) -> i64 {
    let q = a / b;
    let r = a % b;
    let q = if (r != 0) && ((r < 0) != (b < 0)) { q - 1 } else { q };
    q as i64
}

/// `a * b / c` with i128 intermediate, floor division.
fn mul_div(a: i64, b: i64, c: i64) -> i64 {
    if c == 0 {
        return 0;
    }
    div_floor_i128(i128::from(a) * i128::from(b), i128::from(c))
}

impl Add for Time {
    type Output = Self;
    fn add(self, rhs: Self) -> Self {
        Self(self.0.saturating_add(rhs.0))
    }
}
impl Sub for Time {
    type Output = Self;
    fn sub(self, rhs: Self) -> Self {
        Self(self.0.saturating_sub(rhs.0))
    }
}
impl AddAssign for Time {
    fn add_assign(&mut self, rhs: Self) {
        *self = *self + rhs;
    }
}
impl SubAssign for Time {
    fn sub_assign(&mut self, rhs: Self) {
        *self = *self - rhs;
    }
}
impl Neg for Time {
    type Output = Self;
    fn neg(self) -> Self {
        Self(-self.0)
    }
}

impl fmt::Display for Time {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:.3}s", self.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::rational::FrameRate;
    use proptest::prelude::*;

    #[test]
    fn all_presets_divide_evenly() {
        for fps in FrameRate::PRESETS {
            let fd = Time::frame_duration(fps);
            assert_eq!(fd.0 * fps.num, FLICKS_PER_SECOND * fps.den, "fps {fps}");
        }
        for rate in [44_100_i64, 48_000, 96_000, 22_050, 32_000] {
            assert_eq!(FLICKS_PER_SECOND % rate, 0, "rate {rate}");
        }
    }

    #[test]
    fn frames_roundtrip_ntsc() {
        let fps = FrameRate::FPS_29_97;
        for n in [0, 1, 29, 30, 1799, 107_892, 1_000_000] {
            assert_eq!(Time::from_frames(n, fps).to_frame_floor(fps), n);
        }
    }

    #[test]
    fn snapping() {
        let fps = FrameRate::FPS_30;
        let fd = Time::frame_duration(fps);
        assert_eq!(Time(fd.0 / 2 + 1).snap_to_frame(fps), fd);
        assert_eq!(Time(fd.0 / 2 - 1).snap_to_frame(fps), Time::ZERO);
        assert_eq!(Time(fd.0 - 1).floor_to_frame(fps), Time::ZERO);
        assert_eq!(Time(-1).to_frame_floor(fps), -1);
    }

    #[test]
    fn samples() {
        assert_eq!(Time::from_secs(1).to_samples(48_000), 48_000);
        assert_eq!(Time::from_samples(44_100, 44_100), Time::from_secs(1));
    }

    #[test]
    fn deserializes_integers_and_floats() {
        assert_eq!(serde_json::from_str::<Time>("12345").unwrap(), Time(12345));
        assert_eq!(serde_json::from_str::<Time>("118124180517.0429").unwrap(), Time(118124180517));
        assert_eq!(serde_json::from_str::<Time>("118124180517.8").unwrap(), Time(118124180518));
        assert_eq!(serde_json::to_string(&Time(42)).unwrap(), "42");
    }

    proptest! {
        #[test]
        fn frame_roundtrip(n in -1_000_000i64..10_000_000, idx in 0usize..10) {
            let fps = FrameRate::PRESETS[idx];
            prop_assert_eq!(Time::from_frames(n, fps).to_frame_floor(fps), n);
            prop_assert_eq!(Time::from_frames(n, fps).to_frame_round(fps), n);
        }

        #[test]
        fn floor_is_le(t in -1_000_000_000_000i64..1_000_000_000_000, idx in 0usize..10) {
            let fps = FrameRate::PRESETS[idx];
            let f = Time(t).floor_to_frame(fps);
            prop_assert!(f <= Time(t));
            prop_assert!(Time(t) - f < Time::frame_duration(fps));
        }
    }
}
