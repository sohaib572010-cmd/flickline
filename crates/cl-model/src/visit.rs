//! Typed traversal of every animatable property of a clip.

use crate::anim::Animatable;
use crate::props::{ColorAdjust, VisualProps};
use crate::timeline::{Clip, ClipKind};
use cl_core::{Time, Vec2};

/// Visitor over animatable properties.
pub trait AnimVisitor {
    fn f32(&mut self, a: &mut Animatable<f32>);
    fn vec2(&mut self, a: &mut Animatable<Vec2>);
}

fn visual(v: &mut VisualProps, f: &mut dyn AnimVisitor) {
    f.vec2(&mut v.position);
    f.vec2(&mut v.scale);
    f.f32(&mut v.rotation);
    f.f32(&mut v.opacity);
}

fn adjust(a: &mut ColorAdjust, f: &mut dyn AnimVisitor) {
    if let Some(l) = &mut a.lut {
        f.f32(&mut l.intensity);
    }
    for x in [
        &mut a.temperature,
        &mut a.tint,
        &mut a.saturation,
        &mut a.exposure,
        &mut a.contrast,
        &mut a.highlights,
        &mut a.shadows,
        &mut a.whites,
        &mut a.blacks,
        &mut a.brilliance,
        &mut a.sharpen,
        &mut a.clarity,
        &mut a.vignette,
        &mut a.fade,
        &mut a.grain,
    ] {
        f.f32(x);
    }
}

impl Clip {
    /// Visits every animatable property.
    pub fn visit_animatables(&mut self, f: &mut dyn AnimVisitor) {
        match &mut self.kind {
            ClipKind::Media(m) => {
                visual(&mut m.visual, f);
                f.f32(&mut m.audio.volume_db);
                f.f32(&mut m.audio.pan);
                for e in &mut m.effects {
                    for p in e.params.values_mut() {
                        f.f32(p);
                    }
                }
                if let Some(fi) = &mut m.filter {
                    f.f32(&mut fi.intensity);
                }
                adjust(&mut m.adjustment, f);
                if let Some(mask) = &mut m.mask {
                    f.vec2(&mut mask.center);
                    f.vec2(&mut mask.size);
                    f.f32(&mut mask.rotation);
                    f.f32(&mut mask.feather);
                    f.f32(&mut mask.roundness);
                }
            }
            ClipKind::Text(t) => {
                visual(&mut t.visual, f);
                for e in &mut t.effects {
                    for p in e.params.values_mut() {
                        f.f32(p);
                    }
                }
            }
            ClipKind::Sticker(s) => visual(&mut s.visual, f),
            ClipKind::Compound(c) => {
                visual(&mut c.visual, f);
                f.f32(&mut c.audio.volume_db);
                f.f32(&mut c.audio.pan);
            }
            ClipKind::Caption(c) => visual(&mut c.visual, f),
            ClipKind::Effect(e) => {
                for p in e.effect.params.values_mut() {
                    f.f32(p);
                }
            }
            ClipKind::Filter(fc) => f.f32(&mut fc.filter.intensity),
            ClipKind::Adjustment(a) => adjust(&mut a.adjustment, f),
        }
    }

    /// Shifts all clip-relative keyframes and beats by `delta` (after start trims).
    pub fn shift_keyframes(&mut self, delta: Time) {
        struct S(Time);
        impl AnimVisitor for S {
            fn f32(&mut self, a: &mut Animatable<f32>) {
                a.shift(self.0);
            }
            fn vec2(&mut self, a: &mut Animatable<Vec2>) {
                a.shift(self.0);
            }
        }
        self.visit_animatables(&mut S(delta));
        if let ClipKind::Media(m) = &mut self.kind {
            for b in &mut m.audio.beats {
                *b += delta;
            }
            m.audio.beats.retain(|b| *b >= Time::ZERO);
        }
    }

    /// Scales keyframe times (after speed/duration changes).
    pub fn scale_keyframes(&mut self, k: f64) {
        struct S(f64);
        impl AnimVisitor for S {
            fn f32(&mut self, a: &mut Animatable<f32>) {
                a.scale_times(self.0);
            }
            fn vec2(&mut self, a: &mut Animatable<Vec2>) {
                a.scale_times(self.0);
            }
        }
        self.visit_animatables(&mut S(k));
        if let ClipKind::Media(m) = &mut self.kind {
            for b in &mut m.audio.beats {
                *b = b.scale_f64(k);
            }
        }
    }

    /// Keeps keyframes for the part `[from, to)` (clip-relative), inserting
    /// boundary keyframes so the animation stays continuous, then rebases to
    /// `from`. Used by split.
    pub fn crop_keyframes(&mut self, from: Time, to: Time) {
        struct C {
            from: Time,
            to: Time,
        }
        fn crop<T: crate::anim::Lerp>(a: &mut Animatable<T>, from: Time, to: Time) {
            if a.keyframes.is_empty() {
                return;
            }
            let v_from = a.eval(from);
            let v_to = a.eval(to);
            let interp = crate::anim::Interp::Linear;
            a.keyframes.retain(|k| k.t >= from && k.t <= to);
            a.set_keyframe(from, v_from, interp);
            a.set_keyframe(to, v_to, interp);
            a.shift(-from);
        }
        impl AnimVisitor for C {
            fn f32(&mut self, a: &mut Animatable<f32>) {
                crop(a, self.from, self.to);
            }
            fn vec2(&mut self, a: &mut Animatable<Vec2>) {
                crop(a, self.from, self.to);
            }
        }
        self.visit_animatables(&mut C { from, to });
        if let ClipKind::Media(m) = &mut self.kind {
            m.audio.beats.retain(|b| *b >= from && *b < to);
            for b in &mut m.audio.beats {
                *b -= from;
            }
        }
    }

    /// True if any property is keyframed.
    pub fn has_keyframes(&mut self) -> bool {
        struct H(bool);
        impl AnimVisitor for H {
            fn f32(&mut self, a: &mut Animatable<f32>) {
                self.0 |= a.is_animated();
            }
            fn vec2(&mut self, a: &mut Animatable<Vec2>) {
                self.0 |= a.is_animated();
            }
        }
        let mut h = H(false);
        self.visit_animatables(&mut h);
        h.0
    }
}
