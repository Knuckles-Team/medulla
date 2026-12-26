//! A bounded cache of ABox piece decisions, owned by one reasoner instance.
//!
//! The core ontology and its assertions are immutable for a build, so every reasoning
//! call decides the same pieces again. A decision is a pure function of the piece's
//! content: its TBox module (digest of the module's axioms), its assertions (digest of
//! the class, role, `sameAs` and `differentFrom` assertions and the individual set), and,
//! for an instance check, the class asked about and the individuals asked. The key is the
//! digest of exactly those inputs, so a hit answers what the search would answer; a
//! search that spent its budget or was interrupted is never stored. A hit charges the
//! steps the search cost to the caller's budget, so a bounded check is exhausted exactly
//! when the search would have been, whatever the cache holds.
//!
//! The cache is an LRU whose capacity is a field of the reasoner configuration
//! ([`super::ReasonerConfig::decision_cache_entries`]), fixed when the cache is created.
//! Zero disables it. Nothing here is process-global: each [`super::TableauReasoner`]
//! owns its cache, and a test builds its own.

use std::collections::HashMap;
use std::sync::{Mutex, MutexGuard};

use medulla_method_contract::contract::Digest256;

struct Lru<V> {
    entries: HashMap<String, (V, u64)>,
    clock: u64,
}

impl<V: Clone> Lru<V> {
    fn new() -> Self {
        Self {
            entries: HashMap::new(),
            clock: 0,
        }
    }

    fn get(&mut self, key: &str) -> Option<V> {
        self.clock += 1;
        let clock = self.clock;
        let (value, used) = self.entries.get_mut(key)?;
        *used = clock;
        Some(value.clone())
    }

    fn put(&mut self, key: String, value: V, capacity: usize) {
        if capacity == 0 {
            self.entries.clear();
            return;
        }
        self.clock += 1;
        while self.entries.len() >= capacity && !self.entries.contains_key(&key) {
            let Some(oldest) = self
                .entries
                .iter()
                .min_by_key(|(_, (_, used))| *used)
                .map(|(key, _)| key.clone())
            else {
                break;
            };
            self.entries.remove(&oldest);
        }
        self.entries.insert(key, (value, self.clock));
    }
}

/// The individuals entailed to be a class, and the steps the decision cost.
type Entailed = (Vec<String>, u64);

/// The decisions one reasoner instance remembers.
pub(super) struct DecisionCache {
    capacity: usize,
    consistent: Mutex<Lru<(bool, u64)>>,
    entailed: Mutex<Lru<Entailed>>,
}

impl DecisionCache {
    /// A cache holding up to `capacity` decisions of each kind; `0` keeps nothing.
    pub(super) fn new(capacity: usize) -> Self {
        Self {
            capacity,
            consistent: Mutex::new(Lru::new()),
            entailed: Mutex::new(Lru::new()),
        }
    }

    /// The configured bound per kind of decision. Test-only observability: the library
    /// reads the field directly; only the tests assert on the accessor.
    #[cfg(test)]
    pub(super) fn capacity(&self) -> usize {
        self.capacity
    }

    /// A poisoned lock means another thread panicked mid-update; the cache is only an
    /// accelerator, so it is then left alone and the caller searches.
    fn locked<V>(cell: &Mutex<Lru<V>>) -> Option<MutexGuard<'_, Lru<V>>> {
        cell.lock().ok()
    }

    /// How many consistency decisions are held.
    #[cfg(test)]
    pub(super) fn consistency_len(&self) -> usize {
        self.consistent.lock().map_or(0, |lru| lru.entries.len())
    }

    /// A cached consistency decision and the search steps it cost.
    pub(super) fn consistency(&self, key: &str) -> Option<(bool, u64)> {
        if self.capacity == 0 {
            return None;
        }
        Self::locked(&self.consistent)?.get(key)
    }

    pub(super) fn store_consistency(&self, key: String, consistent: bool, steps: u64) {
        if let Some(mut lru) = Self::locked(&self.consistent) {
            lru.put(key, (consistent, steps), self.capacity);
        }
    }

    /// The cached individuals entailed to be a class, and the search steps that cost.
    pub(super) fn entailed(&self, key: &str) -> Option<Entailed> {
        if self.capacity == 0 {
            return None;
        }
        Self::locked(&self.entailed)?.get(key)
    }

    pub(super) fn store_entailed(&self, key: String, individuals: Vec<String>, steps: u64) {
        if let Some(mut lru) = Self::locked(&self.entailed) {
            lru.put(key, (individuals, steps), self.capacity);
        }
    }
}

/// The digest of the parts of one decision's input, in order.
pub(super) fn digest(parts: &[&str]) -> String {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    Digest256::sha256(&bytes).to_hex()
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn the_cache_is_bounded_and_evicts_the_least_recently_used() {
        let mut lru: Lru<u8> = Lru::new();
        lru.put("a".into(), 1, 2);
        lru.put("b".into(), 2, 2);
        assert_eq!(lru.get("a"), Some(1));
        lru.put("c".into(), 3, 2);
        assert_eq!(lru.entries.len(), 2);
        assert_eq!(lru.get("b"), None, "the least recently used entry goes");
        assert_eq!(lru.get("a"), Some(1));
        assert_eq!(lru.get("c"), Some(3));
        lru.put("d".into(), 4, 0);
        assert!(lru.entries.is_empty(), "a zero capacity keeps nothing");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn each_cache_keeps_its_own_decisions_and_zero_keeps_none() {
        let first = DecisionCache::new(4);
        let second = DecisionCache::new(4);
        assert_eq!(
            first.capacity(),
            4,
            "the configured bound is the cache's bound"
        );
        first.store_consistency("k".into(), true, 7);
        assert_eq!(first.consistency("k"), Some((true, 7)));
        assert_eq!(
            second.consistency("k"),
            None,
            "no state is shared between caches"
        );
        let off = DecisionCache::new(0);
        assert_eq!(off.capacity(), 0);
        off.store_entailed("k".into(), vec!["a".into()], 1);
        assert_eq!(off.entailed("k"), None);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R010.3
    #[test]
    fn a_digest_covers_every_part_and_its_boundaries() {
        assert_ne!(digest(&["ab", "c"]), digest(&["a", "bc"]));
        assert_ne!(digest(&["a"]), digest(&["a", ""]));
        assert_eq!(digest(&["x", "y"]), digest(&["x", "y"]));
    }
}
