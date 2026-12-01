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

/// Environment variables an AppImage runtime points into its bundle.
const APPIMAGE_VARS: [&str; 10] = [
    "LD_LIBRARY_PATH",
    "PATH",
    "GST_PLUGIN_SYSTEM_PATH",
    "GST_PLUGIN_SYSTEM_PATH_1_0",
    "GIO_MODULE_DIR",
    "GTK_PATH",
    "GTK_EXE_PREFIX",
    "GTK_DATA_PREFIX",
    "GDK_PIXBUF_MODULE_FILE",
    "GTK_IM_MODULE_FILE",
];

/// Value of a path-list variable with every entry inside `appdir` removed
/// (`None` = unset the variable).
fn strip_appdir(value: &str, appdir: &str) -> Option<String> {
    let kept: Vec<&str> = value.split(':').filter(|p| !p.is_empty() && !p.starts_with(appdir)).collect();
    (!kept.is_empty()).then(|| kept.join(":"))
}

/// Running from an AppImage, the runtime points `LD_LIBRARY_PATH` (and
/// GTK/GStreamer paths) at the bundled Ubuntu 22.04 libraries. Inherited by
/// the system's ffmpeg, they make it fail to load on newer distros (e.g.
/// `GNUTLS_3_7_7 not found`): tools must run with the system environment.
fn sanitize_appimage_env(c: &mut Command) {
    let Some(appdir) = std::env::var_os("APPDIR").and_then(|v| v.into_string().ok()).filter(|v| !v.is_empty()) else {
        return;
    };
    let appdir = appdir.trim_end_matches('/').to_owned();
    for var in APPIMAGE_VARS {
        if let Ok(v) = std::env::var(var) {
            match strip_appdir(&v, &appdir) {
                Some(kept) if kept != v => {
                    c.env(var, kept);
                }
                Some(_) => {}
                None => {
                    c.env_remove(var);
                }
            }
        }
    }
}

/// A command that never opens a console window (Windows) and never reads stdin.
fn quiet(path: PathBuf) -> Command {
    let mut c = Command::new(path);
    c.stdin(Stdio::null());
    sanitize_appimage_env(&mut c);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_appimage_entries() {
        let app = "/tmp/.mount_FlickXYZ";
        let v = "/tmp/.mount_FlickXYZ/usr/lib/:/tmp/.mount_FlickXYZ/lib64/:/usr/lib64:";
        assert_eq!(strip_appdir(v, app).as_deref(), Some("/usr/lib64"));
        assert_eq!(strip_appdir("/tmp/.mount_FlickXYZ/usr/lib/:", app), None);
        assert_eq!(strip_appdir("/usr/bin:/bin", app).as_deref(), Some("/usr/bin:/bin"));
    }
}
