//! Locating and invoking the ffmpeg/ffprobe binaries.

use crate::{MediaError, Result};
use std::path::PathBuf;
use std::process::{Command, Stdio};

/// Path to a tool. Resolution order:
/// 1. `FLICKLINE_FFMPEG` / `FLICKLINE_FFPROBE`;
/// 2. a copy bundled next to the executable (`<exe dir>/ffmpeg[.exe]` or
///    `<exe dir>/ffmpeg/ffmpeg[.exe]`, how the Windows installer ships it);
/// 3. the bare name, resolved through `PATH`.
pub fn tool(name: &str) -> PathBuf {
    let var = format!("FLICKLINE_{}", name.to_uppercase());
    if let Some(p) = std::env::var_os(var).filter(|v| !v.is_empty()) {
        return PathBuf::from(p);
    }
    let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
    if let Some(dir) = std::env::current_exe().ok().and_then(|e| e.parent().map(std::path::Path::to_path_buf)) {
        for cand in [dir.join(&file), dir.join("ffmpeg").join(&file), dir.join("resources").join("ffmpeg").join(&file)]
        {
            if cand.is_file() {
                return cand;
            }
        }
    }
    PathBuf::from(name)
}

/// A command that never opens a console window (Windows) and never reads stdin.
fn quiet(path: PathBuf) -> Command {
    let mut c = Command::new(path);
    c.stdin(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        c.creation_flags(CREATE_NO_WINDOW);
    }
    c
}

pub fn ffmpeg() -> Command {
    let mut c = quiet(tool("ffmpeg"));
    c.args(["-hide_banner", "-loglevel", "error", "-nostdin"]);
    c
}

pub fn ffprobe() -> Command {
    let mut c = quiet(tool("ffprobe"));
    c.args(["-hide_banner", "-loglevel", "error"]);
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
