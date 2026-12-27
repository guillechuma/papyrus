//! Small, byte-budgeted caches for decoded images. The current paper's figures are
//! one unit: allow a single oversized set while displayed, never a backlog of them.

use crate::worker::Shown;
use rune::Pixels;
use std::cell::Cell;
use std::collections::HashMap;
use std::hash::Hash;

pub type Previews = Cache<(i64, usize), Option<Pixels>>;
/// By paper, and the link in its PDF: the page it is on, and its left and top there.
pub type LinkAt = (i64, usize, [i32; 2]);
pub type Links = Cache<LinkAt, Option<Linked>>;
pub type Figures = Cache<i64, Result<Vec<Shown>, String>>;

const MIB: usize = 1024 * 1024;
const PREVIEW_BYTES: usize = if crate::phone::MOBILE { 12 } else { 32 } * MIB;
const FIGURE_BYTES: usize = if crate::phone::MOBILE { 32 } else { 96 } * MIB;

fn bytes(px: &Pixels) -> usize {
    let (w, h) = px.size();
    w as usize * h as usize * 4
}

impl Previews {
    pub fn previews() -> Self {
        Self::new(PREVIEW_BYTES, 32, |p| p.as_ref().map_or(0, bytes))
    }

    pub fn finish(&mut self, key: (i64, usize), px: Option<Pixels>) {
        self.insert(key, px.filter(|p| bytes(p) <= PREVIEW_BYTES));
    }
}

/// What a link inside a PDF leads to.
pub struct Linked {
    pub pixels: Pixels,
    /// The figure it is, when it is one.
    pub figure: Option<String>,
    /// How wide it is on its page, in points.
    pub points: f32,
}

impl Links {
    pub fn links() -> Self {
        Self::new(PREVIEW_BYTES, 64, |l| l.as_ref().map_or(0, |l| bytes(&l.pixels)))
    }
}

impl Figures {
    pub fn figures() -> Self {
        Self::new(FIGURE_BYTES, 6, |r| r.iter().flatten().map(|f| bytes(&f.pixels)).sum())
    }
}

struct Entry<V> {
    value: V,
    bytes: usize,
    used: Cell<u64>,
}

pub struct Cache<K, V> {
    entries: HashMap<K, Entry<V>>,
    clock: Cell<u64>,
    budget: usize,
    limit: usize,
    weight: fn(&V) -> usize,
}

impl<K: Eq + Hash + Copy, V> Cache<K, V> {
    fn new(budget: usize, limit: usize, weight: fn(&V) -> usize) -> Self {
        Self { entries: HashMap::new(), clock: Cell::new(0), budget, limit, weight }
    }

    fn tick(&self) -> u64 {
        self.clock.set(self.clock.get() + 1);
        self.clock.get()
    }

    pub fn get(&self, key: &K) -> Option<&V> {
        let entry = self.entries.get(key)?;
        entry.used.set(self.tick());
        Some(&entry.value)
    }

    pub fn insert(&mut self, key: K, value: V) {
        let bytes = (self.weight)(&value);
        self.entries.insert(key, Entry { value, bytes, used: Cell::new(self.tick()) });
        let mut total: usize = self.entries.values().map(|e| e.bytes).sum();
        while self.entries.len() > 1 && (self.entries.len() > self.limit || total > self.budget) {
            let (&oldest, entry) = self.entries.iter().min_by_key(|(_, e)| e.used.get()).unwrap();
            total -= entry.bytes;
            self.entries.remove(&oldest);
        }
    }

    pub fn remove(&mut self, key: &K) {
        self.entries.remove(key);
    }

    pub fn retain(&mut self, keep: impl Fn(&K, &V) -> bool) {
        self.entries.retain(|k, entry| keep(k, &entry.value));
    }

    pub fn release_oversized(&mut self, active: Option<K>) {
        let budget = self.budget;
        self.entries.retain(|k, e| Some(*k) == active || e.bytes <= budget);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evicts_by_recency_size_and_count() {
        let mut cache = Cache::new(10, 2, |n| *n);
        cache.insert(1, 5);
        cache.insert(2, 5);
        assert_eq!(cache.get(&1), Some(&5));
        cache.insert(3, 0);
        assert!(cache.get(&2).is_none());
        cache.insert(3, 6);
        assert!(cache.get(&1).is_none());
        cache.insert(4, 12);
        assert!(cache.get(&3).is_none());
        cache.release_oversized(Some(4));
        assert_eq!(cache.get(&4), Some(&12));
        cache.release_oversized(Some(5));
        assert!(cache.get(&4).is_none());
    }
}
