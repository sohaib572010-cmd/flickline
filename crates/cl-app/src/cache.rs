//! The cache of derived files (thumbnails, waveforms, proxies, motion data):
//! its size limit and how it is emptied. What the open project needs stays.

use crate::app::{App, dir_size};
use crate::{AppError, Result};
use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

/// Folders whose entries (a file or a folder each) belong to one media file,
/// named after its content.
/// (`renders` after its project).
const PER_MEDIA: [&str; 6] = ["thumbs", "waveforms", "proxies", "motion", "smooth", "renders"];
/// Pictures of effects and filters: small, made again when needed.
const SHARED: &str = "fxthumbs";

struct Entry {
    path: PathBuf,
    key: String,
    size: u64,
    used: SystemTime,
}

fn entries(root: &Path) -> Vec<Entry> {
    let mut out = Vec::new();
    for sub in PER_MEDIA {
        for e in std::fs::read_dir(root.join(sub)).into_iter().flatten().flatten() {
            let path = e.path();
            let Ok(m) = e.metadata() else { continue };
            // Being written right now.
            if path.extension().is_some_and(|x| x == "partial" || x == "tmp") {
                continue;
            }
            out.push(Entry {
                key: path.file_stem().map_or_default(|s| s.to_string_lossy().into_owned()),
                size: if m.is_dir() { dir_size(&path) } else { m.len() },
                used: m.modified().unwrap_or(SystemTime::UNIX_EPOCH),
                path,
            });
        }
    }
    out
}

fn remove(e: &Entry) -> u64 {
    let r = if e.path.is_dir() { std::fs::remove_dir_all(&e.path) } else { std::fs::remove_file(&e.path) };
    match r {
        Ok(()) => e.size,
        Err(err) => {
            tracing::warn!(path = %e.path.display(), %err, "cannot remove a cache file");
            0
        }
    }
}

impl App {
    /// Names of the entries the open project uses.
    fn cache_in_use(&self) -> HashSet<String> {
        self.project_arc().map_or_default(|p| {
            p.media
                .values()
                .map(|a| if a.content_hash.is_empty() { a.id.to_string() } else { a.content_hash.clone() })
                .chain([p.id.to_string()])
                .collect()
        })
    }

    /// Total bytes stored in the derived cache directory.
    pub fn cache_size_bytes(&self) -> u64 {
        let root = self.derived_root();
        PER_MEDIA.iter().chain([&SHARED]).map(|s| dir_size(&root.join(s))).sum()
    }

    /// Empties the cache, except for what the open project uses. Returns the
    /// bytes freed. Other projects make their files again when they are opened.
    pub fn clear_cache(&self) -> Result<u64> {
        let root = self.derived_root();
        let keep = self.cache_in_use();
        let mut freed: u64 = entries(&root).iter().filter(|e| !keep.contains(&e.key)).map(remove).sum();
        let shared = root.join(SHARED);
        if shared.exists() {
            let n = dir_size(&shared);
            std::fs::remove_dir_all(&shared).map_err(|e| AppError::Internal(e.to_string()))?;
            freed += n;
        }
        Ok(freed)
    }

    /// Marks the open project's entries as recently used.
    pub(crate) fn touch_cache(&self) {
        let root = self.derived_root();
        for key in self.cache_in_use() {
            for (sub, ext) in PER_MEDIA.iter().zip(["", "", ".cljpg", ".clmt", "", ""]) {
                // Folders can only be opened for reading, which is enough on Unix.
                if let Ok(f) = std::fs::File::open(root.join(sub).join(format!("{key}{ext}"))) {
                    let _ = f.set_modified(SystemTime::now());
                }
            }
        }
    }

    /// Removes what was not used for longest until the cache fits its limit.
    pub fn trim_cache(&self) -> Result<u64> {
        let limit = u64::from(self.settings()?.performance.cache_limit_mb) << 20;
        if limit == 0 {
            return Ok(0);
        }
        let mut all = entries(&self.derived_root());
        let mut total: u64 = all.iter().map(|e| e.size).sum();
        if total <= limit {
            return Ok(0);
        }
        let keep = self.cache_in_use();
        all.retain(|e| !keep.contains(&e.key));
        all.sort_by_key(|e| e.used);
        let mut freed = 0;
        for e in &all {
            if total <= limit {
                break;
            }
            let n = remove(e);
            total = total.saturating_sub(n);
            freed += n;
        }
        tracing::info!(freed, "cache trimmed");
        Ok(freed)
    }
}
