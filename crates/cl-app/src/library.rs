//! What belongs to the user rather than to a project: presets, favourites,
//! recently used items and the custom sticker and LUT files.
//!
//! The UI owns the contents of `library.json`; here it is only kept safe.
use crate::{App, AppError, Result};
use serde_json::{Value, json};
use std::path::{Path, PathBuf};

const FILE: &str = "library.json";
const MAX_PRESET_FILE: u64 = 32 << 20;

impl App {
    fn library_path(&self) -> PathBuf {
        self.paths().data_dir.join(FILE)
    }

    /// The user's library; `null` before anything was stored. A damaged file is
    /// set aside instead of being overwritten by the next change.
    pub fn library(&self) -> Value {
        let path = self.library_path();
        let Ok(bytes) = std::fs::read(&path) else { return Value::Null };
        serde_json::from_slice(&bytes).unwrap_or_else(|e| {
            tracing::warn!(%e, "the library file is damaged; it was kept as library.damaged.json");
            let _ = std::fs::rename(&path, path.with_file_name("library.damaged.json"));
            Value::Null
        })
    }

    pub fn set_library(&self, value: &Value) -> Result<()> {
        if !value.is_object() {
            return Err(AppError::Invalid("the library must be an object".into()));
        }
        Ok(cl_project_io::atomic::write_json_atomic(&self.library_path(), value)?)
    }

    /// Writes presets to a file that another installation can read.
    pub fn export_presets(path: &Path, presets: &Value) -> Result<PathBuf> {
        let path = path.with_extension("flpreset");
        let data = json!({ "flickline": "presets", "version": 1, "presets": presets });
        cl_project_io::atomic::write_json_atomic(&path, &data)?;
        Ok(path)
    }

    pub fn read_presets(path: &Path) -> Result<Value> {
        let bad = |m: &str| AppError::Invalid(format!("{}: {m}", path.display()));
        if std::fs::metadata(path).map_err(|e| bad(&e.to_string()))?.len() > MAX_PRESET_FILE {
            return Err(bad("the file is too large"));
        }
        let bytes = std::fs::read(path).map_err(|e| bad(&e.to_string()))?;
        let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| bad("not a preset file"))?;
        if v["flickline"] != "presets" || !v["presets"].is_array() {
            return Err(bad("not a preset file"));
        }
        Ok(v["presets"].take())
    }

    /// Deletes an imported sticker (`sticker:<file>`) or LUT (`custom:<name>`).
    pub fn delete_custom_asset(&self, id: &str) -> Result<()> {
        let (dir, file) = match id.split_once(':') {
            Some(("sticker", f)) => ("stickers", f.to_owned()),
            Some(("custom", f)) => ("luts", format!("{f}.cube")),
            _ => return Err(AppError::NotFound(id.to_owned())),
        };
        // Only a plain name: never a path out of the folder.
        if Path::new(&file).file_name().is_none_or(|n| n != file.as_str()) {
            return Err(AppError::Invalid(id.to_owned()));
        }
        std::fs::remove_file(self.paths().data_dir.join(dir).join(&file))
            .map_err(|e| AppError::NotFound(format!("{file}: {e}")))
    }
}

/// A name in `dir` that is free, or that already holds the same content.
pub(crate) fn file_for(dir: &Path, stem: &str, ext: &str, content: &[u8]) -> PathBuf {
    let slug: String =
        stem.chars().map(|c| if c.is_alphanumeric() || c == '-' || c == '_' { c } else { '_' }).collect();
    (1..=u32::MAX)
        .map(|n| dir.join(if n == 1 { format!("{slug}.{ext}") } else { format!("{slug}_{n}.{ext}") }))
        .find(|p| std::fs::read(p).map_or(true, |old| old == content))
        .unwrap_or_else(|| dir.join(format!("{slug}.{ext}")))
}
