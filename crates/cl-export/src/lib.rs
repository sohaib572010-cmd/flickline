//! Export pipeline (§14).

pub mod compat;
pub mod encoder;
pub mod pipeline;
pub mod settings;

pub use pipeline::{ExportContext, ExportResult, Progress, export, export_frame, output_file, render_still};
pub use settings::*;

#[derive(Debug, thiserror::Error)]
pub enum ExportError {
    #[error("nothing to export")]
    Empty,
    #[error("export cancelled")]
    Cancelled,
    #[error("a file named {0} already exists")]
    Exists(String),
    #[error("{0} is used by this project; choose another name or folder")]
    SourceFile(String),
    #[error("{0}")]
    Unsupported(String),
    #[error("encoder error: {0}")]
    Encoder(String),
    #[error("render error: {0}")]
    Render(#[from] cl_render::RenderError),
    #[error("i/o error: {0}")]
    Io(#[from] std::io::Error),
}
