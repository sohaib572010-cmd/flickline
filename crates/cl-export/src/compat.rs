//! Which codecs, sound formats and extras go into which file, in one place
//! for the pipeline and the dialog.

use crate::ExportError;
use crate::encoder::{self, EncoderCaps};
use crate::settings::{AnimationFormat, AudioFormat, Container, ExportSettings, VideoCodec};
use serde::{Deserialize, Serialize};

pub const CONTAINERS: [Container; 4] = [Container::Mp4, Container::Mov, Container::Webm, Container::Mkv];
pub const CODECS: [VideoCodec; 5] =
    [VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1, VideoCodec::Prores, VideoCodec::Vp9];

/// Video codecs a container takes, the usual one first.
pub fn video_codecs(c: Container) -> &'static [VideoCodec] {
    match c {
        Container::Mp4 => &[VideoCodec::H264, VideoCodec::Hevc, VideoCodec::Av1, VideoCodec::Vp9],
        Container::Mov => &[VideoCodec::Prores, VideoCodec::H264, VideoCodec::Hevc],
        Container::Webm => &[VideoCodec::Vp9, VideoCodec::Av1],
        Container::Mkv => &CODECS,
    }
}

/// Sound formats a container takes, the usual one first.
pub fn audio_formats(c: Container) -> &'static [AudioFormat] {
    match c {
        Container::Mp4 => &[AudioFormat::Aac, AudioFormat::Mp3, AudioFormat::Opus],
        Container::Mov => &[AudioFormat::Aac, AudioFormat::Wav, AudioFormat::Wav24],
        Container::Webm => &[AudioFormat::Opus],
        Container::Mkv => &[
            AudioFormat::Aac,
            AudioFormat::Opus,
            AudioFormat::Flac,
            AudioFormat::Mp3,
            AudioFormat::Wav,
            AudioFormat::Wav24,
        ],
    }
}

/// Codecs that can keep the canvas transparent, with the container for it.
pub fn alpha_ok(codec: VideoCodec, c: Container) -> bool {
    matches!(
        (codec, c),
        (VideoCodec::Prores, Container::Mov | Container::Mkv) | (VideoCodec::Vp9, Container::Webm | Container::Mkv)
    )
}

/// More than 8 bits per channel. ProRes always has 10.
pub fn ten_bit_ok(codec: VideoCodec) -> bool {
    codec != VideoCodec::H264
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ContainerCaps {
    pub container: Container,
    pub codecs: Vec<VideoCodec>,
    pub audio: Vec<AudioFormat>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CodecCaps {
    pub codec: VideoCodec,
    /// Encoders that work on this computer, hardware first.
    pub encoders: Vec<String>,
    pub ten_bit: bool,
    /// Containers in which it can be transparent.
    pub alpha: Vec<Container>,
}

/// What this computer can export.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ExportCaps {
    pub containers: Vec<ContainerCaps>,
    pub codecs: Vec<CodecCaps>,
    /// Sound-only files.
    pub audio: Vec<AudioFormat>,
    pub animations: Vec<AnimationFormat>,
}

pub fn export_caps(caps: &EncoderCaps) -> ExportCaps {
    let codecs: Vec<CodecCaps> = CODECS
        .into_iter()
        .map(|codec| CodecCaps {
            codec,
            encoders: encoder::working(codec, caps),
            ten_bit: ten_bit_ok(codec),
            alpha: CONTAINERS.into_iter().filter(|c| alpha_ok(codec, *c)).collect(),
        })
        .filter(|c| !c.encoders.is_empty())
        .collect();
    let sound = |f: &AudioFormat| caps.has(encoder::audio_encoder(*f));
    let containers = CONTAINERS
        .into_iter()
        .map(|container| ContainerCaps {
            container,
            codecs: video_codecs(container).iter().copied().filter(|c| codecs.iter().any(|x| x.codec == *c)).collect(),
            audio: audio_formats(container).iter().copied().filter(sound).collect(),
        })
        .filter(|c| !c.codecs.is_empty())
        .collect();
    let audio = [
        AudioFormat::Mp3,
        AudioFormat::Aac,
        AudioFormat::Wav,
        AudioFormat::Wav24,
        AudioFormat::Flac,
        AudioFormat::Opus,
    ];
    let animations =
        [(AnimationFormat::Gif, "gif"), (AnimationFormat::Webp, "libwebp_anim"), (AnimationFormat::Apng, "apng")];
    ExportCaps {
        containers,
        codecs,
        audio: audio.into_iter().filter(|f| sound(f)).collect(),
        animations: animations.into_iter().filter(|(_, e)| caps.has(e)).map(|(a, _)| a).collect(),
    }
}

/// Refuses combinations no player could open instead of quietly changing them.
pub fn check(s: &ExportSettings) -> Result<(), ExportError> {
    let no = |m: String| Err(ExportError::Unsupported(m));
    let Some(v) = &s.video else {
        return Ok(());
    };
    let ext = v.container.ext().to_uppercase();
    if !video_codecs(v.container).contains(&v.codec) {
        return no(format!("{ext} files cannot hold {} video", codec_name(v.codec)));
    }
    if let Some(a) = &s.audio
        && !audio_formats(v.container).contains(&a.format)
    {
        return no(format!("{ext} files cannot hold {} sound", audio_name(a.format)));
    }
    if v.alpha && !alpha_ok(v.codec, v.container) {
        return no(format!("{} in {ext} cannot be transparent", codec_name(v.codec)));
    }
    if v.ten_bit && !ten_bit_ok(v.codec) {
        return no(format!("{} has no 10-bit mode here", codec_name(v.codec)));
    }
    if v.fps.num <= 0 || v.fps.den <= 0 || v.fps.as_f64() > 240.0 {
        return no("the frame rate is not usable".into());
    }
    Ok(())
}

pub fn codec_name(c: VideoCodec) -> &'static str {
    match c {
        VideoCodec::H264 => "H.264",
        VideoCodec::Hevc => "HEVC",
        VideoCodec::Av1 => "AV1",
        VideoCodec::Prores => "ProRes",
        VideoCodec::Vp9 => "VP9",
    }
}

pub fn audio_name(f: AudioFormat) -> &'static str {
    match f {
        AudioFormat::Aac => "AAC",
        AudioFormat::Mp3 => "MP3",
        AudioFormat::Wav => "WAV",
        AudioFormat::Wav24 => "24-bit WAV",
        AudioFormat::Flac => "FLAC",
        AudioFormat::Opus => "Opus",
    }
}
