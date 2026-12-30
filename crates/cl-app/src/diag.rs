//! The log file, the report for a bug report, and safe mode after failed starts.

use crate::{App, Result};
use cl_project_io::settings::AppSettings;
use std::fmt::Write as _;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

const STARTS: &str = "starts";
/// This many starts that did not get far lead to safe mode.
const FAILED: u32 = 2;
const KEEP: u64 = 256 * 1024;

pub fn log_file(state_dir: &Path) -> PathBuf {
    state_dir.join("flickline.log")
}

/// Opens a new log file; the one of the last run stays as `flickline.previous.log`.
pub fn open_log(state_dir: &Path) -> std::io::Result<std::fs::File> {
    std::fs::create_dir_all(state_dir)?;
    let now = log_file(state_dir);
    let _ = std::fs::rename(&now, state_dir.join("flickline.previous.log"));
    std::fs::OpenOptions::new().create(true).append(true).open(now)
}

/// Counts this start. True if the last ones all ended before [`start_went_well`].
pub fn count_start(state_dir: &Path) -> bool {
    let f = state_dir.join(STARTS);
    let before = std::fs::read_to_string(&f).ok().and_then(|t| t.trim().parse::<u32>().ok()).unwrap_or(0);
    let _ = std::fs::create_dir_all(state_dir);
    let _ = std::fs::write(&f, (before.saturating_add(1)).to_string());
    before >= FAILED
}

/// The program ran for a while or was closed properly.
pub fn start_went_well(state_dir: &Path) {
    let _ = std::fs::remove_file(state_dir.join(STARTS));
}

/// What safe mode uses instead of the stored settings: nothing that depends on
/// a graphics driver.
pub(crate) fn safe_settings() -> AppSettings {
    let mut s = AppSettings::default();
    s.performance.gpu_adapter = "software".into();
    s.performance.hw_decode = false;
    s.performance.hw_encode = false;
    s.performance.compatibility_rendering = true;
    s
}

fn tail(path: &Path) -> String {
    let read = || -> std::io::Result<Vec<u8>> {
        let mut f = std::fs::File::open(path)?;
        let len = f.metadata()?.len();
        f.seek(SeekFrom::Start(len.saturating_sub(KEEP)))?;
        let mut b = Vec::new();
        f.read_to_end(&mut b)?;
        Ok(b)
    };
    let text = String::from_utf8_lossy(&read().unwrap_or_default()).into_owned();
    if text.len() as u64 >= KEEP { text.split_once('\n').map_or(text.clone(), |x| x.1.to_owned()) } else { text }
}

/// Absolute paths, file URLs included, become `<path>`.
pub(crate) fn without_paths(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let start = |s: &str, before: Option<char>| -> bool {
        if before.is_some_and(|c| c.is_alphanumeric() || matches!(c, '/' | '.' | '>' | '<' | '\\')) {
            return false;
        }
        let b = s.as_bytes();
        (b.first() == Some(&b'/') && b.get(1).is_some_and(|c| c.is_ascii_alphanumeric() || *c == b'.' || *c >= 0x80))
            || (b.len() > 2 && b[0].is_ascii_alphabetic() && b[1] == b':' && b[2] == b'\\')
            || s.starts_with("\\\\")
            || s.starts_with("file://")
    };
    let mut before = None;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        if start(rest, before) {
            // In quotes a path may hold spaces; elsewhere, up to where the line
            // ends or ordinary text goes on after a file extension is unknown,
            // so all of the line goes.
            let end = match before {
                Some(q @ ('"' | '\'' | '`')) => rest.find([q, '\n']).unwrap_or(rest.len()),
                _ => rest.find('\n').unwrap_or(rest.len()),
            };
            out.push_str("<path>");
            before = Some('>');
            rest = &rest[end..];
        } else {
            out.push(c);
            before = Some(c);
            rest = &rest[c.len_utf8()..];
        }
    }
    out
}

fn system() -> String {
    let mut s = format!("{} {}", std::env::consts::OS, std::env::consts::ARCH);
    if let Ok(t) = std::fs::read_to_string("/etc/os-release")
        && let Some(n) = t.lines().find_map(|l| l.strip_prefix("PRETTY_NAME="))
    {
        let _ = write!(s, ", {}", n.trim_matches('"'));
    }
    if let Ok(k) = std::fs::read_to_string("/proc/sys/kernel/osrelease") {
        let _ = write!(s, ", kernel {}", k.trim());
    }
    for v in ["XDG_SESSION_TYPE", "XDG_CURRENT_DESKTOP"] {
        if let Ok(x) = std::env::var(v) {
            let _ = write!(s, ", {x}");
        }
    }
    if std::env::var_os("FLATPAK_ID").is_some() {
        s.push_str(", Flatpak");
    }
    s
}

fn ffmpeg_version() -> String {
    let out = cl_media::cli::ffmpeg().arg("-version").output();
    let text = out.map_or_default(|o| String::from_utf8_lossy(&o.stdout).into_owned());
    text.lines().next().filter(|l| !l.is_empty()).unwrap_or("not found").to_owned()
}

impl App {
    /// The end of the log of this run.
    pub fn log_text(&self, with_paths: bool) -> String {
        let t = tail(&log_file(&cl_project_io::paths::state_dir()));
        if with_paths { t } else { without_paths(&t) }
    }

    /// Facts about this computer and the open project, for a bug report.
    pub fn diagnostics(&self, version: &str, with_paths: bool) -> Result<String> {
        let mut o = String::new();
        let _ = writeln!(o, "Flickline {version}{}", if self.safe_mode() { " (safe mode)" } else { "" });
        let _ = writeln!(o, "System: {}", system());
        if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
            let line = |k: &str| m.lines().find(|l| l.starts_with(k)).map_or_default(|l| l.replace("  ", ""));
            let _ = writeln!(o, "Memory: {}, {}", line("MemTotal:"), line("MemAvailable:"));
        }
        for a in cl_render::list_adapters() {
            let _ = writeln!(o, "Graphics: {} ({}, {})", a.name, a.backend, a.driver);
        }
        match self.engine.try_get() {
            Some(e) => {
                let _ = writeln!(o, "Used for the preview: {}", e.services.adapter());
                let _ = writeln!(o, "Sound: {}, {} gaps", e.audio.device_name(), e.audio.underruns());
                let s = e.playback.stats();
                let _ = writeln!(
                    o,
                    "Playback: {} pictures, {} dropped, {:.1} ms each",
                    s.rendered, s.dropped, s.avg_render_ms
                );
                let _ = writeln!(o, "Encoders: {}", cl_export::encoder::probe().working.join(", "));
            }
            None => o.push_str("The graphics engine is not running\n"),
        }
        let _ = writeln!(o, "FFmpeg: {}", ffmpeg_version());
        if let Ok(p) = self.snapshot() {
            let clips: usize = p.timeline.tracks.iter().map(|t| t.clips.len()).sum();
            let c = p.settings.canvas;
            let _ = writeln!(
                o,
                "Project: {} clips, {} tracks, {} files, {}x{}",
                clips,
                p.timeline.tracks.len(),
                p.media.len(),
                c.width,
                c.height
            );
        }
        let _ = writeln!(o, "\nSettings:\n{}", serde_json::to_string_pretty(&self.settings()?).unwrap_or_default());
        let log = self.log_text(true);
        let last: Vec<&str> = log.lines().rev().take(80).collect();
        let _ = writeln!(o, "\nLog:");
        for l in last.into_iter().rev() {
            let _ = writeln!(o, "{l}");
        }
        Ok(if with_paths { o } else { without_paths(&o) })
    }
}

/// Writes to the terminal and to the log file.
#[derive(Debug)]
pub struct LogWriter(pub Option<std::fs::File>);

impl Write for &LogWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(f) = &self.0 {
            let _ = (&*f).write_all(buf);
        }
        // Started without a terminal, there is nowhere to write to.
        let _ = std::io::stdout().write_all(buf);
        Ok(buf.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_failed_starts_lead_to_safe_mode() {
        let dir = std::env::temp_dir().join(format!("flickline-starts-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!count_start(&dir));
        assert!(!count_start(&dir));
        assert!(count_start(&dir), "the third one after two failures");
        start_went_well(&dir);
        assert!(!count_start(&dir));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn paths_do_not_leave_the_computer() {
        assert_eq!(without_paths("cannot read /home/me/My film/a.mp4: gone\nnext"), "cannot read <path>\nnext");
        assert_eq!(without_paths(r#""a": "/home/me/x y", "b": 1/2"#), r#""a": "<path>", "b": 1/2"#);
        assert_eq!(without_paths(r"at C:\Users\me\a.mp4"), "at <path>");
        assert_eq!(without_paths("path=/tmp/x"), "path=<path>");
        assert_eq!(without_paths("file:///home/me/a b"), "<path>");
        assert_eq!(without_paths("30 / 1 and a/b"), "30 / 1 and a/b");
    }
}
