//! Frame transport (ADR-0007): a small ring of recent packets with a
//! condition variable. The Tauri `cl-frame://localhost/next?after=<seq>`
//! handler long-polls [`FrameSlot::next_after`]; other transports (WebSocket)
//! can consume the same slot.

use crate::packet::{FLAG_FLUSH, FLAG_PAUSED, FLAG_SCRUB, FramePacket};
use std::collections::VecDeque;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

const KEEP: usize = 8;

#[derive(Debug, Default)]
struct Inner {
    ring: VecDeque<Arc<FramePacket>>,
    closed: bool,
}

/// Shared frame slot between the producer (render thread) and consumers.
#[derive(Debug, Default, Clone)]
pub struct FrameSlot {
    inner: Arc<(Mutex<Inner>, Condvar)>,
}

impl FrameSlot {
    pub fn new() -> Self {
        Self::default()
    }

    /// Publishes a packet (drops the oldest beyond 8).
    pub fn push(&self, p: FramePacket) {
        let (m, cv) = &*self.inner;
        if let Ok(mut g) = m.lock() {
            g.ring.push_back(Arc::new(p));
            while g.ring.len() > KEEP {
                g.ring.pop_front();
            }
        }
        cv.notify_all();
    }

    /// Drops queued frames (e.g. stale pre-edit lookahead frames during playback).
    pub fn clear(&self) {
        if let Ok(mut g) = self.inner.0.lock() {
            g.ring.clear();
        }
    }

    /// First packet with `seq > after` during playback, or the *latest* packet
    /// when paused/scrubbing/flushed so interactive edits never lag behind
    /// stale intermediate frames in the ring.
    pub fn next_after(&self, after: u64, timeout: Duration) -> Option<Arc<FramePacket>> {
        let (m, cv) = &*self.inner;
        let mut g = m.lock().ok()?;
        let deadline = std::time::Instant::now() + timeout;
        loop {
            if let Some(back) = g.ring.back()
                && back.seq() > after
                && (back.flags() & (FLAG_PAUSED | FLAG_SCRUB | FLAG_FLUSH)) != 0
            {
                return Some(back.clone());
            }
            if let Some(p) = g.ring.iter().find(|p| p.seq() > after) {
                return Some(p.clone());
            }
            if g.closed {
                return None;
            }
            let now = std::time::Instant::now();
            if now >= deadline {
                return None;
            }
            g = cv.wait_timeout(g, deadline - now).ok()?.0;
        }
    }

    /// Latest packet (paused-frame refresh after reconnect).
    pub fn latest(&self) -> Option<Arc<FramePacket>> {
        self.inner.0.lock().ok()?.ring.back().cloned()
    }

    pub fn close(&self) {
        if let Ok(mut g) = self.inner.0.lock() {
            g.closed = true;
        }
        self.inner.1.notify_all();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn long_poll() {
        let s = FrameSlot::new();
        assert!(s.next_after(0, Duration::from_millis(5)).is_none());
        let s2 = s.clone();
        let h = std::thread::spawn(move || s2.next_after(0, Duration::from_secs(2)).map(|p| p.seq()));
        std::thread::sleep(Duration::from_millis(20));
        s.push(FramePacket::new(1, 0, 0, 2, 2, 8, 4, 0, 0, &[]));
        assert_eq!(h.join().ok().flatten(), Some(1));
        for i in 2..20 {
            s.push(FramePacket::new(i, 0, 0, 2, 2, 8, 4, 0, 0, &[]));
        }
        // Ring keeps the last 8: a consumer that fell behind skips ahead.
        assert_eq!(s.next_after(1, Duration::ZERO).map(|p| p.seq()), Some(12));
        assert_eq!(s.latest().map(|p| p.seq()), Some(19));
        // Clearing discards stale lookahead frames before publishing a flushed edit frame.
        s.clear();
        assert!(s.latest().is_none());
        s.push(FramePacket::new(20, 100, FLAG_FLUSH, 2, 2, 8, 4, 0, 0, &[]));
        assert_eq!(s.next_after(12, Duration::ZERO).map(|p| p.seq()), Some(20));
    }
}
