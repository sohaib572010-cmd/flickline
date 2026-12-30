//! The GPU compositor (§9.2): executes a [`FrameEval`] layer list.
//!
//! Working space is premultiplied linear `Rgba16Float` (ADR-0003). Each visual
//! layer is *prepared* (decode-space conversion, crop/flip/rotate, chroma key,
//! color, LUT, mask) into a clip-resolution texture, run through its effect
//! stack, then drawn as a transformed quad. Normal blending uses fixed-function
//! premultiplied "over"; other blend modes go through a composite pass.

use crate::RenderError;
use crate::effects::{FxUniform, ShaderDef, ShaderKind, ShaderLibrary};
use crate::gpu::GpuContext;
use crate::preproc::preprocess;
use crate::provider::{FrameProvider, FrameRequest, Lut3d, SourceData, SourceFrame};
use crate::text;
use cl_core::color::{ColorRange, Transfer, YuvMatrix};
use cl_core::{Color, Time};
use cl_model::eval::{
    EvalAdjust, EvalEffect, EvalMask, FrameEval, Layer, LayerSource, LayerTransform, Look, PostKind, PostLayer,
    ShapeSource, TransitionLayer, VisualLayer, fit_base_size,
};
use cl_model::{
    BlendMode, CanvasFill, Crop, Fill, GradientStop, MaskMode, MaskTarget, MatteMode, MediaKind, ShapeKind, StrokeStyle,
};
use std::collections::HashMap;
use std::sync::Arc;

pub const WORK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const ARENA_BYTES: u64 = 8 * 1024 * 1024;

/// The decode request (and base size) the renderer issues for a media layer.
fn media_request(
    l: &VisualLayer,
    provider: &dyn FrameProvider,
    canvas_w: f32,
    canvas_h: f32,
    k: f32,
) -> Option<(FrameRequest, f32, f32)> {
    let LayerSource::Media { media, kind, source_time, smooth, .. } = &l.source else { return None };
    let s = l.transform.scale.x.abs().max(l.transform.scale.y.abs()).max(0.01);
    let (sw, sh) = provider.source_size(*media).unwrap_or((canvas_w as u32, canvas_h as u32));
    let (bw, bh) = fit_base_size(sw as f32, sh as f32, &l.crop, l.rotate90, canvas_w, canvas_h);
    let need_w = ((bw * s * k / l.crop.rect.w.max(1e-3)).ceil() as u32).clamp(16, 8192);
    let need_h = ((bh * s * k / l.crop.rect.h.max(1e-3)).ceil() as u32).clamp(16, 8192);
    let (need_w, need_h) = if l.rotate90 % 2 == 1 { (need_h, need_w) } else { (need_w, need_h) };
    Some((
        FrameRequest {
            media: *media,
            kind: *kind,
            time: *source_time,
            max_width: need_w,
            max_height: need_h,
            smooth: *smooth,
        },
        bw,
        bh,
    ))
}

/// Video decode requests a render of `frame` at `opts` would make, keyed by
/// clip (playback uses this to start decoders for upcoming clips early).
pub fn video_requests(
    frame: &FrameEval,
    provider: &dyn FrameProvider,
    opts: RenderOptions,
) -> Vec<(cl_core::ClipId, FrameRequest)> {
    let w = ((opts.width as f32 * opts.quality.factor()).round() as u32).clamp(16, 8192) as f32;
    let (cw, ch) = (frame.width as f32, frame.height as f32);
    fn visual(
        l: &VisualLayer,
        size: (f32, f32),
        k: f32,
        provider: &dyn FrameProvider,
        out: &mut Vec<(cl_core::ClipId, FrameRequest)>,
    ) {
        if let Some((req, _, _)) = media_request(l, provider, size.0, size.1, k)
            && req.kind == MediaKind::Video
        {
            out.push((l.clip, req));
        }
        if let LayerSource::Compound { layers, .. } = &l.source {
            walk(layers, size, k * compound_scale(l), provider, out);
        }
        if let Some(m) = l.matte.as_ref().and_then(|m| m.layer.as_ref()) {
            visual(m, size, k, provider, out);
        }
    }
    fn walk(
        layers: &[Layer],
        size: (f32, f32),
        k: f32,
        provider: &dyn FrameProvider,
        out: &mut Vec<(cl_core::ClipId, FrameRequest)>,
    ) {
        for layer in layers {
            match layer {
                Layer::Visual(l) => visual(l, size, k, provider, out),
                Layer::Transition(t) => {
                    visual(&t.a, size, k, provider, out);
                    visual(&t.b, size, k, provider, out);
                }
                Layer::Post(_) => {}
            }
        }
    }
    let mut out = Vec::new();
    walk(&frame.layers, (cw, ch), w / cw.max(1.0), provider, &mut out);
    out
}

/// Size at which the inside of a compound clip is worth drawing, in outputs.
fn compound_scale(l: &VisualLayer) -> f32 {
    let s = l.transform.scale.x.abs().max(l.transform.scale.y.abs());
    // In steps, so that a zoom does not ask for new targets on every frame.
    [0.25, 0.5, 1.0, 1.5].into_iter().find(|k| s <= *k + 1e-3).unwrap_or(2.0)
}

/// Preview quality / export.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Quality {
    #[default]
    Full,
    Half,
    Quarter,
    Export,
}

impl Quality {
    pub fn factor(self) -> f32 {
        match self {
            Self::Full | Self::Export => 1.0,
            Self::Half => 0.5,
            Self::Quarter => 0.25,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct RenderOptions {
    pub width: u32,
    pub height: u32,
    pub quality: Quality,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct PrepUniform {
    src_size: [f32; 2],
    dst_size: [f32; 2],
    crop: [f32; 4],
    kind: u32,
    rot90: u32,
    flip: u32,
    flags: u32,
    yuv_r: [f32; 4],
    yuv_g: [f32; 4],
    yuv_b: [f32; 4],
    transfer: u32,
    taps: u32,
    straighten: f32,
    _p1: u32,
    chroma: [f32; 4],
    chroma2: [f32; 4],
    adj: [[f32; 4]; 4],
    hsl: [[f32; 4]; 8],
    lift: [f32; 4],
    gamma: [f32; 4],
    gain: [f32; 4],
    offset: [f32; 4],
    misc: [f32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct XformUniform {
    center: [f32; 2],
    half_size: [f32; 2],
    out_size: [f32; 2],
    rotation: f32,
    opacity: f32,
    corners: [[f32; 4]; 4],
}

const NO_PIN: [[f32; 4]; 4] = [[0.0, 0.0, 1.0, 0.0]; 4];

/// Shift and depth of the four corners, so that the picture is seen in
/// perspective between them.
fn pin(c: &[cl_core::Vec2; 4]) -> [[f32; 4]; 4] {
    // Corners in layer units, in the order tl, tr, br, bl.
    let base = [(0.0, 0.0), (1.0, 0.0), (0.0, 1.0), (1.0, 1.0)];
    let p: Vec<(f32, f32)> = base.iter().zip(c).map(|(b, c)| (b.0 + c.x, b.1 + c.y)).collect();
    let (a, b, d, e) = (p[0], p[1], p[2], p[3]);
    let (dx1, dx2, sx) = (b.0 - e.0, d.0 - e.0, a.0 - b.0 + e.0 - d.0);
    let (dy1, dy2, sy) = (b.1 - e.1, d.1 - e.1, a.1 - b.1 + e.1 - d.1);
    let det = dx1 * dy2 - dx2 * dy1;
    let (g, h) = if det.abs() < 1e-6 { (0.0, 0.0) } else { ((sx * dy2 - dx2 * sy) / det, (dx1 * sy - sx * dy1) / det) };
    let mut w = [1.0, 1.0 + g, 1.0 + h, 1.0 + g + h];
    // Folded over: no perspective can show that.
    if w.iter().any(|w| *w < 0.02) {
        w = [1.0; 4];
    }
    std::array::from_fn(|i| [c[i].x * 2.0, c[i].y * 2.0, w[i], 0.0])
}

const MAX_MASKS: usize = 8;
const MASK_POINTS: usize = 512;

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MaskShapeUniform {
    place: [f32; 4],
    form: [f32; 4],
    info: [u32; 4],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct MaskUniform {
    size: [f32; 2],
    count: u32,
    op: u32,
    shapes: [MaskShapeUniform; MAX_MASKS],
    points: [[f32; 2]; MASK_POINTS],
}

/// How [`Renderer::mask_pass`] uses its second picture.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum MaskOp {
    Cut = 0,
    Mix = 1,
    Alpha = 2,
    AlphaInverted = 3,
    Luma = 4,
    LumaInverted = 5,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ShapeUniform {
    size: [f32; 2],
    inside: [f32; 2],
    kind: u32,
    points: u32,
    corner: f32,
    inner: f32,
    stroke: f32,
    fill: u32,
    angle: f32,
    stops: u32,
    stroke_color: [f32; 4],
    colors: [[f32; 4]; 8],
    places: [f32; 8],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct LookUniform {
    size: [f32; 2],
    pad: f32,
    outline: f32,
    tint: [f32; 4],
    outline_color: [f32; 4],
    shadow_color: [f32; 4],
    shadow_offset: [f32; 2],
    shadow_blur: f32,
    _p: f32,
}

fn rgba(c: Color, a: f32) -> [f32; 4] {
    [c.r, c.g, c.b, c.a * a]
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct CompUniform {
    mode: u32,
    opacity: f32,
    _p: [f32; 2],
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct BlurUniform {
    texel: [f32; 2],
    offset: f32,
    _p: f32,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ConvUniform {
    width: u32,
    height: u32,
    y_stride: u32,
    c_stride: u32,
    u_offset: u32,
    v_offset: u32,
    bg: u32,
    _p: u32,
}

const F_CHROMA: u32 = 1;
const F_ADJUST: u32 = 2;
const F_LUT: u32 = 4;
const F_HUE: u32 = 8;
const F_CURVES: u32 = 16;
const F_MATTE: u32 = 32;
const F_HSL: u32 = 64;
const F_WHEELS: u32 = 128;

/// A texture + view pair.
#[derive(Debug, Clone)]
pub struct Tex {
    pub texture: wgpu::Texture,
    pub view: wgpu::TextureView,
    pub width: u32,
    pub height: u32,
}

/// Frame-scoped pool of transient render targets.
#[derive(Debug, Default)]
struct Pool {
    free: HashMap<(u32, u32, wgpu::TextureFormat), Vec<Tex>>,
    used: Vec<((u32, u32, wgpu::TextureFormat), Tex)>,
}

impl Pool {
    fn acquire(&mut self, device: &wgpu::Device, w: u32, h: u32, format: wgpu::TextureFormat) -> Tex {
        let key = (w, h, format);
        let tex = self.free.get_mut(&key).and_then(Vec::pop).unwrap_or_else(|| {
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("pool"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            let view = texture.create_view(&Default::default());
            Tex { texture, view, width: w, height: h }
        });
        self.used.push((key, tex.clone()));
        tex
    }

    fn release_all(&mut self) {
        for (k, t) in self.used.drain(..) {
            self.free.entry(k).or_default().push(t);
        }
    }

    /// Drops free textures not used in the last frame (bounds memory after resizes).
    fn trim(&mut self) {
        for v in self.free.values_mut() {
            v.truncate(4);
        }
    }
}

/// Uploaded source frame.
#[derive(Debug, Clone)]
struct SourceTex {
    planes: [wgpu::TextureView; 3],
    /// Owned plane textures (returned to the recycle pool on eviction).
    owned: Vec<(wgpu::TextureFormat, wgpu::Texture)>,
    last_frame: u64,
    width: u32,
    height: u32,
    /// 0 = yuv420, 1 = premultiplied linear, 2 = straight sRGB texture.
    kind: u32,
    matrix: YuvMatrix,
    range: ColorRange,
    transfer: Transfer,
    bytes: usize,
}

impl SourceTex {
    /// A render target used as source.
    fn drawn(t: &Tex) -> Self {
        Self {
            planes: [t.view.clone(), t.view.clone(), t.view.clone()],
            width: t.width,
            height: t.height,
            kind: 1,
            matrix: YuvMatrix::Bt709,
            range: ColorRange::Full,
            transfer: Transfer::Linear,
            bytes: 0,
            owned: Vec::new(),
            last_frame: 0,
        }
    }
}

struct Pipelines {
    bgl_prep: wgpu::BindGroupLayout,
    prep: wgpu::RenderPipeline,
    bgl_xform: wgpu::BindGroupLayout,
    xform_over: wgpu::RenderPipeline,
    /// Additive variant (motion blur accumulation in the float work format).
    xform_add: wgpu::RenderPipeline,
    bgl_comp: wgpu::BindGroupLayout,
    comp: wgpu::RenderPipeline,
    bgl_blur: wgpu::BindGroupLayout,
    blur_down: wgpu::RenderPipeline,
    blur_up: wgpu::RenderPipeline,
    copy_over: wgpu::RenderPipeline,
    copy_replace: wgpu::RenderPipeline,
    bgl_conv: wgpu::BindGroupLayout,
    conv_rgba: wgpu::ComputePipeline,
    conv_rgba16: wgpu::ComputePipeline,
    conv_i420: wgpu::ComputePipeline,
    bgl_fx: wgpu::BindGroupLayout,
    fx_layout: wgpu::PipelineLayout,
    mask: wgpu::RenderPipeline,
    shape: wgpu::RenderPipeline,
    look: wgpu::RenderPipeline,
}

struct Arena {
    buffer: wgpu::Buffer,
    data: Vec<u8>,
    align: usize,
}

impl Arena {
    fn push<T: bytemuck::Pod>(&mut self, v: &T) -> Result<(u64, u64), RenderError> {
        let bytes = bytemuck::bytes_of(v);
        let off = self.data.len().next_multiple_of(self.align);
        if (off + bytes.len()) as u64 > ARENA_BYTES {
            return Err(RenderError::Resource("uniform arena exhausted".into()));
        }
        self.data.resize(off, 0);
        self.data.extend_from_slice(bytes);
        Ok((off as u64, bytes.len() as u64))
    }

    fn binding(&self, off: (u64, u64)) -> wgpu::BindingResource<'_> {
        wgpu::BindingResource::Buffer(wgpu::BufferBinding {
            buffer: &self.buffer,
            offset: off.0,
            size: wgpu::BufferSize::new(off.1),
        })
    }
}

/// Packed 8-bit I420 frame (Y plane, then U, then V).
#[derive(Debug, Clone)]
pub struct I420Frame {
    pub width: u32,
    pub height: u32,
    pub y_stride: u32,
    pub c_stride: u32,
    pub data: Vec<u8>,
}

impl I420Frame {
    pub fn layout(width: u32, height: u32) -> (u32, u32, usize, usize, usize) {
        let y_stride = width.next_multiple_of(8);
        let c_stride = y_stride / 2;
        let ch = height.div_ceil(2);
        let y_size = (y_stride * height) as usize;
        let c_size = (c_stride * ch) as usize;
        (y_stride, c_stride, y_size, c_size, y_size + 2 * c_size)
    }
}

/// How rendered pixels come back to the CPU.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReadFormat {
    /// 8-bit BT.709 limited range, see [`I420Frame::layout`].
    I420,
    /// Straight alpha, sRGB.
    Rgba8,
    /// Straight alpha, sRGB, 16 bits per channel little endian.
    Rgba16,
}

/// An in-flight GPU→CPU readback.
#[derive(Debug)]
pub struct PendingReadback {
    staging: wgpu::Buffer,
    size: u64,
    ready: Arc<std::sync::atomic::AtomicU8>,
    unmapped: bool,
    pub width: u32,
    pub height: u32,
}

impl PendingReadback {
    /// Blocks until mapped and returns the bytes.
    pub fn wait(self, ctx: &GpuContext) -> Result<Vec<u8>, RenderError> {
        self.wait_with(ctx, <[u8]>::to_vec)
    }

    /// Blocks until mapped and hands the mapped bytes to `f`.
    pub fn wait_with<T>(mut self, ctx: &GpuContext, f: impl FnOnce(&[u8]) -> T) -> Result<T, RenderError> {
        use std::sync::atomic::Ordering;
        while self.ready.load(Ordering::Acquire) == 0 {
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| RenderError::Resource(e.to_string()))?;
        }
        if self.ready.load(Ordering::Acquire) != 1 {
            return Err(RenderError::Resource("buffer map failed".into()));
        }
        let out = {
            let view = self.staging.get_mapped_range(..self.size).map_err(|e| RenderError::Resource(e.to_string()))?;
            f(&view)
        };
        self.staging.unmap();
        self.unmapped = true;
        Ok(out)
    }

    /// Cancels an in-flight readback, unmapping the staging buffer and draining
    /// pending GPU work so the staging ring slot can be safely reused.
    pub fn cancel(mut self, ctx: &GpuContext) {
        if !self.unmapped {
            self.staging.unmap();
            self.unmapped = true;
        }
        let _ = ctx.device.poll(wgpu::PollType::wait_indefinitely());
    }

    /// Non-blocking: returns the bytes if the map completed.
    pub fn is_ready(&self, ctx: &GpuContext) -> bool {
        let _ = ctx.device.poll(wgpu::PollType::Poll);
        self.ready.load(std::sync::atomic::Ordering::Acquire) != 0
    }
}

impl Drop for PendingReadback {
    fn drop(&mut self) {
        if !self.unmapped {
            self.staging.unmap();
            self.unmapped = true;
        }
    }
}

#[derive(Clone, Copy)]
struct FrameCtx<'a> {
    out_w: f32,
    out_h: f32,
    canvas_w: f32,
    canvas_h: f32,
    provider: &'a dyn FrameProvider,
    quality: Quality,
}

impl FrameCtx<'_> {
    fn k(&self) -> f32 {
        self.out_w / self.canvas_w.max(1.0)
    }

    /// Canvas pixels per reference pixel (1080 on the short side).
    fn ref_k(&self) -> f32 {
        self.canvas_w.min(self.canvas_h) / 1080.0
    }
}

/// Where a texture is drawn, in target pixels.
#[derive(Debug, Clone, Copy)]
struct Quad {
    center: [f32; 2],
    half: [f32; 2],
    /// Radians.
    rotation: f32,
    corners: [[f32; 4]; 4],
}

impl Quad {
    /// All of `t`.
    fn whole(t: &Tex) -> Self {
        let half = [t.width as f32 * 0.5, t.height as f32 * 0.5];
        Self { center: half, half, rotation: 0.0, corners: NO_PIN }
    }
}

/// A prepared clip texture with its base (scale = 1) size in canvas pixels.
struct Prepared {
    tex: Tex,
    base_w: f32,
    base_h: f32,
}

/// The compositor.
pub struct Renderer {
    ctx: GpuContext,
    pipes: Pipelines,
    sampler: wgpu::Sampler,
    pool: Pool,
    arena: Arena,
    sources: lru::LruCache<u64, SourceTex>,
    /// Scale of text rasters that had to be smaller than asked for.
    text_scales: HashMap<u64, f32>,
    source_bytes: usize,
    recycle: HashMap<(u32, u32, wgpu::TextureFormat), Vec<wgpu::Texture>>,
    frame_no: u64,
    source_budget: usize,
    luts: HashMap<String, wgpu::TextureView>,
    dummy3d: wgpu::TextureView,
    /// Baked curves by content, with the frame they were last used in.
    curves: HashMap<u64, (wgpu::TextureView, u64)>,
    no_curves: wgpu::TextureView,
    library: ShaderLibrary,
    fx_pipes: HashMap<String, Option<wgpu::RenderPipeline>>,
    staging: Vec<wgpu::Buffer>,
    staging_next: usize,
    out_buf: Option<wgpu::Buffer>,
    conv_buf: wgpu::Buffer,
}

impl std::fmt::Debug for Renderer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Renderer").field("adapter", &self.ctx.info).finish_non_exhaustive()
    }
}

fn module(device: &wgpu::Device, label: &str, src: &str) -> Result<wgpu::ShaderModule, RenderError> {
    let code = preprocess(src, &|_| None).map_err(RenderError::Shader)?;
    let scope = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let m = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some(label),
        source: wgpu::ShaderSource::Wgsl(code.into()),
    });
    if let Some(e) = pollster::block_on(scope.pop()) {
        return Err(RenderError::Shader(format!("{label}: {e}")));
    }
    Ok(m)
}

fn tex_entry(
    binding: u32,
    vis: wgpu::ShaderStages,
    filterable: bool,
    dim: wgpu::TextureViewDimension,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable },
            view_dimension: dim,
            multisampled: false,
        },
        count: None,
    }
}

fn uni_entry(binding: u32, vis: wgpu::ShaderStages) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: vis,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn samp_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
        count: None,
    }
}

const ADDITIVE: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::One,
        operation: wgpu::BlendOperation::Add,
    },
};

const PREMUL_OVER: wgpu::BlendState = wgpu::BlendState {
    color: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
    alpha: wgpu::BlendComponent {
        src_factor: wgpu::BlendFactor::One,
        dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
        operation: wgpu::BlendOperation::Add,
    },
};

fn render_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    m: &wgpu::ShaderModule,
    fs: &str,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: m,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: wgpu::PrimitiveState::default(),
        depth_stencil: None,
        multisample: wgpu::MultisampleState::default(),
        fragment: Some(wgpu::FragmentState {
            module: m,
            entry_point: Some(fs),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState { format: WORK_FORMAT, blend, write_mask: wgpu::ColorWrites::ALL })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn yuv_matrix_rows(matrix: YuvMatrix, range: ColorRange) -> [[f32; 4]; 3] {
    let m = matrix.ycbcr_to_rgb();
    let (ys, yo, cs) = match range {
        ColorRange::Limited => (255.0 / 219.0, -16.0 / 255.0, 255.0 / 224.0),
        ColorRange::Full => (1.0, 0.0, 1.0),
    };
    let co = -128.0 / 255.0;
    let mut rows = [[0.0f32; 4]; 3];
    for (i, row) in m.iter().enumerate() {
        // rgb = m * [ys*(y+yo), cs*(cb+co), cs*(cr+co)]
        rows[i] = [row[0] * ys, row[1] * cs, row[2] * cs, row[0] * ys * yo + (row[1] + row[2]) * cs * co];
    }
    rows
}

fn color_premul(c: &Color) -> wgpu::Color {
    let p = c.to_linear_premul();
    wgpu::Color { r: f64::from(p[0]), g: f64::from(p[1]), b: f64::from(p[2]), a: f64::from(p[3]) }
}

impl Renderer {
    pub fn new(ctx: GpuContext, library: ShaderLibrary) -> Result<Self, RenderError> {
        let d = &ctx.device;
        let fs = wgpu::ShaderStages::FRAGMENT;
        let vf = wgpu::ShaderStages::VERTEX_FRAGMENT;
        let d2 = wgpu::TextureViewDimension::D2;
        let bgl_prep = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("prep"),
            entries: &[
                tex_entry(0, fs, true, d2),
                tex_entry(1, fs, true, d2),
                tex_entry(2, fs, true, d2),
                samp_entry(3),
                uni_entry(4, fs),
                tex_entry(5, fs, true, wgpu::TextureViewDimension::D3),
                tex_entry(6, fs, true, d2),
            ],
        });
        let bgl_xform = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("xform"),
            entries: &[tex_entry(0, fs, true, d2), samp_entry(1), uni_entry(2, vf)],
        });
        let bgl_comp = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("comp"),
            entries: &[tex_entry(0, fs, false, d2), tex_entry(1, fs, false, d2), uni_entry(2, fs)],
        });
        let bgl_blur = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("blur"),
            entries: &[tex_entry(0, fs, true, d2), samp_entry(1), uni_entry(2, fs)],
        });
        let cs = wgpu::ShaderStages::COMPUTE;
        let bgl_conv = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("conv"),
            entries: &[
                tex_entry(0, cs, false, d2),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: cs,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                uni_entry(2, cs),
            ],
        });
        let bgl_fx = d.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("fx"),
            entries: &[tex_entry(0, fs, true, d2), samp_entry(1), uni_entry(2, fs), tex_entry(3, fs, true, d2)],
        });
        let layout = |bgl: &wgpu::BindGroupLayout| {
            d.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: None,
                bind_group_layouts: &[Some(bgl)],
                immediate_size: 0,
            })
        };
        let m_prep = module(d, "prepare", include_str!("shaders/prepare.wgsl"))?;
        let m_xf = module(d, "transform", include_str!("shaders/transform.wgsl"))?;
        let m_comp = module(d, "composite", include_str!("shaders/composite.wgsl"))?;
        let m_blur = module(d, "blur", include_str!("shaders/blur.wgsl"))?;
        let m_conv = module(d, "convert", include_str!("shaders/convert.wgsl"))?;
        let m_mask = module(d, "mask", include_str!("shaders/mask.wgsl"))?;
        let m_shape = module(d, "shape", include_str!("shaders/shape.wgsl"))?;
        let m_look = module(d, "look", include_str!("shaders/look.wgsl"))?;
        let l_prep = layout(&bgl_prep);
        let l_xf = layout(&bgl_xform);
        let l_comp = layout(&bgl_comp);
        let l_blur = layout(&bgl_blur);
        let l_conv = layout(&bgl_conv);
        let fx_layout = layout(&bgl_fx);
        let compute = |entry: &str| {
            d.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some(entry),
                layout: Some(&l_conv),
                module: &m_conv,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let pipes = Pipelines {
            prep: render_pipeline(d, "prep", &l_prep, &m_prep, "fs_main", None),
            xform_over: render_pipeline(d, "xform", &l_xf, &m_xf, "fs_main", Some(PREMUL_OVER)),
            xform_add: render_pipeline(d, "xform_add", &l_xf, &m_xf, "fs_main", Some(ADDITIVE)),
            comp: render_pipeline(d, "comp", &l_comp, &m_comp, "fs_main", None),
            blur_down: render_pipeline(d, "blur_down", &l_blur, &m_blur, "fs_down", None),
            blur_up: render_pipeline(d, "blur_up", &l_blur, &m_blur, "fs_up", None),
            copy_over: render_pipeline(d, "copy_over", &l_blur, &m_blur, "fs_copy", Some(PREMUL_OVER)),
            copy_replace: render_pipeline(d, "copy", &l_blur, &m_blur, "fs_copy", None),
            mask: render_pipeline(d, "mask", &fx_layout, &m_mask, "fs_main", None),
            shape: render_pipeline(d, "shape", &l_blur, &m_shape, "fs_main", None),
            look: render_pipeline(d, "look", &l_blur, &m_look, "fs_main", None),
            conv_rgba: compute("to_rgba8"),
            conv_rgba16: compute("to_rgba16"),
            conv_i420: compute("to_i420"),
            bgl_prep,
            bgl_xform,
            bgl_comp,
            bgl_blur,
            bgl_conv,
            bgl_fx,
            fx_layout,
        };
        let sampler = d.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("linear"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });
        let align = ctx.limits.min_uniform_buffer_offset_alignment.max(256) as usize;
        let arena = Arena {
            buffer: d.create_buffer(&wgpu::BufferDescriptor {
                label: Some("uniform arena"),
                size: ARENA_BYTES,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            data: Vec::with_capacity(64 * 1024),
            align,
        };
        let mk = |w: u32, h: u32, depth: u32, dim: wgpu::TextureDimension, fmt: wgpu::TextureFormat| {
            d.create_texture(&wgpu::TextureDescriptor {
                label: Some("dummy"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: depth },
                mip_level_count: 1,
                sample_count: 1,
                dimension: dim,
                format: fmt,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };
        let dummy3d =
            mk(2, 2, 2, wgpu::TextureDimension::D3, wgpu::TextureFormat::Rgba16Float).create_view(&Default::default());
        let no_curves =
            mk(1, 1, 1, wgpu::TextureDimension::D2, wgpu::TextureFormat::Rgba16Float).create_view(&Default::default());
        let conv_buf = d.create_buffer(&wgpu::BufferDescriptor {
            label: Some("conv uniform"),
            size: std::mem::size_of::<ConvUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let budget = 1024 * 1024 * 1024;
        Ok(Self {
            ctx,
            pipes,
            sampler,
            pool: Pool::default(),
            arena,
            sources: lru::LruCache::unbounded(),
            text_scales: HashMap::new(),
            source_bytes: 0,
            recycle: HashMap::new(),
            frame_no: 0,
            source_budget: budget,
            luts: HashMap::new(),
            dummy3d,
            curves: HashMap::new(),
            no_curves,
            library,
            fx_pipes: HashMap::new(),
            staging: Vec::new(),
            staging_next: 0,
            out_buf: None,
            conv_buf,
        })
    }

    pub fn context(&self) -> &GpuContext {
        &self.ctx
    }

    pub fn library(&self) -> &ShaderLibrary {
        &self.library
    }

    /// Sets the GPU source-texture cache budget.
    pub fn set_cache_budget(&mut self, bytes: usize) {
        self.source_budget = bytes;
    }

    /// Compiles every effect/transition pipeline (startup warm-up, §9.3).
    pub fn warm_up(&mut self) -> Vec<(String, String)> {
        let ids: Vec<String> = self.library.iter().map(|d| d.id.clone()).collect();
        let mut errors = Vec::new();
        for id in ids {
            if let Err(e) = self.fx_pipeline(&id) {
                errors.push((id, e.to_string()));
            }
        }
        errors
    }

    /// Returns all shader ids in the library (for incremental lock-yielding warm-up).
    pub fn shader_ids(&self) -> Vec<String> {
        self.library.iter().map(|d| d.id.clone()).collect()
    }

    /// Compiles a single shader pipeline if not already cached.
    pub fn warm_up_one(&mut self, id: &str) -> Result<(), RenderError> {
        let _ = self.fx_pipeline(id)?;
        Ok(())
    }

    fn fx_pipeline(&mut self, id: &str) -> Result<Option<wgpu::RenderPipeline>, RenderError> {
        if let Some(p) = self.fx_pipes.get(id) {
            return Ok(p.clone());
        }
        let Some(def) = self.library.get(id).cloned() else {
            self.fx_pipes.insert(id.to_owned(), None);
            return Ok(None);
        };
        let res = self.compile_fx(&def);
        let p = res.as_ref().ok().cloned();
        self.fx_pipes.insert(id.to_owned(), p.clone());
        res.map(Some)
    }

    fn compile_fx(&self, def: &ShaderDef) -> Result<wgpu::RenderPipeline, RenderError> {
        let src = def.module_source().map_err(RenderError::Shader)?;
        let d = &self.ctx.device;
        let scope = d.push_error_scope(wgpu::ErrorFilter::Validation);
        let m = d.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some(&def.id),
            source: wgpu::ShaderSource::Wgsl(src.into()),
        });
        let p = render_pipeline(d, &def.id, &self.pipes.fx_layout, &m, "fs_main", None);
        if let Some(e) = pollster::block_on(scope.pop()) {
            tracing::error!(effect = %def.id, error = %e, "effect shader failed to compile");
            return Err(RenderError::Shader(format!("{}: {e}", def.id)));
        }
        Ok(p)
    }

    fn bind_group(&self, layout: &wgpu::BindGroupLayout, entries: &[wgpu::BindGroupEntry<'_>]) -> wgpu::BindGroup {
        self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor { label: None, layout, entries })
    }

    fn pass<'e>(
        enc: &'e mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        clear: Option<wgpu::Color>,
    ) -> wgpu::RenderPass<'e> {
        enc.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: None,
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: clear.map_or(wgpu::LoadOp::Load, wgpu::LoadOp::Clear),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        })
    }

    // ---------------------------------------------------------------- sources

    fn plane(
        &mut self,
        w: u32,
        h: u32,
        fmt: wgpu::TextureFormat,
        data: &[u8],
        bpr: u32,
    ) -> (wgpu::Texture, wgpu::TextureView) {
        let t = self.recycle.get_mut(&(w, h, fmt)).and_then(Vec::pop).unwrap_or_else(|| {
            self.ctx.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("source"),
                size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: fmt,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        });
        self.ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(bpr), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let v = t.create_view(&Default::default());
        (t, v)
    }

    fn upload_source(&mut self, f: &SourceFrame) -> SourceTex {
        let frame_no = self.frame_no;
        if let Some(s) = self.sources.get_mut(&f.key) {
            s.last_frame = frame_no;
            return s.clone();
        }
        let st = match &f.data {
            SourceData::Yuv420 { y, u, v, y_stride, c_stride, matrix, range, transfer } => {
                let (cw, ch) = (f.width.div_ceil(2), f.height.div_ceil(2));
                let r8 = wgpu::TextureFormat::R8Unorm;
                let (ty, vy) = self.plane(f.width, f.height, r8, y, *y_stride);
                let (tu, vu) = self.plane(cw, ch, r8, u, *c_stride);
                let (tv, vv) = self.plane(cw, ch, r8, v, *c_stride);
                SourceTex {
                    planes: [vy, vu, vv],
                    owned: vec![(r8, ty), (r8, tu), (r8, tv)],
                    last_frame: frame_no,
                    width: f.width,
                    height: f.height,
                    kind: 0,
                    matrix: *matrix,
                    range: *range,
                    transfer: *transfer,
                    bytes: f.byte_size(),
                }
            }
            SourceData::Rgba8 { data } => {
                let fmt = wgpu::TextureFormat::Rgba8UnormSrgb;
                let (t, v) = self.plane(f.width, f.height, fmt, data, f.width * 4);
                SourceTex {
                    planes: [v.clone(), v.clone(), v],
                    owned: vec![(fmt, t)],
                    last_frame: frame_no,
                    width: f.width,
                    height: f.height,
                    kind: 2,
                    matrix: YuvMatrix::Bt709,
                    range: ColorRange::Full,
                    transfer: Transfer::Srgb,
                    bytes: f.byte_size(),
                }
            }
        };
        self.source_bytes += st.bytes;
        self.sources.put(f.key, st.clone());
        // Evict least-recently-used entries not touched in this frame.
        while self.source_bytes > self.source_budget {
            let Some((_, oldest)) = self.sources.peek_lru() else { break };
            if oldest.last_frame == frame_no {
                break;
            }
            if let Some((_, old)) = self.sources.pop_lru() {
                self.source_bytes -= old.bytes;
                for (fmt, t) in old.owned {
                    let sz = t.size();
                    let pool = self.recycle.entry((sz.width, sz.height, fmt)).or_default();
                    if pool.len() < 8 {
                        pool.push(t);
                    }
                }
            }
        }
        st
    }

    fn lut_view(&mut self, id: &str, provider: &dyn FrameProvider) -> Option<wgpu::TextureView> {
        if let Some(v) = self.luts.get(id) {
            return Some(v.clone());
        }
        let lut: Arc<Lut3d> = provider.lut(id)?;
        let n = lut.size;
        let mut data: Vec<u16> = Vec::with_capacity(lut.data.len() * 4);
        for c in &lut.data {
            for v in [c[0], c[1], c[2], 1.0] {
                data.push(half::f16::from_f32(v).to_bits());
            }
        }
        let t = self.ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("lut"),
            size: wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &t,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(n * 8), rows_per_image: Some(n) },
            wgpu::Extent3d { width: n, height: n, depth_or_array_layers: n },
        );
        let v = t.create_view(&Default::default());
        self.luts.insert(id.to_owned(), v.clone());
        Some(v)
    }

    /// Bakes curves into a 256x2 lookup texture: R, G, B, luma, then the shifts
    /// of hue, saturation and lightness by hue.
    fn curves_view(&mut self, c: &cl_model::Curves) -> wgpu::TextureView {
        use std::hash::{Hash, Hasher};
        let mut h = std::collections::hash_map::DefaultHasher::new();
        for l in [&c.luma, &c.r, &c.g, &c.b, &c.hue_hue, &c.hue_sat, &c.hue_luma] {
            l.len().hash(&mut h);
            for p in l {
                (p.x.to_bits(), p.y.to_bits()).hash(&mut h);
            }
        }
        let key = h.finish();
        let frame = self.frame_no;
        if let Some((v, used)) = self.curves.get_mut(&key) {
            *used = frame;
            return v.clone();
        }
        // Dragging a point makes a new one per frame.
        if self.curves.len() >= 64 {
            self.curves.retain(|_, (_, used)| *used + 8 > frame);
        }
        /// Curves over hue meet themselves at the ends.
        fn around(points: &[cl_core::Vec2]) -> [f32; 256] {
            if points.is_empty() {
                return [0.5; 256];
            }
            let mut p: Vec<(f64, f64)> = Vec::with_capacity(points.len() * 3);
            for turn in [-1.0, 0.0, 1.0] {
                p.extend(points.iter().map(|v| (f64::from(v.x) + turn, f64::from(v.y))));
            }
            p.sort_by(|a, b| a.0.total_cmp(&b.0));
            sample(&p)
        }
        fn curve(points: &[cl_core::Vec2]) -> [f32; 256] {
            let mut pts: Vec<(f32, f32)> = points.iter().map(|p| (p.x.clamp(0.0, 1.0), p.y.clamp(0.0, 1.0))).collect();
            if pts.is_empty() {
                pts = vec![(0.0, 0.0), (1.0, 1.0)];
            }
            pts.sort_by(|a, b| a.0.total_cmp(&b.0));
            if pts[0].0 > 0.0 {
                pts.insert(0, (0.0, pts[0].1.min(0.0)));
            }
            if pts.last().is_some_and(|p| p.0 < 1.0) {
                pts.push((1.0, 1.0));
            }
            sample(&pts.iter().map(|p| (f64::from(p.0), f64::from(p.1))).collect::<Vec<_>>())
        }
        fn sample(pts: &[(f64, f64)]) -> [f32; 256] {
            let xs: Vec<f64> = pts.iter().map(|p| p.0).collect();
            let ys: Vec<f64> = pts.iter().map(|p| p.1).collect();
            let n = xs.len();
            let mut d = vec![0.0; n.saturating_sub(1)];
            for i in 0..n - 1 {
                d[i] = (ys[i + 1] - ys[i]) / (xs[i + 1] - xs[i]).max(1e-9);
            }
            let mut m = vec![0.0; n];
            m[0] = d.first().copied().unwrap_or(0.0);
            m[n - 1] = d.last().copied().unwrap_or(0.0);
            for i in 1..n - 1 {
                m[i] = if d[i - 1] * d[i] <= 0.0 { 0.0 } else { f64::midpoint(d[i - 1], d[i]) };
            }
            let mut out = [0f32; 256];
            for (k, o) in out.iter_mut().enumerate() {
                let x = k as f64 / 255.0;
                let i = xs.partition_point(|v| *v <= x).saturating_sub(1).min(n - 2);
                let h = (xs[i + 1] - xs[i]).max(1e-9);
                let t = ((x - xs[i]) / h).clamp(0.0, 1.0);
                let (t2, t3) = (t * t, t * t * t);
                let v = (2.0 * t3 - 3.0 * t2 + 1.0) * ys[i]
                    + (t3 - 2.0 * t2 + t) * h * m[i]
                    + (-2.0 * t3 + 3.0 * t2) * ys[i + 1]
                    + (t3 - t2) * h * m[i + 1];
                *o = v.clamp(0.0, 1.0) as f32;
            }
            out
        }
        let (r, g, b, l) = (curve(&c.r), curve(&c.g), curve(&c.b), curve(&c.luma));
        let (hh, hs, hl) = (around(&c.hue_hue), around(&c.hue_sat), around(&c.hue_luma));
        let one = [1.0f32; 256];
        let mut data: Vec<u16> = Vec::with_capacity(2048);
        for row in [[&r, &g, &b, &l], [&hh, &hs, &hl, &one]] {
            for i in 0..256 {
                data.extend(row.iter().map(|c| half::f16::from_f32(c[i]).to_bits()));
            }
        }
        let texture = self.ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("curves"),
            size: wgpu::Extent3d { width: 256, height: 2, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        self.ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&data),
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(2048), rows_per_image: Some(2) },
            wgpu::Extent3d { width: 256, height: 2, depth_or_array_layers: 1 },
        );
        let v = texture.create_view(&Default::default());
        self.curves.insert(key, (v.clone(), frame));
        v
    }

    // ---------------------------------------------------------------- passes

    #[allow(clippy::too_many_arguments)]
    fn prep_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &SourceTex,
        dst: &Tex,
        crop: &Crop,
        rot90: u8,
        flip: (bool, bool),
        adjust: Option<&EvalAdjust>,
        lut: Option<(&str, f32)>,
        chroma: Option<&cl_model::ChromaKey>,
        provider: &dyn FrameProvider,
        misc: [f32; 4],
    ) -> Result<(), RenderError> {
        let rows = yuv_matrix_rows(src.matrix, src.range);
        let mut u = PrepUniform {
            src_size: [src.width as f32, src.height as f32],
            dst_size: [dst.width as f32, dst.height as f32],
            crop: [crop.rect.x, crop.rect.y, crop.rect.w.max(1e-4), crop.rect.h.max(1e-4)],
            kind: src.kind,
            rot90: u32::from(rot90 % 4),
            flip: u32::from(flip.0) | (u32::from(flip.1) << 1),
            flags: 0,
            yuv_r: rows[0],
            yuv_g: rows[1],
            yuv_b: rows[2],
            transfer: match src.transfer {
                Transfer::Pq => 1,
                Transfer::Hlg => 2,
                Transfer::Linear => 3,
                _ => 0,
            },
            taps: 1,
            straighten: crop.rotation.to_radians(),
            _p1: 0,
            chroma: [0.0; 4],
            chroma2: [0.0; 4],
            adj: [[0.0; 4]; 4],
            hsl: [[0.0; 4]; 8],
            lift: [0.0; 4],
            gamma: [0.0; 4],
            gain: [0.0; 4],
            offset: [0.0; 4],
            misc,
        };
        let scale_x = (src.width as f32 * crop.rect.w) / dst.width.max(1) as f32;
        if scale_x > 2.0 {
            u.taps = 4;
        }
        let mut lut_view = self.dummy3d.clone();
        let mut curves_view = self.no_curves.clone();
        if let Some(a) = adjust {
            let basic = [
                a.temperature,
                a.tint,
                a.saturation,
                a.exposure,
                a.contrast,
                a.highlights,
                a.shadows,
                a.whites,
                a.blacks,
                a.brilliance,
                a.sharpen,
                a.clarity,
                a.vignette,
                a.fade,
                a.grain,
            ];
            if basic.iter().any(|v| *v != 0.0) {
                u.flags |= F_ADJUST;
            }
            u.adj = [
                [a.temperature, a.tint, a.saturation, a.exposure],
                [a.contrast, a.highlights, a.shadows, a.whites],
                [a.blacks, a.brilliance, a.sharpen, a.clarity],
                [a.vignette, a.fade, a.grain, 0.0],
            ];
            if a.hsl.iter().any(|h| h.hue != 0.0 || h.saturation != 0.0 || h.lightness != 0.0) {
                u.flags |= F_HSL;
                for (i, h) in a.hsl.iter().enumerate() {
                    u.hsl[i] = [h.hue, h.saturation, h.lightness, 0.0];
                }
            }
            let c = &a.curves;
            if !c.is_identity() {
                curves_view = self.curves_view(c);
                if [&c.luma, &c.r, &c.g, &c.b].iter().any(|l| !l.is_empty()) {
                    u.flags |= F_CURVES;
                }
                if [&c.hue_hue, &c.hue_sat, &c.hue_luma].iter().any(|l| !l.is_empty()) {
                    u.flags |= F_HUE;
                }
            }
            let w = &a.wheels;
            if *w != cl_model::ColorWheels::default() {
                u.flags |= F_WHEELS;
                u.lift = [w.lift.x, w.lift.y, w.lift.luma, 0.0];
                u.gamma = [w.gamma.x, w.gamma.y, w.gamma.luma, 0.0];
                u.gain = [w.gain.x, w.gain.y, w.gain.luma, 0.0];
                u.offset = [w.offset.x, w.offset.y, w.offset.luma, 0.0];
            }
        }
        let lut = lut.or_else(|| adjust.and_then(|a| a.lut.as_ref().map(|l| (l.filter_id.as_str(), l.intensity))));
        if let Some((id, intensity)) = lut
            && intensity > 0.0
            && let Some(v) = self.lut_view(id, provider)
        {
            u.flags |= F_LUT;
            u.adj[3][3] = intensity;
            lut_view = v;
        }
        if let Some(c) = chroma {
            u.flags |= F_CHROMA;
            let k = c.color;
            let (kr, kg, kb) = (k.r, k.g, k.b);
            let cb = -0.1146 * kr - 0.3854 * kg + 0.5 * kb;
            let cr = 0.5 * kr - 0.4542 * kg - 0.0458 * kb;
            u.chroma = [cb, cr, c.intensity / 100.0 * 0.45, (c.edge_feather / 100.0 * 0.2).max(0.002)];
            u.chroma2 = [c.shadow / 100.0, c.spill / 100.0, 0.0, 0.0];
            if c.view_matte {
                u.flags |= F_MATTE;
            }
        }
        let off = self.arena.push(&u)?;
        let bg = self.bind_group(
            &self.pipes.bgl_prep,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.planes[0]) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&src.planes[1]) },
                wgpu::BindGroupEntry { binding: 2, resource: wgpu::BindingResource::TextureView(&src.planes[2]) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 4, resource: self.arena.binding(off) },
                wgpu::BindGroupEntry { binding: 5, resource: wgpu::BindingResource::TextureView(&lut_view) },
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&curves_view) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(&self.pipes.prep);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    /// Draws `src` as a quad with `at` (pixels of `dst`).
    fn xform_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        dst: &Tex,
        at: Quad,
        opacity: f32,
        clear: bool,
        additive: bool,
    ) -> Result<(), RenderError> {
        let u = XformUniform {
            center: at.center,
            half_size: at.half,
            out_size: [dst.width as f32, dst.height as f32],
            rotation: at.rotation,
            opacity,
            corners: at.corners,
        };
        let off = self.arena.push(&u)?;
        let bg = self.bind_group(
            &self.pipes.bgl_xform,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, clear.then_some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(if additive { &self.pipes.xform_add } else { &self.pipes.xform_over });
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..6, 0..1);
        Ok(())
    }

    /// One full-screen pass over `src` with its own uniforms.
    fn simple_pass<U: bytemuck::Pod>(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        pipe: &wgpu::RenderPipeline,
        src: &wgpu::TextureView,
        dst: &Tex,
        u: &U,
    ) -> Result<(), RenderError> {
        let off = self.arena.push(u)?;
        let bg = self.bind_group(
            &self.pipes.bgl_blur,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(src) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(pipe);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    /// Cuts `src` by `masks`, or combines it with `base` as `op` says.
    fn mask_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        base: Option<&Tex>,
        masks: &[&EvalMask],
        op: MaskOp,
    ) -> Result<Tex, RenderError> {
        let dst = self.pool.acquire(&self.ctx.device, src.width, src.height, WORK_FORMAT);
        let mut u: MaskUniform = bytemuck::Zeroable::zeroed();
        u.size = [src.width as f32, src.height as f32];
        u.op = op as u32;
        let mut used = 0usize;
        for (i, m) in masks.iter().take(MAX_MASKS).enumerate() {
            let n = m.points.len().min(MASK_POINTS - used);
            for (d, p) in u.points[used..used + n].iter_mut().zip(&m.points) {
                *d = [p.x, p.y];
            }
            let mode = match m.mode {
                MaskMode::Add => 0,
                MaskMode::Subtract => 1,
                MaskMode::Intersect => 2,
            };
            u.shapes[i] = MaskShapeUniform {
                place: [m.center.x, m.center.y, m.size.x, m.size.y],
                form: [m.rotation.to_radians(), m.feather, m.roundness, m.expand],
                info: [m.shape.index(), u32::from(m.invert), mode, used as u32 | (n as u32) << 16],
            };
            used += n;
            u.count += 1;
        }
        let off = self.arena.push(&u)?;
        let base = base.map_or(&src.view, |t| &t.view);
        let bg = self.bind_group(
            &self.pipes.bgl_fx,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(base) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(&self.pipes.mask);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        drop(rp);
        Ok(dst)
    }

    /// Draws a shape of `size` pixels plus its outline.
    fn shape_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        s: &ShapeSource,
        dst: &Tex,
        stroke: f32,
        pad: f32,
    ) -> Result<(), RenderError> {
        let (w, h) = (dst.width as f32, dst.height as f32);
        let mut u: ShapeUniform = bytemuck::Zeroable::zeroed();
        u.size = [w, h];
        u.inside = [(w - 2.0 * pad).max(1.0), (h - 2.0 * pad).max(1.0)];
        u.kind = s.shape.index();
        u.points = s.points.clamp(3, 64);
        u.corner = s.corner;
        u.inner = s.inner;
        u.stroke = stroke;
        u.stroke_color = rgba(s.stroke.color, 1.0);
        match &s.fill {
            None => {}
            Some(Fill::Solid { color }) => {
                u.fill = 1;
                u.colors[0] = rgba(*color, 1.0);
            }
            Some(Fill::Gradient { stops, angle, radial }) => {
                u.fill = if *radial { 3 } else { 2 };
                u.angle = angle.to_radians();
                let mut stops = stops.clone();
                stops.sort_by(|a, b| a.pos.total_cmp(&b.pos));
                stops.truncate(8);
                u.stops = stops.len() as u32;
                for (i, s) in stops.iter().enumerate() {
                    u.colors[i] = rgba(s.color, 1.0);
                    u.places[i] = s.pos;
                }
            }
        }
        let src = self.no_curves.clone();
        let pipe = self.pipes.shape.clone();
        self.simple_pass(enc, &pipe, &src, dst, &u)
    }

    /// Tint, outline and shadow around a cut-out picture; `px` is the size of
    /// a reference pixel. Returns the picture and by how much it grew.
    fn look_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        l: &Look,
        px: f32,
    ) -> Result<(Tex, f32), RenderError> {
        let outline = l.outline.map_or(0.0, |o| o.width * px);
        let (mut offset, mut blur) = ([0.0; 2], 0.0);
        if let Some(s) = &l.shadow {
            let (sin, cos) = s.angle.to_radians().sin_cos();
            offset = [cos * s.distance * px, sin * s.distance * px];
            blur = s.blur * px;
        }
        let pad = (outline + 1.0).max(offset[0].abs().max(offset[1].abs()) + blur + outline).ceil().min(1024.0);
        let grow = 2 * pad as u32;
        let dst = self.pool.acquire(
            &self.ctx.device,
            (src.width + grow).min(8192),
            (src.height + grow).min(8192),
            WORK_FORMAT,
        );
        let u = LookUniform {
            size: [dst.width as f32, dst.height as f32],
            pad,
            outline,
            tint: l.tint.map_or([0.0; 4], |t| [t.color.r, t.color.g, t.color.b, t.amount.clamp(0.0, 1.0)]),
            outline_color: l.outline.map_or([0.0; 4], |o| rgba(o.color, 1.0)),
            shadow_color: l.shadow.map_or([0.0; 4], |s| rgba(s.color, s.opacity)),
            shadow_offset: offset,
            shadow_blur: blur,
            _p: 0.0,
        };
        let pipe = self.pipes.look.clone();
        self.simple_pass(enc, &pipe, &src.view, &dst, &u)?;
        Ok((dst, pad))
    }

    fn copy_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        dst: &Tex,
        over: bool,
    ) -> Result<(), RenderError> {
        let off = self.arena.push(&BlurUniform { texel: [0.0; 2], offset: 0.0, _p: 0.0 })?;
        let bg = self.bind_group(
            &self.pipes.bgl_blur,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, if over { None } else { Some(wgpu::Color::TRANSPARENT) });
        rp.set_pipeline(if over { &self.pipes.copy_over } else { &self.pipes.copy_replace });
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    /// Dual-Kawase blur; `strength` 0..1 maps to 1..5 levels. Returns a texture of the input size.
    fn blur(&mut self, enc: &mut wgpu::CommandEncoder, src: &Tex, strength: f32) -> Result<Tex, RenderError> {
        let levels = (1.0 + strength.clamp(0.0, 1.0) * 4.0).round() as u32;
        let mut chain = vec![src.clone()];
        let mut cur = src.clone();
        for _ in 0..levels {
            let (w, h) = ((cur.width / 2).max(1), (cur.height / 2).max(1));
            let dst = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
            self.blur_step(enc, &cur, &dst, true)?;
            chain.push(dst.clone());
            cur = dst;
        }
        for i in (0..levels as usize).rev() {
            let target_size = (chain[i].width, chain[i].height);
            let dst = self.pool.acquire(&self.ctx.device, target_size.0, target_size.1, WORK_FORMAT);
            self.blur_step(enc, &cur, &dst, false)?;
            cur = dst;
        }
        Ok(cur)
    }

    fn blur_step(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        dst: &Tex,
        down: bool,
    ) -> Result<(), RenderError> {
        let u = BlurUniform { texel: [1.0 / src.width as f32, 1.0 / src.height as f32], offset: 1.5, _p: 0.0 };
        let off = self.arena.push(&u)?;
        let bg = self.bind_group(
            &self.pipes.bgl_blur,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(if down { &self.pipes.blur_down } else { &self.pipes.blur_up });
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    fn composite_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        dst: &Tex,
        layer: &Tex,
        out: &Tex,
        mode: BlendMode,
        opacity: f32,
    ) -> Result<(), RenderError> {
        let off = self.arena.push(&CompUniform { mode: mode.index(), opacity, _p: [0.0; 2] })?;
        let bg = self.bind_group(
            &self.pipes.bgl_comp,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&dst.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::TextureView(&layer.view) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
            ],
        );
        let mut rp = Self::pass(enc, &out.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(&self.pipes.comp);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    /// Runs an effect (`to` = None) or transition shader into `dst`.
    #[allow(clippy::too_many_arguments)]
    fn fx_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        id: &str,
        src: &Tex,
        to: Option<&Tex>,
        dst: &Tex,
        e: &EvalEffect,
        seed: f32,
    ) -> Result<bool, RenderError> {
        let Ok(Some(pipe)) = self.fx_pipeline(id) else { return Ok(false) };
        let Some(def) = self.library.get(id) else { return Ok(false) };
        let mut colors = [[1.0f32; 4]; 2];
        for (i, cdef) in def.colors.iter().take(2).enumerate() {
            let c = e.colors.get(&cdef.id).copied().or_else(|| Color::from_hex(&cdef.default)).unwrap_or(Color::WHITE);
            colors[i] = [c.r, c.g, c.b, c.a];
        }
        let params = def.pack_params(&e.params);
        let intensity = e.params.get("intensity").copied().unwrap_or(100.0) / 100.0;
        let u = FxUniform {
            resolution: [dst.width as f32, dst.height as f32],
            time: e.time,
            duration: e.duration,
            progress: e.progress,
            seed,
            intensity,
            aspect: dst.width as f32 / dst.height.max(1) as f32,
            params,
            colors,
        };
        let off = self.arena.push(&u)?;
        let to_view = to.map_or(&src.view, |t| &t.view).clone();
        let bg = self.bind_group(
            &self.pipes.bgl_fx,
            &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&src.view) },
                wgpu::BindGroupEntry { binding: 1, resource: wgpu::BindingResource::Sampler(&self.sampler) },
                wgpu::BindGroupEntry { binding: 2, resource: self.arena.binding(off) },
                wgpu::BindGroupEntry { binding: 3, resource: wgpu::BindingResource::TextureView(&to_view) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(&pipe);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(true)
    }

    // ---------------------------------------------------------------- layers

    fn source_for(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        l: &VisualLayer,
        ctx: &FrameCtx<'_>,
    ) -> Result<Option<(SourceTex, f32, f32)>, RenderError> {
        let k = ctx.k();
        let s = l.transform.scale.x.abs().max(l.transform.scale.y.abs()).max(0.01);
        match &l.source {
            LayerSource::Media { .. } => {
                let Some((req, bw, bh)) = media_request(l, ctx.provider, ctx.canvas_w, ctx.canvas_h, k) else {
                    return Ok(None);
                };
                let _ = s;
                let Some(frame) = ctx.provider.video_frame(&req) else { return Ok(None) };
                let st = self.upload_source(&frame);
                Ok(Some((st, bw, bh)))
            }
            LayerSource::Sticker { sticker_id, media, time } => {
                let frame = match media {
                    Some(m) => ctx.provider.video_frame(&FrameRequest {
                        media: *m,
                        kind: MediaKind::Image,
                        time: *time,
                        max_width: 2048,
                        max_height: 2048,
                        smooth: false,
                    }),
                    None => ctx.provider.sticker(sticker_id, *time, 1024),
                };
                if let Some(frame) = frame {
                    let st = self.upload_source(&frame);
                    // Stickers: base size = 40% of the canvas short side.
                    let short = ctx.canvas_w.min(ctx.canvas_h) * 0.4;
                    let (bw, bh) = fit_base_size(st.width as f32, st.height as f32, &l.crop, l.rotate90, short, short);
                    return Ok(Some((st, bw, bh)));
                }
                // The file of an imported sticker is gone.
                if media.is_some() || sticker_id.starts_with("sticker:") {
                    return Ok(None);
                }
                // Built-in emoji/symbol stickers render as crisp full-color text glyphs,
                // fitted into the same 40%-of-short-side base box as image stickers.
                let glyph = text::glyph_sticker(sticker_id.trim_start_matches("builtin:"));
                let Some((st, _, _)) = self.text_source(&glyph, s, ctx) else {
                    return Ok(None);
                };
                let short = ctx.canvas_w.min(ctx.canvas_h) * 0.4;
                let (bw, bh) = fit_base_size(st.width as f32, st.height as f32, &l.crop, l.rotate90, short, short);
                Ok(Some((st, bw, bh)))
            }
            LayerSource::Text(text) => {
                let src = self.text_source(text, s, ctx);
                // A quarter turn swaps the sides, as `fit_base_size` does for pictures.
                Ok(src.map(|(st, w, h)| if l.rotate90 % 2 == 1 { (st, h, w) } else { (st, w, h) }))
            }
            LayerSource::Shape(shape) => {
                let background = shape.shape == ShapeKind::Background;
                let ref_k = ctx.ref_k();
                let stroke = if shape.stroke.enabled && !background { shape.stroke.width * ref_k } else { 0.0 };
                let pad = if background { 0.0 } else { stroke * 0.5 + 1.0 / (k * s) };
                let (bw, bh) = if background {
                    (ctx.canvas_w, ctx.canvas_h)
                } else {
                    (shape.size.x.max(1.0) * ref_k + 2.0 * pad, shape.size.y.max(1.0) * ref_k + 2.0 * pad)
                };
                let z = (k * s).min(4096.0 / bw.max(bh));
                let (w, h) = (((bw * z).round() as u32).max(2), ((bh * z).round() as u32).max(2));
                let target = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
                self.shape_pass(enc, shape, &target, stroke * z, pad * z)?;
                let turned = l.rotate90 % 2 == 1;
                Ok(Some((SourceTex::drawn(&target), if turned { bh } else { bw }, if turned { bw } else { bh })))
            }
            LayerSource::Compound { layers, .. } => {
                let z = compound_scale(l).min(4096.0 / ctx.out_w.max(ctx.out_h));
                let ctx = &FrameCtx { out_w: (ctx.out_w * z).round(), out_h: (ctx.out_h * z).round(), ..*ctx };
                let (w, h) = ((ctx.out_w as u32).max(1), (ctx.out_h as u32).max(1));
                let target = self.render_layers(enc, layers, w, h, None, ctx)?;
                Ok(Some((SourceTex::drawn(&target), ctx.canvas_w, ctx.canvas_h)))
            }
        }
    }

    fn text_source(
        &mut self,
        source: &cl_model::TextSource,
        s: f32,
        ctx: &FrameCtx<'_>,
    ) -> Option<(SourceTex, f32, f32)> {
        let input = text::TextInput::of(source, (ctx.canvas_w, ctx.canvas_h));
        // Styles are authored for a 1080p (short side) canvas.
        let ref_k = input.ref_k();
        let want = text::quantize_scale(ref_k * ctx.k() * s);
        let key = text::raster_key(&input, want, &source.anim);
        let (st, sc) = if let Some(st) = self.sources.get_mut(&key) {
            st.last_frame = self.frame_no;
            let sc = self.text_scales.get(&key).copied().unwrap_or(want);
            (st.clone(), sc)
        } else {
            // Text that draws nothing (e.g. empty) is skipped.
            let r = text::rasterize(&input, want, &source.anim)?;
            if (r.scale - want).abs() > 1e-4 {
                self.text_scales.insert(key, r.scale);
            }
            let frame = SourceFrame { key, width: r.width, height: r.height, data: SourceData::Rgba8 { data: r.rgba } };
            (self.upload_source(&frame), r.scale)
        };
        // One reference pixel = ref_k canvas pixels; the raster has `sc` pixels per reference pixel.
        Some((st.clone(), st.width as f32 * ref_k / sc, st.height as f32 * ref_k / sc))
    }

    /// Applies a stabilizing correction: the picture is shifted, rotated and
    /// zoomed about its center into a texture of the same size.
    fn stabilize(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        x: crate::provider::StabXform,
        flip_h: bool,
        flip_v: bool,
    ) -> Result<Tex, RenderError> {
        let (w, h) = (src.width as f32, src.height as f32);
        // The correction is measured on the unflipped source.
        let sx = if flip_h { -1.0 } else { 1.0 };
        let sy = if flip_v { -1.0 } else { 1.0 };
        // Both the correction and `xform_pass` are clockwise-positive on
        // screen (image coordinates, y down); a single flip mirrors it.
        let rot = if flip_h == flip_v { x.rotation } else { -x.rotation };
        let z = x.zoom.clamp(0.5, 3.0);
        let dst = self.pool.acquire(&self.ctx.device, src.width, src.height, WORK_FORMAT);
        let center = [w * 0.5 + sx * x.dx * w * z, h * 0.5 + sy * x.dy * h * z];
        let at = Quad { center, half: [w * 0.5 * z, h * 0.5 * z], rotation: rot, corners: NO_PIN };
        self.xform_pass(enc, src, &dst, at, 1.0, true, false)?;
        Ok(dst)
    }

    /// The frame after the shown one and its share, for clips that blend frames.
    fn next_source(&mut self, l: &VisualLayer, ctx: &FrameCtx<'_>) -> Option<(SourceTex, f32)> {
        if !matches!(l.source, LayerSource::Media { frame_blend: true, .. }) {
            return None;
        }
        let (req, ..) = media_request(l, ctx.provider, ctx.canvas_w, ctx.canvas_h, ctx.k())?;
        let (time, share) = ctx.provider.next_frame(&req).filter(|(_, s)| *s > 0.004)?;
        let frame = ctx.provider.video_frame(&FrameRequest { time, ..req })?;
        Some((self.upload_source(&frame), share))
    }

    /// Prepares a visual layer into a clip texture (with effects applied).
    fn prepare_layer(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        l: &VisualLayer,
        ctx: &FrameCtx<'_>,
    ) -> Result<Option<Prepared>, RenderError> {
        let Some((src, base_w, base_h)) = self.source_for(enc, l, ctx)? else { return Ok(None) };
        let k = ctx.k();
        let s = l.transform.scale.x.abs().max(l.transform.scale.y.abs()).max(0.01);
        let crop = if matches!(l.source, LayerSource::Text(_)) { Crop::default() } else { l.crop.clone() };
        let disp_w = src.width as f32 * crop.rect.w;
        let disp_h = src.height as f32 * crop.rect.h;
        let (disp_w, disp_h) = if l.rotate90 % 2 == 1 { (disp_h, disp_w) } else { (disp_w, disp_h) };
        let need = (base_w * s * k).max(1.0);
        let ratio = (need / disp_w.max(1.0)).min(1.0);
        let pw = ((disp_w * ratio).round() as u32).clamp(1, 8192);
        let ph = ((disp_h * ratio).round() as u32).clamp(1, 8192);
        let clip = self.pool.acquire(&self.ctx.device, pw, ph, WORK_FORMAT);
        let lut = l.filter.as_ref().map(|f| (f.filter_id.as_str(), f.intensity));
        let masks = |t: MaskTarget| l.masks.iter().filter(|m| m.target == t).collect::<Vec<&EvalMask>>();
        let color_masks = masks(MaskTarget::Color);
        let limited = !color_masks.is_empty() && (l.adjust.is_some() || lut.is_some());
        let next = self.next_source(l, ctx);
        // The picture with or without its colour changes.
        let mut draw = |me: &mut Self, dst: &Tex, graded: bool| {
            let (adjust, lut) = if graded { (l.adjust.as_ref(), lut) } else { (None, None) };
            let seed = [l.time_in_clip, l.time_in_clip * 0.37, 0.0, 0.0];
            let flip = (l.flip_h, l.flip_v);
            let mut pass = |me: &mut Self, src: &SourceTex, dst: &Tex| {
                me.prep_pass(enc, src, dst, &crop, l.rotate90, flip, adjust, lut, l.chroma.as_ref(), ctx.provider, seed)
            };
            pass(me, &src, dst)?;
            if let Some((next, share)) = &next {
                let b = me.pool.acquire(&me.ctx.device, pw, ph, WORK_FORMAT);
                pass(me, next, &b)?;
                me.xform_pass(enc, &b, dst, Quad::whole(dst), *share, false, false)?;
            }
            Ok::<(), RenderError>(())
        };
        draw(self, &clip, true)?;
        let mut cur = clip;
        if limited {
            let plain = self.pool.acquire(&self.ctx.device, pw, ph, WORK_FORMAT);
            draw(self, &plain, false)?;
            cur = self.mask_pass(enc, &cur, Some(&plain), &color_masks, MaskOp::Mix)?;
        }
        let (mut base_w, mut base_h) = (base_w, base_h);
        let cut = masks(MaskTarget::Picture);
        if !cut.is_empty() {
            cur = self.mask_pass(enc, &cur, None, &cut, MaskOp::Cut)?;
        }
        if let Some(look) = &l.look {
            // Texture pixels per canvas pixel.
            let z = cur.width as f32 / base_w.max(1e-3);
            let (t, pad) = self.look_pass(enc, &cur, look, ctx.ref_k() * z)?;
            cur = t;
            base_w += 2.0 * pad / z;
            base_h += 2.0 * pad / z;
        }
        if let Some(req) = &l.stabilize
            && let Some(x) = ctx.provider.stabilization(req)
        {
            cur = self.stabilize(enc, &cur, x, l.flip_h, l.flip_v)?;
        }
        let fx_masks = masks(MaskTarget::Effects);
        let before = (!fx_masks.is_empty() && !l.effects.is_empty()).then(|| cur.clone());
        for (i, e) in l.effects.iter().enumerate() {
            let dst = self.pool.acquire(&self.ctx.device, cur.width, cur.height, WORK_FORMAT);
            if self.fx_pass(enc, &e.effect_id, &cur, None, &dst, e, i as f32 * 7.13)? {
                cur = dst;
            }
        }
        if let Some(before) = before {
            cur = self.mask_pass(enc, &cur, Some(&before), &fx_masks, MaskOp::Mix)?;
        }
        if l.blur > 0.001 {
            cur = self.blur(enc, &cur, l.blur)?;
        }
        Ok(Some(Prepared { tex: cur, base_w, base_h }))
    }

    fn quad(p: &Prepared, t: &LayerTransform, corners: [[f32; 4]; 4], ctx: &FrameCtx<'_>) -> Quad {
        let k = ctx.k();
        Quad {
            center: [ctx.out_w * 0.5 * (1.0 + t.position.x), ctx.out_h * 0.5 * (1.0 + t.position.y)],
            half: [p.base_w * t.scale.x * k * 0.5, p.base_h * t.scale.y * k * 0.5],
            rotation: t.rotation.to_radians(),
            corners,
        }
    }

    /// Draws a layer alone on a canvas of its own, with its matte.
    fn draw_alone(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        l: &VisualLayer,
        ctx: &FrameCtx<'_>,
        opacity: f32,
    ) -> Result<Tex, RenderError> {
        let target = self.pool.acquire(&self.ctx.device, ctx.out_w as u32, ctx.out_h as u32, WORK_FORMAT);
        let prepared = if opacity > 0.0 { self.prepare_layer(enc, l, ctx)? } else { None };
        let Some(p) = prepared else {
            let _ = Self::pass(enc, &target.view, Some(wgpu::Color::TRANSPARENT));
            return Ok(target);
        };
        let corners = l.corners.as_ref().map_or(NO_PIN, pin);
        if l.motion.len() > 1 {
            // Motion blur: average the layer over the shutter interval by
            // accumulating each sampled transform additively (weight 1/n) in
            // the float work format.
            let w = opacity / l.motion.len() as f32;
            for (i, tr) in l.motion.iter().enumerate() {
                self.xform_pass(enc, &p.tex, &target, Self::quad(&p, tr, corners, ctx), w, i == 0, true)?;
            }
        } else {
            self.xform_pass(enc, &p.tex, &target, Self::quad(&p, &l.transform, corners, ctx), opacity, true, false)?;
        }
        let Some(m) = &l.matte else { return Ok(target) };
        let matte = if let Some(m) = &m.layer {
            self.draw_alone(enc, m, ctx, m.opacity)?
        } else {
            let t = self.pool.acquire(&self.ctx.device, target.width, target.height, WORK_FORMAT);
            let _ = Self::pass(enc, &t.view, Some(wgpu::Color::TRANSPARENT));
            t
        };
        let op = match m.mode {
            MatteMode::Alpha => MaskOp::Alpha,
            MatteMode::AlphaInverted => MaskOp::AlphaInverted,
            MatteMode::Luma => MaskOp::Luma,
            MatteMode::LumaInverted => MaskOp::LumaInverted,
        };
        self.mask_pass(enc, &target, Some(&matte), &[], op)
    }

    /// Draws a visual layer onto `acc` (swapping with `alt` for non-normal blends).
    fn draw_visual(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        l: &VisualLayer,
        acc: &mut Tex,
        alt: &mut Tex,
        ctx: &FrameCtx<'_>,
    ) -> Result<(), RenderError> {
        if l.opacity <= 0.0 {
            return Ok(());
        }
        if l.blend == BlendMode::Normal && l.motion.len() <= 1 && l.matte.is_none() {
            let Some(p) = self.prepare_layer(enc, l, ctx)? else { return Ok(()) };
            let corners = l.corners.as_ref().map_or(NO_PIN, pin);
            let at = Self::quad(&p, &l.transform, corners, ctx);
            return self.xform_pass(enc, &p.tex, acc, at, l.opacity, false, false);
        }
        let layer = self.draw_alone(enc, l, ctx, 1.0)?;
        self.composite_pass(enc, acc, &layer, alt, l.blend, l.opacity)?;
        std::mem::swap(acc, alt);
        Ok(())
    }

    fn draw_transition(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        t: &TransitionLayer,
        acc: &mut Tex,
        alt: &mut Tex,
        ctx: &FrameCtx<'_>,
    ) -> Result<(), RenderError> {
        let (w, h) = (acc.width, acc.height);
        let la = self.draw_alone(enc, &t.a, ctx, t.a.opacity)?;
        let lb = self.draw_alone(enc, &t.b, ctx, t.b.opacity)?;
        let out = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        let e = EvalEffect {
            effect_id: t.kind_id.clone(),
            params: t.params.clone(),
            colors: t.colors.clone(),
            time: t.progress,
            duration: 1.0,
            progress: t.progress,
        };
        let ok = self.fx_pass(enc, &t.kind_id, &la, Some(&lb), &out, &e, 3.7)?
            || self.fx_pass(enc, "transition.mix", &la, Some(&lb), &out, &e, 3.7)?;
        if ok {
            self.copy_pass(enc, &out, acc, true)?;
        } else {
            // Hard cut fallback.
            self.copy_pass(enc, if t.progress < 0.5 { &la } else { &lb }, acc, true)?;
        }
        let _ = alt;
        Ok(())
    }

    fn draw_post(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        post: &PostLayer,
        acc: &mut Tex,
        alt: &mut Tex,
        ctx: &FrameCtx<'_>,
    ) -> Result<(), RenderError> {
        let grade = match &post.kind {
            PostKind::Effect { effect } => {
                if !self.fx_pass(enc, &effect.effect_id, acc, None, alt, effect, 11.0)? {
                    return Ok(());
                }
                None
            }
            PostKind::Filter { filter } => Some((None, Some((filter.filter_id.as_str(), filter.intensity)))),
            PostKind::Adjust { adjust } => Some((Some(&**adjust), None)),
        };
        if let Some((adjust, lut)) = grade {
            let src = SourceTex::drawn(acc);
            let crop = Crop::default();
            self.prep_pass(enc, &src, alt, &crop, 0, (false, false), adjust, lut, None, ctx.provider, [0.0; 4])?;
        }
        if let Some(m) = &post.mask {
            *acc = self.mask_pass(enc, alt, Some(acc), &[m], MaskOp::Mix)?;
        } else {
            std::mem::swap(acc, alt);
        }
        Ok(())
    }

    /// Covers `acc` with a picture or gradient behind all layers.
    fn draw_background(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        fill: &CanvasFill,
        layers: &[Layer],
        acc: &Tex,
        ctx: &FrameCtx<'_>,
    ) -> Result<(), RenderError> {
        let (w, h) = (acc.width, acc.height);
        let cover = |p: &Prepared| {
            let fill = (ctx.canvas_w / p.base_w.max(1.0)).max(ctx.canvas_h / p.base_h.max(1.0));
            let k = ctx.k();
            Quad {
                center: [w as f32 * 0.5, h as f32 * 0.5],
                half: [p.base_w * fill * k * 0.5, p.base_h * fill * k * 0.5],
                rotation: 0.0,
                corners: NO_PIN,
            }
        };
        match fill {
            CanvasFill::Color { .. } => {}
            CanvasFill::Blur { amount } => {
                // Blurred, canvas-filling copy of the bottom visual layer.
                let bottom = layers.iter().find_map(|l| match l {
                    Layer::Visual(l) => Some(l),
                    Layer::Transition(t) => Some(if t.progress < 0.5 { &*t.a } else { &*t.b }),
                    Layer::Post(_) => None,
                });
                if let Some(bottom) = bottom
                    && let Some(p) = self.prepare_layer(enc, bottom, ctx)?
                {
                    let tmp = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
                    self.xform_pass(enc, &p.tex, &tmp, cover(&p), 1.0, true, false)?;
                    let blurred = self.blur(enc, &tmp, f32::from(*amount).clamp(1.0, 4.0) / 4.0)?;
                    self.copy_pass(enc, &blurred, acc, true)?;
                }
            }
            CanvasFill::Image { media } => {
                let req = FrameRequest {
                    media: *media,
                    kind: MediaKind::Image,
                    time: Time::ZERO,
                    max_width: w.max(h) * 2,
                    max_height: w.max(h) * 2,
                    smooth: false,
                };
                let Some(frame) = ctx.provider.video_frame(&req) else { return Ok(()) };
                let st = self.upload_source(&frame);
                let tex = self.pool.acquire(&self.ctx.device, st.width, st.height, WORK_FORMAT);
                let crop = Crop::default();
                self.prep_pass(enc, &st, &tex, &crop, 0, (false, false), None, None, None, ctx.provider, [0.0; 4])?;
                let p = Prepared { base_w: st.width as f32, base_h: st.height as f32, tex };
                self.xform_pass(enc, &p.tex, acc, cover(&p), 1.0, false, false)?;
            }
            CanvasFill::Gradient { from, to, angle } => {
                let stops = vec![GradientStop { pos: 0.0, color: *from }, GradientStop { pos: 1.0, color: *to }];
                let shape = ShapeSource {
                    shape: ShapeKind::Background,
                    size: cl_core::Vec2::ONE,
                    fill: Some(Fill::Gradient { stops, angle: *angle, radial: false }),
                    stroke: StrokeStyle::default(),
                    corner: 0.0,
                    points: 3,
                    inner: 0.0,
                };
                self.shape_pass(enc, &shape, acc, 0.0, 0.0)?;
            }
        }
        Ok(())
    }

    /// Renders `layers` into a fresh target. `bg` = Some(color) clears opaque.
    fn render_layers(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        layers: &[Layer],
        w: u32,
        h: u32,
        bg: Option<&CanvasFill>,
        ctx: &FrameCtx<'_>,
    ) -> Result<Tex, RenderError> {
        let mut acc = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        let mut alt = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        let clear = match bg {
            // A see-through canvas: exports with transparency, colour sampling.
            Some(CanvasFill::Color { color }) if *color == Color::TRANSPARENT => wgpu::Color::TRANSPARENT,
            Some(CanvasFill::Color { color }) => color_premul(&Color { a: 1.0, ..*color }),
            Some(_) => wgpu::Color::BLACK,
            None => wgpu::Color::TRANSPARENT,
        };
        {
            let _rp = Self::pass(enc, &acc.view, Some(clear));
        }
        if let Some(fill) = bg {
            self.draw_background(enc, fill, layers, &acc, ctx)?;
        }
        for layer in layers {
            match layer {
                Layer::Visual(l) => self.draw_visual(enc, l, &mut acc, &mut alt, ctx)?,
                Layer::Post(p) => self.draw_post(enc, p, &mut acc, &mut alt, ctx)?,
                Layer::Transition(t) => self.draw_transition(enc, t, &mut acc, &mut alt, ctx)?,
            }
        }
        Ok(acc)
    }

    /// Renders a frame. The returned texture stays valid until the next render.
    pub fn render(
        &mut self,
        frame: &FrameEval,
        provider: &dyn FrameProvider,
        opts: RenderOptions,
    ) -> Result<Tex, RenderError> {
        self.pool.release_all();
        self.arena.data.clear();
        self.frame_no += 1;
        let w = ((opts.width as f32 * opts.quality.factor()).round() as u32).clamp(16, 8192);
        let h = ((opts.height as f32 * opts.quality.factor()).round() as u32).clamp(16, 8192);
        let ctx = FrameCtx {
            out_w: w as f32,
            out_h: h as f32,
            canvas_w: frame.width as f32,
            canvas_h: frame.height as f32,
            provider,
            quality: opts.quality,
        };
        let mut enc = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let out = self.render_layers(&mut enc, &frame.layers, w, h, Some(&frame.background), &ctx)?;
        let _ = ctx.quality;
        self.ctx.queue.write_buffer(&self.arena.buffer, 0, &self.arena.data);
        self.ctx.queue.submit([enc.finish()]);
        self.pool.trim();
        Ok(out)
    }

    fn ensure_out_buf(&mut self, size: u64) -> wgpu::Buffer {
        if let Some(b) = &self.out_buf
            && b.size() >= size
        {
            return b.clone();
        }
        let b = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("convert out"),
            size: size.next_multiple_of(4),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        self.out_buf = Some(b.clone());
        b
    }

    fn staging_buf(&mut self, size: u64) -> wgpu::Buffer {
        const RING: usize = 3;
        let size = size.next_multiple_of(wgpu::MAP_ALIGNMENT);
        if self.staging.len() < RING {
            let b = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("staging"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.staging.push(b.clone());
            return b;
        }
        let i = self.staging_next % RING;
        self.staging_next += 1;
        if self.staging[i].size() < size {
            self.staging[i] = self.ctx.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("staging"),
                size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        self.staging[i].clone()
    }

    fn encode_convert(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        tex: &Tex,
        format: ReadFormat,
    ) -> (wgpu::Buffer, u64, u64) {
        let (w, h) = (tex.width, tex.height);
        let (y_stride, c_stride, y_size, c_size, total) = I420Frame::layout(w, h);
        let size = match format {
            ReadFormat::I420 => total as u64,
            ReadFormat::Rgba8 => u64::from(w) * u64::from(h) * 4,
            ReadFormat::Rgba16 => u64::from(w) * u64::from(h) * 8,
        };
        let out = self.ensure_out_buf(size);
        let staging = self.staging_buf(size);
        let u = ConvUniform {
            width: w,
            height: h,
            y_stride,
            c_stride,
            u_offset: y_size as u32,
            v_offset: (y_size + c_size) as u32,
            bg: 0,
            _p: 0,
        };
        // Dedicated uniform buffer avoids overwriting `self.arena.buffer` while
        // the preceding render pass is still reading from it.
        self.ctx.queue.write_buffer(&self.conv_buf, 0, bytemuck::bytes_of(&u));
        let bg = self.ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &self.pipes.bgl_conv,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&tex.view) },
                wgpu::BindGroupEntry { binding: 1, resource: out.as_entire_binding() },
                wgpu::BindGroupEntry { binding: 2, resource: self.conv_buf.as_entire_binding() },
            ],
        });
        {
            let mut cp = enc.begin_compute_pass(&Default::default());
            cp.set_bind_group(0, &bg, &[]);
            if format == ReadFormat::I420 {
                cp.set_pipeline(&self.pipes.conv_i420);
                cp.dispatch_workgroups((y_stride / 8).div_ceil(8), h.div_ceil(2).div_ceil(8), 1);
            } else {
                let deep = format == ReadFormat::Rgba16;
                cp.set_pipeline(if deep { &self.pipes.conv_rgba16 } else { &self.pipes.conv_rgba });
                cp.dispatch_workgroups(w.div_ceil(16), h.div_ceil(16), 1);
            }
        }
        let copy = size.next_multiple_of(4);
        enc.copy_buffer_to_buffer(&out, 0, &staging, 0, copy);
        (staging, size, copy)
    }

    fn finish_readback(staging: wgpu::Buffer, size: u64, copy: u64, width: u32, height: u32) -> PendingReadback {
        let ready = Arc::new(std::sync::atomic::AtomicU8::new(0));
        let r2 = ready.clone();
        staging.map_async(
            wgpu::MapMode::Read,
            ..copy.next_multiple_of(wgpu::MAP_ALIGNMENT).min(staging.size()),
            move |res| {
                r2.store(if res.is_ok() { 1 } else { 2 }, std::sync::atomic::Ordering::Release);
            },
        );
        PendingReadback { staging, size, ready, unmapped: false, width, height }
    }

    fn convert(&mut self, tex: &Tex, format: ReadFormat) -> PendingReadback {
        let mut enc = self.ctx.device.create_command_encoder(&Default::default());
        let (staging, size, copy) = self.encode_convert(&mut enc, tex, format);
        self.ctx.queue.submit([enc.finish()]);
        Self::finish_readback(staging, size, copy, tex.width, tex.height)
    }

    /// Fused render + I420 conversion + staging copy in a single command encoder
    /// and a single `queue.submit()`, eliminating inter-submit GPU barriers.
    pub fn render_i420(
        &mut self,
        frame: &FrameEval,
        provider: &dyn FrameProvider,
        opts: RenderOptions,
    ) -> Result<I420Frame, RenderError> {
        self.pool.release_all();
        self.arena.data.clear();
        self.frame_no += 1;
        let w = ((opts.width as f32 * opts.quality.factor()).round() as u32).clamp(16, 8192);
        let h = ((opts.height as f32 * opts.quality.factor()).round() as u32).clamp(16, 8192);
        let ctx = FrameCtx {
            out_w: w as f32,
            out_h: h as f32,
            canvas_w: frame.width as f32,
            canvas_h: frame.height as f32,
            provider,
            quality: opts.quality,
        };
        let mut enc = self.ctx.device.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("frame") });
        let out = self.render_layers(&mut enc, &frame.layers, w, h, Some(&frame.background), &ctx)?;
        self.ctx.queue.write_buffer(&self.arena.buffer, 0, &self.arena.data);
        let (staging, size, copy) = self.encode_convert(&mut enc, &out, ReadFormat::I420);
        self.ctx.queue.submit([enc.finish()]);
        self.pool.trim();
        let pending = Self::finish_readback(staging, size, copy, out.width, out.height);
        let data = pending.wait(&self.ctx)?;
        let (y_stride, c_stride, ..) = I420Frame::layout(out.width, out.height);
        Ok(I420Frame { width: out.width, height: out.height, y_stride, c_stride, data })
    }

    /// Starts an asynchronous I420 conversion + readback.
    pub fn read_i420_async(&mut self, tex: &Tex) -> Result<PendingReadback, RenderError> {
        Ok(self.convert(tex, ReadFormat::I420))
    }

    /// Starts an asynchronous conversion + readback in any format.
    pub fn read_async(&mut self, tex: &Tex, format: ReadFormat) -> PendingReadback {
        self.convert(tex, format)
    }

    /// Converts and reads back I420 synchronously.
    pub fn read_i420(&mut self, tex: &Tex) -> Result<I420Frame, RenderError> {
        let p = self.convert(tex, ReadFormat::I420);
        let (w, h) = (p.width, p.height);
        let data = p.wait(&self.ctx)?;
        let (y_stride, c_stride, ..) = I420Frame::layout(w, h);
        Ok(I420Frame { width: w, height: h, y_stride, c_stride, data })
    }

    /// Converts and reads back straight sRGB RGBA8.
    pub fn read_rgba8(&mut self, tex: &Tex) -> Result<Vec<u8>, RenderError> {
        let p = self.convert(tex, ReadFormat::Rgba8);
        p.wait(&self.ctx)
    }

    /// Convenience: evaluate + render + read back RGBA8.
    pub fn render_rgba8(
        &mut self,
        frame: &FrameEval,
        provider: &dyn FrameProvider,
        opts: RenderOptions,
    ) -> Result<(u32, u32, Vec<u8>), RenderError> {
        let t = self.render(frame, provider, opts)?;
        let data = self.read_rgba8(&t)?;
        Ok((t.width, t.height, data))
    }

    /// Clears cached source textures (e.g. after relink).
    pub fn clear_caches(&mut self) {
        self.sources.clear();
        self.text_scales.clear();
        self.recycle.clear();
        self.source_bytes = 0;
        self.luts.clear();
    }

    /// Waits for all submitted GPU work and buffer-map callbacks to complete.
    pub fn wait_idle(&self) {
        let _ = self.ctx.device.poll(wgpu::PollType::wait_indefinitely());
    }

    pub fn shader_kind(&self, id: &str) -> Option<ShaderKind> {
        self.library.get(id).map(|d| d.kind)
    }
}

/// Seconds as f32 for shader time.
pub fn secs(t: Time) -> f32 {
    t.as_secs_f64() as f32
}
