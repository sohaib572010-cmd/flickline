//! Core value types shared by every Flickline crate.
//!
//! This crate performs no I/O. It defines the integer "flick" time base
//! (ADR-0006), normalized rationals and frame rates, timecode formatting,
//! strongly typed ids, small geometry helpers and color math.

pub mod color;
pub mod files;
pub mod geometry;
pub mod ids;
pub mod range;
pub mod rational;
pub mod time;
pub mod timecode;

pub use color::Color;
pub use files::{plain_path, sanitize_file_name};
pub use geometry::{Rect, Vec2};
pub use ids::*;
pub use range::TimeRange;
pub use rational::{FrameRate, Rational};
pub use time::{FLICKS_PER_SECOND, Time};
