//! `MediaPool`: asset registry, decoder pool (LRU of persistent ffmpeg pipes),
//! CPU frame cache and image cache. Implements [`FrameProvider`].

use crate::cache::FrameCache;
use crate::cli::ffmpeg;
use crate::image_src::{self, ImageFrames};
use crate::{MediaError, Result};
use cl_core::color::ColorRange;
use cl_core::{FrameRate, MediaId, Rational, Time, TimeRange};
use cl_model::{MediaAsset, MediaKind, VideoColor};
use cl_render::{FrameProvider, FrameRequest, Lut3d, SourceData, SourceFrame};
use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdout, Stdio};
use std::sync::{Arc, Mutex, RwLock};

/// Max frames to decode forward instead of re-seeking.
const MAX_FORWARD: i64 = 90;
/// While scrubbing, a cached frame this close (in frames) to the request is
/// shown instead of restarting a decoder; the exact frame follows once the
/// scrub settles.
const SCRUB_NEAREST: i64 = 15;
/// While scrubbing, forward decoding beyond this many frames is slower than
/// showing a nearby cached frame.
const SCRUB_FORWARD: i64 = 12;

#[derive(Debug, Clone)]
struct Smooth {
    /// Source time.
    range: TimeRange,
    reader: Arc<crate::proxy::ProxyReader>,
}

#[derive(Debug, Clone)]
struct Entry {
    path: PathBuf,
    proxy: Option<Arc<crate::proxy::ProxyReader>>,
    kind: MediaKind,
    width: u32,
    height: u32,
    fps: Rational,
    duration: Time,
    color: VideoColor,
    /// Camera-motion analysis file (stabilization).
    motion: Option<PathBuf>,
    /// Computed in-between pictures for parts of the video.
    smooth: Vec<Smooth>,
    /// Expensive to decode in software (above 1440p, HEVC/AV1/VP9, >8-bit).
    heavy: bool,
}

impl Entry {
    /// The computed pictures around `req`, if it wants them and they exist.
    fn smooth_at(&self, req: &FrameRequest) -> Option<&Smooth> {
        self.smooth.iter().filter(|_| req.smooth).find(|s| s.range.start <= req.time && req.time < s.range.end())
    }
}

/// A persistent `ffmpeg … -f rawvideo` pipe decoding at a fixed output size.
#[derive(Debug)]
struct CliDecoder {
    path: PathBuf,
    fps: Rational,
    out_w: u32,
    out_h: u32,
    hwaccel: bool,
    child: Option<Child>,
    /// Frames decoded ahead by the reader thread (PLAN §10.2 read-ahead).
    frames: Option<crossbeam_channel::Receiver<Vec<u8>>>,
    reader: Option<std::thread::JoinHandle<()>>,
    next: i64,
    last: Option<(i64, Arc<Vec<u8>>)>,
    eof_at: Option<i64>,
    /// Last frame index the media should have (from the probed duration).
    known_last: i64,
    /// Set after an early end of stream was retried once.
    retried: bool,
    /// Use stamp for choosing which decoder of a media to reuse.
    used: u64,
}

impl CliDecoder {
    fn new(path: PathBuf, fps: Rational, out_w: u32, out_h: u32, hwaccel: bool, known_last: i64) -> Self {
        Self {
            path,
            fps,
            out_w,
            out_h,
            hwaccel,
            child: None,
            frames: None,
            reader: None,
            next: -1,
            last: None,
            eof_at: None,
            known_last,
            retried: false,
            used: 0,
        }
    }

    /// True when `frame` can be served without restarting ffmpeg.
    fn can_serve(&self, frame: i64) -> bool {
        self.last.as_ref().is_some_and(|(n, _)| *n == frame)
            || (self.frames.is_some() && frame >= self.next && frame - self.next <= MAX_FORWARD)
    }

    fn frame_bytes(&self) -> usize {
        (self.out_w * self.out_h + 2 * (self.out_w / 2) * (self.out_h / 2)) as usize
    }

    fn kill(&mut self) {
        // Closing the pipe (kill) unblocks the reader; dropping the receiver
        // makes its next send fail, so it always exits.
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        self.frames = None;
        if let Some(h) = self.reader.take() {
            let _ = h.join();
        }
    }

    fn spawn(&mut self, frame: i64) -> Result<()> {
        self.kill();
        let t = Time::from_frames(frame.max(0), self.fps);
        let mut c = ffmpeg();
        c.args(["-threads", "0"]);
        if self.hwaccel {
            c.args(["-hwaccel", "auto"]);
        }
        if t > Time::ZERO {
            c.arg("-ss").arg(format!("{:.6}", t.as_secs_f64()));
        }
        c.arg("-i").arg(&self.path).args(["-map", "0:v:0", "-an", "-sn", "-vf"]);
        c.arg(format!(
            "fps={}/{},scale={}:{}:flags=bilinear+accurate_rnd,format=yuv420p",
            self.fps.num, self.fps.den, self.out_w, self.out_h
        ));
        c.args(["-f", "rawvideo", "-pix_fmt", "yuv420p", "pipe:1"]);
        c.stdout(Stdio::piped()).stderr(Stdio::null());
        let mut child = c.spawn().map_err(|e| MediaError::Tool(e.to_string()))?;
        let stdout = child.stdout.take().ok_or_else(|| MediaError::Decode("ffmpeg has no stdout".into()))?;
        self.child = Some(child);
        let (tx, rx) = crossbeam_channel::bounded(READ_AHEAD_FRAMES);
        let size = self.frame_bytes();
        self.reader = std::thread::Builder::new()
            .name("decode-read".into())
            .spawn(move || read_frames(stdout, size, &tx))
            .map_err(|e| MediaError::Tool(e.to_string()))
            .ok();
        self.frames = Some(rx);
        self.next = frame.max(0);
        Ok(())
    }

    fn read_one(&mut self) -> Option<Vec<u8>> {
        let buf = self.frames.as_ref()?.recv().ok()?;
        self.next += 1;
        Some(buf)
    }

    /// Returns the I420 bytes of output frame `frame`.
    fn frame_at(&mut self, frame: i64) -> Result<Arc<Vec<u8>>> {
        let frame = frame.max(0);
        if let Some(end) = self.eof_at
            && frame >= end
            && let Some((_, data)) = &self.last
        {
            return Ok(data.clone());
        }
        if let Some((n, data)) = &self.last
            && *n == frame
        {
            return Ok(data.clone());
        }
        let can_forward = self.frames.is_some() && frame >= self.next && frame - self.next <= MAX_FORWARD;
        if !can_forward {
            self.spawn(frame)?;
        }
        loop {
            if let Some(buf) = self.read_one() {
                let idx = self.next - 1;
                if idx >= frame {
                    let data = Arc::new(buf);
                    self.last = Some((idx, data.clone()));
                    self.retried = false;
                    return Ok(data);
                }
            } else if !self.retried && self.next < self.known_last - 1 {
                // The stream ended well before the media's duration: usually a
                // hardware decode failure or a transient pipe error. Retry once
                // in software instead of freezing the rest of the clip.
                tracing::warn!(path = %self.path.display(), at = self.next, last = self.known_last, "decoder ended early; retrying");
                self.retried = true;
                self.hwaccel = false;
                self.spawn(frame)?;
            } else {
                // End of stream: remember and serve the last decoded frame.
                self.eof_at = Some(self.next);
                self.kill();
                if let Some((_, data)) = &self.last {
                    return Ok(data.clone());
                }
                if frame > 0 {
                    // Seek beyond the end: back off to the final frame.
                    return self.frame_at(frame - 1);
                }
                return Err(MediaError::Decode(format!("no frames decoded from {}", self.path.display())));
            }
        }
    }
}

/// Frames decoded ahead per decoder (1080p I420: ~3 MiB each).
const READ_AHEAD_FRAMES: usize = 8;

/// Reader thread: whole frames from the ffmpeg pipe into the bounded queue.
fn read_frames(mut so: ChildStdout, size: usize, tx: &crossbeam_channel::Sender<Vec<u8>>) {
    loop {
        let mut buf = vec![0u8; size];
        let mut filled = 0;
        while filled < size {
            match so.read(&mut buf[filled..]) {
                Ok(0) => return,
                Ok(n) => filled += n,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => {
                    tracing::warn!(%e, "decoder pipe read failed");
                    return;
                }
            }
        }
        if tx.send(buf).is_err() {
            return;
        }
    }
}

impl Drop for CliDecoder {
    fn drop(&mut self) {
        self.kill();
    }
}

/// (media, proxy, width, height, slot): several decoders per media and size,
/// so overlapping clips of one file (transitions, PiP) don't restart ffmpeg
/// on every frame.
type DecKey = (MediaId, bool, u32, u32, u8);
const DECODER_SLOTS: u8 = 3;
type FrameKey = (MediaId, bool, u32, u32, i64);

/// The media pool shared by preview, export and thumbnail jobs.
pub struct MediaPool {
    entries: RwLock<HashMap<MediaId, Entry>>,
    decoders: Mutex<lru::LruCache<DecKey, Arc<Mutex<CliDecoder>>>>,
    frames: Mutex<FrameCache<FrameKey>>,
    images: Mutex<lru::LruCache<MediaId, Arc<ImageFrames>>>,
    luts: RwLock<HashMap<String, Arc<Lut3d>>>,
    stickers: RwLock<HashMap<String, Arc<SourceFrame>>>,
    hwaccel: std::sync::atomic::AtomicBool,
    /// When set, previews prefer proxies for requests up to this width.
    proxy_max_width: u32,
    /// Off: previews decode the originals although proxies exist.
    proxies: std::sync::atomic::AtomicBool,
    /// Set by the playback thread while it renders scrub frames.
    scrubbing: std::sync::atomic::AtomicBool,
    /// Loaded motion tracks by analysis file.
    motion: Mutex<HashMap<PathBuf, Option<Arc<crate::stab::MotionTrack>>>>,
    /// Per-frame corrections by (analysis file, settings key).
    corrections: Mutex<lru::LruCache<(PathBuf, u32), Arc<crate::stab::Corrections>>>,
}

impl std::fmt::Debug for MediaPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MediaPool").finish_non_exhaustive()
    }
}

impl Default for MediaPool {
    fn default() -> Self {
        Self::new(1536 * 1024 * 1024)
    }
}

fn key_hash(k: &FrameKey) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    k.hash(&mut h);
    h.finish()
}

fn even(v: f32) -> u32 {
    ((v / 2.0).round() as u32).max(1) * 2
}

impl MediaPool {
    pub fn new(cpu_budget: usize) -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            decoders: Mutex::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(24).unwrap_or(std::num::NonZeroUsize::MIN),
            )),
            frames: Mutex::new(FrameCache::new(cpu_budget)),
            images: Mutex::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(64).unwrap_or(std::num::NonZeroUsize::MIN),
            )),
            luts: RwLock::new(HashMap::new()),
            stickers: RwLock::new(HashMap::new()),
            hwaccel: std::sync::atomic::AtomicBool::new(false),
            proxies: std::sync::atomic::AtomicBool::new(true),
            proxy_max_width: 960,
            scrubbing: std::sync::atomic::AtomicBool::new(false),
            motion: Mutex::new(HashMap::new()),
            corrections: Mutex::new(lru::LruCache::new(
                std::num::NonZeroUsize::new(32).unwrap_or(std::num::NonZeroUsize::MIN),
            )),
        }
    }

    /// Scrub mode: favor an already decoded nearby frame over a decoder
    /// restart (keeps scrubbing responsive at full resolution).
    pub fn set_scrubbing(&self, on: bool) {
        self.scrubbing.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// True when an idle decoder of this media/size can reach `fidx` by
    /// decoding at most `max_forward` frames.
    fn decoder_near(&self, media: MediaId, w: u32, h: u32, fidx: i64, max_forward: i64) -> bool {
        let Ok(mut decs) = self.decoders.lock() else { return false };
        (0..DECODER_SLOTS).any(|slot| {
            decs.get(&(media, false, w, h, slot)).is_some_and(|d| {
                d.try_lock().is_ok_and(|g| {
                    g.last.as_ref().is_some_and(|(n, _)| *n == fidx)
                        || (g.frames.is_some() && fidx >= g.next && fidx - g.next <= max_forward)
                })
            })
        })
    }

    /// Nearest cached frame within `SCRUB_NEAREST` frames of `fidx`.
    fn nearest_cached(&self, media: MediaId, w: u32, h: u32, fidx: i64, last: i64) -> Option<Arc<SourceFrame>> {
        let mut c = self.frames.lock().ok()?;
        for d in 1..=SCRUB_NEAREST {
            for i in [fidx - d, fidx + d] {
                if i < 0 || i > last {
                    continue;
                }
                let k: FrameKey = (media, false, w, h, i);
                if c.contains(&k) {
                    return c.get(&k);
                }
            }
        }
        None
    }

    /// Whether [`Self::sync_assets`] opens proxies.
    pub fn use_proxies(&self, on: bool) {
        self.proxies.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Enables `-hwaccel auto` for decoders of heavy sources (see
    /// `Entry::heavy`): GPU decoding pays off for 4K/HEVC/10-bit, while its
    /// per-spawn device setup would only slow down seeks on light footage.
    pub fn set_hwaccel(&self, on: bool) {
        self.hwaccel.store(on, std::sync::atomic::Ordering::Relaxed);
    }

    /// Registers/updates assets (call when the project's media map changes).
    pub fn sync_assets<'a>(&self, assets: impl IntoIterator<Item = &'a MediaAsset>) {
        let Ok(mut map) = self.entries.write() else { return };
        let proxies = self.proxies.load(std::sync::atomic::Ordering::Relaxed);
        for a in assets {
            let (w, h) = a.info.display_size();
            let open = |path: &str| {
                let path = Path::new(path);
                let known = map.get(&a.id).and_then(|e| e.smooth.iter().find(|s| s.reader.path == path));
                known.map(|s| s.reader.clone()).or_else(|| crate::proxy::ProxyReader::open(path).ok().map(Arc::new))
            };
            let smooth =
                a.proxy.smooth.iter().filter_map(|p| {
                    Some(Smooth { range: TimeRange::new(p.start, p.duration), reader: open(&p.path)? })
                });
            let smooth = smooth.collect();
            let e = Entry {
                path: PathBuf::from(&a.path),
                proxy: a.proxy.path.as_ref().map(PathBuf::from).filter(|p| proxies && p.exists()).and_then(|p| {
                    // Reuse an already-open reader for the same file.
                    map.get(&a.id)
                        .and_then(|e| e.proxy.clone())
                        .filter(|r| r.path == p)
                        .or_else(|| crate::proxy::ProxyReader::open(&p).ok().map(Arc::new))
                }),
                kind: a.kind,
                width: w,
                height: h,
                fps: a.info.fps.unwrap_or(FrameRate::FPS_30),
                duration: a.info.duration,
                color: a.info.color,
                motion: a.proxy.motion.as_ref().map(PathBuf::from),
                smooth,
                heavy: u64::from(w) * u64::from(h) > 2560 * 1440
                    || a.info.bit_depth > 8
                    || a.info.video_codec.as_deref().is_some_and(|c| matches!(c, "hevc" | "h265" | "av1" | "vp9")),
            };
            map.insert(a.id, e);
        }
    }

    /// Stabilization corrections for a media file and settings (cached).
    pub fn stab_corrections(
        &self,
        media: MediaId,
        settings: crate::stab::StabSettings,
    ) -> Option<Arc<crate::stab::Corrections>> {
        let path = self.entries.read().ok()?.get(&media)?.motion.clone()?;
        let key = (path.clone(), settings.key());
        if let Some(c) = self.corrections.lock().ok()?.get(&key) {
            return Some(c.clone());
        }
        let track = self.motion_track(&path)?;
        let c = Arc::new(crate::stab::corrections(&track, settings));
        self.corrections.lock().ok()?.put(key, c.clone());
        Some(c)
    }

    /// Loads (once) the motion track stored at `path`.
    pub fn motion_track(&self, path: &Path) -> Option<Arc<crate::stab::MotionTrack>> {
        // Only successful loads are cached, so a re-analysis (e.g. after the
        // cache was cleared) is picked up without restarting.
        if let Some(Some(t)) = self.motion.lock().ok()?.get(path) {
            return Some(t.clone());
        }
        let t = Arc::new(crate::stab::MotionTrack::load(path)?);
        self.motion.lock().ok()?.insert(path.to_path_buf(), Some(t.clone()));
        Some(t)
    }

    pub fn register_lut(&self, id: &str, lut: Lut3d) {
        if let Ok(mut m) = self.luts.write() {
            m.insert(id.to_owned(), Arc::new(lut));
        }
    }

    pub fn register_sticker(&self, id: &str, frame: SourceFrame) {
        if let Ok(mut m) = self.stickers.write() {
            m.insert(id.to_owned(), Arc::new(frame));
        }
    }

    pub fn cache_stats(&self) -> (u64, u64, usize) {
        self.frames.lock().map_or_default(|f| (f.stats().0, f.stats().1, f.bytes()))
    }

    fn entry(&self, id: MediaId) -> Option<Entry> {
        self.entries.read().ok()?.get(&id).cloned()
    }

    /// Output size bucket: display size halved until just above the request.
    fn bucket(e: &Entry, max_w: u32, max_h: u32) -> (u32, u32) {
        let (mut w, mut h) = (e.width.max(2) as f32, e.height.max(2) as f32);
        while w / 2.0 >= max_w as f32 && h / 2.0 >= max_h as f32 && w > 64.0 {
            w /= 2.0;
            h /= 2.0;
        }
        (even(w), even(h))
    }

    fn image(&self, id: MediaId, e: &Entry) -> Option<Arc<ImageFrames>> {
        if let Some(i) = self.images.lock().ok()?.get(&id) {
            return Some(i.clone());
        }
        let decoded = match image_src::decode(&e.path, 4096) {
            Ok(d) => d,
            Err(err) => {
                // Fall back to ffmpeg for formats the image crate lacks (e.g. HEIC).
                tracing::debug!(%err, "image crate failed, trying ffmpeg");
                decode_image_ffmpeg(&e.path).ok()?
            }
        };
        let arc = Arc::new(decoded);
        self.images.lock().ok()?.put(id, arc.clone());
        Some(arc)
    }

    fn proxy_frame(
        &self,
        req: &FrameRequest,
        e: &Entry,
        reader: &crate::proxy::ProxyReader,
        // Source time of its first picture, for computed in-between pictures.
        smooth_from: Option<Time>,
    ) -> Result<Arc<SourceFrame>> {
        let fps = reader.fps();
        let idx = (req.time - smooth_from.unwrap_or(Time::ZERO)).to_frame_floor(fps).max(0);
        let fkey: FrameKey = match smooth_from {
            None => (req.media, true, reader.meta.width, reader.meta.height, idx),
            // Its own numbers: a part counts from its start.
            Some(t) => {
                let at = t.to_frame_floor(fps) + idx;
                (req.media, true, reader.meta.width | 1 << 31, (fps.num / fps.den.max(1)) as u32, at)
            }
        };
        if let Some(f) = self.frames.lock().map_err(|_| MediaError::Decode("cache poisoned".into()))?.get(&fkey) {
            return Ok(f);
        }
        let p = reader.frame(idx)?;
        let frame = Arc::new(SourceFrame {
            key: key_hash(&fkey),
            width: p.width,
            height: p.height,
            data: SourceData::Yuv420 {
                y: p.y,
                u: p.u,
                v: p.v,
                y_stride: p.width,
                c_stride: p.width / 2,
                matrix: e.color.matrix,
                range: ColorRange::Full,
                transfer: e.color.transfer,
            },
        });
        if let Ok(mut c) = self.frames.lock() {
            c.put(fkey, frame.clone());
        }
        Ok(frame)
    }

    fn video(&self, req: &FrameRequest, e: &Entry, allow_proxy: bool) -> Result<Arc<SourceFrame>> {
        if let Some(s) = e.smooth_at(req) {
            return self.proxy_frame(req, e, &s.reader, Some(s.range.start));
        }
        if allow_proxy
            && let Some(reader) = &e.proxy
            && req.max_width <= self.proxy_max_width.max(reader.meta.width)
            && req.max_height <= reader.meta.height.max(1) * 2
        {
            return self.proxy_frame(req, e, reader, None);
        }
        let use_proxy = false;
        let (w, h) = Self::bucket(e, req.max_width, req.max_height);
        let fidx = req.time.to_frame_floor(e.fps).max(0);
        let last = (e.duration.to_frame_floor(e.fps) - 1).max(0);
        let fidx = if e.duration > Time::ZERO { fidx.min(last) } else { fidx };
        let fkey: FrameKey = (req.media, use_proxy, w, h, fidx);
        if let Some(f) = self.frames.lock().map_err(|_| MediaError::Decode("cache poisoned".into()))?.get(&fkey) {
            return Ok(f);
        }
        if self.scrubbing.load(std::sync::atomic::Ordering::Relaxed)
            && !self.decoder_near(req.media, w, h, fidx, SCRUB_FORWARD)
            && let Some(f) = self.nearest_cached(req.media, w, h, fidx, last)
        {
            return Ok(f);
        }
        let dec = self.pick_decoder(req.media, e, w, h, fidx, last)?;
        let data = {
            let mut d = dec.lock().map_err(|_| MediaError::Decode("decoder poisoned".into()))?;
            d.used = USE_STAMP.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            d.frame_at(fidx)?
        };
        let ysz = (w * h) as usize;
        let csz = ((w / 2) * (h / 2)) as usize;
        let frame = Arc::new(SourceFrame {
            key: key_hash(&fkey),
            width: w,
            height: h,
            data: SourceData::Yuv420 {
                y: data[..ysz].to_vec(),
                u: data[ysz..ysz + csz].to_vec(),
                v: data[ysz + csz..ysz + 2 * csz].to_vec(),
                y_stride: w,
                c_stride: w / 2,
                matrix: e.color.matrix,
                range: e.color.range,
                transfer: e.color.transfer,
            },
        });
        if let Ok(mut c) = self.frames.lock() {
            c.put(fkey, frame.clone());
        }
        Ok(frame)
    }

    /// Chooses the decoder for frame `fidx`: one that can serve it without a
    /// seek, else a free slot, else the least recently used idle slot.
    fn pick_decoder(
        &self,
        media: MediaId,
        e: &Entry,
        w: u32,
        h: u32,
        fidx: i64,
        last: i64,
    ) -> Result<Arc<Mutex<CliDecoder>>> {
        let mut decs = self.decoders.lock().map_err(|_| MediaError::Decode("decoder pool poisoned".into()))?;
        let mut free_slot = None;
        let mut lru: Option<(u64, u8)> = None;
        let mut busy = None;
        for slot in 0..DECODER_SLOTS {
            let key: DecKey = (media, false, w, h, slot);
            let Some(d) = decs.get(&key).cloned() else {
                free_slot.get_or_insert(slot);
                continue;
            };
            // A decoder busy on another thread is skipped, never waited on here.
            let Ok(g) = d.try_lock() else {
                busy.get_or_insert(d);
                continue;
            };
            if g.can_serve(fidx) {
                drop(g);
                return Ok(d);
            }
            if lru.is_none_or(|(u, _)| g.used < u) {
                lru = Some((g.used, slot));
            }
        }
        let slot = match (free_slot, lru) {
            (Some(s), _) => s,
            (None, Some((_, s))) => s,
            // Every slot is busy: queue on one of them.
            (None, None) => {
                return busy.ok_or_else(|| MediaError::Decode("no decoder available".into()));
            }
        };
        let d = Arc::new(Mutex::new(CliDecoder::new(
            e.path.clone(),
            e.fps,
            w,
            h,
            e.heavy && self.hwaccel.load(std::sync::atomic::Ordering::Relaxed),
            last,
        )));
        decs.put((media, false, w, h, slot), d.clone());
        Ok(d)
    }

    /// A provider over the same pool that always decodes the original media,
    /// never proxies (export and still frames).
    pub fn originals(&self) -> Originals<'_> {
        Originals(self)
    }

    /// Primes a decoder for `req` (upcoming clips during playback) without
    /// returning the frame. Does nothing when the frame is cached or an
    /// existing decoder already reaches it by decoding forward: advancing the
    /// decoder that is playing right now (e.g. the next half of a split clip)
    /// would force it to restart.
    pub fn prefetch(&self, req: &FrameRequest) {
        let Some(e) = self.entry(req.media) else { return };
        if e.kind == MediaKind::Video && (e.proxy.is_none() || req.max_width > self.proxy_max_width.max(1)) {
            let (w, h) = Self::bucket(&e, req.max_width, req.max_height);
            let last = (e.duration.to_frame_floor(e.fps) - 1).max(0);
            let fidx = req.time.to_frame_floor(e.fps).max(0);
            let fidx = if e.duration > Time::ZERO { fidx.min(last) } else { fidx };
            let cached = self.frames.lock().is_ok_and(|c| c.contains(&(req.media, false, w, h, fidx)));
            if cached || self.decoder_near(req.media, w, h, fidx, MAX_FORWARD) {
                return;
            }
        }
        let _ = self.video_frame(req);
    }
}

fn decode_image_ffmpeg(path: &Path) -> Result<ImageFrames> {
    let mut c = ffmpeg();
    c.arg("-i").arg(path).args(["-frames:v", "1", "-f", "image2", "-c:v", "png", "pipe:1"]);
    let png = crate::cli::run(c)?;
    let img = image::load_from_memory(&png).map_err(|e| MediaError::Image(e.to_string()))?.to_rgba8();
    let (w, h) = img.dimensions();
    Ok(ImageFrames { width: w, height: h, frames: vec![(img.into_raw(), Time::ZERO)] })
}

static USE_STAMP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

/// See [`MediaPool::originals`].
#[derive(Debug)]
pub struct Originals<'a>(&'a MediaPool);

impl FrameProvider for Originals<'_> {
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        self.0.frame(req, false)
    }
    fn sticker(&self, id: &str, time: Time, max: u32) -> Option<Arc<SourceFrame>> {
        self.0.sticker(id, time, max)
    }
    fn lut(&self, id: &str) -> Option<Arc<Lut3d>> {
        self.0.lut(id)
    }
    fn source_size(&self, media: MediaId) -> Option<(u32, u32)> {
        self.0.source_size(media)
    }
    fn next_frame(&self, req: &FrameRequest) -> Option<(Time, f32)> {
        self.0.next_frame(req)
    }
    fn stabilization(&self, req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        self.0.stabilization(req)
    }
}

impl MediaPool {
    fn frame(&self, req: &FrameRequest, allow_proxy: bool) -> Option<Arc<SourceFrame>> {
        let e = self.entry(req.media)?;
        match e.kind {
            MediaKind::Image | MediaKind::AnimatedImage => {
                let img = self.image(req.media, &e)?;
                let i = img.index_at(req.time);
                let (data, _) = img.frames.get(i)?;
                let mut h = std::collections::hash_map::DefaultHasher::new();
                (req.media, i, "img").hash(&mut h);
                Some(Arc::new(SourceFrame {
                    key: h.finish(),
                    width: img.width,
                    height: img.height,
                    data: SourceData::Rgba8 { data: data.clone() },
                }))
            }
            MediaKind::Video => match self.video(req, &e, allow_proxy) {
                Ok(f) => Some(f),
                Err(err) => {
                    tracing::warn!(media = %req.media, %err, "video decode failed");
                    None
                }
            },
            MediaKind::Audio => None,
        }
    }
}

impl FrameProvider for MediaPool {
    fn video_frame(&self, req: &FrameRequest) -> Option<Arc<SourceFrame>> {
        self.frame(req, true)
    }

    fn stabilization(&self, req: &cl_model::eval::EvalStab) -> Option<cl_render::StabXform> {
        let settings =
            crate::stab::StabSettings { strength: req.strength, tripod: req.tripod, auto_zoom: req.auto_zoom };
        let c = self.stab_corrections(req.media, settings)?;
        let track_fps = {
            let path = self.entries.read().ok()?.get(&req.media)?.motion.clone()?;
            self.motion_track(&path)?.fps
        };
        let n = c.frames.len();
        if n == 0 {
            return None;
        }
        // Interpolate between analysed frames (smooth at any playback rate).
        let f = (req.source_time.as_secs_f64() * track_fps).max(0.0);
        let i0 = (f.floor() as usize).min(n - 1);
        let i1 = (i0 + 1).min(n - 1);
        let t = (f - f.floor()) as f32;
        let lerp = |k: usize| c.frames[i0][k] + (c.frames[i1][k] - c.frames[i0][k]) * t;
        Some(cl_render::StabXform { dx: lerp(0), dy: lerp(1), rotation: lerp(2), zoom: c.zoom * lerp(3).exp() })
    }

    fn next_frame(&self, req: &FrameRequest) -> Option<(Time, f32)> {
        let e = self.entry(req.media)?;
        if e.kind != MediaKind::Video || e.smooth_at(req).is_some() {
            return None;
        }
        let n = req.time.to_frame_floor(e.fps).max(0);
        let (a, b) = (Time::from_frames(n, e.fps), Time::from_frames(n + 1, e.fps));
        (b < e.duration).then(|| (b, (req.time - a).0 as f32 / (b - a).0.max(1) as f32))
    }

    fn sticker(&self, id: &str, _time: Time, _max: u32) -> Option<Arc<SourceFrame>> {
        self.stickers.read().ok()?.get(id).cloned()
    }

    fn lut(&self, id: &str) -> Option<Arc<Lut3d>> {
        self.luts.read().ok()?.get(id).cloned()
    }

    fn source_size(&self, media: MediaId) -> Option<(u32, u32)> {
        let e = self.entry(media)?;
        if matches!(e.kind, MediaKind::Image | MediaKind::AnimatedImage)
            && let Some(img) = self.image(media, &e)
        {
            return Some((img.width, img.height));
        }
        Some((e.width, e.height))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buckets() {
        let e = Entry {
            path: PathBuf::new(),
            proxy: None,
            kind: MediaKind::Video,
            width: 3840,
            height: 2160,
            fps: FrameRate::FPS_30,
            duration: Time::from_secs(1),
            color: VideoColor::default(),
            motion: None,
            smooth: Vec::new(),
            heavy: true,
        };
        assert_eq!(MediaPool::bucket(&e, 3840, 2160), (3840, 2160));
        assert_eq!(MediaPool::bucket(&e, 900, 500), (960, 540));
        assert_eq!(MediaPool::bucket(&e, 1920, 1080), (1920, 1080));
    }
}
