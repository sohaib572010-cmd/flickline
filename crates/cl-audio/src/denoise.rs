//! Noise reduction (spectral gating) for voice recordings: hiss, hum, room
//! tone and fan noise.
//!
//! STFT (1024-point Hann, 75% overlap). The noise floor of every frequency
//! bin is estimated from a low percentile of its magnitude across the
//! processed window ("minimum statistics": pauses between words reveal the
//! floor), so no separate noise-sample step is needed. A Wiener-style gain,
//! smoothed across frequency and time (fast attack, slow release) to avoid
//! "musical noise", is limited by a floor so speech never sounds hollow.

use realfft::RealFftPlanner;

const N: usize = 1024;
const HOP: usize = N / 4;

/// Denoises interleaved stereo `buf` in place. `strength` 0..1.
pub fn apply(buf: &mut [f32], channels: usize, strength: f32) {
    let s = strength.clamp(0.0, 1.0);
    if s <= 0.0 || channels == 0 {
        return;
    }
    let frames = buf.len() / channels;
    if frames < N * 2 {
        return;
    }
    for ch in 0..channels {
        let mono: Vec<f32> = (0..frames).map(|i| buf[i * channels + ch]).collect();
        let out = process(&mono, s);
        for (i, v) in out.into_iter().enumerate() {
            buf[i * channels + ch] = v;
        }
    }
}

fn process(x: &[f32], s: f32) -> Vec<f32> {
    let n_frames = x.len().div_ceil(HOP) + 3;
    let padded_len = (n_frames - 1) * HOP + N;
    // Pad N/2 on the left so the first output samples sit under full windows.
    let mut p = vec![0f32; padded_len + N];
    p[N / 2..N / 2 + x.len()].copy_from_slice(x);
    let win: Vec<f32> = (0..N).map(|i| 0.5 - 0.5 * (2.0 * std::f32::consts::PI * i as f32 / N as f32).cos()).collect();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(N);
    let inv = planner.plan_fft_inverse(N);
    let bins = N / 2 + 1;
    let mut spectra = Vec::with_capacity(n_frames);
    let mut scratch = fwd.make_input_vec();
    for f in 0..n_frames {
        let o = f * HOP;
        for (k, v) in scratch.iter_mut().enumerate() {
            *v = p[o + k] * win[k];
        }
        let mut spec = fwd.make_output_vec();
        if fwd.process(&mut scratch, &mut spec).is_err() {
            return x.to_vec();
        }
        spectra.push(spec);
    }
    // Noise floor per bin: 15th percentile of magnitude over the window.
    let mut floor = vec![0f32; bins];
    let mut col = Vec::with_capacity(n_frames);
    for (b, fl) in floor.iter_mut().enumerate() {
        col.clear();
        col.extend(spectra.iter().map(|sp| sp[b].norm()));
        col.sort_by(f32::total_cmp);
        *fl = col[col.len() * 15 / 100];
    }
    let over = 1.5 + 2.5 * s; // noise over-subtraction
    let min_gain = 10f32.powf(-(6.0 + 18.0 * s) / 20.0); // -6 dB .. -24 dB
    let mut prev = vec![1f32; bins];
    let mut out = vec![0f32; p.len()];
    let mut norm = vec![0f32; p.len()];
    let mut g = vec![0f32; bins];
    let mut time_buf = inv.make_output_vec();
    for (f, spec) in spectra.iter_mut().enumerate() {
        for b in 0..bins {
            let mag = spec[b].norm().max(1e-12);
            let r = (over * floor[b] / mag).powi(2);
            g[b] = (1.0 - r).max(min_gain);
        }
        // Fill isolated holes across neighboring bins (never pull peaks
        // down), then smooth over time.
        let raw = g.clone();
        for b in 0..bins {
            let lo = b.saturating_sub(1);
            let hi = (b + 1).min(bins - 1);
            let avg = raw[lo..=hi].iter().sum::<f32>() / (hi - lo + 1) as f32;
            let target = raw[b].max(avg).max(min_gain);
            // Fast attack (opening for speech), slower release.
            let k = if target > prev[b] { 0.7 } else { 0.25 };
            prev[b] += (target - prev[b]) * k;
            spec[b] *= prev[b];
        }
        spec[0].im = 0.0;
        spec[bins - 1].im = 0.0;
        if inv.process(spec, &mut time_buf).is_err() {
            return x.to_vec();
        }
        let o = f * HOP;
        for k in 0..N {
            out[o + k] += time_buf[k] / N as f32 * win[k];
            norm[o + k] += win[k] * win[k];
        }
    }
    (0..x.len())
        .map(|i| {
            let j = i + N / 2;
            if norm[j] > 1e-6 { out[j] / norm[j] } else { 0.0 }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tone_energy(x: &[f32], freq: f32, rate: f32) -> f32 {
        // Goertzel-like projection onto the tone.
        let (mut re, mut im) = (0.0f32, 0.0f32);
        for (i, v) in x.iter().enumerate() {
            let ph = 2.0 * std::f32::consts::PI * freq * i as f32 / rate;
            re += v * ph.cos();
            im += v * ph.sin();
        }
        (re * re + im * im).sqrt() * 2.0 / x.len() as f32
    }

    #[test]
    fn removes_noise_and_keeps_speech_band_tone() {
        let rate = 48_000.0;
        let n = 96_000;
        let mut seed = 7u32;
        let mut noise = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            ((seed >> 9) as f32 / 4_194_304.0 - 1.0) * 0.05
        };
        // A 300 Hz "voice" that pauses (on 0.4 s, off 0.2 s) over white noise.
        let clean: Vec<f32> = (0..n)
            .map(|i| {
                let t = i as f32 / rate;
                let on = (t % 0.6) < 0.4;
                if on { 0.3 * (2.0 * std::f32::consts::PI * 300.0 * t).sin() } else { 0.0 }
            })
            .collect();
        let noisy: Vec<f32> = clean.iter().map(|c| c + noise()).collect();
        let mut stereo: Vec<f32> = noisy.iter().flat_map(|v| [*v, *v]).collect();
        apply(&mut stereo, 2, 0.8);
        let out: Vec<f32> = stereo.chunks(2).map(|c| c[0]).collect();
        let err = |y: &[f32]| (y.iter().zip(&clean).map(|(a, b)| (a - b).powi(2)).sum::<f32>() / n as f32).sqrt();
        let (before, after) = (err(&noisy), err(&out));
        let gain_db = 20.0 * (before / after).log10();
        eprintln!("error {before:.4} -> {after:.4} ({gain_db:.1} dB)");
        assert!(gain_db > 6.0, "noise reduction only {gain_db:.1} dB ({before} -> {after})");
        // The tone survives (within 1.5 dB).
        let (t_in, t_out) = (tone_energy(&clean, 300.0, rate), tone_energy(&out, 300.0, rate));
        let tone_db = 20.0 * (t_out / t_in).log10();
        eprintln!("tone {tone_db:.2} dB");
        assert!(tone_db > -1.5, "tone attenuated {tone_db:.1} dB");
        // Strength 0 is a no-op.
        let mut same = noisy.clone();
        apply(&mut same, 1, 0.0);
        assert_eq!(same, noisy);
    }
}
