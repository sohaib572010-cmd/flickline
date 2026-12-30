//! Audio engine (§11). Fixed engine format: 48 kHz, f32, interleaved stereo.

pub mod beats;
pub mod denoise;
#[cfg(feature = "output")]
pub mod device;
pub mod dsp;
pub mod fx;
pub mod loudness;
pub mod mixer;
pub mod output;
pub mod record;
pub mod stretch;
pub mod sync;
pub mod voice;

pub const RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;

/// Converts dB to linear gain; ≤ -60 dB is silence.
pub fn db_to_gain(db: f32) -> f32 {
    if db <= -60.0 { 0.0 } else { 10f32.powf(db / 20.0) }
}

#[cfg(test)]
mod tests {
    #[test]
    fn db() {
        assert_eq!(super::db_to_gain(-80.0), 0.0);
        assert!((super::db_to_gain(0.0) - 1.0).abs() < 1e-6);
        assert!((super::db_to_gain(-6.0206) - 0.5).abs() < 1e-3);
    }
}
