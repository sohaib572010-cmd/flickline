//! The application core. See the crate docs.

use crate::engine::EngineCell;
use crate::exports::{ExportAction, ExportJob, Exports};
use crate::jobs::Jobs;
use crate::media::{Derived, MediaResource, SHEET_THUMBS, asset_for, filmstrip_level, thumb_width};
use crate::{AppError, AppEvent, EventSink, Result};
use cl_audio::record::VoiceRecorder;
use cl_core::{ClipId, MediaId, ProjectId, Time, TimeRange, TrackId};
use cl_engine::{FramePacket, MeterLevels, PlaybackStats};
use cl_export::ExportSettings;
use cl_model::eval::FrameEval;
use cl_model::{
    ApplyResult, Clip, ClipKind, Command, Editor, LiveReply, LiveSession, MediaAsset, MediaKind, MediaStatus, Project,
    ProjectSnapshot, TrackTarget,
};
use cl_project_io::autosave::AutosaveScheduler;
use cl_project_io::captions::{CaptionFormat, Captions};
use cl_project_io::settings::{AppSettings, Keymap};
use cl_project_io::{ProjectMeta, ProjectStore, paths};
use cl_render::Quality;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::{Duration, Instant};

/// Ticker period: loop/end detection, autosave, meters and clock sync.
const TICK: Duration = Duration::from_millis(15);
/// `clock_sync` period during playback (PLAN §12: every 250 ms).
const SYNC_EVERY: Duration = Duration::from_millis(250);
/// `audio_meters` period during playback/recording (PLAN §11: ~30 Hz).
const METERS_EVERY: Duration = Duration::from_millis(33);

/// Deleted projects can be restored for 30 days.
const TRASH_KEEP_MS: u64 = 30 * 24 * 3600 * 1000;

/// Folder of voice recordings inside a project.
const RECORDINGS: &str = "recordings";

/// The microphone and where the running take belongs.
#[derive(Debug)]
struct Voice {
    mic: VoiceRecorder,
    /// Playhead when the take was started.
    at: Time,
    /// Part of the take from before that, once it is known.
    lead: Option<Time>,
}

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

/// Folders shown in the UI.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AppFolders {
    pub exports: String,
    pub projects: String,
    pub cache: String,
    pub data: String,
    pub logs: String,
}

/// Where an export would be written, checked before it starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportTarget {
    pub path: String,
    pub folder: String,
    /// A file with this name already exists.
    pub exists: bool,
    /// The same name with a number added, free to use.
    pub free_name: String,
}

/// How a still frame is saved.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct StillOptions {
    /// Empty = the exports folder.
    pub folder: String,
    pub format: cl_export::ImageFormat,
    /// Pixels; none = as wide as the canvas.
    pub width: Option<u32>,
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

pub(crate) struct Session {
    editor: Editor,
    autosave: AutosaveScheduler,
    /// The running gesture. Only the preview sees it: saving, export and
    /// evaluation use the committed project.
    live: Option<LiveSession>,
    /// Gestures up to this id are over; their late updates are ignored.
    last_closed_live: u32,
    /// The running gesture changes what is heard.
    live_audio: bool,
}

impl Session {
    fn new(project: Project, autosave: AutosaveScheduler) -> Self {
        Self { editor: Editor::new(project), autosave, live: None, last_closed_live: 0, live_audio: false }
    }

    pub(crate) fn id(&self) -> ProjectId {
        self.editor.project().id
    }

    /// What the preview shows, and the gesture step it belongs to (0 = none).
    fn view(&self) -> (Arc<Project>, u32) {
        self.live.as_ref().map_or_else(|| (self.editor.view(), 0), |l| (l.view().clone(), l.last_seq()))
    }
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

/// The application core. Create with [`App::new`]; share the `Arc`.
pub struct App {
    safe: bool,
    paths: AppPaths,
    pub(crate) store: Mutex<ProjectStore>,
    pub(crate) sink: Arc<dyn EventSink>,
    settings: Mutex<AppSettings>,
    keymap: Mutex<Keymap>,
    pub(crate) session: Mutex<Option<Session>>,
    /// Held while the current state is read and handed to the engine, so two
    /// threads can never deliver an older state after a newer one.
    publish_order: Mutex<()>,
    /// What the window was last told about drawn parts.
    pub(crate) rendered_told: Mutex<Vec<crate::rendered::RenderedRange>>,
    /// Active source-preview project (when previewing a media-bin item).
    source_preview: Mutex<Option<Arc<Project>>>,
    /// Timeline playhead saved when entering source preview, restored on exit.
    saved_timeline_playhead: Mutex<Option<Time>>,
    pub(crate) engine: Arc<EngineCell>,
    derived: Arc<Derived>,
    transport: Mutex<Transport>,
    recorder: Mutex<Option<Voice>>,
    pub(crate) jobs: Jobs,
    exports: Arc<Exports>,
    stop: Arc<AtomicBool>,
    ticker: Mutex<Option<std::thread::JoinHandle<()>>>,
    engine_init: Mutex<Option<std::thread::JoinHandle<()>>>,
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

pub(crate) fn lock<T>(m: &Mutex<T>) -> Result<MutexGuard<'_, T>> {
    m.lock().map_err(|_| AppError::Internal("state lock poisoned".into()))
}

fn now_ms() -> u64 {
    cl_project_io::store::now_ms()
}

impl App {
    /// Loads settings, starts engine initialisation in the background and the
    /// ticker thread. `gpu` = false skips the engine (headless tests, CLI).
    pub fn new(paths: AppPaths, sink: Arc<dyn EventSink>, gpu: bool) -> Arc<Self> {
        Self::start(paths, sink, gpu, false)
    }

    /// `safe` ignores the stored settings, apart from where projects are, and
    /// keeps away from graphics drivers.
    pub fn start(paths: AppPaths, sink: Arc<dyn EventSink>, gpu: bool, safe: bool) -> Arc<Self> {
        let mut settings = cl_project_io::settings::load_settings(&paths.config_dir).unwrap_or_else(|e| {
            tracing::warn!(%e, "settings unreadable, using defaults");
            AppSettings::default()
        });
        if safe {
            let general = std::mem::take(&mut settings.general);
            settings = AppSettings { general, ..crate::diag::safe_settings() };
        }
        let keymap = cl_project_io::settings::load_keymap(&paths.config_dir).unwrap_or_default();
        let root = settings.general.projects_root.as_ref().map_or_else(|| paths.projects_root.clone(), PathBuf::from);
        let cache_root = settings.performance.cache_dir.as_ref().map_or_else(|| paths.cache_dir.clone(), PathBuf::from);
        let engine = Arc::new(EngineCell::default());
        let init_settings = settings.clone();
        // User-imported fonts live in <data>/fonts and load with the system fonts.
        cl_render::text::add_user_font_dir(&paths.data_dir.join("fonts"));
        let exports = Exports::new(&paths.data_dir, sink.clone(), engine.clone());
        let app = Arc::new(Self {
            store: Mutex::new(ProjectStore::new(root)),
            sink,
            settings: Mutex::new(settings),
            keymap: Mutex::new(keymap),
            session: Mutex::new(None),
            publish_order: Mutex::new(()),
            rendered_told: Mutex::default(),
            source_preview: Mutex::new(None),
            saved_timeline_playhead: Mutex::new(None),
            engine: engine.clone(),
            derived: Arc::new(Derived::new(cache_root)),
            transport: Mutex::new(Transport::default()),
            recorder: Mutex::new(None),
            jobs: Jobs::default(),
            exports,
            stop: Arc::new(AtomicBool::new(false)),
            ticker: Mutex::new(None),
            engine_init: Mutex::new(None),
            fx_thumb_lock: Mutex::new(()),
            multicam_view: AtomicBool::new(false),
            safe,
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
                        let snap =
                            preview.or_else(|| a.session.lock().ok().and_then(|g| g.as_ref().map(|s| s.view().0)));
                        if let Some(p) = snap {
                            e.set_project(&p);
                            a.load_rendered(&p);
                            let pos = a.playhead();
                            e.playback.seek(pos, false);
                        }
                    }
                });
            });
            match spawned {
                Ok(h) => {
                    if let Ok(mut g) = app.engine_init.lock() {
                        *g = Some(h);
                    }
                }
                Err(err) => tracing::error!(%err, "could not start the engine thread"),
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

    pub fn safe_mode(&self) -> bool {
        self.safe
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
            let whole = from.file_name().is_some_and(|n| n == "project.json");
            self.sink.emit(AppEvent::ErrorToast(
                if whole {
                    "Flickline was not closed properly last time. Your project is as it was last saved."
                } else {
                    "Your project was restored from its latest automatic backup."
                }
                .into(),
            ));
        }
        let mut project = opened.project;
        for asset in project.media.values_mut() {
            let there = Path::new(&asset.path).exists();
            asset.status = if there { MediaStatus::Ok } else { MediaStatus::Missing };
        }
        let autosave = autosave_for(&self.settings()?);
        *lock(&self.source_preview)? = None;
        *lock(&self.saved_timeline_playhead)? = None;
        *lock(&self.session)? = Some(Session::new(project.clone(), autosave));
        *lock(&self.transport)? = Transport::default();
        self.publish();
        self.load_rendered(&project);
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
                ClipKind::Text(_)
                | ClipKind::Sticker(_)
                | ClipKind::Shape(_)
                | ClipKind::Compound(_)
                | ClipKind::Caption(_) => true,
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
        // The open project is renamed through the editor: the history, unsaved
        // edits and the UI's revision all stay intact.
        if lock(&self.session)?.as_ref().is_some_and(|s| s.editor.project().id == id) {
            let r = self.apply_command(&Command::RenameProject { name: name.to_owned() })?;
            self.sink.emit(AppEvent::ProjectPatch(r));
            return Ok(());
        }
        Ok(lock(&self.store)?.rename(id, name)?)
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

    /// Deleted projects that can still be restored.
    pub fn list_trash(&self) -> Result<Vec<cl_project_io::store::TrashedProject>> {
        Ok(lock(&self.store)?.trash())
    }

    pub fn restore_project(&self, key: &str) -> Result<ProjectId> {
        Ok(lock(&self.store)?.restore(key)?)
    }

    /// Permanently deletes one trashed project, or all of them (`None`).
    pub fn empty_trash(&self, key: Option<&str>) -> Result<()> {
        let store = lock(&self.store)?;
        match key {
            Some(k) => store.purge(k)?,
            None => {
                store.purge_older_than(0);
            }
        }
        Ok(())
    }

    pub fn folders(&self) -> Result<AppFolders> {
        let show = |p: &Path| p.display().to_string();
        Ok(AppFolders {
            exports: show(&self.paths.exports_dir),
            projects: show(lock(&self.store)?.root()),
            cache: show(&self.derived_root()),
            data: show(&self.paths.data_dir),
            logs: show(&paths::state_dir()),
        })
    }

    /// The committed project, shared.
    pub fn snapshot(&self) -> Result<Arc<Project>> {
        self.project_arc()
    }

    /// The committed project with its revision and undo labels.
    pub fn full_snapshot(&self) -> Result<ProjectSnapshot> {
        lock(&self.session)?.as_ref().map(|s| s.editor.full_snapshot()).ok_or(AppError::NoProject)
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
            if let Some(l) = &mut s.live {
                l.rebase(s.editor.view());
            }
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

    /// One step of a running gesture: `commands` describe the whole gesture
    /// relative to the committed project, which does not change. The first
    /// step with a new id opens the gesture. `preview` shows another moment
    /// than the playhead while the gesture runs (e.g. a trimmed edge).
    pub fn live_update(
        &self,
        id: u32,
        seq: u32,
        commands: Vec<Command>,
        want_layout: bool,
        preview: Option<Time>,
    ) -> Result<LiveReply> {
        let audio = commands.iter().any(|c| !is_visual_only(c));
        let mut reply = LiveReply { seq, ..LiveReply::default() };
        {
            let mut g = lock(&self.session)?;
            let s = g.as_mut().ok_or(AppError::NoProject)?;
            let current = s.live.as_ref().map_or(0, |l| l.id);
            if id <= s.last_closed_live || id < current {
                reply.superseded = true;
                return Ok(reply);
            }
            if id != current {
                s.last_closed_live = s.last_closed_live.max(current);
                s.live = Some(LiveSession::new(id, s.editor.view()));
                s.live_audio = false;
            }
            let Some(live) = s.live.as_mut() else { return Ok(reply) };
            match live.update(seq, commands, want_layout) {
                Ok(Some(l)) => reply.layout = want_layout.then_some(l),
                Ok(None) => {
                    reply.superseded = true;
                    return Ok(reply);
                }
                Err(e) => {
                    reply.error = Some(e.to_string());
                    return Ok(reply);
                }
            }
            s.live_audio |= audio;
        }
        self.publish_live(audio, preview);
        Ok(reply)
    }

    /// Ends a gesture and applies it as one edit with one undo step. If it
    /// changed nothing, the revision stays the same.
    pub fn live_commit(&self, id: u32, label: &str, commands: Vec<Command>) -> Result<ApplyResult> {
        let visual = commands.iter().all(is_visual_only);
        let (r, audio) = {
            let mut g = lock(&self.session)?;
            let s = g.as_mut().ok_or(AppError::NoProject)?;
            let audio = s.live_audio || !visual;
            close_live(s, id);
            let before = s.editor.rev();
            let r = s.editor.commit_gesture(label.to_owned(), commands);
            if s.editor.rev() != before {
                s.autosave.on_commit(now_ms());
            }
            (r, audio)
        };
        // Also after an error: the preview must drop the gesture.
        self.publish_inner(audio);
        Ok(r?)
    }

    /// Drops a gesture without a trace.
    pub fn live_cancel(&self, id: u32) -> Result<()> {
        let audio = {
            let mut g = lock(&self.session)?;
            let Some(s) = g.as_mut() else { return Ok(()) };
            let audio = s.live_audio;
            if !close_live(s, id) {
                return Ok(());
            }
            audio
        };
        self.publish_inner(audio);
        Ok(())
    }

    /// Shows the frame at `t` without moving the playhead; `None` returns to it.
    pub fn preview_at(&self, t: Option<Time>) {
        if let Some(e) = self.engine.try_get() {
            e.playback.preview_at(t);
        }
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

    /// The steps that can be undone and redone.
    pub fn history(&self) -> Result<cl_model::History> {
        Ok(lock(&self.session)?.as_ref().ok_or(AppError::NoProject)?.editor.history())
    }

    pub fn history_jump(&self, applied: u32) -> Result<ApplyResult> {
        self.edit(|e| e.history_jump(applied))
    }

    /// Pushes the current snapshot (or active source preview) to the engine.
    fn publish(&self) {
        self.publish_inner(true);
    }

    fn publish_inner(&self, audio: bool) {
        let Ok(_order) = self.publish_order.lock() else { return };
        let preview = self.source_preview.lock().ok().and_then(|g| g.clone());
        let in_source = preview.is_some();
        let snap =
            preview.map(|p| (p, 0)).or_else(|| self.session.lock().ok().and_then(|g| g.as_ref().map(Session::view)));
        let (Some((p, live_seq)), Some(e)) = (snap, self.engine.try_get()) else { return };
        // Media paths first: neither thread may see a clip whose file is unknown.
        e.services.sync_project(&p);
        if audio {
            e.audio.set_project(p.clone());
            if let Ok(t) = self.transport.lock()
                && !t.playing
            {
                e.audio.cue(t.playhead);
            }
        }
        // Angle viewer: picture from the multiview grid, sound from the edit.
        let multiview = !in_source && self.multicam_view.load(Ordering::Acquire);
        if live_seq == 0 && !in_source {
            self.tell_rendered(&p, false);
        }
        let picture = if multiview { Arc::new(cl_model::multicam::multiview(&p)) } else { p };
        e.playback.set_project(picture, live_seq);
    }

    /// Like [`Self::publish_inner`] for a gesture step. Sound follows at once
    /// while playing; when paused it is prepared after the gesture.
    fn publish_live(&self, audio: bool, preview: Option<Time>) {
        if let Some(e) = self.engine.try_get() {
            e.playback.preview_at(preview);
        }
        let playing = self.transport.lock().is_ok_and(|t| t.playing);
        self.publish_inner(audio && playing);
    }

    fn active_project_arc(&self) -> Result<Arc<Project>> {
        if let Some(p) = lock(&self.source_preview)?.clone() {
            return Ok(p);
        }
        self.project_arc()
    }

    /// The committed project with the timeline that is open in the editor:
    /// its own, or the one inside a compound clip.
    pub(crate) fn project_arc(&self) -> Result<Arc<Project>> {
        lock(&self.session)?.as_ref().map(|s| s.editor.view()).ok_or(AppError::NoProject)
    }

    /// The committed project as it is saved and exported.
    pub(crate) fn whole_project(&self) -> Result<Arc<Project>> {
        lock(&self.session)?.as_ref().map(|s| s.editor.snapshot()).ok_or(AppError::NoProject)
    }

    /// Whether the timeline inside a compound clip is open.
    pub(crate) fn in_compound(&self) -> bool {
        self.session.lock().is_ok_and(|g| g.as_ref().is_some_and(|s| !s.editor.scope().is_empty()))
    }

    /// Opens the timeline inside a compound clip (`path` from the outermost
    /// one), or the project's own again with an empty path. Editing, preview
    /// and playback work on it from then on; the playhead keeps its place.
    pub fn open_scope(&self, path: &[ClipId]) -> Result<ProjectSnapshot> {
        if lock(&self.source_preview)?.is_some() {
            self.source_preview(None)?;
        }
        self.pause();
        let from = self.playhead();
        let (snapshot, at) = {
            let mut g = lock(&self.session)?;
            let s = g.as_mut().ok_or(AppError::NoProject)?;
            let at = s.editor.open_scope(path, from)?;
            if let Some(l) = s.live.take() {
                s.last_closed_live = s.last_closed_live.max(l.id);
                s.live_audio = false;
            }
            (s.editor.full_snapshot(), at.floor_to_frame(s.editor.project().settings.fps))
        };
        {
            let mut t = lock(&self.transport)?;
            *t = Transport { playhead: at, ..Transport::default() };
            self.emit_sync(&mut t);
        }
        self.publish();
        if let Some(e) = self.engine.try_get() {
            e.playback.seek(at, false);
        }
        Ok(snapshot)
    }

    /// Evaluated layers at `t` (player gizmo overlays, PLAN §13).
    pub fn evaluate_frame(&self, t: Time) -> Result<FrameEval> {
        let p = self.project_arc()?;
        Ok(cl_model::eval::evaluate(&p, t))
    }

    // ------------------------------------------------------------ media

    /// Resolves `asset://sfx/<file>` URIs by materializing the bundled CC0 WAV
    /// into `<data_dir>/sfx/<file>` so projects and FFmpeg always see a stable file.
    pub(crate) fn resolve_asset_import(&self, raw: &Path) -> Result<Option<PathBuf>> {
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

    /// Size, lines and caret positions of a text layer in canvas pixels.
    pub fn text_layout(
        &self,
        source: &cl_model::TextSource,
        canvas_w: u32,
        canvas_h: u32,
    ) -> cl_render::text::TextLayout {
        let canvas = (canvas_w.max(1) as f32, canvas_h.max(1) as f32);
        cl_render::text::layout(&cl_render::text::TextInput::of(source, canvas))
    }

    /// Pixel size of a sticker's picture (its shape on the canvas).
    pub fn sticker_size(&self, id: &str) -> Result<Option<(u32, u32)>> {
        if let Some(glyph) = id.strip_prefix("builtin:") {
            return Ok(cl_render::text::glyph_sticker_size(glyph));
        }
        let e = self.engine()?;
        let frame = cl_render::FrameProvider::sticker(&*e.services.media, id, Time::ZERO, 1024);
        Ok(frame.map(|f| (f.width, f.height)))
    }

    pub(crate) fn media(&self, id: MediaId) -> Result<MediaAsset> {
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
            // Small render of the open project for dialogs (`frame/<flicks>/<width>`).
            ["frame", time, width] => {
                let t = Time(time.parse().map_err(|_| AppError::NotFound(path.to_owned()))?);
                Ok(MediaResource { bytes: self.preview_frame(t, num(width)? as u32)?, mime: "image/png" })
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
            ["wave", m] => self.derived.waveform(&self.media(id(m)?)?),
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

    pub(crate) fn store_dir(&self, id: ProjectId) -> Result<PathBuf> {
        Ok(lock(&self.store)?.dir(id))
    }

    pub(crate) fn derived_root(&self) -> PathBuf {
        self.settings
            .lock()
            .ok()
            .and_then(|s| s.performance.cache_dir.clone())
            .map_or_else(|| self.paths.cache_dir.clone(), PathBuf::from)
    }

    // ------------------------------------------------------------ playback

    pub(crate) fn engine(&self) -> Result<Arc<crate::engine::Engine>> {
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
                    &Command::InsertClips {
                        at: Time::ZERO,
                        track: TrackTarget::Auto,
                        clips: vec![clip],
                        mode: Default::default(),
                    },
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

    /// Left of `x` (0 to 1) the player shows the picture without colour changes.
    pub fn set_compare(&self, x: Option<f32>) -> Result<()> {
        self.engine()?.playback.compare(x);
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
            (s.editor.snapshot(), s.editor.rev())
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

    /// Checks the folder and resolves `~`; an empty folder means the default one.
    fn export_folder(&self, folder: &str) -> Result<PathBuf> {
        if folder.trim().is_empty() {
            return Ok(self.paths.exports_dir.clone());
        }
        let p = paths::expand_home(folder);
        if p.is_absolute() { Ok(p) } else { Err(AppError::RelativeFolder(folder.trim().to_owned())) }
    }

    fn resolved_export(&self, s: &ExportSettings) -> Result<ExportSettings> {
        Ok(ExportSettings { folder: self.export_folder(&s.folder)?.display().to_string(), ..s.clone() })
    }

    /// Where these settings would write, and whether that file exists already.
    pub fn export_target(&self, s: &ExportSettings) -> Result<ExportTarget> {
        let s = self.resolved_export(s)?;
        let path = cl_export::output_file(&s).ok_or(cl_export::ExportError::Empty)?;
        let base = cl_core::sanitize_file_name(&s.name, "export");
        let mut free = s.clone();
        let mut n = 1;
        while cl_export::output_file(&free).is_some_and(|p| p.exists()) {
            n += 1;
            free.name = format!("{base} ({n})");
        }
        Ok(ExportTarget {
            exists: path.exists(),
            path: path.display().to_string(),
            folder: s.folder,
            free_name: if n == 1 { base } else { free.name },
        })
    }

    pub fn estimate_export(&self, s: &ExportSettings) -> Result<u64> {
        let p = self.whole_project()?;
        let range = s.range.map_or(p.duration(), |r| r.duration);
        Ok(cl_export::estimate_bytes(s, (p.settings.canvas.width, p.settings.canvas.height), range))
    }

    /// Puts an export of the project as it is now into the queue.
    pub fn enqueue_export(&self, s: &ExportSettings) -> Result<ExportJob> {
        let s = self.resolved_export(s)?;
        let p = self.whole_project()?;
        let missing = crate::exports::missing_media(&p);
        if !missing.is_empty() {
            return Err(AppError::Invalid(format!("these files are missing: {}", missing.join(", "))));
        }
        let prefs = self.settings()?;
        self.exports.add(&p, s, &prefs)
    }

    pub fn export_jobs(&self) -> Result<Vec<ExportJob>> {
        self.exports.jobs()
    }

    pub fn export_action(&self, id: &str, action: ExportAction) -> Result<()> {
        let prefs = self.settings()?;
        self.exports.act(id, action, &prefs)
    }

    /// True while an export is waiting or running.
    pub fn exporting(&self) -> bool {
        self.exports.busy()
    }

    /// Waits until a queued export is over (tests, CLI).
    pub fn wait_export(&self, id: &str) -> Result<ExportJob> {
        self.exports.wait(id)
    }

    /// Saves the frame at `t` as a full-size PNG into the exports folder.
    pub fn export_frame(&self, t: Time) -> Result<PathBuf> {
        self.export_still(t, &StillOptions::default())
    }

    /// Saves the frame at `t` as a picture and returns its path. Files that
    /// exist already are kept.
    pub fn export_still(&self, t: Time, o: &StillOptions) -> Result<PathBuf> {
        let p = self.project_arc()?;
        let e = self.engine()?;
        let folder = self.export_folder(&o.folder)?;
        std::fs::create_dir_all(&folder).map_err(|err| AppError::Internal(err.to_string()))?;
        let stem = cl_core::sanitize_file_name(&p.name, "frame");
        let tc = cl_core::timecode::format(t, p.settings.fps).replace(':', "-");
        let ext = o.format.ext();
        let path = (1..u32::MAX)
            .map(|n| if n == 1 { format!("{stem}_{tc}.{ext}") } else { format!("{stem}_{tc} ({n}).{ext}") })
            .map(|name| folder.join(name))
            .find(|f| !f.exists())
            .unwrap_or_else(|| folder.join("frame.png"));
        let width = o.width.map(|w| w.clamp(16, 8192));
        let mut renderer = lock(&e.services.renderer)?;
        cl_export::export_frame(&p, t, &path, &mut renderer, &e.services.media.originals(), width)?;
        Ok(path)
    }

    /// PNG of the frame at `t`, at most `max_width` wide. Writes no file.
    pub fn preview_frame(&self, t: Time, max_width: u32) -> Result<Vec<u8>> {
        let p = self.project_arc()?;
        let e = self.engine()?;
        let width = max_width.clamp(64, 1920).min(p.settings.canvas.width.max(64));
        let img = {
            let mut renderer = lock(&e.services.renderer)?;
            cl_export::render_still(&p, t, &mut renderer, e.services.media.as_ref(), Some(width))?
        };
        let mut out = std::io::Cursor::new(Vec::new());
        img.write_to(&mut out, image::ImageFormat::Png).map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(out.into_inner())
    }

    /// Formats, codecs and encoders this computer can export.
    pub fn export_caps(&self) -> cl_export::compat::ExportCaps {
        cl_export::compat::export_caps(cl_export::encoder::probe())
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
        let mut s = self.settings()?;
        s.audio.output_device.clone_from(&name);
        cl_project_io::settings::save_settings(&self.paths.config_dir, &s)?;
        lock(&self.settings)?.audio.output_device.clone_from(&name);
        if let Some(e) = self.engine.try_get() {
            self.pause();
            e.audio.switch_device(name);
        }
        Ok(())
    }

    // ------------------------------------------------------------ audio analysis & recording

    /// The sound of a clip as it plays on the timeline (speed, direction and
    /// channels), before volume, fades and effects.
    fn clip_audio_pcm(&self, clip_id: ClipId) -> Result<(Time, Vec<f32>)> {
        let p = self.project_arc()?;
        let mut clip = p
            .timeline
            .clips()
            .find(|c| c.id == clip_id)
            .cloned()
            .ok_or_else(|| AppError::NotFound(format!("clip {clip_id}")))?;
        let ClipKind::Media(mc) = &mut clip.kind else {
            return Err(AppError::NotFound("clip has no media audio".into()));
        };
        let asset = self.media(mc.media)?;
        if !asset.info.has_audio {
            return Err(AppError::NotFound("media has no audio stream".into()));
        }
        mc.audio = cl_model::AudioProps { channels: mc.audio.channels, ..Default::default() };
        let pool = cl_media::PcmPool::new(16);
        pool.sync_assets([&asset]);
        Ok((clip.duration, cl_audio::mixer::Mixer::new().clip_full(&p, &clip, &pool)))
    }

    /// Measures EBU R128 integrated loudness (LUFS) for `clip_id`, saves it on
    /// `clip.kind.audio.measuredLufs` and returns the LUFS value.
    pub fn measure_loudness(&self, clip_id: ClipId) -> Result<f64> {
        let (_, pcm) = self.clip_audio_pcm(clip_id)?;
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
        let (dur, pcm) = self.clip_audio_pcm(clip_id)?;
        let res = cl_audio::beats::detect(&pcm, sensitivity);
        let onsets: Vec<i64> = res.onsets.into_iter().filter(|t| *t >= Time::ZERO && *t <= dur).map(|t| t.0).collect();
        let patch = serde_json::json!({ "kind": { "audio": { "beats": onsets } } });
        let r = self.apply_command(&Command::SetClipProps { id: clip_id, patch })?;
        self.sink.emit(AppEvent::ProjectPatch(r));
        Ok(BeatResult { onsets, bpm: res.bpm })
    }

    /// Opens the microphone, so that its level shows before a recording starts.
    pub fn arm_recording(&self) -> Result<()> {
        let input = lock(&self.settings)?.audio.input_device.clone();
        let mut g = lock(&self.recorder)?;
        if g.is_none() {
            *g = Some(Voice { mic: VoiceRecorder::open(input.as_deref())?, at: Time::ZERO, lead: None });
        }
        Ok(())
    }

    /// Lets go of the microphone. A running take is thrown away.
    pub fn disarm_recording(&self) -> Result<()> {
        let v = lock(&self.recorder)?.take();
        if let Some(mut v) = v
            && let Some((path, _)) = v.mic.finish()?
        {
            let _ = std::fs::remove_file(path);
        }
        Ok(())
    }

    /// Records from the playhead on, playing the project along if `play`.
    pub fn start_recording(&self, play: bool) -> Result<()> {
        self.arm_recording()?;
        let pid = self.project_arc()?.id;
        let path = lock(&self.store)?.dir(pid).join(RECORDINGS).join(format!("voiceover_{}.wav", now_ms()));
        let at = self.playhead();
        {
            let mut g = lock(&self.recorder)?;
            let Some(v) = g.as_mut() else { return Ok(()) };
            if v.mic.recording() {
                return Err(AppError::Invalid("a recording is already running".into()));
            }
            (v.at, v.lead) = (at, None);
            v.mic.begin(path)?;
        }
        if play && at < self.active_project_arc()?.duration() {
            self.play(1.0)?;
        }
        Ok(())
    }

    /// How much of the take came before the playhead moved: while playing, the
    /// first sample belongs to an earlier place than the one it was started at.
    fn note_lead(&self, v: &mut Voice) {
        let playing = self.transport.lock().is_ok_and(|t| t.playing);
        if playing
            && v.mic.recording()
            && let Some(first) = v.mic.first_at()
            && let Some(pos) = self.engine.try_get().and_then(|e| e.audio.position())
            && pos > v.at
        {
            v.lead = Some(Time::from_secs_f64(first.elapsed().as_secs_f64()) - (pos - v.at));
        }
    }

    /// Ends the recording and puts it where it was spoken. Earlier takes of the
    /// same place are turned off if `replace`.
    pub fn stop_recording(self: &Arc<Self>, replace: bool) -> Result<Option<ClipId>> {
        let (at, lead, done) = {
            let mut g = lock(&self.recorder)?;
            let Some(v) = g.as_mut() else { return Ok(None) };
            self.note_lead(v);
            (v.at, v.lead, v.mic.finish()?)
        };
        self.pause();
        let Some((saved, dur)) = done else { return Ok(None) };
        let extra = lock(&self.settings)?.audio.record_offset_ms;
        // Negative: the sound came late, so the clip moves instead.
        let skip = lead.unwrap_or(Time::ZERO) + Time::from_secs_f64(f64::from(extra) / 1000.0);
        let cut = skip.max(Time::ZERO);
        if dur <= cut {
            let _ = std::fs::remove_file(&saved);
            return Ok(None);
        }
        let asset = asset_for(&saved)?;
        let mut clip = Clip::from_media(&asset, (at + (cut - skip)).max(Time::ZERO));
        clip.duration -= cut;
        if let ClipKind::Media(mc) = &mut clip.kind {
            mc.source_in = cut;
        }
        let clip_id = clip.id;
        let (start, end) = (clip.start, clip.start + clip.duration);
        let p = self.project_arc()?;
        let folder = saved.parent();
        let mut cmds: Vec<Command> = Vec::new();
        if replace {
            let earlier = p.timeline.clips().filter(|c| c.enabled && c.start < end && c.start + c.duration > start);
            for c in earlier {
                if let ClipKind::Media(mc) = &c.kind
                    && p.media.get(&mc.media).is_some_and(|m| Path::new(&m.path).parent() == folder)
                {
                    cmds.push(Command::SetClipProps { id: c.id, patch: serde_json::json!({ "enabled": false }) });
                }
            }
        }
        cmds.push(Command::InsertClips {
            at: start,
            track: TrackTarget::Auto,
            clips: vec![clip],
            mode: Default::default(),
        });
        let r1 = self.apply_command(&Command::ImportMedia { assets: vec![asset] })?;
        self.sink.emit(AppEvent::ProjectPatch(r1));
        let r2 = self.apply_command(&Command::Batch { label: "Record voice-over".into(), commands: cmds })?;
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
        let p = self.whole_project()?;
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
        let dir = self.paths.data_dir.join("luts");
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let dst = crate::library::file_for(&dir, &stem, "cube", text.as_bytes());
        std::fs::write(&dst, &text).map_err(|e| AppError::Internal(e.to_string()))?;
        let slug = dst.file_stem().map_or_default(|s| s.to_string_lossy().into_owned());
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
            // Another picture of the same name must not replace one that projects use.
            let data = std::fs::read(p).map_err(|e| AppError::NotFound(format!("{}: {e}", p.display())))?;
            let dst = crate::library::file_for(&dir, &stem, &ext, &data);
            std::fs::write(&dst, &data).map_err(|e| AppError::Internal(e.to_string()))?;
            let filename = dst.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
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

    /// Reads a caption file of any common encoding; `ext` is the file's extension.
    pub fn parse_captions(bytes: &[u8], ext: &str) -> Result<Captions> {
        let Some(f) = CaptionFormat::from_extension(ext) else {
            return Err(AppError::Invalid(format!("“.{ext}” is not a caption format; use SRT, VTT, LRC, ASS or SSA")));
        };
        Ok(cl_project_io::captions::parse(&cl_project_io::captions::decode_text(bytes), f)?)
    }

    /// Captions of a file on disk (dropped on the window).
    pub fn read_captions(path: &Path) -> Result<Captions> {
        const MAX: u64 = 32 << 20;
        let ext = path.extension().map_or_default(|e| e.to_string_lossy().into_owned());
        if CaptionFormat::from_extension(&ext).is_some()
            && std::fs::metadata(path).map_err(|e| AppError::Invalid(format!("{}: {e}", path.display())))?.len() > MAX
        {
            return Err(AppError::Invalid("the caption file is too large".into()));
        }
        // An unknown format fails in the parser before anything is read.
        let bytes = if CaptionFormat::from_extension(&ext).is_some() {
            std::fs::read(path).map_err(|e| AppError::Invalid(format!("{}: {e}", path.display())))?
        } else {
            Vec::new()
        };
        Self::parse_captions(&bytes, &ext)
    }

    /// Exports captions on `track_id` (or all caption tracks if `None`) to SRT/VTT/LRC.
    pub fn export_captions(&self, track_id: Option<TrackId>, format: &str, path: &Path) -> Result<String> {
        let p = self.project_arc()?;
        let fmt = CaptionFormat::from_extension(format).unwrap_or(CaptionFormat::Srt);
        let cues = cl_model::captions::cues_of(&p, track_id);
        let content = cl_project_io::captions::write(&cues, fmt);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| AppError::Internal(e.to_string()))?;
        }
        std::fs::write(path, content).map_err(|e| AppError::Internal(e.to_string()))?;
        Ok(path.display().to_string())
    }

    /// Saves a project cover image from a timeline frame or an image file.
    pub fn set_cover(&self, frame_time: Option<Time>, image_path: Option<&Path>) -> Result<String> {
        let p = self.whole_project()?;
        let dir = lock(&self.store)?.dir(p.id);
        std::fs::create_dir_all(&dir).map_err(|e| AppError::Internal(e.to_string()))?;
        let cover_path = dir.join("cover.png");
        if let Some(img) = image_path {
            // Decoded first: a file that is no picture must not replace the cover.
            let asset = asset_for(img)?;
            let picture = cl_media::still(img, 640)?;
            let tmp = dir.join("cover.partial.png");
            picture.save(&tmp).map_err(|e| AppError::Internal(e.to_string()))?;
            std::fs::rename(&tmp, &cover_path).map_err(|e| AppError::Internal(e.to_string()))?;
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
        let _ = std::fs::remove_file(dir.join("cover.jpg"));
        let _ = std::fs::remove_file(dir.join("cover.webp"));
        Ok(cover_path.display().to_string())
    }

    fn tick_meters(&self) {
        if let Ok(mut g) = self.recorder.lock()
            && let Some(v) = g.as_mut()
        {
            self.note_lead(v);
            let [l, r] = v.mic.peaks();
            self.sink.emit(AppEvent::AudioMeters(MeterLevels {
                peak_l: l,
                peak_r: r,
                rms_l: l * 0.7,
                rms_r: r * 0.7,
                ..MeterLevels::default()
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
        if self.safe {
            // The stored ones, to be changed for the next start.
            return Ok(cl_project_io::settings::load_settings(&self.paths.config_dir).unwrap_or_default());
        }
        Ok(lock(&self.settings)?.clone())
    }

    /// The settings with folders written out in full; a relative folder is refused.
    fn checked(mut s: AppSettings) -> Result<AppSettings> {
        for dir in [&mut s.general.projects_root, &mut s.performance.cache_dir] {
            let Some(d) = dir.as_deref().map(str::trim).filter(|d| !d.is_empty()) else {
                *dir = None;
                continue;
            };
            let p = paths::expand_home(d);
            if !p.is_absolute() {
                return Err(AppError::RelativeFolder(d.to_owned()));
            }
            *dir = Some(p.display().to_string());
        }
        Ok(s)
    }

    pub fn set_settings(&self, s: AppSettings) -> Result<()> {
        let s = Self::checked(s)?;
        cl_project_io::settings::save_settings(&self.paths.config_dir, &s)?;
        if self.safe {
            return Ok(());
        }
        if let Some(e) = self.engine.try_get() {
            e.audio.set_scrub_enabled(s.audio.scrub_audio);
            e.services.media.set_hwaccel(s.performance.hw_decode);
        }
        if let Some(open) = lock(&self.session)?.as_mut() {
            open.autosave.set_intervals(autosave_for(&s));
        }
        *lock(&self.settings)? = s;
        Ok(())
    }

    /// Files for people and other programs, never media or program files.
    fn text_file(path: &Path) -> Result<()> {
        const KINDS: [&str; 7] = ["json", "otio", "fcpxml", "xml", "edl", "txt", "csv"];
        let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_lowercase());
        if path.is_absolute() && KINDS.contains(&ext.as_str()) {
            return Ok(());
        }
        Err(AppError::Invalid(format!("{} is not a text file", path.display())))
    }

    pub fn write_text(path: &Path, text: &str) -> Result<()> {
        Self::text_file(path)?;
        std::fs::write(path, text).map_err(|e| AppError::Invalid(format!("{}: {e}", path.display())))
    }

    pub fn read_text(path: &Path) -> Result<String> {
        Self::text_file(path)?;
        let io = |e: std::io::Error| AppError::Invalid(format!("{}: {e}", path.display()));
        if std::fs::metadata(path).map_err(io)?.len() > 64 << 20 {
            return Err(AppError::Invalid(format!("{} is too large", path.display())));
        }
        std::fs::read_to_string(path).map_err(io)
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
        self.exports.shutdown();
        self.jobs.cancel_all();
        if let Err(e) = self.close_project() {
            tracing::warn!(%e, "saving on shutdown failed");
        }
        self.stop.store(true, Ordering::Release);
        if let Some(h) = self.engine_init.lock().ok().and_then(|mut t| t.take()) {
            // The GPU may still be starting: wait for it, then stop the warm-up.
            if let Ok(e) = self.engine.get() {
                e.services.quit();
            }
            let _ = h.join();
        }
        if let Some(h) = self.ticker.lock().ok().and_then(|mut t| t.take()) {
            let _ = h.join();
        }
    }
}

/// Saves this long after the last edit, and at the latest every half minute
/// (or every interval, if that is longer) while edits go on.
fn autosave_for(s: &AppSettings) -> AutosaveScheduler {
    let ms = u64::from(s.general.autosave_seconds.clamp(1, 600)) * 1000;
    AutosaveScheduler::with_intervals(ms, ms.max(cl_project_io::autosave::HARD_FLUSH_MS))
}

/// Marks gesture `id` (and every older one) as over. True if it was running.
fn close_live(s: &mut Session, id: u32) -> bool {
    s.last_closed_live = s.last_closed_live.max(id);
    let running = s.live.as_ref().is_some_and(|l| l.id <= id);
    if running {
        s.live = None;
        s.live_audio = false;
    }
    running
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
        Command::Batch { commands, .. } => commands.iter().all(is_visual_only),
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

pub(crate) fn dir_size(path: &Path) -> u64 {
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
    if let Some(app) = app.upgrade()
        && let Ok(store) = app.store.lock()
    {
        store.purge_older_than(TRASH_KEEP_MS);
    }
    if let Some(app) = app.upgrade()
        && let Err(e) = app.trim_cache()
    {
        tracing::warn!(%e, "cannot trim the cache");
    }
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
pub(crate) fn write_atomic_file(path: &Path, bytes: &[u8]) -> Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| AppError::Internal(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| AppError::Internal(e.to_string()))
}
