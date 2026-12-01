//! Audio-based alignment of recordings of the same event (multicam sync).

use realfft::RealFftPlanner;

/// Result of aligning `other` against `reference`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Alignment {
    /// Seconds to add to a time in `other` to get the same moment in
    /// `reference` (positive: `other` started recording later).
    pub offset_secs: f64,
    /// Peak-to-mean ratio of the cross-correlation (≳ 6 is a confident match).
    pub confidence: f32,
}

/// Aligns two onset envelopes sampled at `rate` Hz by FFT cross-correlation,
/// with sub-sample (parabolic) peak refinement.
pub fn align(reference: &[f32], other: &[f32], rate: u32) -> Option<Alignment> {
    if reference.len() < 8 || other.len() < 8 {
        return None;
    }
    let norm = |v: &[f32]| -> Vec<f32> {
        let mean = v.iter().sum::<f32>() / v.len() as f32;
        let sd = (v.iter().map(|x| (x - mean).powi(2)).sum::<f32>() / v.len() as f32).sqrt().max(1e-6);
        v.iter().map(|x| (x - mean) / sd).collect()
    };
    let (a, b) = (norm(reference), norm(other));
    let n = (a.len() + b.len()).next_power_of_two();
    let mut planner = RealFftPlanner::<f32>::new();
    let fwd = planner.plan_fft_forward(n);
    let inv = planner.plan_fft_inverse(n);
    let mut pa = vec![0f32; n];
    let mut pb = vec![0f32; n];
    pa[..a.len()].copy_from_slice(&a);
    pb[..b.len()].copy_from_slice(&b);
    let mut fa = fwd.make_output_vec();
    let mut fb = fwd.make_output_vec();
    fwd.process(&mut pa, &mut fa).ok()?;
    fwd.process(&mut pb, &mut fb).ok()?;
    // corr[k] = Σ a[i + k] · b[i]  (k may be negative, wrapped).
    let mut prod: Vec<_> = fa.iter().zip(&fb).map(|(x, y)| x * y.conj()).collect();
    let mut corr = vec![0f32; n];
    inv.process(&mut prod, &mut corr).ok()?;
    // Only lags where the recordings overlap meaningfully (≥ 10% of the shorter).
    let min_overlap = (a.len().min(b.len()) / 10).max(4) as isize;
    let lag_of = |k: usize| if k < n / 2 { k as isize } else { k as isize - n as isize };
    let valid = |lag: isize| {
        let start = lag.max(0);
        let end = (lag + b.len() as isize).min(a.len() as isize);
        end - start >= min_overlap
    };
    let (mut best_k, mut best) = (0usize, f32::MIN);
    let mut sum = 0f64;
    let mut count = 0usize;
    for (k, &c) in corr.iter().enumerate() {
        if !valid(lag_of(k)) {
            continue;
        }
        sum += f64::from(c.abs());
        count += 1;
        if c > best {
            best = c;
            best_k = k;
        }
    }
    if count == 0 {
        return None;
    }
    let mean = (sum / count as f64) as f32;
    let at = |k: usize| corr[k % n];
    let (cm, c0, cp) = (at(best_k + n - 1), at(best_k), at(best_k + 1));
    let d = cm - 2.0 * c0 + cp;
    let frac = if d < 0.0 { (0.5 * (cm - cp) / d).clamp(-0.5, 0.5) } else { 0.0 };
    let lag = lag_of(best_k) as f64 + f64::from(frac);
    Some(Alignment { offset_secs: lag / f64::from(rate), confidence: best / mean.max(1e-6) })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_known_offset_with_noise_and_gain() {
        // Sparse random "claps" plus noise; `other` starts 3.37 s later and is quieter.
        let mut seed = 12345u32;
        let mut rnd = || {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / 16_777_216.0
        };
        let base: Vec<f32> = (0..6000).map(|_| if rnd() > 0.97 { 1.0 + rnd() } else { 0.0 }).collect();
        let shift = 337usize; // 3.37 s at 100 Hz
        let other: Vec<f32> = base[shift..shift + 4000].iter().map(|v| v * 0.4 + rnd() * 0.15).collect();
        let r = align(&base, &other, 100).expect("aligned");
        assert!((r.offset_secs - 3.37).abs() < 0.015, "{r:?}");
        assert!(r.confidence > 6.0, "{r:?}");
        // Reversed roles give the negative offset.
        let r2 = align(&other, &base, 100).expect("aligned");
        assert!((r2.offset_secs + 3.37).abs() < 0.015, "{r2:?}");
    }
}
