//! EBU R128 loudness measurement (§11) via the `ebur128` crate.

use crate::{CHANNELS, RATE};

/// Integrated loudness (LUFS) of interleaved stereo 48 kHz samples.
pub fn integrated_lufs(samples: &[f32]) -> Option<f64> {
    let mut m = ebur128::EbuR128::new(CHANNELS as u32, RATE, ebur128::Mode::I | ebur128::Mode::TRUE_PEAK).ok()?;
    m.add_frames_f32(samples).ok()?;
    let l = m.loudness_global().ok()?;
    l.is_finite().then_some(l)
}

/// Loudness of a running signal, in LUFS (`None`: silence so far).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Loudness {
    pub momentary: Option<f32>,
    pub short_term: Option<f32>,
    pub integrated: Option<f32>,
}

/// Measures the master while it plays.
pub struct LiveLoudness(Option<ebur128::EbuR128>);

impl std::fmt::Debug for LiveLoudness {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("LiveLoudness")
    }
}

impl Default for LiveLoudness {
    fn default() -> Self {
        use ebur128::Mode;
        Self(ebur128::EbuR128::new(CHANNELS as u32, RATE, Mode::I | Mode::S | Mode::M | Mode::HISTOGRAM).ok())
    }
}

impl LiveLoudness {
    pub fn add(&mut self, samples: &[f32]) {
        if let Some(m) = &mut self.0 {
            let _ = m.add_frames_f32(samples);
        }
    }

    pub fn read(&self) -> Loudness {
        let v = |r: Result<f64, ebur128::Error>| r.ok().filter(|l| l.is_finite() && *l > -70.0).map(|l| l as f32);
        self.0.as_ref().map_or_else(Loudness::default, |m| Loudness {
            momentary: v(m.loudness_momentary()),
            short_term: v(m.loudness_shortterm()),
            integrated: v(m.loudness_global()),
        })
    }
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
        let mut live = LiveLoudness::default();
        assert_eq!(live.read(), Loudness::default());
        s.chunks(1024).for_each(|c| live.add(c));
        let r = live.read();
        for v in [r.momentary, r.short_term, r.integrated] {
            assert!((v.unwrap_or(f32::NAN) - l as f32).abs() < 0.2, "{r:?} {l}");
        }
        assert!(integrated_lufs(&vec![0.0; 48_000 * 2]).is_none());
    }
}
