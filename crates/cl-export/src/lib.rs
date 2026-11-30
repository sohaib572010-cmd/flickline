//! Export pipeline (§14).

pub mod encoder;
pub mod pipeline;
pub mod settings;

pub use pipeline::{ExportContext, ExportResult, Progress, export, export_frame};
pub use settings::*;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("nothing to export")]
    Empty,
    #[error("export cancelled")]
    Cancelled,
    #[error("encoder error: {0}")]
    Encoder(String),
    #[error("render error: {0}")]
    Render(#[from] cl_render::RenderError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}
