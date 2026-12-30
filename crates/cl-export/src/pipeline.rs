//! Export pipeline (§14): renderer (Export quality, originals) → GPU
//! conversion with asynchronous readback → bounded queue (8 frames) → writer
//! thread → ffmpeg encoder/muxer. Audio is mixed offline first. Video is 8-bit
//! I420, or RGB with 16 bits per channel for 10-bit, 4:2:2 and transparency.

use crate::ExportError;
use crate::encoder;
use crate::settings::{
    AnimationFormat, AudioSettings, Bitrate, Container, ExportSettings, GifSettings, ImageFormat, ImageSettings,
    SubtitleMode, VideoSettings, output_size, render_size, target_kbps, video_kbps, video_size,
};
use cl_audio::mixer::{Mixer, PcmSource};
use cl_core::{Rational, Time, TimeRange};
use cl_media::cli::ffmpeg;
use cl_model::captions::{CaptionFormat, cues_of};
use cl_model::{CanvasFill, ClipKind, Project};
use cl_render::{FrameProvider, I420Frame, PendingReadback, Quality, ReadFormat, RenderOptions, Renderer};
use serde::{Deserialize, Serialize};
use std::borrow::Cow;
use std::fmt::Write as _;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Progress {
    pub percent: f32,
    pub fps: f32,
    pub eta_secs: f32,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub frame: u64,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub total: u64,
    pub stage: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    /// The file, or the folder of an image sequence.
    pub path: String,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub frames: u64,
    pub seconds: f64,
    pub encoder: String,
    pub realtime_factor: f64,
    /// Bytes written.
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub size: u64,
    /// What the finished file holds, read back from it, e.g. "1920×1080 h264 + aac".
    pub summary: String,
    /// Something the user should know, e.g. that the encoder was changed.
    pub notice: Option<String>,
}

/// Everything the pipeline needs from the engine.
pub struct ExportContext<'a> {
    pub renderer: &'a mut Renderer,
    pub frames: &'a dyn FrameProvider,
    pub pcm: &'a dyn PcmSource,
    /// While true the export rests.
    pub pause: Option<&'a AtomicBool>,
}

impl std::fmt::Debug for ExportContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportContext").finish_non_exhaustive()
    }
}

/// The ways to stop an export.
#[derive(Clone, Copy)]
struct Control<'a> {
    cancel: &'a AtomicBool,
    pause: Option<&'a AtomicBool>,
}

impl Control<'_> {
    /// Rests while paused. Err = cancelled.
    fn check(&self) -> Result<(), ExportError> {
        loop {
            if self.cancel.load(Ordering::Acquire) {
                return Err(ExportError::Cancelled);
            }
            if !self.pause.is_some_and(|p| p.load(Ordering::Acquire)) {
                return Ok(());
            }
            std::thread::sleep(CANCEL_POLL);
        }
    }
}

fn export_range(p: &Project, s: &ExportSettings) -> TimeRange {
    s.range.unwrap_or_else(|| TimeRange::new(Time::ZERO, p.duration()))
}

/// Mixes the export range to a raw f32le stereo file.
fn mix_audio(
    p: &Project,
    range: TimeRange,
    pcm: &dyn PcmSource,
    path: &Path,
    ctl: Control<'_>,
    progress: &mut dyn FnMut(&Progress),
) -> Result<(), ExportError> {
    let mixer = Mixer::new();
    let start = range.start.to_samples(48_000);
    let total = range.duration.to_samples(48_000).max(0);
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let block = 48_000i64;
    let mut pos = 0;
    while pos < total {
        ctl.check()?;
        if pos % (block * 10) == 0 {
            progress(&Progress { stage: "audio".into(), ..Default::default() });
        }
        let n = block.min(total - pos) as usize;
        let buf = mixer.render(p, start + pos, n, pcm);
        for v in buf {
            f.write_all(&v.to_le_bytes())?;
        }
        pos += n as i64;
    }
    f.flush()?;
    Ok(())
}

/// The file (or folder, for an image sequence) these settings create.
pub fn output_file(s: &ExportSettings) -> Option<PathBuf> {
    let folder = Path::new(&s.folder);
    let ext = if let Some(v) = &s.video {
        v.container.ext()
    } else if let Some(a) = &s.audio {
        a.format.ext()
    } else if let Some(g) = &s.gif {
        g.format.ext()
    } else if s.images.is_some() {
        return Some(folder.join(stem(s)));
    } else {
        return None;
    };
    Some(folder.join(format!("{}.{ext}", stem(s))))
}

fn stem(s: &ExportSettings) -> String {
    cl_core::sanitize_file_name(&s.name, "export")
}

fn same_file(a: &Path, b: &Path) -> bool {
    match (a.canonicalize(), b.canonicalize()) {
        (Ok(a), Ok(b)) => a == b,
        _ => a == b,
    }
}

/// Where an export is written while it runs. The encoder writes a hidden
/// partial file next to the target; only a finished file replaces the target,
/// so cancelling or failing never touches a file that was already there.
struct Output {
    target: PathBuf,
    partial: PathBuf,
    overwrite: bool,
}

impl Output {
    fn new(p: &Project, s: &ExportSettings) -> Result<Self, ExportError> {
        let target = output_file(s).ok_or(ExportError::Empty)?;
        if target.is_dir() && s.overwrite {
            only_our_pictures(&target)?;
        }
        if target.exists() {
            if p.media.values().any(|m| same_file(Path::new(&m.path), &target)) {
                return Err(ExportError::SourceFile(target.display().to_string()));
            }
            if !s.overwrite {
                return Err(ExportError::Exists(target.display().to_string()));
            }
        }
        // A name may contain dots; a folder has no extension.
        let ext = if s.video.is_none() && s.audio.is_none() && s.gif.is_none() {
            String::new()
        } else {
            target.extension().map_or_default(|e| format!(".{}", e.to_string_lossy()))
        };
        let partial = Path::new(&s.folder).join(format!(".{}.{}.partial{ext}", stem(s), std::process::id()));
        Ok(Self { target, partial, overwrite: s.overwrite })
    }

    /// Moves the finished file into place.
    fn commit(&self) -> Result<String, ExportError> {
        if !self.overwrite && self.target.exists() {
            return Err(ExportError::Exists(self.target.display().to_string()));
        }
        // Only a folder of pictures needs to make room; files are replaced.
        if self.partial.is_dir() && self.target.exists() {
            replace_folder(&self.target)?;
        }
        std::fs::rename(&self.partial, &self.target)?;
        Ok(self.target.display().to_string())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        // Still there only when the export did not finish.
        if self.partial.is_dir() {
            let _ = std::fs::remove_dir_all(&self.partial);
        } else {
            let _ = std::fs::remove_file(&self.partial);
        }
    }
}

/// Empties an earlier image sequence. Anything else in the folder stays, and
/// then the folder cannot be replaced.
fn replace_folder(dir: &Path) -> Result<(), ExportError> {
    for f in only_our_pictures(dir)? {
        std::fs::remove_file(f)?;
    }
    std::fs::remove_dir(dir)?;
    Ok(())
}

/// The pictures of an earlier image sequence; an error if the folder holds
/// anything else.
fn only_our_pictures(dir: &Path) -> Result<Vec<PathBuf>, ExportError> {
    if !dir.is_dir() {
        return Err(ExportError::Exists(dir.display().to_string()));
    }
    let name = dir.file_name().map_or_default(|n| n.to_string_lossy().into_owned());
    let ours = |f: &str| {
        f.strip_prefix(&name)
            .and_then(|r| r.strip_prefix('_'))
            .and_then(|r| r.split_once('.'))
            .is_some_and(|(n, ext)| n.bytes().all(|b| b.is_ascii_digit()) && ["png", "jpg", "webp"].contains(&ext))
    };
    let files: Vec<_> = std::fs::read_dir(dir)?.flatten().collect();
    if let Some(other) = files.iter().find(|f| !ours(&f.file_name().to_string_lossy())) {
        return Err(ExportError::Unsupported(format!(
            "{} also holds other files; choose another name",
            other.path().display()
        )));
    }
    Ok(files.iter().map(std::fs::DirEntry::path).collect())
}

fn audio_temp(s: &ExportSettings) -> PathBuf {
    Path::new(&s.folder).join(format!(".{}.{}.audio.f32", stem(s), std::process::id()))
}

/// Runs an export. `progress` is called at most every 250 ms.
pub fn export(
    p: &Project,
    s: &ExportSettings,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<ExportResult, ExportError> {
    let range = export_range(p, s);
    if range.duration <= Time::ZERO {
        return Err(ExportError::Empty);
    }
    crate::compat::check(s)?;
    std::fs::create_dir_all(&s.folder)?;
    let out = Output::new(p, s)?;
    let ctl = Control { cancel, pause: ctx.pause };
    ctl.check()?;
    let p = &adapted(p, s);
    let t0 = Instant::now();
    let done = if let Some(v) = &s.video {
        export_video(p, s, v, &out, range, ctx, progress, ctl)?
    } else if let Some(a) = &s.audio {
        export_audio_only(p, s, a, &out, range, ctx.pcm, progress, ctl)?
    } else if let Some(g) = &s.gif {
        export_animation(p, g, &out, range, ctx, progress, ctl)?
    } else if let Some(i) = &s.images {
        export_images(p, s, i, &out, range, ctx, progress, ctl)?
    } else {
        return Err(ExportError::Empty);
    };
    let path = out.commit()?;
    let secs = t0.elapsed().as_secs_f64();
    progress(&Progress {
        percent: 100.0,
        fps: done.frames as f32 / secs as f32,
        eta_secs: 0.0,
        frame: done.frames,
        total: done.frames,
        stage: "done".into(),
    });
    let (size, summary) = inspect(Path::new(&path));
    Ok(ExportResult {
        path,
        frames: done.frames,
        seconds: secs,
        encoder: done.encoder,
        realtime_factor: range.duration.as_secs_f64() / secs,
        size,
        summary,
        notice: done.notice,
    })
}

struct Done {
    frames: u64,
    encoder: String,
    notice: Option<String>,
}

/// Bytes and contents of a finished export, read from the file itself.
fn inspect(path: &Path) -> (u64, String) {
    if path.is_dir() {
        let files: Vec<u64> = std::fs::read_dir(path)
            .map_or_default(|d| d.flatten().filter_map(|f| f.metadata().ok()).map(|m| m.len()).collect());
        return (files.iter().sum(), format!("{} pictures", files.len()));
    }
    let size = std::fs::metadata(path).map_or(0, |m| m.len());
    let Ok((_, i)) = cl_media::probe(path) else {
        return (size, String::new());
    };
    let mut parts = Vec::new();
    if i.has_video {
        parts.push(format!("{}×{} {}", i.width, i.height, i.video_codec.unwrap_or_default()));
    }
    if let Some(a) = i.audio_codec.filter(|_| i.has_audio) {
        parts.push(a);
    }
    let secs = i.duration.as_secs_f64();
    let time = if secs > 0.0 { format!(", {}:{:04.1}", (secs / 60.0) as u64, secs % 60.0) } else { String::new() };
    (size, format!("{}{time}", parts.join(" + ").trim()))
}

/// The project as these settings want to see it.
fn adapted<'a>(p: &'a Project, s: &ExportSettings) -> Cow<'a, Project> {
    let alpha = s.video.as_ref().is_some_and(|v| v.alpha)
        || s.gif.as_ref().is_some_and(|g| g.alpha)
        || s.images.as_ref().is_some_and(|i| i.alpha && i.format != ImageFormat::Jpeg);
    if !alpha && !s.no_burned_captions {
        return Cow::Borrowed(p);
    }
    let mut p = p.clone();
    if alpha {
        p.settings.background = CanvasFill::Color { color: cl_core::Color::TRANSPARENT };
        // Clips on the main track can bring a background of their own.
        for v in p.timeline.tracks.iter_mut().flat_map(|t| &mut t.clips).filter_map(cl_model::Clip::visual_mut) {
            v.canvas_fill = None;
        }
    }
    if s.no_burned_captions {
        for t in &mut p.timeline.tracks {
            t.clips.retain(|c| !matches!(c.kind, ClipKind::Caption(_)));
        }
    }
    Cow::Owned(p)
}

const CANCEL_POLL: Duration = Duration::from_millis(25);
const MAX_STDERR_BYTES: usize = 64 << 10;
/// Frames waiting for the encoder.
const QUEUE: usize = 8;

/// The preview goes first when the processor is busy.
fn be_nice(proc: Option<&std::process::Child>) {
    #[cfg(unix)]
    if let Some(p) = proc {
        let _ = std::process::Command::new("renice")
            .args(["-n", "10", "-p", &p.id().to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
    #[cfg(not(unix))]
    let _ = proc;
}

/// Removes a temporary file automatically on drop.
struct TempFile(PathBuf);

impl Drop for TempFile {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Manages an `ffmpeg` subprocess and cleans it up (kill + wait + delete partial
/// output) on drop unless explicitly disarmed after a successful encode.
struct Child {
    proc: Option<std::process::Child>,
    out: PathBuf,
    keep_output: bool,
}

impl Child {
    fn new(proc: std::process::Child, out: PathBuf) -> Self {
        Self { proc: Some(proc), out, keep_output: false }
    }

    fn abort(&mut self) {
        if let Some(mut p) = self.proc.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
        if !self.keep_output {
            let _ = std::fs::remove_file(&self.out);
            // An image sequence: the hidden folder this export made.
            if self.out.is_dir() {
                let _ = std::fs::remove_dir_all(&self.out);
            }
        }
    }

    fn try_wait(&mut self) -> std::io::Result<Option<std::process::ExitStatus>> {
        match &mut self.proc {
            Some(p) => {
                let st = p.try_wait()?;
                if st.is_some() {
                    self.proc = None;
                }
                Ok(st)
            }
            None => Ok(None),
        }
    }

    fn disarm(&mut self) {
        self.keep_output = true;
    }
}

impl Drop for Child {
    fn drop(&mut self) {
        self.abort();
    }
}

/// Continuously drains `ffmpeg` stderr in a background thread so a verbose
/// encoder can never deadlock on a full OS pipe buffer.
fn spawn_stderr_drain(stderr: Option<std::process::ChildStderr>) -> std::thread::JoinHandle<String> {
    std::thread::Builder::new()
        .name("export-stderr".into())
        .spawn(move || {
            let Some(mut err) = stderr else {
                return String::new();
            };
            let mut buf = Vec::new();
            let mut chunk = [0u8; 4096];
            while let Ok(n) = err.read(&mut chunk) {
                if n == 0 {
                    break;
                }
                if buf.len() < MAX_STDERR_BYTES {
                    let take = n.min(MAX_STDERR_BYTES - buf.len());
                    buf.extend_from_slice(&chunk[..take]);
                }
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
        .unwrap_or_else(|_| std::thread::spawn(String::new))
}

fn wait_child_cancellable(child: &mut Child, cancel: &AtomicBool) -> Result<std::process::ExitStatus, ExportError> {
    loop {
        if cancel.load(Ordering::Acquire) {
            child.abort();
            return Err(ExportError::Cancelled);
        }
        if let Some(st) = child.try_wait()? {
            return Ok(st);
        }
        std::thread::sleep(CANCEL_POLL);
    }
}

enum SendOutcome {
    Sent,
    Cancelled,
    Disconnected,
}

/// Owns the ffmpeg child process, bounded writer thread, and stderr drainer for
/// video export. Guarantees immediate process termination and thread join on
/// cancel, error, or drop.
struct VideoEncoder {
    tx: Option<crossbeam_channel::Sender<Vec<u8>>>,
    /// Buffers the writer is done with.
    empty: crossbeam_channel::Receiver<Vec<u8>>,
    writer: Option<std::thread::JoinHandle<std::io::Result<()>>>,
    stderr: Option<std::thread::JoinHandle<String>>,
    writer_abort: Arc<AtomicBool>,
    writer_done: Arc<AtomicBool>,
    child: Child,
}

impl VideoEncoder {
    fn spawn(mut cmd: std::process::Command, out: PathBuf) -> Result<Self, ExportError> {
        cmd.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
        let mut proc_ = cmd.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
        let stdin = proc_.stdin.take().ok_or_else(|| ExportError::Encoder("no stdin".into()))?;
        let stderr = spawn_stderr_drain(proc_.stderr.take());
        let child = Child::new(proc_, out);
        be_nice(child.proc.as_ref());
        // Writer thread with a bounded queue.
        let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(QUEUE);
        let (back, empty) = crossbeam_channel::bounded::<Vec<u8>>(QUEUE + 2);
        let writer_abort = Arc::new(AtomicBool::new(false));
        let writer_done = Arc::new(AtomicBool::new(false));
        let abort_t = writer_abort.clone();
        let done_t = writer_done.clone();
        let writer = std::thread::Builder::new()
            .name("export-writer".into())
            .spawn(move || -> std::io::Result<()> {
                struct DoneFlag(Arc<AtomicBool>);
                impl Drop for DoneFlag {
                    fn drop(&mut self) {
                        self.0.store(true, Ordering::Release);
                    }
                }
                let _done = DoneFlag(done_t);
                let mut stdin = std::io::BufWriter::with_capacity(4 << 20, stdin);
                for frame in rx {
                    if abort_t.load(Ordering::Acquire) {
                        return Ok(());
                    }
                    stdin.write_all(&frame)?;
                    let _ = back.try_send(frame);
                }
                if abort_t.load(Ordering::Acquire) {
                    return Ok(());
                }
                stdin.flush()
            })
            .map_err(|e| ExportError::Encoder(e.to_string()))?;
        Ok(Self { tx: Some(tx), empty, writer: Some(writer), stderr: Some(stderr), writer_abort, writer_done, child })
    }

    /// A buffer for the next frame, used before if there is one.
    fn buffer(&self) -> Vec<u8> {
        let mut b = self.empty.try_recv().unwrap_or_default();
        b.clear();
        b
    }

    fn send(&self, mut frame: Vec<u8>, cancel: &AtomicBool) -> SendOutcome {
        let Some(tx) = &self.tx else {
            return SendOutcome::Disconnected;
        };
        loop {
            if cancel.load(Ordering::Acquire) {
                return SendOutcome::Cancelled;
            }
            match tx.send_timeout(frame, CANCEL_POLL) {
                Ok(()) => return SendOutcome::Sent,
                Err(crossbeam_channel::SendTimeoutError::Timeout(f)) => frame = f,
                Err(crossbeam_channel::SendTimeoutError::Disconnected(_)) => return SendOutcome::Disconnected,
            }
        }
    }

    fn abort(&mut self) {
        self.writer_abort.store(true, Ordering::Release);
        drop(self.tx.take());
        // Kill ffmpeg BEFORE joining the writer thread so any blocked write_all
        // returns BrokenPipe immediately instead of waiting for queued frames.
        self.child.abort();
        if let Some(w) = self.writer.take() {
            let _ = w.join();
        }
        if let Some(e) = self.stderr.take() {
            let _ = e.join();
        }
    }

    fn finish(mut self, enc: &str, cancel: &AtomicBool) -> Result<(), ExportError> {
        drop(self.tx.take());
        while !self.writer_done.load(Ordering::Acquire) {
            if cancel.load(Ordering::Acquire) {
                self.abort();
                return Err(ExportError::Cancelled);
            }
            std::thread::sleep(CANCEL_POLL);
        }
        let wres = match self.writer.take() {
            Some(w) => w.join().map_err(|_| ExportError::Encoder("writer panicked".into()))?,
            None => Ok(()),
        };
        let status = match wait_child_cancellable(&mut self.child, cancel) {
            Ok(st) => st,
            Err(e) => {
                self.abort();
                return Err(e);
            }
        };
        let err = self.stderr.take().and_then(|e| e.join().ok()).unwrap_or_default();
        if !status.success() || wres.is_err() {
            self.child.abort();
            return Err(ExportError::Encoder(format!("{enc} failed: {}", err.trim())));
        }
        self.child.disarm();
        Ok(())
    }
}

impl Drop for VideoEncoder {
    fn drop(&mut self) {
        self.abort();
    }
}

/// How frames get from the renderer to ffmpeg.
#[derive(Clone, Copy)]
struct Frames {
    width: u32,
    height: u32,
    fps: Rational,
    total: i64,
    format: ReadFormat,
}

impl Frames {
    fn new(size: (u32, u32), fps: Rational, range: TimeRange, format: ReadFormat) -> Self {
        let fd = Time::frame_duration(fps);
        Self { width: size.0, height: size.1, fps, total: (range.duration.0 + fd.0 - 1) / fd.0, format }
    }

    /// The raw video input of an ffmpeg command.
    fn input(&self, c: &mut std::process::Command) {
        let pix = match self.format {
            ReadFormat::I420 => "yuv420p",
            ReadFormat::Rgba8 => "rgba",
            ReadFormat::Rgba16 => "rgba64le",
        };
        c.args(["-f", "rawvideo", "-pix_fmt", pix, "-s"])
            .arg(format!("{}x{}", self.width, self.height))
            .arg("-r")
            .arg(format!("{}/{}", self.fps.num, self.fps.den));
        if self.format == ReadFormat::I420 {
            c.args(["-color_range", "tv", "-colorspace", "bt709"]);
        }
        c.args(["-i", "pipe:0"]);
    }
}

/// Copies a mapped frame without the padding of its rows.
fn copy_tight(src: &[u8], out: &mut Vec<u8>, w: u32, h: u32, format: ReadFormat) {
    let (ys, cs, ysz, csz, _) = I420Frame::layout(w, h);
    if format != ReadFormat::I420 || ys == w {
        out.extend_from_slice(src);
        return;
    }
    let (w, h, ys, cs) = (w as usize, h as usize, ys as usize, cs as usize);
    out.reserve(w * h * 3 / 2);
    for r in 0..h {
        out.extend_from_slice(&src[r * ys..r * ys + w]);
    }
    for plane in 0..2 {
        let base = ysz + plane * csz;
        for r in 0..h / 2 {
            out.extend_from_slice(&src[base + r * cs..base + r * cs + w / 2]);
        }
    }
}

/// Where a run of [`encode_frames`] sits in the progress bar.
#[derive(Clone, Copy)]
struct Part {
    stage: &'static str,
    from: f32,
    share: f32,
}

const WHOLE: Part = Part { stage: "video", from: 0.0, share: 1.0 };

/// Renders the range and feeds it to `cmd`, which writes `partial`.
#[allow(clippy::too_many_arguments)]
fn encode_frames(
    p: &Project,
    start: Time,
    plan: Frames,
    cmd: std::process::Command,
    partial: &Path,
    name: &str,
    part: Part,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    ctl: Control<'_>,
) -> Result<(), ExportError> {
    let mut encoder = VideoEncoder::spawn(cmd, partial.to_path_buf())?;
    // Ends in order: the encoder is stopped, then the GPU may finish.
    let stop = |encoder: &mut VideoEncoder, pending: &mut Option<PendingReadback>, r: &Renderer| {
        encoder.abort();
        match pending.take() {
            Some(prev) => prev.cancel(r.context()),
            None => r.wait_idle(),
        }
    };
    let opts = RenderOptions { width: plan.width, height: plan.height, quality: Quality::Export };
    let total = plan.total;
    let mut pending: Option<PendingReadback> = None;
    let mut t0 = Instant::now();
    let mut last_report = Instant::now();
    let (mut t_render, mut t_wait, mut t_send) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    let fetch = |prev: PendingReadback, encoder: &VideoEncoder, r: &Renderer| -> Result<Vec<u8>, ExportError> {
        let mut frame = encoder.buffer();
        let (w, h) = (prev.width, prev.height);
        prev.wait_with(r.context(), |src| copy_tight(src, &mut frame, w, h, plan.format))?;
        Ok(frame)
    };
    let mut broken = false;
    // One round more than frames: the last readback is still on its way.
    for k in 0..=total {
        let ts = Instant::now();
        if let Err(e) = ctl.check() {
            stop(&mut encoder, &mut pending, ctx.renderer);
            return Err(e);
        }
        // Time spent paused does not count as slow.
        if ts.elapsed() > CANCEL_POLL {
            t0 += ts.elapsed();
        }
        let ts = Instant::now();
        let next = if k < total {
            let f = cl_model::eval::evaluate(p, start + Time::from_frames(k, plan.fps));
            let tex = ctx.renderer.render(&f, ctx.frames, opts)?;
            Some(ctx.renderer.read_async(&tex, plan.format))
        } else {
            None
        };
        t_render += ts.elapsed();
        if let Some(prev) = std::mem::replace(&mut pending, next) {
            let ts = Instant::now();
            let frame = fetch(prev, &encoder, ctx.renderer)?;
            t_wait += ts.elapsed();
            let ts = Instant::now();
            match encoder.send(frame, ctl.cancel) {
                SendOutcome::Sent => {}
                SendOutcome::Cancelled => {
                    stop(&mut encoder, &mut pending, ctx.renderer);
                    return Err(ExportError::Cancelled);
                }
                SendOutcome::Disconnected => {
                    broken = true;
                    break;
                }
            }
            t_send += ts.elapsed();
        }
        if k < total && last_report.elapsed().as_millis() >= 250 {
            last_report = Instant::now();
            let fps = (k + 1) as f32 / t0.elapsed().as_secs_f32().max(1e-3);
            let after = (1.0 - part.from - part.share).max(0.0) / part.share * total as f32;
            progress(&Progress {
                percent: (part.from + (k + 1) as f32 / total as f32 * part.share) * 100.0,
                fps,
                eta_secs: ((total - k - 1) as f32 + after) / fps.max(0.1),
                frame: (k + 1) as u64,
                total: total as u64,
                stage: part.stage.into(),
            });
        }
    }
    if let Some(prev) = pending.take() {
        prev.cancel(ctx.renderer.context());
    }
    tracing::info!(
        render_ms = t_render.as_millis() as u64,
        readback_ms = t_wait.as_millis() as u64,
        encoder_backpressure_ms = t_send.as_millis() as u64,
        broken,
        "export frames"
    );
    encoder.finish(name, ctl.cancel)
}

/// Chapters and subtitles that travel in files of their own to the muxer.
struct Extras {
    chapters: Option<TempFile>,
    subtitles: Option<TempFile>,
}

fn in_range(range: TimeRange, start: Time, end: Time) -> Option<(Time, Time)> {
    let a = start.max(range.start);
    let b = end.min(range.start + range.duration);
    (b > a).then(|| (a - range.start, b - range.start))
}

fn srt(p: &Project, range: TimeRange) -> Option<String> {
    let mut cues = cues_of(p, None);
    cues.retain_mut(|c| match in_range(range, c.start, c.end) {
        Some((a, b)) => {
            (c.start, c.end) = (a, b);
            true
        }
        None => false,
    });
    (!cues.is_empty()).then(|| cl_model::captions::write(&cues, CaptionFormat::Srt))
}

/// Chapter starts from the markers in the range. The first chapter begins at 0.
fn chapters(p: &Project, range: TimeRange) -> Vec<(Time, Time, String)> {
    let end = range.start + range.duration;
    let mut marks: Vec<(Time, String)> = p
        .timeline
        .markers
        .iter()
        .filter(|m| m.time >= range.start && m.time < end)
        .map(|m| (m.time - range.start, m.label.trim().to_owned()))
        .collect();
    marks.sort_by_key(|m| m.0);
    if marks.is_empty() {
        return Vec::new();
    }
    if marks[0].0 > Time::ZERO {
        marks.insert(0, (Time::ZERO, String::new()));
    }
    let ends: Vec<Time> = marks.iter().skip(1).map(|m| m.0).chain([range.duration]).collect();
    marks
        .into_iter()
        .zip(ends)
        .enumerate()
        .filter(|(_, ((a, _), b))| b > a)
        .map(|(i, ((a, name), b))| (a, b, if name.is_empty() { format!("Chapter {}", i + 1) } else { name }))
        .collect()
}

fn chapter_file(list: &[(Time, Time, String)]) -> String {
    let mut out = String::from(";FFMETADATA1\n");
    for (a, b, name) in list {
        let ms = |t: &Time| (t.as_secs_f64() * 1000.0).round() as i64;
        let mut title = String::new();
        for c in name.chars() {
            if matches!(c, '=' | ';' | '#' | '\\') {
                title.push('\\');
            }
            title.push(if c == '\n' { ' ' } else { c });
        }
        let _ = write!(out, "[CHAPTER]\nTIMEBASE=1/1000\nSTART={}\nEND={}\ntitle={title}\n", ms(a), ms(b));
    }
    out
}

fn temp_file(s: &ExportSettings, ext: &str) -> PathBuf {
    Path::new(&s.folder).join(format!(".{}.{}.{ext}", stem(s), std::process::id()))
}

fn extras(p: &Project, s: &ExportSettings, range: TimeRange) -> Result<Extras, ExportError> {
    let write = |ext: &str, text: String| -> Result<TempFile, ExportError> {
        let f = TempFile(temp_file(s, ext));
        std::fs::write(&f.0, text)?;
        Ok(f)
    };
    let list = if s.chapters { chapters(p, range) } else { Vec::new() };
    let subs = if s.subtitles == SubtitleMode::Track { srt(p, range) } else { None };
    Ok(Extras {
        chapters: if list.is_empty() { None } else { Some(write("chapters.txt", chapter_file(&list))?) },
        subtitles: subs.map(|t| write("subtitles.srt", t)).transpose()?,
    })
}

/// Files of a two-pass encode, all starting with the same name.
struct Stats(PathBuf);

impl Drop for Stats {
    fn drop(&mut self) {
        let (Some(dir), Some(name)) = (self.0.parent(), self.0.file_name()) else { return };
        let name = name.to_string_lossy();
        for f in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            if f.file_name().to_string_lossy().starts_with(&*name) {
                let _ = std::fs::remove_file(f.path());
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn export_video(
    p: &Project,
    s: &ExportSettings,
    v: &VideoSettings,
    out: &Output,
    range: TimeRange,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    ctl: Control<'_>,
) -> Result<Done, ExportError> {
    let canvas = &p.settings.canvas;
    let (w, h) = video_size(canvas.width, canvas.height, v);
    let caps = encoder::probe();
    let mut enc = encoder::choose(v, s.hw_encode, caps).ok_or_else(|| {
        ExportError::Encoder(format!("the installed FFmpeg has no {} encoder", crate::compat::codec_name(v.codec)))
    })?;
    let audio = TempFile(audio_temp(s));
    let has_audio = s.audio.is_some() && p.timeline.clips().any(|c| c.audio().is_some_and(|a| !a.muted));
    if has_audio {
        let ta = Instant::now();
        mix_audio(p, range, ctx.pcm, &audio.0, ctl, progress)?;
        tracing::info!(ms = ta.elapsed().as_millis() as u64, "export audio mixed");
    }
    let sound = s.audio.as_ref().filter(|_| has_audio);
    let extras = extras(p, s, range)?;
    let deep = v.ten_bit || v.alpha || v.codec == crate::settings::VideoCodec::Prores;
    let size = render_size(canvas.width, canvas.height, (w, h), v.fit);
    let shape = (size != (w, h)).then(|| match v.fit {
        crate::settings::FrameFit::Contain => {
            format!("pad={w}:{h}:(ow-iw)/2:(oh-ih)/2:color=black{}", if v.alpha { "@0" } else { "" })
        }
        crate::settings::FrameFit::Cover => format!("crop={w}:{h}"),
    });
    let format = if deep { ReadFormat::Rgba16 } else { ReadFormat::I420 };
    let plan = Frames::new(size, v.fps, range, format);
    let kbps = match v.bitrate {
        Bitrate::TargetSize { mb } => target_kbps(mb, sound, range.duration),
        _ => video_kbps(v, w, h),
    };
    let stats = Stats(temp_file(s, "pass"));
    let mut notice = None;
    loop {
        let command = |pass: encoder::Pass<'_>| {
            let mut c = ffmpeg();
            c.args(encoder::pre_input_args(&enc)).arg("-y");
            plan.input(&mut c);
            let video = encoder::video_args(&enc, v, kbps, deep, shape.as_deref(), pass);
            if matches!(pass, Some((1, _))) {
                c.args(["-map", "0:v:0"]).args(video).args(["-f", "null", "-"]);
                return c;
            }
            let mut inputs = 1;
            let mut maps = vec!["-map".to_owned(), "0:v:0".to_owned()];
            if has_audio {
                c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&audio.0);
                maps.extend(["-map".into(), format!("{inputs}:a:0")]);
                inputs += 1;
            }
            if let Some(f) = &extras.subtitles {
                c.args(["-f", "srt", "-i"]).arg(&f.0);
                maps.extend(["-map".into(), format!("{inputs}:s:0"), "-c:s".into()]);
                maps.push(match v.container {
                    Container::Webm => "webvtt".into(),
                    Container::Mkv => "srt".into(),
                    Container::Mp4 | Container::Mov => "mov_text".into(),
                });
                inputs += 1;
            }
            if let Some(f) = &extras.chapters {
                c.args(["-f", "ffmetadata", "-i"]).arg(&f.0);
                maps.extend(["-map_chapters".into(), inputs.to_string()]);
            }
            c.args(maps).args(video);
            if let Some(a) = sound {
                c.args(encoder::audio_args(a));
            }
            for (k, v) in [("title", &s.tags.title), ("artist", &s.tags.author), ("comment", &s.tags.comment)] {
                if !v.trim().is_empty() {
                    c.arg("-metadata").arg(format!("{k}={}", v.trim()));
                }
            }
            c.args(encoder::container_args(v.container));
            c.arg("-frames:v").arg(plan.total.to_string()).arg(&out.partial);
            c
        };
        tracing::info!(encoder = %enc, w, h, kbps, frames = plan.total, "export start");
        let passes = matches!(v.bitrate, Bitrate::TargetSize { .. }) && encoder::two_pass(&enc);
        let run = |ctx: &mut ExportContext<'_>, progress: &mut dyn FnMut(&Progress)| {
            if passes {
                let first = Part { stage: "analysis", from: 0.0, share: 0.45 };
                let null = temp_file(s, "null");
                encode_frames(
                    p,
                    range.start,
                    plan,
                    command(Some((1, &stats.0))),
                    &null,
                    &enc,
                    first,
                    ctx,
                    progress,
                    ctl,
                )?;
                let second = Part { stage: "video", from: 0.45, share: 0.55 };
                encode_frames(
                    p,
                    range.start,
                    plan,
                    command(Some((2, &stats.0))),
                    &out.partial,
                    &enc,
                    second,
                    ctx,
                    progress,
                    ctl,
                )
            } else {
                encode_frames(p, range.start, plan, command(None), &out.partial, &enc, WHOLE, ctx, progress, ctl)
            }
        };
        match run(ctx, progress) {
            Ok(()) => break,
            Err(ExportError::Encoder(e)) => {
                // Hardware encoders refuse some sizes and settings, or run out of sessions.
                let Some(soft) = encoder::fallback(v.codec, &enc, caps) else {
                    return Err(ExportError::Encoder(e));
                };
                tracing::warn!(%enc, %soft, %e, "hardware encoder failed");
                notice = Some(format!("{enc} did not work, so {soft} was used."));
                enc = soft;
            }
            Err(e) => return Err(e),
        }
    }
    if s.subtitles == SubtitleMode::File
        && let Some(text) = srt(p, range)
    {
        std::fs::write(out.target.with_extension("srt"), text)?;
    }
    Ok(Done { frames: plan.total as u64, encoder: enc, notice })
}

/// Runs an ffmpeg that reads files only.
fn run_ffmpeg(mut c: std::process::Command, partial: &Path, ctl: Control<'_>) -> Result<(), ExportError> {
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut proc_ = c.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
    let stderr = spawn_stderr_drain(proc_.stderr.take());
    let mut child = Child::new(proc_, partial.to_path_buf());
    let status = wait_child_cancellable(&mut child, ctl.cancel)?;
    let err = stderr.join().unwrap_or_default();
    if !status.success() {
        child.abort();
        return Err(ExportError::Encoder(err.trim().to_owned()));
    }
    child.disarm();
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn export_audio_only(
    p: &Project,
    s: &ExportSettings,
    a: &AudioSettings,
    out: &Output,
    range: TimeRange,
    pcm: &dyn PcmSource,
    progress: &mut dyn FnMut(&Progress),
    ctl: Control<'_>,
) -> Result<Done, ExportError> {
    let tmp = TempFile(audio_temp(s));
    mix_audio(p, range, pcm, &tmp.0, ctl, progress)?;
    let mut c = ffmpeg();
    c.args(["-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&tmp.0);
    c.args(encoder::audio_args(a));
    for (k, v) in [("title", &s.tags.title), ("artist", &s.tags.author), ("comment", &s.tags.comment)] {
        if !v.trim().is_empty() {
            c.arg("-metadata").arg(format!("{k}={}", v.trim()));
        }
    }
    c.arg(&out.partial);
    run_ffmpeg(c, &out.partial, ctl)?;
    Ok(Done { frames: 0, encoder: encoder::audio_encoder(a.format).into(), notice: None })
}

fn export_animation(
    p: &Project,
    g: &GifSettings,
    out: &Output,
    range: TimeRange,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    ctl: Control<'_>,
) -> Result<Done, ExportError> {
    let fps = Rational::from_int(i64::from(g.fps.clamp(1, 50)));
    let (cw, ch) = (p.settings.canvas.width.max(2) as f32, p.settings.canvas.height.max(2) as f32);
    let w = (g.width.clamp(64, 1920) / 2) * 2;
    let h = ((w as f32 * ch / cw / 2.0).round() as u32).max(8) * 2;
    let plan = Frames::new((w, h), fps, range, ReadFormat::Rgba8);
    let mut c = ffmpeg();
    c.arg("-y");
    plan.input(&mut c);
    let name = match g.format {
        AnimationFormat::Gif => {
            let dither = if g.no_dither { "none" } else { "sierra2_4a" };
            // Transparency needs a palette entry of its own.
            let palette = if g.alpha { "reserve_transparent=1" } else { "stats_mode=diff:reserve_transparent=0" };
            c.arg("-vf").arg(format!(
                "split[a][b];[a]palettegen={palette}[p];[b][p]paletteuse=dither={dither}:alpha_threshold=128"
            ));
            c.args(["-loop", if g.once { "-1" } else { "0" }]);
            "gif"
        }
        AnimationFormat::Webp => {
            c.args([
                "-c:v",
                "libwebp_anim",
                "-quality",
                "80",
                "-pix_fmt",
                if g.alpha { "yuva420p" } else { "yuv420p" },
            ]);
            c.args(["-loop", if g.once { "1" } else { "0" }]);
            "libwebp_anim"
        }
        AnimationFormat::Apng => {
            c.args(["-c:v", "apng", "-f", "apng", "-pix_fmt", if g.alpha { "rgba" } else { "rgb24" }]);
            c.args(["-plays", if g.once { "1" } else { "0" }]);
            "apng"
        }
    };
    c.arg(&out.partial);
    encode_frames(p, range.start, plan, c, &out.partial, name, WHOLE, ctx, progress, ctl)?;
    Ok(Done { frames: plan.total as u64, encoder: name.into(), notice: None })
}

#[allow(clippy::too_many_arguments)]
fn export_images(
    p: &Project,
    s: &ExportSettings,
    i: &ImageSettings,
    out: &Output,
    range: TimeRange,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    ctl: Control<'_>,
) -> Result<Done, ExportError> {
    let size = output_size(p.settings.canvas.width, p.settings.canvas.height, i.resolution);
    let plan = Frames::new(size, i.fps, range, ReadFormat::Rgba8);
    std::fs::create_dir_all(&out.partial)?;
    let mut c = ffmpeg();
    c.arg("-y");
    plan.input(&mut c);
    let alpha = i.alpha;
    match i.format {
        ImageFormat::Png => c.args(["-c:v", "png", "-pix_fmt", if alpha { "rgba" } else { "rgb24" }]),
        ImageFormat::Jpeg => c.args(["-c:v", "mjpeg", "-q:v", "2", "-pix_fmt", "yuvj444p"]),
        ImageFormat::Webp => {
            c.args(["-c:v", "libwebp", "-quality", "90", "-pix_fmt", if alpha { "yuva420p" } else { "yuv420p" }])
        }
    };
    // The pattern takes `%` for its number.
    let digits = plan.total.to_string().len().max(5);
    let pattern = format!("{}_%0{digits}d.{}", stem(s).replace('%', "%%"), i.format.ext());
    let dir = out.partial.display().to_string().replace('%', "%%");
    c.args(["-f", "image2", "-start_number", "1"]).arg(Path::new(&dir).join(pattern));
    encode_frames(p, range.start, plan, c, &out.partial, "images", WHOLE, ctx, progress, ctl)?;
    Ok(Done { frames: plan.total as u64, encoder: i.format.ext().into(), notice: None })
}

/// Renders the frame at `t` (`width` defaults to the canvas width).
pub fn render_still(
    p: &Project,
    t: Time,
    renderer: &mut Renderer,
    frames: &dyn FrameProvider,
    width: Option<u32>,
) -> Result<image::RgbaImage, ExportError> {
    let cw = p.settings.canvas.width;
    let chh = p.settings.canvas.height;
    let w = width.unwrap_or(cw).clamp(16, 8192);
    let h = ((w as f32 * chh as f32 / cw.max(1) as f32).round() as u32).max(16);
    let f = cl_model::eval::evaluate(p, t);
    let (w, h, rgba) =
        renderer.render_rgba8(&f, frames, RenderOptions { width: w, height: h, quality: Quality::Export })?;
    image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| ExportError::Encoder("bad frame".into()))
}

/// Renders a still frame at canvas resolution to PNG, JPEG or WebP (by extension).
pub fn export_frame(
    p: &Project,
    t: Time,
    path: &Path,
    renderer: &mut Renderer,
    frames: &dyn FrameProvider,
    width: Option<u32>,
) -> Result<(), ExportError> {
    let img = render_still(p, t, renderer, frames, width)?;
    let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_lowercase());
    if ext == "jpg" || ext == "jpeg" {
        image::DynamicImage::ImageRgba8(img).to_rgb8().save(path).map_err(|e| ExportError::Encoder(e.to_string()))?;
    } else {
        img.save(path).map_err(|e| ExportError::Encoder(e.to_string()))?;
    }
    Ok(())
}
