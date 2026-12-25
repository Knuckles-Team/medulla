//! When the worker asks a graph for rows, and how it waits after it had to stop on one.
//!
//! A worker that stops holds the leases of the rows it did not reach, and after a restart the
//! leases of the ended process still run. Claiming again before they end returns later rows only.
//! Applied to the image, these put it ahead of the rows that come back, which it then refuses as
//! stale. So the graph is left alone until every lease has ended. A graph that keeps failing waits
//! twice as long each time, up to a bound, and a wait writes nothing.
//!
//! A graph without anything to do is asked again after a write to it, and in any case after the
//! length of a lease.

use std::sync::{Mutex, OnceLock, PoisonError};

use medulla_server_api::outbox_follower::{Follower, Followers, Waits};

use super::CLAIM_LEASE_MS;

const WAITS: Waits = Waits {
    first_ms: CLAIM_LEASE_MS + 1,
    longest_ms: 8 * CLAIM_LEASE_MS + 1,
    quiet_ms: CLAIM_LEASE_MS,
};

/// Work with the standing on one graph.
fn standing<T>(graph_fname: &str, work: impl FnOnce(&mut Follower) -> T) -> T {
    let mut followers = followers();
    work(followers.of(graph_fname))
}

fn followers() -> std::sync::MutexGuard<'static, Followers> {
    static FOLLOWERS: OnceLock<Mutex<Followers>> = OnceLock::new();
    FOLLOWERS
        .get_or_init(|| Mutex::new(Followers::new(WAITS)))
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Whether the worker asks the graph for rows now. `writes` is the count of the committed writes
/// to the graph. A deadline that has passed ends a wait here, whoever began it.
pub(super) fn asks(graph_fname: &str, writes: Option<u64>, now_ms: u64) -> bool {
    standing(graph_fname, |follower| follower.asks(writes, now_ms))
}

/// The claim proved that the graph has nothing to do before `idle_until_ms`.
pub(super) fn after_nothing(
    graph_fname: &str,
    writes: Option<u64>,
    idle_until_ms: u64,
    now_ms: u64,
) {
    standing(graph_fname, |follower| {
        follower.find_nothing(writes, idle_until_ms, now_ms);
    });
}

/// The worker stopped on the graph: wait, longer than the time before.
pub(super) fn after_stop(graph_fname: &str, now_ms: u64) {
    standing(graph_fname, |follower| follower.stop(now_ms, false, 0));
}

/// The worker reached the end of its rows.
pub(super) fn clear(graph_fname: &str) {
    standing(graph_fname, Follower::reach_end);
}

/// The graph of this name is another one now.
pub(super) fn forget(graph_fname: &str) {
    followers().forget(graph_fname);
}
