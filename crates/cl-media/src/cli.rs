//! Locating and invoking the ffmpeg/ffprobe binaries.

use crate::{MediaError, Result};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Path to a tool, honoring `FLICKLINE_FFMPEG` / `FLICKLINE_FFPROBE`.
pub fn tool(name: &str) -> PathBuf {
    let var = format!("FLICKLINE_{}", name.to_uppercase());
    std::env::var_os(var).map_or_else(|| PathBuf::from(name), PathBuf::from)
}

pub fn ffmpeg() -> Command {
    let mut c = Command::new(tool("ffmpeg"));
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    c.stdin(Stdio::null());
    c
}

pub fn ffprobe() -> Command {
    let mut c = Command::new(tool("ffprobe"));
    c.args(["-hide_banner", "-loglevel", "error"]);
    c.stdin(Stdio::null());
    c
}

/// Runs a command and returns stdout, mapping failures to errors.
pub fn run(mut c: Command) -> Result<Vec<u8>> {
    let out = c.stderr(Stdio::piped()).stdout(Stdio::piped()).output().map_err(|e| MediaError::Tool(e.to_string()))?;
    if !out.status.success() {
        return Err(MediaError::Decode(String::from_utf8_lossy(&out.stderr).trim().to_owned()));
    }
    Ok(out.stdout)
}

/// Lists encoder names compiled into ffmpeg.
pub fn encoders() -> Vec<String> {
    let mut c = ffmpeg();
    c.arg("-encoders");
    run(c).map_or_default(|o| {
        String::from_utf8_lossy(&o)
            .lines()
            .filter_map(|l| {
                let mut it = l.split_whitespace();
                let flags = it.next()?;
                (flags.len() == 6 && (flags.starts_with('V') || flags.starts_with('A')))
                    .then(|| it.next().map(str::to_owned))?
            })
            .collect()
    })
}
