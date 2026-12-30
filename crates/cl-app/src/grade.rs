//! Measuring pictures and finding colour settings that change them as asked:
//! the colour picker's sample, white balance from a grey spot, and matching
//! a clip to a reference frame. Plain statistics, solved by trying: the real
//! renderer draws small pictures until the settings fit.

use crate::app::{App, lock};
use crate::{AppError, Result};
use cl_core::{ClipId, Time, Vec2};
use cl_model::eval::evaluate;
use cl_model::{Animatable, ClipKind, ColorAdjust, Project};
use cl_render::{Quality, RenderOptions};
use serde::{Deserialize, Serialize};

/// What the settings should reach.
#[derive(Debug, Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum GradeGoal {
    /// This place of the canvas (0 to 1) becomes neutral grey.
    Neutral { x: f32, y: f32 },
    /// The clip looks like the frame at this time.
    Frame { time: Time },
}

/// Adjustment values, -100 to 100.
#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FittedGrade {
    pub temperature: f32,
    pub tint: f32,
    /// `None` for the white balance alone.
    pub exposure: Option<f32>,
    pub contrast: Option<f32>,
    pub saturation: Option<f32>,
}

/// Number of settings that can be tried.
const N: usize = 5;
type Knobs = [f32; N];
const ROUNDS: usize = 8;

fn color_of(k: &mut ClipKind) -> Option<&mut ColorAdjust> {
    match k {
        ClipKind::Media(m) => Some(&mut m.adjustment),
        ClipKind::Compound(c) => Some(&mut c.adjustment),
        ClipKind::Adjustment(a) => Some(&mut a.adjustment),
        _ => None,
    }
}

fn read_knobs(a: &ColorAdjust, t: Time) -> Knobs {
    [&a.temperature, &a.tint, &a.exposure, &a.contrast, &a.saturation].map(|v| v.eval(t) / 100.0)
}

fn write_knobs(a: &mut ColorAdjust, k: &Knobs) {
    let [t, i, e, c, s] = k.map(|v| Animatable::constant(v * 100.0));
    (a.temperature, a.tint, a.exposure, a.contrast, a.saturation) = (t, i, e, c, s);
}

/// Mean colour, spread of the brightness and strength of colour.
fn measure(px: &[u8]) -> Option<[f32; N]> {
    let (mut sum, mut sq, mut sat, mut n) = ([0.0f64; 3], 0.0f64, 0.0f64, 0.0f64);
    for c in px.as_chunks::<4>().0.iter().filter(|c| c[3] > 250) {
        let v = [c[0], c[1], c[2]].map(|b| f64::from(b) / 255.0);
        let y = 0.2126 * v[0] + 0.7152 * v[1] + 0.0722 * v[2];
        for i in 0..3 {
            sum[i] += v[i];
        }
        sq += y * y;
        sat += v[0].max(v[1]).max(v[2]) - v[0].min(v[1]).min(v[2]);
        n += 1.0;
    }
    if n < 16.0 {
        return None;
    }
    let m = sum.map(|s| s / n);
    let y = 0.2126 * m[0] + 0.7152 * m[1] + 0.0722 * m[2];
    let spread = (sq / n - y * y).max(0.0).sqrt();
    Some([m[0], m[1], m[2], spread, sat / n].map(|v| v as f32))
}

/// Solves `a x = b` for a small symmetric system.
fn solve(mut a: [[f32; N]; N], mut b: [f32; N], n: usize) -> [f32; N] {
    for i in 0..n {
        let p = (i..n).max_by(|x, y| a[*x][i].abs().total_cmp(&a[*y][i].abs())).unwrap_or(i);
        a.swap(i, p);
        b.swap(i, p);
        if a[i][i].abs() < 1e-9 {
            continue;
        }
        for r in 0..n {
            if r != i {
                let f = a[r][i] / a[i][i];
                for c in i..n {
                    a[r][c] -= f * a[i][c];
                }
                b[r] -= f * b[i];
            }
        }
    }
    let mut x = [0.0; N];
    for i in 0..n {
        x[i] = if a[i][i].abs() < 1e-9 { 0.0 } else { b[i] / a[i][i] };
    }
    x
}

/// Looks for the `n` first knobs with the smallest error (Gauss-Newton with
/// damping). `error` gives what is left between the picture and the goal.
fn fit(mut k: Knobs, n: usize, mut error: impl FnMut(&Knobs) -> Result<[f32; N]>) -> Result<Knobs> {
    const STEP: f32 = 0.05;
    let cost = |e: &[f32; N], k: &Knobs| {
        // A little cheaper to leave things alone.
        e.iter().map(|v| v * v).sum::<f32>() + k[..n].iter().map(|v| v * v).sum::<f32>() * 1e-5
    };
    let mut e = error(&k)?;
    let mut damping = 1e-4;
    for _ in 0..ROUNDS {
        let mut slope = [[0.0; N]; N];
        for (i, row) in slope.iter_mut().enumerate().take(n) {
            let d = if k[i] > 0.5 { -STEP } else { STEP };
            let mut near = k;
            near[i] += d;
            let f = error(&near)?;
            for j in 0..N {
                row[j] = (f[j] - e[j]) / d;
            }
        }
        let (mut a, mut b) = ([[0.0; N]; N], [0.0; N]);
        for i in 0..n {
            for j in 0..n {
                a[i][j] = (0..N).map(|m| slope[i][m] * slope[j][m]).sum();
            }
            a[i][i] += 1e-5 + damping;
            b[i] = -(0..N).map(|m| slope[i][m] * e[m]).sum::<f32>() - 1e-5 * k[i];
        }
        let x = solve(a, b, n);
        let mut next = k;
        for i in 0..n {
            next[i] = (k[i] + x[i].clamp(-0.5, 0.5)).clamp(-1.0, 1.0);
        }
        let f = error(&next)?;
        let (old, new) = (cost(&e, &k), cost(&f, &next));
        if new < old {
            (k, e) = (next, f);
            damping *= 0.3;
            if old - new < old * 1e-3 {
                break;
            }
        } else {
            damping = (damping * 10.0).max(1e-3);
            if damping > 1.0 {
                break;
            }
        }
    }
    Ok(k)
}

impl App {
    /// The project with nothing but this clip in it, fully opaque, without
    /// keys, masks, effects and animation. Its colour settings stay.
    fn only_clip(&self, id: ClipId) -> Result<Project> {
        let mut p = Project::clone(&*self.project_arc()?);
        let mut c = p.timeline.clip(id).cloned().ok_or_else(|| AppError::NotFound(format!("clip {id}")))?;
        if matches!(c.kind, ClipKind::Adjustment(_)) {
            // It has no picture of its own: what is below it is measured.
            return Ok(p);
        }
        match &mut c.kind {
            ClipKind::Media(m) => {
                m.effects.clear();
                m.chroma_key = None;
                m.mask = None;
                m.more_masks.clear();
                m.animation = Default::default();
            }
            ClipKind::Compound(k) => {
                k.effects.clear();
                k.mask = None;
                k.animation = Default::default();
            }
            _ => {}
        }
        if let Some(v) = c.visual_mut() {
            v.opacity = Animatable::constant(1.0);
            v.blend_mode = Default::default();
            v.matte = None;
        }
        c.enabled = true;
        c.transition_out = None;
        let track = p.timeline.tracks.iter().find(|tr| tr.clips.iter().any(|x| x.id == id)).cloned();
        let Some(track) = track else { return Err(AppError::NotFound(format!("clip {id}"))) };
        p.timeline.tracks = vec![cl_model::Track { clips: vec![c], hidden: false, ..track }];
        // What the clip leaves open stays transparent and is not counted.
        p.settings.background = cl_model::CanvasFill::Color { color: cl_core::Color::TRANSPARENT };
        Ok(p)
    }

    /// A small picture, `width` pixels wide, as RGBA.
    fn small_picture(&self, p: &Project, t: Time, width: u32) -> Result<(u32, u32, Vec<u8>)> {
        let e = self.engine()?;
        let c = p.settings.canvas;
        let height = ((u64::from(width) * u64::from(c.height)) / u64::from(c.width.max(1))).clamp(16, 4096) as u32;
        let opts = RenderOptions { width, height, quality: Quality::Full };
        let mut r = lock(&e.services.renderer)?;
        Ok(r.render_rgba8(&evaluate(p, t), e.services.media.as_ref(), opts)?)
    }

    /// The colour (display RGB, 0 to 1) a clip's own picture has at a place on
    /// the canvas (0 to 1): without keying, grading, effects and other clips.
    /// Mean of 5×5 pixels; `None` where the clip shows nothing.
    pub fn sample_source_color(&self, clip: ClipId, t: Time, at: Vec2) -> Result<Option<[f32; 3]>> {
        let mut p = self.only_clip(clip)?;
        if let Some(c) = p.timeline.clip_mut(clip) {
            if let Some(a) = color_of(&mut c.kind) {
                *a = ColorAdjust::default();
            }
            match &mut c.kind {
                ClipKind::Media(m) => m.filter = None,
                ClipKind::Compound(k) => k.filter = None,
                _ => {}
            }
        }
        let width = p.settings.canvas.width;
        Ok(spot(&self.small_picture(&p, t, width)?, at))
    }

    /// Colour settings for `clip` that reach `goal`, measured at `t`.
    pub fn fit_grade(&self, clip: ClipId, t: Time, goal: GradeGoal) -> Result<FittedGrade> {
        let mut p = self.only_clip(clip)?;
        let nothing = || AppError::Invalid("the clip shows nothing at this moment".into());
        let c = p.timeline.clip(clip).ok_or_else(nothing)?;
        let rel = t - c.start;
        if rel < Time::ZERO || rel >= c.duration {
            return Err(AppError::Invalid("move the playhead onto the clip first".into()));
        }
        let mut kind = c.kind.clone();
        let start = read_knobs(
            color_of(&mut kind).ok_or_else(|| AppError::Invalid("this clip has no colour settings".into()))?,
            rel,
        );
        let mut try_with = |k: &Knobs, width: u32| -> Result<(u32, u32, Vec<u8>)> {
            if let Some(a) = p.timeline.clip_mut(clip).and_then(|c| color_of(&mut c.kind)) {
                write_knobs(a, k);
            }
            self.small_picture(&p, t, width)
        };
        let neutral = matches!(goal, GradeGoal::Neutral { .. });
        let k = match goal {
            GradeGoal::Neutral { x, y } => {
                let at = Vec2::new(x, y);
                fit(start, 2, |k| {
                    let [r, g, b] = spot(&try_with(k, 640)?, at).ok_or_else(nothing)?;
                    Ok([r - g, b - g, r - b, 0.0, 0.0])
                })?
            }
            GradeGoal::Frame { time } => {
                let (.., px) = self.small_picture(&*self.project_arc()?, time, 160)?;
                let want = measure(&px).ok_or_else(|| AppError::Invalid("the reference frame is empty".into()))?;
                fit(start, N, |k| {
                    let have = measure(&try_with(k, 160)?.2).ok_or_else(nothing)?;
                    let mut e = [0.0; N];
                    for (i, e) in e.iter_mut().enumerate() {
                        // Colour strength matters less than the rest.
                        *e = (have[i] - want[i]) * if i == 4 { 0.5 } else { 1.0 };
                    }
                    Ok(e)
                })?
            }
        };
        let [temperature, tint, exposure, contrast, saturation] = k.map(|v| (v * 100.0).round());
        let full = |v: f32| (!neutral).then_some(v);
        Ok(FittedGrade {
            temperature,
            tint,
            exposure: full(exposure),
            contrast: full(contrast),
            saturation: full(saturation),
        })
    }
}

/// Mean of the 5×5 pixels around `at` (0 to 1); `None` where nothing is drawn.
fn spot((w, h, px): &(u32, u32, Vec<u8>), at: Vec2) -> Option<[f32; 3]> {
    let (w, h) = (i64::from(*w), i64::from(*h));
    let (x, y) = ((f64::from(at.x) * w as f64) as i64, (f64::from(at.y) * h as f64) as i64);
    let mut sum = [0.0f32; 3];
    let mut n = 0.0;
    for (dx, dy) in (-2..=2).flat_map(|dy| (-2..=2).map(move |dx| (dx, dy))) {
        let (px_x, px_y) = (x + dx, y + dy);
        if px_x < 0 || px_y < 0 || px_x >= w || px_y >= h {
            continue;
        }
        let i = ((px_y * w + px_x) * 4) as usize;
        if let Some([r, g, b, a]) = px.get(i..i + 4)
            && *a > 250
        {
            for (s, v) in sum.iter_mut().zip([r, g, b]) {
                *s += f32::from(*v) / 255.0;
            }
            n += 1.0;
        }
    }
    (n > 0.0).then(|| sum.map(|v| v / n))
}

#[cfg(test)]
#[allow(clippy::expect_used)]
mod tests {
    use super::*;

    #[test]
    fn the_fit_finds_a_known_answer() {
        let want: Knobs = [0.3, -0.2, 0.5, -0.4, 0.1];
        // Settings that influence each other and bend a little.
        let f = |k: &Knobs| {
            let mut e = [0.0; N];
            for i in 0..N {
                e[i] = 0.4 * k[i] + 0.1 * k[(i + 1) % N] + 0.1 * k[i] * k[i];
            }
            e
        };
        let goal = f(&want);
        let k = fit([0.0; N], N, |k| Ok(std::array::from_fn(|i| f(k)[i] - goal[i]))).expect("fit");
        for i in 0..N {
            assert!((k[i] - want[i]).abs() < 0.03, "{k:?}");
        }
    }
}
