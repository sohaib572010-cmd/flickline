//! Chunked PCM cache feeding the mixer: 10 s chunks decoded on demand at
//! 48 kHz stereo f32, LRU-bounded.
//!
//! Decoding a chunk through the CLI backend costs a process spawn and a
//! container open, so a miss also starts background decodes of the next
//! [`READ_AHEAD`] chunks. A reader that needs a chunk already being decoded
//! waits for it instead of decoding it twice. This cut the export audio mix of
//! a 60 s 1080p clip from 7.7 s to a fraction and shortens playback start.

use crate::audio::decode_range;
use cl_audio::mixer::PcmSource;
use cl_core::{MediaId, Time};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Condvar, Mutex, RwLock};
use std::time::{Duration, Instant};

/// After a decode fails, the chunk is not retried for this long (a broken
/// file must not spawn an ffmpeg process for every mixer block).
const RETRY_AFTER: Duration = Duration::from_secs(5);

const CHUNK_SECS: i64 = 10;
const CHUNK: i64 = 48_000 * CHUNK_SECS;
/// Chunks decoded ahead in the background after a miss.
pub const READ_AHEAD: i64 = 3;

/// Media, audio stream, chunk.
type Key = (MediaId, u32, i64);
type ChunkCache = lru::LruCache<Key, Arc<Vec<f32>>>;

#[derive(Debug)]
struct Inner {
    paths: RwLock<HashMap<MediaId, PathBuf>>,
    chunks: Mutex<ChunkCache>,
    /// Chunks being decoded (by any thread).
    inflight: Mutex<HashSet<Key>>,
    done: Condvar,
    /// Chunk count per media (from probe durations), so read-ahead stops at the end.
    lengths: RwLock<HashMap<MediaId, i64>>,
    /// Chunks whose last decode failed, with the failure time.
    failed: Mutex<HashMap<Key, Instant>>,
}

#[derive(Debug, Clone)]
pub struct PcmPool {
    inner: Arc<Inner>,
}

impl Default for PcmPool {
    fn default() -> Self {
        Self::new(32)
    }
}

impl Inner {
    fn cached(&self, k: Key) -> Option<Arc<Vec<f32>>> {
        self.chunks.lock().ok()?.get(&k).cloned()
    }

    /// Claims `k` for decoding; false if it is cached or already in flight.
    fn claim(&self, k: Key) -> bool {
        if self.chunks.lock().is_ok_and(|c| c.contains(&k)) {
            return false;
        }
        if self.failed.lock().is_ok_and(|f| f.get(&k).is_some_and(|t| t.elapsed() < RETRY_AFTER)) {
            return false;
        }
        self.inflight.lock().is_ok_and(|mut s| s.insert(k))
    }

    /// Decodes a claimed chunk, publishes it and wakes waiters.
    fn decode(&self, k: Key) -> Option<Arc<Vec<f32>>> {
        let path = self.paths.read().ok().and_then(|p| p.get(&k.0).cloned());
        let data = path.and_then(|path| {
            decode_range(&path, k.1, Time::from_secs(k.2 * CHUNK_SECS), Some(Time::from_secs(CHUNK_SECS)), 48_000)
                .map_err(|e| tracing::warn!(%e, "pcm decode failed"))
                .ok()
        });
        let arc = data.map(Arc::new);
        if let (Some(a), Ok(mut c)) = (&arc, self.chunks.lock()) {
            c.put(k, a.clone());
        }
        if let Ok(mut f) = self.failed.lock() {
            if arc.is_some() {
                f.remove(&k);
            } else {
                f.insert(k, Instant::now());
            }
        }
        if let Ok(mut s) = self.inflight.lock() {
            s.remove(&k);
        }
        self.done.notify_all();
        arc
    }

    /// Waits (bounded) for an in-flight chunk.
    fn wait(&self, k: Key) -> Option<Arc<Vec<f32>>> {
        let mut s = self.inflight.lock().ok()?;
        while s.contains(&k) {
            let (g, timeout) = self.done.wait_timeout(s, Duration::from_secs(10)).ok()?;
            s = g;
            if timeout.timed_out() {
                return None;
            }
        }
        drop(s);
        self.cached(k)
    }
}

impl PcmPool {
    pub fn new(max_chunks: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                paths: RwLock::new(HashMap::new()),
                chunks: Mutex::new(lru::LruCache::new(
                    std::num::NonZeroUsize::new(max_chunks).unwrap_or(std::num::NonZeroUsize::MIN),
                )),
                inflight: Mutex::new(HashSet::new()),
                done: Condvar::new(),
                lengths: RwLock::new(HashMap::new()),
                failed: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub fn sync_assets<'a>(&self, assets: impl IntoIterator<Item = &'a cl_model::MediaAsset>) {
        if let (Ok(mut m), Ok(mut l)) = (self.inner.paths.write(), self.inner.lengths.write()) {
            for a in assets {
                if a.info.has_audio {
                    let path = PathBuf::from(&a.path);
                    let prev = m.get(&a.id);
                    if prev != Some(&path) {
                        if prev.is_some() {
                            // Relinked: drop audio decoded from the old file.
                            if let Ok(mut c) = self.inner.chunks.lock() {
                                let stale: Vec<Key> = c.iter().map(|(k, _)| *k).filter(|k| k.0 == a.id).collect();
                                for k in stale {
                                    c.pop(&k);
                                }
                            }
                        }
                        // New or changed path: forget failures recorded before.
                        if let Ok(mut f) = self.inner.failed.lock() {
                            f.retain(|k, _| k.0 != a.id);
                        }
                    }
                    m.insert(a.id, path);
                    let n = (a.info.duration.to_samples(48_000) + CHUNK - 1) / CHUNK;
                    l.insert(a.id, n.max(1));
                }
            }
        }
    }

    fn read_ahead(&self, media: MediaId, stream: u32, idx: i64) {
        let last = self.inner.lengths.read().ok().and_then(|l| l.get(&media).copied()).unwrap_or(idx + READ_AHEAD + 1);
        self.spawn_decodes(media, stream, idx + 1..=(idx + READ_AHEAD).min(last - 1));
    }

    /// Starts background decodes of chunks `range` that are neither cached nor in flight.
    fn spawn_decodes(&self, media: MediaId, stream: u32, range: std::ops::RangeInclusive<i64>) {
        if !self.inner.paths.read().is_ok_and(|p| p.contains_key(&media)) {
            return;
        }
        for i in range {
            let k = (media, stream, i);
            if !self.inner.claim(k) {
                continue;
            }
            let inner = self.inner.clone();
            let spawned = std::thread::Builder::new().name("pcm-read-ahead".into()).spawn(move || {
                inner.decode(k);
            });
            if spawned.is_err()
                && let Ok(mut s) = self.inner.inflight.lock()
            {
                // Release the claim so a reader decodes it itself.
                s.remove(&k);
            }
        }
    }

    fn chunk(&self, media: MediaId, stream: u32, idx: i64) -> Option<Arc<Vec<f32>>> {
        let k = (media, stream, idx);
        if let Some(c) = self.inner.cached(k) {
            return Some(c);
        }
        let c = if self.inner.claim(k) {
            self.read_ahead(media, stream, idx);
            self.inner.decode(k)
        } else {
            self.inner.wait(k)
        };
        c.or_else(|| self.inner.cached(k))
    }
}

impl PcmSource for PcmPool {
    fn prefetch(&self, media: MediaId, stream: u32, start: i64) {
        let idx = start.max(0) / CHUNK;
        let last = self.inner.lengths.read().ok().and_then(|l| l.get(&media).copied()).unwrap_or(idx + 2);
        self.spawn_decodes(media, stream, idx..=(idx + 1).min(last - 1));
    }

    fn read(&self, media: MediaId, stream: u32, start: i64, out: &mut [f32]) -> bool {
        out.fill(0.0);
        let mut complete = true;
        let last = self.inner.lengths.read().ok().and_then(|l| l.get(&media).copied());
        let frames = (out.len() / 2) as i64;
        let mut pos = start.max(0);
        let end = start + frames;
        while pos < end {
            let idx = pos / CHUNK;
            let take = ((idx + 1) * CHUNK).min(end) - pos;
            if let Some(c) = self.chunk(media, stream, idx) {
                let off = (pos - idx * CHUNK) as usize * 2;
                let dst = (pos - start) as usize * 2;
                let n = (take as usize * 2).min(c.len().saturating_sub(off));
                if n > 0 {
                    out[dst..dst + n].copy_from_slice(&c[off..off + n]);
                }
            } else if last.is_none_or(|l| idx < l) {
                // Inside the media but no data (unknown path or decode failure).
                complete = false;
            }
            pos += take;
        }
        complete
    }
}
