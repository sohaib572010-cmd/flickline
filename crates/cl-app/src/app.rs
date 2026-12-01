//! The application core. See the crate docs.

use crate::engine::EngineCell;
use crate::media::{
    Derived, MediaResource, SHEET_THUMBS, asset_for, expand_import_paths, filmstrip_level, thumb_width,
};
use crate::{AppError, AppEvent, EventSink, Result};
use cl_audio::record::VoiceRecorder;
use cl_core::{ClipId, FrameRate, MediaId, ProjectId, Time, TimeRange, TrackId};
use cl_engine::{FramePacket, MeterLevels, PlaybackStats};
use cl_export::pipeline::{ExportResult, Progress};
use cl_export::{ExportContext, ExportSettings};
use cl_model::eval::FrameEval;
use cl_model::{
    ApplyResult, Clip, ClipKind, Command, Editor, MediaAsset, MediaKind, MediaStatus, Project, TrackTarget,
};
use cl_project_io::autosave::AutosaveScheduler;
use cl_project_io::captions::{CaptionFormat, Cue};
use cl_project_io::settings::{AppSettings, Keymap};
use cl_project_io::{ProjectMeta, ProjectStore, paths};
use cl_render::Quality;
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Ticker period: loop/end detection, autosave, meters and clock sync.
const TICK: Duration = Duration::from_millis(15);
/// `clock_sync` period during playback (PLAN §12: every 250 ms).
const SYNC_EVERY: Duration = Duration::from_millis(250);
/// `audio_meters` period during playback/recording (PLAN §11: ~30 Hz).
const METERS_EVERY: Duration = Duration::from_millis(33);

/// Where the app keeps its files.
#[derive(Debug, Clone)]
pub struct AppPaths {
    /// `settings.json`, `keymap.json`.
    pub config_dir: PathBuf,
    /// Derived caches (thumbs, waveforms, proxies).
    pub cache_dir: PathBuf,
    /// User-imported assets (`luts/`, `stickers/`).
    pub data_dir: PathBuf,
    /// Project drafts (overridden by `general.projectsRoot`).
    pub projects_root: PathBuf,
    /// Default folder for exports and still frames.
    pub exports_dir: PathBuf,
}

impl AppPaths {
    /// XDG locations (PLAN §6.9).
    pub fn from_env() -> Self {
        let projects_root = paths::default_projects_root();
        let exports_dir = projects_root.parent().map_or_else(|| projects_root.join("Exports"), |p| p.join("Exports"));
        Self {
            config_dir: paths::config_dir(),
            cache_dir: paths::cache_dir(),
            data_dir: paths::data_dir(),
            projects_root,
            exports_dir,
        }
    }

    /// Everything under one directory (tests, portable runs).
    pub fn under(root: &Path) -> Self {
        Self {
            config_dir: root.join("config"),
            cache_dir: root.join("cache"),
            data_dir: root.join("data"),
            projects_root: root.join("projects"),
            exports_dir: root.join("exports"),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BeatResult {
    pub onsets: Vec<i64>,
    pub bpm: Option<f32>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RelinkCandidate {
    pub id: MediaId,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CustomAsset {
    pub id: String,
    pub name: String,
    pub category: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ClockSync {
    /// Playhead in flicks.
    pub time: i64,
    pub rate: f32,
    pub playing: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AutosaveState {
    /// `saved` | `saving` | `failed`.
    pub state: &'static str,
    /// Unix milliseconds.
    pub at: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobProgress {
    pub job_id: String,
    /// `proxy` | `import`.
    pub kind: &'static str,
    pub progress: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub media_id: Option<MediaId>,
}

/// Filmstrip description returned to the UI (`Filmstrip` in `ipc/backend.ts`).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Filmstrip {
    /// Seconds per thumbnail.
    pub level: f64,
    pub thumb_width: u32,
    pub thumb_height: u32,
    pub per_sheet: u32,
    /// Resource paths under `cl-media://localhost/`.
    pub sheets: Vec<String>,
}

struct Session {
    editor: Editor,
    autosave: AutosaveScheduler,
    /// Snapshot shared with the engine (playback, audio, export).
    snapshot: Arc<Project>,
}

#[derive(Debug, Clone, Copy)]
struct Transport {
    playhead: Time,
    playing: bool,
    rate: f32,
    loop_range: Option<TimeRange>,
    last_sync: Option<Instant>,
    /// Playing, but the UI has not yet been told: the first `clock_sync` of a
    /// play/seek is sent only once its audio is audible, so the UI clock never
    /// runs during the audio start-up (drain + first decode + device latency)
    /// and therefore never gets ahead of the sound.
    awaiting_audio: bool,
}

impl Default for Transport {
    fn default() -> Self {
        Self {
            playhead: Time::ZERO,
            playing: false,
            rate: 1.0,
            loop_range: None,
            last_sync: None,
            awaiting_audio: false,
        }
    }
}

#[derive(Debug)]
struct ExportState {
    active: bool,
    generation: u64,
    cancel: Arc<AtomicBool>,
}

impl Default for ExportState {
    fn default() -> Self {
        Self { active: false, generation: 0, cancel: Arc::new(AtomicBool::new(false)) }
    }
}

/// The application core. Create with [`App::new`]; share the `Arc`.
pub struct App {
    paths: AppPaths,
    store: Mutex<ProjectStore>,
    sink: Arc<dyn EventSink>,
    settings: Mutex<AppSettings>,
    keymap: Mutex<Keymap>,
    session: Mutex<Option<Session>>,
    /// Active source-preview project (when previewing a media-bin item).
    source_preview: Mutex<Option<Arc<Project>>>,
    /// Timeline playhead saved when entering source preview, restored on exit.
    saved_timeline_playhead: Mutex<Option<Time>>,
    engine: Arc<EngineCell>,
    derived: Arc<Derived>,
    transport: Mutex<Transport>,
    recorder: Mutex<Option<VoiceRecorder>>,
    jobs: Mutex<HashMap<String, Arc<AtomicBool>>>,
    export_state: Mutex<ExportState>,
    export_done: Condvar,
    stop: Arc<AtomicBool>,
    ticker: Mutex<Option<std::thread::JoinHandle<()>>>,
    /// Angle viewer: preview shows every multicam angle in a grid.
    multicam_view: AtomicBool,
    /// Serializes background thumbnail renders so they never pile up ahead of live preview.
    fx_thumb_lock: Mutex<()>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("paths", &self.paths).finish_non_exhaustive()
    }
}

fn lock<T>(m: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    m.lock().map_err(|_| AppError::Internal("state lock poisoned".into()))
}

fn now_ms() -> u64 {
    cl_project_io::store::now_ms()
}

impl App {
    /// Loads settings, starts engine initialisation in the background and the
    /// ticker thread. `gpu` = false skips the engine (headless tests, CLI).
    pub fn new(paths: AppPaths, sink: Arc<dyn EventSink>, gpu: bool) -> Arc<Self> {
        let settings = cl_project_io::settings::load_settings(&paths.config_dir).unwrap_or_else(|e| {
            tracing::warn!(%e, "settings unreadable, using defaults");
            AppSettings::default()
        });
        let keymap = cl_project_io::settings::load_keymap(&paths.config_dir).unwrap_or_default();
        let root = settings.general.projects_root.as_ref().map_or_else(|| paths.projects_root.clone(), PathBuf::from);
        let cache_root = settings.performance.cache_dir.as_ref().map_or_else(|| paths.cache_dir.clone(), PathBuf::from);
        let engine = Arc::new(EngineCell::default());
        let init_settings = settings.clone();
        // User-imported fonts live in <data>/fonts and load with the system fonts.
        cl_render::text::add_user_font_dir(&paths.data_dir.join("fonts"));
        let app = Arc::new(Self {
            store: Mutex::new(ProjectStore::new(root)),
            sink,
            settings: Mutex::new(settings),
            keymap: Mutex::new(keymap),
            session: Mutex::new(None),
            source_preview: Mutex::new(None),
            saved_timeline_playhead: Mutex::new(None),
            engine: engine.clone(),
            derived: Arc::new(Derived::new(cache_root)),
            transport: Mutex::new(Transport::default()),
            recorder: Mutex::new(None),
            jobs: Mutex::new(HashMap::new()),
            export_state: Mutex::new(ExportState::default()),
            export_done: Condvar::new(),
            stop: Arc::new(AtomicBool::new(false)),
            ticker: Mutex::new(None),
            fx_thumb_lock: Mutex::new(()),
            multicam_view: AtomicBool::new(false),
            paths: paths.clone(),
        });
        if gpu {
            let weak_app = Arc::downgrade(&app);
            let data_dir = paths.data_dir.clone();
            let spawned = std::thread::Builder::new().name("engine-init".into()).spawn(move || {
                engine.init(&init_settings, &data_dir, |e| {
                    // If a project was already opened while the GPU was initializing,
                    // push it immediately so the preview renders without waiting for an edit.
                    if let Some(a) = weak_app.upgrade() {
                        let preview = a.source_preview.lock().ok().and_then(|g| g.clone());
                        let snap = preview
                            .or_else(|| a.session.lock().ok().and_then(|g| g.as_ref().map(|s| s.snapshot.clone())));
                        if let Some(p) = snap {
                            e.set_project(&p);
                            let pos = a.playhead();
                            e.playback.seek(pos, false);
                        }
                    }
                });
            });
            if let Err(err) = spawned {
                tracing::error!(%err, "could not start the engine thread");
            }
        }
        let weak = Arc::downgrade(&app);
        let stop = app.stop.clone();
        let handle = std::thread::Builder::new()
            .name("app-ticker".into())
            .spawn(move || ticker(&weak, &stop))
            .map_err(|e| tracing::error!(%e, "could not start the ticker"))
            .ok();
        if let Ok(mut t) = app.ticker.lock() {
            *t = handle;
        }
        app
    }

    pub fn paths(&self) -> &AppPaths {
        &self.paths
    }

    // ------------------------------------------------------------ projects

    pub fn list_projects(&self) -> Result<Vec<ProjectMeta>> {
        Ok(lock(&self.store)?.list()?)
    }

    pub fn create_project(&self, name: &str) -> Result<Project> {
        Ok(lock(&self.store)?.create(name, None)?)
    }

    /// Opens a project (closing the current one first). Crash recovery is
    /// reported with a toast.
    pub fn open_project(&self, id: ProjectId) -> Result<Project> {
        self.close_project()?;
        let opened = lock(&self.store)?.open(id)?;
        if let Some(from) = &opened.recovered_from {
            self.sink.emit(AppEvent::ErrorToast(format!("Recovered unsaved changes from {}", from.display())));
        }
        let mut project = opened.project;
        for asset in project.media.values_mut() {
            if !Path::new(&asset.path).exists() {
                asset.status = MediaStatus::Missing;
            }
        }
        let snapshot = Arc::new(project.clone());
        *lock(&self.source_preview)? = None;
        *lock(&self.saved_timeline_playhead)? = None;
        *lock(&self.session)? =
            Some(Session { editor: Editor::new(project.clone()), autosave: AutosaveScheduler::new(), snapshot });
        *lock(&self.transport)? = Transport::default();
        self.publish();
        Ok(project)
    }

    /// Whether a project session is currently open in the editor.
    pub fn has_open_project(&self) -> bool {
        self.session.lock().is_ok_and(|g| g.is_some())
    }

    /// Picks a representative timestamp for an automatic project cover frame.
    fn auto_cover_time(p: &Project) -> Option<Time> {
        let mut best: Option<&Clip> = None;
        for c in p.timeline.clips() {
            let visual = match &c.kind {
                ClipKind::Media(m) => p
                    .media
                    .get(&m.media)
                    .is_some_and(|a| matches!(a.kind, MediaKind::Video | MediaKind::Image | MediaKind::AnimatedImage)),
                ClipKind::Text(_) | ClipKind::Sticker(_) | ClipKind::Compound(_) | ClipKind::Caption(_) => true,
                ClipKind::Effect(_) | ClipKind::Filter(_) | ClipKind::Adjustment(_) => false,
            };
            if visual && best.is_none_or(|b| c.start < b.start) {
                best = Some(c);
            }
        }
        let clip = best?;
        let offset = Time(clip.duration.0 / 2).min(Time::from_secs(1));
        Some(clip.start + offset)
    }

    /// Finds the first visual media asset (video or image) in a project.
    fn first_visual_asset(p: &Project) -> Option<&MediaAsset> {
        // Prefer the earliest visual media clip on the timeline.
        let mut best: Option<(Time, &MediaAsset)> = None;
        for c in p.timeline.clips() {
            if let ClipKind::Media(m) = &c.kind
                && let Some(a) = p.media.get(&m.media)
                && matches!(a.kind, MediaKind::Video | MediaKind::Image | MediaKind::AnimatedImage)
                && Path::new(&a.path).exists()
                && best.is_none_or(|(t, _)| c.start < t)
            {
                best = Some((c.start, a));
            }
        }
        if let Some((_, a)) = best {
            return Some(a);
        }
        p.media.values().find(|a| {
            matches!(a.kind, MediaKind::Video | MediaKind::Image | MediaKind::AnimatedImage)
                && Path::new(&a.path).exists()
        })
    }

    /// Best-effort automatic cover thumbnail for projects without a manual cover.
    fn capture_auto_cover(&self, p: &Project, dir: &Path) {
        if p.settings.cover.is_some() {
            return;
        }
        let Some(t) = Self::auto_cover_time(p) else {
            return;
        };
        let _ = std::fs::create_dir_all(dir);
        let cover_png = dir.join("cover.png");
        if let Some(e) = self.engine.try_get()
            && let Ok(mut renderer) = e.services.renderer.lock()
            && cl_export::export_frame(p, t, &cover_png, &mut renderer, e.services.media.as_ref(), Some(480)).is_ok()
        {
            let _ = std::fs::remove_file(dir.join("cover.jpg"));
            let _ = std::fs::remove_file(dir.join("cover.webp"));
            return;
        }
        if !cover_png.exists()
            && let Some(asset) = Self::first_visual_asset(p)
            && let Ok(res) = self.derived.poster(asset)
        {
            let ext = match res.mime {
                "image/png" => "cover.png",
                "image/webp" => "cover.webp",
                _ => "cover.jpg",
            };
            let _ = std::fs::write(dir.join(ext), &res.bytes);
        }
    }

    /// Engine-rendered thumbnail of an effect, transition, filter, or animation (JPEG).
    /// Always rendered against curated dedicated reference scenes and cached globally on disk.
    fn fx_thumb(&self, kind: crate::fxthumb::FxKind, fx_id: &str) -> Result<MediaResource> {
        use crate::fxthumb as fx;
        let cache = fx::cache_path(&self.paths.cache_dir.join("fxthumbs"), kind, fx_id);
        if let Ok(bytes) = std::fs::read(&cache) {
            return Ok(fx::resource(bytes));
        }
        // Serialize GPU thumbnail renders so a grid of icons never queues dozens
        // of waiters on the live preview renderer mutex.
        let _gate = lock(&self.fx_thumb_lock)?;
        if let Ok(bytes) = std::fs::read(&cache) {
            return Ok(fx::resource(bytes));
        }
        let e = self.engine.try_get().ok_or_else(|| AppError::NotFound("renderer not ready".into()))?;
        e.services.yield_to_preview();
        let bytes = {
            let mut renderer = lock(&e.services.renderer)?;
            fx::render(&mut renderer, e.services.media.as_ref(), kind, fx_id)
        }
        .ok_or_else(|| AppError::NotFound(format!("fx/{fx_id}")))?;
        if let Some(dir) = cache.parent() {
            let _ = std::fs::create_dir_all(dir);
            let _ = std::fs::write(&cache, &bytes);
        }
        Ok(fx::resource(bytes))
    }

    /// Saves (if dirty) and closes the open project, releasing its lock.
    pub fn close_project(&self) -> Result<()> {
        self.pause();
        self.multicam_view.store(false, Ordering::Release);
        let closing = lock(&self.session)?.take();
        if let Some(s) = closing {
            let p = s.editor.project();
            let dir = lock(&self.store)?.dir(p.id);
            let had_cover = lock(&self.store)?.cover_path(p.id).is_some();
            if p.settings.cover.is_none() {
                self.capture_auto_cover(p, &dir);
            }
            let store = lock(&self.store)?;
            let now_has_cover = store.cover_path(p.id).is_some();
            if s.editor.is_dirty() || (!had_cover && now_has_cover) {
                store.save(p)?;
            }
            store.close(p.id);
        }
        if let Some(e) = self.engine.try_get() {
            e.set_project(&Arc::new(cl_model::new_project("empty")));
        }
        Ok(())
    }

    /// Forces a save of the open project (Ctrl+S).
    pub fn save_project(&self) -> Result<()> {
        self.autosave_now(true)
    }

    pub fn rename_project(&self, id: ProjectId, name: &str) -> Result<()> {
        lock(&self.store)?.rename(id, name)?;
        let mut g = lock(&self.session)?;
        if let Some(s) = g.as_mut().filter(|s| s.editor.project().id == id) {
            let mut p = s.editor.project().clone();
            name.clone_into(&mut p.name);
            s.editor.replace(p);
            s.snapshot = Arc::new(s.editor.project().clone());
        }
        Ok(())
    }

    pub fn duplicate_project(&self, id: ProjectId) -> Result<Project> {
        Ok(lock(&self.store)?.duplicate(id)?)
    }

    pub fn delete_project(&self, id: ProjectId) -> Result<()> {
        if lock(&self.session)?.as_ref().is_some_and(|s| s.editor.project().id == id) {
            self.close_project()?;
        }
        Ok(lock(&self.store)?.delete(id)?)
    }

    pub fn snapshot(&self) -> Result<Project> {
        lock(&self.session)?.as_ref().map(|s| s.editor.project().clone()).ok_or(AppError::NoProject)
    }

    // ------------------------------------------------------------ editing

    fn edit(
        &self,
        f: impl FnOnce(&mut Editor) -> std::result::Result<ApplyResult, cl_model::EditError>,
    ) -> Result<ApplyResult> {
        self.edit_inner(true, f)
    }

    fn edit_inner(
        &self,
        audio: bool,
        f: impl FnOnce(&mut Editor) -> std::result::Result<ApplyResult, cl_model::EditError>,
    ) -> Result<ApplyResult> {
        let r = {
            let mut g = lock(&self.session)?;
            let s = g.as_mut().ok_or(AppError::NoProject)?;
            let r = f(&mut s.editor)?;
            s.snapshot = Arc::new(s.editor.project().clone());
            if s.editor.is_dirty() {
                s.autosave.on_commit(now_ms());
            }
            r
        };
        self.publish_inner(audio);
        Ok(r)
    }

    pub fn apply_command(&self, cmd: &Command) -> Result<ApplyResult> {
        self.edit_inner(!is_visual_only(cmd), |e| e.apply(cmd))
    }

    pub fn begin_transaction(&self, label: &str) -> Result<()> {
        let mut g = lock(&self.session)?;
        let s = g.as_mut().ok_or(AppError::NoProject)?;
        Ok(s.editor.begin_transaction(label)?)
    }

    pub fn commit_transaction(&self) -> Result<ApplyResult> {
        self.edit(Editor::commit_transaction)
    }

    pub fn rollback_transaction(&self) -> Result<ApplyResult> {
        self.edit(Editor::rollback_transaction)
    }

    pub fn undo(&self) -> Result<ApplyResult> {
        self.edit(Editor::undo)
    }

    pub fn redo(&self) -> Result<ApplyResult> {
        self.edit(Editor::redo)
    }

    /// Pushes the current snapshot (or active source preview) to the engine.
    fn publish(&self) {
        self.publish_inner(true);
    }

    fn publish_inner(&self, audio: bool) {
        let preview = self.source_preview.lock().ok().and_then(|g| g.clone());
        let snap = preview.or_else(|| self.session.lock().ok().and_then(|g| g.as_ref().map(|s| s.snapshot.clone())));
        if let (Some(p), Some(e)) = (snap, self.engine.try_get()) {
            if self.multicam_view.load(Ordering::Acquire) && preview_is_none(&self.source_preview) {
                // Angle viewer: picture from the multiview grid, sound from the edit.
                let view = Arc::new(cl_model::multicam::multiview(&p));
                e.services.sync_project(&p);
                e.playback.set_project(view);
                if audio {
                    e.audio.set_project(p);
                }
                return;
            }
            if audio {
                e.set_project(&p);
                if let Ok(t) = self.transport.lock()
                    && !t.playing
                {
                    e.audio.cue(t.playhead);
                }
            } else {
                e.set_project_video_only(&p);
            }
        }
    }

    fn active_project_arc(&self) -> Result<Arc<Project>> {
        if let Some(p) = lock(&self.source_preview)?.clone() {
            return Ok(p);
        }
        self.project_arc()
    }

    fn project_arc(&self) -> Result<Arc<Project>> {
        lock(&self.session)?.as_ref().map(|s| s.snapshot.clone()).ok_or(AppError::NoProject)
    }

    /// Evaluated layers at `t` (player gizmo overlays, PLAN §13).
    pub fn evaluate_frame(&self, t: Time) -> Result<FrameEval> {
        let p = self.project_arc()?;
        Ok(cl_model::eval::evaluate(&p, t))
    }

    // ------------------------------------------------------------ media

    /// Resolves `asset://sfx/<file>` URIs by materializing the bundled CC0 WAV
    /// into `<data_dir>/sfx/<file>` so projects and FFmpeg always see a stable file.
    fn resolve_asset_import(&self, raw: &Path) -> Result<Option<PathBuf>> {
        let s = raw.to_string_lossy();
        let Some(rest) = s.trim().strip_prefix("asset://") else {
            return Ok(None);
        };
        let rel = rest.trim_start_matches('/');
        let file = rel.strip_prefix("sfx/").unwrap_or(rel);
        let decoded = crate::media::percent_decode(file);
        if decoded.is_empty() || decoded.contains("..") || decoded.contains('/') || decoded.contains('\\') {
            return Err(AppError::NotFound(s.into_owned()));
        }
        let bytes = cl_assets::sfx::read_wav(&decoded).ok_or_else(|| AppError::NotFound(s.into_owned()))?;
        let dir = self.paths.data_dir.join("sfx");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let dst = dir.join(&decoded);
        let needs_write = std::fs::metadata(&dst).map_or(true, |m| m.len() != bytes.len() as u64);
        if needs_write {
            std::fs::write(&dst, &bytes).map_err(|e| AppError::Internal(e.to_string()))?;
        }
        Ok(Some(dst))
    }

    /// Probes and imports files in parallel; unreadable files are reported and skipped.
    pub fn import_media(self: &Arc<Self>, paths: &[PathBuf]) -> Result<Vec<MediaAsset>> {
        let mut resolved = Vec::with_capacity(paths.len());
        for raw in paths {
            match self.resolve_asset_import(raw) {
                Ok(Some(p)) => resolved.push(p),
                Ok(None) => resolved.push(raw.clone()),
                Err(e) => self.sink.emit(AppEvent::ErrorToast(format!("Cannot import {}: {e}", raw.display()))),
            }
        }
        let expanded = expand_import_paths(&resolved);
        if expanded.is_empty() {
            return Ok(Vec::new());
        }
        let results: Vec<(PathBuf, Result<MediaAsset>)> = if expanded.len() <= 1 {
            expanded
                .into_iter()
                .map(|p| {
                    let r = asset_for(&p);
                    (p, r)
                })
                .collect()
        } else {
            std::thread::scope(|s| {
                let handles: Vec<_> = expanded
                    .into_iter()
                    .map(|p| {
                        s.spawn(move || {
                            let r = asset_for(&p);
                            (p, r)
                        })
                    })
                    .collect();
                handles.into_iter().filter_map(|h| h.join().ok()).collect()
            })
        };
        let mut assets = Vec::new();
        for (p, res) in results {
            match res {
                Ok(a) => assets.push(a),
                Err(e) => self.sink.emit(AppEvent::ErrorToast(format!("Cannot import {}: {e}", p.display()))),
            }
        }
        if assets.is_empty() {
            return Ok(assets);
        }
        let r = self.apply_command(&Command::ImportMedia { assets: assets.clone() })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        let threshold = lock(&self.settings)?.performance.proxy_threshold_height;
        for a in &assets {
            if threshold > 0 && a.kind == MediaKind::Video && a.info.display_size().1 >= threshold {
                self.generate_proxy(a.id);
            }
        }
        Ok(assets)
    }

    /// Returns all available system + bundled font families (sorted, deduplicated).
    pub fn list_fonts(&self) -> Vec<String> {
        cl_render::text::font_families()
    }

    /// Font families with script coverage (for the font picker's filters).
    pub fn font_catalog(&self) -> Vec<cl_render::text::FontInfo> {
        cl_render::text::font_catalog()
    }

    /// Copies font files into `<data>/fonts` and loads them. Returns the
    /// families that became available.
    pub fn import_fonts(&self, paths: &[PathBuf]) -> Result<Vec<String>> {
        let dir = self.paths.data_dir.join("fonts");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let mut families = Vec::new();
        let mut errors = Vec::new();
        for src in paths {
            let ext = src.extension().map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
            if !cl_render::text::FONT_EXTENSIONS.contains(&ext.as_str()) {
                errors.push(format!("{}: unsupported font type (use .ttf, .otf, .ttc)", src.display()));
                continue;
            }
            if let Err(e) = cl_render::text::font_file_families(src) {
                errors.push(e);
                continue;
            }
            let name = src.file_name().map_or_else(|| format!("font.{ext}"), |n| n.to_string_lossy().into_owned());
            let name: String =
                name.chars().map(|c| if c == '/' || c == '\\' || c.is_control() { '_' } else { c }).collect();
            let dst = dir.join(&name);
            if dst != *src {
                std::fs::copy(src, &dst).map_err(|e| AppError::Internal(format!("{}: {e}", src.display())))?;
            }
            match cl_render::text::load_font_file(&dst) {
                Ok(f) => families.extend(f),
                Err(e) => errors.push(e),
            }
        }
        if families.is_empty() && !errors.is_empty() {
            return Err(AppError::NotFound(errors.join("; ")));
        }
        self.after_fonts_changed();
        families.sort();
        families.dedup();
        Ok(families)
    }

    /// Rescans system and user fonts (fonts installed while the app runs).
    pub fn reload_fonts(&self) -> usize {
        cl_render::text::reload_fonts();
        self.after_fonts_changed();
        cl_render::text::font_catalog().len()
    }

    /// Text rasters cached with a fallback font must be re-rendered.
    fn after_fonts_changed(&self) {
        if let Some(e) = self.engine.try_get()
            && let Ok(mut r) = e.services.renderer.lock()
        {
            r.clear_caches();
        }
        self.publish();
    }

    /// Exact base (scale = 1) canvas-pixel dimensions of a text layer for gizmo sync.
    pub fn measure_text(&self, content: &str, style: &cl_model::TextStyle, canvas_w: u32, canvas_h: u32) -> (f32, f32) {
        cl_render::text::measure_base(content, style, canvas_w, canvas_h)
    }

    fn media(&self, id: MediaId) -> Result<MediaAsset> {
        let g = lock(&self.session)?;
        let s = g.as_ref().ok_or(AppError::NoProject)?;
        s.editor.project().media.get(&id).cloned().ok_or_else(|| AppError::MediaNotFound(id.to_string()))
    }

    /// Filmstrip sheets for a video (generated on first request).
    pub fn filmstrip(&self, id: MediaId) -> Result<Option<Filmstrip>> {
        let a = self.media(id)?;
        if a.kind != MediaKind::Video {
            return Ok(None);
        }
        let level = filmstrip_level(a.info.duration);
        let n = self.derived.filmstrip(&a, level)?;
        let lm = (level * 1000.0).round() as u64;
        Ok(Some(Filmstrip {
            level,
            thumb_width: thumb_width(&a),
            thumb_height: cl_media::thumbs::THUMB_H,
            per_sheet: SHEET_THUMBS,
            sheets: (0..n).map(|i| format!("thumb/{id}/{lm}/{i}")).collect(),
        }))
    }

    /// Serves `cl-media://localhost/<path>`: `poster/<id>`, `wave/<id>/<level>`,
    /// `thumb/<id>/<level_ms>/<index>`, `sticker/<filename>`.
    pub fn read_media(&self, path: &str) -> Result<MediaResource> {
        let parts: Vec<&str> = path.trim_matches('/').split('/').collect();
        let id = |s: &str| s.parse::<MediaId>().map_err(|_| AppError::NotFound(path.to_owned()));
        let num = |s: &str| s.parse::<u64>().map_err(|_| AppError::NotFound(path.to_owned()));
        match parts.as_slice() {
            ["fx", kind, fx_id] => {
                let kind = crate::fxthumb::FxKind::parse(kind).ok_or_else(|| AppError::NotFound(path.to_owned()))?;
                let decoded = crate::media::percent_decode(fx_id);
                self.fx_thumb(kind, &decoded)
            }
            ["cover", pid_raw] => {
                let pid: ProjectId = pid_raw.parse().map_err(|_| AppError::NotFound(path.to_owned()))?;
                let (dir, existing) = {
                    let store = lock(&self.store)?;
                    (store.dir(pid), store.cover_path(pid))
                };
                if let Some(cover) = existing {
                    let bytes =
                        std::fs::read(&cover).map_err(|e| AppError::NotFound(format!("{}: {e}", cover.display())))?;
                    let mime = match cover.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
                        Some("png") => "image/png",
                        Some("webp") => "image/webp",
                        _ => "image/jpeg",
                    };
                    return Ok(MediaResource { bytes, mime });
                }
                let p = cl_project_io::store::load_file(&dir.join(cl_project_io::store::PROJECT_FILE))
                    .map_err(|_| AppError::NotFound(path.to_owned()))?;
                let asset = Self::first_visual_asset(&p).ok_or_else(|| AppError::NotFound(path.to_owned()))?;
                let res = self.derived.poster(asset)?;
                let name = match res.mime {
                    "image/png" => "cover.png",
                    "image/webp" => "cover.webp",
                    _ => "cover.jpg",
                };
                let _ = std::fs::write(dir.join(name), &res.bytes);
                Ok(res)
            }
            ["poster", m] => self.derived.poster(&self.media(id(m)?)?),
            ["wave", m, level] => self.derived.waveform(&self.media(id(m)?)?, num(level)? as usize),
            ["thumb", m, level_ms, index] => {
                self.derived.sheet(&self.media(id(m)?)?, num(level_ms)? as f64 / 1000.0, num(index)? as usize)
            }
            ["font", "bundled", rest @ ..] if !rest.is_empty() => {
                let rel: String =
                    rest.iter().map(|seg| crate::media::percent_decode(seg)).collect::<Vec<_>>().join("/");
                let p = cl_render::text::find_bundled_font(&rel).ok_or_else(|| AppError::NotFound(path.to_owned()))?;
                let bytes = std::fs::read(&p).map_err(|e| AppError::NotFound(format!("{}: {e}", p.display())))?;
                let mime = match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
                    Some("otf" | "otc") => "font/otf",
                    Some("ttc") => "font/collection",
                    _ => "font/ttf",
                };
                Ok(MediaResource { bytes, mime })
            }
            ["font", raw] => {
                let file = crate::media::percent_decode(raw);
                if file.contains("..") || file.contains('/') || file.contains('\\') {
                    return Err(AppError::NotFound(path.to_owned()));
                }
                let p = self.paths.data_dir.join("fonts").join(&file);
                let bytes = std::fs::read(&p).map_err(|e| AppError::NotFound(format!("{}: {e}", p.display())))?;
                let mime = match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
                    Some("otf" | "otc") => "font/otf",
                    Some("ttc") => "font/collection",
                    _ => "font/ttf",
                };
                Ok(MediaResource { bytes, mime })
            }
            ["sfx", raw] => {
                let file = crate::media::percent_decode(raw);
                if file.contains("..") || file.contains('/') || file.contains('\\') {
                    return Err(AppError::NotFound(path.to_owned()));
                }
                let bytes = cl_assets::sfx::read_wav(&file).ok_or_else(|| AppError::NotFound(path.to_owned()))?;
                Ok(MediaResource { bytes, mime: "audio/wav" })
            }
            ["sticker", file] if !file.contains("..") && !file.contains('/') => {
                let p = self.paths.data_dir.join("stickers").join(file);
                let bytes = std::fs::read(&p).map_err(|e| AppError::NotFound(format!("{}: {e}", p.display())))?;
                let mime = match p.extension().map(|e| e.to_string_lossy().to_ascii_lowercase()).as_deref() {
                    Some("svg") => "image/svg+xml",
                    Some("gif") => "image/gif",
                    Some("webp") => "image/webp",
                    Some("jpg" | "jpeg") => "image/jpeg",
                    _ => "image/png",
                };
                Ok(MediaResource { bytes, mime })
            }
            _ => Err(AppError::NotFound(path.to_owned())),
        }
    }

    /// Cancels a running background job (proxy, etc.) by `job_id`.
    pub fn cancel_job(&self, job_id: &str) {
        if let Ok(g) = self.jobs.lock()
            && let Some(flag) = g.get(job_id)
        {
            flag.store(true, Ordering::Release);
        }
    }

    /// Generates a proxy in the background and records it on the asset.
    pub fn generate_proxy(self: &Arc<Self>, id: MediaId) {
        let me = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("proxy".into()).spawn(move || {
            let Some(app) = me.upgrade() else { return };
            if let Err(e) = app.run_proxy(id) {
                app.sink.emit(AppEvent::ErrorToast(format!("Proxy failed: {e}")));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "could not start proxy job");
        }
    }

    fn run_proxy(&self, id: MediaId) -> Result<()> {
        let a = self.media(id)?;
        let dir = self.derived_root().join("proxies");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let key = if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() };
        let dst = dir.join(format!("{key}.cljpg"));
        let job_id = format!("proxy-{id}");
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut g) = self.jobs.lock() {
            g.insert(job_id.clone(), cancel.clone());
        }
        if !dst.exists() {
            let mut last = Instant::now();
            let sink = self.sink.clone();
            let job = job_id.clone();
            let res = cl_media::proxy::generate(
                Path::new(&a.path),
                &dst,
                a.info.fps.unwrap_or(FrameRate::FPS_30),
                a.info.duration,
                &mut |f| {
                    if last.elapsed() >= Duration::from_millis(250) {
                        last = Instant::now();
                        sink.emit(AppEvent::JobProgress(JobProgress {
                            job_id: job.clone(),
                            kind: "proxy",
                            progress: f,
                            media_id: Some(id),
                        }));
                    }
                },
            );
            if let Ok(mut g) = self.jobs.lock() {
                g.remove(&job_id);
            }
            if cancel.load(Ordering::Acquire) {
                let _ = std::fs::remove_file(&dst);
                return Ok(());
            }
            res?;
        } else if let Ok(mut g) = self.jobs.lock() {
            g.remove(&job_id);
        }
        let mut b = self.media(id)?;
        b.proxy.path = Some(dst.display().to_string());
        b.proxy.progress = None;
        let r = self.apply_command(&Command::UpdateMedia { asset: b.clone() })?;
        self.sink.emit(AppEvent::JobProgress(JobProgress { job_id, kind: "proxy", progress: 1.0, media_id: Some(id) }));
        self.sink.emit(AppEvent::MediaUpdated(b));
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(())
    }

    /// Analyzes a video's camera motion in the background (stabilization)
    /// and records the result on the asset. Progress: `job_progress` events
    /// with kind `"stabilize"` and job id `stab-<media id>`.
    pub fn analyze_motion(self: &Arc<Self>, id: MediaId) {
        let me = Arc::downgrade(self);
        let spawned = std::thread::Builder::new().name("stabilize".into()).spawn(move || {
            let Some(app) = me.upgrade() else { return };
            if let Err(e) = app.run_motion(id) {
                app.sink.emit(AppEvent::ErrorToast(format!("Stabilization analysis failed: {e}")));
                app.sink.emit(AppEvent::JobProgress(JobProgress {
                    job_id: format!("stab-{id}"),
                    kind: "stabilize",
                    progress: -1.0,
                    media_id: Some(id),
                }));
            }
        });
        if let Err(e) = spawned {
            tracing::warn!(%e, "could not start stabilization job");
        }
    }

    fn run_motion(&self, id: MediaId) -> Result<()> {
        let a = self.media(id)?;
        if a.kind != MediaKind::Video {
            return Err(AppError::Internal("only video can be stabilized".into()));
        }
        let dir = self.derived_root().join("motion");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let key = if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() };
        let dst = dir.join(format!("{key}.clmt"));
        let job_id = format!("stab-{id}");
        let cancel = Arc::new(AtomicBool::new(false));
        if let Ok(mut g) = self.jobs.lock() {
            g.insert(job_id.clone(), cancel.clone());
        }
        let result = if cl_media::stab::MotionTrack::load(&dst).is_some() {
            Ok(())
        } else {
            let mut last = Instant::now();
            let sink = self.sink.clone();
            let job = job_id.clone();
            cl_media::stab::analyze(
                Path::new(&a.path),
                a.info.fps.unwrap_or(FrameRate::FPS_30),
                a.info.duration,
                a.info.display_size(),
                &cancel,
                &mut |f| {
                    if last.elapsed() >= Duration::from_millis(200) {
                        last = Instant::now();
                        sink.emit(AppEvent::JobProgress(JobProgress {
                            job_id: job.clone(),
                            kind: "stabilize",
                            progress: f,
                            media_id: Some(id),
                        }));
                    }
                },
            )
            .map_err(AppError::from)
            .and_then(|track| write_atomic_file(&dst, &track.to_bytes()))
        };
        if let Ok(mut g) = self.jobs.lock() {
            g.remove(&job_id);
        }
        if cancel.load(Ordering::Acquire) {
            self.sink.emit(AppEvent::JobProgress(JobProgress {
                job_id,
                kind: "stabilize",
                progress: -1.0,
                media_id: Some(id),
            }));
            return Ok(());
        }
        result?;
        let mut b = self.media(id)?;
        b.proxy.motion = Some(dst.display().to_string());
        let r = self.apply_command(&Command::UpdateMedia { asset: b.clone() })?;
        self.sink.emit(AppEvent::JobProgress(JobProgress {
            job_id,
            kind: "stabilize",
            progress: 1.0,
            media_id: Some(id),
        }));
        self.sink.emit(AppEvent::MediaUpdated(b));
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(())
    }

    /// Turns the multicam angle viewer on or off.
    pub fn set_multicam_view(&self, on: bool) {
        self.multicam_view.store(on, Ordering::Release);
        self.publish();
    }

    /// Creates a multicam clip from timeline clips and/or media-bin items
    /// (angles in the given order), synced by `sync`. Timeline clips are
    /// replaced by the multicam clip; bin-only angles are placed at the
    /// playhead. Returns the applied edit.
    pub fn create_multicam(&self, req: &MulticamRequest) -> Result<ApplyResult> {
        let p = self.snapshot()?;
        // (media, timeline placement of source time 0, clip id)
        let mut angles: Vec<(MediaId, Option<Time>, Option<ClipId>)> = Vec::new();
        for id in &req.clips {
            let c = p.timeline.clips().find(|c| c.id == *id).ok_or_else(|| AppError::NotFound(id.to_string()))?;
            let m = c.media().ok_or_else(|| AppError::Internal("only video clips can be multicam angles".into()))?;
            if m.audio_only {
                continue;
            }
            angles.push((m.media, Some(c.start - m.source_in), Some(c.id)));
        }
        for m in &req.media {
            if !angles.iter().any(|a| a.0 == *m) {
                angles.push((*m, None, None));
            }
        }
        if angles.len() < 2 {
            return Err(AppError::Internal("select at least two video clips".into()));
        }
        let offsets: Vec<Time> = match req.sync {
            MulticamSync::Start => vec![Time::ZERO; angles.len()],
            MulticamSync::Timeline => {
                let base = angles.iter().filter_map(|a| a.1).min().unwrap_or(Time::ZERO);
                angles.iter().map(|a| a.1.map_or(Time::ZERO, |t| t - base)).collect()
            }
            MulticamSync::Audio => {
                let paths: Vec<PathBuf> = angles
                    .iter()
                    .map(|a| {
                        p.media
                            .get(&a.0)
                            .map(|m| PathBuf::from(&m.path))
                            .ok_or_else(|| AppError::NotFound(a.0.to_string()))
                    })
                    .collect::<Result<_>>()?;
                let envs: Vec<Option<Vec<f32>>> = std::thread::scope(|s| {
                    let hs: Vec<_> =
                        paths.iter().map(|path| s.spawn(move || cl_media::audio::onset_envelope(path).ok())).collect();
                    hs.into_iter().map(|h| h.join().ok().flatten()).collect()
                });
                let reference = envs[0]
                    .as_ref()
                    .ok_or_else(|| AppError::Internal("the first angle has no audio to sync by".into()))?;
                let mut out = vec![Time::ZERO];
                for (i, env) in envs.iter().enumerate().skip(1) {
                    let name = p.media.get(&angles[i].0).map_or_else(String::new, |m| m.name.clone());
                    let al = env
                        .as_ref()
                        .and_then(|e| cl_audio::sync::align(reference, e, cl_media::audio::ENVELOPE_RATE))
                        .ok_or_else(|| AppError::Internal(format!("{name}: no audio to sync by")))?;
                    if al.confidence < 4.0 {
                        return Err(AppError::Internal(format!(
                            "{name}: could not find matching audio (try syncing by timeline position)"
                        )));
                    }
                    out.push(Time::from_secs_f64(al.offset_secs));
                }
                out
            }
        };
        let group = cl_model::MulticamGroup {
            id: cl_core::MulticamId::new(),
            name: req.name.clone().unwrap_or_else(|| "Multicam".into()),
            angles: angles
                .iter()
                .zip(&offsets)
                .map(|(a, off)| cl_model::MulticamAngle {
                    media: a.0,
                    name: p.media.get(&a.0).map_or_else(|| "Angle".into(), |m| m.name.clone()),
                    offset: *off,
                })
                .collect(),
        };
        let replace: Vec<ClipId> = angles.iter().filter_map(|a| a.2).collect();
        let first_clip = req.clips.first().and_then(|id| p.timeline.clips().find(|c| c.id == *id));
        let (g0, _) = group.span(&p.media);
        let at = match req.sync {
            // Keep the edit where it was: group time maps to timeline time.
            MulticamSync::Timeline => angles.iter().filter_map(|a| a.1).min().unwrap_or(Time::ZERO) + g0,
            _ => first_clip.map_or_else(|| self.playhead(), |c| c.start),
        };
        let track = first_clip
            .and_then(|c| p.timeline.tracks.iter().find(|t| t.clips.iter().any(|x| x.id == c.id)))
            .map_or(
                TrackTarget::Auto,
                |t| if t.is_main { TrackTarget::Main } else { TrackTarget::Existing { id: t.id } },
            );
        let audio_angle = req.audio_angle.or_else(|| {
            angles.iter().position(|a| p.media.get(&a.0).is_some_and(|m| m.info.has_audio)).map(|i| i as u32)
        });
        self.apply_command(&Command::CreateMulticam { group, at: at.max(Time::ZERO), track, audio_angle, replace })
    }

    fn derived_root(&self) -> PathBuf {
        self.settings
            .lock()
            .ok()
            .and_then(|s| s.performance.cache_dir.clone())
            .map_or_else(|| self.paths.cache_dir.clone(), PathBuf::from)
    }

    // ------------------------------------------------------------ playback

    fn engine(&self) -> Result<Arc<crate::engine::Engine>> {
        self.engine.get().map_err(AppError::NoRenderer)
    }

    fn emit_sync(&self, t: &mut Transport) {
        t.last_sync = Some(Instant::now());
        self.sink.emit(AppEvent::ClockSync(ClockSync { time: t.playhead.0, rate: t.rate, playing: t.playing }));
    }

    /// Tells the UI the playhead moved while playback restarts there: playing,
    /// but with the clock held (rate 0) until the audio is audible.
    fn emit_sync_held(&self, t: &mut Transport) {
        t.last_sync = Some(Instant::now());
        self.sink.emit(AppEvent::ClockSync(ClockSync { time: t.playhead.0, rate: 0.0, playing: t.playing }));
    }

    pub fn preview_configure(&self, width: u32, height: u32, quality: Quality) -> Result<()> {
        self.engine()?.playback.configure(width, height, quality);
        Ok(())
    }

    pub fn play(&self, rate: f32) -> Result<()> {
        let e = self.engine()?;
        let duration = self.active_project_arc()?.duration();
        let mut t = lock(&self.transport)?;
        let mut start = t.playhead;
        if rate > 0.0 && start >= duration {
            start = Time::ZERO;
        }
        t.playhead = start;
        t.rate = rate;
        t.playing = true;
        // Audio first: the video clock binds to the new audio epoch.
        e.audio.play(start, rate);
        e.playback.seek(start, false);
        e.playback.play(rate);
        // The UI shows "playing" at once, but its clock is held until
        // `tick_playback` sees the audio is audible.
        t.awaiting_audio = true;
        self.emit_sync_held(&mut t);
        Ok(())
    }

    /// Enters or exits source preview mode for a media-bin asset (PLAN §12).
    pub fn source_preview(&self, media_id: Option<MediaId>) -> Result<()> {
        self.pause();
        let target_time = match media_id {
            None => {
                *lock(&self.source_preview)? = None;
                let restored = lock(&self.saved_timeline_playhead)?.take().unwrap_or(Time::ZERO);
                let mut t = lock(&self.transport)?;
                *t = Transport { playhead: restored, ..Transport::default() };
                self.emit_sync(&mut t);
                restored
            }
            Some(id) => {
                let asset = self.media(id)?;
                let mut p = cl_model::new_project("source-preview");
                let (w, h) = asset.info.display_size();
                if w > 0 && h > 0 {
                    p.settings.canvas.width = w;
                    p.settings.canvas.height = h;
                }
                if let Some(fps) = asset.info.fps {
                    p.settings.fps = fps;
                }
                let _ = cl_model::apply(&mut p, &Command::ImportMedia { assets: vec![asset.clone()] });
                let clip = Clip::from_media(&asset, Time::ZERO);
                let _ = cl_model::apply(
                    &mut p,
                    &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Auto, clips: vec![clip] },
                );
                let was_previewing = lock(&self.source_preview)?.is_some();
                if !was_previewing {
                    let cur = lock(&self.transport)?.playhead;
                    *lock(&self.saved_timeline_playhead)? = Some(cur);
                }
                *lock(&self.source_preview)? = Some(Arc::new(p));
                let mut t = lock(&self.transport)?;
                *t = Transport::default();
                self.emit_sync(&mut t);
                Time::ZERO
            }
        };
        self.publish();
        if let Some(e) = self.engine.try_get() {
            e.playback.seek(target_time, false);
        }
        Ok(())
    }

    /// Current playhead (audio clock while playing).
    pub fn playhead(&self) -> Time {
        let t = self.transport.lock().map_or_default(|t| *t);
        if t.playing
            && let Some(p) = self.engine.try_get().and_then(|e| e.audio.position())
        {
            return p;
        }
        t.playhead
    }

    pub fn pause(&self) {
        self.pause_at(None);
    }

    /// Pauses. `at` is where the UI showed the playhead when the user clicked;
    /// it is used when it agrees with the audio clock (within a few frames), so
    /// the playhead stops exactly where it was instead of jumping by the IPC
    /// round trip.
    pub fn pause_at(&self, at: Option<Time>) {
        let audio = self.playhead();
        let Ok(mut t) = self.transport.lock() else { return };
        if !t.playing {
            // Still confirm the state, so a UI that already shows "paused"
            // (or believed it was playing) always ends up consistent.
            self.emit_sync(&mut t);
            return;
        }
        const PAUSE_TOLERANCE: Time = Time(cl_core::FLICKS_PER_SECOND / 4);
        let now = match at {
            Some(a) if (a.0 - audio.0).abs() <= PAUSE_TOLERANCE.0 => a.max(Time::ZERO),
            _ => audio,
        };
        t.playing = false;
        t.awaiting_audio = false;
        t.playhead = now;
        if let Some(e) = self.engine.try_get() {
            e.playback.pause();
            e.audio.stop();
            e.playback.seek(now, false);
            e.audio.cue(now);
        }
        self.emit_sync(&mut t);
    }

    pub fn seek(&self, time: Time, scrub: bool) -> Result<()> {
        let e = self.engine()?;
        let mut t = lock(&self.transport)?;
        t.playhead = time.max(Time::ZERO);
        if t.playing {
            e.audio.play(t.playhead, t.rate);
            e.playback.seek(t.playhead, false);
            // Hold the UI clock at the new position until its audio starts.
            t.awaiting_audio = true;
            self.emit_sync_held(&mut t);
        } else {
            e.playback.seek(t.playhead, scrub);
            if scrub {
                e.audio.scrub(t.playhead);
            } else {
                e.audio.cue(t.playhead);
            }
        }
        Ok(())
    }

    pub fn set_loop(&self, range: Option<TimeRange>) -> Result<()> {
        lock(&self.transport)?.loop_range = range.filter(|r| r.duration > Time::ZERO);
        Ok(())
    }

    /// Long-polls the next preview frame after `after` (`cl-frame://`).
    pub fn next_frame(&self, after: u64, timeout: Duration) -> Option<Arc<FramePacket>> {
        let e = self.engine.try_get()?;
        e.playback.slot.next_after(after, timeout)
    }

    /// Debug overlay statistics.
    pub fn playback_stats(&self) -> Option<(PlaybackStats, u64)> {
        self.engine.try_get().map(|e| (e.playback.stats(), e.audio.underruns()))
    }

    /// Ticker body: end-of-timeline/loop handling and periodic clock sync.
    fn tick_playback(&self) {
        let Some(e) = self.engine.try_get() else { return };
        let Some(pos) = e.audio.position() else { return };
        let Ok(duration) = self.active_project_arc().map(|p| p.duration()) else { return };
        let Ok(mut t) = self.transport.lock() else { return };
        if !t.playing {
            return;
        }
        if t.awaiting_audio {
            if !e.audio.audible() {
                return;
            }
            // First audible sample: start the UI clock now, from the audio.
            t.awaiting_audio = false;
            t.playhead = pos;
            self.emit_sync(&mut t);
            return;
        }
        t.playhead = pos;
        let end = t.loop_range.map_or(duration, |r| r.end());
        let start = t.loop_range.map_or(Time::ZERO, |r| r.start);
        let past_end = (t.rate > 0.0 && pos >= end) || (t.rate < 0.0 && pos <= start);
        if past_end {
            if let Some(r) = t.loop_range {
                t.playhead = r.start;
                e.audio.play(r.start, t.rate);
                e.playback.seek(r.start, false);
                t.awaiting_audio = true;
                self.emit_sync_held(&mut t);
                return;
            }
            t.playing = false;
            t.playhead = if t.rate > 0.0 { end } else { start };
            e.playback.pause();
            e.audio.stop();
            e.playback.seek(t.playhead, false);
            self.emit_sync(&mut t);
        } else if t.last_sync.is_none_or(|s| s.elapsed() >= SYNC_EVERY) {
            self.emit_sync(&mut t);
        }
    }

    // ------------------------------------------------------------ autosave

    fn autosave_now(&self, force: bool) -> Result<()> {
        let (project, rev) = {
            let g = lock(&self.session)?;
            let Some(s) = g.as_ref() else { return if force { Err(AppError::NoProject) } else { Ok(()) } };
            let due = s.autosave.is_due(now_ms()) && !s.editor.in_transaction() && s.editor.is_dirty();
            if !(force || due) {
                return Ok(());
            }
            (s.snapshot.clone(), s.editor.rev())
        };
        self.sink.emit(AppEvent::AutosaveStatus(AutosaveState { state: "saving", at: now_ms(), message: None }));
        let r = lock(&self.store)?.save(&project);
        match r {
            Ok(()) => {
                if let Some(s) = lock(&self.session)?.as_mut()
                    && s.editor.rev() == rev
                {
                    s.editor.mark_saved();
                    s.autosave.on_saved();
                }
                self.sink.emit(AppEvent::AutosaveStatus(AutosaveState { state: "saved", at: now_ms(), message: None }));
                Ok(())
            }
            Err(e) => {
                let msg = e.to_string();
                self.sink.emit(AppEvent::AutosaveStatus(AutosaveState {
                    state: "failed",
                    at: now_ms(),
                    message: Some(msg),
                }));
                Err(e.into())
            }
        }
    }

    // ------------------------------------------------------------ export

    pub fn estimate_export(&self, s: &ExportSettings) -> Result<u64> {
        let p = self.project_arc()?;
        let range = s.range.map_or(p.duration(), |r| r.duration);
        Ok(cl_export::estimate_bytes(s, (p.settings.canvas.width, p.settings.canvas.height), range))
    }

    /// Runs an export to completion (call on a blocking thread). Progress is
    /// emitted as `export_progress`; [`App::cancel_export`] aborts it and waits
    /// until the active export has completely terminated.
    pub fn start_export(&self, s: &ExportSettings) -> Result<ExportResult> {
        let cancel = {
            let mut st = lock(&self.export_state)?;
            // If a prior export is currently being cancelled, wait for its
            // teardown (GPU readback unmap + ffmpeg kill) to finish cleanly
            // before starting the new render.
            while st.active && st.cancel.load(Ordering::Acquire) {
                st = self.export_done.wait(st).map_err(|_| AppError::Internal("export state lock poisoned".into()))?;
            }
            if st.active {
                return Err(AppError::Busy);
            }
            let cancel = Arc::new(AtomicBool::new(false));
            st.active = true;
            st.generation = st.generation.wrapping_add(1);
            st.cancel = cancel.clone();
            cancel
        };
        struct ExportGuard<'a>(&'a App);
        impl Drop for ExportGuard<'_> {
            fn drop(&mut self) {
                if let Ok(mut st) = self.0.export_state.lock() {
                    st.active = false;
                    self.0.export_done.notify_all();
                }
            }
        }
        let _guard = ExportGuard(self);
        self.run_export(s, &cancel)
    }

    fn run_export(&self, s: &ExportSettings, cancel: &AtomicBool) -> Result<ExportResult> {
        self.pause();
        if cancel.load(Ordering::Acquire) {
            return Err(cl_export::ExportError::Cancelled.into());
        }
        let p = self.project_arc()?;
        let e = self.engine()?;
        let mut renderer = e.services.renderer.lock().map_err(|_| AppError::Internal("renderer poisoned".into()))?;
        if cancel.load(Ordering::Acquire) {
            return Err(cl_export::ExportError::Cancelled.into());
        }
        // Export always decodes the original media (never preview proxies).
        let originals = e.services.media.originals();
        let mut ctx = ExportContext { renderer: &mut renderer, frames: &originals, pcm: e.services.pcm.as_ref() };
        let sink = self.sink.clone();
        let mut progress = |pr: &Progress| {
            if !cancel.load(Ordering::Acquire) {
                sink.emit(AppEvent::ExportProgress(pr.clone()));
            }
        };
        Ok(cl_export::export(&p, s, &mut ctx, &mut progress, cancel)?)
    }

    /// Cancels the active export (if any) and blocks until the render pipeline,
    /// GPU readbacks, and `ffmpeg` encoder process have completely terminated.
    pub fn cancel_export(&self) {
        let Ok(mut st) = self.export_state.lock() else {
            return;
        };
        if !st.active {
            return;
        }
        let gen_id = st.generation;
        st.cancel.store(true, Ordering::Release);
        while st.active && st.generation == gen_id {
            match self.export_done.wait(st) {
                Ok(g) => st = g,
                Err(_) => break,
            }
        }
    }

    /// Saves the frame at `t` as PNG into the exports folder; returns its path.
    pub fn export_frame(&self, t: Time) -> Result<PathBuf> {
        let p = self.project_arc()?;
        let e = self.engine()?;
        std::fs::create_dir_all(&self.paths.exports_dir).map_err(|err| AppError::Internal(err.to_string()))?;
        let stem: String =
            p.name.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        let tc = cl_core::timecode::format(t, p.settings.fps).replace(':', "-");
        let path = self.paths.exports_dir.join(format!("{stem}_{tc}.png"));
        let mut renderer = e.services.renderer.lock().map_err(|_| AppError::Internal("renderer poisoned".into()))?;
        cl_export::export_frame(&p, t, &path, &mut renderer, &e.services.media.originals(), None)?;
        Ok(path)
    }

    pub fn probe_encoders(&self) -> cl_export::encoder::EncoderCaps {
        cl_export::encoder::probe().clone()
    }

    pub fn list_audio_devices(&self) -> Vec<String> {
        cl_audio::output::output_devices()
    }

    pub fn list_input_devices(&self) -> Vec<String> {
        cl_audio::record::input_devices()
    }

    /// Selects the audio output device (`None` = system default), persisting it
    /// to settings and switching the active output stream immediately.
    pub fn set_audio_device(&self, name: Option<String>) -> Result<()> {
        let mut s = lock(&self.settings)?.clone();
        s.audio.output_device.clone_from(&name);
        cl_project_io::settings::save_settings(&self.paths.config_dir, &s)?;
        *lock(&self.settings)? = s;
        if let Some(e) = self.engine.try_get() {
            self.pause();
            e.audio.switch_device(name);
        }
        Ok(())
    }

    // ------------------------------------------------------------ audio analysis & recording

    fn clip_audio_pcm(&self, clip_id: ClipId) -> Result<(MediaAsset, Time, Time, Vec<f32>)> {
        let p = self.project_arc()?;
        let clip = p
            .timeline
            .tracks
            .iter()
            .flat_map(|t| t.clips.iter())
            .find(|c| c.id == clip_id)
            .ok_or_else(|| AppError::NotFound(format!("clip {clip_id}")))?;
        let ClipKind::Media(mc) = &clip.kind else {
            return Err(AppError::NotFound("clip has no media audio".into()));
        };
        let asset = self.media(mc.media)?;
        if !asset.info.has_audio {
            return Err(AppError::NotFound("media has no audio stream".into()));
        }
        let pcm =
            cl_media::audio::decode_range(Path::new(&asset.path), mc.source_in, Some(clip.duration), cl_audio::RATE)?;
        Ok((asset, mc.source_in, clip.duration, pcm))
    }

    /// Measures EBU R128 integrated loudness (LUFS) for `clip_id`, saves it on
    /// `clip.kind.audio.measuredLufs` and returns the LUFS value.
    pub fn measure_loudness(&self, clip_id: ClipId) -> Result<f64> {
        let (_, _, _, pcm) = self.clip_audio_pcm(clip_id)?;
        let lufs = cl_audio::loudness::integrated_lufs(&pcm)
            .ok_or_else(|| AppError::Internal("clip audio is silent or too short to measure".into()))?;
        let patch = serde_json::json!({ "kind": { "audio": { "measuredLufs": lufs as f32 } } });
        let r = self.apply_command(&Command::SetClipProps { id: clip_id, patch })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(lufs)
    }

    /// Runs spectral-flux beat/onset detection on `clip_id`, persists the
    /// detected beat times on `clip.kind.audio.beats`, and returns them.
    pub fn detect_beats(&self, clip_id: ClipId, sensitivity: f32) -> Result<BeatResult> {
        let (_, _, dur, pcm) = self.clip_audio_pcm(clip_id)?;
        let res = cl_audio::beats::detect(&pcm, sensitivity);
        let onsets: Vec<i64> = res.onsets.into_iter().filter(|t| *t >= Time::ZERO && *t <= dur).map(|t| t.0).collect();
        let patch = serde_json::json!({ "kind": { "audio": { "beats": onsets } } });
        let r = self.apply_command(&Command::SetClipProps { id: clip_id, patch })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(BeatResult { onsets, bpm: res.bpm })
    }

    /// Starts capturing microphone audio for voiceover recording.
    pub fn start_recording(&self) -> Result<()> {
        let input = lock(&self.settings)?.audio.input_device.clone();
        let mut g = lock(&self.recorder)?;
        if g.is_some() {
            return Err(AppError::Busy);
        }
        *g = Some(VoiceRecorder::start(input.as_deref())?);
        Ok(())
    }

    /// Stops voiceover recording, saves the WAV into `<project>/recordings/`,
    /// imports it and inserts an audio clip at `at`.
    pub fn stop_recording(self: &Arc<Self>, at: Time) -> Result<Option<ClipId>> {
        let rec = lock(&self.recorder)?.take();
        let Some(rec) = rec else { return Ok(None) };
        let pid = self.project_arc()?.id;
        let dir = lock(&self.store)?.dir(pid).join("recordings");
        let path = dir.join(format!("voiceover_{}.wav", now_ms()));
        let (saved, dur) = rec.stop(path)?;
        if dur <= Time::ZERO {
            let _ = std::fs::remove_file(&saved);
            return Ok(None);
        }
        let asset = asset_for(&saved)?;
        let clip = Clip::from_media(&asset, at.max(Time::ZERO));
        let clip_id = clip.id;
        let r1 = self.apply_command(&Command::ImportMedia { assets: vec![asset] })?;
        self.sink.emit(AppEvent::ProjectPatch(r1));
        let r2 = self.apply_command(&Command::InsertClips {
            at: at.max(Time::ZERO),
            track: TrackTarget::Auto,
            clips: vec![clip],
        })?;
        self.sink.emit(AppEvent::ProjectPatch(r2));
        Ok(Some(clip_id))
    }

    // ------------------------------------------------------------ relink, extract, custom assets, captions, cache

    /// Relinks a missing media asset to a new file on disk.
    pub fn relink_media(&self, id: MediaId, path: &Path) -> Result<MediaAsset> {
        let probed = asset_for(path)?;
        let mut cur = self.media(id)?;
        cur.path.clone_from(&probed.path);
        cur.info = probed.info;
        cur.content_hash.clone_from(&probed.content_hash);
        cur.status = MediaStatus::Ok;
        let r = self.apply_command(&Command::UpdateMedia { asset: cur.clone() })?;
        self.sink.emit(AppEvent::MediaUpdated(cur.clone()));
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(cur)
    }

    /// Searches `folder` recursively for files matching missing project media.
    pub fn find_relink_candidates(&self, folder: &Path) -> Result<Vec<RelinkCandidate>> {
        let p = self.project_arc()?;
        let mut out = Vec::new();
        for asset in p.media.values() {
            if (asset.status == MediaStatus::Missing || !Path::new(&asset.path).exists())
                && let Some(hit) = cl_project_io::relink::find_candidate(folder, &asset.name, None, 6)
            {
                out.push(RelinkCandidate { id: asset.id, path: hit.display().to_string() });
            }
        }
        Ok(out)
    }

    /// Extracts audio from an imported video asset (or arbitrary video path) to a
    /// WAV file in the project directory and imports it as an audio asset.
    pub fn extract_audio(&self, media_id: MediaId) -> Result<MediaAsset> {
        let src = self.media(media_id)?;
        let pid = self.project_arc()?.id;
        let dir = lock(&self.store)?.dir(pid).join("extracted");
        let stem =
            Path::new(&src.name).file_stem().map_or_else(|| "audio".to_owned(), |s| s.to_string_lossy().into_owned());
        let dst = dir.join(format!("{stem}_{}.wav", now_ms()));
        cl_media::audio::extract_audio_to_wav(Path::new(&src.path), &dst)?;
        let asset = asset_for(&dst)?;
        let r = self.apply_command(&Command::ImportMedia { assets: vec![asset.clone()] })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(asset)
    }

    /// Validates and imports a custom `.cube` 3D LUT into user data, registering
    /// it immediately on the active engine.
    pub fn import_lut(&self, path: &Path) -> Result<CustomAsset> {
        let text = std::fs::read_to_string(path).map_err(|e| AppError::NotFound(format!("{}: {e}", path.display())))?;
        let lut =
            cl_render::lut::parse_cube(&text).map_err(|e| AppError::Internal(format!("Invalid .cube LUT: {e}")))?;
        let stem = path.file_stem().map_or_else(|| "custom".to_owned(), |s| s.to_string_lossy().into_owned());
        let slug: String =
            stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
        let dir = self.paths.data_dir.join("luts");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let dst = dir.join(format!("{slug}.cube"));
        std::fs::write(&dst, &text).map_err(|e| AppError::Internal(e.to_string()))?;
        let id = format!("custom:{slug}");
        if let Some(e) = self.engine.try_get() {
            e.services.media.register_lut(&id, lut);
        }
        Ok(CustomAsset { id, name: stem, category: "Imported".into(), path: dst.display().to_string() })
    }

    pub fn list_custom_luts(&self) -> Vec<CustomAsset> {
        let dir = self.paths.data_dir.join("luts");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cube"))
                && let Some(stem) = p.file_stem().and_then(|s| s.to_str())
            {
                out.push(CustomAsset {
                    id: format!("custom:{stem}"),
                    name: stem.replace('_', " "),
                    category: "Imported".into(),
                    path: p.display().to_string(),
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Imports user image/animated stickers into `$XDG_DATA_HOME/flickline/stickers/`.
    pub fn import_sticker(&self, paths: &[PathBuf]) -> Result<Vec<CustomAsset>> {
        let dir = self.paths.data_dir.join("stickers");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let mut out = Vec::new();
        for p in paths {
            let ext = p.extension().map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
            if !matches!(ext.as_str(), "png" | "svg" | "gif" | "webp" | "jpg" | "jpeg" | "apng") {
                continue;
            }
            let stem = p.file_stem().map_or_else(|| "sticker".to_owned(), |s| s.to_string_lossy().into_owned());
            let slug: String =
                stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
            let filename = format!("{slug}.{ext}");
            let dst = dir.join(&filename);
            std::fs::copy(p, &dst).map_err(|e| AppError::Internal(e.to_string()))?;
            out.push(CustomAsset {
                id: format!("sticker:{filename}"),
                name: stem,
                category: "Imported".into(),
                path: format!("sticker/{filename}"),
            });
        }
        Ok(out)
    }

    pub fn list_custom_stickers(&self) -> Vec<CustomAsset> {
        let dir = self.paths.data_dir.join("stickers");
        let Ok(rd) = std::fs::read_dir(&dir) else { return Vec::new() };
        let mut out = Vec::new();
        for entry in rd.flatten() {
            let p = entry.path();
            if let (Some(fname), Some(stem)) =
                (p.file_name().and_then(|s| s.to_str()), p.file_stem().and_then(|s| s.to_str()))
            {
                out.push(CustomAsset {
                    id: format!("sticker:{fname}"),
                    name: stem.replace('_', " "),
                    category: "Imported".into(),
                    path: format!("sticker/{fname}"),
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    /// Exports captions on `track_id` (or all caption tracks if `None`) to SRT/VTT/LRC.
    pub fn export_captions(&self, track_id: Option<TrackId>, format: &str, path: &Path) -> Result<String> {
        let p = self.project_arc()?;
        let fmt = CaptionFormat::from_extension(format).unwrap_or(CaptionFormat::Srt);
        let mut cues = Vec::new();
        for tr in &p.timeline.tracks {
            if let Some(tid) = track_id
                && tr.id != tid
            {
                continue;
            }
            for c in &tr.clips {
                if let ClipKind::Caption(cap) = &c.kind {
                    cues.push(Cue { start: c.start, end: c.start + c.duration, text: cap.text.clone() });
                }
            }
        }
        cues.sort_by_key(|c| c.start);
        let content = cl_project_io::captions::write(&cues, fmt);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| AppError::Internal(e.to_string()))?;
        }
        std::fs::write(path, content).map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(path.display().to_string())
    }

    /// Total bytes stored in the derived cache directory.
    pub fn cache_size_bytes(&self) -> u64 {
        dir_size(&self.derived_root())
    }

    /// Clears derived caches (`thumbs`, `waveforms`, `proxies`), returning bytes freed.
    pub fn clear_cache(&self) -> Result<u64> {
        let root = self.derived_root();
        let before = dir_size(&root);
        for sub in ["thumbs", "waveforms", "proxies"] {
            let p = root.join(sub);
            if p.exists() {
                std::fs::remove_dir_all(&p).map_err(|e| AppError::Internal(e.to_string()))?;
            }
        }
        Ok(before)
    }

    /// Saves a project cover image from a timeline frame or an image file.
    pub fn set_cover(&self, frame_time: Option<Time>, image_path: Option<&Path>) -> Result<String> {
        let p = self.project_arc()?;
        let dir = lock(&self.store)?.dir(p.id);
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let cover_path = dir.join("cover.png");
        let _ = std::fs::remove_file(dir.join("cover.jpg"));
        let _ = std::fs::remove_file(dir.join("cover.webp"));
        if let Some(img) = image_path {
            std::fs::copy(img, &cover_path).map_err(|e| AppError::Internal(e.to_string()))?;
            let asset = asset_for(img)?;
            let media_id = asset.id;
            let r1 = self.apply_command(&Command::ImportMedia { assets: vec![asset] })?;
            self.sink.emit(AppEvent::ProjectPatch(r1));
            let mut settings = p.settings.clone();
            settings.cover = Some(cl_model::CoverSpec::Image { media: media_id });
            let r2 = self.apply_command(&Command::SetProjectSettings { settings })?;
            self.sink.emit(AppEvent::ProjectPatch(r2));
        } else {
            let t = frame_time.unwrap_or_else(|| self.playhead());
            let e = self.engine()?;
            let mut renderer =
                e.services.renderer.lock().map_err(|_| AppError::Internal("renderer poisoned".into()))?;
            cl_export::export_frame(&p, t, &cover_path, &mut renderer, e.services.media.as_ref(), Some(640))?;
            let mut settings = p.settings.clone();
            settings.cover = Some(cl_model::CoverSpec::Frame { time: t });
            let r = self.apply_command(&Command::SetProjectSettings { settings })?;
            self.sink.emit(AppEvent::ProjectPatch(r));
        }
        Ok(cover_path.display().to_string())
    }

    fn tick_meters(&self) {
        if let Ok(g) = self.recorder.lock()
            && let Some(rec) = g.as_ref()
        {
            let pk = rec.peak();
            self.sink.emit(AppEvent::AudioMeters(MeterLevels {
                peak_l: pk,
                peak_r: pk,
                rms_l: pk * 0.7,
                rms_r: pk * 0.7,
            }));
            return;
        }
        let playing = self.transport.lock().is_ok_and(|t| t.playing);
        if playing && let Some(e) = self.engine.try_get() {
            self.sink.emit(AppEvent::AudioMeters(e.audio.meters()));
        }
    }

    // ------------------------------------------------------------ settings

    pub fn settings(&self) -> Result<AppSettings> {
        Ok(lock(&self.settings)?.clone())
    }

    pub fn set_settings(&self, s: AppSettings) -> Result<()> {
        cl_project_io::settings::save_settings(&self.paths.config_dir, &s)?;
        if let Some(e) = self.engine.try_get() {
            e.audio.set_scrub_enabled(s.audio.scrub_audio);
            e.services.media.set_hwaccel(s.performance.hw_decode);
        }
        *lock(&self.settings)? = s;
        Ok(())
    }

    pub fn keymap(&self) -> Result<Keymap> {
        Ok(lock(&self.keymap)?.clone())
    }

    pub fn set_keymap(&self, k: Keymap) -> Result<()> {
        cl_project_io::settings::save_keymap(&self.paths.config_dir, &k)?;
        *lock(&self.keymap)? = k;
        Ok(())
    }

    /// Blocks until the GPU engine is ready (tests, CLI). Returns its error.
    pub fn wait_engine(&self) -> Result<()> {
        self.engine().map(|_| ())
    }

    /// Saves and releases everything (window close).
    pub fn shutdown(&self) {
        self.cancel_export();
        if let Err(e) = self.close_project() {
            tracing::warn!(%e, "saving on shutdown failed");
        }
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.ticker.lock().ok().and_then(|mut t| t.take()) {
            let _ = h.join();
        }
    }
}

fn is_visual_only(cmd: &Command) -> bool {
    const VISUAL_KIND_KEYS: &[&str] = &[
        "visual",
        "content",
        "style",
        "animation",
        "stickerId",
        "effect",
        "filter",
        "adjustment",
        "effects",
        "mask",
        "chromaKey",
        "cutout",
        "blend",
    ];
    match cmd {
        Command::SetClipProps { patch, .. } => {
            let Some(obj) = patch.as_object() else { return false };
            if obj.is_empty() {
                return true;
            }
            for (k, v) in obj {
                match k.as_str() {
                    "name" => {}
                    "kind" => {
                        let Some(kind_obj) = v.as_object() else { return false };
                        if !kind_obj.keys().all(|kk| VISUAL_KIND_KEYS.contains(&kk.as_str())) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            true
        }
        Command::InsertClips { clips, .. } => clips.iter().all(|c| {
            matches!(
                c.kind,
                ClipKind::Effect(_)
                    | ClipKind::Filter(_)
                    | ClipKind::Adjustment(_)
                    | ClipKind::Text(_)
                    | ClipKind::Sticker(_)
                    | ClipKind::Caption(_)
            )
        }),
        Command::SetTransition { .. } | Command::ApplyTransitionToAll { .. } => true,
        Command::SetKeyframe { path, .. }
        | Command::RemoveKeyframe { path, .. }
        | Command::MoveKeyframe { path, .. }
        | Command::SetKeyframeInterp { path, .. }
        | Command::ClearKeyframes { path, .. } => {
            !path.starts_with("audio.")
                && !path.starts_with("speed.")
                && !path.contains(".audio.")
                && !path.contains(".speed.")
        }
        _ => false,
    }
}

fn dir_size(path: &Path) -> u64 {
    let Ok(rd) = std::fs::read_dir(path) else { return 0 };
    let mut sum = 0u64;
    for entry in rd.flatten() {
        let p = entry.path();
        if p.is_dir() {
            sum = sum.saturating_add(dir_size(&p));
        } else if let Ok(m) = entry.metadata() {
            sum = sum.saturating_add(m.len());
        }
    }
    sum
}

fn ticker(app: &Weak<App>, stop: &AtomicBool) {
    let mut last_autosave_check = Instant::now();
    let mut last_meters = Instant::now();
    while !stop.load(Ordering::Acquire) {
        std::thread::sleep(TICK);
        let Some(app) = app.upgrade() else { return };
        app.tick_playback();
        if last_meters.elapsed() >= METERS_EVERY {
            last_meters = Instant::now();
            app.tick_meters();
        }
        if last_autosave_check.elapsed() >= Duration::from_millis(250) {
            last_autosave_check = Instant::now();
            if let Err(e) = app.autosave_now(false) {
                tracing::warn!(%e, "autosave failed");
            }
        }
    }
}

/// How the angles of a new multicam clip are lined up.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MulticamSync {
    /// Match the recorded sound (cross-correlation).
    Audio,
    /// Keep the clips' current timeline alignment.
    Timeline,
    /// Line up the first frames.
    Start,
}

/// Input of [`App::create_multicam`].
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MulticamRequest {
    #[serde(default)]
    pub clips: Vec<ClipId>,
    #[serde(default)]
    pub media: Vec<MediaId>,
    pub sync: MulticamSync,
    #[serde(default)]
    pub audio_angle: Option<u32>,
    #[serde(default)]
    pub name: Option<String>,
}

/// Writes a file atomically (temp file + rename).
fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| AppError::Internal(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| AppError::Internal(e.to_string()))
}

fn preview_is_none(m: &Mutex<Option<Arc<Project>>>) -> bool {
    m.lock().is_ok_and(|g| g.is_none())
}
