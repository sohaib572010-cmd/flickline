//! XDG locations used by Cutline.

use std::path::PathBuf;

fn home() -> PathBuf {
    std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from)
}

fn xdg(var: &str, fallback: &str) -> PathBuf {
    std::env::var_os(var).filter(|v| !v.is_empty()).map_or_else(|| home().join(fallback), PathBuf::from)
}

/// Default projects root: `~/Videos/Cutline/Projects`.
pub fn default_projects_root() -> PathBuf {
    xdg("XDG_VIDEOS_DIR", "Videos").join("Cutline").join("Projects")
}

/// `$XDG_CACHE_HOME/cutline`.
pub fn cache_dir() -> PathBuf {
    xdg("XDG_CACHE_HOME", ".cache").join("cutline")
}

/// `$XDG_CONFIG_HOME/cutline`.
pub fn config_dir() -> PathBuf {
    xdg("XDG_CONFIG_HOME", ".config").join("cutline")
}

/// `$XDG_DATA_HOME/cutline`.
pub fn data_dir() -> PathBuf {
    xdg("XDG_DATA_HOME", ".local/share").join("cutline")
}

/// `$XDG_STATE_HOME/cutline` (logs).
pub fn state_dir() -> PathBuf {
    xdg("XDG_STATE_HOME", ".local/state").join("cutline")
}
