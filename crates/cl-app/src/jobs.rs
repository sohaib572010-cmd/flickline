//! Work on media files in the background: import, proxies, motion analysis.
//!
//! Imports look at four files at a time. Whatever decodes a whole video waits
//! in one queue, so opening a folder of videos never starts a crowd of
//! decoders. Every job can be cancelled, also while it waits.

use crate::app::{App, JobProgress, lock, write_atomic_file};
use crate::media::{asset_for, expand_import_paths};
use crate::{AppError, AppEvent, Result};
use cl_core::{FrameRate, MediaId, Rational};
use cl_media::MediaError;
use cl_model::{ApplyResult, Bin, Command, MediaAsset, MediaKind, MediaStatus, ProxyUse};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// Files looked at together during an import.
const PROBES: usize = 4;
/// Unreadable files named one by one; more are only counted.
const NAMED_ERRORS: usize = 3;
/// Focus changes check the files at most this often.
const CHECK_EVERY: Duration = Duration::from_secs(5);

type Heavy = Box<dyn FnOnce(&App) + Send>;

#[derive(Default)]
pub(crate) struct Jobs {
    flags: Mutex<HashMap<String, Arc<AtomicBool>>>,
    heavy: Mutex<Option<Sender<Heavy>>>,
    checked: Mutex<Option<Instant>>,
}

impl Jobs {
    /// Registers a job; `None` if it is already there.
    fn start(&self, id: &str) -> Option<Arc<AtomicBool>> {
        let mut g = self.flags.lock().ok()?;
        if g.contains_key(id) {
            return None;
        }
        let flag = Arc::new(AtomicBool::new(false));
        g.insert(id.to_owned(), flag.clone());
        Some(flag)
    }

    /// Like [`Self::start`]; an error if it runs already.
    pub fn begin(&self, id: &str) -> Result<Arc<AtomicBool>> {
        self.start(id).ok_or_else(|| AppError::Invalid("this is already running".into()))
    }

    pub fn end(&self, id: &str) {
        if let Ok(mut g) = self.flags.lock() {
            g.remove(id);
        }
    }

    pub fn cancel_all(&self) {
        if let Ok(g) = self.flags.lock() {
            g.values().for_each(|f| f.store(true, Ordering::Release));
        }
        if let Ok(mut h) = self.heavy.lock() {
            *h = None;
        }
    }
}

impl App {
    /// Queues work that decodes a whole file.
    pub(crate) fn run_heavy(self: &Arc<Self>, f: Heavy) {
        let Ok(mut g) = self.jobs.heavy.lock() else { return };
        let tx = g.get_or_insert_with(|| {
            let (tx, rx) = channel::<Heavy>();
            let me = Arc::downgrade(self);
            let spawned = std::thread::Builder::new().name("media-jobs".into()).spawn(move || {
                while let Ok(job) = rx.recv() {
                    let Some(app) = me.upgrade() else { return };
                    job(&app);
                }
            });
            if let Err(e) = spawned {
                tracing::error!(%e, "cannot start the media thread");
            }
            tx
        });
        let _ = tx.send(f);
    }

    /// Cancels a background job by its id.
    pub fn cancel_job(&self, job_id: &str) {
        if let Ok(g) = self.jobs.flags.lock()
            && let Some(flag) = g.get(job_id)
        {
            flag.store(true, Ordering::Release);
        }
    }

    /// `progress` below 0 means the job is over without a result.
    pub(crate) fn job(&self, job_id: &str, kind: &'static str, progress: f32, media_id: Option<MediaId>) {
        self.sink.emit(AppEvent::JobProgress(JobProgress { job_id: job_id.to_owned(), kind, progress, media_id }));
    }

    // ------------------------------------------------------------ import

    /// Looks at files (and folders, which become folders of the media bin) and
    /// adds them to the project. Unreadable files are reported and skipped;
    /// a cancelled import adds nothing. Its job id is `import`.
    pub fn import_media(self: &Arc<Self>, paths: &[PathBuf]) -> Result<Vec<MediaAsset>> {
        let mut resolved = Vec::with_capacity(paths.len());
        for raw in paths {
            match self.resolve_asset_import(raw) {
                Ok(p) => resolved.push(p.unwrap_or_else(|| raw.clone())),
                Err(e) => self.sink.emit(AppEvent::ErrorToast(format!("Cannot import {}: {e}", raw.display()))),
            }
        }
        let files = expand_import_paths(&resolved);
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let p = self.project_arc()?;
        let copy_to = if p.settings.copy_media { Some(self.store_dir(p.id)?.join("media")) } else { None };
        const JOB: &str = "import";
        // Two imports at once share the id; the first one owns the cancel button.
        let flag = self.jobs.start(JOB);
        let cancel = flag.clone().unwrap_or_default();
        let total = files.len();
        let (next, done) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let results: Vec<Mutex<Option<Result<MediaAsset>>>> = files.iter().map(|_| Mutex::new(None)).collect();
        std::thread::scope(|s| {
            for _ in 0..PROBES.min(total) {
                s.spawn(|| {
                    while !cancel.load(Ordering::Acquire) {
                        let i = next.fetch_add(1, Ordering::AcqRel);
                        let Some((path, _)) = files.get(i) else { return };
                        let r = match &copy_to {
                            Some(dir) => copy_into(path, dir).and_then(|p| asset_for(&p)),
                            None => asset_for(path),
                        };
                        if let Ok(mut slot) = results[i].lock() {
                            *slot = Some(r);
                        }
                        let n = done.fetch_add(1, Ordering::AcqRel) + 1;
                        if total > PROBES {
                            self.job(JOB, "import", n as f32 / total as f32 * 0.99, None);
                        }
                    }
                });
            }
        });
        if flag.is_some() {
            self.jobs.end(JOB);
        }
        if cancel.load(Ordering::Acquire) {
            self.job(JOB, "import", -1.0, None);
            return Ok(Vec::new());
        }
        let mut bins = p.bins.clone();
        let mut assets = Vec::new();
        let mut errors = Vec::new();
        for ((path, folder), slot) in files.iter().zip(results) {
            match slot.into_inner().ok().flatten() {
                Some(Ok(mut a)) => {
                    a.bin = folder.as_deref().map(|f| bin_for(&mut bins, f));
                    assets.push(a);
                }
                Some(Err(e)) => errors.push(format!("Cannot import {}: {e}", path.display())),
                None => {}
            }
        }
        let more = errors.len().saturating_sub(NAMED_ERRORS);
        for e in errors.into_iter().take(NAMED_ERRORS) {
            self.sink.emit(AppEvent::ErrorToast(e));
        }
        if more > 0 {
            self.sink.emit(AppEvent::ErrorToast(format!("{more} more files could not be imported")));
        }
        if total > PROBES {
            self.job(JOB, "import", 1.0, None);
        }
        if assets.is_empty() {
            return Ok(assets);
        }
        if bins.len() != p.bins.len() {
            let r = self.apply_command(&Command::SetBins { bins })?;
            self.sink.emit(AppEvent::ProjectPatch(r));
        }
        let r = self.apply_command(&Command::ImportMedia { assets: assets.clone() })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        self.ensure_proxies()?;
        Ok(assets)
    }

    /// Imports numbered pictures as one video; `first` is any of them.
    pub fn import_sequence(self: &Arc<Self>, first: &Path, fps: Rational) -> Result<MediaAsset> {
        let seq = cl_media::sequence::Sequence::of(first).ok_or_else(|| {
            AppError::Invalid("no numbered pictures here; the names must count up, like shot_001.png".into())
        })?;
        if fps.num <= 0 || fps.den <= 0 || fps.as_f64() > 240.0 {
            return Err(AppError::Invalid("choose a frame rate between 1 and 240".into()));
        }
        let p = self.project_arc()?;
        let name = seq.prefix.trim_end_matches(['_', '-', ' ', '.']);
        let name = if name.is_empty() { "Sequence" } else { name };
        let dst = self.store_dir(p.id)?.join("sequences").join(format!(
            "{}-{}.mov",
            cl_core::sanitize_file_name(name, "sequence"),
            cl_project_io::store::now_ms()
        ));
        let job = "sequence";
        let cancel =
            self.jobs.start(job).ok_or_else(|| AppError::Invalid("another sequence is being imported".into()))?;
        self.job(job, "sequence", 0.0, None);
        let r = seq.to_video(fps, &dst, &cancel);
        self.jobs.end(job);
        self.job(job, "sequence", if r.is_ok() { 1.0 } else { -1.0 }, None);
        r?;
        let mut a = asset_for(&dst)?;
        a.name = format!("{name} ({} pictures)", seq.count);
        let r = self.apply_command(&Command::ImportMedia { assets: vec![a.clone()] })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(a)
    }

    // ------------------------------------------------------------ files that come and go

    /// Marks files that disappeared and those that are back. Returns how many
    /// are missing. Unless `now`, it looks at most every five seconds.
    pub fn check_media(&self, now: bool) -> Result<u32> {
        let p = self.project_arc()?;
        let missing = |a: &MediaAsset| a.status == MediaStatus::Missing;
        {
            let mut last = lock(&self.jobs.checked)?;
            if !now && last.is_some_and(|t| t.elapsed() < CHECK_EVERY) {
                return Ok(p.media.values().filter(|a| missing(a)).count() as u32);
            }
            *last = Some(Instant::now());
        }
        let mut n = 0;
        for a in p.media.values() {
            let gone = !Path::new(&a.path).exists();
            n += u32::from(gone);
            if gone == missing(a) {
                continue;
            }
            // The state now, not the one from before the disk was asked.
            let Ok(mut b) = self.media(a.id) else { continue };
            b.status = if gone { MediaStatus::Missing } else { MediaStatus::Ok };
            self.update_media(b)?;
        }
        Ok(n)
    }

    pub(crate) fn update_media(&self, asset: MediaAsset) -> Result<ApplyResult> {
        let r = self.apply_command(&Command::UpdateMedia { asset: asset.clone() })?;
        self.sink.emit(AppEvent::MediaUpdated(asset));
        self.sink.emit(AppEvent::ProjectPatch(r.clone()));
        Ok(r)
    }

    // ------------------------------------------------------------ proxies

    /// Forgets proxies whose file is gone and makes those the project asks for.
    pub fn ensure_proxies(self: &Arc<Self>) -> Result<()> {
        self.touch_cache();
        let p = self.project_arc()?;
        let threshold = self.settings()?.performance.proxy_threshold_height;
        for a in p.media.values().filter(|a| a.kind == MediaKind::Video) {
            let gone = |f: &Option<String>| f.as_ref().is_some_and(|f| !Path::new(f).exists());
            let lost = |s: &cl_model::SmoothPart| !Path::new(&s.path).exists();
            if gone(&a.proxy.path) || gone(&a.proxy.motion) || a.proxy.smooth.iter().any(lost) {
                let mut b = self.media(a.id)?;
                b.proxy.path = b.proxy.path.filter(|_| !gone(&a.proxy.path));
                b.proxy.motion = b.proxy.motion.filter(|_| !gone(&a.proxy.motion));
                b.proxy.smooth.retain(|s| !lost(s));
                self.update_media(b)?;
                if gone(&a.proxy.motion) {
                    self.analyze_motion(a.id);
                }
            }
            let want = match p.settings.proxies {
                ProxyUse::Always => true,
                ProxyUse::Auto => threshold > 0 && a.info.display_size().1 >= threshold,
                ProxyUse::Never => false,
            };
            let there = a.proxy.path.as_ref().is_some_and(|f| Path::new(f).exists());
            if want && !there && Path::new(&a.path).exists() {
                self.generate_proxy(a.id);
            }
        }
        self.ensure_smooth()
    }

    /// Makes a proxy in the background. Its job id is `proxy-<media id>`.
    pub fn generate_proxy(self: &Arc<Self>, id: MediaId) {
        let job = format!("proxy-{id}");
        let Some(cancel) = self.jobs.start(&job) else { return };
        self.job(&job, "proxy", 0.0, Some(id));
        self.run_heavy(Box::new(move |app| {
            let r = app.run_proxy(id, &job, &cancel);
            app.finish_job(&job, "proxy", "Proxy failed", Some(id), r);
        }));
    }

    /// Analyzes a video's camera motion (stabilization) and records the result
    /// on the asset. Its job id is `stab-<media id>`.
    pub fn analyze_motion(self: &Arc<Self>, id: MediaId) {
        let job = format!("stab-{id}");
        let Some(cancel) = self.jobs.start(&job) else { return };
        self.job(&job, "stabilize", 0.0, Some(id));
        self.run_heavy(Box::new(move |app| {
            let r = app.run_motion(id, &job, &cancel);
            app.finish_job(&job, "stabilize", "Stabilization analysis failed", Some(id), r);
        }));
    }

    pub(crate) fn finish_job(&self, job: &str, kind: &'static str, failed: &str, id: Option<MediaId>, r: Result<()>) {
        self.jobs.end(job);
        match r {
            Ok(()) => return self.job(job, kind, 1.0, id),
            // The project was closed or the job was cancelled: nothing to say.
            Err(AppError::Media(MediaError::Cancelled) | AppError::NoProject | AppError::MediaNotFound(_)) => {}
            Err(e) => self.sink.emit(AppEvent::ErrorToast(format!("{failed}: {e}"))),
        }
        self.job(job, kind, -1.0, id);
    }

    fn run_proxy(&self, id: MediaId, job: &str, cancel: &AtomicBool) -> Result<()> {
        let a = self.media(id)?;
        let dir = self.derived_root().join("proxies");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let key = if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() };
        let dst = dir.join(format!("{key}.cljpg"));
        if cancel.load(Ordering::Acquire) {
            return Err(MediaError::Cancelled.into());
        }
        if !dst.exists() {
            let mut last = Instant::now();
            cl_media::proxy::generate(
                Path::new(&a.path),
                &dst,
                a.info.fps.unwrap_or(FrameRate::FPS_30),
                a.info.duration,
                cancel,
                &mut |f| {
                    if last.elapsed() >= Duration::from_millis(250) {
                        last = Instant::now();
                        self.job(job, "proxy", f.min(0.99), Some(id));
                    }
                },
            )?;
        }
        let mut b = self.media(id)?;
        b.proxy.path = Some(dst.display().to_string());
        b.proxy.progress = None;
        self.update_media(b)?;
        Ok(())
    }

    fn run_motion(&self, id: MediaId, job: &str, cancel: &AtomicBool) -> Result<()> {
        let a = self.media(id)?;
        if a.kind != MediaKind::Video {
            return Err(AppError::Invalid("only video can be stabilized".into()));
        }
        let dir = self.derived_root().join("motion");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let key = if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() };
        let dst = dir.join(format!("{key}.clmt"));
        if cancel.load(Ordering::Acquire) {
            return Err(MediaError::Cancelled.into());
        }
        if cl_media::stab::MotionTrack::load(&dst).is_none() {
            let mut last = Instant::now();
            let r = cl_media::stab::analyze(
                Path::new(&a.path),
                a.info.fps.unwrap_or(FrameRate::FPS_30),
                a.info.duration,
                a.info.display_size(),
                cancel,
                &mut |f| {
                    if last.elapsed() >= Duration::from_millis(200) {
                        last = Instant::now();
                        self.job(job, "stabilize", f.min(0.99), Some(id));
                    }
                },
            );
            if cancel.load(Ordering::Acquire) {
                return Err(MediaError::Cancelled.into());
            }
            write_atomic_file(&dst, &r?.to_bytes())?;
        }
        let mut b = self.media(id)?;
        b.proxy.motion = Some(dst.display().to_string());
        self.update_media(b)?;
        Ok(())
    }
}

/// The bin of this folder (nested folders are written `a/b`), made if needed.
fn bin_for(bins: &mut Vec<Bin>, folder: &str) -> String {
    let mut parent: Option<String> = None;
    for name in folder.split('/') {
        let found = bins.iter().find(|b| b.name == name && b.parent == parent).map(|b| b.id.clone());
        parent = Some(found.unwrap_or_else(|| {
            let id = MediaId::new().to_string();
            bins.push(Bin { id: id.clone(), name: name.to_owned(), parent: parent.clone() });
            id
        }));
    }
    parent.unwrap_or_default()
}

/// Copies a file into `dir` under a free name; files already there stay.
pub(crate) fn copy_into(src: &Path, dir: &Path) -> Result<PathBuf> {
    if src.starts_with(dir) {
        return Ok(src.to_path_buf());
    }
    let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", src.display()));
    std::fs::create_dir_all(dir).map_err(io)?;
    let size = std::fs::metadata(src).map_err(io)?.len();
    let stem = src.file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
    let ext = src.extension().map_or_default(|e| format!(".{}", e.to_string_lossy()));
    let hash = cl_project_io::hash::content_hash(src).ok();
    for n in 1..u32::MAX {
        let name = if n == 1 { format!("{stem}{ext}") } else { format!("{stem}_{n}{ext}") };
        let dst = dir.join(name);
        match std::fs::File::create_new(&dst) {
            Ok(_) => {
                let done = std::fs::copy(src, &dst).and_then(|_| {
                    // Same time as the original, so that the content hash stays the same.
                    let t = std::fs::metadata(src)?.modified()?;
                    std::fs::File::options().write(true).open(&dst)?.set_modified(t)
                });
                if let Err(e) = done {
                    let _ = std::fs::remove_file(&dst);
                    return Err(io(e));
                }
                return Ok(dst);
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
                let same = std::fs::metadata(&dst).is_ok_and(|m| m.len() == size)
                    && hash.is_some()
                    && cl_project_io::hash::content_hash(&dst).ok() == hash;
                if same {
                    return Ok(dst);
                }
            }
            Err(e) => return Err(io(e)),
        }
    }
    Err(AppError::Internal("no free file name".into()))
}
