//! Numbered pictures (`shot_0001.png`, `shot_0002.png`, …) as one video.

use crate::cli::ffmpeg;
use crate::{MediaError, Result};
use cl_core::Rational;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sequence {
    dir: PathBuf,
    /// File name before and after the number.
    pub prefix: String,
    suffix: String,
    /// Length of a number with leading zeros.
    digits: usize,
    first: u64,
    pub count: u64,
}

impl Sequence {
    /// The run of consecutive numbers `path` belongs to. `None` for a single picture.
    pub fn of(path: &Path) -> Option<Self> {
        let (dir, name) = (path.parent()?, path.file_name()?.to_str()?);
        let stem_len = name.rfind('.')?;
        let end = name[..stem_len].rfind(|c: char| c.is_ascii_digit())? + 1;
        let start = name[..end]
            .rfind(|c: char| !c.is_ascii_digit())
            .map_or(0, |i| i + name[i..].chars().next().map_or(1, char::len_utf8));
        let (prefix, digits, suffix) = (&name[..start], &name[start..end], &name[end..]);
        let n: u64 = digits.parse().ok()?;
        let mut s = Self {
            dir: dir.to_path_buf(),
            prefix: prefix.to_owned(),
            suffix: suffix.to_owned(),
            digits: digits.len(),
            first: n,
            count: 1,
        };
        while s.first > 0 && s.file(s.first - 1).exists() {
            s.first -= 1;
        }
        let mut last = n;
        while s.file(last + 1).exists() {
            last += 1;
        }
        s.count = last - s.first + 1;
        (s.count > 1).then_some(s)
    }

    fn file(&self, n: u64) -> PathBuf {
        self.dir.join(format!("{}{n:0w$}{}", self.prefix, self.suffix, w = self.digits))
    }

    /// Writes all pictures as one video that seeks quickly. Pictures with
    /// transparency keep it.
    pub fn to_video(&self, fps: Rational, dst: &Path, cancel: &AtomicBool) -> Result<()> {
        let alpha = image::open(self.file(self.first))
            .is_ok_and(|i| i.color().has_alpha() && i.to_rgba8().pixels().any(|p| p.0[3] < 255));
        let esc = |s: &str| s.replace('%', "%%");
        let pattern = Path::new(&esc(&self.dir.display().to_string())).join(format!(
            "{}%0{}d{}",
            esc(&self.prefix),
            self.digits,
            esc(&self.suffix)
        ));
        if let Some(d) = dst.parent() {
            std::fs::create_dir_all(d)?;
        }
        let ext = dst.extension().map_or_default(|e| e.to_string_lossy().into_owned());
        let tmp = dst.with_extension(format!("partial.{ext}"));
        let mut c = ffmpeg();
        c.args(["-y", "-f", "image2", "-start_number", &self.first.to_string(), "-framerate"]);
        c.arg(format!("{}/{}", fps.num, fps.den)).arg("-i").arg(pattern);
        let scale = "scale=trunc(iw/2)*2:trunc(ih/2)*2:out_color_matrix=bt709:out_range=tv";
        if alpha {
            c.args(["-vf", &format!("{scale},format=yuva444p10le"), "-c:v", "prores_ks", "-profile:v", "4444"]);
        } else {
            c.args(["-vf", &format!("{scale},format=yuv420p"), "-c:v", "libx264", "-crf", "12"]);
            c.args(["-preset", "fast", "-g", "12"]);
        }
        c.args(["-colorspace", "bt709", "-color_primaries", "bt709", "-color_trc", "bt709"]).arg(&tmp);
        let mut child =
            c.stdout(Stdio::null()).stderr(Stdio::null()).spawn().map_err(|e| MediaError::Tool(e.to_string()))?;
        let ok = loop {
            if cancel.load(Ordering::Acquire) {
                let _ = child.kill();
                let _ = child.wait();
                let _ = std::fs::remove_file(&tmp);
                return Err(MediaError::Cancelled);
            }
            if let Some(st) = child.try_wait()? {
                break st.success();
            }
            std::thread::sleep(Duration::from_millis(50));
        };
        if !ok {
            let _ = std::fs::remove_file(&tmp);
            return Err(MediaError::Decode(format!("cannot read the pictures {}…", self.prefix)));
        }
        Ok(std::fs::rename(&tmp, dst)?)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn finds_the_run_around_a_file() {
        let d = tempfile::tempdir().unwrap();
        for n in [7, 8, 9, 10, 12] {
            std::fs::write(d.path().join(format!("a 2 é{n:04}.png")), b"").unwrap();
        }
        let s = Sequence::of(&d.path().join("a 2 é0009.png")).unwrap();
        assert_eq!((s.first, s.count, s.prefix.as_str()), (7, 4, "a 2 é"));
        assert!(Sequence::of(&d.path().join("a 2 é0012.png")).is_none());
        assert!(Sequence::of(&d.path().join("cover.png")).is_none());
    }
}
