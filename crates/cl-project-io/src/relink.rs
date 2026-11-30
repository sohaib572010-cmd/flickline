//! Missing-media relink: search a folder for files matching name + size.

use crate::hash::identity_key;
use std::path::{Path, PathBuf};

/// Recursively searches `root` (depth-limited) for a file whose lowercase
/// name equals `name`, preferring an exact size match.
pub fn find_candidate(root: &Path, name: &str, size: Option<u64>, max_depth: usize) -> Option<PathBuf> {
    let target = name.to_lowercase();
    let mut fallback = None;
    let mut stack = vec![(root.to_path_buf(), 0usize)];
    while let Some((dir, depth)) = stack.pop() {
        let Ok(rd) = std::fs::read_dir(&dir) else { continue };
        for e in rd.flatten() {
            let p = e.path();
            if p.is_dir() {
                if depth < max_depth {
                    stack.push((p, depth + 1));
                }
                continue;
            }
            if let Some((n, s)) = identity_key(&p)
                && n == target
            {
                if size.is_none_or(|want| want == s) {
                    return Some(p);
                }
                fallback.get_or_insert(p);
            }
        }
    }
    fallback
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_by_name_and_size() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("x/y")).unwrap();
        std::fs::write(d.path().join("x/Clip.MP4"), b"12345").unwrap();
        std::fs::write(d.path().join("x/y/clip.mp4"), b"123").unwrap();
        let hit = find_candidate(d.path(), "clip.mp4", Some(3), 4).unwrap();
        assert!(hit.ends_with("y/clip.mp4"));
        assert!(find_candidate(d.path(), "none.mp4", None, 4).is_none());
    }
}
