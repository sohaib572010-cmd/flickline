//! Camera-motion analysis and video stabilization.
//!
//! Self-contained (no `vidstab` dependency, so it behaves identically with
//! any ffmpeg build on Linux and Windows):
//!
//! 1. [`analyze`] decodes the clip once as small grayscale frames and
//!    estimates the global motion between consecutive frames: block matching
//!    on a 2-level pyramid with sub-pixel refinement, then a robust
//!    least-squares similarity fit (translation + rotation + scale) that
//!    rejects outlier blocks (moving subjects).
//! 2. The per-frame deltas are stored as a [`MotionTrack`] (a small binary
//!    file next to the other derived media).
//! 3. [`corrections`] turns a track into per-frame correcting transforms for
//!    given settings: the camera trajectory is smoothed with a Gaussian (or
//!    locked, "tripod"), the correction is `smoothed − raw`, and one constant
//!    zoom per clip hides the moving borders without visible "pumping".
//!
//! The renderer applies the correction as a pre-transform of the source
//! picture, so crop, transform, masks and effects work on stabilized footage.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use cl_core::{Rational, Time};
use std::io::Read;
use std::path::Path;
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};

/// Width of analysis frames (height follows the display aspect).
pub const ANALYSIS_W: u32 = 320;
const MAGIC: &[u8; 4] = b"CLMT";
const VERSION: u32 = 1;

/// Per-frame camera motion of one media file.
#[derive(Debug, Clone, PartialEq)]
pub struct MotionTrack {
    pub fps: f64,
    /// Analysis frame size (display orientation).
    pub width: u32,
    pub height: u32,
    /// `deltas[i]` = content motion from frame `i-1` to `i` (`deltas[0]` is
    /// identity): `[dx, dy]` as fractions of width/height, rotation in
    /// radians (clockwise on screen), `ln(scale)`.
    pub deltas: Vec<[f32; 4]>,
}

impl MotionTrack {
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut v = Vec::with_capacity(28 + self.deltas.len() * 16);
        v.extend_from_slice(MAGIC);
        v.extend_from_slice(&VERSION.to_le_bytes());
        v.extend_from_slice(&self.fps.to_le_bytes());
        v.extend_from_slice(&self.width.to_le_bytes());
        v.extend_from_slice(&self.height.to_le_bytes());
        v.extend_from_slice(&(self.deltas.len() as u32).to_le_bytes());
        for d in &self.deltas {
            for x in d {
                v.extend_from_slice(&x.to_le_bytes());
            }
        }
        v
    }

    pub fn from_bytes(b: &[u8]) -> Option<Self> {
        let u32_at = |o: usize| b.get(o..o + 4).map(|s| u32::from_le_bytes([s[0], s[1], s[2], s[3]]));
        if b.get(0..4)? != MAGIC || u32_at(4)? != VERSION {
            return None;
        }
        let fps = f64::from_le_bytes(b.get(8..16)?.try_into().ok()?);
        let (width, height, n) = (u32_at(16)?, u32_at(20)?, u32_at(24)? as usize);
        let body = b.get(28..28 + n * 16)?;
        let deltas = body
            .as_chunks::<16>()
            .0
            .iter()
            .map(|c| {
                let f = |i: usize| f32::from_le_bytes([c[i], c[i + 1], c[i + 2], c[i + 3]]);
                [f(0), f(4), f(8), f(12)]
            })
            .collect();
        Some(Self { fps, width, height, deltas })
    }

    pub fn load(path: &Path) -> Option<Self> {
        Self::from_bytes(&std::fs::read(path).ok()?)
    }

    /// Frame index for a source time.
    pub fn frame_at(&self, t: Time) -> usize {
        let i = (t.as_secs_f64() * self.fps).round().max(0.0) as usize;
        i.min(self.deltas.len().saturating_sub(1))
    }
}

/// User-facing stabilization settings (mirrors `cl_model::Stabilize`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StabSettings {
    /// 0..1: how much camera motion is removed (smoothing window).
    pub strength: f32,
    /// Lock the camera to the first frame instead of smoothing.
    pub tripod: bool,
    /// Zoom in enough to hide the moving borders.
    pub auto_zoom: bool,
}

impl StabSettings {
    /// Cache key (settings quantized to 1%).
    pub fn key(&self) -> u32 {
        ((self.strength.clamp(0.0, 1.0) * 100.0).round() as u32)
            | (u32::from(self.tripod) << 8)
            | (u32::from(self.auto_zoom) << 9)
    }
}

/// Correcting transforms for every frame of a track.
#[derive(Debug, Clone, PartialEq)]
pub struct Corrections {
    /// `[dx, dy, rotation, ln(scale)]` to apply to the content of frame `i`.
    pub frames: Vec<[f32; 4]>,
    /// Constant zoom (≥ 1) for the whole clip.
    pub zoom: f32,
}

/// Largest correction allowed per axis (fraction of the frame); beyond this
/// the borders could not be hidden with a reasonable zoom.
const MAX_SHIFT: f32 = 0.12;
const MAX_ROT: f32 = 0.10;
const MAX_ZOOM: f32 = 1.35;

/// Computes per-frame corrections for `s`.
pub fn corrections(track: &MotionTrack, s: StabSettings) -> Corrections {
    let n = track.deltas.len();
    if n == 0 {
        return Corrections { frames: Vec::new(), zoom: 1.0 };
    }
    // Raw camera trajectory (cumulative content motion).
    let mut traj = vec![[0f32; 4]; n];
    for i in 1..n {
        for k in 0..4 {
            traj[i][k] = traj[i - 1][k] + track.deltas[i][k];
        }
    }
    let smooth: Vec<[f32; 4]> = if s.tripod {
        vec![traj[0]; n]
    } else {
        // Gaussian sigma in frames, normalized to 30 fps.
        let fps_k = (track.fps / 30.0).max(0.25) as f32;
        let sigma = (2.0 + s.strength.clamp(0.0, 1.0).powf(1.3) * 58.0) * fps_k;
        gaussian(&traj, sigma)
    };
    let mut frames: Vec<[f32; 4]> = (0..n)
        .map(|i| {
            let c = |k: usize| smooth[i][k] - traj[i][k];
            [
                c(0).clamp(-MAX_SHIFT, MAX_SHIFT),
                c(1).clamp(-MAX_SHIFT, MAX_SHIFT),
                c(2).clamp(-MAX_ROT, MAX_ROT),
                c(3).clamp(-0.1, 0.1),
            ]
        })
        .collect();
    if !s.tripod && s.strength <= 0.0 {
        frames.fill([0.0; 4]);
    }
    let zoom = if s.auto_zoom { cover_zoom(&frames, track.width, track.height) } else { 1.0 };
    Corrections { frames, zoom }
}

/// Zoom that keeps the frame covered for (almost) every correction. Uses the
/// 98th percentile so one bad frame does not crop the whole clip.
fn cover_zoom(frames: &[[f32; 4]], w: u32, h: u32) -> f32 {
    let r = (w as f32 / h.max(1) as f32).max(h as f32 / w.max(1) as f32);
    let mut need: Vec<f32> = frames
        .iter()
        .map(|f| {
            let (s, c) = f[2].abs().sin_cos();
            let rot = c + s * r;
            (rot + 2.0 * f[0].abs().max(f[1].abs())) / f[3].exp()
        })
        .collect();
    need.sort_by(f32::total_cmp);
    let p = need[((need.len() - 1) as f32 * 0.98) as usize];
    p.clamp(1.0, MAX_ZOOM)
}

fn gaussian(x: &[[f32; 4]], sigma: f32) -> Vec<[f32; 4]> {
    let n = x.len() as isize;
    let r = (sigma * 3.0).ceil() as isize;
    let w: Vec<f32> = (-r..=r).map(|i| (-(i * i) as f32 / (2.0 * sigma * sigma)).exp()).collect();
    (0..n)
        .map(|i| {
            let mut acc = [0f32; 4];
            let mut sum = 0.0;
            for (j, wj) in (-r..=r).zip(&w) {
                // Mirror at the ends so the trajectory is not pulled to zero.
                let mut k = i + j;
                if k < 0 {
                    k = -k;
                }
                if k >= n {
                    k = 2 * (n - 1) - k;
                }
                let k = k.clamp(0, n - 1) as usize;
                for (a, v) in acc.iter_mut().zip(&x[k]) {
                    *a += wj * v;
                }
                sum += wj;
            }
            acc.map(|a| a / sum)
        })
        .collect()
}

// ---------------------------------------------------------------- analysis

/// A grayscale frame.
#[derive(Debug, Clone)]
pub struct Gray {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Gray {
    fn at(&self, x: isize, y: isize) -> u8 {
        let x = x.clamp(0, self.w as isize - 1) as usize;
        let y = y.clamp(0, self.h as isize - 1) as usize;
        self.px[y * self.w + x]
    }

    fn half(&self) -> Gray {
        let (w, h) = (self.w / 2, self.h / 2);
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let s = |dx: usize, dy: usize| u16::from(self.px[(2 * y + dy) * self.w + 2 * x + dx]);
                px.push(((s(0, 0) + s(1, 0) + s(0, 1) + s(1, 1) + 2) / 4) as u8);
            }
        }
        Gray { w, h, px }
    }
}

fn sad(a: &Gray, ax: isize, ay: isize, b: &Gray, bx: isize, by: isize, size: isize) -> u32 {
    let mut s = 0u32;
    let inside = ax >= 0
        && ay >= 0
        && bx >= 0
        && by >= 0
        && ax + size <= a.w as isize
        && ay + size <= a.h as isize
        && bx + size <= b.w as isize
        && by + size <= b.h as isize;
    if inside {
        for y in 0..size {
            let ra = &a.px[(ay + y) as usize * a.w + ax as usize..][..size as usize];
            let rb = &b.px[(by + y) as usize * b.w + bx as usize..][..size as usize];
            s += ra.iter().zip(rb).map(|(p, q)| u32::from(p.abs_diff(*q))).sum::<u32>();
        }
    } else {
        for y in 0..size {
            for x in 0..size {
                s += u32::from(a.at(ax + x, ay + y).abs_diff(b.at(bx + x, by + y)));
            }
        }
    }
    s
}

/// Best displacement of the block at (x, y) of `a` within `b`, searching
/// `center ± radius`. Returns (dx, dy, cost, runner-up cost), where the
/// runner-up is the best cost more than 2 px away from the winner — close
/// to the winner means the match is ambiguous (repeated texture).
fn search(
    a: &Gray,
    b: &Gray,
    x: isize,
    y: isize,
    size: isize,
    center: (isize, isize),
    radius: isize,
) -> (isize, isize, u32, u32) {
    let side = (2 * radius + 1) as usize;
    let mut costs = Vec::with_capacity(side * side);
    let mut best = (center.0, center.1, u32::MAX);
    for dy in center.1 - radius..=center.1 + radius {
        for dx in center.0 - radius..=center.0 + radius {
            let c = sad(a, x, y, b, x + dx, y + dy, size);
            costs.push((dx, dy, c));
            if c < best.2 {
                best = (dx, dy, c);
            }
        }
    }
    let second = costs
        .iter()
        .filter(|(dx, dy, _)| (dx - best.0).abs() > 2 || (dy - best.1).abs() > 2)
        .map(|c| c.2)
        .min()
        .unwrap_or(u32::MAX);
    (best.0, best.1, best.2, second)
}

/// Sub-pixel offset of a parabola through three costs around the minimum.
fn parabola(cm: u32, c0: u32, cp: u32) -> f32 {
    let (cm, c0, cp) = (cm as f32, c0 as f32, cp as f32);
    let d = cm - 2.0 * c0 + cp;
    if d <= 0.0 { 0.0 } else { (0.5 * (cm - cp) / d).clamp(-0.5, 0.5) }
}

/// Global motion `[dx, dy, rot, ln_scale]` from `prev` to `cur` (dx/dy in pixels).
pub fn estimate(prev: &Gray, cur: &Gray) -> Option<[f32; 4]> {
    const GX: usize = 10;
    const GY: usize = 7;
    const B: isize = 24;
    let (w, h) = (prev.w as isize, prev.h as isize);
    if w < 64 || h < 48 {
        return None;
    }
    let (ph, ch) = (prev.half(), cur.half());
    let margin = 20isize;
    let mut pts: Vec<([f32; 2], [f32; 2])> = Vec::with_capacity(GX * GY);
    for gy in 0..GY {
        for gx in 0..GX {
            let x = margin + ((w - 2 * margin - B) * gx as isize) / (GX as isize - 1);
            let y = margin + ((h - 2 * margin - B) * gy as isize) / (GY as isize - 1);
            // Skip flat blocks (no texture to match).
            let mut sum = 0u32;
            let mut sq = 0u64;
            for yy in 0..B {
                for xx in 0..B {
                    let v = u32::from(prev.at(x + xx, y + yy));
                    sum += v;
                    sq += u64::from(v * v);
                }
            }
            let nn = (B * B) as f32;
            let var = sq as f32 / nn - (sum as f32 / nn).powi(2);
            if var < 30.0 {
                continue;
            }
            // Coarse search at half resolution (±24 px at full resolution).
            let (cx, cy, cb, c2) = search(&ph, &ch, x / 2, y / 2, B / 2, (0, 0), 12);
            if c2 as f32 <= cb as f32 * 1.2 + 4.0 {
                continue; // ambiguous: repeated pattern or flat area
            }
            // Refine at full resolution.
            let (fx, fy, c0, _) = search(prev, cur, x, y, B, (cx * 2, cy * 2), 2);
            let sx =
                parabola(sad(prev, x, y, cur, x + fx - 1, y + fy, B), c0, sad(prev, x, y, cur, x + fx + 1, y + fy, B));
            let sy =
                parabola(sad(prev, x, y, cur, x + fx, y + fy - 1, B), c0, sad(prev, x, y, cur, x + fx, y + fy + 1, B));
            // Reject ambiguous matches (cost close to the block's own energy).
            if c0 as f32 > nn * 24.0 {
                continue;
            }
            let p = [(x + B / 2) as f32 - w as f32 / 2.0, (y + B / 2) as f32 - h as f32 / 2.0];
            pts.push((p, [p[0] + fx as f32 + sx, p[1] + fy as f32 + sy]));
        }
    }
    fit_similarity(&pts)
}

/// Robust similarity fit `q = s·R(θ)·p + t`; returns `[tx, ty, θ, ln s]`.
fn fit_similarity(pts: &[([f32; 2], [f32; 2])]) -> Option<[f32; 4]> {
    if pts.len() < 4 {
        return None;
    }
    let fit = |set: &[&([f32; 2], [f32; 2])]| -> Option<(f32, f32, f32, f32)> {
        let n = set.len() as f32;
        let (mut pmx, mut pmy, mut qmx, mut qmy) = (0.0, 0.0, 0.0, 0.0);
        for (p, q) in set {
            pmx += p[0];
            pmy += p[1];
            qmx += q[0];
            qmy += q[1];
        }
        let (pmx, pmy, qmx, qmy) = (pmx / n, pmy / n, qmx / n, qmy / n);
        let (mut num_a, mut num_b, mut den) = (0.0, 0.0, 0.0);
        for (p, q) in set {
            let (px, py, qx, qy) = (p[0] - pmx, p[1] - pmy, q[0] - qmx, q[1] - qmy);
            num_a += px * qx + py * qy;
            num_b += px * qy - py * qx;
            den += px * px + py * py;
        }
        if den < 1e-3 {
            return None;
        }
        let (a, b) = (num_a / den, num_b / den);
        Some((a, b, qmx - (a * pmx - b * pmy), qmy - (b * pmx + a * pmy)))
    };
    // Robust start: blocks that agree with the median displacement (tolerates
    // up to half the blocks on moving subjects/overlays). The tolerance grows
    // with distance from the center so that rotation is not rejected.
    let med = |k: usize| {
        let mut v: Vec<f32> = pts.iter().map(|(p, q)| q[k] - p[k]).collect();
        v.sort_by(f32::total_cmp);
        v[v.len() / 2]
    };
    let (mx, my) = (med(0), med(1));
    let mut inliers: Vec<&([f32; 2], [f32; 2])> = pts
        .iter()
        .filter(|(p, q)| {
            let tol = 1.5 + 0.03 * p[0].hypot(p[1]);
            (q[0] - p[0] - mx).hypot(q[1] - p[1] - my) <= tol
        })
        .collect();
    if inliers.len() < 4 {
        return None;
    }
    let mut model = fit(&inliers)?;
    for _ in 0..3 {
        let (a, b, tx, ty) = model;
        let mut res: Vec<f32> = pts
            .iter()
            .map(|(p, q)| {
                ((a * p[0] - b * p[1] + tx - q[0]).powi(2) + (b * p[0] + a * p[1] + ty - q[1]).powi(2)).sqrt()
            })
            .collect();
        let mut sorted = res.clone();
        sorted.sort_by(f32::total_cmp);
        let thr = (sorted[sorted.len() / 2] * 2.5).max(0.75);
        inliers = pts.iter().zip(res.drain(..)).filter(|(_, r)| *r <= thr).map(|(p, _)| p).collect();
        if inliers.len() < 4 || inliers.len() * 10 < pts.len() * 3 {
            // Mostly independent motion (or a cut): no reliable camera motion.
            return None;
        }
        model = fit(&inliers)?;
    }
    let (a, b, tx, ty) = model;
    let scale = (a * a + b * b).sqrt();
    if !(0.8..=1.25).contains(&scale) {
        return None;
    }
    Some([tx, ty, b.atan2(a), scale.ln()])
}

/// Decodes `path` as small grayscale frames and estimates its camera motion.
/// `progress` receives 0..1; `cancel` aborts (returns `Decode("cancelled")`).
pub fn analyze(
    path: &Path,
    fps: Rational,
    duration: Time,
    display: (u32, u32),
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(f32),
) -> Result<MotionTrack> {
    let w = ANALYSIS_W as usize;
    let h = ((ANALYSIS_W as f32 * display.1 as f32 / display.0.max(1) as f32 / 2.0).round() as usize * 2).max(48);
    let mut c = ffmpeg();
    c.arg("-i").arg(path);
    c.args(["-an", "-sn", "-dn", "-vf"]);
    c.arg(format!("scale={w}:{h}:flags=area,format=gray"));
    c.args(["-f", "rawvideo", "-"]);
    c.stdout(Stdio::piped()).stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| MediaError::Tool(e.to_string()))?;
    let mut out = child.stdout.take().ok_or_else(|| MediaError::Tool("no stdout".into()))?;
    let fps_f = fps.as_f64().max(1.0);
    let total = (duration.as_secs_f64() * fps_f).max(1.0);
    let frame_len = w * h;
    let mut deltas: Vec<[f32; 4]> = vec![[0.0; 4]];
    let mut prev: Option<Gray> = None;
    // Frames are processed in batches; each consecutive pair is independent,
    // so a batch is matched in parallel across cores.
    const BATCH: usize = 48;
    let workers = std::thread::available_parallelism().map_or(4, std::num::NonZero::get).clamp(1, 16);
    let mut done = false;
    while !done {
        let mut batch: Vec<Gray> = Vec::with_capacity(BATCH + 1);
        if let Some(p) = prev.take() {
            batch.push(p);
        }
        while batch.len() < BATCH + 1 {
            let mut px = vec![0u8; frame_len];
            if out.read_exact(&mut px).is_err() {
                done = true;
                break;
            }
            batch.push(Gray { w, h, px });
        }
        if cancel.load(Ordering::Acquire) {
            let _ = child.kill();
            let _ = child.wait();
            return Err(MediaError::Decode("cancelled".into()));
        }
        if batch.len() >= 2 {
            let pairs = batch.len() - 1;
            let mut res = vec![[0f32; 4]; pairs];
            let chunk = pairs.div_ceil(workers);
            std::thread::scope(|s| {
                for (ci, slot) in res.chunks_mut(chunk).enumerate() {
                    let batch = &batch;
                    s.spawn(move || {
                        for (j, r) in slot.iter_mut().enumerate() {
                            let i = ci * chunk + j;
                            if let Some(m) = estimate(&batch[i], &batch[i + 1]) {
                                *r = [m[0] / w as f32, m[1] / h as f32, m[2], m[3]];
                            }
                        }
                    });
                }
            });
            deltas.extend(res);
        }
        prev = batch.pop();
        progress((deltas.len() as f64 / total).min(0.99) as f32);
    }
    let _ = child.wait();
    if deltas.len() < 2 {
        return Err(MediaError::Decode("no video frames decoded".into()));
    }
    progress(1.0);
    Ok(MotionTrack { fps: fps_f, width: w as u32, height: h as u32, deltas })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pattern(w: usize, h: usize, ox: f32, oy: f32, rot: f32) -> Gray {
        let (s, c) = rot.sin_cos();
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                // Inverse-map the output pixel into the moving scene.
                let (cx, cy) = (x as f32 - w as f32 / 2.0 - ox, y as f32 - h as f32 / 2.0 - oy);
                let (u, v) = (c * cx + s * cy, -s * cx + c * cy);
                let val = 128.0
                    + 60.0 * (u * 0.21).sin() * (v * 0.17).cos()
                    + 40.0 * ((u * 0.05 + v * 0.09).sin())
                    + 20.0 * ((u * 0.61).sin() * (v * 0.53).sin());
                px.push(val.clamp(0.0, 255.0) as u8);
            }
        }
        Gray { w, h, px }
    }

    #[test]
    fn estimates_translation_with_subpixel_accuracy() {
        let a = pattern(320, 180, 0.0, 0.0, 0.0);
        let b = pattern(320, 180, 5.5, -3.25, 0.0);
        let m = estimate(&a, &b).expect("motion");
        assert!((m[0] - 5.5).abs() < 0.35, "dx {m:?}");
        assert!((m[1] + 3.25).abs() < 0.35, "dy {m:?}");
        assert!(m[2].abs() < 0.004, "rot {m:?}");
    }

    #[test]
    fn estimates_rotation() {
        let a = pattern(320, 180, 0.0, 0.0, 0.0);
        let b = pattern(320, 180, 0.0, 0.0, 0.02);
        let m = estimate(&a, &b).expect("motion");
        assert!((m[2] - 0.02).abs() < 0.004, "rot {m:?}");
        assert!(m[0].abs() < 0.5 && m[1].abs() < 0.5, "{m:?}");
    }

    #[test]
    fn track_roundtrips_and_smooths_shake() {
        // A slow pan (+0.002/frame) with ±0.01 jitter.
        let deltas: Vec<[f32; 4]> = (0..300)
            .map(|i| if i == 0 { [0.0; 4] } else { [0.002 + 0.01 * ((i * 7) as f32).sin(), 0.0, 0.0, 0.0] })
            .collect();
        let t = MotionTrack { fps: 30.0, width: 320, height: 180, deltas };
        assert_eq!(MotionTrack::from_bytes(&t.to_bytes()).as_ref(), Some(&t));
        let c = corrections(&t, StabSettings { strength: 0.6, tripod: false, auto_zoom: true });
        // Residual frame-to-frame motion = raw delta + correction change.
        let jitter = |f: &dyn Fn(usize) -> f32| -> f32 {
            (20..280).map(|i| (f(i) - f(i - 1) - 0.002).abs()).sum::<f32>() / 260.0
        };
        let mut traj = vec![0f32; 300];
        for i in 1..300 {
            traj[i] = traj[i - 1] + t.deltas[i][0];
        }
        let raw = jitter(&|i| traj[i]);
        let stab = jitter(&|i| traj[i] + c.frames[i][0]);
        assert!(stab < raw * 0.2, "raw {raw} stab {stab}");
        assert!(c.zoom > 1.0 && c.zoom <= MAX_ZOOM);
        // Tripod removes the pan too.
        let lock = corrections(&t, StabSettings { strength: 1.0, tripod: true, auto_zoom: false });
        assert!((traj[30] + lock.frames[30][0]).abs() < 1e-5);
        assert_eq!(lock.zoom, 1.0);
    }
}
