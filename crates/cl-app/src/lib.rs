//! Flickline application core (ADR-0015).
//!
//! Everything the desktop shell does, behind one headless, thread-safe API:
//! project lifecycle (list/create/open/rename/duplicate/delete), the editor
//! with transactions and undo, autosave + crash-safe persistence, media import
//! with lazily derived posters/filmstrips/waveforms, proxies, playback with
//! the audio device as master clock, export, settings and keymap.
//!
//! `src-tauri` maps IPC commands one-to-one onto [`App`] methods, forwards
//! [`AppEvent`]s with `Emitter::emit`, and serves `cl-frame://` / `cl-media://`
//! from [`App::next_frame`] and [`App::read_media`]. Keeping this layer free of
//! Tauri/WebKitGTK makes it buildable and testable without the GUI stack.

mod app;
mod archive;
mod cache;
pub mod diag;
mod engine;
mod exports;
mod fxthumb;
mod grade;
mod jobs;
mod library;
mod media;
mod queue;
mod rendered;
mod smart;

pub use app::{
    App, AppFolders, AppPaths, AutosaveState, BeatResult, ClockSync, CustomAsset, ExportTarget, Filmstrip, JobProgress,
    MulticamRequest, MulticamSync, RelinkCandidate, StillOptions,
};
pub use archive::{PackageOptions, PackageReport, TimelineFile, TimelineProject};
pub use cl_engine::{MeterLevels, PlaybackStats};
pub use exports::{ExportAction, ExportJob, ExportJobState};
pub use grade::{FittedGrade, GradeGoal};
pub use media::{MediaResource, asset_for};
pub use queue::EditQueue;
pub use rendered::RenderedRange;

/// Errors surfaced to the UI (serialized as their message).
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("no project is open")]
    NoProject,
    #[error("{0}")]
    Edit(#[from] cl_model::EditError),
    #[error("{0}")]
    Io(#[from] cl_project_io::IoError),
    #[error("{0}")]
    Media(#[from] cl_media::MediaError),
    #[error("{0}")]
    Export(#[from] cl_export::ExportError),
    #[error("{0}")]
    Engine(#[from] cl_engine::EngineError),
    #[error("{0}")]
    Render(#[from] cl_render::RenderError),
    #[error("{0}")]
    Invalid(String),
    #[error("media {0} not found")]
    MediaNotFound(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("audio error: {0}")]
    Audio(#[from] cl_audio::record::RecordError),
    #[error("the folder must be a full path, not \"{0}\"")]
    RelativeFolder(String),
    #[error("GPU renderer unavailable: {0}")]
    NoRenderer(String),
    #[error("internal error: {0}")]
    Internal(String),
}

impl serde::Serialize for AppError {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        s.serialize_str(&self.to_string())
    }
}

pub type Result<T> = std::result::Result<T, AppError>;

/// Events pushed to the UI (PLAN §19). `name()` is the Tauri event name.
#[derive(Debug, Clone)]
pub enum AppEvent {
    /// A model change not initiated by the UI (imports finishing, proxies).
    ProjectPatch(cl_model::ApplyResult),
    JobProgress(JobProgress),
    MediaUpdated(cl_model::MediaAsset),
    ClockSync(ClockSync),
    AudioMeters(MeterLevels),
    /// The whole export queue, after every change.
    ExportJobs(Vec<ExportJob>),
    /// The parts of the timeline that were drawn ahead of time.
    RenderedRanges(Vec<RenderedRange>),
    AutosaveStatus(AutosaveState),
    ErrorToast(String),
}

impl AppEvent {
    pub fn name(&self) -> &'static str {
        match self {
            Self::ProjectPatch(_) => "project_patch",
            Self::JobProgress(_) => "job_progress",
            Self::MediaUpdated(_) => "media_updated",
            Self::ClockSync(_) => "clock_sync",
            Self::AudioMeters(_) => "audio_meters",
            Self::ExportJobs(_) => "export_jobs",
            Self::RenderedRanges(_) => "rendered_ranges",
            Self::AutosaveStatus(_) => "autosave_status",
            Self::ErrorToast(_) => "error_toast",
        }
    }

    /// The JSON payload sent with the event.
    pub fn payload(&self) -> serde_json::Value {
        let v = match self {
            Self::ProjectPatch(r) => serde_json::to_value(r),
            Self::JobProgress(p) => serde_json::to_value(p),
            Self::MediaUpdated(a) => serde_json::to_value(a),
            Self::ClockSync(c) => serde_json::to_value(c),
            Self::AudioMeters(m) => serde_json::to_value(m),
            Self::ExportJobs(p) => serde_json::to_value(p),
            Self::RenderedRanges(r) => serde_json::to_value(r),
            Self::AutosaveStatus(s) => serde_json::to_value(s),
            Self::ErrorToast(m) => serde_json::to_value(m),
        };
        v.unwrap_or(serde_json::Value::Null)
    }
}

/// Receives events from background threads (the Tauri app handle in production).
pub trait EventSink: Send + Sync {
    fn emit(&self, event: AppEvent);
}

/// Sink that drops events (CLI, tests that don't care).
#[derive(Debug, Default)]
pub struct NullSink;

impl EventSink for NullSink {
    fn emit(&self, _event: AppEvent) {}
}

/// Sink that records events (tests).
#[derive(Debug, Default)]
pub struct RecordingSink(pub std::sync::Mutex<Vec<AppEvent>>);

impl RecordingSink {
    pub fn names(&self) -> Vec<&'static str> {
        self.0.lock().map_or_default(|v| v.iter().map(AppEvent::name).collect())
    }

    pub fn take(&self) -> Vec<AppEvent> {
        self.0.lock().map_or_default(|mut v| std::mem::take(&mut *v))
    }
}

impl EventSink for RecordingSink {
    fn emit(&self, event: AppEvent) {
        if let Ok(mut v) = self.0.lock() {
            v.push(event);
        }
    }
}
