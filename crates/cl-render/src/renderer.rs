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
    EvalAdjust, EvalEffect, FrameEval, Layer, LayerSource, PostKind, TransitionLayer, VisualLayer, fit_base_size,
};
use cl_model::{BlendMode, CanvasFill, Crop, MediaKind};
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
    let LayerSource::Media { media, kind, source_time, .. } = &l.source else { return None };
    let s = l.transform.scale.x.abs().max(l.transform.scale.y.abs()).max(0.01);
    let (sw, sh) = provider.source_size(*media).unwrap_or((canvas_w as u32, canvas_h as u32));
    let (bw, bh) = fit_base_size(sw as f32, sh as f32, &l.crop, l.rotate90, canvas_w, canvas_h);
    let need_w = ((bw * s * k / l.crop.rect.w.max(1e-3)).ceil() as u32).clamp(16, 8192);
    let need_h = ((bh * s * k / l.crop.rect.h.max(1e-3)).ceil() as u32).clamp(16, 8192);
    let (need_w, need_h) = if l.rotate90 % 2 == 1 { (need_h, need_w) } else { (need_w, need_h) };
    Some((
        FrameRequest { media: *media, kind: *kind, time: *source_time, max_width: need_w, max_height: need_h },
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
    let k = w / cw.max(1.0);
    let mut out = Vec::new();
    let mut push = |l: &VisualLayer| {
        if let Some((req, _, _)) = media_request(l, provider, cw, ch, k)
            && req.kind == MediaKind::Video
        {
            out.push((l.clip, req));
        }
    };
    for layer in &frame.layers {
        match layer {
            Layer::Visual(l) => push(l),
            Layer::Transition(t) => {
                push(&t.a);
                push(&t.b);
            }
            Layer::Post(_) => {}
        }
    }
    out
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
    _p0: u32,
    _p1: u32,
    chroma: [f32; 4],
    chroma2: [f32; 4],
    adj: [[f32; 4]; 4],
    hsl: [[f32; 4]; 8],
    lift: [f32; 4],
    gamma: [f32; 4],
    gain: [f32; 4],
    offset: [f32; 4],
    mask0: [f32; 4],
    mask1: [f32; 4],
    mask2: [u32; 4],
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
const F_MASK: u32 = 8;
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
    conv_i420: wgpu::ComputePipeline,
    bgl_fx: wgpu::BindGroupLayout,
    fx_layout: wgpu::PipelineLayout,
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
    pub fn wait(mut self, ctx: &GpuContext) -> Result<Vec<u8>, RenderError> {
        use std::sync::atomic::Ordering;
        while self.ready.load(Ordering::Acquire) == 0 {
            ctx.device.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| RenderError::Resource(e.to_string()))?;
        }
        if self.ready.load(Ordering::Acquire) != 1 {
            return Err(RenderError::Resource("buffer map failed".into()));
        }
        let out = {
            let view = self.staging.get_mapped_range(..self.size).map_err(|e| RenderError::Resource(e.to_string()))?;
            view.to_vec()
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
    source_bytes: usize,
    recycle: HashMap<(u32, u32, wgpu::TextureFormat), Vec<wgpu::Texture>>,
    frame_no: u64,
    source_budget: usize,
    luts: HashMap<String, wgpu::TextureView>,
    dummy3d: wgpu::TextureView,
    curves_tex: wgpu::Texture,
    curves_view: wgpu::TextureView,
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
            conv_rgba: compute("to_rgba8"),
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
        let curves_tex = mk(256, 1, 1, wgpu::TextureDimension::D2, wgpu::TextureFormat::Rgba8Unorm);
        let curves_view = curves_tex.create_view(&Default::default());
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
            source_bytes: 0,
            recycle: HashMap::new(),
            frame_no: 0,
            source_budget: budget,
            luts: HashMap::new(),
            dummy3d,
            curves_tex,
            curves_view,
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

    /// Bakes curves into the 256x1 RGBA (R, G, B, luma) lookup texture.
    fn upload_curves(&self, c: &cl_model::Curves) {
        fn curve(points: &[cl_core::Vec2]) -> [u8; 256] {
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
            let xs: Vec<f64> = pts.iter().map(|p| f64::from(p.0)).collect();
            let ys: Vec<f64> = pts.iter().map(|p| f64::from(p.1)).collect();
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
            let mut out = [0u8; 256];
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
                *o = (v.clamp(0.0, 1.0) * 255.0).round() as u8;
            }
            out
        }
        let (r, g, b, l) = (curve(&c.r), curve(&c.g), curve(&c.b), curve(&c.luma));
        let mut data = vec![0u8; 1024];
        for i in 0..256 {
            data[i * 4] = r[i];
            data[i * 4 + 1] = g[i];
            data[i * 4 + 2] = b[i];
            data[i * 4 + 3] = l[i];
        }
        self.ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.curves_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            &data,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(1024), rows_per_image: Some(1) },
            wgpu::Extent3d { width: 256, height: 1, depth_or_array_layers: 1 },
        );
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
        mask: Option<&cl_model::eval::EvalMask>,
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
            _p0: 0,
            _p1: 0,
            chroma: [0.0; 4],
            chroma2: [0.0; 4],
            adj: [[0.0; 4]; 4],
            hsl: [[0.0; 4]; 8],
            lift: [0.0; 4],
            gamma: [0.0; 4],
            gain: [0.0; 4],
            offset: [0.0; 4],
            mask0: [0.0; 4],
            mask1: [0.0; 4],
            mask2: [0; 4],
            misc,
        };
        let scale_x = (src.width as f32 * crop.rect.w) / dst.width.max(1) as f32;
        if scale_x > 2.0 {
            u.taps = 4;
        }
        let mut lut_view = self.dummy3d.clone();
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
            if !a.curves.is_identity() {
                u.flags |= F_CURVES;
                self.upload_curves(&a.curves);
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
        if let Some(m) = mask {
            u.flags |= F_MASK;
            u.mask0 = [m.center.x, m.center.y, m.size.x, m.size.y];
            u.mask1 = [m.rotation.to_radians(), m.feather, m.roundness, if m.invert { 1.0 } else { 0.0 }];
            u.mask2 = [m.shape.index(), 0, 0, 0];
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
                wgpu::BindGroupEntry { binding: 6, resource: wgpu::BindingResource::TextureView(&self.curves_view) },
            ],
        );
        let mut rp = Self::pass(enc, &dst.view, Some(wgpu::Color::TRANSPARENT));
        rp.set_pipeline(&self.pipes.prep);
        rp.set_bind_group(0, &bg, &[]);
        rp.draw(0..3, 0..1);
        Ok(())
    }

    fn xform_pass(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        dst: &Tex,
        center: [f32; 2],
        half: [f32; 2],
        rot: f32,
        opacity: f32,
        clear: bool,
    ) -> Result<(), RenderError> {
        self.xform_pass_with(enc, src, dst, center, half, rot, opacity, clear, false)
    }

    #[allow(clippy::too_many_arguments)]
    fn xform_pass_with(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        src: &Tex,
        dst: &Tex,
        center: [f32; 2],
        half: [f32; 2],
        rot: f32,
        opacity: f32,
        clear: bool,
        additive: bool,
    ) -> Result<(), RenderError> {
        let u = XformUniform {
            center,
            half_size: half,
            out_size: [dst.width as f32, dst.height as f32],
            rotation: rot,
            opacity,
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
                // Built-in emoji/symbol stickers render as crisp full-color text glyphs,
                // fitted into the same 40%-of-short-side base box as image stickers.
                let style = cl_model::TextStyle { font_size: 320.0, ..Default::default() };
                let Some((st, _, _)) =
                    self.text_source(sticker_id.trim_start_matches("builtin:"), &style, &Default::default(), s, ctx)
                else {
                    return Ok(None);
                };
                let short = ctx.canvas_w.min(ctx.canvas_h) * 0.4;
                let (bw, bh) = fit_base_size(st.width as f32, st.height as f32, &l.crop, l.rotate90, short, short);
                Ok(Some((st, bw, bh)))
            }
            LayerSource::Text { content, style, anim, .. } => Ok(self.text_source(content, style, anim, s, ctx)),
            LayerSource::Compound { layers, .. } => {
                let (w, h) = (ctx.out_w as u32, ctx.out_h as u32);
                let target = self.render_layers(enc, layers, w, h, None, ctx)?;
                let st = SourceTex {
                    planes: [target.view.clone(), target.view.clone(), target.view],
                    width: w,
                    height: h,
                    kind: 1,
                    matrix: YuvMatrix::Bt709,
                    range: ColorRange::Full,
                    transfer: Transfer::Linear,
                    bytes: 0,
                    owned: Vec::new(),
                    last_frame: 0,
                };
                Ok(Some((st, ctx.canvas_w, ctx.canvas_h)))
            }
        }
    }

    fn text_source(
        &mut self,
        content: &str,
        style: &cl_model::TextStyle,
        anim: &cl_model::animations::AnimSample,
        s: f32,
        ctx: &FrameCtx<'_>,
    ) -> Option<(SourceTex, f32, f32)> {
        // Styles are authored for a 1080p (short side) canvas.
        let ref_k = ctx.canvas_h.min(ctx.canvas_w) / 1080.0;
        let mut sc = text::quantize_scale(ref_k * ctx.k() * s);
        // A raster larger than the texture limit (huge font × scale) is retried
        // at lower resolution; text that cannot be rasterized at all (e.g.
        // empty) is skipped instead of failing the whole frame.
        let st = loop {
            let key = text::raster_key(content, style, sc, anim);
            if let Some(st) = self.sources.get_mut(&key) {
                st.last_frame = self.frame_no;
                break st.clone();
            }
            if let Some(r) = text::rasterize(content, style, sc, anim) {
                let frame =
                    SourceFrame { key, width: r.width, height: r.height, data: SourceData::Rgba8 { data: r.rgba } };
                break self.upload_source(&frame);
            }
            if sc <= 0.25 || content.trim().is_empty() {
                return None;
            }
            sc = (sc * 0.5).max(0.25);
        };
        // One reference pixel = ref_k canvas pixels; the raster has `sc` pixels per reference pixel.
        let base_w = st.width as f32 * ref_k / sc;
        let base_h = st.height as f32 * ref_k / sc;
        Some((st, base_w, base_h))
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
        self.xform_pass(enc, src, &dst, center, [w * 0.5 * z, h * 0.5 * z], rot, 1.0, true)?;
        Ok(dst)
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
        let crop = if matches!(l.source, LayerSource::Text { .. }) { Crop::default() } else { l.crop.clone() };
        let disp_w = src.width as f32 * crop.rect.w;
        let disp_h = src.height as f32 * crop.rect.h;
        let (disp_w, disp_h) = if l.rotate90 % 2 == 1 { (disp_h, disp_w) } else { (disp_w, disp_h) };
        let need = (base_w * s * k).max(1.0);
        let ratio = (need / disp_w.max(1.0)).min(1.0);
        let pw = ((disp_w * ratio).round() as u32).clamp(1, 8192);
        let ph = ((disp_h * ratio).round() as u32).clamp(1, 8192);
        let clip = self.pool.acquire(&self.ctx.device, pw, ph, WORK_FORMAT);
        let lut = l.filter.as_ref().map(|f| (f.filter_id.as_str(), f.intensity));
        self.prep_pass(
            enc,
            &src,
            &clip,
            &crop,
            l.rotate90,
            (l.flip_h, l.flip_v),
            l.adjust.as_ref(),
            lut,
            l.mask.as_ref(),
            l.chroma.as_ref(),
            ctx.provider,
            [l.time_in_clip, l.time_in_clip * 0.37, 0.0, 0.0],
        )?;
        let mut cur = clip;
        if let Some(req) = &l.stabilize
            && let Some(x) = ctx.provider.stabilization(req)
        {
            cur = self.stabilize(enc, &cur, x, l.flip_h, l.flip_v)?;
        }
        for (i, e) in l.effects.iter().enumerate() {
            let dst = self.pool.acquire(&self.ctx.device, cur.width, cur.height, WORK_FORMAT);
            if self.fx_pass(enc, &e.effect_id, &cur, None, &dst, e, i as f32 * 7.13)? {
                cur = dst;
            }
        }
        if l.blur > 0.001 {
            cur = self.blur(enc, &cur, l.blur)?;
        }
        Ok(Some(Prepared { tex: cur, base_w, base_h }))
    }

    fn draw_prepared(
        &mut self,
        enc: &mut wgpu::CommandEncoder,
        p: &Prepared,
        l: &VisualLayer,
        target: &Tex,
        ctx: &FrameCtx<'_>,
        clear: bool,
        opacity: f32,
    ) -> Result<(), RenderError> {
        let k = ctx.k();
        let center =
            [ctx.out_w * 0.5 * (1.0 + l.transform.position.x), ctx.out_h * 0.5 * (1.0 + l.transform.position.y)];
        let half = [p.base_w * l.transform.scale.x * k * 0.5, p.base_h * l.transform.scale.y * k * 0.5];
        self.xform_pass(enc, &p.tex, target, center, half, l.transform.rotation.to_radians(), opacity, clear)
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
        let Some(p) = self.prepare_layer(enc, l, ctx)? else { return Ok(()) };
        if l.motion.len() > 1 {
            // Motion blur: average the layer over the shutter interval by
            // accumulating each sampled transform additively (weight 1/n) in
            // the float work format, then composite the result once.
            let layer = self.pool.acquire(&self.ctx.device, acc.width, acc.height, WORK_FORMAT);
            let w = 1.0 / l.motion.len() as f32;
            let k = ctx.k();
            for (i, tr) in l.motion.iter().enumerate() {
                let center = [ctx.out_w * 0.5 * (1.0 + tr.position.x), ctx.out_h * 0.5 * (1.0 + tr.position.y)];
                let half = [p.base_w * tr.scale.x * k * 0.5, p.base_h * tr.scale.y * k * 0.5];
                self.xform_pass_with(enc, &p.tex, &layer, center, half, tr.rotation.to_radians(), w, i == 0, true)?;
            }
            self.composite_pass(enc, acc, &layer, alt, l.blend, l.opacity)?;
            std::mem::swap(acc, alt);
            return Ok(());
        }
        if l.blend == BlendMode::Normal {
            return self.draw_prepared(enc, &p, l, acc, ctx, false, l.opacity);
        }
        let layer = self.pool.acquire(&self.ctx.device, acc.width, acc.height, WORK_FORMAT);
        self.draw_prepared(enc, &p, l, &layer, ctx, true, 1.0)?;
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
        let la = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        let lb = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        for (layer, target) in [(&*t.a, &la), (&*t.b, &lb)] {
            match self.prepare_layer(enc, layer, ctx)? {
                Some(p) => self.draw_prepared(enc, &p, layer, target, ctx, true, layer.opacity)?,
                None => {
                    let _ = Self::pass(enc, &target.view, Some(wgpu::Color::TRANSPARENT));
                }
            }
        }
        let out = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
        let e = EvalEffect {
            effect_id: t.kind_id.clone(),
            params: t.params.clone(),
            colors: Default::default(),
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
        kind: &PostKind,
        acc: &mut Tex,
        alt: &mut Tex,
        ctx: &FrameCtx<'_>,
    ) -> Result<(), RenderError> {
        match kind {
            PostKind::Effect { effect } => {
                if self.fx_pass(enc, &effect.effect_id, acc, None, alt, effect, 11.0)? {
                    std::mem::swap(acc, alt);
                }
            }
            PostKind::Filter { filter } => {
                let src = SourceTex {
                    planes: [acc.view.clone(), acc.view.clone(), acc.view.clone()],
                    width: acc.width,
                    height: acc.height,
                    kind: 1,
                    matrix: YuvMatrix::Bt709,
                    range: ColorRange::Full,
                    transfer: Transfer::Linear,
                    bytes: 0,
                    owned: Vec::new(),
                    last_frame: 0,
                };
                self.prep_pass(
                    enc,
                    &src,
                    alt,
                    &Crop::default(),
                    0,
                    (false, false),
                    None,
                    Some((&filter.filter_id, filter.intensity)),
                    None,
                    None,
                    ctx.provider,
                    [0.0; 4],
                )?;
                std::mem::swap(acc, alt);
            }
            PostKind::Adjust { adjust } => {
                let src = SourceTex {
                    planes: [acc.view.clone(), acc.view.clone(), acc.view.clone()],
                    width: acc.width,
                    height: acc.height,
                    kind: 1,
                    matrix: YuvMatrix::Bt709,
                    range: ColorRange::Full,
                    transfer: Transfer::Linear,
                    bytes: 0,
                    owned: Vec::new(),
                    last_frame: 0,
                };
                self.prep_pass(
                    enc,
                    &src,
                    alt,
                    &Crop::default(),
                    0,
                    (false, false),
                    Some(adjust),
                    None,
                    None,
                    None,
                    ctx.provider,
                    [0.0; 4],
                )?;
                std::mem::swap(acc, alt);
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
            Some(CanvasFill::Color { color }) => color_premul(&Color { a: 1.0, ..*color }),
            Some(_) => wgpu::Color::BLACK,
            None => wgpu::Color::TRANSPARENT,
        };
        {
            let _rp = Self::pass(enc, &acc.view, Some(clear));
        }
        if let Some(CanvasFill::Blur { amount }) = bg {
            // Blurred, canvas-filling copy of the bottom visual layer.
            if let Some(Layer::Visual(bottom)) = layers.iter().find(|l| matches!(l, Layer::Visual(_)))
                && let Some(p) = self.prepare_layer(enc, bottom, ctx)?
            {
                let fill = (ctx.canvas_w / p.base_w.max(1.0)).max(ctx.canvas_h / p.base_h.max(1.0));
                let tmp = self.pool.acquire(&self.ctx.device, w, h, WORK_FORMAT);
                let k = ctx.k();
                let half = [p.base_w * fill * k * 0.5, p.base_h * fill * k * 0.5];
                self.xform_pass(enc, &p.tex, &tmp, [w as f32 * 0.5, h as f32 * 0.5], half, 0.0, 1.0, true)?;
                let blurred = self.blur(enc, &tmp, f32::from(*amount).clamp(1.0, 4.0) / 4.0)?;
                self.copy_pass(enc, &blurred, &acc, true)?;
            }
        }
        for layer in layers {
            match layer {
                Layer::Visual(l) => self.draw_visual(enc, l, &mut acc, &mut alt, ctx)?,
                Layer::Post(p) => self.draw_post(enc, &p.kind, &mut acc, &mut alt, ctx)?,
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

    fn encode_convert(&mut self, enc: &mut wgpu::CommandEncoder, tex: &Tex, i420: bool) -> (wgpu::Buffer, u64, u64) {
        let (w, h) = (tex.width, tex.height);
        let (y_stride, c_stride, y_size, c_size, total) = I420Frame::layout(w, h);
        let size = if i420 { total as u64 } else { u64::from(w) * u64::from(h) * 4 };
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
            if i420 {
                cp.set_pipeline(&self.pipes.conv_i420);
                cp.set_bind_group(0, &bg, &[]);
                cp.dispatch_workgroups((y_stride / 8).div_ceil(8), h.div_ceil(2).div_ceil(8), 1);
            } else {
                cp.set_pipeline(&self.pipes.conv_rgba);
                cp.set_bind_group(0, &bg, &[]);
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

    fn convert(&mut self, tex: &Tex, i420: bool) -> PendingReadback {
        let mut enc = self.ctx.device.create_command_encoder(&Default::default());
        let (staging, size, copy) = self.encode_convert(&mut enc, tex, i420);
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
        let (staging, size, copy) = self.encode_convert(&mut enc, &out, true);
        self.ctx.queue.submit([enc.finish()]);
        self.pool.trim();
        let pending = Self::finish_readback(staging, size, copy, out.width, out.height);
        let data = pending.wait(&self.ctx)?;
        let (y_stride, c_stride, ..) = I420Frame::layout(out.width, out.height);
        Ok(I420Frame { width: out.width, height: out.height, y_stride, c_stride, data })
    }

    /// Starts an asynchronous I420 conversion + readback.
    pub fn read_i420_async(&mut self, tex: &Tex) -> Result<PendingReadback, RenderError> {
        Ok(self.convert(tex, true))
    }

    /// Converts and reads back I420 synchronously.
    pub fn read_i420(&mut self, tex: &Tex) -> Result<I420Frame, RenderError> {
        let p = self.convert(tex, true);
        let (w, h) = (p.width, p.height);
        let data = p.wait(&self.ctx)?;
        let (y_stride, c_stride, ..) = I420Frame::layout(w, h);
        Ok(I420Frame { width: w, height: h, y_stride, c_stride, data })
    }

    /// Converts and reads back straight sRGB RGBA8.
    pub fn read_rgba8(&mut self, tex: &Tex) -> Result<Vec<u8>, RenderError> {
        let p = self.convert(tex, false);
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
