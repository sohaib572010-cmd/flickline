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

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "type", rename_all = "camelCase")]
pub enum Bitrate {
    Lower,
    Recommended,
    Higher,
    Custom {
        kbps: u32,
        mode: RateMode,
    },
    /// Constant quality on the x264 scale: 0 is lossless, 51 the worst, 18 to 28 is usual.
    Quality {
        crf: u32,
    },
    /// The whole file is about this many megabytes. Software encoders use two passes.
    TargetSize {
        mb: f32,
    },
}

/// How much time the encoder may spend.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum EncodeSpeed {
    Fast,
    #[default]
    Balanced,
    Best,
}

/// What happens when the output has another shape than the canvas.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum FrameFit {
    /// Everything is visible, with black bars.
    #[default]
    Contain,
    /// The frame is filled, the edges are cut off.
    Cover,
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
    Mkv,
}

impl Container {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Mp4 => "mp4",
            Self::Mov => "mov",
            Self::Webm => "webm",
            Self::Mkv => "mkv",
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
    /// WAV with 24 bits.
    Wav24,
    Flac,
    Opus,
}

impl AudioFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Aac => "m4a",
            Self::Mp3 => "mp3",
            Self::Wav | Self::Wav24 => "wav",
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
    /// Width and height in pixels instead of `resolution`.
    #[serde(default)]
    pub size: Option<[u32; 2]>,
    #[serde(default)]
    pub fit: FrameFit,
    /// The encoder by name; none = the best one that works.
    #[serde(default)]
    pub encoder: Option<String>,
    #[serde(default)]
    pub speed: EncodeSpeed,
    /// Seconds between keyframes; none = the encoder decides.
    #[serde(default)]
    pub key_secs: Option<f32>,
    #[serde(default)]
    pub ten_bit: bool,
    /// Keeps the canvas transparent.
    #[serde(default)]
    pub alpha: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportAudio", rename_all = "camelCase")]
pub struct AudioSettings {
    pub format: AudioFormat,
    pub sample_rate: u32,
    pub bitrate_kbps: u32,
    #[serde(default)]
    pub mono: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportGif", rename_all = "camelCase")]
pub struct GifSettings {
    pub width: u32,
    pub fps: u32,
    #[serde(default)]
    pub format: AnimationFormat,
    /// Plays once instead of forever.
    #[serde(default)]
    pub once: bool,
    /// Flat colours instead of a dither pattern (smaller files).
    #[serde(default)]
    pub no_dither: bool,
    /// Keeps the canvas transparent.
    #[serde(default)]
    pub alpha: bool,
}

/// Animated pictures.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum AnimationFormat {
    #[default]
    Gif,
    Webp,
    Apng,
}

impl AnimationFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Gif => "gif",
            Self::Webp => "webp",
            // Browsers and viewers know animated PNG by the normal extension.
            Self::Apng => "png",
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ImageFormat {
    #[default]
    Png,
    Jpeg,
    Webp,
}

impl ImageFormat {
    pub fn ext(self) -> &'static str {
        match self {
            Self::Png => "png",
            Self::Jpeg => "jpg",
            Self::Webp => "webp",
        }
    }
}

/// One picture per frame, in a folder of its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename = "ExportImages", rename_all = "camelCase")]
pub struct ImageSettings {
    pub format: ImageFormat,
    pub resolution: Resolution,
    pub fps: Rational,
    /// Keeps the canvas transparent (not in JPEG).
    #[serde(default)]
    pub alpha: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum SubtitleMode {
    #[default]
    None,
    /// A subtitle track in the video file that the viewer can switch on.
    Track,
    /// An SRT file next to the video.
    File,
}

/// Facts written into the file.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase", default)]
pub struct ExportTags {
    pub title: String,
    pub author: String,
    pub comment: String,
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
    /// Replace an existing file of the same name.
    #[serde(default)]
    pub overwrite: bool,
    #[serde(default)]
    pub images: Option<ImageSettings>,
    #[serde(default)]
    pub subtitles: SubtitleMode,
    /// Leaves the captions out of the picture.
    #[serde(default)]
    pub no_burned_captions: bool,
    /// Turns the timeline's markers into chapters.
    #[serde(default)]
    pub chapters: bool,
    #[serde(default)]
    pub tags: ExportTags,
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
                size: None,
                fit: FrameFit::default(),
                encoder: None,
                speed: EncodeSpeed::default(),
                key_secs: None,
                ten_bit: false,
                alpha: false,
            }),
            audio: Some(AudioSettings {
                format: if container == Container::Webm { AudioFormat::Opus } else { AudioFormat::Aac },
                sample_rate: 48_000,
                bitrate_kbps: 192,
                mono: false,
            }),
            gif: None,
            range: None,
            hw_encode: true,
            overwrite: false,
            images: None,
            subtitles: SubtitleMode::None,
            no_burned_captions: false,
            chapters: false,
            tags: ExportTags::default(),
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

/// The size of the video file's picture.
pub fn video_size(canvas_w: u32, canvas_h: u32, v: &VideoSettings) -> (u32, u32) {
    match v.size {
        Some([w, h]) => (w.clamp(16, 8192) / 2 * 2, h.clamp(16, 8192) / 2 * 2),
        None => output_size(canvas_w, canvas_h, v.resolution),
    }
}

/// The size to render at so that the canvas, kept in shape, fits into or covers `out`.
pub fn render_size(canvas_w: u32, canvas_h: u32, out: (u32, u32), fit: FrameFit) -> (u32, u32) {
    let (cw, ch) = (f64::from(canvas_w.max(2)), f64::from(canvas_h.max(2)));
    let (kx, ky) = (f64::from(out.0) / cw, f64::from(out.1) / ch);
    let k = match fit {
        FrameFit::Contain => kx.min(ky),
        FrameFit::Cover => kx.max(ky),
    };
    let even = |v: f64| ((v / 2.0).round() as u32).max(8) * 2;
    let (w, h) = (even(cw * k), even(ch * k));
    // Rounding must not turn a full frame into one with a line of black.
    let near = |a: u32, b: u32| if a.abs_diff(b) <= 2 { b } else { a };
    (near(w, out.0), near(h, out.1))
}

/// Bits per second of the sound, in kbit.
pub fn audio_kbps(a: &AudioSettings) -> f64 {
    let ch = if a.mono { 1.0 } else { 2.0 };
    let raw = f64::from(a.sample_rate) * ch / 1000.0;
    match a.format {
        AudioFormat::Wav => raw * 16.0,
        AudioFormat::Wav24 => raw * 24.0,
        AudioFormat::Flac => raw * 10.0,
        _ => f64::from(a.bitrate_kbps),
    }
}

/// Video bitrate in kbit/s. Recommended is about 0.16 bits per pixel and frame
/// for H.264 (1080p30 ≈ 10 Mbit/s), less for the newer codecs. For constant
/// quality it is only a guess.
pub fn video_kbps(v: &VideoSettings, w: u32, h: u32) -> u32 {
    let px = f64::from(w) * f64::from(h) * v.fps.as_f64();
    let codec = match v.codec {
        VideoCodec::H264 => 1.0,
        VideoCodec::Hevc | VideoCodec::Vp9 => 0.65,
        VideoCodec::Av1 => 0.5,
        VideoCodec::Prores => {
            // Apple's data rates at 1080p29.97: 422 HQ 220 Mbit/s, 4444 330 Mbit/s.
            return (px / (1920.0 * 1080.0 * 30.0) * if v.alpha { 330_000.0 } else { 220_000.0 }).round() as u32;
        }
    };
    let base = px * 0.16 / 1000.0 * codec;
    let k = match v.bitrate {
        Bitrate::Lower => 0.6,
        Bitrate::Recommended | Bitrate::TargetSize { .. } => 1.0,
        Bitrate::Higher => 1.6,
        Bitrate::Custom { kbps, .. } => return kbps.max(100),
        Bitrate::Quality { crf } => 2f64.powf((20.0 - f64::from(crf.min(51))) / 6.0),
    };
    (base * k).round().max(50.0) as u32
}

/// The bitrate that makes the file `mb` megabytes big.
pub fn target_kbps(mb: f32, audio: Option<&AudioSettings>, duration: Time) -> u32 {
    let secs = duration.as_secs_f64().max(0.1);
    // The container takes about 1 %.
    let all = f64::from(mb.max(0.1)) * 8000.0 * 0.985 / secs;
    (all - audio.map_or(0.0, audio_kbps)).max(50.0) as u32
}

/// Estimated output size in bytes.
pub fn estimate_bytes(s: &ExportSettings, canvas: (u32, u32), duration: Time) -> u64 {
    let secs = duration.as_secs_f64();
    let bytes = |kbps: f64| (kbps * 1000.0 / 8.0 * secs) as u64;
    if let Some(v) = &s.video {
        if let Bitrate::TargetSize { mb } = v.bitrate {
            return (f64::from(mb) * 1e6) as u64;
        }
        let (w, h) = video_size(canvas.0, canvas.1, v);
        return bytes(f64::from(video_kbps(v, w, h)) + s.audio.as_ref().map_or(0.0, audio_kbps));
    }
    if let Some(a) = &s.audio {
        return bytes(audio_kbps(a));
    }
    let shape = f64::from(canvas.1) / f64::from(canvas.0.max(1));
    if let Some(g) = &s.gif {
        let px = f64::from(g.width) * f64::from(g.width) * shape * f64::from(g.fps) * secs;
        let k = match g.format {
            AnimationFormat::Gif => 0.35,
            AnimationFormat::Webp => 0.06,
            AnimationFormat::Apng => 1.0,
        };
        return (px * k) as u64;
    }
    if let Some(i) = &s.images {
        let (w, h) = output_size(canvas.0, canvas.1, i.resolution);
        let k = match i.format {
            ImageFormat::Png => 1.5,
            ImageFormat::Jpeg => 0.25,
            ImageFormat::Webp => 0.12,
        };
        return (f64::from(w) * f64::from(h) * i.fps.as_f64() * secs * k) as u64;
    }
    0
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
        // 10 MB for 27 s with 192 kbit/s of sound.
        let k = target_kbps(10.0, s.audio.as_ref(), Time::from_secs(27));
        assert!((2700..=2780).contains(&k), "{k}");
    }

    #[test]
    fn other_shapes() {
        // Landscape into a portrait file: bars or cut edges, never squashed.
        assert_eq!(render_size(1920, 1080, (1080, 1920), FrameFit::Contain), (1080, 608));
        assert_eq!(render_size(1920, 1080, (1080, 1920), FrameFit::Cover), (3414, 1920));
        // Rounding of the same shape leaves no black line.
        assert_eq!(render_size(1920, 1080, (854, 480), FrameFit::Contain), (854, 480));
    }
}
