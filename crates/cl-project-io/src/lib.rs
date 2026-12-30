//! Project persistence (§6.9): layout on disk, atomic writes, autosave
//! scheduling, rotating backups, crash recovery, schema migrations, media
//! hashing/relink, settings/keymap files and caption formats.

pub mod atomic;
pub mod autosave;
pub mod captions;
pub mod hash;
pub mod interchange;
pub mod migrate;
pub mod paths;
pub mod relink;
pub mod settings;
pub mod store;

pub use store::{ProjectMeta, ProjectStore};

/// Errors from project I/O.
#[derive(Debug, thiserror::Error)]
pub enum IoError {
    #[error("i/o error on {path}: {source}")]
    Io { path: String, source: std::io::Error },
    #[error("invalid project file {path}: {msg}")]
    Format { path: String, msg: String },
    #[error("project schema {found} is newer than supported {supported}")]
    TooNew { found: u32, supported: u32 },
    #[error("project {0} not found")]
    NotFound(String),
    #[error("project is open in another process (pid {0})")]
    Locked(u32),
    #[error("caption parse error at line {line}: {msg}")]
    Caption { line: usize, msg: String },
}

pub type Result<T> = std::result::Result<T, IoError>;

pub(crate) fn io_err(path: &std::path::Path) -> impl FnOnce(std::io::Error) -> IoError + '_ {
    move |source| IoError::Io { path: path.display().to_string(), source }
}
