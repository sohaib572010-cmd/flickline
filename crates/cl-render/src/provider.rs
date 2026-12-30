//! Source frames supplied to the renderer by the media layer (or tests).

use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{MediaId, Time};
use cl_model::MediaKind;
use std::sync::Arc;

/// Pixel data of a decoded source frame.
#[derive(Debug, Clone)]
pub enum SourceData {
    /// 8-bit planar 4:2:0.
    Yuv420 {
        y: Vec<u8>,
        u: Vec<u8>,
        v: Vec<u8>,
        y_stride: u32,
        c_stride: u32,
        matrix: YuvMatrix,
        range: ColorRange,
        transfer: Transfer,
    },
    /// Straight-alpha sRGB RGBA8, tightly packed.
    Rgba8 { data: Vec<u8> },
}

#[derive(Debug, Clone)]
pub struct SourceFrame {
    /// Unique key for GPU upload caching (e.g. hash of media + pts + variant).
    pub key: u64,
    pub width: u32,
    pub height: u32,
    pub data: SourceData,
}

impl SourceFrame {
    pub fn byte_size(&self) -> usize {
        match &self.data {
            SourceData::Yuv420 { y, u, v, .. } => y.len() + u.len() + v.len(),
            SourceData::Rgba8 { data } => data.len(),
        }
    }
}

/// What the renderer wants.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FrameRequest {
    pub media: MediaId,
    pub kind: MediaKind,
    pub time: Time,
    /// Largest useful decode size (the provider may return less, e.g. a proxy).
    pub max_width: u32,
    pub max_height: u32,
    /// Prefers computed in-between pictures (slow motion).
    pub smooth: bool,
}

/// A 3D color LUT (sRGB in -> sRGB out), `size³` RGB float entries, red fastest.
#[derive(Debug, Clone)]
pub struct Lut3d {
    pub size: u32,
    pub data: Vec<[f32; 3]>,
}

/// Stabilizing correction for one source frame, applied to the content
/// before crop/transform: shift (fractions of width/height), rotation
/// (radians, clockwise on screen) and zoom about the frame center.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct StabXform {
    pub dx: f32,
    pub dy: f32,
    pub rotation: f32,
    pub zoom: f32,
}

/// Supplies decoded frames, stickers and LUTs.
pub trait FrameProvider: Send + Sync {
    /// Stabilization correction for a layer (needs a motion analysis).
    /// Required (no default) so wrapping providers cannot silently drop it.
    fn stabilization(&self, req: &cl_model::eval::EvalStab) -> Option<StabXform>;
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>>;
    /// Built-in or imported sticker raster at `time` (animated stickers).
    fn sticker(&self, _id: &str, _time: Time, _max_size: u32) -> Option<Arc<SourceFrame>> {
        None
    }
    fn lut(&self, _id: &str) -> Option<Arc<Lut3d>> {
        None
    }
    /// The following frame's time and its share (0 to 1), when `req` falls
    /// between two frames of a video.
    fn next_frame(&self, _req: &FrameRequest) -> Option<(Time, f32)> {
        None
    }
    /// Size of a source in pixels (display orientation), for layout.
    fn source_size(&self, media: MediaId) -> Option<(u32, u32)>;
}

/// Provider with nothing in it (text/shape-only renders).
#[derive(Debug, Default)]
pub struct NullProvider;

impl FrameProvider for NullProvider {
    fn video_frame(&self, _req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        None
    }
    fn stabilization(&self, _req: &cl_model::eval::EvalStab) -> Option<StabXform> {
        None
    }
    fn source_size(&self, _media: MediaId) -> Option<(u32, u32)> {
        None
    }
}
