//! Pure timeline evaluation (§9.2 step 1): flattens the project at time `t`
//! into a bottom-to-top layer list that the renderer executes and the UI uses
//! for gizmo overlays.

use crate::anim::Animatable;
use crate::animations::{self, AnimSample};
use crate::project::{CanvasFill, MediaKind, Project};
use crate::props::{
    BlendMode, ChromaKey, ColorAdjust, ColorWheels, Crop, Curves, EffectInstance, FilterInstance, HslAdjust, Mask,
    MaskShape, TextStyle, VisualProps,
};
use crate::timeline::{Clip, ClipKind, Timeline, Track, TrackKind};
use cl_core::{ClipId, Color, MediaId, Time, TrackId, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Evaluated transform (canvas-normalized position, final scale, degrees).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LayerTransform {
    pub position: Vec2,
    pub scale: Vec2,
    pub rotation: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EvalEffect {
    pub effect_id: String,
    pub params: BTreeMap<String, f32>,
    pub colors: BTreeMap<String, Color>,
    /// Seconds since the effect started.
    pub time: f32,
    pub duration: f32,
    pub progress: f32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EvalFilter {
    pub filter_id: String,
    pub intensity: f32,
}

/// Flattened color adjustment values at one instant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EvalAdjust {
    pub lut: Option<EvalFilter>,
    pub temperature: f32,
    pub tint: f32,
    pub saturation: f32,
    pub exposure: f32,
    pub contrast: f32,
    pub highlights: f32,
    pub shadows: f32,
    pub whites: f32,
    pub blacks: f32,
    pub brilliance: f32,
    pub sharpen: f32,
    pub clarity: f32,
    pub vignette: f32,
    pub fade: f32,
    pub grain: f32,
    pub hsl: [HslAdjust; 8],
    pub curves: Curves,
    pub wheels: ColorWheels,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EvalMask {
    pub shape: MaskShape,
    pub center: Vec2,
    pub size: Vec2,
    pub rotation: f32,
    pub feather: f32,
    pub roundness: f32,
    pub invert: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum LayerSource {
    #[serde(rename_all = "camelCase")]
    Media {
        media: MediaId,
        kind: MediaKind,
        source_time: Time,
        frame_blend: bool,
    },
    #[serde(rename_all = "camelCase")]
    Text {
        content: String,
        style: TextStyle,
        anim: AnimSample,
        bubble: Option<String>,
    },
    #[serde(rename_all = "camelCase")]
    Sticker {
        sticker_id: String,
        media: Option<MediaId>,
        time: Time,
    },
    Compound {
        layers: Vec<Layer>,
        background: Option<Color>,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct VisualLayer {
    pub clip: ClipId,
    pub track: TrackId,
    pub source: LayerSource,
    pub transform: LayerTransform,
    pub opacity: f32,
    pub blend: BlendMode,
    pub crop: Crop,
    pub flip_h: bool,
    pub flip_v: bool,
    pub rotate90: u8,
    pub blur: f32,
    pub effects: Vec<EvalEffect>,
    pub filter: Option<EvalFilter>,
    pub adjust: Option<EvalAdjust>,
    pub mask: Option<EvalMask>,
    pub chroma: Option<ChromaKey>,
    /// Seconds since clip start.
    pub time_in_clip: f32,
    pub clip_duration: f32,
    /// Motion blur: transforms sampled across the shutter interval (empty
    /// when motion blur is off or the layer does not move).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub motion: Vec<LayerTransform>,
    /// Stabilization request, resolved by the frame provider (which owns the
    /// motion analysis) into a per-frame correction.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<EvalStab>,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EvalStab {
    pub media: MediaId,
    pub source_time: Time,
    pub strength: f32,
    pub tripod: bool,
    pub auto_zoom: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum PostKind {
    Effect { effect: EvalEffect },
    Filter { filter: EvalFilter },
    Adjust { adjust: Box<EvalAdjust> },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PostLayer {
    pub clip: ClipId,
    pub track: TrackId,
    pub kind: PostKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TransitionLayer {
    pub kind_id: String,
    /// Eased progress 0..1.
    pub progress: f32,
    pub params: BTreeMap<String, f32>,
    pub a: Box<VisualLayer>,
    pub b: Box<VisualLayer>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Layer {
    Visual(VisualLayer),
    Post(PostLayer),
    Transition(TransitionLayer),
}

/// Everything needed to render one frame.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct FrameEval {
    pub time: Time,
    pub width: u32,
    pub height: u32,
    pub background: CanvasFill,
    /// Bottom-to-top.
    pub layers: Vec<Layer>,
}

fn secs(t: Time) -> f32 {
    t.as_secs_f64() as f32
}

fn eval_effect(e: &EffectInstance, t: Time, dur: Time) -> EvalEffect {
    EvalEffect {
        effect_id: e.effect_id.clone(),
        params: e.params.iter().map(|(k, v)| (k.clone(), v.eval(t))).collect(),
        colors: e.colors.clone(),
        time: secs(t),
        duration: secs(dur),
        progress: if dur > Time::ZERO { (t.0 as f64 / dur.0 as f64).clamp(0.0, 1.0) as f32 } else { 0.0 },
    }
}

fn eval_filter(f: &FilterInstance, t: Time) -> EvalFilter {
    EvalFilter { filter_id: f.filter_id.clone(), intensity: f.intensity.eval(t).clamp(0.0, 1.0) }
}

/// Evaluates color adjustments; `None` when they are identity.
pub fn eval_adjust(a: &ColorAdjust, t: Time) -> Option<EvalAdjust> {
    if a.is_identity() {
        return None;
    }
    let e = |x: &Animatable<f32>| x.eval(t);
    Some(EvalAdjust {
        lut: a.lut.as_ref().map(|l| eval_filter(l, t)),
        temperature: e(&a.temperature),
        tint: e(&a.tint),
        saturation: e(&a.saturation),
        exposure: e(&a.exposure),
        contrast: e(&a.contrast),
        highlights: e(&a.highlights),
        shadows: e(&a.shadows),
        whites: e(&a.whites),
        blacks: e(&a.blacks),
        brilliance: e(&a.brilliance),
        sharpen: e(&a.sharpen),
        clarity: e(&a.clarity),
        vignette: e(&a.vignette),
        fade: e(&a.fade),
        grain: e(&a.grain),
        hsl: a.hsl,
        curves: a.curves.clone(),
        wheels: a.wheels,
    })
}

fn eval_mask(m: &Mask, t: Time) -> EvalMask {
    EvalMask {
        shape: m.shape,
        center: m.center.eval(t),
        size: m.size.eval(t),
        rotation: m.rotation.eval(t),
        feather: m.feather.eval(t),
        roundness: m.roundness.eval(t),
        invert: m.invert,
    }
}

/// Combined In/Out/Combo/Loop animation at clip-relative `t`.
pub fn eval_animation(anim: &crate::props::ClipAnimations, t: Time, dur: Time) -> AnimSample {
    let mut s = AnimSample::default();
    let prog = |a: Time, d: Time| if d > Time::ZERO { (a.0 as f64 / d.0 as f64) as f32 } else { 1.0 };
    if let Some(c) = &anim.combo {
        let period = c.duration.max(Time::from_millis(100));
        let local = Time(t.0.rem_euclid(period.0));
        s = s.combine(animations::sample(&c.preset_id, prog(local, period)));
    } else {
        if let Some(a) = &anim.in_
            && t < a.duration
        {
            s = s.combine(animations::sample(&a.preset_id, prog(t, a.duration)));
        }
        if let Some(a) = &anim.out {
            let start = dur - a.duration;
            if t >= start {
                s = s.combine(animations::sample(&a.preset_id, prog(t - start, a.duration)));
            }
        }
    }
    if let Some(l) = &anim.loop_ {
        let period = l.duration.max(Time::from_millis(100));
        let local = Time(t.0.rem_euclid(period.0));
        s = s.combine(animations::sample(&l.preset_id, prog(local, period)));
    }
    s
}

fn visual_layer(
    clip: &Clip,
    track: TrackId,
    vis: &VisualProps,
    source: LayerSource,
    t_rel: Time,
    anim: AnimSample,
) -> VisualLayer {
    let base_scale = vis.scale.eval(t_rel);
    let pos = vis.position.eval(t_rel);
    VisualLayer {
        clip: clip.id,
        track,
        source,
        transform: LayerTransform {
            position: pos + anim.offset,
            scale: Vec2::new(base_scale.x * anim.scale.x, base_scale.y * anim.scale.y),
            rotation: vis.rotation.eval(t_rel) + anim.rotation,
        },
        opacity: (vis.opacity.eval(t_rel) * anim.opacity).clamp(0.0, 1.0),
        blend: vis.blend_mode,
        crop: vis.crop.clone(),
        flip_h: vis.flip_h,
        flip_v: vis.flip_v,
        rotate90: vis.rotate90 % 4,
        blur: anim.blur,
        effects: Vec::new(),
        filter: None,
        adjust: None,
        mask: None,
        chroma: None,
        time_in_clip: secs(t_rel),
        clip_duration: secs(clip.duration),
        motion: Vec::new(),
        stabilize: None,
    }
}

/// Motion blur samples per frame (odd, so one sample sits on the frame time).
const MOTION_SAMPLES: usize = 9;

/// Samples the layer transform across a shutter interval of `shutter` frames
/// centered on `t_rel`. Returns nothing when the layer is static.
fn motion_samples(
    p: &Project,
    clip: &Clip,
    track: &Track,
    t_rel: Time,
    depth: u8,
    shutter: f32,
) -> Vec<LayerTransform> {
    let fd = Time::frame_duration(p.settings.fps);
    let span = fd.as_secs_f64() * f64::from(shutter.clamp(0.0, 2.0));
    if span <= 0.0 {
        return Vec::new();
    }
    let n = MOTION_SAMPLES;
    let out: Vec<LayerTransform> = (0..n)
        .filter_map(|i| {
            let f = i as f64 / (n - 1) as f64 - 0.5;
            let tt = t_rel + Time::from_secs_f64(span * f);
            let tt = tt.clamp_to(Time::ZERO, clip.duration);
            eval_visual_clip_inner(p, clip, track, tt, depth).map(|l| l.transform)
        })
        .collect();
    let first = out.first();
    let moving = out.iter().any(|t| {
        first.is_some_and(|f| {
            (t.position - f.position).length() > 1e-4
                || (t.scale - f.scale).length() > 1e-4
                || (t.rotation - f.rotation).abs() > 1e-3
        })
    });
    if moving { out } else { Vec::new() }
}

/// Evaluates one visual clip at clip-relative time (may lie outside the clip
/// for transition handles).
fn eval_visual_clip(p: &Project, clip: &Clip, track: &Track, t_rel: Time, depth: u8) -> Option<VisualLayer> {
    let mut l = eval_visual_clip_inner(p, clip, track, t_rel, depth)?;
    let shutter = clip.visual().map_or(0.0, |v| v.motion_blur);
    if shutter > 0.0 {
        l.motion = motion_samples(p, clip, track, t_rel, depth, shutter);
    }
    Some(l)
}

fn eval_visual_clip_inner(p: &Project, clip: &Clip, track: &Track, t_rel: Time, depth: u8) -> Option<VisualLayer> {
    let dur = clip.duration;
    let tc = t_rel.clamp_to(Time::ZERO, dur);
    match &clip.kind {
        ClipKind::Media(m) => {
            let asset = p.media.get(&m.media)?;
            if asset.kind == MediaKind::Audio || m.audio_only {
                return None;
            }
            let mut source_time = m.source_time_at(tc, dur);
            if m.freeze.is_none() && (t_rel < Time::ZERO || t_rel > dur) {
                // Handle frames beyond the clip edge (transitions).
                let rate = m.speed.mean_rate();
                let extra = if t_rel < Time::ZERO { t_rel } else { t_rel - dur };
                let delta = extra.scale_f64(if m.reversed { -rate } else { rate });
                source_time += delta;
            }
            if asset.is_time_limited() {
                let last = (asset.info.duration - Time(1)).max(Time::ZERO);
                source_time = source_time.clamp_to(Time::ZERO, last);
            } else {
                source_time = source_time.max(Time::ZERO);
            }
            let anim = eval_animation(&m.animation, tc, dur);
            let src = LayerSource::Media { media: m.media, kind: asset.kind, source_time, frame_blend: m.frame_blend };
            let mut l = visual_layer(clip, track.id, &m.visual, src, tc, anim);
            l.effects = m.effects.iter().filter(|e| e.enabled).map(|e| eval_effect(e, tc, dur)).collect();
            l.filter = m.filter.as_ref().map(|f| eval_filter(f, tc));
            l.adjust = eval_adjust(&m.adjustment, tc);
            l.mask = m.mask.as_ref().map(|mk| eval_mask(mk, tc));
            l.chroma = m.chroma_key;
            l.stabilize = m.stabilize.filter(|s| s.enabled && asset.kind == MediaKind::Video).map(|s| EvalStab {
                media: m.media,
                source_time,
                strength: s.strength,
                tripod: s.tripod,
                auto_zoom: s.auto_zoom,
            });
            Some(l)
        }
        ClipKind::Text(tx) => {
            let anim = eval_animation(&tx.animation, tc, dur);
            let content = tx.style.case.apply(&tx.content);
            let src = LayerSource::Text { content, style: tx.style.clone(), anim, bubble: tx.bubble.clone() };
            let mut l = visual_layer(clip, track.id, &tx.visual, src, tc, anim);
            l.effects = tx.effects.iter().filter(|e| e.enabled).map(|e| eval_effect(e, tc, dur)).collect();
            Some(l)
        }
        ClipKind::Caption(cc) => {
            let src = LayerSource::Text {
                content: cc.style.case.apply(&cc.text),
                style: cc.style.clone(),
                anim: AnimSample::default(),
                bubble: None,
            };
            Some(visual_layer(clip, track.id, &cc.visual, src, tc, AnimSample::default()))
        }
        ClipKind::Sticker(s) => {
            let anim = eval_animation(&s.animation, tc, dur);
            let src = LayerSource::Sticker { sticker_id: s.sticker_id.clone(), media: s.media, time: tc };
            Some(visual_layer(clip, track.id, &s.visual, src, tc, anim))
        }
        ClipKind::Compound(cc) => {
            if depth > 8 {
                return None;
            }
            let inner_t = cc.source_in + tc;
            let layers = eval_timeline(p, &cc.timeline, inner_t, depth + 1);
            let src = LayerSource::Compound { layers, background: None };
            Some(visual_layer(clip, track.id, &cc.visual, src, tc, AnimSample::default()))
        }
        ClipKind::Effect(_) | ClipKind::Filter(_) | ClipKind::Adjustment(_) => None,
    }
}

fn eval_track(p: &Project, track: &Track, t: Time, depth: u8, out: &mut Vec<Layer>) {
    let Some(ci) = track.clip_at(t) else { return };
    let clip = &track.clips[ci];
    match &clip.kind {
        ClipKind::Effect(e) => {
            if clip.enabled && e.effect.enabled {
                let rel = t - clip.start;
                out.push(Layer::Post(PostLayer {
                    clip: clip.id,
                    track: track.id,
                    kind: PostKind::Effect { effect: eval_effect(&e.effect, rel, clip.duration) },
                }));
            }
            return;
        }
        ClipKind::Filter(f) => {
            if clip.enabled {
                out.push(Layer::Post(PostLayer {
                    clip: clip.id,
                    track: track.id,
                    kind: PostKind::Filter { filter: eval_filter(&f.filter, t - clip.start) },
                }));
            }
            return;
        }
        ClipKind::Adjustment(a) => {
            if clip.enabled
                && let Some(adj) = eval_adjust(&a.adjustment, t - clip.start)
            {
                out.push(Layer::Post(PostLayer {
                    clip: clip.id,
                    track: track.id,
                    kind: PostKind::Adjust { adjust: Box::new(adj) },
                }));
            }
            return;
        }
        _ => {}
    }
    // Transition into this clip from the previous one?
    if ci > 0 {
        let prev = &track.clips[ci - 1];
        if let Some(tr) = &prev.transition_out
            && prev.end() == clip.start
        {
            let half = Time(tr.duration.0 / 2);
            if t < clip.start + (tr.duration - half) {
                if let Some(l) = transition_layer(p, track, prev, clip, tr, t, depth) {
                    out.push(l);
                }
                return;
            }
        }
    }
    if let Some(tr) = &clip.transition_out
        && let Some(next) = track.clips.get(ci + 1)
        && next.start == clip.end()
    {
        let half = Time(tr.duration.0 / 2);
        if t >= clip.end() - half {
            if let Some(l) = transition_layer(p, track, clip, next, tr, t, depth) {
                out.push(l);
            }
            return;
        }
    }
    if !clip.enabled {
        return;
    }
    if let Some(l) = eval_visual_clip(p, clip, track, t - clip.start, depth) {
        out.push(Layer::Visual(l));
    }
}

fn transition_layer(
    p: &Project,
    track: &Track,
    a: &Clip,
    b: &Clip,
    tr: &crate::props::Transition,
    t: Time,
    depth: u8,
) -> Option<Layer> {
    let half = Time(tr.duration.0 / 2);
    let start = a.end() - half;
    let lin = if tr.duration > Time::ZERO {
        ((t - start).0 as f64 / tr.duration.0 as f64).clamp(0.0, 1.0) as f32
    } else {
        1.0
    };
    let la = if a.enabled { eval_visual_clip(p, a, track, t - a.start, depth) } else { None };
    let lb = if b.enabled { eval_visual_clip(p, b, track, t - b.start, depth) } else { None };
    match (la, lb) {
        (Some(la), Some(lb)) => Some(Layer::Transition(TransitionLayer {
            kind_id: tr.kind_id.clone(),
            progress: tr.ease.apply(lin),
            params: tr.params.clone(),
            a: Box::new(la),
            b: Box::new(lb),
        })),
        (Some(l), None) | (None, Some(l)) => Some(Layer::Visual(l)),
        (None, None) => None,
    }
}

/// Evaluates a (possibly nested) timeline into bottom-to-top layers.
pub fn eval_timeline(p: &Project, tl: &Timeline, t: Time, depth: u8) -> Vec<Layer> {
    let mut out = Vec::new();
    for track in tl.tracks.iter().rev() {
        if track.hidden || track.kind == TrackKind::Audio {
            continue;
        }
        eval_track(p, track, t, depth, &mut out);
    }
    out
}

/// Evaluates the project at time `t`.
pub fn evaluate(p: &Project, t: Time) -> FrameEval {
    FrameEval {
        time: t,
        width: p.settings.canvas.width,
        height: p.settings.canvas.height,
        background: p.settings.background.clone(),
        layers: eval_timeline(p, &p.timeline, t, 0),
    }
}

/// Base ("fit", scale = 1) size in canvas pixels of a source of `src_w x src_h`
/// after crop and 90° rotation.
pub fn fit_base_size(src_w: f32, src_h: f32, crop: &Crop, rotate90: u8, canvas_w: f32, canvas_h: f32) -> (f32, f32) {
    let (mut w, mut h) = (src_w * crop.rect.w.max(1e-4), src_h * crop.rect.h.max(1e-4));
    if rotate90 % 2 == 1 {
        std::mem::swap(&mut w, &mut h);
    }
    cl_core::geometry::fit_size(w, h, canvas_w, canvas_h)
}

/// Evaluated geometry of a visual layer for gizmos (canvas pixels).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct LayerGeometry {
    pub center_x: f32,
    pub center_y: f32,
    pub width: f32,
    pub height: f32,
    pub rotation: f32,
}

/// Geometry of a layer whose base (unscaled) size is known.
pub fn layer_geometry(l: &VisualLayer, base_w: f32, base_h: f32, canvas_w: f32, canvas_h: f32) -> LayerGeometry {
    LayerGeometry {
        center_x: canvas_w * 0.5 * (1.0 + l.transform.position.x),
        center_y: canvas_h * 0.5 * (1.0 + l.transform.position.y),
        width: base_w * l.transform.scale.x.abs(),
        height: base_h * l.transform.scale.y.abs(),
        rotation: l.transform.rotation,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::command::{Command, TrackTarget};
    use crate::edit::apply;
    use crate::project::{MediaAsset, ProbeInfo};
    use crate::props::{AnimRef, Transition};

    fn asset(kind: MediaKind, secs: i64) -> MediaAsset {
        MediaAsset {
            id: MediaId::new(),
            name: "m".into(),
            path: "/x.mp4".into(),
            rel_path: None,
            kind,
            info: ProbeInfo {
                duration: Time::from_secs(secs),
                width: 1920,
                height: 1080,
                has_video: true,
                ..Default::default()
            },
            content_hash: "h".into(),
            status: Default::default(),
            proxy: Default::default(),
        }
    }

    #[test]
    fn layers_bottom_to_top_and_transition() {
        let mut p = crate::new_project("t");
        let a = asset(MediaKind::Video, 10);
        apply(&mut p, &Command::ImportMedia { assets: vec![a.clone()] }).unwrap();
        let c1 = Clip::from_media(&a, Time::ZERO);
        let c2 = Clip::from_media(&a, Time::ZERO);
        let (id1, id2) = (c1.id, c2.id);
        apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![c1, c2] }).unwrap();
        let mut txt = Clip::new(
            "t",
            Time::from_secs(1),
            Time::from_secs(3),
            ClipKind::Text(crate::timeline::TextClip::new("hi")),
        );
        txt.id = cl_core::ClipId::new();
        apply(&mut p, &Command::InsertClips { at: Time::from_secs(1), track: TrackTarget::Auto, clips: vec![txt] })
            .unwrap();
        let f = evaluate(&p, Time::from_secs(2));
        assert_eq!(f.layers.len(), 2);
        assert!(matches!(&f.layers[0], Layer::Visual(VisualLayer { source: LayerSource::Media { .. }, .. })));
        assert!(matches!(&f.layers[1], Layer::Visual(VisualLayer { source: LayerSource::Text { .. }, .. })));

        apply(
            &mut p,
            &Command::SetTransition { clip: id1, transition: Some(Transition::new("mix", Time::from_secs(1))) },
        )
        .unwrap();
        let f = evaluate(&p, Time::from_millis(10_000));
        match &f.layers[0] {
            Layer::Transition(tl) => {
                assert!((tl.progress - 0.5).abs() < 1e-3);
                assert_eq!(tl.a.clip, id1);
                assert_eq!(tl.b.clip, id2);
                // B is in its head handle region (clamped to source start).
                if let LayerSource::Media { source_time, .. } = tl.b.source {
                    assert_eq!(source_time, Time::ZERO);
                }
            }
            other => panic!("expected transition, got {other:?}"),
        }
    }

    #[test]
    fn in_animation_applies() {
        let mut p = crate::new_project("t");
        let a = asset(MediaKind::Image, 0);
        apply(&mut p, &Command::ImportMedia { assets: vec![a.clone()] }).unwrap();
        let mut c = Clip::from_media(&a, Time::ZERO);
        if let Some(m) = c.media_mut() {
            m.animation.in_ = Some(AnimRef { preset_id: "fade".into(), duration: Time::from_secs(1) });
        }
        apply(&mut p, &Command::InsertClips { at: Time::ZERO, track: TrackTarget::Main, clips: vec![c] }).unwrap();
        let f = evaluate(&p, Time::ZERO);
        let Layer::Visual(l) = &f.layers[0] else { panic!("visual") };
        assert_eq!(l.opacity, 0.0);
        let f = evaluate(&p, Time::from_secs(2));
        let Layer::Visual(l) = &f.layers[0] else { panic!("visual") };
        assert_eq!(l.opacity, 1.0);
    }

    #[test]
    fn geometry() {
        let (w, h) = fit_base_size(1080.0, 1920.0, &Crop::default(), 0, 1920.0, 1080.0);
        assert!((w - 607.5).abs() < 1e-3 && (h - 1080.0).abs() < 1e-3);
        let (w, _) = fit_base_size(1080.0, 1920.0, &Crop::default(), 1, 1920.0, 1080.0);
        assert!((w - 1920.0).abs() < 1e-3);
    }
}
