//! Timeline, tracks and clips.

use crate::anim::Animatable;
use crate::project::{MediaAsset, MediaKind};
use crate::props::{
    AudioFx, AudioProps, BubbleStyle, ClipAnimations, ColorAdjust, Duck, EffectInstance, Fill, FilterInstance, Mask,
    ShadowStyle, ShapeKind, StrokeStyle, TextStyle, Tint, Transition, VisualProps, is_default,
};
use crate::props::{ChromaKey, Stabilize};
use crate::spans::{TextSpan, WordHighlight};
use crate::speed::Speed;
use cl_core::{ClipId, ClipLinkId, GroupId, MarkerId, MediaId, MulticamId, Time, TimeRange, TrackId};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Timeline {
    /// Index 0 is the top-most track visually.
    pub tracks: Vec<Track>,
    #[serde(default)]
    pub markers: Vec<Marker>,
    #[serde(default)]
    pub groups: Vec<ClipGroup>,
    /// Multi-camera groups (synced angles) used by multicam clips.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub multicam: Vec<MulticamGroup>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum TrackKind {
    Video,
    Audio,
    Text,
    Sticker,
    Effect,
    Filter,
    Adjustment,
    Caption,
}

impl TrackKind {
    pub fn is_visual(self) -> bool {
        !matches!(self, Self::Audio)
    }

    /// Visual band order above the main track: larger = higher on screen.
    pub fn band(self) -> u8 {
        match self {
            Self::Audio => 0,
            Self::Video => 1,
            Self::Sticker => 2,
            Self::Text => 3,
            Self::Caption => 4,
            Self::Effect => 5,
            Self::Filter => 6,
            Self::Adjustment => 7,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Track {
    pub id: TrackId,
    pub kind: TrackKind,
    #[serde(default)]
    pub is_main: bool,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub muted: bool,
    /// While any track is solo, only solo tracks are heard.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub solo: bool,
    /// Height on screen (`None`: by kind).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<String>,
    /// Fader, dB.
    #[serde(default, skip_serializing_if = "is_default")]
    pub volume_db: f32,
    /// -1 (left) .. 1 (right).
    #[serde(default, skip_serializing_if = "is_default")]
    pub pan: f32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub audio_fx: Vec<AudioFx>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck: Option<Duck>,
    /// Sorted by start, non-overlapping (invariant 1).
    pub clips: Vec<Clip>,
}

impl Track {
    pub fn new(kind: TrackKind) -> Self {
        Self {
            id: TrackId::new(),
            kind,
            is_main: false,
            name: None,
            locked: false,
            hidden: false,
            muted: false,
            solo: false,
            height: None,
            color: None,
            volume_db: 0.0,
            pan: 0.0,
            audio_fx: Vec::new(),
            duck: None,
            clips: Vec::new(),
        }
    }

    pub fn main() -> Self {
        Self { is_main: true, ..Self::new(TrackKind::Video) }
    }

    pub fn end(&self) -> Time {
        self.clips.last().map_or(Time::ZERO, Clip::end)
    }

    pub fn sort(&mut self) {
        self.clips.sort_by_key(|c| (c.start, c.id));
    }

    /// True if `range` overlaps no clip (ignoring `except`).
    pub fn is_free(&self, range: TimeRange, except: &[ClipId]) -> bool {
        !self.clips.iter().any(|c| !except.contains(&c.id) && c.range().intersects(&range))
    }

    /// Index of the clip containing `t`.
    pub fn clip_at(&self, t: Time) -> Option<usize> {
        let i = self.clips.partition_point(|c| c.start <= t);
        let i = i.checked_sub(1)?;
        self.clips[i].range().contains(t).then_some(i)
    }

    /// Whether clips of kind `k` may live on this track (invariant 6).
    pub fn accepts(&self, k: &ClipKind) -> bool {
        matches!(
            (self.kind, k),
            (TrackKind::Video, ClipKind::Media(_) | ClipKind::Compound(_) | ClipKind::Shape(_))
                | (TrackKind::Audio, ClipKind::Media(_))
                | (TrackKind::Text, ClipKind::Text(_))
                | (TrackKind::Sticker, ClipKind::Sticker(_) | ClipKind::Shape(_))
                | (TrackKind::Effect, ClipKind::Effect(_))
                | (TrackKind::Filter, ClipKind::Filter(_))
                | (TrackKind::Adjustment, ClipKind::Adjustment(_))
                | (TrackKind::Caption, ClipKind::Caption(_))
        )
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Marker {
    pub id: MarkerId,
    pub time: Time,
    pub color: String,
    #[serde(default)]
    pub label: String,
    /// Longer than zero: the marker covers a stretch.
    #[serde(default, skip_serializing_if = "no_time")]
    pub duration: Time,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub note: String,
}

/// Synced camera angles sharing one timebase ("group time"). Angle `i`'s
/// source time `s` is group time `s + angles[i].offset`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MulticamGroup {
    pub id: MulticamId,
    pub name: String,
    pub angles: Vec<MulticamAngle>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MulticamAngle {
    pub media: MediaId,
    pub name: String,
    /// Group time at the angle's source time 0.
    pub offset: Time,
}

impl MulticamGroup {
    /// Group-time range covered by any angle.
    pub fn span(&self, media: &IndexMap<MediaId, crate::MediaAsset>) -> (Time, Time) {
        let mut lo = Time(i64::MAX);
        let mut hi = Time(i64::MIN);
        for a in &self.angles {
            let d = media.get(&a.media).map_or(Time::ZERO, |m| m.info.duration);
            lo = lo.min(a.offset);
            hi = hi.max(a.offset + d);
        }
        if lo > hi { (Time::ZERO, Time::ZERO) } else { (lo, hi) }
    }
}

/// A media clip's place in a multicam group: which angle it shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MulticamRef {
    pub group: MulticamId,
    pub angle: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ClipGroup {
    pub id: GroupId,
    pub clips: Vec<ClipId>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Clip {
    pub id: ClipId,
    #[serde(default)]
    pub name: String,
    /// Timeline position.
    pub start: Time,
    /// Timeline duration (after speed).
    pub duration: Time,
    #[serde(default = "yes")]
    pub enabled: bool,
    pub kind: ClipKind,
    #[serde(default)]
    pub transition_out: Option<Transition>,
    #[serde(default)]
    pub link: Option<ClipLinkId>,
    #[serde(default)]
    pub attached_to: Option<ClipId>,
    /// Colour label, for sorting clips by eye.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Markers that move with the clip (times from its start).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub markers: Vec<Marker>,
    /// Other colour versions of this clip, for comparing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grades: Option<GradeVersions>,
}

/// Colour versions A, B and C. The one in use lives in the clip itself; its
/// place here is out of date until another one is chosen.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct GradeVersions {
    pub active: u8,
    pub stored: [Option<Box<Grade>>; 3],
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct Grade {
    pub adjustment: ColorAdjust,
    pub filter: Option<FilterInstance>,
}

fn yes() -> bool {
    true
}

#[allow(clippy::trivially_copy_pass_by_ref)] // the signature serde wants
fn no_time(t: &Time) -> bool {
    *t == Time::ZERO
}

impl Clip {
    pub fn end(&self) -> Time {
        self.start + self.duration
    }

    pub fn range(&self) -> TimeRange {
        TimeRange::new(self.start, self.duration)
    }

    pub fn new(name: impl Into<String>, start: Time, duration: Time, kind: ClipKind) -> Self {
        Self {
            id: ClipId::new(),
            name: name.into(),
            start,
            duration,
            enabled: true,
            kind,
            transition_out: None,
            link: None,
            attached_to: None,
            label: None,
            markers: Vec::new(),
            grades: None,
        }
    }

    /// Builds a clip for a media asset with default properties.
    pub fn from_media(asset: &MediaAsset, start: Time) -> Self {
        Self::new(asset.name.clone(), start, asset.default_duration(), ClipKind::Media(MediaClip::new(asset.id)))
    }

    /// What a text or caption clip says.
    pub fn text_content(&self) -> Option<&str> {
        match &self.kind {
            ClipKind::Text(t) => Some(&t.content),
            ClipKind::Caption(c) => Some(&c.text),
            _ => None,
        }
    }

    pub fn media(&self) -> Option<&MediaClip> {
        match &self.kind {
            ClipKind::Media(m) => Some(m),
            _ => None,
        }
    }

    pub fn media_mut(&mut self) -> Option<&mut MediaClip> {
        match &mut self.kind {
            ClipKind::Media(m) => Some(m),
            _ => None,
        }
    }

    /// Visual props for kinds that have them.
    pub fn visual(&self) -> Option<&VisualProps> {
        match &self.kind {
            ClipKind::Media(m) => Some(&m.visual),
            ClipKind::Text(t) => Some(&t.visual),
            ClipKind::Sticker(s) => Some(&s.visual),
            ClipKind::Compound(c) => Some(&c.visual),
            ClipKind::Shape(s) => Some(&s.visual),
            ClipKind::Caption(c) => Some(&c.visual),
            _ => None,
        }
    }

    pub fn visual_mut(&mut self) -> Option<&mut VisualProps> {
        match &mut self.kind {
            ClipKind::Media(m) => Some(&mut m.visual),
            ClipKind::Text(t) => Some(&mut t.visual),
            ClipKind::Sticker(s) => Some(&mut s.visual),
            ClipKind::Compound(c) => Some(&mut c.visual),
            ClipKind::Shape(s) => Some(&mut s.visual),
            ClipKind::Caption(c) => Some(&mut c.visual),
            _ => None,
        }
    }

    pub fn audio(&self) -> Option<&AudioProps> {
        match &self.kind {
            ClipKind::Media(m) => Some(&m.audio),
            ClipKind::Compound(c) => Some(&c.audio),
            _ => None,
        }
    }

    pub fn audio_mut(&mut self) -> Option<&mut AudioProps> {
        match &mut self.kind {
            ClipKind::Media(m) => Some(&mut m.audio),
            ClipKind::Compound(c) => Some(&mut c.audio),
            _ => None,
        }
    }

    pub fn animations_mut(&mut self) -> Option<&mut ClipAnimations> {
        match &mut self.kind {
            ClipKind::Media(m) => Some(&mut m.animation),
            ClipKind::Text(t) => Some(&mut t.animation),
            ClipKind::Sticker(s) => Some(&mut s.animation),
            ClipKind::Caption(c) => Some(&mut c.animation),
            ClipKind::Compound(c) => Some(&mut c.animation),
            ClipKind::Shape(s) => Some(&mut s.animation),
            _ => None,
        }
    }

    /// Kind of track this clip naturally belongs on.
    pub fn natural_track_kind(&self, media_kind: Option<MediaKind>) -> TrackKind {
        match &self.kind {
            ClipKind::Media(m) => {
                if media_kind == Some(MediaKind::Audio) || m.audio_only {
                    TrackKind::Audio
                } else {
                    TrackKind::Video
                }
            }
            ClipKind::Compound(_) => TrackKind::Video,
            ClipKind::Shape(s) if s.shape == ShapeKind::Background => TrackKind::Video,
            ClipKind::Shape(_) => TrackKind::Sticker,
            ClipKind::Text(_) => TrackKind::Text,
            ClipKind::Sticker(_) => TrackKind::Sticker,
            ClipKind::Effect(_) => TrackKind::Effect,
            ClipKind::Filter(_) => TrackKind::Filter,
            ClipKind::Adjustment(_) => TrackKind::Adjustment,
            ClipKind::Caption(_) => TrackKind::Caption,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum ClipKind {
    Media(MediaClip),
    Text(TextClip),
    Sticker(StickerClip),
    Effect(EffectClip),
    Filter(FilterClip),
    Adjustment(AdjustmentClip),
    Compound(CompoundClip),
    Caption(CaptionClip),
    Shape(ShapeClip),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MediaClip {
    pub media: MediaId,
    /// Source time at clip start (for reversed clips: source time at clip end).
    pub source_in: Time,
    #[serde(default)]
    pub speed: Speed,
    #[serde(default)]
    pub reversed: bool,
    /// Freeze-frame clips show a single source time.
    #[serde(default)]
    pub freeze: Option<Time>,
    #[serde(default)]
    pub visual: VisualProps,
    #[serde(default)]
    pub audio: AudioProps,
    #[serde(default)]
    pub effects: Vec<EffectInstance>,
    #[serde(default)]
    pub filter: Option<FilterInstance>,
    #[serde(default)]
    pub adjustment: ColorAdjust,
    #[serde(default)]
    pub mask: Option<Mask>,
    /// Masks after the first one.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub more_masks: Vec<Mask>,
    #[serde(default)]
    pub chroma_key: Option<ChromaKey>,
    #[serde(default)]
    pub animation: ClipAnimations,
    /// Frame blending for slow motion.
    #[serde(default)]
    pub frame_blend: bool,
    /// Uses pictures computed between the frames where they have been made
    /// (see [`crate::project::SmoothPart`]); blends frames until then.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub smooth: bool,
    /// Audio-only use of a video file (separated / extracted audio).
    #[serde(default)]
    pub audio_only: bool,
    /// Video stabilization (`None` = off).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stabilize: Option<Stabilize>,
    /// Multicam segment: the group and the angle shown.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multicam: Option<MulticamRef>,
    /// Which of the file's audio streams is heard.
    #[serde(default, skip_serializing_if = "is_default")]
    pub audio_stream: u32,
}

impl MediaClip {
    pub fn new(media: MediaId) -> Self {
        Self {
            media,
            source_in: Time::ZERO,
            speed: Speed::default(),
            reversed: false,
            freeze: None,
            visual: VisualProps::default(),
            audio: AudioProps::default(),
            effects: Vec::new(),
            filter: None,
            adjustment: ColorAdjust::default(),
            mask: None,
            more_masks: Vec::new(),
            chroma_key: None,
            animation: ClipAnimations::default(),
            frame_blend: false,
            smooth: false,
            audio_only: false,
            stabilize: None,
            multicam: None,
            audio_stream: 0,
        }
    }

    /// Source duration consumed by a timeline duration.
    pub fn source_duration(&self, timeline_duration: Time) -> Time {
        if self.freeze.is_some() {
            return Time::ZERO;
        }
        self.speed.source_offset(timeline_duration, timeline_duration)
    }

    /// Source time displayed at clip-relative output time `t`.
    pub fn source_time_at(&self, t: Time, duration: Time) -> Time {
        if let Some(f) = self.freeze {
            return f;
        }
        let t = t.clamp_to(Time::ZERO, duration);
        if self.reversed {
            let total = self.speed.source_offset(duration, duration);
            let off = self.speed.source_offset(t, duration);
            self.source_in + total - off
        } else {
            self.source_in + self.speed.source_offset(t, duration)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct TextClip {
    pub content: String,
    #[serde(default)]
    pub style: TextStyle,
    #[serde(default)]
    pub visual: VisualProps,
    #[serde(default)]
    pub animation: ClipAnimations,
    #[serde(default)]
    pub bubble: Option<String>,
    #[serde(default)]
    pub bubble_style: BubbleStyle,
    /// Styles of parts of the text.
    #[serde(default)]
    pub spans: Vec<TextSpan>,
    #[serde(default)]
    pub effects: Vec<EffectInstance>,
}

impl TextClip {
    pub fn new(content: impl Into<String>) -> Self {
        Self {
            content: content.into(),
            style: TextStyle::default(),
            visual: VisualProps::default(),
            animation: ClipAnimations::default(),
            bubble: None,
            bubble_style: BubbleStyle::default(),
            spans: Vec::new(),
            effects: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct StickerClip {
    /// Built-in sticker id (`builtin:...`) or imported media id.
    pub sticker_id: String,
    #[serde(default)]
    pub media: Option<MediaId>,
    #[serde(default = "sticker_visual")]
    pub visual: VisualProps,
    #[serde(default)]
    pub animation: ClipAnimations,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tint: Option<Tint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outline: Option<StrokeStyle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShadowStyle>,
}

/// A drawn shape or a full-canvas background.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ShapeClip {
    pub shape: ShapeKind,
    /// Width and height on a canvas with a 1080 px short side.
    pub size: cl_core::Vec2,
    #[serde(default)]
    pub fill: Option<Fill>,
    #[serde(default = "no_stroke")]
    pub stroke: StrokeStyle,
    /// Corner rounding, 0..1 of the half short side.
    #[serde(default)]
    pub corner: f32,
    /// Corners of polygons, tips of stars.
    #[serde(default = "five")]
    pub points: u32,
    /// Inner radius of stars, 0..1; head size of arrows.
    #[serde(default = "half")]
    pub inner: f32,
    #[serde(default)]
    pub visual: VisualProps,
    #[serde(default)]
    pub animation: ClipAnimations,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default)]
    pub mask: Option<Mask>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shadow: Option<ShadowStyle>,
}

fn no_stroke() -> StrokeStyle {
    StrokeStyle { enabled: false, ..Default::default() }
}

fn five() -> u32 {
    5
}

fn half() -> f32 {
    0.5
}

impl ShapeClip {
    pub fn new(shape: ShapeKind) -> Self {
        Self {
            shape,
            size: match shape {
                ShapeKind::Line | ShapeKind::Arrow => cl_core::Vec2::new(480.0, 90.0),
                _ => cl_core::Vec2::splat(320.0),
            },
            fill: Some(Fill::Solid { color: cl_core::Color::WHITE }),
            stroke: no_stroke(),
            corner: 0.0,
            points: 5,
            inner: 0.5,
            visual: VisualProps::default(),
            animation: ClipAnimations::default(),
            effects: Vec::new(),
            mask: None,
            shadow: None,
        }
    }
}

fn sticker_visual() -> VisualProps {
    VisualProps { scale: Animatable::constant(cl_core::Vec2::splat(0.35)), ..VisualProps::default() }
}

impl StickerClip {
    pub fn new(sticker_id: impl Into<String>) -> Self {
        Self {
            sticker_id: sticker_id.into(),
            media: None,
            visual: sticker_visual(),
            animation: ClipAnimations::default(),
            effects: Vec::new(),
            tint: None,
            outline: None,
            shadow: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EffectClip {
    pub effect: EffectInstance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct FilterClip {
    pub filter: FilterInstance,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AdjustmentClip {
    #[serde(default)]
    pub adjustment: ColorAdjust,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    /// Limits the layer to a part of the canvas.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mask: Option<Mask>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CompoundClip {
    pub timeline: Box<Timeline>,
    #[serde(default)]
    pub source_in: Time,
    #[serde(default)]
    pub visual: VisualProps,
    #[serde(default)]
    pub audio: AudioProps,
    #[serde(default)]
    pub animation: ClipAnimations,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<EffectInstance>,
    #[serde(default)]
    pub filter: Option<FilterInstance>,
    #[serde(default)]
    pub adjustment: ColorAdjust,
    #[serde(default)]
    pub mask: Option<Mask>,
    /// Playback rate.
    #[serde(default = "one")]
    pub rate: f64,
}

fn one() -> f64 {
    1.0
}

impl CompoundClip {
    pub fn new(timeline: Timeline) -> Self {
        Self {
            timeline: Box::new(timeline),
            source_in: Time::ZERO,
            visual: VisualProps::default(),
            audio: AudioProps::default(),
            animation: ClipAnimations::default(),
            effects: Vec::new(),
            filter: None,
            adjustment: ColorAdjust::default(),
            mask: None,
            rate: 1.0,
        }
    }

    /// Time inside for clip-relative time `t`.
    pub fn inner_time(&self, t: Time) -> Time {
        self.source_in + t.scale_f64(self.rate)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CaptionClip {
    pub text: String,
    #[serde(default = "caption_style")]
    pub style: TextStyle,
    #[serde(default = "caption_visual")]
    pub visual: VisualProps,
    #[serde(default)]
    pub spans: Vec<TextSpan>,
    #[serde(default)]
    pub animation: ClipAnimations,
    /// Highlights the word being spoken.
    #[serde(default)]
    pub highlight: Option<WordHighlight>,
    /// Start of each word relative to the clip; empty = by word length.
    #[serde(default)]
    pub word_times: Vec<Time>,
}

pub fn caption_style() -> TextStyle {
    TextStyle {
        font_size: 54.0,
        stroke: crate::props::StrokeStyle { enabled: true, ..Default::default() },
        ..TextStyle::default()
    }
}

pub fn caption_visual() -> VisualProps {
    VisualProps { position: Animatable::constant(cl_core::Vec2::new(0.0, 0.75)), ..VisualProps::default() }
}

/// Captions without a width of their own wrap here.
pub const CAPTION_WRAP: f32 = 0.9;

impl CaptionClip {
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: caption_style(),
            visual: caption_visual(),
            spans: Vec::new(),
            animation: ClipAnimations::default(),
            highlight: None,
            word_times: Vec::new(),
        }
    }
}

impl Timeline {
    pub fn duration(&self) -> Time {
        self.tracks.iter().map(Track::end).max().unwrap_or(Time::ZERO)
    }

    pub fn main_index(&self) -> Option<usize> {
        self.tracks.iter().position(|t| t.is_main)
    }

    pub fn track(&self, id: TrackId) -> Option<&Track> {
        self.tracks.iter().find(|t| t.id == id)
    }

    pub fn track_mut(&mut self, id: TrackId) -> Option<&mut Track> {
        self.tracks.iter_mut().find(|t| t.id == id)
    }

    pub fn track_index(&self, id: TrackId) -> Option<usize> {
        self.tracks.iter().position(|t| t.id == id)
    }

    /// `(track index, clip index)` of a clip.
    pub fn locate(&self, id: ClipId) -> Option<(usize, usize)> {
        self.tracks.iter().enumerate().find_map(|(ti, t)| t.clips.iter().position(|c| c.id == id).map(|ci| (ti, ci)))
    }

    pub fn clip(&self, id: ClipId) -> Option<&Clip> {
        self.locate(id).map(|(t, c)| &self.tracks[t].clips[c])
    }

    pub fn clip_mut(&mut self, id: ClipId) -> Option<&mut Clip> {
        let (t, c) = self.locate(id)?;
        Some(&mut self.tracks[t].clips[c])
    }

    pub fn clips(&self) -> impl Iterator<Item = &Clip> {
        self.tracks.iter().flat_map(|t| t.clips.iter())
    }

    pub fn group_of(&self, id: ClipId) -> Option<&ClipGroup> {
        self.groups.iter().find(|g| g.clips.contains(&id))
    }

    /// All edit points (clip starts/ends) sorted and deduplicated.
    pub fn edit_points(&self) -> Vec<Time> {
        let mut v: Vec<Time> = self.clips().flat_map(|c| [c.start, c.end()]).collect();
        v.sort();
        v.dedup();
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn source_time_constant_and_reverse() {
        let mut m = MediaClip::new(MediaId::new());
        m.source_in = Time::from_secs(2);
        m.speed = Speed::constant(2.0);
        let d = Time::from_secs(5);
        assert_eq!(m.source_time_at(Time::ZERO, d), Time::from_secs(2));
        assert_eq!(m.source_time_at(Time::from_secs(1), d), Time::from_secs(4));
        assert_eq!(m.source_duration(d), Time::from_secs(10));
        m.reversed = true;
        assert_eq!(m.source_time_at(Time::ZERO, d), Time::from_secs(12));
        assert_eq!(m.source_time_at(d, d), Time::from_secs(2));
        m.freeze = Some(Time::from_secs(7));
        assert_eq!(m.source_time_at(Time::from_secs(3), d), Time::from_secs(7));
    }

    #[test]
    fn clip_at_and_free() {
        let mut t = Track::new(TrackKind::Text);
        for s in [0, 10, 30] {
            t.clips.push(Clip::new("x", Time(s), Time(5), ClipKind::Text(TextClip::new("a"))));
        }
        assert_eq!(t.clip_at(Time(12)), Some(1));
        assert_eq!(t.clip_at(Time(20)), None);
        assert!(t.is_free(TimeRange::new(Time(15), Time(15)), &[]));
        assert!(!t.is_free(TimeRange::new(Time(14), Time(2)), &[]));
    }

    #[test]
    fn clip_kind_serde_tagged() {
        let c = Clip::new("t", Time(0), Time(1), ClipKind::Text(TextClip::new("hi")));
        let v = serde_json::to_value(&c).unwrap();
        assert_eq!(v["kind"]["type"], "text");
        assert_eq!(v["kind"]["content"], "hi");
        let back: Clip = serde_json::from_value(v).unwrap();
        assert_eq!(back, c);
    }
}
