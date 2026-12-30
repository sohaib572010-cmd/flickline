//! Encoder capability probing and argument construction (§14).

use crate::settings::{
    AudioFormat, AudioSettings, Bitrate, Container, EncodeSpeed, RateMode, VideoCodec, VideoSettings,
};
use cl_media::cli::{encoders, ffmpeg, run};
use serde::{Deserialize, Serialize};
use std::fmt::Write as _;
use std::path::Path;
use std::sync::OnceLock;

const VAAPI_DEVICE: &str = "/dev/dri/renderD128";

/// Encoders that passed a test encode.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EncoderCaps {
    pub working: Vec<String>,
}

impl EncoderCaps {
    pub fn has(&self, name: &str) -> bool {
        self.working.iter().any(|w| w == name)
    }
}

/// Encoders per codec in the order they are tried.
fn order(codec: VideoCodec) -> &'static [&'static str] {
    match codec {
        VideoCodec::H264 => &["h264_nvenc", "h264_qsv", "h264_amf", "h264_vaapi", "h264_mf", "libx264", "libopenh264"],
        VideoCodec::Hevc => &["hevc_nvenc", "hevc_qsv", "hevc_amf", "hevc_vaapi", "hevc_mf", "libx265"],
        VideoCodec::Av1 => &["av1_nvenc", "av1_qsv", "av1_amf", "av1_vaapi", "libsvtav1", "libaom-av1"],
        VideoCodec::Prores => &["prores_ks"],
        VideoCodec::Vp9 => &["libvpx-vp9"],
    }
}

/// Encoders that need no test: they run on any computer.
const PLAIN: [&str; 9] =
    ["aac", "libmp3lame", "flac", "pcm_s16le", "pcm_s24le", "libopus", "gif", "libwebp_anim", "apng"];

pub fn is_hw(name: &str) -> bool {
    ["_vaapi", "_nvenc", "_qsv", "_amf", "_mf"].iter().any(|s| name.ends_with(s))
}

/// Encoder arguments placed before the input (`-vaapi_device`).
pub fn pre_input_args(name: &str) -> Vec<String> {
    if name.ends_with("_vaapi") { vec!["-vaapi_device".into(), VAAPI_DEVICE.into()] } else { Vec::new() }
}

/// The pixel format an encoder gets, and the upload to the device if it needs one.
fn pixels(name: &str, v: &VideoSettings) -> (&'static str, bool) {
    let deep = v.ten_bit;
    match name {
        "prores_ks" if v.alpha => ("yuva444p10le", false),
        "prores_ks" => ("yuv422p10le", false),
        "libvpx-vp9" if v.alpha => ("yuva420p", false),
        n if n.ends_with("_vaapi") => (if deep { "p010le" } else { "nv12" }, true),
        n if is_hw(n) && deep => ("p010le", false),
        n if n.ends_with("_nvenc") => ("yuv420p", false),
        n if is_hw(n) => ("nv12", false),
        _ if deep => ("yuv420p10le", false),
        _ => ("yuv420p", false),
    }
}

fn test_encode(name: &str) -> bool {
    let mut c = ffmpeg();
    c.args(pre_input_args(name));
    c.args(["-f", "lavfi", "-i", "color=black:s=320x240:d=0.2:r=10", "-frames:v", "2"]);
    c.args(["-vf", if name.ends_with("_vaapi") { "format=nv12,hwupload" } else { "format=yuv420p" }]);
    if name == "prores_ks" {
        c.args(["-pix_fmt", "yuv422p10le"]);
    }
    c.args(["-c:v", name, "-f", "null", "-"]);
    run(c).is_ok()
}

/// Probes candidate encoders once per process (cached).
pub fn probe() -> &'static EncoderCaps {
    static CAPS: OnceLock<EncoderCaps> = OnceLock::new();
    CAPS.get_or_init(|| {
        let compiled = encoders();
        let here = |n: &&str| compiled.iter().any(|c| c == *n);
        let mut working: Vec<String> = PLAIN.iter().filter(|n| here(n)).map(|n| (*n).to_owned()).collect();
        let test: Vec<&str> =
            crate::compat::CODECS.into_iter().flat_map(|c| order(c).iter().copied()).filter(|n| here(n)).collect();
        // A few at a time: some drivers take a second to say no.
        for some in test.chunks(4) {
            std::thread::scope(|s| {
                let jobs: Vec<_> =
                    some.iter().map(|n| s.spawn(move || test_encode(n).then(|| (*n).to_owned()))).collect();
                working.extend(jobs.into_iter().filter_map(|j| j.join().ok().flatten()));
            });
        }
        EncoderCaps { working }
    })
}

/// The working encoders of a codec, hardware first.
pub fn working(codec: VideoCodec, caps: &EncoderCaps) -> Vec<String> {
    order(codec).iter().filter(|n| caps.has(n)).map(|n| (*n).to_owned()).collect()
}

/// Picks the encoder for a codec (hardware first when allowed).
pub fn choose(v: &VideoSettings, hw: bool, caps: &EncoderCaps) -> Option<String> {
    let all = working(v.codec, caps);
    if let Some(e) = &v.encoder
        && all.contains(e)
    {
        return Some(e.clone());
    }
    let soft = |n: &&String| !is_hw(n);
    let fit = |n: &&String| !(v.ten_bit && n.as_str() == "libopenh264");
    let first = if hw { all.iter().find(fit) } else { None };
    first.or_else(|| all.iter().find(soft)).or_else(|| all.first()).cloned()
}

/// The software encoder used when `failed` does not work after all.
pub fn fallback(codec: VideoCodec, failed: &str, caps: &EncoderCaps) -> Option<String> {
    is_hw(failed).then(|| working(codec, caps).into_iter().find(|n| !is_hw(n))).flatten()
}

/// Whether a target size is met with two passes.
pub fn two_pass(name: &str) -> bool {
    matches!(name, "libx264" | "libx265" | "libvpx-vp9")
}

fn pick(speed: EncodeSpeed, fast: &str, balanced: &str, best: &str) -> String {
    match speed {
        EncodeSpeed::Fast => fast,
        EncodeSpeed::Balanced => balanced,
        EncodeSpeed::Best => best,
    }
    .to_owned()
}

/// A pass of a two-pass encode: its number and the file for the statistics.
pub type Pass<'a> = Option<(u8, &'a Path)>;

/// Video encoding arguments (after inputs). `deep`: the input is RGB with 16
/// bits, so ffmpeg does the BT.709 conversion. `shape`: filter that brings
/// the picture to the output size.
pub fn video_args(
    encoder: &str,
    v: &VideoSettings,
    kbps: u32,
    deep: bool,
    shape: Option<&str>,
    pass: Pass<'_>,
) -> Vec<String> {
    let (pix, upload) = pixels(encoder, v);
    let mut a: Vec<String> = Vec::new();
    let mut add = |xs: &[&str]| a.extend(xs.iter().map(|x| (*x).to_owned()));

    let mut filters: Vec<String> = shape.map(str::to_owned).into_iter().collect();
    if deep {
        filters.push("scale=out_color_matrix=bt709:out_range=tv:flags=accurate_rnd+full_chroma_int".into());
    }
    if deep || upload || !filters.is_empty() {
        filters.push(format!("format={pix}"));
    }
    if upload {
        filters.push("hwupload".into());
    }
    // The encoders take the colour tags from the frames; raw video has none.
    filters.push("setparams=range=tv:color_primaries=bt709:color_trc=bt709:colorspace=bt709".into());
    add(&["-vf", &filters.join(",")]);
    add(&["-c:v", encoder]);
    if !upload {
        add(&["-pix_fmt", pix]);
    }

    let k = format!("{kbps}k");
    let cbr = matches!(v.bitrate, Bitrate::Custom { mode: RateMode::Cbr, .. });
    let exact = matches!(v.bitrate, Bitrate::TargetSize { .. });
    let max = format!("{}k", if cbr { kbps } else { kbps * 3 / 2 });
    let buf = format!("{}k", kbps * 2);
    let crf = match v.bitrate {
        Bitrate::Quality { crf } => Some(crf.min(51)),
        _ => None,
    };
    let q = crf.map_or_default(|c| c.to_string());
    // AV1 and VP9 count to 63.
    let q63 = crf.map_or_default(|c| (c * 63 / 51).to_string());
    let speed = v.speed;
    match encoder {
        "libx264" | "libx265" => {
            let slow = if encoder == "libx264" { "slow" } else { "medium" };
            let mid = if encoder == "libx264" { "medium" } else { "fast" };
            add(&["-preset", &pick(speed, "veryfast", mid, slow)]);
            if crf.is_some() {
                add(&["-crf", &q]);
            } else {
                add(&["-b:v", &k, "-maxrate", &max, "-bufsize", &buf]);
            }
            if cbr && encoder == "libx264" {
                add(&["-minrate", &k, "-x264-params", "nal-hrd=cbr"]);
            }
            if encoder == "libx265" {
                let mut p = String::from("log-level=error");
                if let Some((n, stats)) = pass {
                    let _ = write!(p, ":pass={n}:stats={}", x265_path(stats));
                }
                add(&["-tag:v", "hvc1", "-x265-params", &p]);
            }
        }
        "libopenh264" => add(&["-b:v", &k, "-maxrate", &max]),
        "libsvtav1" => {
            add(&["-preset", &pick(speed, "10", "8", "5")]);
            if crf.is_some() { add(&["-crf", &q63]) } else { add(&["-b:v", &k]) }
        }
        "libaom-av1" => {
            add(&["-cpu-used", &pick(speed, "8", "6", "4"), "-row-mt", "1"]);
            if crf.is_some() { add(&["-crf", &q63, "-b:v", "0"]) } else { add(&["-b:v", &k]) }
        }
        "prores_ks" => {
            add(&["-profile:v", if v.alpha { "4444" } else { "hq" }, "-vendor", "apl0"]);
            if v.alpha {
                add(&["-alpha_bits", "16"]);
            }
        }
        "libvpx-vp9" => {
            add(&["-row-mt", "1", "-deadline", "good", "-cpu-used", &pick(speed, "6", "4", "2")]);
            if crf.is_some() {
                add(&["-crf", &q63, "-b:v", "0"]);
            } else {
                add(&["-b:v", &k]);
            }
            if v.alpha {
                add(&["-auto-alt-ref", "0"]);
            } else if v.ten_bit {
                add(&["-profile:v", "2"]);
            }
        }
        n if n.ends_with("_nvenc") => {
            add(&["-preset", &pick(speed, "p2", "p5", "p7")]);
            if crf.is_some() {
                add(&["-rc", "vbr", "-cq", &q, "-b:v", "0"]);
            } else {
                add(&["-rc", if cbr { "cbr" } else { "vbr" }, "-b:v", &k, "-maxrate", &max]);
                if exact {
                    add(&["-multipass", "fullres"]);
                }
            }
        }
        n if n.ends_with("_qsv") => {
            add(&["-preset", &pick(speed, "veryfast", "medium", "veryslow")]);
            if crf.is_some() { add(&["-global_quality", &q]) } else { add(&["-b:v", &k, "-maxrate", &max]) }
        }
        n if n.ends_with("_amf") => {
            add(&["-usage", "transcoding", "-quality", &pick(speed, "speed", "balanced", "quality")]);
            if crf.is_some() {
                add(&["-rc", "cqp", "-qp_i", &q, "-qp_p", &q]);
            } else {
                add(&["-rc", if cbr { "cbr" } else { "vbr_peak" }, "-b:v", &k, "-maxrate", &max]);
            }
        }
        n if n.ends_with("_mf") => {
            add(&["-hw_encoding", "1"]);
            if let Some(c) = crf {
                add(&["-rate_control", "quality", "-quality", &(100 - c * 100 / 51).to_string()]);
            } else {
                add(&["-rate_control", if cbr { "cbr" } else { "u_vbr" }, "-b:v", &k]);
            }
        }
        n if n.ends_with("_vaapi") => {
            if crf.is_some() {
                add(&["-rc_mode", "CQP", "-qp", &q]);
            } else {
                add(&["-rc_mode", if cbr { "CBR" } else { "VBR" }, "-b:v", &k, "-maxrate", &max]);
            }
        }
        _ => add(&["-b:v", &k]),
    }
    if encoder.starts_with("hevc_") {
        add(&["-tag:v", "hvc1"]);
    }
    if v.ten_bit && encoder.starts_with("hevc_") && !encoder.ends_with("_mf") {
        add(&["-profile:v", "main10"]);
    }
    if let (Some((n, stats)), false) = (pass, encoder == "libx265") {
        add(&["-pass", &n.to_string(), "-passlogfile", &stats.display().to_string()]);
    }
    if let Some(s) = v.key_secs.filter(|s| *s > 0.0)
        && v.codec != VideoCodec::Prores
    {
        let g = (f64::from(s) * v.fps.as_f64()).round().max(1.0) as u32;
        add(&["-g", &g.to_string()]);
    }
    add(&["-color_range", "tv", "-color_primaries", "bt709", "-color_trc", "bt709", "-colorspace", "bt709"]);
    a
}

/// x265 splits its parameters at colons, as in `C:\\stats`.
fn x265_path(p: &Path) -> String {
    p.display().to_string().replace('\\', "/").replace(':', "\\:")
}

/// Muxer arguments.
pub fn container_args(c: Container) -> Vec<String> {
    match c {
        Container::Mp4 | Container::Mov => vec!["-movflags".into(), "+faststart".into()],
        Container::Webm | Container::Mkv => Vec::new(),
    }
}

pub fn audio_encoder(f: AudioFormat) -> &'static str {
    match f {
        AudioFormat::Aac => "aac",
        AudioFormat::Mp3 => "libmp3lame",
        AudioFormat::Wav => "pcm_s16le",
        AudioFormat::Wav24 => "pcm_s24le",
        AudioFormat::Flac => "flac",
        AudioFormat::Opus => "libopus",
    }
}

/// Audio encoding arguments.
pub fn audio_args(s: &AudioSettings) -> Vec<String> {
    let mut a: Vec<String> = vec!["-c:a".into(), audio_encoder(s.format).into()];
    if matches!(s.format, AudioFormat::Aac | AudioFormat::Mp3 | AudioFormat::Opus) {
        a.extend(["-b:a".into(), format!("{}k", s.bitrate_kbps.clamp(32, 512))]);
    }
    // Opus always runs at 48 kHz, MP3 at most.
    let rate = match s.format {
        AudioFormat::Opus => 48_000,
        AudioFormat::Mp3 => s.sample_rate.clamp(32_000, 48_000),
        _ => s.sample_rate.clamp(8_000, 192_000),
    };
    a.extend(["-ar".into(), rate.to_string(), "-ac".into(), if s.mono { "1" } else { "2" }.into()]);
    a
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::settings::ExportSettings;

    fn caps(names: &[&str]) -> EncoderCaps {
        EncoderCaps { working: names.iter().map(|n| (*n).to_owned()).collect() }
    }
    fn video(preset: &str) -> VideoSettings {
        ExportSettings::preset(preset).and_then(|s| s.video).unwrap()
    }
    fn args(enc: &str, v: &VideoSettings) -> String {
        video_args(enc, v, 8000, v.ten_bit || v.alpha, None, None).join(" ")
    }

    #[test]
    fn chooses_fallbacks() {
        let c = caps(&["libx264", "h264_nvenc"]);
        let mut v = video("1080p-h264");
        assert_eq!(choose(&v, true, &c).as_deref(), Some("h264_nvenc"));
        assert_eq!(choose(&v, false, &c).as_deref(), Some("libx264"));
        assert_eq!(choose(&video("1080p-hevc"), true, &c), None);
        v.encoder = Some("libx264".into());
        assert_eq!(choose(&v, true, &c).as_deref(), Some("libx264"));
        assert_eq!(fallback(VideoCodec::H264, "h264_nvenc", &c).as_deref(), Some("libx264"));
        assert_eq!(fallback(VideoCodec::H264, "libx264", &c), None);
        // Only hardware there: used even when software was wanted.
        assert_eq!(choose(&video("1080p-h264"), false, &caps(&["h264_mf"])).as_deref(), Some("h264_mf"));
    }

    #[test]
    fn hardware_arguments() {
        let v = video("1080p-h264");
        assert!(args("h264_qsv", &v).contains("-pix_fmt nv12 -preset medium -b:v 8000k"));
        assert!(args("h264_amf", &v).contains("-usage transcoding -quality balanced -rc vbr_peak -b:v 8000k"));
        assert!(args("h264_mf", &v).contains("-hw_encoding 1 -rate_control u_vbr -b:v 8000k"));
        assert!(args("h264_vaapi", &v).contains("-vf format=nv12,hwupload"));
        let mut v = video("1080p-hevc");
        v.ten_bit = true;
        v.bitrate = Bitrate::Quality { crf: 20 };
        assert!(args("hevc_nvenc", &v).contains("-pix_fmt p010le"));
        assert!(args("hevc_nvenc", &v).contains("-rc vbr -cq 20 -b:v 0"));
        assert!(args("hevc_vaapi", &v).contains("format=p010le,hwupload"));
        assert!(args("hevc_qsv", &v).contains("-global_quality 20"));
        assert!(args("hevc_amf", &v).contains("-rc cqp -qp_i 20 -qp_p 20"));
    }

    #[test]
    fn keyframes_and_passes() {
        let mut v = video("1080p-h264");
        v.key_secs = Some(2.0);
        assert!(args("libx264", &v).contains("-g 60"));
        let a = video_args("libx265", &v, 100, false, None, Some((1, Path::new("C:\\t\\s")))).join(" ");
        assert!(a.contains("pass=1:stats=C\\:/t/s"), "{a}");
    }
}
