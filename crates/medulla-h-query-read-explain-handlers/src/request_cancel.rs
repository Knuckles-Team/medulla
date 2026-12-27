//! Request-scoped cancellation registry (CONCEPT:MEDULLA-KG.query.streaming-spillable-collect, L36).
//!
//! `medulla_sql::sql::exec::collect_streaming` (the batch-at-a-time SQL collect path,
//! MEDULLA-P1-4) already checks a [`medulla_sql::sql::CancellationToken`] between batches — but
//! before this module every served `Method::Sql` call built a FRESH, never-cancelled
//! token internally (`exec_sql_typed_with_tables`), so a client cancel or a server-side
//! timeout had no live token to trip: cancellation was wired end-to-end EXCEPT for the
//! one hop that matters, the wire protocol to a live request.
//!
//! This module closes that hop: [`register`] hands the SQL handler a REAL token and
//! remembers it under the caller and the `req_id` for the lifetime of the call (an RAII
//! [`RequestCancelGuard`] removes the entry on drop — success, error, or panic-unwind,
//! so the registry never accumulates stale entries); [`cancel`] trips the token for a
//! given `req_id` — driven by [`crate::protocol::Method::CancelRequest`] (an explicit
//! client cancel) or by [`spawn_timeout`] (a per-request deadline). Either trip is
//! observed by `collect_streaming` at its NEXT batch boundary and stops the stream
//! short — chunk-granular, never mid-batch, exactly as `CancellationToken`'s own docs
//! describe.

use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock};

use medulla_kernel::lock_recovery::LockRecovery;
use medulla_sql::sql::CancellationToken;

/// Whose request it is. A client chooses the numbers of its requests, so two callers use the same
/// ones.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Caller {
    /// The tenant scope of the caller.
    pub tenant: String,
    /// The verified person or service in it.
    pub principal: String,
}

impl Caller {
    /// The verified caller of a read.
    pub fn of(authority: &medulla_server_api_knob_config::carrier::GraphReadAuthority) -> Self {
        authority.carrier().map_or_else(
            || Self {
                tenant: String::new(),
                principal: String::new(),
            },
            Self::of_carrier,
        )
    }

    /// The verified caller of `carrier`.
    pub fn of_carrier(carrier: &medulla_server_api_knob_config::carrier::CarrierAuthority) -> Self {
        Self {
            tenant: carrier.tenant_scope().to_string(),
            principal: carrier.owner_scope().to_string(),
        }
    }
}

type Key = (Caller, u64);

/// The live tokens of one key. One caller may use a number twice at a time.
type Tokens = Vec<(u64, CancellationToken)>;

fn registry() -> &'static Mutex<HashMap<Key, Tokens>> {
    static REG: OnceLock<Mutex<HashMap<Key, Tokens>>> = OnceLock::new();
    REG.get_or_init(|| Mutex::new(HashMap::new()))
}

/// RAII handle for one registered, cancellable request. Holding this alive is what
/// keeps the token of the request reachable to [`cancel`]; dropping it (the handler's `?`
/// early-return, its normal return, OR an unwinding panic) removes this token and no other,
/// so a completed/aborted request is never left cancellable.
pub struct RequestCancelGuard {
    key: Key,
    seat: u64,
}

impl Drop for RequestCancelGuard {
    fn drop(&mut self) {
        let mut live = registry().lock_recovering("request cancellation registry");
        if let Some(tokens) = live.get_mut(&self.key) {
            tokens.retain(|(seat, _)| *seat != self.seat);
            if tokens.is_empty() {
                live.remove(&self.key);
            }
        }
    }
}

/// Register `token` as the live cancellation handle for the request `req_id` of `owner`,
/// returning the guard that keeps it registered until dropped. Call this BEFORE dispatching the
/// cancellable work (e.g. before `compute_off_lock`'s `spawn_blocking`) and keep the
/// guard alive for exactly as long as that work can still observe `token`.
pub fn register(owner: Caller, req_id: u64, token: CancellationToken) -> RequestCancelGuard {
    static SEATS: AtomicU64 = AtomicU64::new(0);
    let (key, seat) = ((owner, req_id), SEATS.fetch_add(1, Ordering::Relaxed));
    registry()
        .lock_recovering("request cancellation registry")
        .entry(key.clone())
        .or_default()
        .push((seat, token));
    RequestCancelGuard { key, seat }
}

/// Trip the tokens of the running requests `req_id` of `caller`, or with `whole_tenant` those of
/// everybody in the same tenant (MEDULLA-IDENTITY-R760.37). A request of another tenant is never
/// reached. Returns `true` iff a live token was found, and `false`
/// for an unknown, already-finished or never-cancellable request, and for one of somebody else:
/// the answer tells nothing of the requests of others.
pub fn cancel(caller: &Caller, whole_tenant: bool, req_id: u64) -> bool {
    let live = registry().lock_recovering("request cancellation registry");
    let mut found = false;
    let meant = live.iter().filter(|((of, id), _)| {
        *id == req_id && of.tenant == caller.tenant && (whole_tenant || of == caller)
    });
    for (_, token) in meant.flat_map(|(_, tokens)| tokens) {
        token.cancel();
        found = true;
    }
    found
}

/// Spawn a background task that cancels `token` after `MEDULLA_SQL_REQUEST_TIMEOUT_MS`
/// milliseconds — a server-side per-request DEADLINE that trips the SAME cooperative
/// cancellation an explicit client `Method::CancelRequest` does, so a runaway SQL scan
/// is bounded even when no client ever cancels it. Returns `None` (spawns nothing) when
/// the env var is unset, non-numeric, or `0` — the default, so a served query has no
/// timeout unless the operator opts in. The caller aborts the returned handle once its
/// own work finishes (cancelled or not), so a completed request never leaves a stray
/// sleeping task behind.
pub fn spawn_timeout(token: CancellationToken) -> Option<tokio::task::JoinHandle<()>> {
    spawn_timeout_after(
        token,
        std::env::var("MEDULLA_SQL_REQUEST_TIMEOUT_MS")
            .ok()
            .as_deref(),
    )
}

/// [`spawn_timeout`] for an already-resolved `MEDULLA_SQL_REQUEST_TIMEOUT_MS` text, so a test
/// supplies the deadline instead of mutating the process environment.
pub fn spawn_timeout_after(
    token: CancellationToken,
    raw_ms: Option<&str>,
) -> Option<tokio::task::JoinHandle<()>> {
    let ms = raw_ms?.trim().parse::<u64>().ok().filter(|&n| n > 0)?;
    Some(tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(ms)).await;
        token.cancel();
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `cancel` is a no-op (`false`) for an id nothing ever registered.
    #[test]
    fn cancel_unknown_id_is_a_harmless_noop() {
        assert!(!cancel(&of("ann", "one"), false, u64::MAX - 4242));
    }

    /// `register` makes the token reachable by `cancel`; the SAME token (cloned) observes
    /// the trip.
    #[test]
    fn register_then_cancel_trips_the_same_token() {
        let tok = CancellationToken::new();
        let guard = register(of("ann", "one"), 9001, tok.clone());
        assert!(!tok.is_cancelled(), "fresh token starts uncancelled");
        assert!(
            cancel(&of("ann", "one"), false, 9001),
            "a live registered id must be found"
        );
        assert!(tok.is_cancelled(), "cancel() must trip the SAME token");
        drop(guard);
    }

    /// Dropping the guard removes the entry — a later `cancel` for the same id (now
    /// stale/reused) reports "not found" rather than reaching a dangling token.
    #[test]
    fn drop_removes_the_registry_entry() {
        let tok = CancellationToken::new();
        {
            let _guard = register(of("ann", "one"), 9002, tok.clone());
            assert!(
                cancel(&of("ann", "one"), false, 9002),
                "registered while the guard is alive"
            );
        }
        // guard dropped here
        assert!(
            !cancel(&of("ann", "one"), false, 9002),
            "cancel after the guard drops must find nothing (no stale entry)"
        );
    }

    /// Two DIFFERENT req_ids never cross-cancel each other's token.
    #[test]
    fn distinct_req_ids_do_not_cross_cancel() {
        let tok_a = CancellationToken::new();
        let tok_b = CancellationToken::new();
        let _ga = register(of("ann", "one"), 9101, tok_a.clone());
        let _gb = register(of("ann", "one"), 9102, tok_b.clone());
        assert!(cancel(&of("ann", "one"), false, 9101));
        assert!(tok_a.is_cancelled());
        assert!(
            !tok_b.is_cancelled(),
            "cancelling 9101 must not touch 9102's token"
        );
    }

    /// `spawn_timeout` is a no-op (spawns nothing) when the env var is unset/invalid —
    /// the default posture: no server-side deadline unless explicitly configured.
    #[tokio::test]
    async fn spawn_timeout_noop_when_unset() {
        let tok = CancellationToken::new();
        assert!(spawn_timeout_after(tok.clone(), None).is_none());
        assert!(spawn_timeout_after(tok.clone(), Some("0")).is_none());
        assert!(spawn_timeout_after(tok, Some("soon")).is_none());
    }

    /// `spawn_timeout` trips the token after the configured deadline. The env-var lock
    /// is scoped to a plain block (dropped before the `.await` below) — `spawn_timeout`
    /// reads the env var synchronously, at spawn time, so releasing the lock right after
    /// spawning is sound: the spawned task no longer touches the env var, only its
    /// already-resolved millisecond deadline.
    #[tokio::test]
    async fn spawn_timeout_trips_after_deadline() {
        let tok = CancellationToken::new();
        let handle = spawn_timeout_after(tok.clone(), Some("10")).expect("configured ⇒ Some");
        assert!(!tok.is_cancelled(), "must not fire before the deadline");
        handle.await.unwrap();
        assert!(tok.is_cancelled(), "must fire once the deadline elapses");
    }

    fn of(principal: &str, tenant: &str) -> Caller {
        Caller {
            tenant: tenant.to_string(),
            principal: principal.to_string(),
        }
    }

    // spec: MEDULLA-IDENTITY-R760.37
    #[test]
    fn callers_with_one_number_do_not_meet() {
        let callers = [of("ann", "one"), of("bob", "one"), of("ann", "two")];
        let tokens = callers.clone().map(|_| CancellationToken::new());
        let guards: Vec<_> = callers
            .iter()
            .zip(&tokens)
            .map(|(caller, token)| register(caller.clone(), 9201, token.clone()))
            .collect();
        let ended = || tokens.each_ref().map(CancellationToken::is_cancelled);
        assert!(
            !cancel(&of("eve", "one"), false, 9201),
            "like an unknown one"
        );
        assert!(!cancel(&of("eve", "three"), true, 9201));
        assert_eq!(ended(), [false; 3]);
        assert!(cancel(&callers[1], false, 9201));
        assert_eq!(ended(), [false, true, false]);
        assert!(cancel(&of("eve", "one"), true, 9201));
        assert_eq!(ended(), [true, true, false]);
        drop(guards);
        assert!(!cancel(&callers[2], true, 9201));
    }

    /// One caller may use a number twice at a time, and the end of one request leaves the other.
    #[test]
    fn a_number_used_twice_holds_both_requests() {
        let (first, second) = (CancellationToken::new(), CancellationToken::new());
        let ended = register(of("ann", "one"), 9202, first);
        let _running = register(of("ann", "one"), 9202, second.clone());
        drop(ended);
        assert!(cancel(&of("ann", "one"), false, 9202));
        assert!(second.is_cancelled());
    }
}
