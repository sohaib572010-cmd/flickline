//! Flickline GPU compositor (§9) on wgpu.

pub(crate) mod colr;
pub mod effects;
pub mod gpu;
pub mod lut;
pub mod preproc;
pub mod provider;
pub mod renderer;
pub mod text;

pub use gpu::{AdapterInfo, AdapterPref, GpuContext, list_adapters};
pub use provider::{FrameProvider, FrameRequest, Lut3d, NullProvider, SourceData, SourceFrame, StabXform};
pub use renderer::{I420Frame, PendingReadback, Quality, ReadFormat, RenderOptions, Renderer, Tex};

#[derive(Debug, thiserror::Error)]
pub enum RenderError {
    #[error("no usable GPU device: {0}")]
    NoDevice(String),
    #[error("shader error: {0}")]
    Shader(String),
    #[error("GPU resource error: {0}")]
    Resource(String),
}
