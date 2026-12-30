//! CLI command implementations.

use anyhow::{Context, Result, anyhow, bail};
use cl_core::{FrameRate, MediaId, Rational, Time};
use cl_model::{
    AnimRef, Animatable, AspectPreset, Canvas, Clip, ClipKind, Command, EffectClip, EffectInstance, FilterInstance,
    MediaAsset, MediaKind, MediaStatus, ProbeInfo, Project, TextClip, Track, TrackKind, TrackTarget, Transition, apply,
    validate,
};
use std::path::Path;
use std::process::Command as Proc;
use std::sync::atomic::AtomicBool;

pub fn edit(p: &mut Project, c: &Command) -> Result<()> {
    apply(p, c).map(|_| ()).map_err(|e| anyhow!("{}: {e}", c.label()))
}

pub fn asset_for(path: &Path) -> Result<MediaAsset> {
    let abs = std::fs::canonicalize(path).with_context(|| format!("{}", path.display()))?;
    let (kind, info) = cl_media::probe(&abs)?;
    Ok(MediaAsset {
        id: MediaId::new(),
        name: abs.file_name().map_or_default(|n| n.to_string_lossy().into_owned()),
        path: cl_core::plain_path(&abs.to_string_lossy()),
        rel_path: None,
        kind,
        info,
        content_hash: cl_project_io::hash::content_hash(&abs).unwrap_or_default(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    })
}

pub fn probe(file: &Path) -> Result<()> {
    let a = asset_for(file)?;
    println!(
        "{}",
        serde_json::to_string_pretty(&serde_json::json!({"kind": a.kind, "info": a.info, "hash": a.content_hash}))?
    );
    Ok(())
}

pub fn load(path: &Path) -> Result<Project> {
    cl_project_io::store::load_file(path).map_err(|e| anyhow!("{e}"))
}

#[allow(clippy::too_many_arguments)]
pub fn new_project(
    media: &[std::path::PathBuf],
    out: &Path,
    title: Option<String>,
    effect: Option<String>,
    transition: Option<String>,
    filter: Option<String>,
    overlays: &[std::path::PathBuf],
    effect_clips: &[String],
) -> Result<()> {
    let mut p = cl_model::new_project("CLI project");
    let assets: Vec<MediaAsset> = media.iter().map(|m| asset_for(m)).collect::<Result<_>>()?;
    if let Some(first) = assets.iter().find(|a| a.kind == MediaKind::Video) {
        let (w, h) = first.info.display_size();
        p.settings.canvas = Canvas { width: w.max(16), height: h.max(16), preset: AspectPreset::Original };
        if let Some(fps) = first.info.fps {
            p.settings.fps = fps;
        }
    }
    edit(&mut p, &Command::ImportMedia { assets: assets.clone() })?;
    let mut ids = Vec::new();
    for a in &assets {
        let mut clip = Clip::from_media(a, Time::ZERO);
        if let Some(m) = clip.media_mut() {
            if let Some(e) = &effect {
                m.effects.push(EffectInstance::new(e.clone()));
            }
            if let Some(f) = &filter {
                m.filter = Some(FilterInstance::new(f.clone()));
            }
        }
        ids.push(clip.id);
        let target = if a.kind == MediaKind::Audio { TrackTarget::Auto } else { TrackTarget::Main };
        let at = if a.kind == MediaKind::Audio {
            Time::ZERO
        } else {
            p.timeline.main_index().map_or(Time::ZERO, |i| p.timeline.tracks[i].end())
        };
        edit(&mut p, &Command::InsertClips { at, track: target, clips: vec![clip], mode: Default::default() })?;
    }
    if let Some(tr) = &transition {
        let main = p.timeline.main_index().map(|i| p.timeline.tracks[i].clone());
        if let Some(main) = main {
            for c in main.clips.iter().take(main.clips.len().saturating_sub(1)) {
                let d = Time::from_millis(800).min(Time(c.duration.0 / 2));
                edit(&mut p, &Command::SetTransition { clip: c.id, transition: Some(Transition::new(tr.clone(), d)) })?;
            }
        }
    }
    let total = p.duration();
    for (i, o) in overlays.iter().enumerate() {
        let a = asset_for(o)?;
        edit(&mut p, &Command::ImportMedia { assets: vec![a.clone()] })?;
        let mut clip = Clip::from_media(&a, Time::ZERO);
        clip.duration = total.min(if a.is_time_limited() { a.info.duration } else { total }).max(Time::from_secs(1));
        if let Some(v) = clip.visual_mut() {
            v.scale = Animatable::constant(cl_core::Vec2::splat(0.4));
            let x = if i % 2 == 0 { -0.5 } else { 0.5 };
            v.position = Animatable::constant(cl_core::Vec2::new(x, -0.45 + 0.3 * (i / 2) as f32));
            v.rotation = Animatable::constant(if i % 2 == 0 { -4.0 } else { 4.0 });
        }
        edit(
            &mut p,
            &Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![clip],
                mode: Default::default(),
            },
        )?;
    }
    for e in effect_clips {
        let c = Clip::new(
            e.clone(),
            Time::ZERO,
            total.max(Time::from_secs(1)),
            ClipKind::Effect(EffectClip { effect: EffectInstance::new(e.clone()) }),
        );
        edit(
            &mut p,
            &Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![c],
                mode: Default::default(),
            },
        )?;
    }
    if let Some(text) = title {
        let mut t = TextClip::new(text);
        t.style.font_size = 96.0;
        t.style.bold = true;
        t.style.stroke.enabled = true;
        t.animation.in_ = Some(AnimRef { preset_id: "popUp".into(), duration: Time::from_millis(600) });
        let dur = p.duration().min(Time::from_secs(4)).max(Time::from_secs(1));
        edit(
            &mut p,
            &Command::InsertClips {
                at: Time::ZERO,
                track: TrackTarget::Auto,
                clips: vec![Clip::new("Title", Time::ZERO, dur, ClipKind::Text(t))],
                mode: Default::default(),
            },
        )?;
    }
    std::fs::write(out, serde_json::to_vec_pretty(&p)?)?;
    println!("wrote {} ({} clips, {:.2}s)", out.display(), p.timeline.clips().count(), p.duration().as_secs_f64());
    Ok(())
}

fn services() -> Result<cl_engine::Services> {
    cl_engine::Services::new(&cl_render::AdapterPref::Auto, 1 << 30, 1 << 30).map_err(|e| anyhow!("{e}"))
}

pub fn render_frame(project: &Path, time: &str, out: &Path, width: Option<u32>) -> Result<()> {
    let p = load(project)?;
    let t = cl_core::timecode::parse(time, p.settings.fps).map_err(|e| anyhow!("{e}"))?;
    let svc = services()?;
    svc.sync_project(&p);
    let mut r = svc.renderer.lock().map_err(|_| anyhow!("renderer poisoned"))?;
    let t0 = std::time::Instant::now();
    cl_export::export_frame(&p, t, out, &mut r, &svc.media.originals(), width)?;
    println!(
        "rendered {} at {} in {:.1} ms",
        out.display(),
        cl_core::timecode::format(t, p.settings.fps),
        t0.elapsed().as_secs_f64() * 1000.0
    );
    Ok(())
}

pub fn export(project: &Path, preset: &str, out: &Path, hw: bool, fps: Option<f64>) -> Result<()> {
    let p = load(project)?;
    let mut s = cl_export::ExportSettings::preset(preset).ok_or_else(|| anyhow!("unknown preset {preset}"))?;
    s.hw_encode = hw;
    s.overwrite = true;
    let folder = out.parent().filter(|d| !d.as_os_str().is_empty()).unwrap_or_else(|| Path::new("."));
    s.folder = folder.display().to_string();
    s.name = out.file_stem().map_or_else(|| "export".into(), |n| n.to_string_lossy().into_owned());
    if let Some(v) = &mut s.video {
        v.fps = fps.map_or(p.settings.fps, |f| Rational::approximate(f, 1001));
        if let Some(ext) = out.extension().and_then(|e| e.to_str()) {
            v.container = match ext {
                "mov" => cl_export::Container::Mov,
                "webm" => cl_export::Container::Webm,
                "mkv" => cl_export::Container::Mkv,
                _ => v.container,
            };
        }
    }
    if out.extension().is_some_and(|e| e == "wav") {
        s.video = None;
        if let Some(a) = &mut s.audio {
            a.format = cl_export::AudioFormat::Wav;
        }
    }
    let svc = services()?;
    svc.sync_project(&p);
    // One-time startup work the app does in the background (ADR-0015): shader
    // warm-up and the hardware encoder probe. Reported, not counted in the factor.
    let t_setup = std::time::Instant::now();
    svc.warm_up();
    let _ = cl_export::encoder::probe();
    eprintln!("setup (shaders + encoder probe): {:.2}s", t_setup.elapsed().as_secs_f64());
    let mut r = svc.renderer.lock().map_err(|_| anyhow!("renderer poisoned"))?;
    let mut ctx = cl_export::ExportContext {
        renderer: &mut r,
        frames: &svc.media.originals(),
        pcm: svc.pcm.as_ref(),
        pause: None,
    };
    let res = cl_export::export(
        &p,
        &s,
        &mut ctx,
        &mut |pr| eprint!("\r{:>5.1}% {:>6.1} fps eta {:>5.1}s [{}]   ", pr.percent, pr.fps, pr.eta_secs, pr.stage),
        &AtomicBool::new(false),
    )?;
    eprintln!();
    println!("{}", serde_json::to_string_pretty(&res)?);
    Ok(())
}

pub fn ff(args: &[&str]) -> Result<()> {
    let st = Proc::new("ffmpeg")
        .args(["-hide_banner", "-loglevel", "error", "-y"])
        .args(args)
        .status()
        .context("running ffmpeg")?;
    if !st.success() {
        bail!("ffmpeg failed: {args:?}");
    }
    Ok(())
}

pub fn gen_media(out: &Path, seconds: u32) -> Result<()> {
    std::fs::create_dir_all(out)?;
    let p = |n: &str| out.join(n).display().to_string();
    let secs = seconds.to_string();
    ff(&[
        "-f",
        "lavfi",
        "-i",
        &format!("testsrc2=size=1920x1080:rate=30:duration={secs}"),
        "-f",
        "lavfi",
        "-i",
        &format!("sine=frequency=440:duration={secs}"),
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-g",
        "60",
        "-pix_fmt",
        "yuv420p",
        "-c:a",
        "aac",
        "-shortest",
        &p("long_1080p30.mp4"),
    ])?;
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "smptehdbars=size=1920x1080:rate=30:duration=10",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-pix_fmt",
        "yuv420p",
        &p("bars_1080p.mp4"),
    ])?;
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "mandelbrot=size=1280x720:rate=25",
        "-t",
        "8",
        "-c:v",
        "libx264",
        "-preset",
        "veryfast",
        "-pix_fmt",
        "yuv420p",
        &p("mandel_720p25.mp4"),
    ])?;
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "testsrc2=size=3840x2160:rate=30:duration=5",
        "-c:v",
        "libx265",
        "-preset",
        "ultrafast",
        "-pix_fmt",
        "yuv420p",
        &p("uhd_hevc.mp4"),
    ])?;
    ff(&[
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=220:duration=20",
        "-f",
        "lavfi",
        "-i",
        "sine=frequency=330:duration=20",
        "-filter_complex",
        "amix=inputs=2",
        &p("tone.wav"),
    ])?;
    ff(&["-f", "lavfi", "-i", "smptebars=size=1280x720", "-frames:v", "1", &p("still.png")])?;
    println!("fixtures written to {}", out.display());
    Ok(())
}

pub fn gen_stress(clips: usize, tracks: usize, out: &Path, media: Option<&Path>) -> Result<()> {
    let mut p = cl_model::new_project("Stress");
    p.settings.edit.magnet = false;
    p.settings.arrange_layers = false;
    let asset = match media {
        Some(m) => asset_for(m)?,
        None => MediaAsset {
            id: MediaId::new(),
            name: "synthetic.mp4".into(),
            path: "/nonexistent/synthetic.mp4".into(),
            rel_path: None,
            kind: MediaKind::Video,
            info: ProbeInfo {
                duration: Time::from_secs(60),
                width: 1920,
                height: 1080,
                fps: Some(FrameRate::FPS_30),
                has_video: true,
                has_audio: true,
                ..Default::default()
            },
            content_hash: "synthetic".into(),
            status: MediaStatus::Missing,
            proxy: Default::default(),
            bin: None,
            label: None,
            marks: None,
            subclips: Vec::new(),
        },
    };
    p.media.insert(asset.id, asset.clone());
    for _ in 1..tracks {
        p.timeline.tracks.insert(0, Track::new(TrackKind::Video));
    }
    let per = clips.div_ceil(tracks.max(1));
    let mut n = 0;
    for (ti, t) in p.timeline.tracks.iter_mut().enumerate() {
        for k in 0..per {
            if n >= clips {
                break;
            }
            let start = Time::from_millis((k as i64) * 3600 + (ti as i64 % 5) * 400);
            let mut c = Clip::from_media(&asset, start);
            c.duration = Time::from_millis(2800);
            c.name = format!("clip {n}");
            t.clips.push(c);
            n += 1;
        }
    }
    let v = validate(&p);
    if !v.is_empty() {
        bail!("generated invalid project: {v:?}");
    }
    std::fs::write(out, serde_json::to_vec(&p)?)?;
    println!(
        "wrote {} with {n} clips on {tracks} tracks ({:.1} min)",
        out.display(),
        p.duration().as_secs_f64() / 60.0
    );
    Ok(())
}

pub fn proxy(project: &Path, dir: Option<std::path::PathBuf>) -> Result<()> {
    let mut p = load(project)?;
    let dir = dir.unwrap_or_else(|| cl_project_io::paths::cache_dir().join("proxies"));
    std::fs::create_dir_all(&dir)?;
    let ids: Vec<MediaId> = p.media.values().filter(|a| a.kind == MediaKind::Video).map(|a| a.id).collect();
    for id in ids {
        let Some(a) = p.media.get(&id).cloned() else { continue };
        let dst = dir
            .join(format!("{}.cljpg", if a.content_hash.is_empty() { id.to_string() } else { a.content_hash.clone() }));
        let t0 = std::time::Instant::now();
        if !dst.exists() {
            cl_media::proxy::generate(
                Path::new(&a.path),
                &dst,
                a.info.fps.unwrap_or(FrameRate::FPS_30),
                a.info.duration,
                &std::sync::atomic::AtomicBool::new(false),
                &mut |f| eprint!("\r{}: {:>5.1}%", a.name, f * 100.0),
            )?;
            eprintln!();
        }
        let mut b = a.clone();
        b.proxy.path = Some(dst.display().to_string());
        apply(&mut p, &Command::UpdateMedia { asset: b }).map_err(|e| anyhow!("{e}"))?;
        println!("proxy {} -> {} ({:.1}s)", a.name, dst.display(), t0.elapsed().as_secs_f64());
    }
    std::fs::write(project, serde_json::to_vec_pretty(&p)?)?;
    Ok(())
}
