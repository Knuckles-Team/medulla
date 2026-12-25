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
use medulla_types_contract::reasoning_pause_machine::{ReasoningPauseEvent, ReasoningPauseState};

/// The longest wait.
pub(super) const LONGEST_MS: u64 = 8 * CLAIM_LEASE_MS;

#[derive(Clone, Copy)]
struct Pause {
    state: ReasoningPauseState,
    until_ms: u64,
    length_ms: u64,
}

/// The graphs that do not follow. One without an entry does.
fn paused() -> std::sync::MutexGuard<'static, HashMap<String, Pause>> {
    static PAUSED: OnceLock<Mutex<HashMap<String, Pause>>> = OnceLock::new();
    PAUSED
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// Whether the worker still waits on the graph. A deadline that has passed ends the wait here,
/// whoever began it.
pub(super) fn waits(graph_fname: &str, now_ms: u64) -> bool {
    let mut paused = paused();
    let Some(pause) = paused.get_mut(graph_fname) else {
        return false;
    };
    if pause.state == ReasoningPauseState::Paused {
        let passed = now_ms >= pause.until_ms;
        pause.state = moved(pause.state, ReasoningPauseEvent::Elapse, passed);
    }
    pause.state == ReasoningPauseState::Paused
}

/// The worker stopped on the graph: wait, longer than the time before.
pub(super) fn after_stop(graph_fname: &str, now_ms: u64) {
    let mut paused = paused();
    let before = paused.get(graph_fname);
    let length_ms = before.map_or(CLAIM_LEASE_MS, |pause| {
        pause.length_ms.saturating_mul(2).min(LONGEST_MS)
    });
    let from = before.map_or(ReasoningPauseState::Following, |pause| pause.state);
    let pause = Pause {
        state: moved(from, ReasoningPauseEvent::Stop, false),
        until_ms: now_ms.saturating_add(length_ms).saturating_add(1),
        length_ms,
    };
    paused.insert(graph_fname.to_string(), pause);
}

/// The worker reached the end of its rows.
pub(super) fn clear(graph_fname: &str) {
    let mut paused = paused();
    if let Some(pause) = paused.get_mut(graph_fname) {
        pause.state = moved(pause.state, ReasoningPauseEvent::ReachEnd, false);
        if pause.state == ReasoningPauseState::Following {
            paused.remove(graph_fname);
        }
    }
}

/// The state after `event`. A refused one leaves the state and is reported: a wait must not
/// stop the worker.
fn moved(
    from: ReasoningPauseState,
    event: ReasoningPauseEvent,
    deadline_passed: bool,
) -> ReasoningPauseState {
    from.apply(event, deadline_passed)
        .unwrap_or_else(|refused| {
            tracing::error!(%refused, "the pause of a reasoning image was not moved");
            from
        })
}
