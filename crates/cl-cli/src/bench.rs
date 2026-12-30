//! Benchmarks used by Phase 0 (ADR-0007) and the performance budgets (§3).

use anyhow::{Context, Result, bail};
use clap::Subcommand;
use std::io::Write;
use std::net::TcpListener;
use std::time::Instant;

#[derive(Subcommand, Debug)]
pub enum BenchCmd {
    /// Text layout and drawing.
    Text,
    /// WebSocket frame server for the transport benchmark harness
    /// (scripts/bench-transport.py). Prints `PORT <n>` when ready.
    TransportServer {
        /// Frame size in bytes (1080p I420 = 3110400).
        #[arg(long, default_value_t = 3_110_400)]
        frame_bytes: usize,
        /// 256-bit hex token clients must send as the first message.
        #[arg(long)]
        token: String,
    },
    /// Real-time playback of a project with drop counting (Phase 4 gate).
    Playback {
        project: std::path::PathBuf,
        #[arg(long, default_value_t = 60)]
        seconds: u32,
        #[arg(long, default_value_t = 960)]
        width: u32,
        #[arg(long, default_value_t = 540)]
        height: u32,
    },
    /// Decoder throughput and random seek latency.
    Decode {
        file: std::path::PathBuf,
        #[arg(long, default_value_t = 300)]
        frames: u32,
    },
    /// Scrub latency: random seeks -> frame visible (packet produced).
    Scrub {
        project: std::path::PathBuf,
        #[arg(long, default_value_t = 60)]
        seeks: u32,
        #[arg(long, default_value_t = 960)]
        width: u32,
        #[arg(long, default_value_t = 540)]
        height: u32,
    },
    /// Model timings: project load, command apply, evaluation.
    Model { project: std::path::PathBuf },
    /// GPU render + I420 conversion + readback timing.
    Render {
        #[arg(long, default_value_t = 1920)]
        width: u32,
        #[arg(long, default_value_t = 1080)]
        height: u32,
        #[arg(long, default_value_t = 120)]
        frames: u32,
        /// Number of stacked video layers.
        #[arg(long, default_value_t = 3)]
        layers: u32,
        /// Upload a new source frame every frame (no GPU cache hits).
        #[arg(long)]
        unique: bool,
        /// Gives the layers pinned corners, a mask with curves, and a matte.
        #[arg(long)]
        looks: bool,
    },
}

pub fn run(cmd: BenchCmd) -> Result<()> {
    match cmd {
        BenchCmd::Playback { project, seconds, width, height } => playback(&project, seconds, width, height),
        BenchCmd::Decode { file, frames } => decode(&file, frames),
        BenchCmd::Scrub { project, seeks, width, height } => scrub(&project, seeks, width, height),
        BenchCmd::Model { project } => model(&project),
        BenchCmd::Text => {
            text();
            Ok(())
        }
        BenchCmd::TransportServer { frame_bytes, token } => transport_server(frame_bytes, &token),
        BenchCmd::Render { width, height, frames, layers, unique, looks } => {
            crate::bench::render(width, height, frames, layers, unique, looks)
        }
    }
}

/// Streams frames over a localhost WebSocket. Protocol: client sends the
/// token, then one text message per requested frame ("next"); the server
/// answers each with a binary frame carrying a 32-byte header.
fn transport_server(frame_bytes: usize, token: &str) -> Result<()> {
    let listener = TcpListener::bind("127.0.0.1:0").context("bind")?;
    let port = listener.local_addr()?.port();
    println!("PORT {port}");
    std::io::stdout().flush()?;
    let mut frame = vec![0u8; frame_bytes];
    for (i, b) in frame.iter_mut().enumerate() {
        *b = (i % 251) as u8;
    }
    for stream in listener.incoming() {
        let stream = stream?;
        stream.set_nodelay(true)?;
        let token = token.to_owned();
        let mut frame = frame.clone();
        std::thread::spawn(move || {
            let Ok(mut ws) = tungstenite::accept(stream) else { return };
            match ws.read() {
                Ok(tungstenite::Message::Text(t)) if t.as_str() == token => {}
                _ => {
                    let _ = ws.close(None);
                    return;
                }
            }
            let mut seq: u64 = 0;
            loop {
                match ws.read() {
                    Ok(tungstenite::Message::Text(_)) => {
                        seq += 1;
                        frame[0..8].copy_from_slice(&seq.to_le_bytes());
                        if ws.send(tungstenite::Message::Binary(frame.clone().into())).is_err() {
                            break;
                        }
                    }
                    Ok(tungstenite::Message::Close(_)) | Err(_) => break,
                    Ok(_) => {}
                }
            }
        });
    }
    Ok(())
}

fn stats(name: &str, mut v: Vec<f64>) -> serde_json::Value {
    v.sort_by(f64::total_cmp);
    let p = |q: f64| v.get(((v.len() as f64 - 1.0) * q).round() as usize).copied().unwrap_or(0.0);
    let mean = v.iter().sum::<f64>() / v.len().max(1) as f64;
    println!("{name:<28} mean {mean:7.3} ms  p50 {:7.3}  p95 {:7.3}  p99 {:7.3}", p(0.5), p(0.95), p(0.99));
    serde_json::json!({"name": name, "mean_ms": mean, "p50_ms": p(0.5), "p95_ms": p(0.95), "p99_ms": p(0.99)})
}

/// Synthetic provider: a moving gradient as I420 at 1920x1080.
struct Synth {
    frames: Vec<std::sync::Arc<cl_render::SourceFrame>>,
    unique: bool,
    counter: std::sync::atomic::AtomicU64,
}

impl cl_render::FrameProvider for Synth {
    fn stabilization(&self, _req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        None
    }
    fn video_frame(&self, req: &cl_render::FrameRequest) -> Option<std::sync::Arc<cl_render::SourceFrame>> {
        let i = (req.time.to_frame_floor(cl_core::FrameRate::FPS_30) as usize) % self.frames.len();
        let f = self.frames.get(i)?;
        if self.unique {
            let mut g = (**f).clone();
            g.key = 1_000_000 + self.counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            return Some(std::sync::Arc::new(g));
        }
        Some(f.clone())
    }
    fn source_size(&self, _media: cl_core::MediaId) -> Option<(u32, u32)> {
        Some((1920, 1080))
    }
}

fn synth_frame(w: u32, h: u32, n: u32) -> cl_render::SourceFrame {
    let (cw, ch) = (w / 2, h / 2);
    let mut y = vec![0u8; (w * h) as usize];
    for j in 0..h {
        for i in 0..w {
            y[(j * w + i) as usize] = (16 + ((i + j + n * 8) % 220)) as u8;
        }
    }
    let u = vec![110u8; (cw * ch) as usize];
    let v = vec![150u8; (cw * ch) as usize];
    cl_render::SourceFrame {
        key: 1000 + u64::from(n),
        width: w,
        height: h,
        data: cl_render::SourceData::Yuv420 {
            y,
            u,
            v,
            y_stride: w,
            c_stride: cw,
            matrix: cl_core::color::YuvMatrix::Bt709,
            range: cl_core::color::ColorRange::Limited,
            transfer: cl_core::color::Transfer::Bt709,
        },
    }
}

/// Layout and drawing time of texts; every round changes the text, so nothing
/// but the glyphs comes from a cache.
fn text() {
    use cl_model::TextStyle;
    use cl_model::animations::AnimSample;
    use cl_render::text::{TextInput, layout, rasterize};
    let hd = (1920.0, 1080.0);
    let plain = TextStyle { font_family: "Inter".into(), font_size: 160.0, ..TextStyle::default() };
    let mut styled = plain.clone();
    styled.stroke.enabled = true;
    styled.shadow.enabled = true;
    styled.glow.enabled = true;
    let long = TextStyle { font_size: 48.0, wrap_width: Some(0.8), ..plain.clone() };
    let curved = TextStyle { curve: 40.0, ..styled.clone() };
    let para = "The quick brown fox jumps over the lazy dog. ".repeat(12);
    println!("{:<28} {:>9} {:>9} {:>9}", "case", "layout", "draw p50", "draw p95");
    for (name, content, style) in [
        ("160 px plain", "Flickline text", &plain),
        ("160 px outline+shadow+glow", "Flickline text", &styled),
        ("160 px styled, curved", "Flickline text", &curved),
        ("540 characters, wrapped", para.as_str(), &long),
    ] {
        let (mut lay, mut draw) = (Vec::new(), Vec::new());
        for i in 0..40 {
            let t = format!("{content} {i}");
            let input = TextInput::new(&t, style, hd);
            let t0 = std::time::Instant::now();
            std::hint::black_box(layout(&input));
            let t1 = std::time::Instant::now();
            std::hint::black_box(rasterize(&input, 1.0, &AnimSample::default()));
            lay.push((t1 - t0).as_secs_f64() * 1e3);
            draw.push(t1.elapsed().as_secs_f64() * 1e3);
        }
        lay.sort_by(f64::total_cmp);
        draw.sort_by(f64::total_cmp);
        println!("{name:<28} {:>6.2} ms {:>6.2} ms {:>6.2} ms", lay[20], draw[20], draw[37]);
    }
}

pub fn render(width: u32, height: u32, frames: u32, layers: u32, unique: bool, looks: bool) -> Result<()> {
    use cl_core::Time;
    use cl_model::{
        Animatable, Clip, ClipKind, Command, CornerPin, Mask, MaskShape, MatteMode, MediaAsset, MediaClip, MediaKind,
        MediaStatus, ProbeInfo, TextClip, TrackTarget, apply, eval, new_project,
    };
    let ctx = cl_render::GpuContext::new(&cl_render::AdapterPref::Auto)?;
    println!("adapter: {} ({})", ctx.info.name, ctx.info.backend);
    let mut r = cl_render::Renderer::new(ctx, cl_render::effects::ShaderLibrary::default())?;
    // Small budget so the steady state exercises eviction + texture recycling.
    r.set_cache_budget(64 * 1024 * 1024);
    let mut p = new_project("bench");
    let media = cl_core::MediaId::from_u128(7);
    p.media.insert(
        media,
        MediaAsset {
            id: media,
            name: "synth".into(),
            path: "/synth".into(),
            rel_path: None,
            kind: MediaKind::Video,
            info: ProbeInfo {
                duration: Time::from_secs(600),
                width: 1920,
                height: 1080,
                has_video: true,
                ..Default::default()
            },
            content_hash: "s".into(),
            status: MediaStatus::Ok,
            proxy: Default::default(),
            bin: None,
            label: None,
            marks: None,
            subclips: Vec::new(),
        },
    );
    for i in 0..layers {
        let mut c = Clip::new("v", Time::ZERO, Time::from_secs(600), ClipKind::Media(MediaClip::new(media)));
        if i > 0
            && let Some(v) = c.visual_mut()
        {
            v.scale = Animatable::constant(cl_core::Vec2::splat(0.5));
            v.position = Animatable::constant(cl_core::Vec2::new(-0.4 + 0.4 * i as f32, 0.3));
            v.rotation = Animatable::constant(10.0 * i as f32);
        }
        if looks && let Some(m) = c.media_mut() {
            match i % 3 {
                0 => {
                    m.visual.corner_pin = Some(CornerPin {
                        tl: Animatable::constant(cl_core::Vec2::new(0.1, 0.05)),
                        ..CornerPin::default()
                    });
                }
                1 => {
                    m.adjustment.curves.luma = vec![cl_core::Vec2::new(0.0, 0.1), cl_core::Vec2::new(1.0, 0.9)];
                    m.mask = Some(Mask::new(MaskShape::Circle));
                }
                _ => m.visual.matte = Some(MatteMode::Luma),
            }
        }
        let target = if i == 0 { TrackTarget::Main } else { TrackTarget::Auto };
        apply(
            &mut p,
            &Command::InsertClips { at: Time::ZERO, track: target, clips: vec![c], mode: Default::default() },
        )
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    }
    let mut text = TextClip::new("Flickline benchmark");
    text.style.stroke.enabled = true;
    apply(
        &mut p,
        &Command::InsertClips {
            at: Time::ZERO,
            track: TrackTarget::Auto,
            clips: vec![Clip::new("t", Time::ZERO, Time::from_secs(600), ClipKind::Text(text))],
            mode: Default::default(),
        },
    )
    .map_err(|e| anyhow::anyhow!("{e}"))?;
    let provider = Synth {
        frames: (0..8).map(|n| std::sync::Arc::new(synth_frame(1920, 1080, n))).collect(),
        unique,
        counter: Default::default(),
    };
    let opts = cl_render::RenderOptions { width, height, quality: cl_render::Quality::Full };
    // Warm-up.
    for i in 0..5 {
        let f = eval::evaluate(&p, Time::from_frames(i, cl_core::FrameRate::FPS_30));
        let t = r.render(&f, &provider, opts)?;
        r.read_i420(&t)?;
    }
    let mut render_ms = Vec::new();
    let mut readback_ms = Vec::new();
    let mut total_ms = Vec::new();
    for i in 0..frames {
        let t0 = Instant::now();
        let f = eval::evaluate(&p, Time::from_frames(i64::from(i), cl_core::FrameRate::FPS_30));
        let tex = r.render(&f, &provider, opts)?;
        r.context().wait();
        let t1 = Instant::now();
        let i420 = r.read_i420(&tex)?;
        let t2 = Instant::now();
        if i420.data.is_empty() {
            bail!("empty readback");
        }
        render_ms.push((t1 - t0).as_secs_f64() * 1000.0);
        readback_ms.push((t2 - t1).as_secs_f64() * 1000.0);
        total_ms.push((t2 - t0).as_secs_f64() * 1000.0);
    }
    println!("{frames} frames {width}x{height}, {layers} video layers + text, unique uploads: {unique}");
    let out = serde_json::json!({
        "adapter": r.context().info.name,
        "width": width, "height": height, "layers": layers, "unique_uploads": unique,
        "render": stats("render (eval+upload+GPU)", render_ms),
        "readback": stats("I420 convert+readback", readback_ms),
        "total": stats("total", total_ms),
    });
    println!("{}", serde_json::to_string(&out)?);
    Ok(())
}

pub fn playback(project: &std::path::Path, seconds: u32, width: u32, height: u32) -> Result<()> {
    use std::sync::Arc;
    let hw = std::env::var_os("FLICKLINE_HWACCEL").is_some_and(|v| v != "0");
    let p = crate::commands::load(project)?;
    let svc = Arc::new(
        cl_engine::Services::new(&cl_render::AdapterPref::Auto, 1 << 30, 1 << 30)
            .map_err(|e| anyhow::anyhow!("{e}"))?,
    );
    svc.media.set_hwaccel(hw);
    let warm = svc.warm_up();
    if !warm.is_empty() {
        bail!("shader warm-up failed: {warm:?}");
    }
    let project = Arc::new(p.clone());
    let audio = cl_engine::AudioPlayer::start(project.clone(), svc.pcm.clone(), None);
    let pb = cl_engine::Playback::start(svc.clone(), project, Some(audio.clock_factory()));
    pb.configure(width, height, cl_render::Quality::Full);
    pb.seek(cl_core::Time::ZERO, false);
    let _ = pb.slot.next_after(0, std::time::Duration::from_secs(10));
    let secs = f64::from(seconds).min(p.duration().as_secs_f64());
    println!("playing {secs:.1}s at {width}x{height}");
    audio.play(cl_core::Time::ZERO, 1.0);
    pb.play(1.0);
    std::thread::sleep(std::time::Duration::from_secs_f64(secs));
    let st = pb.stats();
    let underruns = audio.underruns();
    let heard = audio.position().map_or(0.0, cl_core::Time::as_secs_f64);
    audio.stop();
    pb.pause();
    println!("sound at {heard:.2} s, {underruns} underruns");
    let expected = (secs * p.settings.fps.as_f64()).round() as u64;
    println!(
        "rendered {} / {expected} frames, dropped {}, avg render {:.2} ms, lead min {:.1} ms max {:.1} ms",
        st.rendered,
        st.dropped,
        st.avg_render_ms,
        st.min_lead_us as f64 / 1000.0,
        st.max_lead_us as f64 / 1000.0
    );
    println!(
        "{}",
        serde_json::to_string(
            &serde_json::json!({"seconds": secs, "expected": expected, "stats": st, "underruns": underruns})
        )?
    );
    Ok(())
}

pub fn decode(file: &std::path::Path, frames: u32) -> Result<()> {
    use cl_render::FrameProvider;
    let a = crate::commands::asset_for(file)?;
    let fps = a.info.fps.unwrap_or(cl_core::FrameRate::FPS_30);
    let (w, h) = a.info.display_size();
    let pool = cl_media::MediaPool::new(64 << 20);
    pool.sync_assets([&a]);
    let req = |n: i64| cl_render::FrameRequest {
        media: a.id,
        kind: a.kind,
        time: cl_core::Time::from_frames(n, fps),
        max_width: w,
        max_height: h,
        smooth: false,
    };
    let t0 = Instant::now();
    for n in 0..i64::from(frames) {
        pool.video_frame(&req(n)).ok_or_else(|| anyhow::anyhow!("decode failed at {n}"))?;
    }
    let seq = t0.elapsed().as_secs_f64();
    println!(
        "{}x{} {}: sequential decode {:.1} fps",
        w,
        h,
        a.info.video_codec.clone().unwrap_or_default(),
        f64::from(frames) / seq
    );
    let total = a.info.duration.to_frame_floor(fps).max(2);
    let mut lat = Vec::new();
    let mut x: u64 = 0x9E37_79B9;
    for _ in 0..30 {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        let n = (x % total as u64) as i64;
        let t = Instant::now();
        pool.video_frame(&req(n)).ok_or_else(|| anyhow::anyhow!("seek failed"))?;
        lat.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    stats("random seek latency", lat);
    Ok(())
}

pub fn scrub(project: &std::path::Path, seeks: u32, width: u32, height: u32) -> Result<()> {
    use std::sync::Arc;
    let p = crate::commands::load(project)?;
    let svc = Arc::new(
        cl_engine::Services::new(&cl_render::AdapterPref::Auto, 1 << 30, 1 << 30)
            .map_err(|e| anyhow::anyhow!("{e}"))?,
    );
    svc.warm_up();
    let pb = cl_engine::Playback::start(svc, Arc::new(p.clone()), None);
    pb.configure(width, height, cl_render::Quality::Full);
    pb.seek(cl_core::Time::ZERO, false);
    let mut last = pb.slot.next_after(0, std::time::Duration::from_secs(10)).map_or(0, |f| f.seq());
    let dur = p.duration();
    let mut lat_near = Vec::new();
    let mut lat_far = Vec::new();
    let mut pos = cl_core::Time::ZERO;
    let mut x: u64 = 12345;
    for i in 0..seeks {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        // Alternate: drag-like small steps and far jumps.
        let far = i % 2 == 0;
        pos = if far {
            cl_core::Time((x % dur.0.max(1) as u64) as i64)
        } else {
            (pos + cl_core::Time::from_millis(100)).min(dur - cl_core::Time::from_millis(40))
        };
        let t = Instant::now();
        pb.seek(pos, true);
        let pkt =
            pb.slot.next_after(last, std::time::Duration::from_secs(5)).ok_or_else(|| anyhow::anyhow!("no frame"))?;
        last = pkt.seq();
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        if far { lat_far.push(ms) } else { lat_near.push(ms) }
    }
    let a = stats("scrub latency (drag steps)", lat_near);
    let b = stats("scrub latency (far jumps)", lat_far);
    println!("{}", serde_json::to_string(&serde_json::json!({"near": a, "far": b}))?);
    Ok(())
}

pub fn model(project: &std::path::Path) -> Result<()> {
    use cl_model::{Command, Editor, eval};
    let t0 = Instant::now();
    let p = crate::commands::load(project)?;
    let load_ms = t0.elapsed().as_secs_f64() * 1000.0;
    let clips = p.timeline.clips().count();
    println!("loaded {clips} clips in {load_ms:.1} ms (parse + migrate + validate)");
    let ids: Vec<cl_core::ClipId> = p.timeline.clips().map(|c| c.id).collect();
    let mut ed = Editor::new(p.clone());
    let mut apply_ms = Vec::new();
    for (i, id) in ids.iter().step_by((ids.len() / 200).max(1)).enumerate() {
        let cmd = if i % 2 == 0 {
            Command::SetClipProps {
                id: *id,
                patch: serde_json::json!({"kind": {"visual": {"opacity": {"base": 0.8}}}}),
            }
        } else {
            Command::MoveClips {
                ids: vec![*id],
                delta: cl_core::Time::from_millis(40),
                track: None,
                mode: Default::default(),
                unlinked: false,
            }
        };
        let t = Instant::now();
        let _ = ed.apply(&cmd);
        apply_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let a = stats("command apply + patch", apply_ms);
    let mut eval_ms = Vec::new();
    for k in 0..200 {
        let t = Instant::now();
        let f = eval::evaluate(ed.project(), cl_core::Time::from_millis(k * 997));
        std::hint::black_box(f);
        eval_ms.push(t.elapsed().as_secs_f64() * 1000.0);
    }
    let e = stats("timeline evaluate", eval_ms);
    println!(
        "{}",
        serde_json::to_string(&serde_json::json!({"clips": clips, "load_ms": load_ms, "apply": a, "eval": e}))?
    );
    Ok(())
}
