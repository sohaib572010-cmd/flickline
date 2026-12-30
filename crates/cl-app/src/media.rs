//! Media import and derived resources (PLAN §10.5–10.6).
//!
//! Posters, filmstrip sheets and waveform peaks are generated lazily the first
//! time the UI asks for them (which naturally prioritises what is visible) and
//! cached on disk under `$XDG_CACHE_HOME/flickline/{thumbs,waveforms}/<hash>/`,
//! keyed by the media content hash so they survive project reloads and are
//! shared between projects. Concurrent requests for the same resource wait for
//! one generator instead of spawning duplicate ffmpeg processes.

use crate::{AppError, Result};
use cl_core::{MediaId, Time};
use cl_media::thumbs::{LEVELS_SECS, PER_SHEET, THUMB_H};
use cl_model::{MediaAsset, MediaKind, MediaStatus};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex};

/// Decodes percent-encoded bytes in a `file://` URI path (handles spaces & UTF-8).
pub(crate) fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 1..i + 3])
            && let Ok(b) = u8::from_str_radix(hex, 16)
        {
            out.push(b);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// Normalizes OS-dropped paths (strips `file://` prefix and percent-decodes).
pub fn normalize_import_path(path: &Path) -> PathBuf {
    let s = path.to_string_lossy();
    let trimmed = s.trim();
    if let Some(rest) = trimmed.strip_prefix("file://") {
        let rest = rest.strip_prefix("localhost").unwrap_or(rest);
        PathBuf::from(percent_decode(rest))
    } else {
        PathBuf::from(trimmed)
    }
}

/// Folders deeper than this are not looked into.
const MAX_DEPTH: usize = 8;

/// Files to import, each with the folder it goes into. Of a folder, everything
/// that looks like media is taken, and the folder's name comes along (`a/b`
/// for nested ones).
pub fn expand_import_paths(paths: &[PathBuf]) -> Vec<(PathBuf, Option<String>)> {
    fn walk(dir: &Path, name: &str, depth: usize, out: &mut Vec<(PathBuf, Option<String>)>) {
        let mut entries: Vec<PathBuf> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path())
            .filter(|p| !p.file_name().is_some_and(|n| n.to_string_lossy().starts_with('.')))
            .collect();
        entries.sort();
        for p in entries.iter().filter(|p| p.is_file() && cl_media::looks_like_media(p)) {
            out.push((p.clone(), Some(name.to_owned())));
        }
        for p in entries.iter().filter(|p| p.is_dir() && !p.is_symlink() && depth < MAX_DEPTH) {
            let sub = p.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
            walk(p, &format!("{name}/{sub}"), depth + 1, out);
        }
    }
    let mut out = Vec::new();
    for raw in paths {
        let p = normalize_import_path(raw);
        if p.is_dir() {
            let name = p.file_name().map_or_else(|| "Folder".into(), |n| n.to_string_lossy().into_owned());
            walk(&p, &name, 0, &mut out);
        } else {
            out.push((p, None));
        }
    }
    out
}

/// Probes `path` and builds a media asset (absolute path, content hash).
pub fn asset_for(path: &Path) -> Result<MediaAsset> {
    let norm = normalize_import_path(path);
    let abs = std::fs::canonicalize(&norm).map_err(|e| AppError::NotFound(format!("{}: {e}", norm.display())))?;
    let (kind, info) = cl_media::probe(&abs)?;
    Ok(MediaAsset {
        id: MediaId::new(),
        name: abs.file_name().map_or_default(|n| n.to_string_lossy().into_owned()),
        path: cl_core::plain_path(&abs.to_string_lossy()),
        rel_path: None,
        kind,
        info,
        content_hash: cl_project_io::hash::content_hash(&abs).unwrap_or_default(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    })
}

/// A derived resource served over `cl-media://`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaResource {
    pub bytes: Vec<u8>,
    pub mime: &'static str,
}

/// Filmstrip level for a clip: the finest level that keeps the sheet count small.
pub fn filmstrip_level(duration: Time) -> f64 {
    let secs = duration.as_secs_f64();
    LEVELS_SECS.iter().copied().find(|l| secs / l <= 240.0).unwrap_or(LEVELS_SECS[LEVELS_SECS.len() - 1])
}

/// Thumbnail width for the sheets (`scale=-2:THUMB_H` keeps it even).
pub fn thumb_width(a: &MediaAsset) -> u32 {
    let (w, h) = a.info.display_size();
    if w == 0 || h == 0 {
        return THUMB_H * 16 / 9;
    }
    let w = (f64::from(THUMB_H) * f64::from(w) / f64::from(h)).round() as u32;
    w + w % 2
}

#[derive(Debug, Default)]
pub(crate) struct Derived {
    root: PathBuf,
    locks: Mutex<HashMap<PathBuf, Arc<Mutex<()>>>>,
    /// Generators running now: a new project full of videos must not start one
    /// ffmpeg per file.
    running: Mutex<usize>,
    freed: Condvar,
}

/// Generators that run at the same time.
const GENERATORS: usize = 3;

struct Slot<'a>(&'a Derived);

impl Drop for Slot<'_> {
    fn drop(&mut self) {
        if let Ok(mut n) = self.0.running.lock() {
            *n -= 1;
        }
        self.0.freed.notify_one();
    }
}

fn key_of(a: &MediaAsset) -> String {
    if a.content_hash.is_empty() { a.id.to_string() } else { a.content_hash.clone() }
}

impl Derived {
    pub(crate) fn new(root: PathBuf) -> Self {
        Self { root, locks: Mutex::default(), running: Mutex::new(0), freed: Condvar::new() }
    }

    fn lock_for(&self, p: &Path) -> Arc<Mutex<()>> {
        self.locks
            .lock()
            .map_or_else(|_| Arc::new(Mutex::new(())), |mut m| m.entry(p.to_path_buf()).or_default().clone())
    }

    /// Runs `make` once per `marker` path (a file that exists when done).
    fn once(&self, marker: &Path, make: impl FnOnce() -> Result<()>) -> Result<()> {
        if marker.exists() {
            return Ok(());
        }
        let l = self.lock_for(marker);
        let _g = l.lock().map_err(|_| AppError::Internal("derived cache lock poisoned".into()))?;
        if marker.exists() {
            return Ok(());
        }
        let _slot = self.slot()?;
        make()
    }

    fn slot(&self) -> Result<Slot<'_>> {
        let poisoned = |_| AppError::Internal("derived cache lock poisoned".into());
        let mut n = self.running.lock().map_err(poisoned)?;
        while *n >= GENERATORS {
            n = self.freed.wait(n).map_err(|_| AppError::Internal("derived cache lock poisoned".into()))?;
        }
        *n += 1;
        Ok(Slot(self))
    }

    pub(crate) fn poster(&self, a: &MediaAsset) -> Result<MediaResource> {
        match a.kind {
            MediaKind::Image | MediaKind::AnimatedImage => {
                let bytes = std::fs::read(&a.path).map_err(|e| AppError::NotFound(format!("{}: {e}", a.path)))?;
                let mime = match Path::new(&a.path).extension().map(|e| e.to_string_lossy().to_lowercase()).as_deref() {
                    Some("png" | "apng") => "image/png",
                    Some("gif") => "image/gif",
                    Some("webp") => "image/webp",
                    Some("bmp") => "image/bmp",
                    Some("svg") => "image/svg+xml",
                    Some("avif") => "image/avif",
                    Some("ico") => "image/x-icon",
                    _ => "image/jpeg",
                };
                Ok(MediaResource { bytes, mime })
            }
            MediaKind::Video => {
                let path = self.root.join("thumbs").join(key_of(a)).join("poster.jpg");
                self.once(&path, || {
                    let bytes = cl_media::thumbs::poster(Path::new(&a.path), a.info.duration, 180)?;
                    write_atomic(&path, &bytes)
                })?;
                read(&path, "image/jpeg")
            }
            MediaKind::Audio => Err(AppError::NotFound("audio media has no poster".into())),
        }
    }

    fn sheet_dir(&self, a: &MediaAsset, level: f64) -> PathBuf {
        self.root.join("thumbs").join(key_of(a)).join(format!("l{}", (level * 1000.0).round() as u64))
    }

    /// Generates (once) the filmstrip sheets for `level` and returns their count.
    pub(crate) fn filmstrip(&self, a: &MediaAsset, level: f64) -> Result<usize> {
        if a.kind != MediaKind::Video {
            return Ok(0);
        }
        let dir = self.sheet_dir(a, level);
        let done = dir.join(".done");
        self.once(&done, || {
            let tmp = dir.with_extension("partial");
            let _ = std::fs::remove_dir_all(&tmp);
            cl_media::thumbs::filmstrip(Path::new(&a.path), level, &tmp, level >= 4.0)?;
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::rename(&tmp, &dir).map_err(|e| AppError::Internal(e.to_string()))?;
            std::fs::write(&done, b"").map_err(|e| AppError::Internal(e.to_string()))
        })?;
        Ok(std::fs::read_dir(&dir)
            .map_or(0, |rd| rd.flatten().filter(|e| e.path().extension().is_some_and(|x| x == "jpg")).count()))
    }

    pub(crate) fn sheet(&self, a: &MediaAsset, level: f64, index: usize) -> Result<MediaResource> {
        self.filmstrip(a, level)?;
        read(&self.sheet_dir(a, level).join(format!("sheet_{:03}.jpg", index + 1)), "image/jpeg")
    }

    /// Waveform of both sides, see [`cl_media::waveform`].
    pub(crate) fn waveform(&self, a: &MediaAsset) -> Result<MediaResource> {
        if !a.info.has_audio {
            return Err(AppError::NotFound("media has no audio".into()));
        }
        let file = self.root.join("waveforms").join(key_of(a)).join("stereo.bin");
        self.once(&file, || write_atomic(&file, &cl_media::waveform::generate(Path::new(&a.path))?))?;
        read(&file, "application/octet-stream")
    }
}

fn read(path: &Path, mime: &'static str) -> Result<MediaResource> {
    std::fs::read(path)
        .map(|bytes| MediaResource { bytes, mime })
        .map_err(|e| AppError::NotFound(format!("{}: {e}", path.display())))
}

fn write_atomic(path: &Path, bytes: &[u8]) -> Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| AppError::Internal(e.to_string()))?;
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes).map_err(|e| AppError::Internal(e.to_string()))?;
    std::fs::rename(&tmp, path).map_err(|e| AppError::Internal(e.to_string()))
}

/// Per-sheet thumbnail count (re-exported for the UI contract).
pub const SHEET_THUMBS: u32 = PER_SHEET;

#[cfg(test)]
mod tests {
    use super::*;
    use cl_model::ProbeInfo;

    #[test]
    fn levels_and_widths() {
        assert_eq!(filmstrip_level(Time::from_secs(30)), 0.25);
        assert_eq!(filmstrip_level(Time::from_secs(600)), 4.0);
        assert_eq!(filmstrip_level(Time::from_secs(100_000)), 64.0);
        let mut a = MediaAsset {
            id: MediaId::new(),
            name: "v".into(),
            path: "/v.mp4".into(),
            rel_path: None,
            kind: MediaKind::Video,
            info: ProbeInfo { width: 1920, height: 1080, ..Default::default() },
            content_hash: String::new(),
            status: MediaStatus::Ok,
            proxy: Default::default(),
            bin: None,
            label: None,
            marks: None,
            subclips: Vec::new(),
        };
        assert_eq!(thumb_width(&a), 228);
        a.info.rotation = 90;
        assert_eq!(thumb_width(&a), 72);
    }
}
