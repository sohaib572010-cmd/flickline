//! The Flickline project model (§7), commands (§8), undo, validation and pure
//! timeline evaluation (§9.2 step 1). No I/O; compiles to WASM for the UI's
//! mock backend.

pub mod anim;
pub mod animations;
pub mod command;
pub mod edit;
pub mod error;
pub mod eval;
pub mod json;
pub mod multicam;
pub mod patch;
pub mod project;
pub mod props;
pub mod speed;
pub mod timeline;
pub mod undo;
pub mod validate;
pub mod visit;

pub use anim::{Animatable, EasePreset, Interp, Keyframe};
pub use command::{AttrMask, Command, Edge, KfValue, SplitScope, TrackFlags, TrackTarget};
pub use edit::{Applied, apply};
pub use error::EditError;
pub use patch::{Dirty, EntityChange, StatePatch, TrackHeader};
pub use project::*;
pub use props::*;
pub use speed::{Speed, SpeedPoint};
pub use timeline::*;
pub use undo::{ApplyResult, Editor, UndoStack};
pub use validate::validate;

/// Creates a new empty project with a main track.
pub fn new_project(name: &str) -> Project {
    let mut p = Project::new(name);
    p.timeline.tracks.push(Track::main());
    p
}
