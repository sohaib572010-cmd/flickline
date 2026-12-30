//! Per-user locations used by Flickline.
//!
//! Linux follows the XDG base-directory spec; Windows uses the Known Folder
//! environment (`%APPDATA%`, `%LOCALAPPDATA%`, `%USERPROFILE%\\Videos`).

use std::path::PathBuf;

fn env_dir(var: &str) -> Option<PathBuf> {
    std::env::var_os(var).filter(|v| !v.is_empty()).map(PathBuf::from)
}

/// The user's home directory.
pub fn home() -> PathBuf {
    env_dir("HOME").or_else(|| env_dir("USERPROFILE")).unwrap_or_else(|| PathBuf::from("."))
}

#[cfg(not(windows))]
fn xdg(var: &str, fallback: &str) -> PathBuf {
    env_dir(var).unwrap_or_else(|| home().join(fallback))
}

/// Roaming per-user app data (`%APPDATA%\\Flickline`).
#[cfg(windows)]
fn roaming() -> PathBuf {
    env_dir("APPDATA").unwrap_or_else(|| home().join("AppData").join("Roaming")).join("Flickline")
}

/// Machine-local per-user app data (`%LOCALAPPDATA%\\Flickline`).
#[cfg(windows)]
fn local() -> PathBuf {
    env_dir("LOCALAPPDATA").unwrap_or_else(|| home().join("AppData").join("Local")).join("Flickline")
}

/// Default projects root: `~/Videos/Flickline/Projects`.
pub fn default_projects_root() -> PathBuf {
    #[cfg(windows)]
    let videos = home().join("Videos");
    #[cfg(not(windows))]
    let videos = xdg("XDG_VIDEOS_DIR", "Videos");
    videos.join("Flickline").join("Projects")
}

/// Expands a leading `~` (`~`, `~/x`, `~\\x`) to the home directory.
pub fn expand_home(path: &str) -> PathBuf {
    let p = path.trim();
    if p == "~" {
        return home();
    }
    p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")).map_or_else(|| PathBuf::from(p), |rest| home().join(rest))
}

/// Disposable caches: `$XDG_CACHE_HOME/flickline`, `%LOCALAPPDATA%\\Flickline\\cache`.
pub fn cache_dir() -> PathBuf {
    #[cfg(windows)]
    return local().join("cache");
    #[cfg(not(windows))]
    xdg("XDG_CACHE_HOME", ".cache").join("flickline")
}

/// Settings: `$XDG_CONFIG_HOME/flickline`, `%APPDATA%\\Flickline\\config`.
pub fn config_dir() -> PathBuf {
    #[cfg(windows)]
    return roaming().join("config");
    #[cfg(not(windows))]
    xdg("XDG_CONFIG_HOME", ".config").join("flickline")
}

/// User data (fonts, presets, LUTs): `$XDG_DATA_HOME/flickline`, `%APPDATA%\\Flickline\\data`.
pub fn data_dir() -> PathBuf {
    #[cfg(windows)]
    return roaming().join("data");
    #[cfg(not(windows))]
    xdg("XDG_DATA_HOME", ".local/share").join("flickline")
}

/// Logs: `$XDG_STATE_HOME/flickline`, `%LOCALAPPDATA%\\Flickline\\logs`.
pub fn state_dir() -> PathBuf {
    #[cfg(windows)]
    return local().join("logs");
    #[cfg(not(windows))]
    xdg("XDG_STATE_HOME", ".local/state").join("flickline")
}
