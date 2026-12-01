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
pub mod stab;
pub mod thumbs;
pub mod waveform;

pub use pcm::PcmPool;
pub use pool::MediaPool;
pub use probe::probe;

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
}

pub type Result<T> = std::result::Result<T, MediaError>;
