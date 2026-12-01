//! In-app self-update (download → verify signature → install → restart).
//!
//! The version check itself stays in [`crate::updater`] (GitHub Releases API),
//! which works for every package format. This module performs the actual
//! installation through `tauri-plugin-updater` for the formats that can
//! replace themselves:
//!
//! * Windows NSIS installer — the installer runs in passive mode and relaunches the app;
//! * Linux AppImage — the AppImage file is replaced in place;
//! * Linux `.deb` / `.rpm` — installed with `pkexec dpkg -i` / `rpm -U` (password prompt).
//!
//! Portable archives (`.tar.gz`, `.zip`) and Flatpak cannot self-update; the UI
//! falls back to opening the download page for them.
//!
//! Every downloaded artifact is verified against the minisign public key in
//! `tauri.conf.json` (`plugins.updater.pubkey`) before anything is installed,
//! and `requireSignedVersion` rejects artifacts signed for a different version.

use serde::Serialize;
use std::sync::Arc;
use tauri::Manager;
use tauri::ipc::Channel;
use tauri_plugin_updater::UpdaterExt;

/// How this copy of Flickline was installed, as far as updating is concerned.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum InstallKind {
    /// Windows NSIS per-user installer.
    Nsis,
    /// Linux AppImage.
    Appimage,
    /// Debian package (`/usr/bin/flickline` owned by dpkg).
    Deb,
    /// RPM package (`/usr/bin/flickline` owned by rpm).
    Rpm,
    /// Portable archive, Flatpak, development build, … — update by downloading manually.
    Manual,
}

impl InstallKind {
    pub fn can_self_update(self) -> bool {
        self != Self::Manual
    }
}

/// Progress reported to the UI while an update is downloaded and installed.
#[derive(Debug, Clone, Serialize)]
#[serde(tag = "phase", rename_all = "camelCase")]
pub enum UpdateProgress {
    #[serde(rename_all = "camelCase")]
    Downloading {
        downloaded: u64,
        total: Option<u64>,
    },
    Installing,
    Restarting,
}

/// Detects the install kind. The bundle-type marker that the Tauri bundler
/// patches into the executable is necessary but not sufficient: the bundler
/// patches the shared `target/…/flickline` binary in place, so the binaries in
/// the portable archives can carry a stale marker. Each kind is therefore also
/// confirmed from the environment the app is actually running in.
pub fn detect_install_kind() -> InstallKind {
    use tauri::utils::config::BundleType;

    if std::env::var_os("FLATPAK_ID").is_some() || std::path::Path::new("/.flatpak-info").exists() {
        return InstallKind::Manual;
    }
    let Ok(exe) = tauri::utils::platform::current_exe() else {
        return InstallKind::Manual;
    };
    match tauri::utils::platform::bundle_type() {
        Some(BundleType::Nsis) if cfg!(windows) => {
            // The NSIS installer puts its uninstaller next to the executable; the portable zip has none.
            let has_uninstaller = exe.parent().is_some_and(|dir| dir.join("uninstall.exe").is_file());
            if has_uninstaller { InstallKind::Nsis } else { InstallKind::Manual }
        }
        Some(BundleType::AppImage) if cfg!(target_os = "linux") => {
            if std::env::var_os("APPIMAGE").is_some() {
                InstallKind::Appimage
            } else {
                InstallKind::Manual
            }
        }
        Some(kind @ (BundleType::Deb | BundleType::Rpm)) if cfg!(target_os = "linux") => {
            if exe.starts_with("/usr/") {
                if kind == BundleType::Deb { InstallKind::Deb } else { InstallKind::Rpm }
            } else {
                InstallKind::Manual
            }
        }
        _ => InstallKind::Manual,
    }
}

/// Saves and closes the open project and stops background work.
fn shutdown_core(handle: &tauri::AppHandle) {
    if let Some(core) = handle.try_state::<Arc<cl_app::App>>() {
        core.shutdown();
    }
}

/// Downloads, verifies and installs the latest release, then restarts the app.
/// On success this function does not return (the process is replaced).
pub async fn install_latest(handle: tauri::AppHandle, progress: Channel<UpdateProgress>) -> Result<(), String> {
    let kind = detect_install_kind();
    if !kind.can_self_update() {
        return Err("This copy of Flickline cannot update itself; please download the new version.".to_owned());
    }
    crate::updater::ensure_crypto_provider();

    let exit_handle = handle.clone();
    let updater = handle
        .updater_builder()
        // Windows: the installer process replaces us; save the project before it does.
        .on_before_exit(move || shutdown_core(&exit_handle))
        .build()
        .map_err(|e| format!("Updater unavailable: {e}"))?;

    let update = updater
        .check()
        .await
        .map_err(|e| format!("Could not fetch update information: {e}"))?
        .ok_or_else(|| "No update is available for this installation.".to_owned())?;
    tracing::info!(version = %update.version, url = %update.download_url, ?kind, "installing update");

    let mut downloaded: u64 = 0;
    let bytes = update
        .download(
            |chunk, total| {
                downloaded += chunk as u64;
                let _ = progress.send(UpdateProgress::Downloading { downloaded, total });
            },
            || {},
        )
        .await
        .map_err(|e| format!("Download failed: {e}"))?;

    let _ = progress.send(UpdateProgress::Installing);
    // `install` verifies the signature first. On Windows it launches the installer and exits.
    update.install(bytes).map_err(|e| format!("Installation failed: {e}"))?;

    let _ = progress.send(UpdateProgress::Restarting);
    shutdown_core(&handle);
    handle.restart()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dev_builds_are_manual() {
        // Test binaries carry no bundle marker, so they must never try to self-update.
        assert_eq!(detect_install_kind(), InstallKind::Manual);
        assert!(!InstallKind::Manual.can_self_update());
        assert!(InstallKind::Appimage.can_self_update());
    }

    #[test]
    fn progress_serializes_for_the_ui() {
        let json =
            serde_json::to_value(UpdateProgress::Downloading { downloaded: 10, total: Some(20) }).unwrap_or_default();
        assert_eq!(json, serde_json::json!({ "phase": "downloading", "downloaded": 10, "total": 20 }));
        let json = serde_json::to_value(UpdateProgress::Installing).unwrap_or_default();
        assert_eq!(json, serde_json::json!({ "phase": "installing" }));
        assert_eq!(serde_json::to_value(InstallKind::Appimage).unwrap_or_default(), "appimage");
    }
}
