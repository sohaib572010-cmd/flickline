//! `gen-showcase`: a 60 s project with every kind of clip and generated media,
//! for checking exports from end to end (`scripts/verify-export.py`).
//!
//! One source flashes white and beeps at every full second, so picture and
//! sound can be measured against each other in the exported file.

use crate::commands::{asset_for, edit, ff};
use anyhow::{Result, anyhow, bail};
use cl_core::{Color, Time, TrackId, Vec2};
use cl_model::{
    AdjustmentClip, AnimRef, Animatable, AspectPreset, AudioFx, AudioFxKind, Canvas, CaptionClip, Clip, ClipKind,
    Command, Duck, Edge, EffectInstance, EqBand, FilterInstance, KfValue, Mask, MaskShape, MatteMode, MediaAsset,
    ShapeClip, ShapeKind, SpanStyle, Speed, SpeedPoint, SplitScope, StickerClip, TextAlign, TextClip, TextSpan, Track,
    TrackKind, Transition, new_project, validate,
};
use std::path::Path;

const fn s(ms: i64) -> Time {
    Time::from_millis(ms)
}

fn media(dir: &Path) -> Result<[MediaAsset; 5]> {
    let p = |n: &str| dir.join(n).display().to_string();
    let flash = "testsrc2=size=1920x1080:rate=30:duration=60,\
                 drawbox=color=white:t=fill:enable='lt(mod(t,1),0.05)'";
    let beep = "aevalsrc='0.4*sin(2*PI*2000*t)*lt(mod(t,1),0.05)':s=48000:d=60";
    let x264 = ["-c:v", "libx264", "-preset", "veryfast", "-pix_fmt", "yuv420p"];
    let run = |inputs: &[&str], rest: &[&str], name: &str| {
        let mut a: Vec<&str> = inputs.iter().flat_map(|i| ["-f", "lavfi", "-i", i]).collect();
        a.extend(rest);
        let out = p(name);
        a.push(&out);
        ff(&a)
    };
    run(&[flash, beep], &[&x264[..], &["-g", "60", "-c:a", "aac"]].concat(), "flash.mp4")?;
    run(
        &["testsrc2=size=2560x1440:rate=60:duration=14", "sine=frequency=300:duration=14"],
        &["-c:v", "libx265", "-preset", "ultrafast", "-x265-params", "log-level=error", "-pix_fmt", "yuv420p"],
        "wide60.mp4",
    )?;
    run(
        &["mandelbrot=size=608x1080:rate=25", "sine=frequency=500:duration=14"],
        &["-t", "14", "-c:v", "libvpx-vp9", "-deadline", "realtime", "-cpu-used", "8", "-b:v", "3M", "-c:a", "libopus"],
        "portrait25.webm",
    )?;
    run(&["smptehdbars=size=1600x1200"], &["-frames:v", "1"], "picture.png")?;
    run(&["sine=frequency=110:duration=60,volume=6dB"], &["-ac", "2"], "music.wav")?;
    let a = |n: &str| asset_for(&dir.join(n));
    Ok([a("flash.mp4")?, a("wide60.mp4")?, a("portrait25.webm")?, a("picture.png")?, a("music.wav")?])
}

/// A clip of `a` from `from` in the file, at `start` for `len`.
fn clip(a: &MediaAsset, from: i64, start: i64, len: i64) -> Clip {
    let mut c = Clip::from_media(a, s(start));
    c.duration = s(len);
    if let Some(m) = c.media_mut() {
        m.source_in = s(from);
    }
    c
}

fn place(c: &mut Clip, x: f32, y: f32, scale: f32) {
    if let Some(v) = c.visual_mut() {
        v.position = Animatable::constant(Vec2::new(x, y));
        v.scale = Animatable::constant(Vec2::splat(scale));
    }
}

fn track(kind: TrackKind, clips: Vec<Clip>) -> Track {
    Track { clips, ..Track::new(kind) }
}

fn texts() -> Vec<Clip> {
    let mut latin = TextClip::new("Flickline showcase");
    latin.style.font_family = "Inter".into();
    latin.style.font_size = 90.0;
    latin.style.curve = 40.0;
    latin.style.stroke.enabled = true;
    latin.spans = vec![TextSpan {
        start: 0,
        end: 9,
        style: SpanStyle { color: Some(Color::rgba(0.0, 0.8, 0.85, 1.0)), bold: Some(true), ..Default::default() },
    }];
    latin.animation.in_ = Some(AnimRef { preset_id: "popUp".into(), duration: s(600) });
    let mut arabic = TextClip::new("محرر فيديو\nسريع ودقيق");
    arabic.style.font_family = "Cairo".into();
    arabic.style.font_size = 80.0;
    arabic.style.align = TextAlign::Right;
    arabic.style.shadow.enabled = true;
    arabic.bubble = Some("speech".into());
    arabic.spans = vec![TextSpan {
        start: 5,
        end: 10,
        style: SpanStyle { color: Some(Color::rgba(1.0, 0.7, 0.1, 1.0)), font_scale: Some(1.2), ..Default::default() },
    }];
    let mut a = Clip::new("Latin", s(1000), s(5000), ClipKind::Text(latin));
    let mut b = Clip::new("Arabic", s(13_000), s(6000), ClipKind::Text(arabic));
    place(&mut a, 0.1, -0.1, 1.0);
    place(&mut b, 0.2, 0.0, 1.0);
    if let Some(v) = b.visual_mut() {
        v.rotation = Animatable::constant(-8.0);
    }
    vec![a, b]
}

fn stickers() -> Vec<Clip> {
    let shown = [("builtin:😀", 2000), ("builtin:🚀", 21_000), ("builtin:🔥", 45_000)];
    shown
        .iter()
        .map(|(id, at)| {
            let mut c = Clip::new("Sticker", s(*at), s(4000), ClipKind::Sticker(StickerClip::new(*id)));
            place(&mut c, 0.5, 0.4, 0.4);
            c
        })
        .collect()
}

pub fn generate(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    let [flash, wide, portrait, picture, music] = media(dir)?;
    let mut p = new_project("Showcase");
    p.settings.canvas = Canvas { width: 1920, height: 1080, preset: AspectPreset::Original };
    p.settings.edit.magnet = false;
    p.settings.arrange_layers = false;
    for a in [&flash, &wide, &portrait, &picture, &music] {
        p.media.insert(a.id, a.clone());
    }

    // The main track. Clips have more material than they show, for the transitions.
    let a = clip(&flash, 0, 0, 12_000);
    let mut b = clip(&wide, 2000, 12_000, 8000);
    let c = clip(&portrait, 0, 20_000, 6000);
    let d = clip(&picture, 0, 26_000, 4000);
    let e = clip(&flash, 30_000, 30_000, 6000);
    let mut f = clip(&wide, 1000, 36_000, 4000);
    let g = clip(&portrait, 2000, 40_000, 4000);
    let mut h = clip(&wide, 3000, 44_000, 6000);
    let i = clip(&flash, 50_000, 50_000, 10_000);
    if let Some(m) = b.media_mut() {
        m.effects.push(EffectInstance::new("fx.oldtv"));
        m.filter = Some(FilterInstance::new("lut.tealorange"));
    }
    if let Some(m) = h.media_mut() {
        m.mask = Some(Mask::new(MaskShape::Circle));
        m.audio.fx.push(AudioFx {
            enabled: true,
            kind: AudioFxKind::Compressor { threshold: -18.0, ratio: 3.0, attack: 10.0, release: 120.0, makeup: 2.0 },
        });
    }
    place(&mut f, 0.0, 0.0, 0.8);
    let (b_id, c_id, h_id, i_id) = (b.id, c.id, h.id, i.id);
    let nested = [f.id, g.id];
    let main = p.timeline.main_index().ok_or_else(|| anyhow!("no main track"))?;
    p.timeline.tracks[main].clips = vec![a, b, c, d, e, f, g, h, i];
    let main_id: TrackId = p.timeline.tracks[main].id;

    // Above it: a picture through a star-shaped matte, then stickers, texts, captions, a grade.
    let mut matted = clip(&wide, 0, 5000, 6000);
    place(&mut matted, 0.6, 0.5, 0.35);
    if let Some(v) = matted.visual_mut() {
        v.matte = Some(MatteMode::Alpha);
    }
    if let Some(au) = matted.audio_mut() {
        au.muted = true;
    }
    let star = ShapeClip { size: Vec2::new(420.0, 420.0), ..ShapeClip::new(ShapeKind::Star) };
    let mut star = Clip::new("Star", s(5000), s(6000), ClipKind::Shape(star));
    place(&mut star, 0.6, 0.5, 1.0);
    let stickers = stickers();
    let sticker_ids: Vec<_> = stickers.iter().map(|c| c.id).collect();
    let captions = ["One", "Two words", "ثلاث كلمات هنا", "Four", "The fifth caption"]
        .iter()
        .enumerate()
        .map(|(k, t)| {
            let at = 31_000 + k as i64 * 2500;
            Clip::new("Caption", s(at), s(2200), ClipKind::Caption(CaptionClip::new(*t)))
        })
        .collect();
    let mut warm = AdjustmentClip::default();
    warm.adjustment.contrast = Animatable::constant(15.0);
    warm.adjustment.temperature = Animatable::constant(20.0);
    let warm = Clip::new("Grade", s(12_500), s(12_000), ClipKind::Adjustment(warm));
    let above = [
        track(TrackKind::Adjustment, vec![warm]),
        track(TrackKind::Caption, captions),
        track(TrackKind::Text, texts()),
        track(TrackKind::Sticker, stickers),
        track(TrackKind::Sticker, vec![star]),
        track(TrackKind::Video, vec![matted]),
    ];
    p.timeline.tracks.splice(0..0, above);
    // Below: music that steps back under the main track.
    let mut sound = track(TrackKind::Audio, vec![clip(&music, 0, 0, 60_000)]);
    sound.volume_db = -14.0;
    sound.duck = Some(Duck { source: main_id, amount: 8.0, threshold: -30.0, attack: 20.0, release: 300.0 });
    let band = |frequency: f32, gain: f32| EqBand { frequency, gain, q: 1.0 };
    sound.audio_fx.push(AudioFx {
        enabled: true,
        kind: AudioFxKind::Eq {
            low_cut: 40.0,
            bands: [band(110.0, 3.0), band(500.0, 0.0), band(2000.0, 0.0), band(8000.0, 0.0)],
            high_cut: 1200.0,
        },
    });
    p.timeline.tracks.push(sound);

    // The rest the way an editor does it: a curve that is cut, transitions,
    // a compound, a J cut and moving stickers.
    let point = |x: f32, y: f32| SpeedPoint { x, y };
    let curve = Speed::Curve {
        points: vec![point(0.0, 0.6), point(0.5, 2.0), point(1.0, 0.8)],
        preset: None,
        preserve_pitch: true,
        window: [0.0, 1.0],
    };
    let before = p.timeline.clip(c_id).map(|c| c.duration);
    edit(&mut p, &Command::SetSpeed { id: c_id, speed: curve, unlinked: false })?;
    if p.timeline.clip(c_id).map(|c| c.duration) != before {
        edit(
            &mut p,
            &Command::TrimClip { id: c_id, edge: Edge::End, new_time: s(26_000), ripple: false, unlinked: false },
        )?;
    }
    edit(&mut p, &Command::Split { time: s(23_000), scope: SplitScope::Clips { ids: vec![c_id] }, unlinked: false })?;
    for (id, kind) in [(b_id, "tr.mix"), (h_id, "tr.mix")] {
        edit(&mut p, &Command::SetTransition { clip: id, transition: Some(Transition::new(kind, s(1000))) })?;
    }
    edit(&mut p, &Command::CreateCompound { ids: nested.to_vec() })?;
    edit(&mut p, &Command::SetTransition { clip: h_id, transition: None })?;
    edit(&mut p, &Command::SeparateAudio { id: i_id })?;
    let link = p.timeline.clip(i_id).and_then(|c| c.link);
    let partner = p.timeline.clips().find(|c| c.link.is_some() && c.link == link && c.id != i_id).map(|c| c.id);
    let partner = partner.ok_or_else(|| anyhow!("the sound was not separated"))?;
    edit(
        &mut p,
        &Command::TrimClip { id: partner, edge: Edge::Start, new_time: s(49_000), ripple: false, unlinked: true },
    )?;
    for id in sticker_ids {
        let at = p.timeline.clip(id).map_or(Time::ZERO, |c| c.start);
        for (t, x, y) in [(0, 0.5, 0.4), (2000, -0.3, 0.2), (3500, 0.4, -0.3)] {
            let value = KfValue::Vec2(Vec2::new(x, y));
            let path = "kind.visual.position".to_owned();
            edit(&mut p, &Command::SetKeyframe { clip: id, path, t: s(t), value, interp: None })
                .map_err(|e| anyhow!("sticker at {}: {e}", at.as_secs_f64()))?;
        }
    }
    let v = validate(&p);
    if !v.is_empty() {
        bail!("generated invalid project: {v:?}");
    }
    let out = dir.join("showcase.json");
    std::fs::write(&out, serde_json::to_vec_pretty(&p)?)?;
    println!("wrote {} ({} clips, {:.2}s)", out.display(), p.timeline.clips().count(), p.duration().as_secs_f64());
    Ok(())
}
