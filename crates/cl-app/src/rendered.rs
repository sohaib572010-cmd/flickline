//! Work that computes pictures ahead of time: heavy parts of the timeline
//! ("Render selection") and smooth slow motion.
//!
//! Drawn parts live in `<cache>/renders/<project>/`: one `.cljpg` for each
//! range and `index.json`. They are only ever shown while playing; exports
//! always draw everything themselves.

use crate::app::{App, lock};
use crate::{AppError, AppEvent, Result};
use cl_core::{ClipId, MediaId, Rational, Time, TimeRange};
use cl_engine::rendered::{RenderedPart, signature};
use cl_media::MediaError;
use cl_media::proxy::ProxyReader;
use cl_model::eval::evaluate;
use cl_model::{ClipKind, MediaAsset, MediaClip, Project, SmoothPart};
use cl_render::{Quality, RenderOptions};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const INDEX: &str = "index.json";
/// Largest width of a stored picture.
const MAX_WIDTH: u32 = 1280;
/// Computed pictures for each real one, at most.
const MAX_STEPS: i64 = 8;
/// Source material computed beyond both ends of a clip.
const MARGIN_MS: i64 = 200;

#[derive(Debug, Clone, Serialize, Deserialize)]
struct Stored {
    range: TimeRange,
    signature: u64,
    file: String,
}

/// A part of the timeline that was drawn ahead of time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RenderedRange {
    pub start: Time,
    pub duration: Time,
    /// Nothing changed there since.
    pub fresh: bool,
}

/// How much is computed for a clip: the source range and pictures per frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct SmoothPlan {
    pub range: TimeRange,
    pub steps: i64,
}

/// What smooth slow motion of `m` needs; `None` when it is not slowed down.
pub(crate) fn smooth_plan(m: &MediaClip, a: &MediaAsset, duration: Time, fps: Rational) -> Option<SmoothPlan> {
    let own = a.info.fps?;
    let slowest = (0..=32).map(|i| m.speed.rate_at(f64::from(i) / 32.0)).fold(f64::MAX, f64::min).max(0.01);
    let steps = (fps.as_f64() / (own.as_f64() * slowest) - 1e-6).ceil() as i64;
    if steps < 2 || m.freeze.is_some() {
        return None;
    }
    let margin = Time::from_millis(MARGIN_MS);
    let (from, to) = (m.source_in - margin, m.source_in + m.speed.source_offset(duration, duration) + margin);
    let start = from.max(Time::ZERO).floor_to_frame(own);
    let end = to.min(a.info.duration);
    Some(SmoothPlan { range: TimeRange::new(start, end - start), steps: steps.min(MAX_STEPS) })
}

fn covers(p: &SmoothPart, plan: &SmoothPlan, own: Rational) -> bool {
    let slack = Time::from_millis(MARGIN_MS);
    p.start <= plan.range.start + slack
        && p.start + p.duration >= plan.range.end() - slack
        && p.fps.as_f64() + 0.01 >= own.as_f64() * plan.steps as f64
}

impl App {
    fn renders_dir(&self, p: &Project) -> PathBuf {
        self.derived_root().join("renders").join(p.id.to_string())
    }

    /// Reads the list of drawn parts when a project opens.
    pub(crate) fn load_rendered(&self, p: &Project) {
        let Some(e) = self.engine.try_get() else { return };
        let dir = self.renders_dir(p);
        let list: Vec<Stored> =
            std::fs::read(dir.join(INDEX)).ok().and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default();
        let parts = list.into_iter().filter_map(|s| {
            let frames = Arc::new(ProxyReader::open(&dir.join(&s.file)).ok()?);
            Some(RenderedPart { range: s.range, signature: s.signature, frames })
        });
        e.services.rendered.set(parts.collect(), p);
        self.tell_rendered(p, true);
    }

    /// The drawn parts of the open project.
    pub fn rendered_ranges(&self) -> Result<Vec<RenderedRange>> {
        let p = self.whole_project()?;
        Ok(self.ranges_of(&p))
    }

    fn ranges_of(&self, p: &Project) -> Vec<RenderedRange> {
        // The places belong to the project's own timeline.
        if self.in_compound() {
            return Vec::new();
        }
        let Some(e) = self.engine.try_get() else { return Vec::new() };
        let mut out: Vec<_> = e
            .services
            .rendered
            .parts()
            .into_iter()
            .map(|r| RenderedRange {
                start: r.range.start,
                duration: r.range.duration,
                fresh: signature(p, r.range) == r.signature,
            })
            .collect();
        out.sort_by_key(|r| r.start);
        out
    }

    /// Tells the window which parts still hold, when that changed.
    pub(crate) fn tell_rendered(&self, p: &Project, always: bool) {
        let now = self.ranges_of(p);
        let Ok(mut last) = self.rendered_told.lock() else { return };
        if always || *last != now {
            last.clone_from(&now);
            self.sink.emit(AppEvent::RenderedRanges(now));
        }
    }

    /// Draws `range` ahead of time, in the background. Its job id is `render`.
    pub fn render_range(self: &Arc<Self>, range: TimeRange) -> Result<()> {
        const JOB: &str = "render";
        if self.in_compound() {
            return Err(AppError::Invalid("go back to the main timeline to draw a range".into()));
        }
        let p = self.whole_project()?;
        let fps = p.settings.fps;
        let start = range.start.max(Time::ZERO).floor_to_frame(fps);
        let end = range.end().min(p.duration());
        if end <= start {
            return Err(AppError::Invalid("there is nothing to draw in this range".into()));
        }
        let cancel = self.jobs.begin(JOB)?;
        self.job(JOB, "render", 0.0, None);
        self.run_heavy(Box::new(move |app| {
            let r = app.run_render(TimeRange::new(start, end - start), JOB, &cancel);
            app.finish_job(JOB, "render", "Drawing the range failed", None, r);
        }));
        Ok(())
    }

    fn run_render(&self, range: TimeRange, job: &str, cancel: &AtomicBool) -> Result<()> {
        let io = |e: std::io::Error| AppError::Internal(e.to_string());
        let p = self.whole_project()?;
        let e = self.engine.get().map_err(AppError::NoRenderer)?;
        let (fps, canvas) = (p.settings.fps, p.settings.canvas);
        let width = canvas.width.min(MAX_WIDTH).next_multiple_of(8);
        let height =
            ((u64::from(width) * u64::from(canvas.height) / u64::from(canvas.width.max(1))) as u32 / 2 * 2).max(16);
        let count = range.duration.to_frame_round(fps).max(1);
        let sig = signature(&p, range);
        let dir = self.renders_dir(&p);
        std::fs::create_dir_all(&dir).map_err(io)?;
        let file = format!("{sig:016x}.cljpg");
        let mut n = 0;
        let failed = std::sync::Mutex::new(None);
        let next = || {
            if n >= count {
                return None;
            }
            let f = evaluate(&p, range.start + Time::from_frames(n, fps));
            n += 1;
            // The preview goes first.
            e.services.yield_to_preview();
            let opts = RenderOptions { width, height, quality: Quality::Full };
            let r = lock(&e.services.renderer)
                .and_then(|mut r| Ok(r.render_i420(&f, e.services.media.as_ref(), opts)?.data));
            r.map_err(|e| failed.lock().map(|mut g| *g = Some(e))).ok()
        };
        let mut last = std::time::Instant::now();
        cl_media::proxy::store(next, (width, height), &dir.join(&file), fps, count, cancel, &mut |f| {
            if last.elapsed().as_millis() >= 200 {
                last = std::time::Instant::now();
                self.job(job, "render", f.min(0.99), None);
            }
        })?;
        if let Some(e) = failed.into_inner().ok().flatten() {
            let _ = std::fs::remove_file(dir.join(&file));
            return Err(e);
        }
        if self.whole_project()?.id != p.id {
            return Err(AppError::NoProject);
        }
        let mut parts = e.services.rendered.parts();
        parts.retain(|r| r.range.end() <= range.start || r.range.start >= range.end());
        parts.push(RenderedPart { range, signature: sig, frames: Arc::new(ProxyReader::open(&dir.join(&file))?) });
        self.keep_rendered(&p, parts)
    }

    /// Stores the list and removes files no part uses.
    fn keep_rendered(&self, p: &Project, parts: Vec<RenderedPart>) -> Result<()> {
        let e = self.engine.get().map_err(AppError::NoRenderer)?;
        let dir = self.renders_dir(p);
        let name = |r: &RenderedPart| r.frames.path.file_name().map_or_default(|f| f.to_string_lossy().into_owned());
        let list: Vec<_> =
            parts.iter().map(|r| Stored { range: r.range, signature: r.signature, file: name(r) }).collect();
        cl_project_io::atomic::write_json_atomic(&dir.join(INDEX), &list)?;
        let now = self.whole_project()?;
        e.services.rendered.set(parts, &now);
        for f in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let f = f.path();
            if f.extension().is_some_and(|x| x == "cljpg") && !list.iter().any(|s| f.ends_with(&s.file)) {
                let _ = std::fs::remove_file(f);
            }
        }
        self.tell_rendered(&now, true);
        Ok(())
    }

    /// Forgets every drawn part of the open project.
    pub fn clear_rendered(&self) -> Result<()> {
        let p = self.whole_project()?;
        if self.renders_dir(&p).exists() { self.keep_rendered(&p, Vec::new()) } else { Ok(()) }
    }

    // ------------------------------------------------------------ slow motion

    /// Computes the pictures between the frames of a slowed clip, in the
    /// background. Returns whether there is something to compute. The job id
    /// is `smooth-<clip id>`.
    pub fn make_smooth(self: &Arc<Self>, id: ClipId) -> Result<bool> {
        let p = self.project_arc()?;
        let clip = p.timeline.clip(id).ok_or_else(|| AppError::NotFound(format!("clip {id}")))?;
        let ClipKind::Media(m) = &clip.kind else { return Err(AppError::Invalid("only video can be smooth".into())) };
        let a = self.media(m.media)?;
        let Some(plan) = smooth_plan(m, &a, clip.duration, p.settings.fps) else { return Ok(false) };
        let own = a.info.fps.unwrap_or(cl_core::FrameRate::FPS_30);
        if a.proxy.smooth.iter().any(|s| covers(s, &plan, own) && Path::new(&s.path).exists()) {
            return Ok(false);
        }
        let job = format!("smooth-{id}");
        let Ok(cancel) = self.jobs.begin(&job) else { return Ok(true) };
        let media = a.id;
        self.job(&job, "smooth", 0.0, Some(media));
        self.run_heavy(Box::new(move |app| {
            let r = app.run_smooth(media, plan, &job, &cancel);
            app.finish_job(&job, "smooth", "Smooth slow motion failed", Some(media), r);
        }));
        Ok(true)
    }

    /// Starts what clips with smooth slow motion still miss.
    pub(crate) fn ensure_smooth(self: &Arc<Self>) -> Result<()> {
        let p = self.whole_project()?;
        for c in p.timeline.clips() {
            if matches!(&c.kind, ClipKind::Media(m) if m.smooth) {
                self.make_smooth(c.id)?;
            }
        }
        Ok(())
    }

    fn run_smooth(&self, id: MediaId, plan: SmoothPlan, job: &str, cancel: &AtomicBool) -> Result<()> {
        let a = self.media(id)?;
        let own = a.info.fps.unwrap_or(cl_core::FrameRate::FPS_30);
        let fps = Rational::new(own.num * plan.steps, own.den)
            .map_err(|_| AppError::Invalid("the video has no usable frame rate".into()))?;
        let key = if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() };
        let dir = self.derived_root().join("smooth").join(key);
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let dst = dir.join(format!(
            "{}-{}-{}.cljpg",
            plan.range.start.0 / 705_600,
            plan.range.duration.0 / 705_600,
            plan.steps
        ));
        if cancel.load(Ordering::Acquire) {
            return Err(MediaError::Cancelled.into());
        }
        if !dst.exists() {
            let mut last = std::time::Instant::now();
            cl_media::proxy::interpolate(Path::new(&a.path), &dst, plan.range, fps, cancel, &mut |f| {
                if last.elapsed().as_millis() >= 250 {
                    last = std::time::Instant::now();
                    self.job(job, "smooth", f.min(0.99), Some(id));
                }
            })?;
        }
        let mut b = self.media(id)?;
        let (start, end) = (plan.range.start, plan.range.end());
        // The new part replaces those it contains.
        b.proxy
            .smooth
            .retain(|s| s.start < start || s.start + s.duration > end || s.fps.as_f64() > fps.as_f64() + 0.01);
        let part = SmoothPart { path: dst.display().to_string(), start, duration: plan.range.duration, fps };
        b.proxy.smooth.insert(0, part);
        self.update_media(b)?;
        Ok(())
    }
}
