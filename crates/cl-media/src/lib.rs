//! Media pipeline (§10).
//!
//! The engine talks to [`MediaPool`], which implements
//! [`cl_render::FrameProvider`]. Decoding goes through the FFmpeg CLI backend
//! (ADR-0004) until in-process `ffmpeg-next` is available (`native` feature).

pub mod analysis;
pub mod audio;
pub mod cache;
pub mod cli;
pub mod image_src;
pub mod pcm;
pub mod pool;
pub mod probe;
pub mod proxy;
pub mod sequence;
pub mod stab;
pub mod thumbs;
pub mod trim;
pub mod waveform;

pub use pcm::PcmPool;
pub use pool::MediaPool;
pub use probe::{looks_like_media, probe};

#[derive(Debug, thiserror::Error)]
pub enum MediaError {
    #[error("ffmpeg/ffprobe not available: {0}")]
    Tool(String),
    #[error("failed to probe {path}: {msg}")]
    Probe { path: String, msg: String },
    #[error("decode error: {0}")]
    Decode(String),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
    #[error("image error: {0}")]
    Image(String),
    #[error("unsupported media: {0}")]
    Unsupported(String),
    #[error("cancelled")]
    Cancelled,
}

pub type Result<T> = std::result::Result<T, MediaError>;

/// A picture file, decoded and no larger than `max` pixels on a side.
pub fn still(path: &std::path::Path, max: u32) -> Result<image::RgbaImage> {
    let f = image_src::decode(path, max)?;
    let (w, h) = (f.width, f.height);
    let data = f.frames.into_iter().next().map_or_default(|x| x.0);
    let img = image::RgbaImage::from_raw(w, h, data).ok_or_else(|| MediaError::Image("empty picture".into()))?;
    if w.max(h) <= max {
        return Ok(img);
    }
    let k = f64::from(max) / f64::from(w.max(h));
    let size = |v: u32| ((f64::from(v) * k).round() as u32).max(1);
    Ok(image::imageops::resize(&img, size(w), size(h), image::imageops::FilterType::Triangle))
}
