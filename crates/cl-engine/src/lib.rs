//! Playback engine (§12) and preview producer (§13).

pub mod audio;
pub mod clock;
pub mod packet;
pub mod playback;
pub mod rendered;
pub mod services;
pub mod transport;

pub use audio::{AudioPlayer, MeterLevels};
pub use packet::FramePacket;
pub use playback::{Playback, PlaybackState, PlaybackStats};
pub use rendered::{RenderedPart, RenderedParts};
pub use services::Services;
pub use transport::FrameSlot;

#[derive(Debug, thiserror::Error)]
pub enum EngineError {
    #[error(transparent)]
    Render(#[from] cl_render::RenderError),
    #[error("engine stopped")]
    Stopped,
}
