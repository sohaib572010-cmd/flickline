//! Beat/onset detection (§11): spectral-flux onsets with an adaptive
//! threshold and an autocorrelation tempo estimate.

use crate::{CHANNELS, RATE};
use cl_core::Time;
use realfft::RealFftPlanner;

const N: usize = 1024;
const HOP: usize = 512;

#[derive(Debug, Clone, PartialEq)]
pub struct BeatAnalysis {
    pub onsets: Vec<Time>,
    pub bpm: Option<f32>,
}

/// Detects onsets in interleaved stereo 48 kHz audio. `sensitivity` 0..1
/// (higher = more onsets).
pub fn detect(samples: &[f32], sensitivity: f32) -> BeatAnalysis {
    let mono: Vec<f32> = samples.chunks(CHANNELS).map(|c| c.iter().sum::<f32>() / CHANNELS as f32).collect();
    if mono.len() < N * 2 {
        return BeatAnalysis { onsets: Vec::new(), bpm: None };
    }
    let mut planner = RealFftPlanner::<f32>::new();
    let fft = planner.plan_fft_forward(N);
    let window: Vec<f32> =
        (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    let mut input = fft.make_input_vec();
    let mut spec = fft.make_output_vec();
    let mut prev = vec![0.0f32; N / 2 + 1];
    let mut flux = Vec::with_capacity(mono.len() / HOP);
    let mut pos = 0;
    while pos + N <= mono.len() {
        for i in 0..N {
            input[i] = mono[pos + i] * window[i];
        }
        if fft.process(&mut input, &mut spec).is_err() {
            break;
        }
        let mut f = 0.0;
        for (k, c) in spec.iter().enumerate() {
            let mag = (c.norm() + 1e-9).ln();
            let d = mag - prev[k];
            if d > 0.0 {
                f += d;
            }
            prev[k] = mag;
        }
        flux.push(f);
        pos += HOP;
    }
    // Adaptive threshold: local median + offset scaled by sensitivity.
    let w = 8usize;
    let mean = flux.iter().sum::<f32>() / flux.len().max(1) as f32;
    let k = 1.6 - sensitivity.clamp(0.0, 1.0) * 1.0;
    let mut onsets = Vec::new();
    let min_gap = (0.1 * RATE as f32 / HOP as f32) as usize;
    let mut last = 0usize;
    for i in 1..flux.len().saturating_sub(1) {
        let lo = i.saturating_sub(w);
        let hi = (i + w).min(flux.len());
        let mut win: Vec<f32> = flux[lo..hi].to_vec();
        win.sort_by(f32::total_cmp);
        let med = win[win.len() / 2];
        let thr = med * k + mean * 0.2;
        if flux[i] > thr
            && flux[i] >= flux[i - 1]
            && flux[i] > flux[i + 1]
            && (onsets.is_empty() || i - last >= min_gap)
        {
            onsets.push(Time::from_samples((i * HOP) as i64, RATE));
            last = i;
        }
    }
    BeatAnalysis { bpm: tempo(&flux), onsets }
}

fn tempo(flux: &[f32]) -> Option<f32> {
    let fps = RATE as f32 / HOP as f32;
    let mean = flux.iter().sum::<f32>() / flux.len().max(1) as f32;
    let x: Vec<f32> = flux.iter().map(|v| v - mean).collect();
    let lag = |bpm: f32| (60.0 / bpm * fps).round() as usize;
    let (lo, hi) = (lag(180.0), lag(60.0));
    if x.len() < hi * 2 {
        return None;
    }
    let mut best = (0.0f32, 0usize);
    for l in lo..=hi {
        let s: f32 = x.iter().zip(&x[l..]).map(|(a, b)| a * b).sum();
        if s > best.0 {
            best = (s, l);
        }
    }
    (best.1 > 0).then(|| 60.0 * fps / best.1 as f32)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_clicks_and_tempo() {
        // Clicks at 120 BPM (every 0.5 s) for 8 s.
        let mut s = vec![0.0f32; 48_000 * 8 * 2];
        for b in 0..16 {
            let start = b * 24_000;
            for i in 0..400 {
                let v = (1.0 - i as f32 / 400.0) * ((i as f32) * 0.9).sin();
                s[(start + i) * 2] = v;
                s[(start + i) * 2 + 1] = v;
            }
        }
        let r = detect(&s, 0.5);
        assert!((14..=17).contains(&r.onsets.len()), "{}", r.onsets.len());
        let bpm = r.bpm.unwrap_or(0.0);
        assert!((bpm - 120.0).abs() < 4.0 || (bpm - 60.0).abs() < 2.0, "{bpm}");
        // Onsets land near the clicks.
        assert!(r.onsets.iter().any(|t| (t.as_secs_f64() - 1.0).abs() < 0.03));
    }
}
