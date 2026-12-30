//! Autosave scheduling: debounce 1.5 s after the last commit, plus a hard
//! flush 30 s after the first unsaved change (§6.9). Pure logic over
//! millisecond timestamps so it is deterministic in tests.

pub const DEBOUNCE_MS: u64 = 1500;
pub const HARD_FLUSH_MS: u64 = 30_000;

#[derive(Debug, Clone, Default)]
pub struct AutosaveScheduler {
    first_dirty: Option<u64>,
    last_commit: Option<u64>,
    debounce_ms: u64,
    hard_ms: u64,
}

impl AutosaveScheduler {
    pub fn new() -> Self {
        Self::with_intervals(DEBOUNCE_MS, HARD_FLUSH_MS)
    }

    pub fn with_intervals(debounce_ms: u64, hard_ms: u64) -> Self {
        Self { first_dirty: None, last_commit: None, debounce_ms, hard_ms }
    }

    /// Takes over the intervals of `other`; unsaved edits stay noted.
    pub fn set_intervals(&mut self, other: Self) {
        (self.debounce_ms, self.hard_ms) = (other.debounce_ms, other.hard_ms);
    }

    /// Records a committed edit at `now`.
    pub fn on_commit(&mut self, now: u64) {
        self.first_dirty.get_or_insert(now);
        self.last_commit = Some(now);
    }

    /// When the next save is due (`None` when clean).
    pub fn due_at(&self) -> Option<u64> {
        let first = self.first_dirty?;
        let last = self.last_commit.unwrap_or(first);
        Some((last + self.debounce_ms).min(first + self.hard_ms))
    }

    pub fn is_due(&self, now: u64) -> bool {
        self.due_at().is_some_and(|t| now >= t)
    }

    pub fn is_dirty(&self) -> bool {
        self.first_dirty.is_some()
    }

    /// Marks the state saved.
    pub fn on_saved(&mut self) {
        self.first_dirty = None;
        self.last_commit = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debounce_and_hard_flush() {
        let mut s = AutosaveScheduler::new();
        assert!(!s.is_due(0));
        s.on_commit(0);
        assert!(!s.is_due(1000));
        assert!(s.is_due(1500));
        // Continuous edits every second: debounce never fires, hard flush at 30 s.
        let mut s = AutosaveScheduler::new();
        for t in (0..40_000).step_by(1000) {
            s.on_commit(t);
            if s.is_due(t + 1) {
                assert_eq!(t, 30_000);
                s.on_saved();
                break;
            }
        }
        assert!(!s.is_dirty());
    }
}
