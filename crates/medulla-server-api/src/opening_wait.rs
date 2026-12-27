//! The short wait of a call for its graphs while they are still being loaded: for its own graph
//! (MEDULLA-DURABLE-KERNEL-R086.12) and, in a read, for the others it reads
//! (MEDULLA-DURABLE-KERNEL-R086.18).
//!
//! A connection gives each call one [`OpeningWait`]. The call waits at its own boundary, where it
//! holds no lane and no lock and has changed nothing. A call that a handler sends to the engine
//! again runs inside the first one and may hold a lane, so it never waits.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use medulla_core::registry::MaterializationPhase;
use medulla_observe::lifecycle::Lifecycle;
use tokio::sync::{OwnedSemaphorePermit, RwLock, Semaphore};
use tokio::time::Instant;

use crate::state::ServerState;

/// The longest wait of one call.
pub const LONGEST: Duration = Duration::from_secs(5);

/// The pause a refused caller is told to make before it repeats the call.
pub const RETRY_AFTER_MS: u64 = 1_000;

/// How far a graph is.
pub enum Opening {
    /// Complete, unknown, or not loadable: no wait changes the answer.
    Settled,
    /// Known to the catalog and not in memory.
    Closed,
    /// In memory without all of its rows.
    Loading,
}

/// How far `graph` is.
pub fn opening(state: &ServerState, graph: &str) -> Opening {
    let registry = &state.registry;
    let failed = registry
        .materialization_manifest(graph)
        .is_some_and(|manifest| manifest.phase == MaterializationPhase::Failed);
    if failed
        || registry.get(graph).is_some()
        || !registry.exists(graph)
        || registry.unreadable(graph).is_some()
    {
        Opening::Settled
    } else if registry.is_resident(graph) {
        Opening::Loading
    } else {
        Opening::Closed
    }
}

/// Wait until none of `graphs` is in memory without all of its rows, for as long as the running
/// call may wait. The caller holds no lane and no lock.
pub async fn until_loaded(state: &Arc<RwLock<ServerState>>, tenant: &str, graphs: &[String]) {
    let Some(wait) = of_this_call() else {
        return;
    };
    let loading = |state: &ServerState| {
        graphs
            .iter()
            .any(|graph| matches!(opening(state, graph), Opening::Loading))
    };
    let (places, opened) = {
        let current = state.read().await;
        if !loading(&current) {
            return;
        }
        (current.opening_places.clone(), current.graph_opened.clone())
    };
    let Some(_place) = wait.take_place(&places, tenant) else {
        return;
    };
    wait.bounded(async {
        loop {
            // Armed before the look at the graphs, so a load that ends in between wakes the call.
            let mut wake = std::pin::pin!(opened.notified());
            wake.as_mut().enable();
            if !loading(&*state.read().await) {
                return;
            }
            wake.await;
        }
    })
    .await;
    crate::request_scope::read_anew();
}

/// How many calls of the server and of one tenant may wait at the same time.
pub struct OpeningPlaces {
    server: Arc<Semaphore>,
    tenants: DashMap<String, Arc<Semaphore>>,
    per_tenant: usize,
}

impl OpeningPlaces {
    /// A quarter of the in-flight slots of the server and of one tenant.
    pub fn quarter_of(server_slots: usize, tenant_slots: usize) -> Self {
        Self {
            server: Arc::new(Semaphore::new(server_slots / 4)),
            tenants: DashMap::new(),
            per_tenant: tenant_slots / 4,
        }
    }

    fn take(&self, tenant: &str) -> Option<[OwnedSemaphorePermit; 2]> {
        let tenant = Arc::clone(
            &self
                .tenants
                .entry(tenant.to_string())
                .or_insert_with(|| Arc::new(Semaphore::new(self.per_tenant))),
        );
        Some([
            tenant.try_acquire_owned().ok()?,
            Arc::clone(&self.server).try_acquire_owned().ok()?,
        ])
    }
}

/// What one call of a connection may wait.
pub struct OpeningWait {
    end: Instant,
    connection: Arc<Semaphore>,
    lifecycle: Lifecycle,
    boundaries: AtomicUsize,
}

impl OpeningWait {
    /// A wait of at most [`LONGEST`], and of at most half the time `limit` leaves the call.
    /// `connection` holds the places of the call's connection.
    pub fn new(limit: Duration, connection: Arc<Semaphore>, lifecycle: Lifecycle) -> Self {
        Self {
            end: Instant::now() + LONGEST.min(limit / 2),
            connection,
            lifecycle,
            boundaries: AtomicUsize::new(0),
        }
    }

    /// A place among the waiting calls, or `None` when the time is over, the server stops or
    /// all places are taken.
    pub fn take_place(&self, places: &OpeningPlaces, tenant: &str) -> Option<WaitingPlace> {
        if Instant::now() >= self.end || self.lifecycle.is_stopping() {
            return None;
        }
        Some(WaitingPlace {
            _connection: Arc::clone(&self.connection).try_acquire_owned().ok()?,
            _shared: places.take(tenant)?,
        })
    }

    /// Run `opening` until it ends, the time is over, the caller has gone or the server stops.
    pub async fn bounded(&self, opening: impl Future<Output = ()>) {
        let cancel = crate::request_scope::current();
        tokio::select! {
            () = opening => {}
            () = tokio::time::sleep_until(self.end) => {}
            () = cancel.cancelled() => {}
            () = self.lifecycle.stopped() => {}
        }
    }
}

/// One place among the waiting calls; it is free again when this is dropped.
pub struct WaitingPlace {
    _connection: OwnedSemaphorePermit,
    _shared: [OwnedSemaphorePermit; 2],
}

tokio::task_local! {
    static CURRENT: Option<Arc<OpeningWait>>;
}

/// Run one call's dispatch with `wait`; `None` for a call that never waits.
pub async fn scope<F: Future>(wait: Option<OpeningWait>, dispatch: F) -> F::Output {
    CURRENT.scope(wait.map(Arc::new), dispatch).await
}

/// Note that a request crosses the request boundary.
pub fn enter_boundary() {
    let _ = CURRENT.try_with(|wait| {
        if let Some(wait) = wait {
            wait.boundaries.fetch_add(1, Ordering::Relaxed);
        }
    });
}

/// The wait of the running call; `None` inside a request that a handler sent, and outside a call
/// of a connection.
pub fn of_this_call() -> Option<Arc<OpeningWait>> {
    CURRENT
        .try_with(Option::clone)
        .ok()
        .flatten()
        .filter(|wait| wait.boundaries.load(Ordering::Relaxed) == 1)
}
