//! Media content hash: xxh3 of size + mtime + first/last MiB.

use crate::{Result, io_err};
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;
use xxhash_rust::xxh3::Xxh3;

const CHUNK: u64 = 1024 * 1024;

pub fn content_hash(path: &Path) -> Result<String> {
    let meta = std::fs::metadata(path).map_err(io_err(path))?;
    let size = meta.len();
    let mtime =
        meta.modified().ok().and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok()).map_or(0, |d| d.as_nanos());
    let mut h = Xxh3::new();
    h.update(&size.to_le_bytes());
    h.update(&mtime.to_le_bytes());
    let mut f = File::open(path).map_err(io_err(path))?;
    let mut buf = vec![0u8; CHUNK.min(size) as usize];
    f.read_exact(&mut buf).map_err(io_err(path))?;
    h.update(&buf);
    if size > CHUNK {
        let tail = CHUNK.min(size - CHUNK);
        f.seek(SeekFrom::End(-(tail as i64))).map_err(io_err(path))?;
        let mut buf = vec![0u8; tail as usize];
        f.read_exact(&mut buf).map_err(io_err(path))?;
        h.update(&buf);
    }
    Ok(format!("{:032x}", h.digest128()))
}

/// Hash of the file name + size used by relink search (mtime-insensitive).
pub fn identity_key(path: &Path) -> Option<(String, u64)> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    let size = std::fs::metadata(path).ok()?.len();
    Some((name, size))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stable_and_sensitive() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.bin");
        std::fs::write(&a, vec![7u8; 3 * 1024 * 1024]).unwrap();
        let h1 = content_hash(&a).unwrap();
        assert_eq!(h1, content_hash(&a).unwrap());
        let b = d.path().join("b.bin");
        std::fs::write(&b, vec![8u8; 10]).unwrap();
        assert_ne!(h1, content_hash(&b).unwrap());
        assert_eq!(identity_key(&b).unwrap(), ("b.bin".into(), 10));
    }
}
