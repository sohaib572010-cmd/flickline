//! Text (§9.6): cosmic-text shaping, layout and caret geometry, swash glyph
//! coverage, then outlines, glow, shadow, boxes, curves and per-glyph
//! animation on the CPU.
//!
//! Output is straight-alpha sRGB RGBA8, uploaded as an `Rgba8UnormSrgb`
//! texture by the compositor.

mod bubble;
mod effects;
mod fonts;
mod layout;
mod raster;
#[cfg(test)]
mod tests;

pub use fonts::*;
pub use layout::{ClusterBox, LineBox, TextInput, TextLayout, Warp, layout};
pub use raster::{TextRaster, glyph_sticker, glyph_sticker_size, quantize_scale, raster_key, rasterize};
