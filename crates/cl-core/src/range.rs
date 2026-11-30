//! Half-open time ranges `[start, start + duration)`.

use crate::time::Time;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub struct TimeRange {
    pub start: Time,
    pub duration: Time,
}

impl TimeRange {
    pub const fn new(start: Time, duration: Time) -> Self {
        Self { start, duration }
    }

    pub fn from_bounds(start: Time, end: Time) -> Self {
        Self { start, duration: if end > start { end - start } else { Time::ZERO } }
    }

    pub fn end(&self) -> Time {
        self.start + self.duration
    }

    pub fn is_empty(&self) -> bool {
        self.duration <= Time::ZERO
    }

    /// True if `t` lies in `[start, end)`.
    pub fn contains(&self, t: Time) -> bool {
        t >= self.start && t < self.end()
    }

    pub fn intersects(&self, other: &Self) -> bool {
        self.start < other.end() && other.start < self.end()
    }

    pub fn intersection(&self, other: &Self) -> Option<Self> {
        let s = self.start.max(other.start);
        let e = self.end().min(other.end());
        (e > s).then(|| Self::from_bounds(s, e))
    }

    /// Smallest range covering both.
    pub fn union(&self, other: &Self) -> Self {
        if self.is_empty() {
            return *other;
        }
        if other.is_empty() {
            return *self;
        }
        Self::from_bounds(self.start.min(other.start), self.end().max(other.end()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ops() {
        let a = TimeRange::new(Time(0), Time(10));
        let b = TimeRange::new(Time(5), Time(10));
        let c = TimeRange::new(Time(10), Time(1));
        assert!(a.intersects(&b));
        assert!(!a.intersects(&c));
        assert_eq!(a.intersection(&b), Some(TimeRange::new(Time(5), Time(5))));
        assert_eq!(a.intersection(&c), None);
        assert_eq!(a.union(&c), TimeRange::new(Time(0), Time(11)));
        assert!(a.contains(Time(0)) && !a.contains(Time(10)));
    }
}
