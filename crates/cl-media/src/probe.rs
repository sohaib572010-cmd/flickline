//! Media probing via `ffprobe -of json` (images via the `image` crate).

use crate::cli::{ffprobe, run};
use crate::{MediaError, Result};
use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{Rational, Time};
use cl_model::{AudioStream, MediaKind, ProbeInfo, VideoColor};
use serde_json::Value;
use std::path::Path;

const IMAGE_EXT: [&str; 21] = [
    "png", "jpg", "jpeg", "jfif", "webp", "bmp", "tif", "tiff", "gif", "apng", "avif", "heic", "heif", "ico", "svg",
    "qoi", "tga", "pnm", "ppm", "pgm", "pbm",
];
const STILL_FAST_EXT: [&str; 12] =
    ["png", "jpg", "jpeg", "jfif", "bmp", "tif", "tiff", "ico", "qoi", "tga", "ppm", "pgm"];

const AV_EXT: [&str; 44] = [
    "mp4", "m4v", "mov", "mkv", "webm", "avi", "mpg", "mpeg", "m2v", "mts", "m2ts", "ts", "mxf", "wmv", "asf", "flv",
    "f4v", "3gp", "3g2", "ogv", "vob", "dv", "y4m", "mjpeg", "mjpg", "rm", "rmvb", "divx", "mp3", "wav", "flac", "aac",
    "m4a", "ogg", "oga", "opus", "wma", "aif", "aiff", "ac3", "amr", "caf", "mka", "weba",
];

/// Whether the file's name says it is a picture, a sound or a video. Used
/// when a whole folder is imported.
pub fn looks_like_media(path: &Path) -> bool {
    let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_ascii_lowercase());
    IMAGE_EXT.contains(&ext.as_str()) || AV_EXT.contains(&ext.as_str())
}

fn probe_image_fast(path: &Path, ext: &str, file_size: u64) -> Option<(MediaKind, ProbeInfo)> {
    let reader = image::ImageReader::open(path).ok()?.with_guessed_format().ok()?;
    let (w, h) = reader.into_dimensions().ok()?;
    if w == 0 || h == 0 {
        return None;
    }
    let info = ProbeInfo {
        file_size,
        container: ext.to_owned(),
        has_video: true,
        width: w,
        height: h,
        video_codec: Some(ext.to_owned()),
        color: VideoColor { matrix: YuvMatrix::Bt709, range: ColorRange::Full, transfer: Transfer::Srgb },
        frames: Some(1),
        ..Default::default()
    };
    Some((MediaKind::Image, info))
}

fn parse_rate(s: &str) -> Option<Rational> {
    let (n, d) = s.split_once('/')?;
    let (n, d): (i64, i64) = (n.parse().ok()?, d.parse().ok()?);
    if n <= 0 || d <= 0 {
        return None;
    }
    let r = Rational::new(n, d).ok()?;
    Some(Rational::approximate(r.as_f64(), 1001))
}

fn matrix(s: Option<&str>, height: u32) -> YuvMatrix {
    match s {
        Some(m) if m.contains("2020") => YuvMatrix::Bt2020,
        Some("bt470bg" | "smpte170m" | "bt601") => YuvMatrix::Bt601,
        Some("bt709") => YuvMatrix::Bt709,
        _ if height > 0 && height < 720 => YuvMatrix::Bt601,
        _ => YuvMatrix::Bt709,
    }
}

fn transfer(s: Option<&str>) -> Transfer {
    match s {
        Some("smpte2084") => Transfer::Pq,
        Some("arib-std-b67") => Transfer::Hlg,
        Some("iec61966-2-1") => Transfer::Srgb,
        Some("linear") => Transfer::Linear,
        _ => Transfer::Bt709,
    }
}

/// Probes a file into a media kind and info.
pub fn probe(path: &Path) -> Result<(MediaKind, ProbeInfo)> {
    let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_lowercase());
    let file_size = std::fs::metadata(path)?.len();
    // Fast path for still images (avoids spawning ffprobe and supports formats
    // like ico/qoi/tga/jfif that ffprobe may misclassify). For PNG, check APNG first.
    if STILL_FAST_EXT.contains(&ext.as_str()) {
        let is_apng = ext == "png"
            && std::fs::File::open(path)
                .ok()
                .and_then(|f| image::codecs::png::PngDecoder::new(std::io::BufReader::new(f)).ok())
                .is_some_and(|d| d.is_apng().unwrap_or(false));
        if !is_apng && let Some(hit) = probe_image_fast(path, &ext, file_size) {
            return Ok(hit);
        }
    }
    let mut c = ffprobe();
    c.args(["-of", "json", "-show_format", "-show_streams"]).arg(path);
    let out = match run(c) {
        Ok(o) => o,
        Err(e) => {
            if let Some(hit) = probe_image_fast(path, &ext, file_size) {
                return Ok(hit);
            }
            return Err(MediaError::Probe { path: path.display().to_string(), msg: e.to_string() });
        }
    };
    let v: Value = serde_json::from_slice(&out)
        .map_err(|e| MediaError::Probe { path: path.display().to_string(), msg: e.to_string() })?;
    let streams = v["streams"].as_array().cloned().unwrap_or_default();
    let format = &v["format"];
    let mut info = ProbeInfo {
        file_size,
        container: format["format_name"].as_str().unwrap_or_default().to_owned(),
        ..Default::default()
    };
    let duration = format["duration"].as_str().and_then(|d| d.parse::<f64>().ok()).unwrap_or(0.0);
    info.duration = Time::from_secs_f64(duration);
    let video =
        streams.iter().find(|s| s["codec_type"] == "video" && s["disposition"]["attached_pic"].as_i64() != Some(1));
    let audio = streams.iter().find(|s| s["codec_type"] == "audio");
    if let Some(s) = video {
        info.has_video = true;
        info.width = s["width"].as_u64().unwrap_or(0) as u32;
        info.height = s["height"].as_u64().unwrap_or(0) as u32;
        info.video_codec = s["codec_name"].as_str().map(str::to_owned);
        info.pix_fmt = s["pix_fmt"].as_str().map(str::to_owned);
        info.bit_depth =
            if info.pix_fmt.as_deref().is_some_and(|p| p.contains("10") || p.contains("12")) { 10 } else { 8 };
        let avg = s["avg_frame_rate"].as_str().and_then(parse_rate);
        let r = s["r_frame_rate"].as_str().and_then(parse_rate);
        info.fps = avg.or(r);
        info.vfr = matches!((avg, r), (Some(a), Some(b)) if (a.as_f64() - b.as_f64()).abs() > 0.01);
        // Display-matrix rotation.
        let mut rot = s["tags"]["rotate"].as_str().and_then(|r| r.parse::<i32>().ok()).unwrap_or(0);
        if let Some(sd) = s["side_data_list"].as_array() {
            for d in sd {
                if let Some(r) = d["rotation"].as_i64() {
                    rot = -(r as i32);
                }
            }
        }
        info.rotation = rot.rem_euclid(360);
        info.color = VideoColor {
            matrix: matrix(s["color_space"].as_str(), info.height),
            range: if s["color_range"] == "pc" { ColorRange::Full } else { ColorRange::Limited },
            transfer: transfer(s["color_transfer"].as_str()),
        };
        if let Some(n) = s["nb_frames"].as_str().and_then(|n| n.parse::<u32>().ok()) {
            info.frames = Some(n);
        }
        if duration <= 0.0
            && let Some(d) = s["duration"].as_str().and_then(|d| d.parse::<f64>().ok())
        {
            info.duration = Time::from_secs_f64(d);
        }
    }
    if let Some(s) = audio {
        info.has_audio = true;
        info.audio_streams = streams
            .iter()
            .filter(|s| s["codec_type"] == "audio")
            .map(|s| AudioStream {
                codec: s["codec_name"].as_str().unwrap_or_default().to_owned(),
                channels: s["channels"].as_u64().unwrap_or(2) as u16,
                language: s["tags"]["language"].as_str().map(str::to_owned),
                title: s["tags"]["title"].as_str().map(str::to_owned),
            })
            .collect();
        info.audio_codec = s["codec_name"].as_str().map(str::to_owned);
        info.sample_rate = s["sample_rate"].as_str().and_then(|r| r.parse().ok()).unwrap_or(48_000);
        info.channels = s["channels"].as_u64().unwrap_or(2) as u16;
    }
    let is_image_ext = IMAGE_EXT.contains(&ext.as_str());
    let kind = if info.has_video {
        let single_frame =
            info.frames.is_some_and(|n| n <= 1) || (is_image_ext && info.duration <= Time::from_millis(50));
        if ext == "gif" || ext == "apng" || (ext == "webp" && info.frames.is_some_and(|n| n > 1)) {
            if info.frames.is_some_and(|n| n > 1) || info.duration > Time::from_millis(100) {
                MediaKind::AnimatedImage
            } else {
                MediaKind::Image
            }
        } else if is_image_ext
            || single_frame
            || info.video_codec.as_deref().is_some_and(|c| ["png", "mjpeg", "webp", "bmp", "tiff"].contains(&c))
                && !info.has_audio
                && info.duration <= Time::from_millis(50)
        {
            MediaKind::Image
        } else {
            MediaKind::Video
        }
    } else if info.has_audio {
        MediaKind::Audio
    } else {
        return Err(MediaError::Unsupported(path.display().to_string()));
    };
    if kind == MediaKind::Image {
        info.duration = Time::ZERO;
        info.has_audio = false;
    }
    Ok((kind, info))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rates() {
        assert_eq!(parse_rate("30000/1001"), Some(cl_core::FrameRate::FPS_29_97));
        assert_eq!(parse_rate("25/1"), Some(cl_core::FrameRate::FPS_25));
        assert_eq!(parse_rate("0/0"), None);
    }
}
