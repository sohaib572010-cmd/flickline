//! Export settings mirroring the export dialog (§14).

use cl_core::{Rational, Time, TimeRange};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum Resolution {
    #[serde(rename = "480p")]
    P480,
    #[serde(rename = "720p")]
    P720,
    #[serde(rename = "1080p")]
    P1080,
    #[serde(rename = "2k")]
    P2k,
    #[serde(rename = "4k")]
    P4k,
}

impl Resolution {
    pub fn short_side(self) -> u32 {
        match self {
            Self::P480 => 480,
            Self::P720 => 720,
            Self::P1080 => 1080,
            Self::P2k => 1440,
            Self::P4k => 2160,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum RateMode {
    Cbr,
    Vbr,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Bitrate {
    Lower,
    Recommended,
    Higher,
    Custom { kbps: u32, mode: RateMode },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum VideoCodec {
    H264,
    Hevc,
    Av1,
    Prores,
    Vp9,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum Container {
    Mp4,
    Mov,
    Webm,
}

impl Container {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Webm => "webm",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum AudioFormat {
    Aac,
    Mp3,
    Wav,
    Flac,
    Opus,
}

impl AudioFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Aac => "m4a",
            Self::Mp3 => "mp3",
            Self::Wav => "wav",
            Self::Flac => "flac",
            Self::Opus => "opus",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportVideo", rename_all = "camelCase")]
pub struct VideoSettings {
    pub resolution: Resolution,
    pub bitrate: Bitrate,
    pub codec: VideoCodec,
    pub container: Container,
    pub fps: Rational,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportAudio", rename_all = "camelCase")]
pub struct AudioSettings {
    pub format: AudioFormat,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportGif", rename_all = "camelCase")]
pub struct GifSettings {
    pub width: u32,
    pub fps: u32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ExportSettings {
    pub name: String,
    pub folder: String,
    pub video: Option<VideoSettings>,
    pub audio: Option<AudioSettings>,
    pub gif: Option<GifSettings>,
    /// Export only this range (selected clips / in-out).
    pub range: Option<TimeRange>,
    pub hw_encode: bool,
}

impl ExportSettings {
    /// A preset like `1080p-h264` for the CLI.
    pub fn preset(name: &str) -> Option<Self> {
        let (res, codec) = name.split_once('-')?;
        let resolution = match res {
            "480p" => Resolution::P480,
            "720p" => Resolution::P720,
            "1080p" => Resolution::P1080,
            "2k" => Resolution::P2k,
            "4k" => Resolution::P4k,
            _ => return None,
        };
        let (codec, container) = match codec {
            "h264" => (VideoCodec::H264, Container::Mp4),
            "hevc" => (VideoCodec::Hevc, Container::Mp4),
            "av1" => (VideoCodec::Av1, Container::Mp4),
            "prores" => (VideoCodec::Prores, Container::Mov),
            "vp9" => (VideoCodec::Vp9, Container::Webm),
            _ => return None,
        };
        Some(Self {
            name: "export".into(),
            folder: ".".into(),
            video: Some(VideoSettings {
                resolution,
                bitrate: Bitrate::Recommended,
                codec,
                container,
                fps: cl_core::FrameRate::FPS_30,
            }),
            audio: Some(AudioSettings {
                format: if container == Container::Webm { AudioFormat::Opus } else { AudioFormat::Aac },
                sample_rate: 48_000,
                bitrate_kbps: 192,
            }),
            gif: None,
            range: None,
            hw_encode: true,
        })
    }
}

/// Output dimensions for a canvas: the short side matches the resolution,
/// aspect follows the canvas, dimensions even.
pub fn output_size(canvas_w: u32, canvas_h: u32, res: Resolution) -> (u32, u32) {
    let short = res.short_side() as f64;
    let (w, h) = (f64::from(canvas_w.max(2)), f64::from(canvas_h.max(2)));
    let even = |v: f64| ((v / 2.0).round() as u32).max(1) * 2;
    if w >= h { (even(short * w / h), even(short)) } else { (even(short), even(short * h / w)) }
}

/// Recommended video bitrate (kbps): ~0.1 bits/pixel/frame for H.264,
/// scaled per codec, e.g. H.264 1080p30 ≈ 10 Mbps.
pub fn video_kbps(v: &VideoSettings, w: u32, h: u32) -> u32 {
    let px = f64::from(w) * f64::from(h) * v.fps.as_f64();
    let codec = match v.codec {
        VideoCodec::H264 => 1.0,
        VideoCodec::Hevc | VideoCodec::Vp9 => 0.65,
        VideoCodec::Av1 => 0.5,
        VideoCodec::Prores => 6.0,
    };
    let base = px * 0.16 / 1000.0 * codec;
    let k = match v.bitrate {
        Bitrate::Lower => 0.6,
        Bitrate::Recommended => 1.0,
        Bitrate::Higher => 1.6,
        Bitrate::Custom { kbps, .. } => return kbps.max(100),
    };
    (base * k).round() as u32
}

/// Estimated output size in bytes.
pub fn estimate_bytes(s: &ExportSettings, canvas: (u32, u32), duration: Time) -> u64 {
    let secs = duration.as_secs_f64();
    let mut kbps = 0.0;
    if let Some(v) = &s.video {
        let (w, h) = output_size(canvas.0, canvas.1, v.resolution);
        kbps += f64::from(video_kbps(v, w, h));
    }
    if let Some(a) = &s.audio {
        kbps += match a.format {
            AudioFormat::Wav => f64::from(a.sample_rate) * 2.0 * 16.0 / 1000.0,
            AudioFormat::Flac => f64::from(a.sample_rate) * 2.0 * 10.0 / 1000.0,
            _ => f64::from(a.bitrate_kbps),
        };
    }
    (kbps * 1000.0 / 8.0 * secs) as u64
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_and_rates() {
        assert_eq!(output_size(1920, 1080, Resolution::P720), (1280, 720));
        assert_eq!(output_size(1080, 1920, Resolution::P1080), (1080, 1920));
        assert_eq!(output_size(2538, 1080, Resolution::P480), (1128, 480));
        let s = ExportSettings::preset("1080p-h264").unwrap();
        let v = s.video.as_ref().unwrap();
        let k = video_kbps(v, 1920, 1080);
        assert!((9000..=11000).contains(&k), "{k}");
        let b = estimate_bytes(&s, (1920, 1080), Time::from_secs(27));
        assert!((30_000_000..=40_000_000).contains(&b), "{b}");
    }
}
