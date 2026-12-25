//! Which graphs the worker looks at, and when (MEDULLA-DURABLE-KERNEL-R086.19).
//!
//! A look at a graph reads its catalog record and the state of its outbox. So a graph is looked at
//! for a reason only: it became resident, a commit added a wake-up to its outbox, or the look
//! before left something open. While nothing happens the worker compares two numbers now and then,
//! whatever the number of graphs is.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;
use std::time::Duration;

use medulla_server_api::state::ServerState;
use medulla_transaction::OutboxArrivals;
use tokio::sync::{Notify, RwLock};

use super::{current_time_ms, process_graphs, ProjectionContext, CLAIM_LEASE_MS, TOPIC};

/// The longest wait before the two numbers are compared again.
const CHECK_MS: u64 = 5_000;

/// The first and the longest wait before a graph that left something open is looked at again.
const FIRST_RETRY_MS: u64 = 250;
const LONGEST_RETRY_MS: u64 = 8_000;

/// What one look at a graph came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Visit {
    /// Every wake-up of the graph is projected, or the graph is gone.
    Done,
    /// Wake-ups were projected, and there may be more.
    Progressed,
    /// Something is open that could not be done now.
    Later,
}

impl Visit {
    pub(super) fn progressed(self) -> bool {
        self == Self::Progressed
    }
}

/// The looks of one sweep, by the stored name of the graph.
pub(super) struct Swept(pub(super) Vec<(String, Visit)>);

impl Swept {
    pub(super) fn progressed(&self) -> bool {
        self.0.iter().any(|(_, visit)| visit.progressed())
    }
}

/// A look that is planned for a time.
#[derive(Clone, Copy)]
struct Planned {
    at_ms: u64,
    wait_ms: u64,
}

/// The graphs to look at. All names are the stored ones.
#[derive(Default)]
struct Agenda {
    due: BTreeSet<String>,
    later: BTreeMap<String, Planned>,
    /// The time of the second look at a graph that became resident.
    second: BTreeMap<String, u64>,
    /// The resident graphs that had their first look planned: name and incarnation.
    known: HashMap<String, (String, String)>,
    /// The state of the registry `known` was made from.
    entered: Option<u64>,
    /// How many graphs were looked at so far.
    looks: u64,
}

impl Agenda {
    /// Plan a look at each graph that became resident since the last call. It also plans a second
    /// one after a lease term: a process that ended may have left leases on wake-ups of the graph,
    /// and the first look can not tell these from finished ones.
    fn meet(&mut self, state: &ServerState, now_ms: u64) {
        let entered = state.registry.entered();
        if self.entered == Some(entered) {
            return;
        }
        self.entered = Some(entered);
        let mut known = HashMap::new();
        state.registry.for_each_entry(|entry| {
            let stored = medulla_kernel::persist::sanitize(&entry.name);
            let this = (entry.name.clone(), entry.incarnation_id.clone());
            if self.known.get(&stored) != Some(&this) {
                self.due.insert(stored.clone());
                let ended = now_ms.saturating_add(CLAIM_LEASE_MS).saturating_add(1);
                self.second.insert(stored.clone(), ended);
            }
            known.insert(stored, this);
        });
        self.known = known;
    }

    /// Move the planned looks whose time has come to the due ones.
    fn ripen(&mut self, now_ms: u64) {
        let due = &mut self.due;
        self.second.retain(|name, at_ms| {
            let waits = *at_ms > now_ms;
            if !waits {
                due.insert(name.clone());
            }
            waits
        });
        // `wait_ms` stays with the graph until a look finds nothing open.
        for (name, planned) in &mut self.later {
            if planned.at_ms <= now_ms {
                planned.at_ms = u64::MAX;
                due.insert(name.clone());
            }
        }
    }

    /// The graphs that are due and resident. One that is not resident has its first look again
    /// when it is opened.
    fn take(&mut self, state: &ServerState) -> Vec<medulla_core::registry::GraphHandle> {
        let mut graphs = Vec::new();
        for stored in std::mem::take(&mut self.due) {
            let held = self
                .known
                .get(&stored)
                .and_then(|(name, _)| state.registry.handle(name));
            match held {
                Some(held) => graphs.push(held),
                None => {
                    self.known.remove(&stored);
                    self.later.remove(&stored);
                    self.second.remove(&stored);
                }
            }
        }
        self.looks += graphs.len() as u64;
        graphs
    }

    /// Plan the next look at each graph by what this one came to.
    fn note(&mut self, swept: Swept, now_ms: u64) {
        let progressed = swept.progressed();
        for (name, visit) in swept.0 {
            let ripe = self
                .later
                .get(&name)
                .is_some_and(|planned| planned.at_ms == u64::MAX);
            match visit {
                Visit::Progressed => {
                    self.due.insert(name);
                }
                Visit::Done if ripe => {
                    self.later.remove(&name);
                }
                Visit::Done => {}
                Visit::Later => {
                    let before = self.later.get(&name).map_or(0, |planned| planned.wait_ms);
                    // The budget of a sweep that made progress may be all that was missing.
                    let wait_ms = if before == 0 || progressed {
                        FIRST_RETRY_MS
                    } else {
                        before.saturating_mul(2).min(LONGEST_RETRY_MS)
                    };
                    let at_ms = now_ms.saturating_add(wait_ms);
                    self.later.insert(name, Planned { at_ms, wait_ms });
                }
            }
        }
    }

    /// How long the worker may wait when nobody wakes it.
    fn wait(&self, now_ms: u64) -> Duration {
        if !self.due.is_empty() {
            return Duration::ZERO;
        }
        let planned = self.later.values().map(|planned| planned.at_ms);
        let next = planned.chain(self.second.values().copied()).min();
        let next = next.map_or(CHECK_MS, |at| at.saturating_sub(now_ms));
        Duration::from_millis(next.min(CHECK_MS))
    }
}

pub(super) async fn run(state: Arc<RwLock<ServerState>>) {
    let woken = Arc::new(Notify::new());
    let wake = Arc::clone(&woken);
    // Before the first pass, so a commit beside it is not missed.
    let arrivals = OutboxArrivals::follow(TOPIC, move || wake.notify_one());
    let mut agenda = Agenda::default();
    let mut turns = 0_u64;
    loop {
        turns += 1;
        medulla_observe::spawn::progress(
            medulla_observe::registry::tasks::ProgressCursor::Counter(turns),
            turns,
        );
        let wait = turn(&state, &arrivals, &mut agenda, current_time_ms).await;
        if wait > Duration::ZERO {
            sleep(&woken, wait).await;
        }
    }
}

/// Wait for a commit, for `wait` at most. A commit since the last look has left its wake-up here,
/// so the worker does not sleep over it.
async fn sleep(woken: &Notify, wait: Duration) {
    tokio::select! {
        () = woken.notified() => {}
        () = medulla_observe::spawn::idle(wait) => {}
    }
}

/// Look at the graphs that are due. Returns how long to wait for the next turn at most.
async fn turn(
    state: &Arc<RwLock<ServerState>>,
    arrivals: &OutboxArrivals,
    agenda: &mut Agenda,
    clock: fn() -> u64,
) -> Duration {
    let now_ms = clock();
    let context = {
        let state = state.read().await;
        let Some(persistence) = state.persistence.clone() else {
            return Duration::from_secs(1);
        };
        // The names are taken before the rows are read: a commit from here on names its graph
        // again.
        agenda.due.extend(arrivals.take());
        agenda.meet(&state, now_ms);
        if arrivals.lost_some() {
            agenda.due.extend(agenda.known.keys().cloned());
        }
        agenda.ripen(now_ms);
        if agenda.due.is_empty() {
            return agenda.wait(now_ms);
        }
        ProjectionContext {
            persistence,
            persist_dir: state.persist_dir.clone(),
            graphs: agenda.take(&state),
            clock,
        }
    };
    let swept = process_graphs(&context).await;
    // The context holds its graphs in memory, and a graph that is held never leaves it
    // (MEDULLA-DURABLE-KERNEL-R086.2).
    drop(context);
    agenda.note(swept, clock());
    agenda.wait(clock())
}

#[cfg(test)]
mod tests;
