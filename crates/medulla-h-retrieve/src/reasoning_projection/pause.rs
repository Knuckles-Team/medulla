//! How the worker waits after it had to stop on a graph.
//!
//! A worker that stops holds the leases of the rows it did not reach, and after a restart the
//! leases of the ended process still run. Claiming again before they end returns later rows only.
//! Applied to the image, these put it ahead of the rows that come back, which it then refuses as
//! stale. So the graph is left alone until every lease has ended. A graph that keeps failing waits
//! twice as long each time, up to a bound, and a wait writes nothing.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::CLAIM_LEASE_MS;

/// The longest wait.
pub(super) const LONGEST_MS: u64 = 8 * CLAIM_LEASE_MS;

#[derive(Clone, Copy)]
struct Pause {
    until_ms: u64,
    length_ms: u64,
}

fn paused() -> std::sync::MutexGuard<'static, HashMap<String, Pause>> {
    static PAUSED: OnceLock<Mutex<HashMap<String, Pause>>> = OnceLock::new();
    PAUSED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Whether the worker still waits on the graph.
pub(super) fn waits(graph_fname: &str, now_ms: u64) -> bool {
    paused()
        .get(graph_fname)
        .is_some_and(|pause| now_ms < pause.until_ms)
}

/// The worker stopped on the graph: wait, longer than the time before.
pub(super) fn after_stop(graph_fname: &str, now_ms: u64) {
    let mut paused = paused();
    let length_ms = paused.get(graph_fname).map_or(CLAIM_LEASE_MS, |pause| {
        pause.length_ms.saturating_mul(2).min(LONGEST_MS)
    });
    let until_ms = now_ms.saturating_add(length_ms).saturating_add(1);
    let pause = Pause {
        until_ms,
        length_ms,
    };
    paused.insert(graph_fname.to_string(), pause);
}

/// The worker reached the end of its rows.
pub(super) fn clear(graph_fname: &str) {
    paused().remove(graph_fname);
}
