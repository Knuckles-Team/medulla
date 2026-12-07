//! A bounded, process-wide cache of ABox piece decisions.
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
//! The cache is an LRU bounded by [`set_decision_cache_capacity`] (default from the
//! `MEDULLA_REASONER_DECISION_CACHE_ENTRIES` setting, read once). Zero disables it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, OnceLock};

use medulla_types_contract::contract::Digest256;

/// Entries kept per kind of decision when nothing is configured.
const DEFAULT_ENTRIES: usize = 8192;

/// Sentinel: the capacity has not been set or read from the environment yet.
const UNSET: usize = usize::MAX;

static CAPACITY: AtomicUsize = AtomicUsize::new(UNSET);

/// Bound the cache to `entries` decisions per kind; `0` disables it. Shrinking evicts
/// on the next insertion.
pub fn set_decision_cache_capacity(entries: usize) {
    CAPACITY.store(entries, Ordering::Relaxed);
}

fn capacity() -> usize {
    let set = CAPACITY.load(Ordering::Relaxed);
    if set != UNSET {
        return set;
    }
    let configured = std::env::var("MEDULLA_REASONER_DECISION_CACHE_ENTRIES")
        .ok()
        .and_then(|value| value.trim().parse::<usize>().ok())
        .filter(|entries| *entries != UNSET)
        .unwrap_or(DEFAULT_ENTRIES);
    CAPACITY.store(configured, Ordering::Relaxed);
    configured
}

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

/// Run `f` on the cache. A poisoned lock means another thread panicked mid-update; the
/// cache is only an accelerator, so it is then left alone and the caller searches.
fn locked<V, T>(
    cell: &'static OnceLock<Mutex<Lru<V>>>,
    f: impl FnOnce(&mut Lru<V>) -> T,
) -> Option<T>
where
    V: Clone,
{
    let mut guard = cell.get_or_init(|| Mutex::new(Lru::new())).lock().ok()?;
    Some(f(&mut guard))
}

static CONSISTENT: OnceLock<Mutex<Lru<(bool, u64)>>> = OnceLock::new();
/// The individuals entailed to be a class, and the steps the decision cost.
type Entailed = (Vec<String>, u64);

static ENTAILED: OnceLock<Mutex<Lru<Entailed>>> = OnceLock::new();

/// The digest of the parts of one decision's input, in order.
pub(super) fn digest(parts: &[&str]) -> String {
    let mut bytes = Vec::new();
    for part in parts {
        bytes.extend_from_slice(&(part.len() as u64).to_le_bytes());
        bytes.extend_from_slice(part.as_bytes());
    }
    Digest256::sha256(&bytes).to_hex()
}

/// A cached consistency decision and the search steps it cost.
pub(super) fn consistency(key: &str) -> Option<(bool, u64)> {
    (capacity() > 0).then(|| locked(&CONSISTENT, |lru| lru.get(key)))??
}

pub(super) fn store_consistency(key: String, consistent: bool, steps: u64) {
    let capacity = capacity();
    locked(&CONSISTENT, |lru| {
        lru.put(key, (consistent, steps), capacity)
    });
}

/// The cached individuals entailed to be a class, and the search steps that cost.
pub(super) fn entailed(key: &str) -> Option<Entailed> {
    (capacity() > 0).then(|| locked(&ENTAILED, |lru| lru.get(key)))??
}

pub(super) fn store_entailed(key: String, individuals: Vec<String>, steps: u64) {
    let capacity = capacity();
    locked(&ENTAILED, |lru| {
        lru.put(key, (individuals, steps), capacity)
    });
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
    fn a_digest_covers_every_part_and_its_boundaries() {
        assert_ne!(digest(&["ab", "c"]), digest(&["a", "bc"]));
        assert_ne!(digest(&["a"]), digest(&["a", ""]));
        assert_eq!(digest(&["x", "y"]), digest(&["x", "y"]));
    }
}
