//! Project, settings and media assets.

use crate::timeline::Timeline;
use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{Color, MediaId, PresetId, ProjectId, Rational, Time};
use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

/// Current on-disk schema version.
pub const SCHEMA_VERSION: u32 = 2;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub schema: u32,
    pub id: ProjectId,
    pub name: String,
    pub settings: ProjectSettings,
    pub media: IndexMap<MediaId, MediaAsset>,
    pub timeline: Timeline,
    #[serde(default)]
    pub presets: Vec<Preset>,
    /// Folders of the media bin.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bins: Vec<Bin>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub notes: String,
}

/// A folder of the media bin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Bin {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub parent: Option<String>,
}

/// A named part of a file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Subclip {
    pub id: String,
    pub name: String,
    pub range: cl_core::TimeRange,
}

impl Project {
    pub fn new(name: impl Into<String>) -> Self {
        Self {
            schema: SCHEMA_VERSION,
            id: ProjectId::new(),
            name: name.into(),
            settings: ProjectSettings::default(),
            media: IndexMap::new(),
            timeline: Timeline::default(),
            presets: Vec::new(),
            bins: Vec::new(),
            notes: String::new(),
        }
    }

    /// Timeline duration (end of the last clip on any track).
    pub fn duration(&self) -> Time {
        self.timeline.duration()
    }

    /// Files that clips, also those inside compound clips, and backgrounds show.
    pub fn used_media(&self) -> std::collections::HashSet<MediaId> {
        fn walk(t: &Timeline, out: &mut std::collections::HashSet<MediaId>) {
            for c in t.clips() {
                match &c.kind {
                    crate::ClipKind::Media(m) => {
                        out.insert(m.media);
                    }
                    crate::ClipKind::Compound(k) => walk(&k.timeline, out),
                    _ => {}
                }
                if let Some(CanvasFill::Image { media }) = c.visual().and_then(|v| v.canvas_fill.as_ref()) {
                    out.insert(*media);
                }
            }
        }
        let mut out = std::collections::HashSet::new();
        walk(&self.timeline, &mut out);
        if let CanvasFill::Image { media } = &self.settings.background {
            out.insert(*media);
        }
        out
    }
}

/// Canvas aspect presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum AspectPreset {
    #[default]
    Original,
    #[serde(rename = "16:9")]
    R16x9,
    #[serde(rename = "9:16")]
    R9x16,
    #[serde(rename = "1:1")]
    R1x1,
    #[serde(rename = "4:3")]
    R4x3,
    #[serde(rename = "3:4")]
    R3x4,
    #[serde(rename = "21:9")]
    R21x9,
    #[serde(rename = "2.35:1")]
    R235x1,
    #[serde(rename = "2:1")]
    R2x1,
    #[serde(rename = "1.85:1")]
    R185x1,
    Custom,
}

impl AspectPreset {
    /// Width/height ratio, `None` for Original/Custom.
    pub fn ratio(self) -> Option<f64> {
        Some(match self {
            Self::Original | Self::Custom => return None,
            Self::R16x9 => 16.0 / 9.0,
            Self::R9x16 => 9.0 / 16.0,
            Self::R1x1 => 1.0,
            Self::R4x3 => 4.0 / 3.0,
            Self::R3x4 => 3.0 / 4.0,
            Self::R21x9 => 21.0 / 9.0,
            Self::R235x1 => 2.35,
            Self::R2x1 => 2.0,
            Self::R185x1 => 1.85,
        })
    }

    /// Canvas size for this ratio with the given short side (even dimensions).
    pub fn size_for_short_side(self, short: u32) -> Option<(u32, u32)> {
        let r = self.ratio()?;
        let even = |v: f64| ((v / 2.0).round() as u32) * 2;
        Some(if r >= 1.0 { (even(f64::from(short) * r), short) } else { (short, even(f64::from(short) / r)) })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Canvas {
    pub width: u32,
    pub height: u32,
    pub preset: AspectPreset,
}

impl Default for Canvas {
    fn default() -> Self {
        Self { width: 1920, height: 1080, preset: AspectPreset::Original }
    }
}

/// Canvas background for areas not covered by media.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CanvasFill {
    Color {
        color: Color,
    },
    /// Blurred copy of the bottom layer, level 1..4.
    Blur {
        amount: u8,
    },
    Image {
        media: MediaId,
    },
    Gradient {
        from: Color,
        to: Color,
        /// Degrees, 0 = left to right.
        angle: f32,
    },
}

impl Default for CanvasFill {
    fn default() -> Self {
        Self::Color { color: Color::BLACK }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ColorSpace {
    #[default]
    Rec709Sdr,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum CoverSpec {
    Frame { time: Time },
    Image { media: MediaId },
}

/// Timeline editing toggles that change command semantics. Persisted per project.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EditFlags {
    /// Main track magnet: the main track is gapless and edits ripple.
    pub magnet: bool,
    /// Linkage: overlays attached to main clips move with them.
    pub linkage: bool,
    /// Ripple edits shift all unlocked tracks, not only the edited one.
    #[serde(default)]
    pub ripple_all: bool,
}

impl Default for EditFlags {
    fn default() -> Self {
        Self { magnet: true, linkage: true, ripple_all: false }
    }
}

/// Light copies of the videos for the preview. Exports always read the originals.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ProxyUse {
    /// Made for large files (see the app's settings) and used where they exist.
    #[default]
    Auto,
    /// Made for every video.
    Always,
    /// The preview shows the originals.
    Never,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ProjectSettings {
    pub canvas: Canvas,
    pub fps: Rational,
    pub sample_rate: u32,
    pub background: CanvasFill,
    pub color_space: ColorSpace,
    /// Which files the preview plays.
    pub proxies: ProxyUse,
    pub arrange_layers: bool,
    pub cover: Option<CoverSpec>,
    pub edit: EditFlags,
    /// Copy imported media into the project folder.
    pub copy_media: bool,
    /// Master fader, dB.
    pub master_db: f32,
}

impl Default for ProjectSettings {
    fn default() -> Self {
        Self {
            canvas: Canvas::default(),
            fps: Rational::default(),
            sample_rate: 48_000,
            background: CanvasFill::default(),
            color_space: ColorSpace::Rec709Sdr,
            proxies: ProxyUse::default(),
            arrange_layers: true,
            cover: None,
            edit: EditFlags::default(),
            copy_media: false,
            master_db: 0.0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MediaKind {
    Video,
    Audio,
    Image,
    AnimatedImage,
}

impl MediaKind {
    pub fn is_visual(self) -> bool {
        !matches!(self, Self::Audio)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum MediaStatus {
    #[default]
    Ok,
    Missing,
    Unsupported,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct VideoColor {
    pub matrix: YuvMatrix,
    pub range: ColorRange,
    pub transfer: Transfer,
}

/// Result of probing a media file.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ProbeInfo {
    pub duration: Time,
    pub container: String,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Number))]
    pub file_size: u64,
    pub has_video: bool,
    pub width: u32,
    pub height: u32,
    pub fps: Option<Rational>,
    pub vfr: bool,
    /// Display rotation in degrees (0/90/180/270).
    pub rotation: i32,
    pub video_codec: Option<String>,
    pub pix_fmt: Option<String>,
    pub bit_depth: u8,
    pub color: VideoColor,
    pub has_audio: bool,
    pub audio_codec: Option<String>,
    pub sample_rate: u32,
    pub channels: u16,
    /// Frame count for animated images.
    pub frames: Option<u32>,
    /// All audio streams, in file order.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub audio_streams: Vec<AudioStream>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct AudioStream {
    pub codec: String,
    pub channels: u16,
    pub language: Option<String>,
    pub title: Option<String>,
}

impl ProbeInfo {
    /// Display size after applying rotation.
    pub fn display_size(&self) -> (u32, u32) {
        if self.rotation.rem_euclid(180) == 90 { (self.height, self.width) } else { (self.width, self.height) }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ProxyState {
    pub path: Option<String>,
    /// 0..1 while generating.
    pub progress: Option<f32>,
    /// Camera-motion analysis for stabilization (derived file).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub motion: Option<String>,
    /// Parts of the video with computed in-between pictures (derived files).
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub smooth: Vec<SmoothPart>,
}

/// A part of a video at a higher frame rate, for slow motion.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct SmoothPart {
    pub path: String,
    /// Source time.
    pub start: Time,
    pub duration: Time,
    pub fps: Rational,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct MediaAsset {
    pub id: MediaId,
    pub name: String,
    /// Absolute path.
    pub path: String,
    /// Path relative to the project dir if inside it.
    #[serde(default)]
    pub rel_path: Option<String>,
    pub kind: MediaKind,
    pub info: ProbeInfo,
    /// xxh3 of size + mtime + first/last MiB.
    pub content_hash: String,
    #[serde(default)]
    pub status: MediaStatus,
    #[serde(default)]
    pub proxy: ProxyState,
    /// Folder it lies in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bin: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// In and out point chosen in the source monitor.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub marks: Option<cl_core::TimeRange>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub subclips: Vec<Subclip>,
}

impl MediaAsset {
    /// Default timeline duration when inserting (images get 5 s).
    pub fn default_duration(&self) -> Time {
        match self.kind {
            MediaKind::Image => Time::from_secs(5),
            MediaKind::AnimatedImage if self.info.duration <= Time::ZERO => Time::from_secs(5),
            _ => self.info.duration,
        }
    }

    /// True if the source has a finite length that limits trimming.
    pub fn is_time_limited(&self) -> bool {
        matches!(self.kind, MediaKind::Video | MediaKind::Audio)
    }
}

/// Kind of a user preset ("Save as preset").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum PresetKind {
    Adjustment,
    Text,
    Clip,
    Effects,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Preset {
    pub id: PresetId,
    pub name: String,
    pub kind: PresetKind,
    #[cfg_attr(feature = "specta", specta(type = specta_typescript::Unknown))]
    pub data: serde_json::Value,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aspect_sizes() {
        assert_eq!(AspectPreset::R9x16.size_for_short_side(1080), Some((1080, 1920)));
        assert_eq!(AspectPreset::R16x9.size_for_short_side(1080), Some((1920, 1080)));
        assert_eq!(AspectPreset::R235x1.size_for_short_side(1080), Some((2538, 1080)));
        assert_eq!(AspectPreset::Original.size_for_short_side(1080), None);
        let s = serde_json::to_string(&AspectPreset::R9x16).unwrap();
        assert_eq!(s, "\"9:16\"");
    }

    #[test]
    fn display_size_rotation() {
        let p = ProbeInfo { width: 1920, height: 1080, rotation: 90, ..ProbeInfo::default() };
        assert_eq!(p.display_size(), (1080, 1920));
    }
}
