//! IPC commands (PLAN §19). Argument names match `ui/src/core/ipc/tauri.ts`
//! (Tauri converts the UI's camelCase keys to these snake_case parameters).

use cl_app::{App, AppError, BeatResult, CustomAsset, Filmstrip, PlaybackStats, RelinkCandidate};
use cl_core::{ClipId, MediaId, ProjectId, Time, TimeRange, TrackId};
use cl_export::ExportSettings;
use cl_export::pipeline::ExportResult;
use cl_model::eval::FrameEval;
use cl_model::{ApplyResult, Command, MediaAsset, Project};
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
    blocking(&app, move |a| a.open_project(id)).await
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
pub fn get_project_snapshot(app: Core<'_>) -> Res<Project> {
    app.snapshot()
}

// ---------------------------------------------------------------- editing
// Edits are O(project) and take well under the 5 ms budget (PLAN §3), so they
// run inline on the IPC thread, preserving the UI's command order.

#[tauri::command]
pub fn apply_command(app: Core<'_>, cmd: Command) -> Res<ApplyResult> {
    app.apply_command(&cmd)
}

#[tauri::command]
pub fn begin_transaction(app: Core<'_>, label: String) -> Res<()> {
    app.begin_transaction(&label)
}

#[tauri::command]
pub fn commit_transaction(app: Core<'_>) -> Res<ApplyResult> {
    app.commit_transaction()
}

#[tauri::command]
pub fn rollback_transaction(app: Core<'_>) -> Res<ApplyResult> {
    app.rollback_transaction()
}

#[tauri::command]
pub fn undo(app: Core<'_>) -> Res<ApplyResult> {
    app.undo()
}

#[tauri::command]
pub fn redo(app: Core<'_>) -> Res<ApplyResult> {
    app.redo()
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
pub async fn probe_encoders(app: Core<'_>) -> Res<cl_export::encoder::EncoderCaps> {
    blocking(&app, |a| Ok(a.probe_encoders())).await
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
pub async fn start_export(app: Core<'_>, settings: ExportSettings) -> Res<ExportResult> {
    blocking(&app, move |a| a.start_export(&settings)).await
}

#[tauri::command]
pub async fn cancel_export(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| {
        a.cancel_export();
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn export_frame(app: Core<'_>, time: f64) -> Res<String> {
    blocking(&app, move |a| a.export_frame(flicks(time)).map(|p| p.display().to_string())).await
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
pub async fn start_recording(app: Core<'_>) -> Res<()> {
    blocking(&app, |a| a.start_recording()).await
}

#[tauri::command]
pub async fn stop_recording(app: Core<'_>, at: f64) -> Res<Option<ClipId>> {
    blocking(&app, move |a| a.stop_recording(flicks(at))).await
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
pub async fn measure_text(
    app: Core<'_>,
    content: String,
    style: cl_model::TextStyle,
    canvas_w: u32,
    canvas_h: u32,
) -> Res<(f32, f32)> {
    blocking(&app, move |a| Ok(a.measure_text(&content, &style, canvas_w, canvas_h))).await
}
