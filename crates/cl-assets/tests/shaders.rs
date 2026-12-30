//! Every built-in effect and transition compiles (naga validation on the
//! real adapter) and renders a sane, input-dependent image.
#![allow(clippy::expect_used, clippy::unwrap_used)]

use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{MediaId, Time};
use cl_model::*;
use cl_render::effects::ShaderKind;
use cl_render::*;
use std::collections::HashMap;
use std::sync::Arc;

struct Synth(HashMap<MediaId, Arc<SourceFrame>>);

impl FrameProvider for Synth {
    fn stabilization(&self, _req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        None
    }
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        self.0.get(&req.media).cloned()
    }
    fn source_size(&self, m: MediaId) -> Option<(u32, u32)> {
        self.0.get(&m).map(|f| (f.width, f.height))
    }
}

fn gradient(w: u32, h: u32, key: u64, hue: u8) -> SourceFrame {
    let mut data = vec![0u8; (w * h * 4) as usize];
    for y in 0..h {
        for x in 0..w {
            let o = ((y * w + x) * 4) as usize;
            data[o] = (x * 255 / w) as u8;
            data[o + 1] = (y * 255 / h) as u8;
            data[o + 2] = hue;
            data[o + 3] = 255;
        }
    }
    let _ = (YuvMatrix::Bt709, ColorRange::Full, Transfer::Srgb);
    SourceFrame { key, width: w, height: h, data: SourceData::Rgba8 { data } }
}

#[test]
fn all_shaders_compile_and_render() {
    let Ok(ctx) = GpuContext::new(&AdapterPref::Auto) else {
        eprintln!("no GPU; skipping");
        return;
    };
    let mut r = Renderer::new(ctx, cl_assets::shader_library()).expect("renderer");
    let errors = r.warm_up();
    assert!(errors.is_empty(), "shader compile errors: {errors:#?}");

    let a = MediaId::from_u128(1);
    let b = MediaId::from_u128(2);
    let mut frames = HashMap::new();
    frames.insert(a, Arc::new(gradient(256, 144, 1, 40)));
    frames.insert(b, Arc::new(gradient(256, 144, 2, 220)));
    let provider = Synth(frames);
    let asset = |id| MediaAsset {
        id,
        name: "g".into(),
        path: "/g".into(),
        rel_path: None,
        kind: MediaKind::Image,
        info: ProbeInfo { width: 256, height: 144, has_video: true, ..Default::default() },
        content_hash: "g".into(),
        status: MediaStatus::Ok,
        proxy: Default::default(),
        bin: None,
        label: None,
        marks: None,
        subclips: Vec::new(),
    };
    let opts = RenderOptions { width: 256, height: 144, quality: Quality::Full };
    let base = {
        let mut p = new_project("fx");
        p.media.insert(a, asset(a));
        p.media.insert(b, asset(b));
        p
    };
    let mut plain = base.clone();
    let c = Clip::new("a", Time::ZERO, Time::from_secs(4), ClipKind::Media(MediaClip::new(a)));
    apply(
        &mut plain,
        &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![c], mode: Default::default() },
    )
    .expect("insert");
    let (_, _, reference) =
        r.render_rgba8(&eval::evaluate(&plain, Time::from_secs(1)), &provider, opts).expect("render");
    let mut unchanged = Vec::new();
    for def in cl_assets::shader_defs() {
        let mut p = base.clone();
        match def.kind {
            ShaderKind::Effect => {
                let mut m = MediaClip::new(a);
                m.effects.push(EffectInstance::new(def.id.clone()));
                let c = Clip::new("a", Time::ZERO, Time::from_secs(4), ClipKind::Media(m));
                apply(
                    &mut p,
                    &Command::InsertClips {
                        at: Time::ZERO,
                        track: TrackTarget::Main,
                        clips: vec![c],
                        mode: Default::default(),
                    },
                )
                .expect("insert");
            }
            ShaderKind::Transition => {
                let c1 = Clip::new("a", Time::ZERO, Time::from_secs(2), ClipKind::Media(MediaClip::new(a)));
                let c2 = Clip::new("b", Time::ZERO, Time::from_secs(2), ClipKind::Media(MediaClip::new(b)));
                let id = c1.id;
                apply(
                    &mut p,
                    &Command::InsertClips {
                        at: Time::ZERO,
                        track: TrackTarget::Main,
                        clips: vec![c1, c2],
                        mode: Default::default(),
                    },
                )
                .expect("insert");
                apply(
                    &mut p,
                    &Command::SetTransition {
                        clip: id,
                        transition: Some(Transition::new(def.id.clone(), Time::from_secs(1))),
                    },
                )
                .expect("tr");
            }
        }
        let t = if def.kind == ShaderKind::Transition { Time::from_millis(1900) } else { Time::from_millis(1300) };
        let (_, _, img) = r.render_rgba8(&eval::evaluate(&p, t), &provider, opts).expect("render");
        assert!(img.chunks(4).all(|px| px[3] == 255), "{} produced transparency on an opaque canvas", def.id);
        let diff: u64 = img.iter().zip(&reference).map(|(x, y)| u64::from(x.abs_diff(*y))).sum();
        if diff < 1000 {
            unchanged.push(def.id.clone());
        }
    }
    // Legitimate no-ops for this input: opening/closing are time-gated (the
    // opening is finished at t=1.3 s), zoom lens ramps with clip progress, and
    // pixel sort only smears pixels brighter than those below them, which this
    // downward-brightening gradient never has.
    unchanged.retain(|id| !["fx.closing", "fx.opening", "fx.zoomlens", "fx.pixelsort"].contains(&id.as_str()));
    assert!(unchanged.is_empty(), "effects with no visible change: {unchanged:?}");
}
