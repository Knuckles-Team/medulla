//! The short wait of a call for its own graph while that graph is still being loaded
//! (MEDULLA-DURABLE-KERNEL-R086.12).
//!
//! A connection gives each call one [`OpeningWait`]. The call waits at its own boundary, where it
//! holds no lane and no lock and has changed nothing. A call that a handler sends to the engine
//! again runs inside the first one and may hold a lane, so it never waits.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use dashmap::DashMap;
use medulla_observe::lifecycle::Lifecycle;
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use tokio::time::Instant;

/// The longest wait of one call.
pub const LONGEST: Duration = Duration::from_secs(5);

/// The pause a refused caller is told to make before it repeats the call.
pub const RETRY_AFTER_MS: u64 = 1_000;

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
