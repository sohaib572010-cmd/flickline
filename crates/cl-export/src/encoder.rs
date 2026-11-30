//! Encoder capability probing and argument construction (§14).

use crate::settings::{AudioFormat, Bitrate, Container, RateMode, VideoCodec, VideoSettings};
use cl_media::cli::{encoders, ffmpeg, run};
use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// Encoders that passed a one-frame test encode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct EncoderCaps {
    pub working: Vec<String>,
}

fn is_hw(name: &str) -> bool {
    name.ends_with("_vaapi") || name.ends_with("_nvenc") || name.ends_with("_qsv")
}

fn hw_input_args(name: &str) -> Vec<String> {
    if name.ends_with("_vaapi") { vec!["-vaapi_device".into(), VAAPI_DEVICE.into()] } else { Vec::new() }
}

fn hw_filter(name: &str) -> Option<&'static str> {
    name.ends_with("_vaapi").then_some("format=nv12,hwupload")
}

fn test_encode(name: &str) -> bool {
    let mut c = ffmpeg();
    c.args(hw_input_args(name));
    c.args(["-f", "lavfi", "-i", "color=black:s=320x240:d=0.1:r=10", "-frames:v", "2"]);
    if let Some(f) = hw_filter(name) {
        c.args(["-vf", f]);
    }
    c.args(["-c:v", name, "-f", "null", "-"]);
    run(c).is_ok()
}

/// Probes candidate encoders once per process (cached).
pub fn probe() -> &'static EncoderCaps {
    static CAPS: OnceLock<EncoderCaps> = OnceLock::new();
    CAPS.get_or_init(|| {
        let compiled = encoders();
        let candidates = [
            "h264_vaapi",
            "hevc_vaapi",
            "av1_vaapi",
            "h264_nvenc",
            "hevc_nvenc",
            "av1_nvenc",
            "libx264",
            "libx265",
            "libsvtav1",
            "libaom-av1",
            "prores_ks",
            "libvpx-vp9",
            "aac",
            "libmp3lame",
            "flac",
            "pcm_s16le",
            "libopus",
        ];
        let working = candidates
            .iter()
            .filter(|n| compiled.iter().any(|c| c == *n))
            .filter(|n| {
                if is_hw(n)
                    || n.contains("264")
                    || n.contains("265")
                    || n.contains("av1")
                    || n.contains("vp9")
                    || n.contains("prores")
                {
                    test_encode(n)
                } else {
                    true
                }
            })
            .map(|n| (*n).to_owned())
            .collect();
        EncoderCaps { working }
    })
}

/// Picks the encoder for a codec (hardware first when allowed).
pub fn choose(codec: VideoCodec, hw: bool, caps: &EncoderCaps) -> Option<String> {
    let order: &[&str] = match codec {
        VideoCodec::H264 => &["h264_nvenc", "h264_vaapi", "libx264"],
        VideoCodec::Hevc => &["hevc_nvenc", "hevc_vaapi", "libx265"],
        VideoCodec::Av1 => &["av1_nvenc", "av1_vaapi", "libsvtav1", "libaom-av1"],
        VideoCodec::Prores => &["prores_ks"],
        VideoCodec::Vp9 => &["libvpx-vp9"],
    };
    order.iter().filter(|n| hw || !is_hw(n)).find(|n| caps.working.iter().any(|w| w == *n)).map(|n| (*n).to_owned())
}

/// Encoder arguments placed before the input (`-vaapi_device`).
pub fn pre_input_args(encoder: &str) -> Vec<String> {
    hw_input_args(encoder)
}

/// Video encoding arguments (after inputs).
pub fn video_args(encoder: &str, v: &VideoSettings, kbps: u32) -> Vec<String> {
    let mut a: Vec<String> = Vec::new();
    if let Some(f) = hw_filter(encoder) {
        a.extend(["-vf".into(), f.into()]);
    }
    a.extend(["-c:v".into(), encoder.into()]);
    let k = format!("{kbps}k");
    let (cbr, vbr_max) = match v.bitrate {
        Bitrate::Custom { mode: RateMode::Cbr, .. } => (true, kbps),
        _ => (false, kbps * 3 / 2),
    };
    match encoder {
        "libx264" | "libx265" => {
            a.extend(["-preset".into(), "medium".into()]);
            if encoder == "libx264" {
                a.extend(["-tune".into(), "film".into()]);
            }
            a.extend([
                "-b:v".into(),
                k.clone(),
                "-maxrate".into(),
                format!("{vbr_max}k"),
                "-bufsize".into(),
                format!("{}k", kbps * 2),
            ]);
            if cbr && encoder == "libx264" {
                a.extend(["-minrate".into(), k, "-x264-params".into(), "nal-hrd=cbr".into()]);
            }
            a.extend(["-pix_fmt".into(), "yuv420p".into()]);
            if encoder == "libx265" {
                a.extend(["-tag:v".into(), "hvc1".into()]);
            }
        }
        "libsvtav1" => a.extend(["-preset".into(), "8".into(), "-b:v".into(), k, "-pix_fmt".into(), "yuv420p".into()]),
        "libaom-av1" => a.extend(["-cpu-used".into(), "6".into(), "-row-mt".into(), "1".into(), "-b:v".into(), k]),
        "prores_ks" => a.extend(["-profile:v".into(), "3".into(), "-pix_fmt".into(), "yuv422p10le".into()]),
        "libvpx-vp9" => a.extend([
            "-b:v".into(),
            k,
            "-row-mt".into(),
            "1".into(),
            "-deadline".into(),
            "good".into(),
            "-cpu-used".into(),
            "4".into(),
        ]),
        n if n.ends_with("_nvenc") => {
            a.extend([
                "-preset".into(),
                "p5".into(),
                "-rc".into(),
                if cbr { "cbr".into() } else { "vbr".into() },
                "-b:v".into(),
                k,
                "-maxrate".into(),
                format!("{vbr_max}k"),
            ]);
            a.extend(["-pix_fmt".into(), "yuv420p".into()]);
            if n.starts_with("hevc") {
                a.extend(["-tag:v".into(), "hvc1".into()]);
            }
        }
        n if n.ends_with("_vaapi") => a.extend([
            "-rc_mode".into(),
            if cbr { "CBR".into() } else { "VBR".into() },
            "-b:v".into(),
            k,
            "-maxrate".into(),
            format!("{vbr_max}k"),
        ]),
        _ => a.extend(["-b:v".into(), k]),
    }
    a.extend([
        "-color_primaries".into(),
        "bt709".into(),
        "-color_trc".into(),
        "bt709".into(),
        "-colorspace".into(),
        "bt709".into(),
    ]);
    if v.container != Container::Webm {
        a.extend(["-movflags".into(), "+faststart".into()]);
    }
    a
}

/// Audio encoding arguments.
pub fn audio_args(f: AudioFormat, kbps: u32, rate: u32) -> Vec<String> {
    let mut a: Vec<String> = match f {
        AudioFormat::Aac => vec!["-c:a".into(), "aac".into(), "-b:a".into(), format!("{kbps}k")],
        AudioFormat::Mp3 => vec!["-c:a".into(), "libmp3lame".into(), "-b:a".into(), format!("{kbps}k")],
        AudioFormat::Wav => vec!["-c:a".into(), "pcm_s16le".into()],
        AudioFormat::Flac => vec!["-c:a".into(), "flac".into()],
        AudioFormat::Opus => vec!["-c:a".into(), "libopus".into(), "-b:a".into(), format!("{kbps}k")],
    };
    a.extend(["-ar".into(), rate.to_string()]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn chooses_fallbacks() {
        let caps = EncoderCaps { working: vec!["libx264".into(), "h264_nvenc".into()] };
        assert_eq!(choose(VideoCodec::H264, true, &caps).as_deref(), Some("h264_nvenc"));
        assert_eq!(choose(VideoCodec::H264, false, &caps).as_deref(), Some("libx264"));
        assert_eq!(choose(VideoCodec::Hevc, true, &caps), None);
    }
}
