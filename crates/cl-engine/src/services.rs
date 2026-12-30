//! Shared engine services: GPU renderer, media/PCM pools, mixer, built-in
//! content registration.

use crate::EngineError;
use crate::packet::FramePacket;
use cl_audio::mixer::Mixer;
use cl_core::Time;
use cl_media::{MediaPool, PcmPool};
use cl_model::Project;
use cl_render::{AdapterPref, GpuContext, Quality, RenderOptions, Renderer};
use std::hash::{Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub struct Services {
    pub renderer: Mutex<Renderer>,
    pub media: Arc<MediaPool>,
    pub pcm: Arc<PcmPool>,
    pub mixer: Arc<Mixer>,
    pub rendered: crate::rendered::RenderedParts,
    /// Hash of the project's media table (ids, paths, proxy/motion paths). Lets
    /// `sync_project` skip acquiring write locks and stat-ing proxy files on
    /// every visual/slider edit.
    media_sig: AtomicU64,
    /// Number of interactive preview renders waiting for or holding the GPU
    /// renderer, so background work (shader warm-up, browser thumbnails) yields
    /// immediately and never stalls playback or live edits.
    preview_waiting: AtomicUsize,
    /// Set when the app quits: background GPU work must end before the
    /// process does, or the driver crashes during exit.
    quitting: AtomicBool,
}

struct PreviewGuard<'a>(&'a AtomicUsize);
impl Drop for PreviewGuard<'_> {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

impl std::fmt::Debug for Services {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Services").finish_non_exhaustive()
    }
}

/// Bakes and registers the built-in filter LUTs.
pub fn register_builtin_luts(media: &MediaPool) {
    for r in cl_assets::luts::recipes() {
        media.register_lut(r.id, cl_assets::luts::bake(&r, 33));
    }
}

impl Services {
    /// Name and interface of the graphics card in use.
    pub fn adapter(&self) -> String {
        self.renderer.lock().map_or_default(|r| format!("{} ({})", r.context().info.name, r.context().info.backend))
    }

    pub fn new(pref: &AdapterPref, cpu_cache_bytes: usize, gpu_cache_bytes: usize) -> Result<Self, EngineError> {
        let ctx = GpuContext::new(pref)?;
        let mut renderer = Renderer::new(ctx, cl_assets::shader_library())?;
        renderer.set_cache_budget(gpu_cache_bytes);
        let media = Arc::new(MediaPool::new(cpu_cache_bytes));
        register_builtin_luts(&media);
        Ok(Self {
            renderer: Mutex::new(renderer),
            media,
            pcm: Arc::new(PcmPool::default()),
            mixer: Arc::new(Mixer::new()),
            rendered: Default::default(),
            media_sig: AtomicU64::new(0),
            preview_waiting: AtomicUsize::new(0),
            quitting: AtomicBool::new(false),
        })
    }

    /// True while a live preview/playback frame is waiting for or using the GPU renderer.
    pub fn has_preview_waiting(&self) -> bool {
        self.preview_waiting.load(Ordering::Acquire) > 0
    }

    /// Yields briefly while an interactive preview render is pending so background
    /// GPU work (thumbnails, shader warm-up) never delays playback or edits.
    pub fn yield_to_preview(&self) {
        let mut spins = 0u8;
        while self.has_preview_waiting() && spins < 50 {
            spins += 1;
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    /// Ends the shader warm-up early.
    pub fn quit(&self) {
        self.quitting.store(true, Ordering::Release);
    }

    /// Compiles all effect pipelines incrementally (yielding the renderer lock
    /// between shaders so preview frames are never starved at startup).
    pub fn warm_up(&self) -> Vec<(String, String)> {
        let ids = self.renderer.lock().map_or_default(|r| r.shader_ids());
        let mut errors = Vec::new();
        for id in ids {
            if self.quitting.load(Ordering::Acquire) {
                break;
            }
            self.yield_to_preview();
            let res = self.renderer.lock().map(|mut r| r.warm_up_one(&id));
            if let Ok(Err(e)) = res {
                errors.push((id, e.to_string()));
            }
            std::thread::yield_now();
        }
        errors
    }

    /// Updates media registries from a project snapshot (no-op when media has not changed).
    pub fn sync_project(&self, p: &Project) {
        let mut h = std::collections::hash_map::DefaultHasher::new();
        p.media.len().hash(&mut h);
        let proxies = p.settings.proxies != cl_model::ProxyUse::Never;
        proxies.hash(&mut h);
        for (id, a) in &p.media {
            id.hash(&mut h);
            a.path.hash(&mut h);
            a.proxy.path.hash(&mut h);
            a.proxy.motion.hash(&mut h);
            a.info.rotation.hash(&mut h);
        }
        let sig = h.finish().max(1);
        if self.media_sig.load(Ordering::Acquire) == sig {
            return;
        }
        self.media.use_proxies(proxies);
        self.media.sync_assets(p.media.values());
        self.pcm.sync_assets(p.media.values());
        self.media_sig.store(sig, Ordering::Release);
    }

    /// Renders a preview frame as an I420 packet (single-submit render + convert).
    /// `split` (0 to 1): left of it the picture has no colour changes.
    #[allow(clippy::too_many_arguments)]
    pub fn render_packet(
        &self,
        p: &Project,
        t: Time,
        width: u32,
        height: u32,
        quality: Quality,
        seq: u64,
        flags: u32,
        live_seq: u32,
        split: Option<f32>,
    ) -> Result<FramePacket, EngineError> {
        let t0 = Instant::now();
        let f = cl_model::eval::evaluate(p, t);
        self.preview_waiting.fetch_add(1, Ordering::AcqRel);
        let _guard = PreviewGuard(&self.preview_waiting);
        let mut r = self.renderer.lock().map_err(|_| EngineError::Stopped)?;
        let opts = RenderOptions { width, height, quality };
        let mut i420 = r.render_i420(&f, self.media.as_ref(), opts)?;
        if let Some(x) = split {
            let mut plain = f.clone();
            plain.remove_color();
            let before = r.render_i420(&plain, self.media.as_ref(), opts)?;
            join(&mut i420, &before, x);
        }
        let us = t0.elapsed().as_micros().min(u128::from(u32::MAX)) as u32;
        Ok(FramePacket::new(
            seq,
            t.0,
            flags,
            i420.width,
            i420.height,
            i420.y_stride,
            i420.c_stride,
            us,
            live_seq,
            &i420.data,
        ))
    }
}

/// Copies the part left of `x` (0 to 1) from `left` into `to`.
fn join(to: &mut cl_render::I420Frame, left: &cl_render::I420Frame, x: f32) {
    if to.data.len() != left.data.len() || to.y_stride == 0 {
        return;
    }
    let cut = ((to.width as f32 * x.clamp(0.0, 1.0)) as usize) & !1;
    let (.., y_size, _, _) = cl_render::I420Frame::layout(to.width, to.height);
    let copy = |to: &mut [u8], from: &[u8], stride: usize, n: usize| {
        for (a, b) in to.chunks_exact_mut(stride).zip(from.chunks_exact(stride)) {
            a[..n].copy_from_slice(&b[..n]);
        }
    };
    let ((ty, tc), (ly, lc)) = (to.data.split_at_mut(y_size), left.data.split_at(y_size));
    copy(ty, ly, to.y_stride as usize, cut);
    copy(tc, lc, to.c_stride as usize, cut / 2);
}
