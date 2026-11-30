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
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::Stdio;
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
        if cancel.load(Ordering::Relaxed) {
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

struct Child(std::process::Child, PathBuf);

impl Child {
    fn abort(mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
        let _ = std::fs::remove_file(&self.1);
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
    let has_audio = s.audio.is_some() && p.timeline.clips().any(|c| c.audio().is_some_and(|a| !a.muted));
    if has_audio {
        progress(&Progress { stage: "audio".into(), ..Default::default() });
        let ta = Instant::now();
        mix_audio(p, range, ctx.pcm, &audio_tmp, cancel)?;
        tracing::info!(ms = ta.elapsed().as_millis() as u64, "export audio mixed");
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
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::piped());
    tracing::info!(encoder = %enc, w, h, kbps, frames = total, "export start");
    let mut child = c.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
    let stdin = child.stdin.take().ok_or_else(|| ExportError::Encoder("no stdin".into()))?;
    let stderr = child.stderr.take();
    let child = Child(child, out.clone());
    // Writer thread with a bounded queue (8 frames).
    let (tx, rx) = crossbeam_channel::bounded::<Vec<u8>>(8);
    let writer = std::thread::Builder::new()
        .name("export-writer".into())
        .spawn(move || -> std::io::Result<()> {
            let mut stdin = std::io::BufWriter::with_capacity(4 << 20, stdin);
            for frame in rx {
                stdin.write_all(&frame)?;
            }
            stdin.flush()
        })
        .map_err(|e| ExportError::Encoder(e.to_string()))?;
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
        if cancel.load(Ordering::Relaxed) {
            drop(tx);
            let _ = writer.join();
            child.abort();
            let _ = std::fs::remove_file(&audio_tmp);
            return Err(ExportError::Cancelled);
        }
        let t = range.start + Time::from_frames(k, fps);
        let ts = Instant::now();
        let f = cl_model::eval::evaluate(p, t);
        let tex = ctx.renderer.render(&f, ctx.frames, opts)?;
        let next = ctx.renderer.read_i420_async(&tex)?;
        t_render += ts.elapsed();
        if let Some(prev) = pending.replace(next) {
            let (pw, ph) = (prev.width, prev.height);
            let ts = Instant::now();
            let data = prev.wait(ctx.renderer.context())?;
            let frame = tight(data, pw, ph);
            t_wait += ts.elapsed();
            let ts = Instant::now();
            if tx.send(frame).is_err() {
                send_err = true;
                break;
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
    if let Some(prev) = pending.take()
        && !send_err
    {
        let (pw, ph) = (prev.width, prev.height);
        let data = prev.wait(ctx.renderer.context())?;
        let _ = tx.send(tight(data, pw, ph));
    }
    drop(tx);
    tracing::info!(
        render_ms = t_render.as_millis() as u64,
        readback_ms = t_wait.as_millis() as u64,
        encoder_backpressure_ms = t_send.as_millis() as u64,
        "export video stages"
    );
    let wres = writer.join().map_err(|_| ExportError::Encoder("writer panicked".into()))?;
    let Child(mut proc_, _) = child;
    let status = proc_.wait()?;
    let _ = std::fs::remove_file(&audio_tmp);
    if !status.success() || wres.is_err() {
        let mut err = String::new();
        if let Some(mut e) = stderr {
            let _ = std::io::Read::read_to_string(&mut e, &mut err);
        }
        let _ = std::fs::remove_file(&out);
        return Err(ExportError::Encoder(format!("{enc} failed: {}", err.trim())));
    }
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
    progress(&Progress { stage: "audio".into(), ..Default::default() });
    mix_audio(p, range, pcm, &tmp, cancel)?;
    let mut c = ffmpeg();
    c.args(["-y", "-f", "f32le", "-ar", "48000", "-ac", "2", "-i"]).arg(&tmp);
    c.args(encoder::audio_args(a.format, a.bitrate_kbps, a.sample_rate)).arg(&out);
    let r = cl_media::cli::run(c);
    let _ = std::fs::remove_file(&tmp);
    r.map_err(|e| ExportError::Encoder(e.to_string()))?;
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
    c.stdin(Stdio::piped()).stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = c.spawn().map_err(|e| ExportError::Encoder(e.to_string()))?;
    let mut stdin = child.stdin.take().ok_or_else(|| ExportError::Encoder("no stdin".into()))?;
    let fd = Time::frame_duration(fps);
    let total = (range.duration.0 + fd.0 - 1) / fd.0;
    for k in 0..total {
        if cancel.load(Ordering::Relaxed) {
            Child(child, out).abort();
            return Err(ExportError::Cancelled);
        }
        let f = cl_model::eval::evaluate(p, range.start + Time::from_frames(k, fps));
        let (_, _, rgba) = ctx.renderer.render_rgba8(
            &f,
            ctx.frames,
            RenderOptions { width: w, height: h, quality: Quality::Export },
        )?;
        stdin.write_all(&rgba)?;
        progress(&Progress {
            percent: (k + 1) as f32 / total as f32 * 100.0,
            frame: (k + 1) as u64,
            total: total as u64,
            stage: "gif".into(),
            ..Default::default()
        });
    }
    drop(stdin);
    let st = child.wait()?;
    if !st.success() {
        return Err(ExportError::Encoder("gif encode failed".into()));
    }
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
