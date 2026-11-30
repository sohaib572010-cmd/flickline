//! Filmstrip sprite sheets (§10.5) and poster frames via ffmpeg.
//!
//! One ffmpeg pass per level decodes the file once and tiles thumbnails into
//! JPEG sheets of `PER_SHEET` frames (64 px high, 2x = 128 px). Coarse levels
//! decode keyframes only (`-skip_frame nokey`) which is much faster.

use crate::Result;
use crate::cli::{ffmpeg, run};
use cl_core::Time;
use std::path::{Path, PathBuf};

pub const LEVELS_SECS: [f64; 5] = [0.25, 1.0, 4.0, 16.0, 64.0];
pub const PER_SHEET: u32 = 20;
pub const THUMB_H: u32 = 128;

/// Generates sheets `sheet_000.jpg…` for `level_secs` into `dir`.
pub fn filmstrip(path: &Path, level_secs: f64, dir: &Path, keyframes_only: bool) -> Result<Vec<PathBuf>> {
    std::fs::create_dir_all(dir)?;
    let mut c = ffmpeg();
    if keyframes_only {
        c.args(["-skip_frame", "nokey"]);
    }
    c.arg("-i").arg(path).args(["-an", "-sn", "-vf"]);
    c.arg(format!("fps=1/{level_secs},scale=-2:{THUMB_H}:flags=fast_bilinear,tile={PER_SHEET}x1"));
    c.args(["-fps_mode", "vfr", "-q:v", "5", "-f", "image2"]).arg(dir.join("sheet_%03d.jpg"));
    run(c)?;
    let mut out: Vec<PathBuf> = std::fs::read_dir(dir)?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
        .collect();
    out.sort();
    Ok(out)
}

/// Poster frame at 10% (or the first frame for short clips) as JPEG bytes.
pub fn poster(path: &Path, duration: Time, height: u32) -> Result<Vec<u8>> {
    let t = if duration > Time::from_secs(2) { duration.as_secs_f64() * 0.1 } else { 0.0 };
    let mut c = ffmpeg();
    c.arg("-ss").arg(format!("{t:.3}")).arg("-i").arg(path);
    c.args(["-frames:v", "1", "-an", "-vf"])
        .arg(format!("scale=-2:{height}"))
        .args(["-q:v", "4", "-f", "image2", "-c:v", "mjpeg", "pipe:1"]);
    run(c)
}
