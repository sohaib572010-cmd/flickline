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
#[serde(default)]
pub struct Curves {
    pub luma: Vec<Vec2>,
    pub r: Vec<Vec2>,
    pub g: Vec<Vec2>,
    pub b: Vec<Vec2>,
}

impl Curves {
    pub fn is_identity(&self) -> bool {
        [&self.luma, &self.r, &self.g, &self.b].iter().all(|c| c.is_empty())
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
}

impl Transition {
    pub fn new(kind_id: impl Into<String>, duration: Time) -> Self {
        Self { kind_id: kind_id.into(), duration, ease: EasePreset::Linear, params: BTreeMap::new() }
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
    pub fn apply(self, s: &str) -> String {
        match self {
            Self::Default => s.to_owned(),
            Self::Upper => s.to_uppercase(),
            Self::Lower => s.to_lowercase(),
            Self::Title => {
                let mut out = String::with_capacity(s.len());
                let mut start = true;
                for ch in s.chars() {
                    if start && ch.is_alphabetic() {
                        out.extend(ch.to_uppercase());
                        start = false;
                    } else {
                        out.extend(ch.to_lowercase());
                    }
                    if ch.is_whitespace() {
                        start = true;
                    }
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
    pub case: TextCase,
    pub color: Color,
    /// Optional vertical gradient end color.
    pub gradient: Option<Color>,
    pub letter_spacing: f32,
    pub line_spacing: f32,
    pub align: TextAlign,
    pub valign: TextVAlign,
    pub stroke: StrokeStyle,
    pub background: BackgroundStyle,
    pub shadow: ShadowStyle,
    pub glow: GlowStyle,
    pub preset_id: Option<String>,
}

impl Default for TextStyle {
    fn default() -> Self {
        Self {
            font_family: "Sans".into(),
            font_size: 72.0,
            bold: false,
            italic: false,
            underline: false,
            case: TextCase::Default,
            color: Color::WHITE,
            gradient: None,
            letter_spacing: 0.0,
            line_spacing: 1.2,
            align: TextAlign::Center,
            valign: TextVAlign::Middle,
            stroke: StrokeStyle::default(),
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
