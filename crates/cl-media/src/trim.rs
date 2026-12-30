//! Cutting a part out of a video without encoding it again.

use crate::cli::{ffmpeg, ffprobe, run};
use crate::{MediaError, Result};
use cl_core::{Time, TimeRange};
use std::path::Path;

/// Writes the part of `src` that covers `range` to `dst` by copying packets.
/// Returns the time in `src` where `dst` begins: the keyframe at or before the
/// range. An error means that the file cannot be cut exactly; use all of it.
pub fn copy_range(src: &Path, range: TimeRange, dst: &Path) -> Result<Time> {
    let from = range.start.as_secs_f64().max(0.0);
    let to = (range.start + range.duration).as_secs_f64();
    let key = keyframe_before(src, from)?;
    let whole = picture_at(src, key)?;
    // Printed times are rounded. Exactly the keyframe's time is right for most
    // files; a hair later is needed where rounding fell before it.
    for late in [0.0, 0.00005, 0.0005] {
        let mut c = ffmpeg();
        c.args(["-y", "-ss", &format!("{:.6}", key + late), "-noaccurate_seek", "-i"]).arg(src);
        c.args(["-t", &format!("{:.6}", to - key), "-map", "0:v:0", "-map", "0:a?", "-c", "copy"]).arg(dst);
        if run(c).is_ok() && !whole.is_empty() && picture_at(dst, 0.0).is_ok_and(|p| p == whole) {
            return Ok(Time::from_secs_f64(key));
        }
    }
    let _ = std::fs::remove_file(dst);
    Err(MediaError::Decode("the part does not begin where it should".into()))
}

fn keyframe_before(src: &Path, t: f64) -> Result<f64> {
    let mut c = ffprobe();
    c.args(["-select_streams", "v:0", "-show_entries", "packet=pts_time,flags", "-of", "csv=p=0"]);
    c.args(["-read_intervals", &format!("{:.3}%{:.3}", (t - 30.0).max(0.0), t + 0.001)]).arg(src);
    let out = run(c)?;
    String::from_utf8_lossy(&out)
        .lines()
        .filter_map(|l| l.split_once(',').filter(|(_, f)| f.starts_with('K')))
        .filter_map(|(pts, _)| pts.parse::<f64>().ok())
        .filter(|pts| *pts <= t + 1e-4)
        .fold(None, |best: Option<f64>, x| Some(best.map_or(x, |b| b.max(x))))
        .ok_or_else(|| MediaError::Decode("no keyframe".into()))
}

/// Checksum of the frame shown at `t`.
fn picture_at(path: &Path, t: f64) -> Result<Vec<u8>> {
    let mut c = ffmpeg();
    if t > 0.0 {
        c.args(["-ss", &format!("{:.6}", t - 0.0005)]);
    }
    c.arg("-i").arg(path).args(["-map", "0:v:0", "-frames:v", "1", "-f", "md5", "-"]);
    run(c)
}
