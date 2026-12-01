//! Export pipeline (§14): renderer (Export quality, originals) → GPU I420
//! conversion with asynchronous readback → bounded queue (8 frames) → writer
//! thread → ffmpeg encoder/muxer. Audio is mixed offline first.

use crate::ExportError;
use crate::encoder;
use crate::settings::{AudioSettings, ExportSettings, output_size, video_kbps};
use cl_audio::mixer::{Mixer, PcmSource};
use cl_core::{Time, TimeRange};
use cl_media::cli::ffmpeg;
use cl_model::Project;
use cl_render::{FrameProvider, Quality, RenderOptions, Renderer};
use serde::{Deserialize, Serialize};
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
    pub path: String,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub frames: u64,
    pub seconds: f64,
    pub encoder: String,
    pub realtime_factor: f64,
}

/// Everything the pipeline needs from the engine.
pub struct ExportContext<'a> {
    pub renderer: &'a mut Renderer,
    pub frames: &'a dyn FrameProvider,
    pub pcm: &'a dyn PcmSource,
}

impl std::fmt::Debug for ExportContext<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ExportContext").finish_non_exhaustive()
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
    cancel: &AtomicBool,
) -> Result<(), ExportError> {
    let mixer = Mixer::new();
    let start = range.start.to_samples(48_000);
    let total = range.duration.to_samples(48_000).max(0);
    let mut f = std::io::BufWriter::new(std::fs::File::create(path)?);
    let block = 48_000i64;
    let mut pos = 0;
    while pos < total {
        if cancel.load(Ordering::Acquire) {
            return Err(ExportError::Cancelled);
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

fn output_path(s: &ExportSettings, ext: &str) -> PathBuf {
    let name = if s.name.trim().is_empty() { "export" } else { s.name.trim() };
    Path::new(&s.folder).join(format!("{name}.{ext}"))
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
    std::fs::create_dir_all(&s.folder)?;
    if let Some(v) = &s.video {
        return export_video(p, s, v, range, ctx, progress, cancel);
    }
    if let Some(a) = &s.audio {
        return export_audio_only(p, s, a, range, ctx.pcm, progress, cancel);
    }
    if let Some(g) = &s.gif {
        return export_gif(p, s, g.width, g.fps, range, ctx, progress, cancel);
    }
    Err(ExportError::Empty)
}

const CANCEL_POLL: Duration = Duration::from_millis(25);
const MAX_STDERR_BYTES: usize = 64 << 10;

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
        // Writer thread with a bounded queue (8 frames).
        let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(8);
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
                }
                if abort_t.load(Ordering::Acquire) {
                    return Ok(());
                }
                stdin.flush()
            })
            .map_err(|e| ExportError::Encoder(e.to_string()))?;
        Ok(Self { tx: Some(tx), writer: Some(writer), stderr: Some(stderr), writer_abort, writer_done, child })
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

#[allow(clippy::too_many_arguments)]
fn export_video(
    p: &Project,
    s: &ExportSettings,
    v: &crate::settings::VideoSettings,
    range: TimeRange,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<ExportResult, ExportError> {
    let t0 = Instant::now();
    let (w, h) = output_size(p.settings.canvas.width, p.settings.canvas.height, v.resolution);
    let caps = encoder::probe();
    let enc = encoder::choose(v.codec, s.hw_encode, caps)
        .ok_or_else(|| ExportError::Encoder(format!("no working encoder for {:?}", v.codec)))?;
    let out = output_path(s, v.container.ext());
    let audio_tmp = Path::new(&s.folder).join(format!(".{}.{}.audio.f32", s.name.trim(), std::process::id()));
    let _audio_tmp_guard = TempFile(audio_tmp.clone());
    let has_audio = s.audio.is_some() && p.timeline.clips().any(|c| c.audio().is_some_and(|a| !a.muted));
    if has_audio {
        progress(&Progress { stage: "audio".into(), ..Default::default() });
        let ta = Instant::now();
        mix_audio(p, range, ctx.pcm, &audio_tmp, cancel)?;
        tracing::info!(ms = ta.elapsed().as_millis() as u64, "export audio mixed");
    }
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    let fps = v.fps;
    let fd = Time::frame_duration(fps);
    let total = (range.duration.0 + fd.0 - 1) / fd.0;
    let mut c = ffmpeg();
    c.args(encoder::pre_input_args(&enc));
    c.args(["-y", "-f", "rawvideo", "-pix_fmt", "yuv420p", "-s"])
        .arg(format!("{w}x{h}"))
        .arg("-r")
        .arg(format!("{}/{}", fps.num, fps.den));
    c.args(["-color_range", "tv", "-colorspace", "bt709", "-i", "pipe:0"]);
    if has_audio {
        c.args(["-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&audio_tmp);
    }
    c.args(["-map", "0:v:0"]);
    if has_audio {
        c.args(["-map", "1:a:0"]);
    }
    let kbps = video_kbps(v, w, h);
    c.args(encoder::video_args(&enc, v, kbps));
    if let (true, Some(a)) = (has_audio, &s.audio) {
        let fmt = match (v.container, a.format) {
            (crate::settings::Container::Webm, _) => crate::settings::AudioFormat::Opus,
            (
                _,
                crate::settings::AudioFormat::Opus
                | crate::settings::AudioFormat::Wav
                | crate::settings::AudioFormat::Flac,
            ) if v.container == crate::settings::Container::Mp4 => crate::settings::AudioFormat::Aac,
            (_, f) => f,
        };
        c.args(encoder::audio_args(fmt, a.bitrate_kbps, a.sample_rate));
    }
    c.arg("-frames:v").arg(total.to_string()).arg(&out);
    tracing::info!(encoder = %enc, w, h, kbps, frames = total, "export start");
    let mut encoder = VideoEncoder::spawn(c, out.clone())?;
    let opts = RenderOptions { width: w, height: h, quality: Quality::Export };
    let mut last_report = Instant::now();
    let mut pending: Option<cl_render::PendingReadback> = None;
    let tight = |data: Vec<u8>, w: u32, h: u32| -> Vec<u8> {
        let (ys, cs, ysz, csz, _) = cl_render::I420Frame::layout(w, h);
        if ys == w {
            return data;
        }
        let (cw, ch) = (w / 2, h / 2);
        let mut outb = Vec::with_capacity((w * h + 2 * cw * ch) as usize);
        for r in 0..h {
            outb.extend_from_slice(&data[(r * ys) as usize..(r * ys + w) as usize]);
        }
        for plane in 0..2 {
            let base = ysz + plane * csz;
            for r in 0..ch {
                let o = base + (r * cs) as usize;
                outb.extend_from_slice(&data[o..o + cw as usize]);
            }
        }
        outb
    };
    let mut send_err = false;
    let (mut t_render, mut t_wait, mut t_send) = (Duration::ZERO, Duration::ZERO, Duration::ZERO);
    for k in 0..total {
        if cancel.load(Ordering::Acquire) {
            encoder.abort();
            if let Some(prev) = pending.take() {
                prev.cancel(ctx.renderer.context());
            } else {
                ctx.renderer.wait_idle();
            }
            return Err(ExportError::Cancelled);
        }
        let t = range.start + Time::from_frames(k, fps);
        let ts = Instant::now();
        let f = cl_model::eval::evaluate(p, t);
        let tex = ctx.renderer.render(&f, ctx.frames, opts)?;
        let next = ctx.renderer.read_i420_async(&tex)?;
        t_render += ts.elapsed();
        if cancel.load(Ordering::Acquire) {
            encoder.abort();
            next.cancel(ctx.renderer.context());
            if let Some(prev) = pending.take() {
                prev.cancel(ctx.renderer.context());
            }
            return Err(ExportError::Cancelled);
        }
        if let Some(prev) = pending.replace(next) {
            let (pw, ph) = (prev.width, prev.height);
            let ts = Instant::now();
            let data = prev.wait(ctx.renderer.context())?;
            let frame = tight(data, pw, ph);
            t_wait += ts.elapsed();
            let ts = Instant::now();
            match encoder.send(frame, cancel) {
                SendOutcome::Sent => {}
                SendOutcome::Cancelled => {
                    encoder.abort();
                    if let Some(p_next) = pending.take() {
                        p_next.cancel(ctx.renderer.context());
                    }
                    return Err(ExportError::Cancelled);
                }
                SendOutcome::Disconnected => {
                    send_err = true;
                    break;
                }
            }
            t_send += ts.elapsed();
        }
        if last_report.elapsed().as_millis() >= 250 {
            last_report = Instant::now();
            let el = t0.elapsed().as_secs_f32().max(1e-3);
            let fps_now = (k + 1) as f32 / el;
            progress(&Progress {
                percent: (k + 1) as f32 / total as f32 * 100.0,
                fps: fps_now,
                eta_secs: (total - k - 1) as f32 / fps_now.max(0.1),
                frame: (k + 1) as u64,
                total: total as u64,
                stage: "video".into(),
            });
        }
    }
    if let Some(prev) = pending.take() {
        if send_err {
            prev.cancel(ctx.renderer.context());
        } else if cancel.load(Ordering::Acquire) {
            encoder.abort();
            prev.cancel(ctx.renderer.context());
            return Err(ExportError::Cancelled);
        } else {
            let (pw, ph) = (prev.width, prev.height);
            let data = prev.wait(ctx.renderer.context())?;
            if matches!(encoder.send(tight(data, pw, ph), cancel), SendOutcome::Cancelled) {
                encoder.abort();
                return Err(ExportError::Cancelled);
            }
        }
    }
    tracing::info!(
        render_ms = t_render.as_millis() as u64,
        readback_ms = t_wait.as_millis() as u64,
        encoder_backpressure_ms = t_send.as_millis() as u64,
        "export video stages"
    );
    encoder.finish(&enc, cancel)?;
    let secs = t0.elapsed().as_secs_f64();
    progress(&Progress {
        percent: 100.0,
        fps: total as f32 / secs as f32,
        eta_secs: 0.0,
        frame: total as u64,
        total: total as u64,
        stage: "done".into(),
    });
    Ok(ExportResult {
        path: out.display().to_string(),
        frames: total as u64,
        seconds: secs,
        encoder: enc,
        realtime_factor: range.duration.as_secs_f64() / secs,
    })
}

fn export_audio_only(
    p: &Project,
    s: &ExportSettings,
    a: &AudioSettings,
    range: TimeRange,
    pcm: &dyn PcmSource,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<ExportResult, ExportError> {
    let t0 = Instant::now();
    let out = output_path(s, a.format.ext());
    let tmp = Path::new(&s.folder).join(format!(".{}.{}.audio.f32", s.name.trim(), std::process::id()));
    let _tmp_guard = TempFile(tmp.clone());
    progress(&Progress { stage: "audio".into(), ..Default::default() });
    mix_audio(p, range, pcm, &tmp, cancel)?;
    if cancel.load(Ordering::Acquire) {
        return Err(ExportError::Cancelled);
    }
    let mut c = ffmpeg();
    c.args(["-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&tmp);
    c.args(encoder::audio_args(a.format, a.bitrate_kbps, a.sample_rate)).arg(&out);
    c.stdout(Stdio::null()).stderr(Stdio::piped());
    let mut proc_ = c.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
    let stderr = spawn_stderr_drain(proc_.stderr.take());
    let mut child = Child::new(proc_, out.clone());
    let status = wait_child_cancellable(&mut child, cancel)?;
    let err = stderr.join().unwrap_or_default();
    if !status.success() {
        child.abort();
        return Err(ExportError::Encoder(err.trim().to_owned()));
    }
    child.disarm();
    let secs = t0.elapsed().as_secs_f64();
    Ok(ExportResult {
        path: out.display().to_string(),
        frames: 0,
        seconds: secs,
        encoder: format!("{:?}", a.format),
        realtime_factor: range.duration.as_secs_f64() / secs,
    })
}

#[allow(clippy::too_many_arguments)]
fn export_gif(
    p: &Project,
    s: &ExportSettings,
    width: u32,
    gif_fps: u32,
    range: TimeRange,
    ctx: &mut ExportContext<'_>,
    progress: &mut dyn FnMut(&Progress),
    cancel: &AtomicBool,
) -> Result<ExportResult, ExportError> {
    let t0 = Instant::now();
    let fps = cl_core::Rational::from_int(i64::from(gif_fps.clamp(1, 30)));
    let cw = p.settings.canvas.width.max(2) as f32;
    let ch = p.settings.canvas.height.max(2) as f32;
    let w = (width.clamp(64, 1920) / 2) * 2;
    let h = ((w as f32 * ch / cw / 2.0).round() as u32).max(1) * 2;
    let out = output_path(s, "gif");
    let mut c = ffmpeg();
    c.args(["-y", "-f", "rawvideo", "-pix_fmt", "rgba", "-s"])
        .arg(format!("{w}x{h}"))
        .arg("-r")
        .arg(fps.num.to_string())
        .args(["-i", "pipe:0"]);
    c.args(["-vf", "split[a][b];[a]palettegen=stats_mode=diff[p];[b][p]paletteuse=dither=sierra2_4a"]).arg(&out);
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    let mut proc_ = c.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
    let mut stdin = Some(proc_.stdin.take().ok_or_else(|| ExportError::Encoder("no stdin".into()))?);
    let stderr = spawn_stderr_drain(proc_.stderr.take());
    let mut child = Child::new(proc_, out.clone());
    let fd = Time::frame_duration(fps);
    let total = (range.duration.0 + fd.0 - 1) / fd.0;
    for k in 0..total {
        if cancel.load(Ordering::Acquire) {
            drop(stdin.take());
            child.abort();
            ctx.renderer.wait_idle();
            let _ = stderr.join();
            return Err(ExportError::Cancelled);
        }
        let f = cl_model::eval::evaluate(p, range.start + Time::from_frames(k, fps));
        let (_, _, rgba) = ctx.renderer.render_rgba8(
            &f,
            ctx.frames,
            RenderOptions { width: w, height: h, quality: Quality::Export },
        )?;
        if cancel.load(Ordering::Acquire) {
            drop(stdin.take());
            child.abort();
            ctx.renderer.wait_idle();
            let _ = stderr.join();
            return Err(ExportError::Cancelled);
        }
        if let Some(s_in) = stdin.as_mut() {
            s_in.write_all(&rgba)?;
        }
        progress(&Progress {
            percent: (k + 1) as f32 / total as f32 * 100.0,
            frame: (k + 1) as u64,
            total: total as u64,
            stage: "gif".into(),
            ..Default::default()
        });
    }
    drop(stdin.take());
    let st = match wait_child_cancellable(&mut child, cancel) {
        Ok(st) => st,
        Err(e) => {
            child.abort();
            let _ = stderr.join();
            return Err(e);
        }
    };
    let err = stderr.join().unwrap_or_default();
    if !st.success() {
        child.abort();
        let msg = err.trim();
        return Err(ExportError::Encoder(if msg.is_empty() { "gif encode failed".into() } else { msg.to_owned() }));
    }
    child.disarm();
    let secs = t0.elapsed().as_secs_f64();
    Ok(ExportResult {
        path: out.display().to_string(),
        frames: total as u64,
        seconds: secs,
        encoder: "gif".into(),
        realtime_factor: range.duration.as_secs_f64() / secs,
    })
}

/// Renders a still frame at canvas resolution to PNG/JPEG (by extension).
pub fn export_frame(
    p: &Project,
    t: Time,
    path: &Path,
    renderer: &mut Renderer,
    frames: &dyn FrameProvider,
    width: Option<u32>,
) -> Result<(), ExportError> {
    let cw = p.settings.canvas.width;
    let chh = p.settings.canvas.height;
    let w = width.unwrap_or(cw).clamp(16, 8192);
    let h = ((w as f32 * chh as f32 / cw.max(1) as f32).round() as u32).max(16);
    let f = cl_model::eval::evaluate(p, t);
    let (w, h, rgba) =
        renderer.render_rgba8(&f, frames, RenderOptions { width: w, height: h, quality: Quality::Export })?;
    let img = image::RgbaImage::from_raw(w, h, rgba).ok_or_else(|| ExportError::Encoder("bad frame".into()))?;
    let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_lowercase());
    if ext == "jpg" || ext == "jpeg" {
        image::DynamicImage::ImageRgba8(img).to_rgb8().save(path).map_err(|e| ExportError::Encoder(e.to_string()))?;
    } else {
        img.save(path).map_err(|e| ExportError::Encoder(e.to_string()))?;
    }
    Ok(())
}
