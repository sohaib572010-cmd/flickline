//! Export tests validated with ffprobe (§21.1): duration ±1 frame, codec,
//! resolution, fps, audio stream.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::{FrameRate, MediaId, Time};
use cl_export::*;
use cl_media::{MediaPool, PcmPool, probe};
use cl_model::*;
use cl_render::{AdapterPref, GpuContext, Renderer};
use std::path::Path;
use std::process::Command as Proc;
use std::sync::atomic::AtomicBool;

fn ffprobe(path: &Path) -> serde_json::Value {
    let out = Proc::new("ffprobe")
        .args(["-v", "error", "-of", "json", "-show_format", "-show_streams"])
        .arg(path)
        .output()
        .expect("ffprobe");
    serde_json::from_slice(&out.stdout).expect("json")
}

fn fixture(dir: &Path) -> std::path::PathBuf {
    let p = dir.join("src.mp4");
    let st = Proc::new("ffmpeg")
        .args([
            "-hide_banner",
            "-loglevel",
            "error",
            "-y",
            "-f",
            "lavfi",
            "-i",
            "testsrc2=size=640x360:rate=30:duration=3",
            "-f",
            "lavfi",
            "-i",
            "sine=frequency=330:duration=3",
            "-c:v",
            "libx264",
            "-pix_fmt",
            "yuv420p",
            "-c:a",
            "aac",
            "-shortest",
        ])
        .arg(&p)
        .status()
        .expect("ffmpeg");
    assert!(st.success());
    p
}

#[test]
fn exports_h264_mp4_and_audio_only() {
    if Proc::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let Ok(ctx) = GpuContext::new(&AdapterPref::Auto) else { return };
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let (kind, info) = probe(&src).expect("probe");
    let asset = MediaAsset {
        id: MediaId::new(),
        name: "src".into(),
        path: src.display().to_string(),
        rel_path: None,
        kind,
        info,
        content_hash: "h".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
    };
    let mut p = new_project("export");
    p.settings.canvas = Canvas { width: 1920, height: 1080, preset: AspectPreset::R16x9 };
    apply(&mut p, &Command::ImportMedia { assets: vec![asset.clone()] }).expect("import");
    let mut clip = Clip::from_media(&asset, Time::ZERO);
    clip.duration = Time::from_secs(2);
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![clip] })
        .expect("insert");
    let media = MediaPool::default();
    media.sync_assets(p.media.values());
    let pcm = PcmPool::default();
    pcm.sync_assets(p.media.values());
    let mut renderer = Renderer::new(ctx, cl_render::effects::ShaderLibrary::default()).expect("renderer");
    let mut s = ExportSettings::preset("480p-h264").expect("preset");
    s.folder = dir.path().display().to_string();
    s.name = "out".into();
    s.hw_encode = false;
    if let Some(v) = &mut s.video {
        v.fps = FrameRate::FPS_25;
    }
    let mut ectx = ExportContext { renderer: &mut renderer, frames: &media, pcm: &pcm };
    let mut reports = 0;
    let r = export(&p, &s, &mut ectx, &mut |_| reports += 1, &AtomicBool::new(false)).expect("export");
    assert_eq!(r.frames, 50);
    let v = ffprobe(Path::new(&r.path));
    let streams = v["streams"].as_array().expect("streams");
    let vs = streams.iter().find(|s| s["codec_type"] == "video").expect("video");
    assert_eq!(vs["codec_name"], "h264");
    assert_eq!((vs["width"].as_u64(), vs["height"].as_u64()), (Some(854), Some(480)));
    assert_eq!(vs["r_frame_rate"], "25/1");
    assert_eq!(vs["nb_frames"].as_str(), Some("50"));
    let a = streams.iter().find(|s| s["codec_type"] == "audio").expect("audio");
    assert_eq!(a["codec_name"], "aac");
    let dur: f64 = v["format"]["duration"].as_str().and_then(|d| d.parse().ok()).expect("dur");
    assert!((dur - 2.0).abs() <= 0.05, "duration {dur}");
    // A/V start offset ≤ 1 frame.
    let vstart: f64 = vs["start_time"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    let astart: f64 = a["start_time"].as_str().and_then(|d| d.parse().ok()).unwrap_or(0.0);
    assert!((vstart - astart).abs() <= 0.04, "A/V offset {vstart} vs {astart}");
    assert!(reports >= 1);

    // Audio-only WAV.
    let mut s2 = s.clone();
    s2.video = None;
    s2.name = "audio".into();
    s2.audio = Some(AudioSettings { format: AudioFormat::Wav, sample_rate: 48_000, bitrate_kbps: 192 });
    let r2 = export(&p, &s2, &mut ectx, &mut |_| {}, &AtomicBool::new(false)).expect("audio export");
    let v2 = ffprobe(Path::new(&r2.path));
    assert_eq!(v2["streams"][0]["codec_name"], "pcm_s16le");

    // Still frame.
    let png = dir.path().join("still.png");
    export_frame(&p, Time::from_secs(1), &png, ectx.renderer, &media, Some(640)).expect("still");
    let img = image::open(&png).expect("png");
    assert_eq!(img.width(), 640);

    // Cancel removes the partial file.
    let cancel = AtomicBool::new(true);
    let mut s3 = s.clone();
    s3.name = "cancelled".into();
    assert!(matches!(export(&p, &s3, &mut ectx, &mut |_| {}, &cancel), Err(ExportError::Cancelled)));
    assert!(!dir.path().join("cancelled.mp4").exists());
}

#[test]
fn cancel_mid_render_then_restart_succeeds() {
    if Proc::new("ffmpeg").arg("-version").output().is_err() {
        return;
    }
    let Ok(ctx) = GpuContext::new(&AdapterPref::Auto) else { return };
    let dir = tempfile::tempdir().expect("tmp");
    let src = fixture(dir.path());
    let (kind, info) = probe(&src).expect("probe");
    let asset = MediaAsset {
        id: MediaId::new(),
        name: "src".into(),
        path: src.display().to_string(),
        rel_path: None,
        kind,
        info,
        content_hash: "h2".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
    };
    let mut p = new_project("cancel-restart");
    p.settings.canvas = Canvas { width: 1280, height: 720, preset: AspectPreset::R16x9 };
    apply(&mut p, &Command::ImportMedia { assets: vec![asset.clone()] }).expect("import");
    let mut clip = Clip::from_media(&asset, Time::ZERO);
    clip.duration = Time::from_secs(3);
    apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![clip] })
        .expect("insert");
    let media = MediaPool::default();
    media.sync_assets(p.media.values());
    let pcm = PcmPool::default();
    pcm.sync_assets(p.media.values());
    let mut renderer = Renderer::new(ctx, cl_render::effects::ShaderLibrary::default()).expect("renderer");
    let mut s = ExportSettings::preset("480p-h264").expect("preset");
    s.folder = dir.path().display().to_string();
    s.hw_encode = false;
    if let Some(v) = &mut s.video {
        v.fps = FrameRate::FPS_25;
    }
    let mut ectx = ExportContext { renderer: &mut renderer, frames: &media, pcm: &pcm };

    // Cancel mid-video export repeatedly so pending GPU readbacks are aborted
    // across multiple staging ring slots, verifying temp & partial files are
    // cleaned up and no "buffer map failed" occurs on subsequent renders.
    for attempt in 0..3 {
        let cancel = std::sync::Arc::new(AtomicBool::new(false));
        let c_cb = cancel.clone();
        s.name = format!("mid_cancel_{attempt}");
        let res = export(
            &p,
            &s,
            &mut ectx,
            &mut |pr| {
                if pr.stage == "video" && pr.frame >= 1 {
                    c_cb.store(true, std::sync::atomic::Ordering::Release);
                }
            },
            &cancel,
        );
        // On very fast machines the 250 ms progress report might not fire before
        // completion; if it did cancel, verify cleanup.
        if let Err(e) = res {
            assert!(matches!(e, ExportError::Cancelled), "unexpected error on attempt {attempt}: {e}");
            assert!(!dir.path().join(format!("mid_cancel_{attempt}.mp4")).exists());
        }
        // Also test cancellation from a concurrent thread mid-render.
        let cancel2 = std::sync::Arc::new(AtomicBool::new(false));
        let c_thr = cancel2.clone();
        let stopper = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_millis(60));
            c_thr.store(true, std::sync::atomic::Ordering::Release);
        });
        s.name = format!("thread_cancel_{attempt}");
        let res2 = export(&p, &s, &mut ectx, &mut |_| {}, &cancel2);
        let _ = stopper.join();
        if let Err(e) = res2 {
            assert!(matches!(e, ExportError::Cancelled), "unexpected error on thread attempt {attempt}: {e}");
            assert!(!dir.path().join(format!("thread_cancel_{attempt}.mp4")).exists());
        }
    }

    // Now run a full export on the exact same Renderer: must succeed cleanly.
    s.name = "after_cancel".into();
    let ok = export(&p, &s, &mut ectx, &mut |_| {}, &AtomicBool::new(false))
        .expect("subsequent export after cancel must succeed without buffer map failed");
    assert_eq!(ok.frames, 75);
    let v = ffprobe(Path::new(&ok.path));
    let vs = v["streams"].as_array().expect("streams").iter().find(|st| st["codec_type"] == "video").expect("video");
    assert_eq!(vs["nb_frames"].as_str(), Some("75"));
    // No leftover temp audio files.
    for entry in std::fs::read_dir(dir.path()).expect("read_dir").flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        assert!(!name.ends_with(".audio.f32"), "temp audio leaked: {name}");
    }
}
