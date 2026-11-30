//! EBU R128 loudness measurement (§11) via the `ebur128` crate.

use crate::{CHANNELS, RATE};

/// Integrated loudness (LUFS) of interleaved stereo 48 kHz samples.
pub fn integrated_lufs(samples: &[f32]) -> Option<f64> {
    let mut m = ebur128::EbuR128::new(CHANNELS as u32, RATE, ebur128::Mode::I | ebur128::Mode::TRUE_PEAK).ok()?;
    m.add_frames_f32(samples).ok()?;
    let l = m.loudness_global().ok()?;
    l.is_finite().then_some(l)
}

/// Gain in dB that brings `measured` to `target` (clamped to ±24 dB).
pub fn normalize_gain_db(measured: f64, target: f64) -> f64 {
    (target - measured).clamp(-24.0, 24.0)
}

/// Target presets offered in the UI.
pub const TARGETS: [f32; 4] = [-23.0, -16.0, -14.0, -9.0];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sine_loudness() {
        // A -20 dBFS 1 kHz sine in both channels: mean square -23 dB, +3 dB for
        // two channels, K-weighting (+0.69 dB at 1 kHz) cancels the -0.691
        // offset, so the integrated loudness is -20 LUFS.
        let amp = 10f32.powf(-20.0 / 20.0);
        let s: Vec<f32> = (0..48_000 * 5)
            .flat_map(|i| {
                let v = (2.0 * std::f32::consts::PI * 1000.0 * i as f32 / 48_000.0).sin() * amp;
                [v, v]
            })
            .collect();
        let l = integrated_lufs(&s).unwrap_or(f64::NAN);
        assert!((l + 20.0).abs() < 0.5, "{l}");
        assert!((normalize_gain_db(l, -14.0) - (-14.0 - l)).abs() < 1e-9);
        assert!(integrated_lufs(&vec![0.0; 48_000 * 2]).is_none());
    }
}
