//! IPC commands (PLAN §19). Argument names match `ui/src/core/ipc/tauri.ts`
//! (Tauri converts the UI's camelCase keys to these snake_case parameters).

use cl_app::{
    App, AppError, BeatResult, CustomAsset, EditQueue, ExportAction, ExportJob, Filmstrip, PackageOptions,
    PackageReport, PlaybackStats, RelinkCandidate, StillOptions,
};
use cl_core::{ClipId, MediaId, ProjectId, Time, TimeRange, TrackId};
use cl_export::ExportSettings;
use cl_export::compat::ExportCaps;
use cl_model::captions::Captions;
use cl_model::eval::FrameEval;
use cl_model::{ApplyResult, Command, LiveReply, MediaAsset, Project, ProjectSnapshot};
use cl_project_io::ProjectMeta;
use cl_project_io::settings::{AppSettings, Keymap};
use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use tauri::State;
use tauri_plugin_opener::OpenerExt;

type Res<T> = Result<T, AppError>;
type Core<'a> = State<'a, Arc<App>>;

/// Runs blocking work off the async runtime threads.
async fn blocking<T: Send + 'static>(app: &Core<'_>, f: impl FnOnce(Arc<App>) -> Res<T> + Send + 'static) -> Res<T> {
    let app = app.inner().clone();
    tauri::async_runtime::spawn_blocking(move || f(app)).await.map_err(|e| AppError::Internal(e.to_string()))?
}

/// UI time values are JS numbers; round to whole flicks.
fn flicks(t: f64) -> Time {
    Time(t.round() as i64)
}

// ---------------------------------------------------------------- projects

#[tauri::command]
pub async fn list_projects(app: Core<'_>) -> Res<Vec<ProjectMeta>> {
    blocking(&app, |a| a.list_projects()).await
}

#[tauri::command]
pub async fn create_project(app: Core<'_>, name: String) -> Res<Project> {
    blocking(&app, move |a| a.create_project(&name)).await
}

#[tauri::command]
pub async fn open_project(app: Core<'_>, id: ProjectId) -> Res<Project> {
    blocking(&app, move |a| {
        let p = a.open_project(id)?;
        // Proxies are a convenience: the project opens without them too.
        if let Err(e) = a.ensure_proxies() {
            tracing::warn!(%e, "proxies");
        }
        Ok(p)
    })
    .await
}

#[tauri::command]
pub async fn close_project(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| a.close_project()).await
}

#[tauri::command]
pub async fn save_project(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| a.save_project()).await
}

#[tauri::command]
pub async fn rename_project(app: Core<'_>, id: ProjectId, name: String) -> Res<()> {
    blocking(&app, move |a| a.rename_project(id, &name)).await
}

#[tauri::command]
pub async fn duplicate_project(app: Core<'_>, id: ProjectId) -> Res<()> {
    blocking(&app, move |a| a.duplicate_project(id).map(|_| ())).await
}

#[tauri::command]
pub async fn delete_project(app: Core<'_>, id: ProjectId) -> Res<()> {
    blocking(&app, move |a| a.delete_project(id)).await
}

#[tauri::command]
pub async fn list_trash(app: Core<'_>) -> Res<Vec<cl_project_io::store::TrashedProject>> {
    blocking(&app, |a| a.list_trash()).await
}

#[tauri::command]
pub async fn restore_project(app: Core<'_>, key: String) -> Res<ProjectId> {
    blocking(&app, move |a| a.restore_project(&key)).await
}

#[tauri::command]
pub async fn empty_trash(app: Core<'_>, key: Option<String>) -> Res<()> {
    blocking(&app, move |a| a.empty_trash(key.as_deref())).await
}

#[tauri::command]
pub fn get_app_paths(app: Core<'_>) -> Res<cl_app::AppFolders> {
    app.folders()
}

#[tauri::command]
pub async fn get_project_snapshot(edits: Edits<'_>) -> Res<ProjectSnapshot> {
    queued(|done| edits.run(App::full_snapshot, done)).await
}

// ---------------------------------------------------------------- editing
// One edit thread runs these in the order they arrive (`cl_app::EditQueue`),
// so neither the window's thread nor the async runtime waits for the model.

type Edits<'a> = State<'a, EditQueue>;

/// Hands work to the edit thread and waits for its answer without blocking.
async fn queued<T: Send + 'static>(start: impl FnOnce(Box<dyn FnOnce(Res<T>) + Send>)) -> Res<T> {
    let (tx, mut rx) = tauri::async_runtime::channel::<Res<T>>(1);
    start(Box::new(move |r| {
        let _ = tx.try_send(r);
    }));
    rx.recv().await.unwrap_or_else(|| Err(AppError::Internal("the edit queue stopped".into())))
}

#[tauri::command]
pub async fn apply_command(edits: Edits<'_>, cmd: Command) -> Res<ApplyResult> {
    queued(|done| edits.run(move |a| a.apply_command(&cmd), done)).await
}

#[tauri::command]
pub async fn open_scope(edits: Edits<'_>, path: Vec<cl_core::ClipId>) -> Res<ProjectSnapshot> {
    queued(|done| edits.run(move |a| a.open_scope(&path), done)).await
}

#[tauri::command]
pub async fn begin_transaction(edits: Edits<'_>, label: String) -> Res<()> {
    queued(|done| edits.run(move |a| a.begin_transaction(&label), done)).await
}

#[tauri::command]
pub async fn commit_transaction(edits: Edits<'_>) -> Res<ApplyResult> {
    queued(|done| edits.run(App::commit_transaction, done)).await
}

#[tauri::command]
pub async fn rollback_transaction(edits: Edits<'_>) -> Res<ApplyResult> {
    queued(|done| edits.run(App::rollback_transaction, done)).await
}

#[tauri::command]
pub async fn undo(edits: Edits<'_>) -> Res<ApplyResult> {
    queued(|done| edits.run(App::undo, done)).await
}

#[tauri::command]
pub async fn redo(edits: Edits<'_>) -> Res<ApplyResult> {
    queued(|done| edits.run(App::redo, done)).await
}

#[tauri::command]
pub async fn history(app: Core<'_>) -> Res<cl_model::History> {
    blocking(&app, |a| a.history()).await
}

#[tauri::command]
pub async fn history_jump(edits: Edits<'_>, applied: u32) -> Res<ApplyResult> {
    queued(|done| edits.run(move |a| a.history_jump(applied), done)).await
}

/// Shows a running gesture without changing the project.
#[tauri::command]
pub async fn live_update(
    edits: Edits<'_>,
    id: u32,
    seq: u32,
    commands: Vec<Command>,
    want_layout: bool,
    preview_time: Option<f64>,
) -> Res<LiveReply> {
    queued(|done| edits.live_update(id, seq, commands, want_layout, preview_time.map(flicks), done)).await
}

/// Ends a gesture as one undo step.
#[tauri::command]
pub async fn live_commit(edits: Edits<'_>, id: u32, label: String, commands: Vec<Command>) -> Res<ApplyResult> {
    queued(|done| edits.live_commit(id, label, commands, done)).await
}

#[tauri::command]
pub async fn live_cancel(edits: Edits<'_>, id: u32) -> Res<()> {
    queued(|done| edits.live_cancel(id, done)).await
}

/// Shows another time than the playhead (trimming, skimming); `null` ends it.
#[tauri::command]
pub fn preview_at(app: Core<'_>, time: Option<f64>) {
    app.preview_at(time.map(flicks));
}

// ---------------------------------------------------------------- media

#[tauri::command]
pub async fn import_media(app: Core<'_>, paths: Vec<PathBuf>) -> Res<Vec<MediaAsset>> {
    blocking(&app, move |a| a.import_media(&paths)).await
}

#[tauri::command]
pub async fn filmstrip(app: Core<'_>, media_id: MediaId) -> Res<Option<Filmstrip>> {
    blocking(&app, move |a| a.filmstrip(media_id)).await
}

#[tauri::command]
pub fn generate_proxy(app: Core<'_>, media_id: MediaId) {
    app.inner().generate_proxy(media_id);
}

#[tauri::command]
pub async fn create_multicam(app: Core<'_>, req: cl_app::MulticamRequest) -> Res<cl_model::ApplyResult> {
    blocking(&app, move |a| a.create_multicam(&req)).await
}

/// `{ amount, result }`: cuts made, and the applied edit (if any).
#[tauri::command]
pub async fn split_at_scenes(app: Core<'_>, clip_id: ClipId, sensitivity: f32) -> Res<serde_json::Value> {
    blocking(&app, move |a| {
        let (n, r) = a.split_at_scenes(clip_id, sensitivity)?;
        Ok(serde_json::json!({ "amount": n, "result": r }))
    })
    .await
}

/// `{ amount, result }`: seconds removed, and the applied edit (if any).
#[tauri::command]
pub async fn remove_silences(
    app: Core<'_>,
    clip_id: ClipId,
    noise_db: f32,
    min_secs: f32,
    padding: f32,
) -> Res<serde_json::Value> {
    blocking(&app, move |a| {
        let (t, r) = a.remove_silences(clip_id, noise_db, min_secs, padding)?;
        Ok(serde_json::json!({ "amount": t.as_secs_f64(), "result": r }))
    })
    .await
}

/// `{ amount, result }`: clips that got volume keyframes, and the applied edit.
#[tauri::command]
pub async fn duck_to_keyframes(app: Core<'_>, track_id: TrackId) -> Res<serde_json::Value> {
    blocking(&app, move |a| {
        let (n, r) = a.duck_to_keyframes(track_id)?;
        Ok(serde_json::json!({ "amount": n, "result": r }))
    })
    .await
}

#[tauri::command]
pub fn set_multicam_view(app: Core<'_>, on: bool) {
    app.inner().set_multicam_view(on);
}

#[tauri::command]
pub fn analyze_motion(app: Core<'_>, media_id: MediaId) {
    app.inner().analyze_motion(media_id);
}

// ---------------------------------------------------------------- playback

#[tauri::command]
pub async fn evaluate_frame(app: Core<'_>, time: f64) -> Res<FrameEval> {
    blocking(&app, move |a| a.evaluate_frame(flicks(time))).await
}

// Transport commands are tiny and order-sensitive: a `play` overtaken by the
// following `pause`, or an old scrub seek landing after the final one, leaves
// audio playing while the UI shows "paused" or freezes a stale frame. They are
// therefore synchronous (Tauri runs them in arrival order) and only enqueue
// onto a single transport thread, which runs them in that order and never
// blocks the IPC thread (the first call may wait for the GPU engine).

#[derive(Debug)]
enum TransportOp {
    Configure(u32, u32, cl_render::Quality),
    Seek(Time, bool),
    Play(f32),
    Pause(Option<Time>),
    Loop(Option<TimeRange>),
    Compare(Option<f32>),
}

fn transport(app: &Core<'_>, op: TransportOp) {
    use std::sync::OnceLock;
    static TX: OnceLock<std::sync::mpsc::Sender<TransportOp>> = OnceLock::new();
    let tx = TX.get_or_init(|| {
        let (tx, rx) = std::sync::mpsc::channel::<TransportOp>();
        let app = app.inner().clone();
        let spawned = std::thread::Builder::new().name("transport".into()).spawn(move || {
            while let Ok(first) = rx.recv() {
                let mut ops = vec![first];
                ops.extend(rx.try_iter());
                let n = ops.len();
                for (i, op) in ops.into_iter().enumerate() {
                    // Consecutive scrub seeks: only the newest one matters.
                    if matches!(op, TransportOp::Seek(_, true)) && i + 1 < n {
                        continue;
                    }
                    let r = match op {
                        TransportOp::Configure(w, h, q) => app.preview_configure(w, h, q),
                        TransportOp::Seek(t, scrub) => app.seek(t, scrub),
                        TransportOp::Play(rate) => app.play(rate),
                        TransportOp::Pause(at) => {
                            app.pause_at(at);
                            Ok(())
                        }
                        TransportOp::Loop(r) => app.set_loop(r),
                        TransportOp::Compare(x) => app.set_compare(x),
                    };
                    if let Err(e) = r {
                        tracing::debug!(%e, "transport command failed");
                    }
                }
            }
        });
        if let Err(e) = spawned {
            tracing::error!(%e, "cannot start transport thread");
        }
        tx
    });
    let _ = tx.send(op);
}

#[tauri::command]
pub fn preview_configure(app: Core<'_>, width: u32, height: u32, quality: String) {
    let q = match quality.as_str() {
        "half" => cl_render::Quality::Half,
        "quarter" => cl_render::Quality::Quarter,
        _ => cl_render::Quality::Full,
    };
    transport(&app, TransportOp::Configure(width, height, q));
}

#[tauri::command]
pub fn seek(app: Core<'_>, time: f64, scrub: bool) {
    transport(&app, TransportOp::Seek(flicks(time), scrub));
}

#[tauri::command]
pub fn play(app: Core<'_>, rate: f32) {
    transport(&app, TransportOp::Play(rate));
}

#[tauri::command]
pub fn pause(app: Core<'_>, at: Option<f64>) {
    transport(&app, TransportOp::Pause(at.map(flicks)));
}

#[tauri::command]
pub fn set_loop(app: Core<'_>, range: Option<TimeRange>) {
    transport(&app, TransportOp::Loop(range));
}

/// Shows the picture without colour changes left of `x` (0 to 1).
#[tauri::command]
pub fn set_compare(app: Core<'_>, x: Option<f32>) {
    transport(&app, TransportOp::Compare(x));
}

#[tauri::command]
pub async fn render_range(app: Core<'_>, range: TimeRange) -> Res<()> {
    blocking(&app, move |a| a.render_range(range)).await
}

#[tauri::command]
pub async fn clear_rendered(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| a.clear_rendered()).await
}

#[tauri::command]
pub async fn rendered_ranges(app: Core<'_>) -> Res<Vec<cl_app::RenderedRange>> {
    blocking(&app, |a| a.rendered_ranges()).await
}

#[tauri::command]
pub async fn make_smooth(app: Core<'_>, clip: ClipId) -> Res<bool> {
    blocking(&app, move |a| a.make_smooth(clip)).await
}

#[tauri::command]
pub async fn fit_grade(app: Core<'_>, clip: ClipId, t: f64, goal: cl_app::GradeGoal) -> Res<cl_app::FittedGrade> {
    blocking(&app, move |a| a.fit_grade(clip, flicks(t), goal)).await
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Stats {
    #[serde(flatten)]
    playback: PlaybackStats,
    audio_underruns: u64,
}

#[tauri::command]
pub fn playback_stats(app: Core<'_>) -> Option<Stats> {
    app.playback_stats().map(|(playback, audio_underruns)| Stats { playback, audio_underruns })
}

// ---------------------------------------------------------------- settings

#[tauri::command]
pub fn get_settings(app: Core<'_>) -> Res<AppSettings> {
    app.settings()
}

#[tauri::command]
pub fn set_settings(app: Core<'_>, settings: AppSettings) -> Res<()> {
    app.set_settings(settings)
}

#[tauri::command]
pub fn get_keymap(app: Core<'_>) -> Res<Keymap> {
    app.keymap()
}

#[tauri::command]
pub fn set_keymap(app: Core<'_>, keymap: Keymap) -> Res<()> {
    app.set_keymap(keymap)
}

#[tauri::command]
pub async fn export_caps(app: Core<'_>) -> Res<ExportCaps> {
    blocking(&app, |a| Ok(a.export_caps())).await
}

/// Names of the graphics cards the renderer can use.
#[tauri::command]
pub async fn list_adapters(app: Core<'_>) -> Res<Vec<String>> {
    blocking(&app, |_| {
        let mut names: Vec<String> = cl_render::list_adapters().into_iter().map(|a| a.name).collect();
        names.sort();
        names.dedup();
        Ok(names)
    })
    .await
}

#[tauri::command]
pub fn list_audio_devices(app: Core<'_>) -> Vec<String> {
    app.list_audio_devices()
}

// ---------------------------------------------------------------- export

#[tauri::command]
pub fn estimate_export(app: Core<'_>, settings: ExportSettings) -> Res<u64> {
    app.estimate_export(&settings)
}

#[tauri::command]
pub async fn export_target(app: Core<'_>, settings: ExportSettings) -> Res<cl_app::ExportTarget> {
    blocking(&app, move |a| a.export_target(&settings)).await
}

#[tauri::command]
pub async fn enqueue_export(app: Core<'_>, settings: ExportSettings) -> Res<ExportJob> {
    blocking(&app, move |a| a.enqueue_export(&settings)).await
}

#[tauri::command]
pub fn export_jobs(app: Core<'_>) -> Res<Vec<ExportJob>> {
    app.export_jobs()
}

#[tauri::command]
pub async fn export_action(app: Core<'_>, id: String, action: ExportAction) -> Res<()> {
    blocking(&app, move |a| a.export_action(&id, action)).await
}

/// Label of the window that shows only the picture.
pub const PLAYER_WINDOW: &str = "player";

/// Opens the picture in a window of its own, or brings it to the front.
#[tauri::command]
pub async fn open_player_window(handle: tauri::AppHandle) -> Res<()> {
    use tauri::Manager as _;
    let shown = match handle.get_webview_window(PLAYER_WINDOW) {
        Some(w) => w.set_focus(),
        None => {
            tauri::WebviewWindowBuilder::new(&handle, PLAYER_WINDOW, tauri::WebviewUrl::App("index.html#player".into()))
                .title("Flickline: player")
                .inner_size(960.0, 540.0)
                .build()
                .map(drop)
        }
    };
    shown.map_err(|e| AppError::Invalid(e.to_string()))
}

/// Ends the app although exports are running; they are listed as paused after the next start.
#[tauri::command]
pub fn quit_app(handle: tauri::AppHandle) {
    handle.exit(0);
}

#[tauri::command]
pub async fn export_still(app: Core<'_>, time: f64, options: StillOptions) -> Res<PathBuf> {
    blocking(&app, move |a| a.export_still(flicks(time), &options)).await
}

#[tauri::command]
pub async fn parse_captions(app: Core<'_>, bytes: Vec<u8>, ext: String) -> Res<Captions> {
    blocking(&app, move |_| App::parse_captions(&bytes, &ext)).await
}

#[tauri::command]
pub async fn read_captions(app: Core<'_>, path: PathBuf) -> Res<Captions> {
    blocking(&app, move |_| App::read_captions(&path)).await
}

#[tauri::command]
pub async fn export_captions(app: Core<'_>, track_id: Option<TrackId>, format: String, path: PathBuf) -> Res<String> {
    blocking(&app, move |a| a.export_captions(track_id, &format, &path)).await
}

// ---------------------------------------------------------------- media & asset extras

#[tauri::command]
pub async fn relink_media(app: Core<'_>, id: MediaId, path: PathBuf) -> Res<MediaAsset> {
    blocking(&app, move |a| a.relink_media(id, &path)).await
}

#[tauri::command]
pub async fn find_relink_candidates(app: Core<'_>, folder: PathBuf) -> Res<Vec<RelinkCandidate>> {
    blocking(&app, move |a| a.find_relink_candidates(&folder)).await
}

#[tauri::command]
pub async fn extract_audio(app: Core<'_>, media_id: MediaId) -> Res<MediaAsset> {
    blocking(&app, move |a| a.extract_audio(media_id)).await
}

#[tauri::command]
pub async fn import_sequence(app: Core<'_>, first: PathBuf, fps: cl_core::Rational) -> Res<MediaAsset> {
    blocking(&app, move |a| a.import_sequence(&first, fps)).await
}

/// Looks which files are there and returns how many are missing.
#[tauri::command]
pub async fn check_media(app: Core<'_>) -> Res<u32> {
    blocking(&app, |a| a.check_media(false)).await
}

#[tauri::command]
pub async fn ensure_proxies(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| a.ensure_proxies()).await
}

#[tauri::command]
pub async fn package_project(app: Core<'_>, options: PackageOptions) -> Res<PackageReport> {
    blocking(&app, move |a| a.package_project(&options)).await
}

#[tauri::command]
pub async fn open_package(app: Core<'_>, path: PathBuf) -> Res<ProjectId> {
    blocking(&app, move |a| a.open_package(&path)).await
}

#[tauri::command]
pub async fn export_timeline(app: Core<'_>, format: String) -> Res<cl_app::TimelineFile> {
    blocking(&app, move |a| a.export_timeline(&format)).await
}

#[tauri::command]
pub async fn import_timeline(app: Core<'_>, path: PathBuf) -> Res<cl_app::TimelineProject> {
    blocking(&app, move |a| a.import_timeline(&path)).await
}

#[tauri::command]
pub async fn diagnostics(app: Core<'_>, paths: bool) -> Res<String> {
    blocking(&app, move |a| a.diagnostics(env!("CARGO_PKG_VERSION"), paths)).await
}

#[tauri::command]
pub async fn log_text(app: Core<'_>, paths: bool) -> Res<String> {
    blocking(&app, move |a| Ok(a.log_text(paths))).await
}

/// True after two starts in a row that did not get far.
#[tauri::command]
pub fn safe_mode(app: Core<'_>) -> bool {
    app.safe_mode()
}

#[tauri::command]
pub async fn list_backups(app: Core<'_>, id: ProjectId) -> Res<Vec<cl_project_io::store::BackupInfo>> {
    blocking(&app, move |a| a.list_backups(id)).await
}

/// `at`: milliseconds since 1970, from the list.
#[tauri::command]
pub async fn restore_backup(app: Core<'_>, id: ProjectId, at: u64) -> Res<ProjectId> {
    blocking(&app, move |a| a.restore_backup(id, at)).await
}

#[tauri::command]
pub async fn list_templates(app: Core<'_>) -> Res<Vec<ProjectMeta>> {
    blocking(&app, |a| a.list_templates()).await
}

#[tauri::command]
pub async fn save_template(app: Core<'_>, id: ProjectId, name: String) -> Res<ProjectId> {
    blocking(&app, move |a| a.save_template(id, &name)).await
}

#[tauri::command]
pub async fn delete_template(app: Core<'_>, id: ProjectId) -> Res<()> {
    blocking(&app, move |a| a.delete_template(id)).await
}

#[tauri::command]
pub async fn project_from_template(app: Core<'_>, id: ProjectId, name: String) -> Res<ProjectId> {
    blocking(&app, move |a| a.project_from_template(id, &name)).await
}

#[tauri::command]
pub fn cancel_job(app: Core<'_>, job_id: String) {
    app.cancel_job(&job_id);
}

#[tauri::command]
pub async fn source_preview(app: Core<'_>, media_id: Option<MediaId>) -> Res<()> {
    blocking(&app, move |a| a.source_preview(media_id)).await
}

#[tauri::command]
pub fn list_input_devices(app: Core<'_>) -> Vec<String> {
    app.list_input_devices()
}

#[tauri::command]
pub async fn set_audio_device(app: Core<'_>, name: Option<String>) -> Res<()> {
    blocking(&app, move |a| a.set_audio_device(name)).await
}

#[tauri::command]
pub async fn measure_loudness(app: Core<'_>, clip_id: ClipId) -> Res<f64> {
    blocking(&app, move |a| a.measure_loudness(clip_id)).await
}

#[tauri::command]
pub async fn detect_beats(app: Core<'_>, clip_id: ClipId, sensitivity: f32) -> Res<BeatResult> {
    blocking(&app, move |a| a.detect_beats(clip_id, sensitivity)).await
}

#[tauri::command]
pub async fn arm_recording(app: Core<'_>, on: bool) -> Res<()> {
    blocking(&app, move |a| if on { a.arm_recording() } else { a.disarm_recording() }).await
}

#[tauri::command]
pub async fn start_recording(app: Core<'_>, play: bool) -> Res<()> {
    blocking(&app, move |a| a.start_recording(play)).await
}

#[tauri::command]
pub async fn stop_recording(app: Core<'_>, replace: bool) -> Res<Option<ClipId>> {
    blocking(&app, move |a| a.stop_recording(replace)).await
}

#[tauri::command]
pub async fn import_lut(app: Core<'_>, path: PathBuf) -> Res<CustomAsset> {
    blocking(&app, move |a| a.import_lut(&path)).await
}

#[tauri::command]
pub fn list_custom_luts(app: Core<'_>) -> Vec<CustomAsset> {
    app.list_custom_luts()
}

#[tauri::command]
pub async fn import_sticker(app: Core<'_>, paths: Vec<PathBuf>) -> Res<Vec<CustomAsset>> {
    blocking(&app, move |a| a.import_sticker(&paths)).await
}

#[tauri::command]
pub fn list_custom_stickers(app: Core<'_>) -> Vec<CustomAsset> {
    app.list_custom_stickers()
}

#[tauri::command]
pub async fn delete_custom_asset(app: Core<'_>, id: String) -> Res<()> {
    blocking(&app, move |a| a.delete_custom_asset(&id)).await
}

#[tauri::command]
pub async fn library(app: Core<'_>) -> Res<serde_json::Value> {
    blocking(&app, |a| Ok(a.library())).await
}

#[tauri::command]
pub async fn set_library(app: Core<'_>, value: serde_json::Value) -> Res<()> {
    blocking(&app, move |a| a.set_library(&value)).await
}

#[tauri::command]
pub async fn export_presets(app: Core<'_>, path: PathBuf, presets: serde_json::Value) -> Res<PathBuf> {
    blocking(&app, move |_| App::export_presets(&path, &presets)).await
}

#[tauri::command]
pub async fn read_presets(app: Core<'_>, path: PathBuf) -> Res<serde_json::Value> {
    blocking(&app, move |_| App::read_presets(&path)).await
}

/// `x`, `y`: place on the canvas, 0 to 1.
#[tauri::command]
pub async fn sample_source_color(app: Core<'_>, clip: ClipId, t: f64, x: f32, y: f32) -> Res<Option<[f32; 3]>> {
    blocking(&app, move |a| a.sample_source_color(clip, flicks(t), cl_core::Vec2::new(x, y))).await
}

#[tauri::command]
pub async fn cache_size_bytes(app: Core<'_>) -> Res<u64> {
    blocking(&app, |a| Ok(a.cache_size_bytes())).await
}

#[tauri::command]
pub async fn clear_cache(app: Core<'_>) -> Res<u64> {
    blocking(&app, |a| a.clear_cache()).await
}

#[tauri::command]
pub async fn set_cover(app: Core<'_>, frame_time: Option<f64>, image_path: Option<PathBuf>) -> Res<String> {
    blocking(&app, move |a| a.set_cover(frame_time.map(flicks), image_path.as_deref())).await
}

/// Writes a text file the user chose in a save dialog (settings, timelines).
#[tauri::command]
pub async fn write_text(app: Core<'_>, path: PathBuf, text: String) -> Res<()> {
    blocking(&app, move |_| App::write_text(&path, &text)).await
}

#[tauri::command]
pub async fn read_text(app: Core<'_>, path: PathBuf) -> Res<String> {
    blocking(&app, move |_| App::read_text(&path)).await
}

#[tauri::command]
pub fn open_path(handle: tauri::AppHandle, path: String) -> Res<()> {
    handle.opener().open_path(&path, None::<&str>).map_err(|e| AppError::Internal(e.to_string()))
}

#[tauri::command]
pub fn open_url(handle: tauri::AppHandle, url: String) -> Res<()> {
    if !crate::updater::is_safe_https_url(&url) {
        return Err(AppError::Internal("Only https:// URLs can be opened".to_owned()));
    }
    handle.opener().open_url(&url, None::<&str>).map_err(|e| AppError::Internal(e.to_string()))
}

#[tauri::command]
pub fn reveal_in_folder(handle: tauri::AppHandle, path: String) -> Res<()> {
    handle.opener().reveal_item_in_dir(&path).map_err(|e| AppError::Internal(e.to_string()))
}

/// Project the latency bench opens (`scripts/bench-app.sh`).
#[cfg(feature = "bench")]
#[tauri::command]
pub fn bench_project() -> Res<String> {
    std::env::var("FLICKLINE_BENCH_PROJECT").map_err(|_| AppError::Internal("FLICKLINE_BENCH_PROJECT not set".into()))
}

/// Prints the bench result on stdout and quits.
#[cfg(feature = "bench")]
#[tauri::command]
pub fn bench_report(handle: tauri::AppHandle, report: serde_json::Value) {
    println!("BENCH {report}");
    handle.exit(0);
}

#[tauri::command]
pub fn app_version() -> String {
    crate::updater::CURRENT_VERSION.to_owned()
}

#[tauri::command]
pub async fn check_for_updates() -> Res<crate::updater::UpdateInfo> {
    crate::updater::check_for_updates().await.map_err(AppError::Internal)
}

#[tauri::command]
pub fn update_install_kind() -> crate::self_update::InstallKind {
    crate::self_update::detect_install_kind()
}

#[tauri::command]
pub async fn install_update(
    handle: tauri::AppHandle,
    on_progress: tauri::ipc::Channel<crate::self_update::UpdateProgress>,
) -> Res<()> {
    crate::self_update::install_latest(handle, on_progress).await.map_err(AppError::Internal)
}

#[tauri::command]
pub async fn list_fonts(app: Core<'_>) -> Res<Vec<String>> {
    blocking(&app, |a| Ok(a.list_fonts())).await
}

#[tauri::command]
pub async fn font_catalog(app: Core<'_>) -> Res<Vec<cl_render::text::FontInfo>> {
    blocking(&app, |a| Ok(a.font_catalog())).await
}

#[tauri::command]
pub async fn import_fonts(app: Core<'_>, paths: Vec<PathBuf>) -> Res<Vec<String>> {
    blocking(&app, move |a| a.import_fonts(&paths)).await
}

#[tauri::command]
pub async fn reload_fonts(app: Core<'_>) -> Res<usize> {
    blocking(&app, |a| Ok(a.reload_fonts())).await
}

#[tauri::command]
pub async fn text_layout(
    app: Core<'_>,
    source: cl_model::TextSource,
    canvas_w: u32,
    canvas_h: u32,
) -> Res<cl_render::text::TextLayout> {
    blocking(&app, move |a| Ok(a.text_layout(&source, canvas_w, canvas_h))).await
}

#[tauri::command]
pub async fn sticker_size(app: Core<'_>, sticker_id: String) -> Res<Option<(u32, u32)>> {
    blocking(&app, move |a| a.sticker_size(&sticker_id)).await
}
