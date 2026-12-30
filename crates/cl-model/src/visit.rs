//! Typed traversal of every animatable property of a clip.

use crate::anim::Animatable;
use crate::props::{ColorAdjust, EffectInstance, Mask, VisualProps};
use crate::timeline::{Clip, ClipKind};
use cl_core::{Time, Vec2};

/// Visitor over animatable properties.
pub trait AnimVisitor {
    fn f32(&mut self, a: &mut Animatable<f32>);
    fn vec2(&mut self, a: &mut Animatable<Vec2>);
}

/// Read-only visitor over animatable properties.
pub trait AnimReader {
    fn f32(&mut self, a: &Animatable<f32>);
    fn vec2(&mut self, a: &Animatable<Vec2>);
}

/// The traversal is written once and expanded for shared and exclusive access.
macro_rules! traversal {
    ($visitor:ident, $visit:ident, $visual:ident, $adjust:ident, $mask:ident, $effects:ident, $values:ident $(, $m:tt)?) => {
        fn $visual(v: &$($m)? VisualProps, f: &mut dyn $visitor) {
            f.vec2(&$($m)? v.position);
            f.vec2(&$($m)? v.scale);
            f.f32(&$($m)? v.rotation);
            f.f32(&$($m)? v.opacity);
            if let Some(c) = &$($m)? v.corner_pin {
                f.vec2(&$($m)? c.tl);
                f.vec2(&$($m)? c.tr);
                f.vec2(&$($m)? c.bl);
                f.vec2(&$($m)? c.br);
            }
        }

        fn $mask(m: &$($m)? Mask, f: &mut dyn $visitor) {
            f.vec2(&$($m)? m.center);
            f.vec2(&$($m)? m.size);
            f.f32(&$($m)? m.rotation);
            f.f32(&$($m)? m.feather);
            f.f32(&$($m)? m.roundness);
            f.f32(&$($m)? m.expand);
        }

        fn $effects(l: &$($m)? [EffectInstance], f: &mut dyn $visitor) {
            for e in l {
                for p in e.params.$values() {
                    f.f32(p);
                }
            }
        }

        fn $adjust(a: &$($m)? ColorAdjust, f: &mut dyn $visitor) {
            if let Some(l) = &$($m)? a.lut {
                f.f32(&$($m)? l.intensity);
            }
            for x in [
                &$($m)? a.temperature,
                &$($m)? a.tint,
                &$($m)? a.saturation,
                &$($m)? a.exposure,
                &$($m)? a.contrast,
                &$($m)? a.highlights,
                &$($m)? a.shadows,
                &$($m)? a.whites,
                &$($m)? a.blacks,
                &$($m)? a.brilliance,
                &$($m)? a.sharpen,
                &$($m)? a.clarity,
                &$($m)? a.vignette,
                &$($m)? a.fade,
                &$($m)? a.grain,
            ] {
                f.f32(x);
            }
        }

        impl Clip {
            /// Visits every animatable property.
            pub fn $visit(&$($m)? self, f: &mut dyn $visitor) {
                match &$($m)? self.kind {
                    ClipKind::Media(m) => {
                        $visual(&$($m)? m.visual, f);
                        f.f32(&$($m)? m.audio.volume_db);
                        f.f32(&$($m)? m.audio.pan);
                        $effects(&$($m)? m.effects, f);
                        if let Some(fi) = &$($m)? m.filter {
                            f.f32(&$($m)? fi.intensity);
                        }
                        $adjust(&$($m)? m.adjustment, f);
                        for mask in (&$($m)? m.mask).into_iter().chain(&$($m)? m.more_masks) {
                            $mask(mask, f);
                        }
                    }
                    ClipKind::Text(t) => {
                        $visual(&$($m)? t.visual, f);
                        $effects(&$($m)? t.effects, f);
                    }
                    ClipKind::Sticker(s) => {
                        $visual(&$($m)? s.visual, f);
                        $effects(&$($m)? s.effects, f);
                    }
                    ClipKind::Shape(s) => {
                        $visual(&$($m)? s.visual, f);
                        $effects(&$($m)? s.effects, f);
                        if let Some(mask) = &$($m)? s.mask {
                            $mask(mask, f);
                        }
                    }
                    ClipKind::Compound(c) => {
                        $visual(&$($m)? c.visual, f);
                        f.f32(&$($m)? c.audio.volume_db);
                        f.f32(&$($m)? c.audio.pan);
                        $effects(&$($m)? c.effects, f);
                        if let Some(fi) = &$($m)? c.filter {
                            f.f32(&$($m)? fi.intensity);
                        }
                        $adjust(&$($m)? c.adjustment, f);
                        if let Some(mask) = &$($m)? c.mask {
                            $mask(mask, f);
                        }
                    }
                    ClipKind::Caption(c) => $visual(&$($m)? c.visual, f),
                    ClipKind::Effect(e) => {
                        for p in e.effect.params.$values() {
                            f.f32(p);
                        }
                    }
                    ClipKind::Filter(fc) => f.f32(&$($m)? fc.filter.intensity),
                    ClipKind::Adjustment(a) => {
                        $adjust(&$($m)? a.adjustment, f);
                        $effects(&$($m)? a.effects, f);
                        if let Some(mask) = &$($m)? a.mask {
                            $mask(mask, f);
                        }
                    }
                }
            }
        }
    };
}

traversal!(AnimVisitor, visit_animatables, visual_mut, adjust_mut, mask_mut, effects_mut, values_mut, mut);
traversal!(AnimReader, read_animatables, visual_ref, adjust_ref, mask_ref, effects_ref, values);

impl Clip {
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
        let len = self.duration;
        for m in &mut self.markers {
            m.time += delta;
        }
        self.markers.retain(|m| m.time >= Time::ZERO && m.time <= len);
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
        for m in &mut self.markers {
            m.time = m.time.scale_f64(k);
        }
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
            a.insert_on_curve(from);
            a.insert_on_curve(to);
            a.keyframes.retain(|k| k.t >= from && k.t <= to);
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
        self.markers.retain(|m| m.time >= from && m.time < to);
        for m in &mut self.markers {
            m.time -= from;
        }
        if let ClipKind::Media(m) = &mut self.kind {
            m.audio.beats.retain(|b| *b >= from && *b < to);
            for b in &mut m.audio.beats {
                *b -= from;
            }
        }
    }

    /// True if any property is keyframed.
    pub fn has_keyframes(&self) -> bool {
        struct H(bool);
        impl AnimReader for H {
            fn f32(&mut self, a: &Animatable<f32>) {
                self.0 |= a.is_animated();
            }
            fn vec2(&mut self, a: &Animatable<Vec2>) {
                self.0 |= a.is_animated();
            }
        }
        let mut h = H(false);
        self.read_animatables(&mut h);
        h.0
    }
}
