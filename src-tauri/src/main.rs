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

use cl_app::{App, AppEvent, AppPaths, EventSink, diag};
use std::sync::Arc;
use tauri::{Emitter, Manager, RunEvent};

/// A logout, a shutdown and `kill` close the app in order: the project is
/// saved, and the start does not count as a failed one.
#[cfg(target_os = "linux")]
fn close_on_signals(app: &tauri::AppHandle) {
    use tokio::signal::unix::{SignalKind, signal};
    for kind in [SignalKind::hangup(), SignalKind::interrupt(), SignalKind::terminate()] {
        let app = app.clone();
        tauri::async_runtime::spawn(async move {
            if let Ok(mut s) = signal(kind)
                && s.recv().await.is_some()
            {
                app.exit(0);
            }
        });
    }
}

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
/// rendering, or automatically when NVIDIA drives a Wayland display, unless
/// already decided. The fallback copies every repaint through shared memory,
/// which blocks the page for up to three refreshes, so hybrid laptops whose
/// display hangs off the integrated GPU must not get it.
/// (Windows uses WebView2, which needs none of this.)
#[cfg(not(target_os = "linux"))]
fn configure_webkit(_paths: &AppPaths, _safe: bool) {}

#[cfg(target_os = "linux")]
fn configure_webkit(paths: &AppPaths, safe: bool) {
    if std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_some() {
        return;
    }
    let compat = safe
        || cl_project_io::settings::load_settings(&paths.config_dir)
            .is_ok_and(|s| s.performance.compatibility_rendering);
    let nvidia_wayland = std::path::Path::new("/proc/driver/nvidia").exists()
        && std::env::var_os("WAYLAND_DISPLAY").is_some()
        && nvidia_drives_display(std::path::Path::new("/sys/class/drm"));
    if compat || nvidia_wayland {
        // SAFETY: called at the top of `main`, before any other thread exists,
        // so nothing can read the environment concurrently.
        unsafe { std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1") };
    }
}

/// True if an NVIDIA card has a connected display, or if that cannot be told.
#[cfg(target_os = "linux")]
fn nvidia_drives_display(drm: &std::path::Path) -> bool {
    let read = |p: std::path::PathBuf| std::fs::read_to_string(p).unwrap_or_default();
    let mut any = false;
    // Connectors are named `card1-eDP-1` and sit next to their `card1`.
    for e in std::fs::read_dir(drm).into_iter().flatten().flatten() {
        let name = e.file_name().to_string_lossy().into_owned();
        let Some((card, _)) = name.split_once('-') else { continue };
        if read(e.path().join("status")).trim() != "connected" {
            continue;
        }
        any = true;
        if read(drm.join(card).join("device/vendor")).trim() == "0x10de" {
            return true;
        }
    }
    !any
}

fn handle_window_event(window: &tauri::Window, event: &tauri::WindowEvent) {
    if window.label() == commands::PLAYER_WINDOW {
        if matches!(event, tauri::WindowEvent::Destroyed) {
            let _ = window.app_handle().emit("player_window", ());
        }
        return;
    }
    if matches!(event, tauri::WindowEvent::Destroyed) {
        // The picture on the second screen does not outlive the editor.
        window.app_handle().exit(0);
        return;
    }
    if let tauri::WindowEvent::CloseRequested { api, .. } = event
        && let Some(core) = window.app_handle().try_state::<Arc<App>>()
    {
        if core.has_open_project() {
            // Closing while editing returns the user to the projects screen instead of quitting.
            api.prevent_close();
            let _ = window.emit("return_home", ());
        } else if core.exporting() {
            // The window asks first; its answer is `quit_app`.
            api.prevent_close();
            let _ = window.emit("confirm_quit", ());
        }
    }
}

// Mostly the flat `generate_handler!` registration list of IPC commands.
#[allow(clippy::too_many_lines)]
fn main() {
    let paths = AppPaths::from_env();
    let state = cl_project_io::paths::state_dir();
    let safe = diag::count_start(&state) || std::env::args().any(|a| a == "--safe-mode");
    let log = std::sync::Arc::new(diag::LogWriter(diag::open_log(&state).ok()));
    tracing_subscriber::fmt()
        .with_ansi(false)
        .with_writer(log)
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("info,wgpu_core=warn,wgpu_hal=warn,naga=warn")),
        )
        .init();
    updater::ensure_crypto_provider();
    if safe {
        tracing::warn!("safe mode: stored settings and graphics drivers are not used");
    }
    configure_webkit(&paths, safe);
    let well = state.clone();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_secs(90));
        diag::start_went_well(&well);
    });

    let built = tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_updater::Builder::new().build())
        .register_asynchronous_uri_scheme_protocol("cl-frame", protocol::frame)
        .register_asynchronous_uri_scheme_protocol("cl-media", protocol::media)
        .setup(move |app| {
            let sink: Arc<dyn EventSink> = Arc::new(TauriSink(app.handle().clone()));
            let core = App::start(paths.clone(), sink, true, safe);
            app.manage(cl_app::EditQueue::new(&core));
            app.manage(core);
            #[cfg(target_os = "linux")]
            close_on_signals(app.handle());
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
            commands::list_trash,
            commands::restore_project,
            commands::empty_trash,
            commands::get_app_paths,
            commands::get_project_snapshot,
            commands::apply_command,
            commands::begin_transaction,
            commands::commit_transaction,
            commands::rollback_transaction,
            commands::undo,
            commands::redo,
            commands::history,
            commands::history_jump,
            commands::open_scope,
            commands::live_update,
            commands::live_commit,
            commands::live_cancel,
            commands::preview_at,
            commands::import_media,
            commands::filmstrip,
            commands::generate_proxy,
            commands::analyze_motion,
            commands::create_multicam,
            commands::set_multicam_view,
            commands::split_at_scenes,
            commands::remove_silences,
            commands::duck_to_keyframes,
            commands::evaluate_frame,
            commands::preview_configure,
            commands::seek,
            commands::play,
            commands::pause,
            commands::set_loop,
            commands::set_compare,
            commands::render_range,
            commands::clear_rendered,
            commands::rendered_ranges,
            commands::make_smooth,
            commands::fit_grade,
            commands::playback_stats,
            commands::get_settings,
            commands::set_settings,
            commands::get_keymap,
            commands::set_keymap,
            commands::export_caps,
            commands::list_adapters,
            commands::list_audio_devices,
            commands::estimate_export,
            commands::export_target,
            commands::enqueue_export,
            commands::export_jobs,
            commands::export_action,
            commands::quit_app,
            commands::export_still,
            commands::parse_captions,
            commands::read_captions,
            commands::export_captions,
            commands::relink_media,
            commands::find_relink_candidates,
            commands::extract_audio,
            commands::import_sequence,
            commands::check_media,
            commands::ensure_proxies,
            commands::package_project,
            commands::open_package,
            commands::export_timeline,
            commands::import_timeline,
            commands::diagnostics,
            commands::log_text,
            commands::safe_mode,
            commands::list_backups,
            commands::restore_backup,
            commands::list_templates,
            commands::save_template,
            commands::delete_template,
            commands::project_from_template,
            commands::cancel_job,
            commands::source_preview,
            commands::list_input_devices,
            commands::set_audio_device,
            commands::measure_loudness,
            commands::detect_beats,
            commands::arm_recording,
            commands::start_recording,
            commands::stop_recording,
            commands::import_lut,
            commands::list_custom_luts,
            commands::import_sticker,
            commands::list_custom_stickers,
            commands::delete_custom_asset,
            commands::library,
            commands::set_library,
            commands::export_presets,
            commands::read_presets,
            commands::sample_source_color,
            commands::cache_size_bytes,
            commands::clear_cache,
            commands::set_cover,
            commands::write_text,
            commands::read_text,
            commands::open_path,
            commands::open_url,
            commands::reveal_in_folder,
            #[cfg(feature = "bench")]
            commands::bench_project,
            #[cfg(feature = "bench")]
            commands::bench_report,
            commands::app_version,
            commands::check_for_updates,
            commands::update_install_kind,
            commands::install_update,
            commands::open_player_window,
            commands::list_fonts,
            commands::font_catalog,
            commands::import_fonts,
            commands::reload_fonts,
            commands::text_layout,
            commands::sticker_size,
        ])
        .build(tauri::generate_context!());

    match built {
        Ok(app) => app.run(move |handle, event| {
            if let RunEvent::Exit = event
                && let Some(core) = handle.try_state::<Arc<App>>()
            {
                core.shutdown();
                diag::start_went_well(&state);
            }
        }),
        Err(e) => {
            tracing::error!(%e, "failed to start Flickline");
            std::process::exit(1);
        }
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::nvidia_drives_display;

    #[test]
    fn compatibility_rendering_only_where_nvidia_shows_the_picture() {
        let dir = std::env::temp_dir().join(format!("flickline-drm-{}", std::process::id()));
        let put = |p: &str, v: &str| {
            let f = dir.join(p);
            let _ = f.parent().map(std::fs::create_dir_all);
            assert!(std::fs::write(f, v).is_ok());
        };
        assert!(nvidia_drives_display(&dir), "unknown: play safe");
        put("card0/device/vendor", "0x10de\n");
        put("card0-HDMI-A-1/status", "disconnected\n");
        put("card1/device/vendor", "0x8086\n");
        put("card1-eDP-1/status", "connected\n");
        assert!(!nvidia_drives_display(&dir), "hybrid laptop on its own screen");
        put("card0-HDMI-A-1/status", "connected\n");
        assert!(nvidia_drives_display(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
