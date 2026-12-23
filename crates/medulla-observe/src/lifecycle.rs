//! The process-wide stop signal of the engine's background loops (MEDULLA-DURABLE-KERNEL-R006.7).
//!
//! One [`Lifecycle`] token belongs to the server's lifecycle. Every free-spawned background loop
//! (a projection, a sweep, a feed, an enrichment worker) is started through
//! [`spawn_until_stopped`] or the registered [`crate::spawn::spawn`], and ends when the token
//! stops. The server stops the token once its accept loop has exited and waits for the loops to
//! end ([`quiesce`]) before it flushes the durable writer, so no loop enqueues work behind the
//! writer's shutdown or fails against a closed writer.

use std::future::Future;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

/// A stop token and the count of the loops running under it.
#[derive(Clone, Debug)]
pub struct Lifecycle {
    stop: Arc<tokio::sync::watch::Sender<bool>>,
    live: Arc<AtomicUsize>,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self::new()
    }
}

/// A running loop's claim on its [`Lifecycle`]: the count it holds drops when the loop ends,
/// however it ends.
#[derive(Debug)]
pub struct LiveLoop {
    live: Arc<AtomicUsize>,
}

impl Drop for LiveLoop {
    fn drop(&mut self) {
        self.live.fetch_sub(1, Ordering::SeqCst);
    }
}

impl Lifecycle {
    /// A token that has not stopped.
    pub fn new() -> Self {
        Self {
            stop: Arc::new(tokio::sync::watch::channel(false).0),
            live: Arc::new(AtomicUsize::new(0)),
        }
    }

    /// Stop the token: every loop under it ends at its next wait. Idempotent.
    pub fn stop(&self) {
        self.stop.send_replace(true);
    }

    /// Whether the token has stopped.
    pub fn is_stopping(&self) -> bool {
        *self.stop.borrow()
    }

    /// Resolves once the token has stopped; immediately when it already has.
    pub async fn stopped(&self) {
        let mut receiver = self.stop.subscribe();
        // The sender lives as long as `self`, so the wait ends only on a stop.
        let _ = receiver.wait_for(|stopped| *stopped).await;
    }

    /// The number of loops running under the token.
    pub fn live(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }

    /// Count one loop as running; the claim ends when it is dropped.
    pub fn enter(&self) -> LiveLoop {
        self.live.fetch_add(1, Ordering::SeqCst);
        LiveLoop {
            live: Arc::clone(&self.live),
        }
    }

    /// Count one piece of work as running, unless the token has stopped. The claim is taken before
    /// the token is read, so work that is let in is always seen by a later [`Self::quiesce`].
    pub fn admit(&self) -> Option<LiveLoop> {
        let claim = self.enter();
        (!self.is_stopping()).then_some(claim)
    }

    /// Run `future` as a background loop that ends when the token stops. A future dropped at
    /// the stop releases what it holds at its next wait point.
    ///
    /// The loop is named after its spawn site (`loop@file:line:column`), so a lock it holds
    /// reads `task:loop@...` in the lock log and not `task:unattributed`.
    #[track_caller]
    pub fn spawn_until_stopped<F>(&self, future: F) -> tokio::task::JoinHandle<()>
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let claim = self.enter();
        let lifecycle = self.clone();
        let name = format!("loop@{}", std::panic::Location::caller());
        tokio::spawn(crate::spawn::with_task_name(name, async move {
            let _claim = claim;
            tokio::select! {
                biased;
                () = lifecycle.stopped() => {}
                () = future => {}
            }
        }))
    }

    /// Wait until no loop runs under the token, for at most `limit`. Answers whether they all
    /// ended.
    pub async fn quiesce(&self, limit: Duration) -> bool {
        let deadline = tokio::time::Instant::now() + limit;
        while self.live() > 0 {
            if tokio::time::Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        true
    }
}

/// The server's lifecycle token.
pub fn global() -> &'static Lifecycle {
    static GLOBAL: OnceLock<Lifecycle> = OnceLock::new();
    GLOBAL.get_or_init(Lifecycle::new)
}

/// The token of the requests the server answers. It stops before [`global`]: a request that runs
/// may still need a background loop. Each running request holds a claim ([`Lifecycle::admit`]).
pub fn requests() -> &'static Lifecycle {
    static REQUESTS: OnceLock<Lifecycle> = OnceLock::new();
    REQUESTS.get_or_init(Lifecycle::new)
}

/// Stop the server's lifecycle token.
pub fn stop() {
    global().stop();
}

/// Whether the server's lifecycle token has stopped.
pub fn is_stopping() -> bool {
    global().is_stopping()
}

/// Run `future` as a background loop of the server's lifecycle.
#[track_caller]
pub fn spawn_until_stopped<F>(future: F) -> tokio::task::JoinHandle<()>
where
    F: Future<Output = ()> + Send + 'static,
{
    global().spawn_until_stopped(future)
}

/// Wait until every loop of the server's lifecycle has ended, for at most `limit`.
pub async fn quiesce(limit: Duration) -> bool {
    global().quiesce(limit).await
}
