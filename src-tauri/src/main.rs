//! Flickline desktop shell (Tauri 2).
//!
//! A thin adapter: every IPC command (PLAN §19, `ui/src/core/ipc/tauri.ts`) maps
//! onto a `cl_app::App` method, app events are forwarded with `Emitter::emit`,
//! and two custom URI schemes serve binary data (ADR-0007):
//!
//! * `cl-frame://localhost/next?after=<seq>` — long-polled I420 preview frames;
//! * `cl-media://localhost/{poster,thumb,wave}/…` — derived media resources.
//!
//! Blocking work (probing, thumbnails, export) runs on Tauri's blocking pool so
//! the GTK main thread never stalls (PLAN §3).

// Release builds on Windows use the GUI subsystem: without this, `flickline.exe`
// is a console program and Windows opens a terminal (PowerShell / Windows
// Terminal) window next to the app, which antivirus heuristics flag as a
// suspicious script host. Debug builds keep the console for log output.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod commands;
mod protocol;
mod self_update;
mod updater;

use cl_app::{App, AppEvent, AppPaths, EventSink};
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent};

/// Forwards app-core events to the webview.
struct TauriSink(tauri::AppHandle);

impl EventSink for TauriSink {
    fn emit(&self, event: AppEvent) {
        if let Err(e) = self.0.emit(event.name(), event.payload()) {
            tracing::debug!(%e, event = event.name(), "event not delivered");
        }
    }
}

/// WebKitGTK's DMA-BUF renderer shows a blank window on some NVIDIA/Wayland
/// setups (PLAN §22). Disable it when the user asked for compatibility
/// rendering, or automatically on NVIDIA + Wayland, unless already decided.
/// (Windows uses WebView2, which needs none of this.)
#[cfg(not(target_os = "linux"))]
fn configure_webkit(_paths: &AppPaths) {}

#[cfg(target_os = "linux")]
fn configure_webkit(paths: &AppPaths) {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some() {
        return;
    }
    let compat =
        cl_project_io::settings::load_settings(&paths.config_dir).is_ok_and(|s| s.performance.compatibility_rendering);
    let nvidia_wayland =
        std::path::Path::new("/proc/driver/nvidia").exists() && std::env::var_os("WAYLAND_DISPLAY").is_some();
    if compat || nvidia_wayland {
        // SAFETY: called at the top of `main`, before any other thread exists,
        // so nothing can read the environment concurrently.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
}

fn handle_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if let tauri::WindowEvent::CloseRequested { api, .. } = event
        && let Some(core) = window.app_handle().try_state::<Arc<App>>()
        && core.has_open_project()
    {
        // Closing while editing returns the user to the projects screen instead of quitting.
        api.prevent_close();
        let _ = window.emit("return_home", ());
    }
}

// Mostly the flat `generate_handler!` registration list of IPC commands.
#[allow(clippy::too_many_lines)]
fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")),
        )
        .init();
    updater::ensure_crypto_provider();
    let paths = AppPaths::from_env();
    configure_webkit(&paths);

    let built = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("cl-frame", protocol::frame)
        .register_asynchronous_uri_scheme_protocol("cl-media", protocol::media)
        .setup(move |app| {
            let sink: Arc<dyn EventSink> = Arc::new(TauriSink(app.handle().clone()));
            app.manage(App::new(paths.clone(), sink, true));
            Ok(())
        })
        .on_window_event(handle_window_event)
        .invoke_handler(tauri::generate_handler![
            commands::list_projects,
            commands::create_project,
            commands::open_project,
            commands::close_project,
            commands::save_project,
            commands::rename_project,
            commands::duplicate_project,
            commands::delete_project,
            commands::get_project_snapshot,
            commands::apply_command,
            commands::begin_transaction,
            commands::commit_transaction,
            commands::rollback_transaction,
            commands::undo,
            commands::redo,
            commands::import_media,
            commands::filmstrip,
            commands::generate_proxy,
            commands::analyze_motion,
            commands::create_multicam,
            commands::set_multicam_view,
            commands::split_at_scenes,
            commands::remove_silences,
            commands::evaluate_frame,
            commands::preview_configure,
            commands::seek,
            commands::play,
            commands::pause,
            commands::set_loop,
            commands::playback_stats,
            commands::get_settings,
            commands::set_settings,
            commands::get_keymap,
            commands::set_keymap,
            commands::probe_encoders,
            commands::list_audio_devices,
            commands::estimate_export,
            commands::start_export,
            commands::cancel_export,
            commands::export_frame,
            commands::export_captions,
            commands::relink_media,
            commands::find_relink_candidates,
            commands::extract_audio,
            commands::cancel_job,
            commands::source_preview,
            commands::list_input_devices,
            commands::set_audio_device,
            commands::measure_loudness,
            commands::detect_beats,
            commands::start_recording,
            commands::stop_recording,
            commands::import_lut,
            commands::list_custom_luts,
            commands::import_sticker,
            commands::list_custom_stickers,
            commands::cache_size_bytes,
            commands::clear_cache,
            commands::set_cover,
            commands::open_path,
            commands::open_url,
            commands::reveal_in_folder,
            commands::app_version,
            commands::check_for_updates,
            commands::update_install_kind,
            commands::install_update,
            commands::list_fonts,
            commands::font_catalog,
            commands::import_fonts,
            commands::reload_fonts,
            commands::measure_text,
        ])
        .build(tauri::generate_context!());

    match built {
        Ok(app) => app.run(|handle, event| {
            if let RunEvent::Exit = event
                && let Some(core) = handle.try_state::<Arc<App>>()
            {
                core.shutdown();
            }
        }),
        Err(e) => {
            tracing::error!(%e, "failed to start Flickline");
            std::process::exit(1);
        }
    }
}
