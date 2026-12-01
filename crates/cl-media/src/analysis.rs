//! Content analysis via ffmpeg filters: shot (scene) changes and silences.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use cl_core::Time;
use std::path::Path;
use std::process::Stdio;

fn range_args(c: &mut std::process::Command, start: Time, dur: Option<Time>) {
    if start > Time::ZERO {
        c.arg("-ss").arg(format!("{:.6}", start.as_secs_f64()));
    }
    if let Some(d) = dur {
        c.arg("-t").arg(format!("{:.6}", d.as_secs_f64()));
    }
}

/// Runs ffmpeg with `-loglevel info` and returns its stderr.
fn run_stderr(mut c: std::process::Command) -> Result<String> {
    // `ffmpeg()` sets `-loglevel error`; a later `-loglevel` wins.
    c.args(["-f", "null", "-"]).stdout(Stdio::null()).stderr(Stdio::piped());
    let out = c.output().map_err(|e| MediaError::Tool(e.to_string()))?;
    if !out.status.success() {
        return Err(MediaError::Decode(String::from_utf8_lossy(&out.stderr).lines().last().unwrap_or("").to_owned()));
    }
    Ok(String::from_utf8_lossy(&out.stderr).into_owned())
}

/// Source times of shot changes in `[start, start + dur)`. `sensitivity`
/// 0..1 (higher = more cuts; maps to ffmpeg's scene score threshold).
pub fn scene_changes(path: &Path, start: Time, dur: Option<Time>, sensitivity: f32) -> Result<Vec<Time>> {
    let threshold = (0.55 - 0.45 * sensitivity.clamp(0.0, 1.0)).clamp(0.08, 0.6);
    let mut c = ffmpeg();
    c.args(["-loglevel", "info"]);
    range_args(&mut c, start, dur);
    c.arg("-i").arg(path).args(["-an", "-sn", "-vf"]);
    c.arg(format!("scale=320:-2,select='gt(scene,{threshold:.3})',showinfo"));
    let log = run_stderr(c)?;
    Ok(parse_showinfo(&log).into_iter().map(|t| start + Time::from_secs_f64(t)).collect())
}

fn parse_showinfo(log: &str) -> Vec<f64> {
    log.lines()
        .filter(|l| l.contains("Parsed_showinfo"))
        .filter_map(|l| l.split("pts_time:").nth(1)?.split_whitespace().next()?.parse::<f64>().ok())
        .filter(|t| *t > 0.05)
        .collect()
}

/// Silent ranges (source times) in `[start, start + dur)`: audio below
/// `noise_db` for at least `min_secs`.
pub fn silences(
    path: &Path,
    start: Time,
    dur: Option<Time>,
    noise_db: f32,
    min_secs: f32,
) -> Result<Vec<(Time, Time)>> {
    let mut c = ffmpeg();
    c.args(["-loglevel", "info"]);
    range_args(&mut c, start, dur);
    c.arg("-i").arg(path).args(["-vn", "-sn", "-af"]);
    c.arg(format!("silencedetect=noise={noise_db:.1}dB:d={:.3}", min_secs.max(0.05)));
    let log = run_stderr(c)?;
    let total = dur.map(Time::as_secs_f64);
    Ok(parse_silences(&log, total)
        .into_iter()
        .map(|(a, b)| (start + Time::from_secs_f64(a), start + Time::from_secs_f64(b)))
        .collect())
}

fn parse_silences(log: &str, total: Option<f64>) -> Vec<(f64, f64)> {
    let num =
        |l: &str, key: &str| l.split(key).nth(1)?.split_whitespace().next()?.trim_end_matches('|').parse::<f64>().ok();
    let mut out = Vec::new();
    let mut open: Option<f64> = None;
    for l in log.lines().filter(|l| l.contains("silencedetect")) {
        if let Some(s) = num(l, "silence_start:") {
            open = Some(s.max(0.0));
        } else if let Some(e) = num(l, "silence_end:")
            && let Some(s) = open.take()
        {
            out.push((s, e));
        }
    }
    // Silence running to the end of the range.
    if let (Some(s), Some(t)) = (open, total) {
        out.push((s, t));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffmpeg_logs() {
        let log = "[Parsed_showinfo_2 @ 0x1] n:   0 pts:  61440 pts_time:4.0     duration:512\n\
                   [Parsed_showinfo_2 @ 0x1] n:   1 pts:  99840 pts_time:6.5     duration:512\n";
        assert_eq!(parse_showinfo(log), vec![4.0, 6.5]);
        let log = "[silencedetect @ 0x2] silence_start: 1.25\n\
                   [silencedetect @ 0x2] silence_end: 2.75 | silence_duration: 1.5\n\
                   [silencedetect @ 0x2] silence_start: 9.1\n";
        assert_eq!(parse_silences(log, Some(10.0)), vec![(1.25, 2.75), (9.1, 10.0)]);
    }
}
