//! The export queue: exports run one after another on a thread and a renderer
//! of their own, from a copy of the project, so editing goes on meanwhile.
//!
//! The list lives in `<data>/exports.json`, the project copies of unfinished
//! jobs in `<data>/exports/<id>.json`. What the app was still working on when
//! it closed comes back paused.

use crate::engine::{EngineCell, load_custom_luts};
use crate::{AppError, AppEvent, EventSink, Result};
use cl_engine::Services;
use cl_export::{ExportContext, ExportError, ExportResult, ExportSettings, Progress};
use cl_model::Project;
use cl_project_io::settings::AppSettings;
use cl_project_io::store::now_ms;
use cl_render::AdapterPref;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

/// Finished jobs stay listed up to this many.
const KEEP_DONE: usize = 30;
/// Below this much free memory (MiB) an export shares the preview's renderer.
const LOW_MEMORY_MB: u64 = 1536;
const CPU_CACHE: usize = 256 << 20;
const GPU_CACHE: usize = 384 << 20;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportJobState {
    Queued,
    Running,
    Paused,
    Done,
    Failed,
    Cancelled,
}

impl ExportJobState {
    fn open(self) -> bool {
        matches!(self, Self::Queued | Self::Running | Self::Paused)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportJob {
    pub id: String,
    pub project_name: String,
    pub settings: ExportSettings,
    /// The file it writes.
    pub path: String,
    pub state: ExportJobState,
    pub progress: Progress,
    pub error: Option<String>,
    pub result: Option<ExportResult>,
    /// The preview rests while this one runs, because little memory was free.
    pub shares_preview: bool,
    /// Milliseconds since 1970.
    pub added: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ExportAction {
    Pause,
    Resume,
    Cancel,
    /// Starts a failed or cancelled job again.
    Retry,
    /// Takes a job out of the list. The exported file stays.
    Remove,
    Up,
    Down,
}

/// Flags of the job that runs now.
struct Live {
    id: String,
    cancel: Arc<AtomicBool>,
    pause: Arc<AtomicBool>,
}

struct State {
    jobs: Vec<ExportJob>,
    live: Option<Live>,
    worker: Option<std::thread::JoinHandle<()>>,
    /// The worker ended or is about to; it takes no more work.
    idle: bool,
    quitting: bool,
}

pub(crate) struct Exports {
    dir: PathBuf,
    list: PathBuf,
    luts: PathBuf,
    sink: Arc<dyn EventSink>,
    engine: Arc<EngineCell>,
    state: Mutex<State>,
    changed: Condvar,
}

fn locked(m: &Mutex<State>) -> Result<MutexGuard<'_, State>> {
    m.lock().map_err(|_| AppError::Internal("export queue lock poisoned".into()))
}

/// Free memory in MiB, where the system tells.
fn free_memory_mb() -> Option<u64> {
    let text = std::fs::read_to_string("/proc/meminfo").ok()?;
    let line = text.lines().find_map(|l| l.strip_prefix("MemAvailable:"))?;
    line.trim().split(' ').next()?.parse::<u64>().ok().map(|kb| kb >> 10)
}

impl Exports {
    pub fn new(data_dir: &Path, sink: Arc<dyn EventSink>, engine: Arc<EngineCell>) -> Arc<Self> {
        let list = data_dir.join("exports.json");
        let mut jobs: Vec<ExportJob> = std::fs::read(&list)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).inspect_err(|e| tracing::warn!(%e, "export list unreadable")).ok())
            .unwrap_or_default();
        for j in jobs.iter_mut().filter(|j| j.state.open()) {
            j.state = ExportJobState::Paused;
            j.progress = Progress::default();
        }
        Arc::new(Self {
            dir: data_dir.join("exports"),
            list,
            luts: data_dir.join("luts"),
            sink,
            engine,
            state: Mutex::new(State { jobs, live: None, worker: None, idle: true, quitting: false }),
            changed: Condvar::new(),
        })
    }

    pub fn jobs(&self) -> Result<Vec<ExportJob>> {
        Ok(locked(&self.state)?.jobs.clone())
    }

    /// True while a job is waiting or running.
    pub fn busy(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|s| s.jobs.iter().any(|j| matches!(j.state, ExportJobState::Queued | ExportJobState::Running)))
    }

    fn snapshot(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.json"))
    }

    /// Saves the list and tells the UI.
    fn publish(&self, s: &mut State) {
        let mut done = 0;
        let mut dropped = Vec::new();
        // Oldest finished jobs leave first.
        for j in s.jobs.iter().rev().filter(|j| !j.state.open()) {
            done += 1;
            if done > KEEP_DONE {
                dropped.push(j.id.clone());
            }
        }
        s.jobs.retain(|j| !dropped.contains(&j.id));
        for id in dropped {
            let _ = std::fs::remove_file(self.snapshot(&id));
        }
        if let Err(e) = cl_project_io::atomic::write_json_atomic(&self.list, &s.jobs) {
            tracing::warn!(%e, "cannot save the export list");
        }
        self.sink.emit(AppEvent::ExportJobs(s.jobs.clone()));
        self.changed.notify_all();
    }

    /// Adds an export of this state of the project. `settings.folder` is a full path.
    pub fn add(self: &Arc<Self>, p: &Project, settings: ExportSettings, prefs: &AppSettings) -> Result<ExportJob> {
        cl_export::compat::check(&settings)?;
        let target = cl_export::output_file(&settings).ok_or(ExportError::Empty)?;
        if settings.range.map_or(p.duration(), |r| r.duration.min(p.duration() - r.start)) <= cl_core::Time::ZERO {
            return Err(ExportError::Empty.into());
        }
        if p.media.values().any(|m| Path::new(&m.path) == target) {
            return Err(ExportError::SourceFile(target.display().to_string()).into());
        }
        if target.exists() && !settings.overwrite {
            return Err(ExportError::Exists(target.display().to_string()).into());
        }
        let path = target.display().to_string();
        let mut s = locked(&self.state)?;
        if s.jobs.iter().any(|j| j.state.open() && j.path == path) {
            return Err(AppError::Invalid(format!("{path} is already in the export queue")));
        }
        let job = ExportJob {
            id: cl_core::MediaId::new().to_string(),
            project_name: p.name.clone(),
            settings,
            path,
            state: ExportJobState::Queued,
            progress: Progress::default(),
            error: None,
            result: None,
            shares_preview: false,
            added: now_ms(),
        };
        std::fs::create_dir_all(&self.dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let copy = serde_json::to_vec(p).map_err(|e| AppError::Internal(e.to_string()))?;
        std::fs::write(self.snapshot(&job.id), copy).map_err(|e| AppError::Internal(e.to_string()))?;
        s.jobs.push(job.clone());
        self.publish(&mut s);
        self.wake(&mut s, prefs);
        Ok(job)
    }

    pub fn act(self: &Arc<Self>, id: &str, action: ExportAction, prefs: &AppSettings) -> Result<()> {
        use ExportJobState as S;
        let mut s = locked(&self.state)?;
        let i = s.jobs.iter().position(|j| j.id == id).ok_or_else(|| AppError::NotFound(format!("export {id}")))?;
        let running = s.live.as_ref().filter(|l| l.id == id).map(|l| (l.cancel.clone(), l.pause.clone()));
        let state = s.jobs[i].state;
        match action {
            ExportAction::Pause if state.open() => {
                if let Some((_, pause)) = &running {
                    pause.store(true, Ordering::Release);
                }
                s.jobs[i].state = S::Paused;
            }
            ExportAction::Resume if state == S::Paused => {
                if let Some((_, pause)) = &running {
                    pause.store(false, Ordering::Release);
                    s.jobs[i].state = S::Running;
                } else {
                    s.jobs[i].state = S::Queued;
                }
            }
            ExportAction::Cancel if state.open() => {
                s.jobs[i].state = S::Cancelled;
                if let Some((cancel, _)) = &running {
                    cancel.store(true, Ordering::Release);
                }
            }
            ExportAction::Retry if matches!(state, S::Failed | S::Cancelled) && running.is_none() => {
                let j = &mut s.jobs[i];
                (j.state, j.error, j.progress) = (S::Queued, None, Progress::default());
            }
            ExportAction::Remove => {
                if let Some((cancel, _)) = &running {
                    cancel.store(true, Ordering::Release);
                }
                s.jobs.remove(i);
                let _ = std::fs::remove_file(self.snapshot(id));
            }
            ExportAction::Up if i > 0 => s.jobs.swap(i, i - 1),
            ExportAction::Down if i + 1 < s.jobs.len() => s.jobs.swap(i, i + 1),
            // Overtaken by what the job did meanwhile.
            _ => return Ok(()),
        }
        self.publish(&mut s);
        self.wake(&mut s, prefs);
        Ok(())
    }

    /// Starts the worker when there is something to do.
    fn wake(self: &Arc<Self>, s: &mut State, prefs: &AppSettings) {
        if s.quitting || !s.idle || !s.jobs.iter().any(|j| j.state == ExportJobState::Queued) {
            return;
        }
        s.idle = false;
        if let Some(done) = s.worker.take() {
            let _ = done.join();
        }
        let me = self.clone();
        let prefs = prefs.clone();
        match std::thread::Builder::new().name("exports".into()).spawn(move || me.work(&prefs)) {
            Ok(h) => s.worker = Some(h),
            Err(e) => {
                s.idle = true;
                tracing::error!(%e, "cannot start the export thread");
            }
        }
    }

    fn work(&self, prefs: &AppSettings) {
        // Kept for the next job of the queue, then freed.
        let mut own: Option<Services> = None;
        loop {
            let (id, settings, cancel, pause) = {
                let Ok(mut s) = self.state.lock() else { return };
                let next = s.jobs.iter().position(|j| j.state == ExportJobState::Queued).filter(|_| !s.quitting);
                let Some(i) = next else {
                    // The renderer goes first: idle means that no GPU work is left.
                    if let Some(services) = own.take() {
                        drop(s);
                        drop(services);
                        continue;
                    }
                    s.idle = true;
                    return;
                };
                let (cancel, pause) = (Arc::new(AtomicBool::new(false)), Arc::new(AtomicBool::new(false)));
                let id = s.jobs[i].id.clone();
                s.live = Some(Live { id: id.clone(), cancel: cancel.clone(), pause: pause.clone() });
                s.jobs[i].state = ExportJobState::Running;
                let settings = s.jobs[i].settings.clone();
                self.publish(&mut s);
                (id, settings, cancel, pause)
            };
            let r = self.run(&id, &settings, prefs, &mut own, &cancel, &pause);
            let Ok(mut s) = self.state.lock() else { return };
            s.live = None;
            let quitting = s.quitting;
            let mut finished = false;
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                match r {
                    Ok(r) => {
                        (j.state, j.path) = (ExportJobState::Done, r.path.clone());
                        j.progress.percent = 100.0;
                        j.result = Some(r);
                        finished = true;
                    }
                    // Goes on after the next start.
                    Err(AppError::Export(ExportError::Cancelled)) if quitting => j.state = ExportJobState::Paused,
                    Err(AppError::Export(ExportError::Cancelled)) => j.state = ExportJobState::Cancelled,
                    Err(e) => {
                        tracing::warn!(%e, "export failed");
                        (j.state, j.error) = (ExportJobState::Failed, Some(e.to_string()));
                    }
                }
            }
            if finished {
                let _ = std::fs::remove_file(self.snapshot(&id));
            }
            self.publish(&mut s);
        }
    }

    fn update(&self, id: &str, f: impl FnOnce(&mut ExportJob)) {
        if let Ok(mut s) = self.state.lock() {
            if let Some(j) = s.jobs.iter_mut().find(|j| j.id == id) {
                f(j);
            }
            // Progress is not worth a write to disk.
            self.sink.emit(AppEvent::ExportJobs(s.jobs.clone()));
        }
    }

    fn run(
        &self,
        id: &str,
        settings: &ExportSettings,
        prefs: &AppSettings,
        own: &mut Option<Services>,
        cancel: &AtomicBool,
        pause: &AtomicBool,
    ) -> Result<ExportResult> {
        let copy = self.snapshot(id);
        if !copy.exists() {
            return Err(AppError::Invalid("the project copy of this export is gone; add it again".into()));
        }
        let p = cl_project_io::store::load_file(&copy)?;
        let missing = missing_media(&p);
        if !missing.is_empty() {
            return Err(AppError::Invalid(format!("these files are missing: {}", missing.join(", "))));
        }
        if own.is_none() && free_memory_mb().is_none_or(|mb| mb >= LOW_MEMORY_MB) {
            let made = Services::new(&AdapterPref::parse(&prefs.performance.gpu_adapter), CPU_CACHE, GPU_CACHE);
            match made {
                Ok(s) => {
                    s.media.set_hwaccel(prefs.performance.hw_decode);
                    load_custom_luts(&s.media, &self.luts);
                    *own = Some(s);
                }
                Err(e) => tracing::warn!(%e, "no second renderer; the export shares the preview's"),
            }
        }
        let mut progress = |pr: &Progress| {
            let pr = pr.clone();
            self.update(id, |j| j.progress = pr);
        };
        if let Some(s) = own {
            s.sync_project(&p);
            let mut renderer = s.renderer.lock().map_err(|_| AppError::Internal("renderer poisoned".into()))?;
            let originals = s.media.originals();
            let mut ctx =
                ExportContext { renderer: &mut renderer, frames: &originals, pcm: s.pcm.as_ref(), pause: Some(pause) };
            return Ok(cl_export::export(&p, settings, &mut ctx, &mut progress, cancel)?);
        }
        let e = self.engine.get().map_err(AppError::NoRenderer)?;
        self.update(id, |j| j.shares_preview = true);
        let r = {
            let media = cl_media::MediaPool::new(CPU_CACHE);
            media.set_hwaccel(prefs.performance.hw_decode);
            cl_engine::services::register_builtin_luts(&media);
            load_custom_luts(&media, &self.luts);
            media.sync_assets(p.media.values());
            let pcm = cl_media::PcmPool::default();
            pcm.sync_assets(p.media.values());
            let mut renderer =
                e.services.renderer.lock().map_err(|_| AppError::Internal("renderer poisoned".into()))?;
            let originals = media.originals();
            let mut ctx = ExportContext { renderer: &mut renderer, frames: &originals, pcm: &pcm, pause: Some(pause) };
            cl_export::export(&p, settings, &mut ctx, &mut progress, cancel)
        };
        self.update(id, |j| j.shares_preview = false);
        Ok(r?)
    }

    /// Waits until the job is finished in one way or another.
    pub fn wait(&self, id: &str) -> Result<ExportJob> {
        let mut s = locked(&self.state)?;
        loop {
            let live = s.live.as_ref().is_some_and(|l| l.id == id);
            match s.jobs.iter().find(|j| j.id == id) {
                Some(j) if j.state.open() || live => {}
                Some(j) => return Ok(j.clone()),
                None => return Err(AppError::NotFound(format!("export {id}"))),
            }
            s = self
                .changed
                .wait_timeout(s, Duration::from_millis(500))
                .map_err(|_| AppError::Internal("export queue lock poisoned".into()))?
                .0;
        }
    }

    /// Stops the running job and waits for its encoder and GPU work to end.
    /// It is listed as paused after the next start.
    pub fn shutdown(&self) {
        let worker = {
            let Ok(mut s) = self.state.lock() else { return };
            s.quitting = true;
            if let Some(l) = &s.live {
                l.cancel.store(true, Ordering::Release);
            }
            s.worker.take()
        };
        if let Some(w) = worker {
            let _ = w.join();
        }
    }
}

/// Names of media files that clips use and that are not there.
pub(crate) fn missing_media(p: &Project) -> Vec<String> {
    let used = p.used_media();
    p.media.values().filter(|a| used.contains(&a.id) && !Path::new(&a.path).exists()).map(|a| a.name.clone()).collect()
}
