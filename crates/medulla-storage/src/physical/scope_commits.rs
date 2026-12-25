//! How often this process has committed a write to each serving scope of one open store
//! (MEDULLA-DURABLE-KERNEL-R004.8).
//!
//! A projection that found nothing to do for a scope asks again when the count has moved. The count
//! covers every commit, whatever it wrote: a new row, a purge, a rewind, a copied stream. It moves
//! after the commit, so whoever reads the count first and the store afterwards misses nothing. A
//! store that is opened counts from a number no other opening in this process had, so the count of
//! a restored or reopened store never reads as an old one.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use super::root::STORE_LOCK_POISONED;

/// The commits of each scope since the store was opened.
pub(crate) struct ScopeCommits {
    first: u64,
    commits: Mutex<HashMap<String, u64>>,
}

impl Default for ScopeCommits {
    fn default() -> Self {
        static OPENED: AtomicU64 = AtomicU64::new(0);
        Self {
            first: OPENED.fetch_add(1, Ordering::Relaxed) << 32,
            commits: Mutex::default(),
        }
    }
}

impl ScopeCommits {
    pub(crate) fn of(&self, scope: &str) -> u64 {
        let commits = self.commits.lock().expect(STORE_LOCK_POISONED);
        self.first + commits.get(scope).copied().unwrap_or(0)
    }
}

/// The scopes one write transaction serves.
pub(crate) struct ServedScopes {
    commits: Arc<ScopeCommits>,
    scopes: Mutex<Vec<String>>,
}

impl ServedScopes {
    pub(crate) fn new(commits: Arc<ScopeCommits>) -> Self {
        Self {
            commits,
            scopes: Mutex::default(),
        }
    }

    pub(crate) fn serve(&self, scope: String) {
        let mut scopes = self.scopes.lock().expect(STORE_LOCK_POISONED);
        scopes.push(scope);
    }

    /// The transaction ended in a commit. A commit that reports an error counts too: whether it is
    /// durable is then unknown.
    pub(crate) fn committed(self) {
        let scopes = self.scopes.into_inner().expect(STORE_LOCK_POISONED);
        let mut commits = self.commits.commits.lock().expect(STORE_LOCK_POISONED);
        for scope in scopes {
            *commits.entry(scope).or_default() += 1;
        }
    }
}
