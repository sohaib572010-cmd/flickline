//! Byte-bounded LRU frame cache (§10.3). Entries that the current render
//! needs are protected by recency (they were just touched).

use cl_render::SourceFrame;
use std::hash::Hash;
use std::sync::Arc;

#[derive(Debug)]
pub struct FrameCache<K: Hash + Eq> {
    lru: lru::LruCache<K, Arc<SourceFrame>>,
    bytes: usize,
    budget: usize,
    hits: u64,
    misses: u64,
}

impl<K: Hash + Eq + Clone> FrameCache<K> {
    pub fn new(budget: usize) -> Self {
        Self { lru: lru::LruCache::unbounded(), bytes: 0, budget, hits: 0, misses: 0 }
    }

    pub fn get(&mut self, k: &K) -> Option<Arc<SourceFrame>> {
        let r = self.lru.get(k).cloned();
        if r.is_some() {
            self.hits += 1;
        } else {
            self.misses += 1;
        }
        r
    }

    pub fn contains(&self, k: &K) -> bool {
        self.lru.contains(k)
    }

    pub fn put(&mut self, k: K, f: Arc<SourceFrame>) {
        self.bytes += f.byte_size();
        if let Some(old) = self.lru.put(k, f) {
            self.bytes -= old.byte_size();
        }
        while self.bytes > self.budget && self.lru.len() > 1 {
            if let Some((_, old)) = self.lru.pop_lru() {
                self.bytes -= old.byte_size();
            }
        }
    }

    pub fn set_budget(&mut self, budget: usize) {
        self.budget = budget;
    }

    pub fn bytes(&self) -> usize {
        self.bytes
    }

    pub fn stats(&self) -> (u64, u64) {
        (self.hits, self.misses)
    }

    pub fn clear(&mut self) {
        self.lru.clear();
        self.bytes = 0;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use cl_render::SourceData;

    fn f(n: usize) -> Arc<SourceFrame> {
        Arc::new(SourceFrame { key: n as u64, width: 1, height: 1, data: SourceData::Rgba8 { data: vec![0; n] } })
    }

    #[test]
    fn evicts_by_bytes() {
        let mut c = FrameCache::new(100);
        c.put(1, f(40));
        c.put(2, f(40));
        assert!(c.get(&1).is_some());
        c.put(3, f(40));
        assert!(c.contains(&1) && c.contains(&3) && !c.contains(&2));
        assert_eq!(c.bytes(), 80);
    }
}
