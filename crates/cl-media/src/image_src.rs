//! Still and animated images decoded with the `image` crate.

use crate::{MediaError, Result};
use cl_core::Time;
use image::AnimationDecoder;
use std::io::BufReader;
use std::path::Path;

/// Decoded image frames (straight RGBA8) with display durations.
#[derive(Debug, Clone)]
pub struct ImageFrames {
    pub width: u32,
    pub height: u32,
    pub frames: Vec<(Vec<u8>, Time)>,
}

impl ImageFrames {
    pub fn total(&self) -> Time {
        self.frames.iter().fold(Time::ZERO, |a, (_, d)| a + *d)
    }

    /// Frame index for time `t` (looping).
    pub fn index_at(&self, t: Time) -> usize {
        let total = self.total();
        if self.frames.len() <= 1 || total <= Time::ZERO {
            return 0;
        }
        let mut local = Time(t.0.rem_euclid(total.0));
        for (i, (_, d)) in self.frames.iter().enumerate() {
            if local < *d {
                return i;
            }
            local -= *d;
        }
        self.frames.len() - 1
    }
}

fn img_err(e: impl std::fmt::Display) -> MediaError {
    MediaError::Image(e.to_string())
}

/// Decodes an image; animated GIF/APNG/WebP yield multiple frames.
/// Images larger than `max_dim` are downscaled.
pub fn decode(path: &Path, max_dim: u32) -> Result<ImageFrames> {
    let ext = path.extension().map_or_default(|e| e.to_string_lossy().to_lowercase());
    let open = || std::fs::File::open(path).map(BufReader::new);
    let anim: Option<Vec<image::Frame>> = match ext.as_str() {
        "gif" => image::codecs::gif::GifDecoder::new(open()?).ok().and_then(|d| d.into_frames().collect_frames().ok()),
        "png" | "apng" => image::codecs::png::PngDecoder::new(open()?)
            .ok()
            .filter(|d| d.is_apng().unwrap_or(false))
            .and_then(|d| d.apng().ok())
            .and_then(|a| a.into_frames().collect_frames().ok()),
        "webp" => image::codecs::webp::WebPDecoder::new(open()?)
            .ok()
            .filter(image::codecs::webp::WebPDecoder::has_animation)
            .and_then(|d| d.into_frames().collect_frames().ok()),
        _ => None,
    };
    if let Some(frames) = anim.filter(|f| f.len() > 1) {
        let (w, h) = frames.first().map_or((0, 0), |f| f.buffer().dimensions());
        let out = frames
            .into_iter()
            .map(|f| {
                let (n, d) = f.delay().numer_denom_ms();
                let ms = n.checked_div(d).map_or(100, |v| v.max(20));
                (f.into_buffer().into_raw(), Time::from_millis(i64::from(ms)))
            })
            .collect();
        return Ok(ImageFrames { width: w, height: h, frames: out });
    }
    let mut img = image::ImageReader::open(path)
        .map_err(img_err)?
        .with_guessed_format()
        .map_err(img_err)?
        .decode()
        .map_err(img_err)?;
    if img.width() > max_dim || img.height() > max_dim {
        img = img.resize(max_dim, max_dim, image::imageops::FilterType::Triangle);
    }
    let rgba = img.to_rgba8();
    let (w, h) = rgba.dimensions();
    Ok(ImageFrames { width: w, height: h, frames: vec![(rgba.into_raw(), Time::ZERO)] })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn png_and_index() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("a.png");
        image::RgbaImage::from_pixel(8, 4, image::Rgba([1, 2, 3, 255])).save(&p).unwrap();
        let f = decode(&p, 4096).unwrap();
        assert_eq!((f.width, f.height, f.frames.len()), (8, 4, 1));
        let anim = ImageFrames {
            width: 1,
            height: 1,
            frames: vec![(vec![], Time::from_millis(100)), (vec![], Time::from_millis(100))],
        };
        assert_eq!(anim.index_at(Time::from_millis(150)), 1);
        assert_eq!(anim.index_at(Time::from_millis(250)), 0);
    }
}
