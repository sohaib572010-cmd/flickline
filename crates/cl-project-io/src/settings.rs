//! Application settings (`settings.json`) and keymap overrides (`keymap.json`).

use crate::atomic::write_json_atomic;
use crate::{Result, io_err};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum PreviewQuality {
    #[default]
    Full,
    Half,
    Quarter,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct GeneralSettings {
    pub projects_root: Option<String>,
    pub autosave_seconds: u32,
    pub language: String,
    /// Check GitHub Releases for newer versions on startup.
    pub check_updates: bool,
}

impl Default for GeneralSettings {
    fn default() -> Self {
        Self { projects_root: None, autosave_seconds: 2, language: "system".into(), check_updates: true }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct PerformanceSettings {
    /// Adapter name or `auto`.
    pub gpu_adapter: String,
    pub hw_decode: bool,
    pub hw_encode: bool,
    pub preview_quality: PreviewQuality,
    /// Generate proxies automatically for sources at least this tall (0 = off).
    pub proxy_threshold_height: u32,
    pub cache_dir: Option<String>,
    pub cache_limit_mb: u32,
    pub gpu_cache_mb: u32,
    pub cpu_cache_mb: u32,
    /// Sets WEBKIT_DISABLE_DMABUF_RENDERER=1 on next start.
    pub compatibility_rendering: bool,
}

impl Default for PerformanceSettings {
    fn default() -> Self {
        Self {
            gpu_adapter: "auto".into(),
            hw_decode: true,
            hw_encode: true,
            preview_quality: PreviewQuality::Full,
            proxy_threshold_height: 2160,
            cache_dir: None,
            cache_limit_mb: 10 * 1024,
            gpu_cache_mb: 1024,
            cpu_cache_mb: 1536,
            compatibility_rendering: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct AudioSettings {
    pub output_device: Option<String>,
    pub input_device: Option<String>,
    pub scrub_audio: bool,
    /// Moves voice recordings earlier by this much, on top of the measured delay.
    pub record_offset_ms: i32,
}

impl Default for AudioSettings {
    fn default() -> Self {
        Self { output_device: None, input_device: None, scrub_audio: true, record_offset_ms: 0 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct EditingSettings {
    pub image_duration_ms: u32,
    pub transition_duration_ms: u32,
    pub snap_threshold_px: u32,
}

impl Default for EditingSettings {
    fn default() -> Self {
        Self { image_duration_ms: 5000, transition_duration_ms: 500, snap_threshold_px: 8 }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct AppSettings {
    pub general: GeneralSettings,
    pub performance: PerformanceSettings,
    pub audio: AudioSettings,
    pub editing: EditingSettings,
}

/// Command id -> key chords (e.g. `"timeline.split": ["Ctrl+B"]`).
pub type Keymap = BTreeMap<String, Vec<String>>;

fn load_or_default<T: Default + serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    match std::fs::read(path) {
        Ok(b) => Ok(serde_json::from_slice(&b).unwrap_or_else(|e| {
            tracing::warn!(path = %path.display(), %e, "invalid settings file, using defaults");
            T::default()
        })),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(io_err(path)(e)),
    }
}

pub fn load_settings(dir: &Path) -> Result<AppSettings> {
    load_or_default(&dir.join("settings.json"))
}

pub fn save_settings(dir: &Path, s: &AppSettings) -> Result<()> {
    write_json_atomic(&dir.join("settings.json"), s)
}

pub fn load_keymap(dir: &Path) -> Result<Keymap> {
    load_or_default(&dir.join("keymap.json"))
}

pub fn save_keymap(dir: &Path, k: &Keymap) -> Result<()> {
    write_json_atomic(&dir.join("keymap.json"), k)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_and_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(load_settings(d.path()).unwrap(), AppSettings::default());
        let mut s = AppSettings::default();
        assert!(s.general.check_updates);
        s.general.check_updates = false;
        s.editing.snap_threshold_px = 12;
        save_settings(d.path(), &s).unwrap();
        assert_eq!(load_settings(d.path()).unwrap(), s);
        // Existing settings files without `checkUpdates` default to checking on startup.
        std::fs::write(d.path().join("settings.json"), r#"{"general":{"autosaveSeconds":5}}"#).unwrap();
        let legacy = load_settings(d.path()).unwrap();
        assert_eq!(legacy.general.autosave_seconds, 5);
        assert!(legacy.general.check_updates);
        std::fs::write(d.path().join("settings.json"), "garbage").unwrap();
        assert_eq!(load_settings(d.path()).unwrap(), AppSettings::default());
        let mut k = Keymap::new();
        k.insert("timeline.split".into(), vec!["Ctrl+K".into()]);
        save_keymap(d.path(), &k).unwrap();
        assert_eq!(load_keymap(d.path()).unwrap(), k);
    }
}
