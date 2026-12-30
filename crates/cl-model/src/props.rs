//! Clip property groups: visual, audio, color, masks, effects, text.

use crate::anim::{Animatable, EasePreset};
use cl_core::{Color, Rect, Time, Vec2};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Compositing blend modes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum BlendMode {
    #[default]
    Normal,
    Darken,
    Multiply,
    ColorBurn,
    Lighten,
    Screen,
    ColorDodge,
    Add,
    Overlay,
    SoftLight,
    HardLight,
    Difference,
    Exclusion,
    Hue,
    Saturation,
    Color,
    Luminosity,
}

impl BlendMode {
    pub const ALL: [Self; 17] = [
        Self::Normal,
        Self::Darken,
        Self::Multiply,
        Self::ColorBurn,
        Self::Lighten,
        Self::Screen,
        Self::ColorDodge,
        Self::Add,
        Self::Overlay,
        Self::SoftLight,
        Self::HardLight,
        Self::Difference,
        Self::Exclusion,
        Self::Hue,
        Self::Saturation,
        Self::Color,
        Self::Luminosity,
    ];

    /// Index used by shaders.
    pub fn index(self) -> u32 {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0) as u32
    }
}

/// Normalized crop rectangle (in source UV space) plus straighten angle.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct Crop {
    pub rect: Rect,
    pub ratio: Option<String>,
    pub rotation: f32,
}

impl Default for Crop {
    fn default() -> Self {
        Self { rect: Rect::UNIT, ratio: None, rotation: 0.0 }
    }
}

impl Crop {
    pub fn is_identity(&self) -> bool {
        self.rect == Rect::UNIT && self.rotation == 0.0
    }
}

/// Transform/opacity/blend of a visual layer.
///
/// `position` is canvas-normalized with (0,0) at the canvas center and ±1 at
/// the edges (y down). `scale` 1.0 means the layer's "fit" size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct VisualProps {
    pub position: Animatable<Vec2>,
    pub scale: Animatable<Vec2>,
    pub uniform_scale: bool,
    pub rotation: Animatable<f32>,
    pub opacity: Animatable<f32>,
    pub blend_mode: BlendMode,
    pub crop: Crop,
    pub flip_h: bool,
    pub flip_v: bool,
    pub rotate90: u8,
    /// Motion blur shutter as a fraction of one frame (0 = off, 0.5 = 180°,
    /// 1 = 360°, up to 2 for stylized smears). Blurs along the layer's own
    /// movement: keyframed transform and in/out/combo animations.
    #[serde(skip_serializing_if = "is_zero_f32")]
    pub motion_blur: f32,
    /// Shown only where the layer above it is (which is not drawn itself).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub matte: Option<MatteMode>,
    /// Corners pulled out of place, for perspective.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub corner_pin: Option<CornerPin>,
    /// Canvas background while this main-track clip shows.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub canvas_fill: Option<crate::project::CanvasFill>,
    /// Turns with the direction of its motion path.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub orient_to_path: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MatteMode {
    Alpha,
    AlphaInverted,
    Luma,
    LumaInverted,
}

/// Shift of each corner in units of the layer's own size.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CornerPin {
    pub tl: Animatable<Vec2>,
    pub tr: Animatable<Vec2>,
    pub bl: Animatable<Vec2>,
    pub br: Animatable<Vec2>,
}

impl Default for CornerPin {
    fn default() -> Self {
        let z = Animatable::constant(Vec2::ZERO);
        Self { tl: z.clone(), tr: z.clone(), bl: z.clone(), br: z }
    }
}

#[allow(clippy::trivially_copy_pass_by_ref)]
fn is_zero_f32(v: &f32) -> bool {
    *v == 0.0
}

impl Default for VisualProps {
    fn default() -> Self {
        Self {
            position: Animatable::constant(Vec2::ZERO),
            scale: Animatable::constant(Vec2::ONE),
            uniform_scale: true,
            rotation: Animatable::constant(0.0),
            opacity: Animatable::constant(1.0),
            blend_mode: BlendMode::Normal,
            crop: Crop::default(),
            flip_h: false,
            flip_v: false,
            rotate90: 0,
            motion_blur: 0.0,
            matte: None,
            corner_pin: None,
            canvas_fill: None,
            orient_to_path: false,
        }
    }
}

/// Classic DSP voice changer presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum VoicePreset {
    Chipmunk,
    Deep,
    Robot,
    Echo,
    Reverb,
    Megaphone,
    Telephone,
    Tremble,
    Synth,
    Alien,
}

impl VoicePreset {
    pub const ALL: [Self; 10] = [
        Self::Chipmunk,
        Self::Deep,
        Self::Robot,
        Self::Echo,
        Self::Reverb,
        Self::Megaphone,
        Self::Telephone,
        Self::Tremble,
        Self::Synth,
        Self::Alien,
    ];
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct VoiceFx {
    pub preset: VoicePreset,
    /// Two generic 0..1 parameters (meaning depends on the preset).
    pub amount: f32,
    pub tone: f32,
}

/// Audio properties of a clip with sound.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct AudioProps {
    /// Gain in dB; values ≤ -60 are treated as silence.
    pub volume_db: Animatable<f32>,
    /// -1 (left) .. 1 (right).
    pub pan: Animatable<f32>,
    pub fade_in: Time,
    pub fade_out: Time,
    /// Target LUFS when loudness normalization is on.
    pub normalize: Option<f32>,
    /// Integrated loudness measured by the background job.
    pub measured_lufs: Option<f32>,
    pub voice_fx: Option<VoiceFx>,
    /// Beat markers, clip-relative.
    pub beats: Vec<Time>,
    /// Embedded audio muted (e.g. after "Separate audio").
    pub muted: bool,
    /// Noise reduction strength 0..1 (`None` = off).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub denoise: Option<f32>,
    #[serde(skip_serializing_if = "is_default")]
    pub fade_in_curve: FadeCurve,
    #[serde(skip_serializing_if = "is_default")]
    pub fade_out_curve: FadeCurve,
    #[serde(skip_serializing_if = "is_default")]
    pub channels: ChannelMode,
    /// Processing chain, in order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fx: Vec<AudioFx>,
}

pub(crate) fn is_default<T: Default + PartialEq>(v: &T) -> bool {
    *v == T::default()
}

/// How a fade rises.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum FadeCurve {
    Linear,
    #[default]
    EqualPower,
    Exponential,
    SCurve,
}

impl FadeCurve {
    /// Gain at `x` (0 = silent end, 1 = full).
    pub fn gain(self, x: f32) -> f32 {
        let x = x.clamp(0.0, 1.0);
        match self {
            Self::Linear => x,
            Self::EqualPower => (x * std::f32::consts::FRAC_PI_2).sin(),
            Self::Exponential => x * x * x,
            Self::SCurve => x * x * (3.0 - 2.0 * x),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ChannelMode {
    #[default]
    Stereo,
    Left,
    Right,
    Mono,
    Swap,
}

/// A processor in the chain of a clip or track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AudioFx {
    #[serde(default = "yes")]
    pub enabled: bool,
    pub kind: AudioFxKind,
}

/// Frequencies in Hz, levels in dB, times in ms, mixes 0..1.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase", rename_all_fields = "camelCase")]
pub enum AudioFxKind {
    /// Cuts are off at 0 Hz.
    Eq {
        low_cut: f32,
        bands: [EqBand; 4],
        high_cut: f32,
    },
    Compressor {
        threshold: f32,
        ratio: f32,
        attack: f32,
        release: f32,
        makeup: f32,
    },
    Limiter {
        ceiling: f32,
        release: f32,
    },
    Gate {
        threshold: f32,
        attack: f32,
        release: f32,
    },
    DeEsser {
        frequency: f32,
        amount: f32,
    },
    Reverb {
        size: f32,
        damping: f32,
        mix: f32,
    },
    Delay {
        time: f32,
        feedback: f32,
        mix: f32,
    },
    Pitch {
        semitones: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EqBand {
    pub frequency: f32,
    pub gain: f32,
    pub q: f32,
}

/// Turns a track down while another one is heard.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Duck {
    pub source: cl_core::TrackId,
    /// How far down, dB (positive).
    pub amount: f32,
    pub threshold: f32,
    pub attack: f32,
    pub release: f32,
}

impl Default for AudioProps {
    fn default() -> Self {
        Self {
            volume_db: Animatable::constant(0.0),
            pan: Animatable::constant(0.0),
            fade_in: Time::ZERO,
            fade_out: Time::ZERO,
            normalize: None,
            measured_lufs: None,
            voice_fx: None,
            beats: Vec::new(),
            muted: false,
            denoise: None,
            fade_in_curve: FadeCurve::default(),
            fade_out_curve: FadeCurve::default(),
            channels: ChannelMode::default(),
            fx: Vec::new(),
        }
    }
}

/// An effect in a clip's stack or on an effect clip. Parameters come from the
/// effect manifest (ADR-0010); numeric params are animatable, colors are not.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EffectInstance {
    pub effect_id: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub params: BTreeMap<String, Animatable<f32>>,
    #[serde(default)]
    pub colors: BTreeMap<String, Color>,
}

fn yes() -> bool {
    true
}

impl EffectInstance {
    pub fn new(effect_id: impl Into<String>) -> Self {
        Self { effect_id: effect_id.into(), enabled: true, params: BTreeMap::new(), colors: BTreeMap::new() }
    }
}

/// A LUT filter with intensity (0..1).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct FilterInstance {
    pub filter_id: String,
    pub intensity: Animatable<f32>,
}

impl FilterInstance {
    pub fn new(filter_id: impl Into<String>) -> Self {
        Self { filter_id: filter_id.into(), intensity: Animatable::constant(1.0) }
    }
}

/// Per-hue HSL adjustment.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct HslAdjust {
    /// -100..100 each.
    pub hue: f32,
    pub saturation: f32,
    pub lightness: f32,
}

/// Curves: control points in 0..1 (x sorted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct Curves {
    pub luma: Vec<Vec2>,
    pub r: Vec<Vec2>,
    pub g: Vec<Vec2>,
    pub b: Vec<Vec2>,
    /// Shift of hue, saturation and lightness by hue: x = hue 0..1, y = 0..1
    /// (0.5 = unchanged).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hue_hue: Vec<Vec2>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hue_sat: Vec<Vec2>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub hue_luma: Vec<Vec2>,
}

impl Curves {
    pub fn is_identity(&self) -> bool {
        [&self.luma, &self.r, &self.g, &self.b, &self.hue_hue, &self.hue_sat, &self.hue_luma]
            .iter()
            .all(|c| c.is_empty())
    }
}

/// A color wheel value: hue/saturation offset as a 2D vector plus luminance.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct WheelValue {
    pub x: f32,
    pub y: f32,
    pub luma: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct ColorWheels {
    pub lift: WheelValue,
    pub gamma: WheelValue,
    pub gain: WheelValue,
    pub offset: WheelValue,
}

/// Color adjustments (Adjustment tab). Basic sliders use -100..100 (or 0..100).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ColorAdjust {
    pub lut: Option<FilterInstance>,
    pub temperature: Animatable<f32>,
    pub tint: Animatable<f32>,
    pub saturation: Animatable<f32>,
    pub exposure: Animatable<f32>,
    pub contrast: Animatable<f32>,
    pub highlights: Animatable<f32>,
    pub shadows: Animatable<f32>,
    pub whites: Animatable<f32>,
    pub blacks: Animatable<f32>,
    pub brilliance: Animatable<f32>,
    pub sharpen: Animatable<f32>,
    pub clarity: Animatable<f32>,
    pub vignette: Animatable<f32>,
    pub fade: Animatable<f32>,
    pub grain: Animatable<f32>,
    /// Red, Orange, Yellow, Green, Cyan, Blue, Purple, Magenta.
    pub hsl: [HslAdjust; 8],
    pub curves: Curves,
    pub wheels: ColorWheels,
}

impl Default for ColorAdjust {
    fn default() -> Self {
        let z = || Animatable::constant(0.0);
        Self {
            lut: None,
            temperature: z(),
            tint: z(),
            saturation: z(),
            exposure: z(),
            contrast: z(),
            highlights: z(),
            shadows: z(),
            whites: z(),
            blacks: z(),
            brilliance: z(),
            sharpen: z(),
            clarity: z(),
            vignette: z(),
            fade: z(),
            grain: z(),
            hsl: [HslAdjust::default(); 8],
            curves: Curves::default(),
            wheels: ColorWheels::default(),
        }
    }
}

impl ColorAdjust {
    /// True when no adjustment would change pixels (lets the renderer skip the pass).
    pub fn is_identity(&self) -> bool {
        *self == Self::default()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MaskShape {
    Linear,
    Mirror,
    Circle,
    Rectangle,
    Heart,
    Star,
    /// Drawn with points, see [`Mask::path`].
    Path,
}

impl MaskShape {
    pub fn index(self) -> u32 {
        match self {
            Self::Linear => 0,
            Self::Mirror => 1,
            Self::Circle => 2,
            Self::Rectangle => 3,
            Self::Heart => 4,
            Self::Star => 5,
            Self::Path => 6,
        }
    }
}

/// SDF mask. `center` is layer-normalized ((0,0) = center, ±1 = edges);
/// `size` is in units of the layer's short side (1 = short side).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Mask {
    pub shape: MaskShape,
    pub center: Animatable<Vec2>,
    pub size: Animatable<Vec2>,
    pub rotation: Animatable<f32>,
    /// 0..100.
    pub feather: Animatable<f32>,
    /// 0..100 (rectangle).
    pub roundness: Animatable<f32>,
    pub invert: bool,
    /// Grows (or shrinks) the shape, -100..100 % of the layer's short side.
    #[serde(default, skip_serializing_if = "is_default")]
    pub expand: Animatable<f32>,
    /// How it joins the masks before it.
    #[serde(default, skip_serializing_if = "is_default")]
    pub mode: MaskMode,
    /// Closed outline of a [`MaskShape::Path`], in units of the layer's short
    /// side around `center`; `size` scales it.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub path: Vec<PathPoint>,
    /// What happens inside the shape.
    #[serde(default, skip_serializing_if = "is_default")]
    pub target: MaskTarget,
}

/// What a mask is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MaskTarget {
    /// The picture shows only inside.
    #[default]
    Picture,
    /// The clip's effects work only inside.
    Effects,
    /// Its colour changes work only inside.
    Color,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MaskMode {
    #[default]
    Add,
    Subtract,
    Intersect,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PathPoint {
    pub point: Vec2,
    #[serde(default)]
    pub tangent_in: Vec2,
    #[serde(default)]
    pub tangent_out: Vec2,
}

/// Longest outline the renderer draws.
pub const MASK_SEGMENTS: usize = 128;

/// A closed outline as straight pieces.
pub fn flatten_path(path: &[PathPoint]) -> Vec<Vec2> {
    if path.len() < 3 {
        return Vec::new();
    }
    let n = (MASK_SEGMENTS / path.len()).clamp(1, 24);
    let mut out = Vec::with_capacity(path.len() * n);
    for (i, a) in path.iter().enumerate() {
        let b = &path[(i + 1) % path.len()];
        if a.tangent_out == Vec2::ZERO && b.tangent_in == Vec2::ZERO {
            out.push(a.point);
            continue;
        }
        let (p1, p2) = (a.point + a.tangent_out, b.point + b.tangent_in);
        for k in 0..n {
            let t = k as f32 / n as f32;
            let u = 1.0 - t;
            out.push(a.point * (u * u * u) + p1 * (3.0 * u * u * t) + p2 * (3.0 * u * t * t) + b.point * (t * t * t));
        }
    }
    out.truncate(MASK_SEGMENTS);
    out
}

impl Mask {
    pub fn new(shape: MaskShape) -> Self {
        Self {
            shape,
            center: Animatable::constant(Vec2::ZERO),
            size: Animatable::constant(Vec2::splat(0.5)),
            rotation: Animatable::constant(0.0),
            feather: Animatable::constant(0.0),
            roundness: Animatable::constant(0.0),
            invert: false,
            expand: Animatable::default(),
            mode: MaskMode::default(),
            path: Vec::new(),
            target: MaskTarget::Picture,
        }
    }
}

/// Chroma key settings. Values 0..100 (CapCut scale).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ChromaKey {
    pub color: Color,
    pub intensity: f32,
    pub shadow: f32,
    pub edge_feather: f32,
    pub spill: f32,
    #[serde(default)]
    pub view_matte: bool,
}

impl Default for ChromaKey {
    fn default() -> Self {
        Self {
            color: Color::rgba(0.0, 1.0, 0.0, 1.0),
            intensity: 30.0,
            shadow: 0.0,
            edge_feather: 10.0,
            spill: 30.0,
            view_matte: false,
        }
    }
}

/// Reference to an animation preset with its duration.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AnimRef {
    pub preset_id: String,
    pub duration: Time,
}

/// In/Out/Combo (and Loop for text) clip animations.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(default)]
pub struct ClipAnimations {
    #[serde(rename = "in")]
    pub in_: Option<AnimRef>,
    pub out: Option<AnimRef>,
    pub combo: Option<AnimRef>,
    #[serde(rename = "loop")]
    pub loop_: Option<AnimRef>,
}

/// A transition from a clip into the next adjacent clip on the same track.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Transition {
    pub kind_id: String,
    pub duration: Time,
    #[serde(default)]
    pub ease: EasePreset,
    #[serde(default)]
    pub params: BTreeMap<String, f32>,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub colors: BTreeMap<String, Color>,
    /// Where it lies relative to the cut.
    #[serde(default, skip_serializing_if = "is_default")]
    pub align: TransitionAlign,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TransitionAlign {
    #[default]
    Center,
    /// Begins at the cut.
    Start,
    /// Ends at the cut.
    End,
}

/// Transitions of audio clips.
pub const AUDIO_FADES: [&str; 3] = ["audio.equalPower", "audio.linear", "audio.exponential"];

impl Transition {
    pub fn new(kind_id: impl Into<String>, duration: Time) -> Self {
        Self {
            kind_id: kind_id.into(),
            duration,
            ease: EasePreset::Linear,
            params: BTreeMap::new(),
            colors: BTreeMap::new(),
            align: TransitionAlign::default(),
        }
    }

    /// Time it covers around a cut.
    pub fn window(&self, cut: Time) -> (Time, Time) {
        let before = match self.align {
            TransitionAlign::Center => Time(self.duration.0 / 2),
            TransitionAlign::Start => Time::ZERO,
            TransitionAlign::End => self.duration,
        };
        (cut - before, cut - before + self.duration)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TextCase {
    #[default]
    Default,
    Upper,
    Lower,
    Title,
}

impl TextCase {
    /// Case-maps one character; `word_start` is only used for title case and
    /// must begin as `true`.
    pub fn map_char(self, ch: char, word_start: &mut bool, out: &mut String) {
        match self {
            Self::Default => out.push(ch),
            Self::Upper => out.extend(ch.to_uppercase()),
            Self::Lower => out.extend(ch.to_lowercase()),
            Self::Title => {
                if *word_start && ch.is_alphabetic() {
                    out.extend(ch.to_uppercase());
                    *word_start = false;
                } else {
                    out.extend(ch.to_lowercase());
                }
                if ch.is_whitespace() {
                    *word_start = true;
                }
            }
        }
    }

    pub fn apply(self, s: &str) -> String {
        match self {
            Self::Default => s.to_owned(),
            Self::Upper => s.to_uppercase(),
            Self::Lower => s.to_lowercase(),
            Self::Title => {
                let mut out = String::with_capacity(s.len());
                let mut start = true;
                for ch in s.chars() {
                    self.map_char(ch, &mut start, &mut out);
                }
                out
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TextAlign {
    Left,
    #[default]
    Center,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TextVAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct StrokeStyle {
    pub enabled: bool,
    pub color: Color,
    /// Width in canvas pixels at 1080p reference height.
    pub width: f32,
}

impl Default for StrokeStyle {
    fn default() -> Self {
        Self { enabled: false, color: Color::BLACK, width: 6.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct BackgroundStyle {
    pub enabled: bool,
    pub color: Color,
    pub opacity: f32,
    pub roundness: f32,
    pub padding_x: f32,
    pub padding_y: f32,
}

impl Default for BackgroundStyle {
    fn default() -> Self {
        Self { enabled: false, color: Color::BLACK, opacity: 1.0, roundness: 0.2, padding_x: 24.0, padding_y: 12.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ShadowStyle {
    pub enabled: bool,
    pub color: Color,
    pub opacity: f32,
    pub blur: f32,
    pub distance: f32,
    /// Degrees, 0 = right, 90 = down.
    pub angle: f32,
}

impl Default for ShadowStyle {
    fn default() -> Self {
        Self { enabled: false, color: Color::BLACK, opacity: 0.6, blur: 8.0, distance: 6.0, angle: 45.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct GlowStyle {
    pub enabled: bool,
    pub color: Color,
    pub intensity: f32,
    pub radius: f32,
}

impl Default for GlowStyle {
    fn default() -> Self {
        Self { enabled: false, color: Color::rgba(0.13, 0.83, 0.85, 1.0), intensity: 0.8, radius: 16.0 }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct GradientStop {
    /// 0..1 along the gradient.
    pub pos: f32,
    pub color: Color,
}

/// Base direction of paragraphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TextDirection {
    /// From the first letter with a direction.
    #[default]
    Auto,
    Ltr,
    Rtl,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TextOrientation {
    #[default]
    Horizontal,
    /// One letter per row; joined scripts are turned by 90° instead.
    Stacked,
}

/// Look of the shape drawn behind a text (`TextClip::bubble`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct BubbleStyle {
    pub fill: Color,
    pub stroke: Color,
    /// Reference pixels; 0 = no outline.
    pub stroke_width: f32,
    /// Space between text and shape, reference pixels.
    pub padding: f32,
}

impl Default for BubbleStyle {
    fn default() -> Self {
        Self { fill: Color::rgba(0.07, 0.07, 0.09, 0.92), stroke: Color::WHITE, stroke_width: 4.0, padding: 28.0 }
    }
}

/// Complete text styling.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct TextStyle {
    pub font_family: String,
    /// Font size in canvas pixels at 1080p reference height.
    pub font_size: f32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strikethrough: bool,
    pub case: TextCase,
    pub color: Color,
    /// Optional vertical gradient end color.
    pub gradient: Option<Color>,
    /// Degrees; 90 = top to bottom.
    pub gradient_angle: f32,
    /// Overrides `color`→`gradient` when it has at least two stops.
    pub gradient_stops: Vec<GradientStop>,
    /// Opacity of the letters' fill, 0..1.
    pub text_opacity: f32,
    pub letter_spacing: f32,
    pub line_spacing: f32,
    pub align: TextAlign,
    /// Position inside `box_height`; no effect without one.
    pub valign: TextVAlign,
    /// Line width as a fraction of the canvas width (at scale 1); `None` = no wrapping.
    pub wrap_width: Option<f32>,
    /// Height of the text box as a fraction of the canvas height.
    pub box_height: Option<f32>,
    pub direction: TextDirection,
    pub orientation: TextOrientation,
    /// -100..100: bends the lines into an arc, ±100 = full circle.
    pub curve: f32,
    pub stroke: StrokeStyle,
    /// Second outline around the first.
    pub stroke2: StrokeStyle,
    pub background: BackgroundStyle,
    pub shadow: ShadowStyle,
    pub glow: GlowStyle,
    pub preset_id: Option<String>,
}

impl TextStyle {
    /// Keeps values in the range the renderer can draw.
    pub fn sanitize(&mut self) {
        let f = |v: &mut f32, lo: f32, hi: f32, d: f32| *v = if v.is_finite() { v.clamp(lo, hi) } else { d };
        f(&mut self.font_size, 1.0, 2000.0, 72.0);
        f(&mut self.line_spacing, 0.5, 5.0, 1.2);
        f(&mut self.letter_spacing, -50.0, 500.0, 0.0);
        f(&mut self.curve, -100.0, 100.0, 0.0);
        f(&mut self.text_opacity, 0.0, 1.0, 1.0);
        f(&mut self.gradient_angle, -360.0, 360.0, 90.0);
        for s in [&mut self.stroke, &mut self.stroke2] {
            f(&mut s.width, 0.0, 200.0, 0.0);
        }
        if let Some(w) = &mut self.wrap_width {
            f(w, 0.02, 4.0, 0.9);
        }
        if let Some(h) = &mut self.box_height {
            f(h, 0.02, 4.0, 0.5);
        }
        self.gradient_stops.retain(|s| s.pos.is_finite());
        for s in &mut self.gradient_stops {
            s.pos = s.pos.clamp(0.0, 1.0);
        }
        self.gradient_stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
    }

    /// Takes the look of `from` and keeps font, size, alignment and layout.
    #[must_use]
    pub fn with_look_of(&self, from: &Self) -> Self {
        Self {
            font_family: self.font_family.clone(),
            font_size: self.font_size,
            align: self.align,
            valign: self.valign,
            case: self.case,
            letter_spacing: self.letter_spacing,
            line_spacing: self.line_spacing,
            wrap_width: self.wrap_width,
            box_height: self.box_height,
            direction: self.direction,
            orientation: self.orientation,
            curve: self.curve,
            ..from.clone()
        }
    }
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_family: "Sans".into(),
            font_size: 72.0,
            bold: false,
            italic: false,
            underline: false,
            strikethrough: false,
            case: TextCase::Default,
            color: Color::WHITE,
            gradient: None,
            gradient_angle: 90.0,
            gradient_stops: Vec::new(),
            text_opacity: 1.0,
            letter_spacing: 0.0,
            line_spacing: 1.2,
            align: TextAlign::Center,
            valign: TextVAlign::Middle,
            wrap_width: None,
            box_height: None,
            direction: TextDirection::Auto,
            orientation: TextOrientation::Horizontal,
            curve: 0.0,
            stroke: StrokeStyle::default(),
            stroke2: StrokeStyle { color: Color::WHITE, ..StrokeStyle::default() },
            background: BackgroundStyle::default(),
            shadow: ShadowStyle::default(),
            glow: GlowStyle::default(),
            preset_id: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_case() {
        assert_eq!(TextCase::Title.apply("hello wORLD  x"), "Hello World  X");
        assert_eq!(TextCase::Upper.apply("ab"), "AB");
    }

    #[test]
    fn defaults_identity() {
        assert!(ColorAdjust::default().is_identity());
        assert!(Crop::default().is_identity());
        assert_eq!(BlendMode::Luminosity.index(), 16);
    }

    #[test]
    fn missing_fields_default() {
        let v: VisualProps = serde_json::from_str("{}").unwrap();
        assert_eq!(v, VisualProps::default());
        let s: TextStyle = serde_json::from_str(r#"{"fontSize": 10}"#).unwrap();
        assert_eq!(s.font_size, 10.0);
    }
}

/// Video stabilization settings of a media clip. The camera motion itself is
/// analyzed once per media file (`MediaAsset::proxy.motion`) and applied by
/// the renderer; only these settings live in the project.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct Stabilize {
    pub enabled: bool,
    /// 0..1: how much camera motion is removed.
    pub strength: f32,
    /// Lock the camera in place instead of smoothing its path.
    pub tripod: bool,
    /// Zoom in just enough to hide the moving frame edges.
    pub auto_zoom: bool,
}

impl Default for Stabilize {
    fn default() -> Self {
        Self { enabled: true, strength: 0.6, tripod: false, auto_zoom: true }
    }
}

/// Tint over a sticker.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Tint {
    pub color: Color,
    /// 0..1.
    pub amount: f32,
}

/// What fills a shape.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Fill {
    Solid {
        color: Color,
    },
    /// `angle` in degrees; radial gradients start at the centre.
    Gradient {
        stops: Vec<GradientStop>,
        angle: f32,
        radial: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ShapeKind {
    #[default]
    Rectangle,
    Ellipse,
    Triangle,
    Polygon,
    Star,
    Heart,
    Line,
    Arrow,
    /// Fills the canvas.
    Background,
}

impl ShapeKind {
    pub fn index(self) -> u32 {
        self as u32
    }
}
