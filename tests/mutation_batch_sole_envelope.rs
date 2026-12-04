//! Every store member commits through the envelope with an idempotent terminal outcome
//! (MEDULLA-DURABLE-KERNEL-R043.100.5).
//!
//! For each member of the durable store (the graph shard, the key-value store, the user-table
//! store and the series store) a second request that carries the first request's idempotency
//! key under a fresh nonce returns the first request's terminal outcome and writes nothing. The
//! same holds after the engine restarts on the same directory. Each member is read before and
//! after the replay: an unchanged read proves nothing was written.
#![cfg(all(
    feature = "server",
    feature = "security",
    feature = "redb",
    feature = "kv",
    feature = "tsdb"
))]

mod common;
#[path = "common/sole_envelope.rs"]
mod sole_envelope;
#[path = "common/test_support.rs"]
mod test_support;

use sole_envelope::{install_kv, members, outcome, send, signed, GRAPH, SECRET};

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use medulla_protocol_types::protocol::{GraphType, Method};

thread_local! {
    /// Bytes the current thread has requested from the allocator since it started. A const
    /// `Cell` needs no lazy initialization, so reading it inside the allocator is safe.
    static ALLOCATED: Cell<usize> = const { Cell::new(0) };
}

/// Counts the bytes each thread allocates, so the replay budget is a measured counter and the
/// other test of this binary, which runs on its own thread, cannot move it.
struct ThreadCounting;

// SAFETY: every call forwards to the system allocator unchanged; the counter is a plain
// per-thread `Cell` that never allocates.
unsafe impl GlobalAlloc for ThreadCounting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        ALLOCATED.with(|n| n.set(n.get() + layout.size()));
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, layout);
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        ALLOCATED.with(|n| n.set(n.get() + new_size.saturating_sub(layout.size())));
        System.realloc(ptr, layout, new_size)
    }
}

#[global_allocator]
static ALLOCATOR: ThreadCounting = ThreadCounting;

/// The allocation budget of the row: a replay allocates under 1 MiB. Its latency budget, 5 ms
/// p99, is enforced by `benches/mutation_batch_replay.rs`, which runs in the release profile.
const REPLAY_ALLOC_BUDGET_BYTES: usize = 1024 * 1024;

/// Sends `method` under `key` and then again under the same key with a fresh nonce; the replay
/// must answer the first request's outcome.
async fn assert_replay_returns_terminal_outcome(
    state: &test_support::SharedState,
    label: &str,
    method: Method,
    read: Method,
    id: u64,
) {
    let key = format!("sole-envelope-{label}-key");
    let first = send(
        state,
        signed(id, method.clone(), &format!("{label}-nonce-1"), &key),
    )
    .await;
    assert!(
        first.error.is_none(),
        "{label} first request: {:?}",
        first.error
    );
    let before = outcome(
        &send(
            state,
            signed(
                id + 1,
                read.clone(),
                &format!("{label}-read-1"),
                &format!("{label}-read-key-1"),
            ),
        )
        .await,
    );
    let replay = send(state, signed(id, method, &format!("{label}-nonce-2"), &key)).await;
    assert!(replay.error.is_none(), "{label} replay: {:?}", replay.error);
    assert_eq!(
        outcome(&replay),
        outcome(&first),
        "{label}: the fresh-envelope replay returns the first terminal outcome"
    );
    let after = outcome(
        &send(
            state,
            signed(
                id + 1,
                read,
                &format!("{label}-read-2"),
                &format!("{label}-read-key-2"),
            ),
        )
        .await,
    );
    assert_eq!(before, after, "{label}: the replay wrote nothing");
}

async fn run_members(state: &test_support::SharedState, round: &str, base: u64) {
    for (index, (label, method, read)) in members().into_iter().enumerate() {
        assert_replay_returns_terminal_outcome(
            state,
            &format!("{label}-{round}"),
            method,
            read,
            base + 10 * index as u64,
        )
        .await;
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R043.100.5
// spec: MEDULLA-DURABLE-KERNEL-R043.101
#[tokio::test]
async fn every_store_member_replays_its_terminal_outcome_across_restart() {
    let dir = test_support::fresh_dir("medulla-sole-envelope");
    let dir_s = dir.to_string_lossy().to_string();
    test_support::provision_encryption_key_once("sole-envelope-encryption-key");
    let series = test_support::temporary_series("sole-envelope");

    let backend = test_support::open_redb_backend(dir_s.clone()).unwrap();
    let state = test_support::state_with_tsdb(
        SECRET,
        common::current_isolation(),
        Some(dir_s.clone()),
        Some(backend.clone()),
        Some(series.clone()),
    );
    install_kv(&state, &dir_s).await;
    let created = send(
        &state,
        signed(
            1,
            Method::CreateGraph {
                graph_name: GRAPH.to_string(),
                graph_type: GraphType::Global,
            },
            "sole-create-nonce",
            "sole-create-key",
        ),
    )
    .await;
    assert!(created.error.is_none(), "CreateGraph: {:?}", created.error);
    let table = send(
        &state,
        signed(
            2,
            Method::Sql {
                query: "CREATE TABLE sole_t (id BIGINT PRIMARY KEY)".to_string(),
                params_msgpack: Vec::new(),
            },
            "sole-table-nonce",
            "sole-table-key",
        ),
    )
    .await;
    assert!(table.error.is_none(), "CREATE TABLE: {:?}", table.error);

    run_members(&state, "live", 100).await;

    // Restart on the same directory and replay again: the terminal outcomes are durable.
    drop(state);
    let backend = test_support::reopen_after_sole_reference(
        backend,
        || test_support::open_redb_backend(dir_s.clone()),
        "reopen the durable backend for the sole-envelope replay",
    )
    .await;
    let state = test_support::state_with_tsdb(
        SECRET,
        common::current_isolation(),
        Some(dir_s.clone()),
        Some(backend.clone()),
        Some(series),
    );
    install_kv(&state, &dir_s).await;
    backend
        .load_catalog(&state)
        .await
        .expect("recover the durable catalog");
    test_support::install_read_through(&state, backend.clone()).await;
    // The first-round keys are replayed after the restart under yet another fresh nonce.
    for (index, (label, method, read)) in members().into_iter().enumerate() {
        let key = format!("sole-envelope-{label}-live-key");
        let id = 500 + 10 * index as u64;
        let before = outcome(
            &send(
                &state,
                signed(
                    id + 1,
                    read.clone(),
                    &format!("{label}-r-1"),
                    &format!("{label}-rk-1"),
                ),
            )
            .await,
        );
        let replay = send(
            &state,
            signed(id, method, &format!("{label}-restart-nonce"), &key),
        )
        .await;
        assert!(
            replay.error.is_none(),
            "{label} replay after restart: {:?}",
            replay.error
        );
        let after = outcome(
            &send(
                &state,
                signed(
                    id + 1,
                    read,
                    &format!("{label}-r-2"),
                    &format!("{label}-rk-2"),
                ),
            )
            .await,
        );
        assert_eq!(
            before, after,
            "{label}: the replay after restart wrote nothing"
        );
    }
}

// spec: MEDULLA-DURABLE-KERNEL-R043.101
// Measures the allocation budget of the row: a fresh-envelope replay allocates under 1 MiB, for
// every store member. The 5 ms p99 latency budget is a timing bound and lives in the release
// profile bench `benches/mutation_batch_replay.rs`.
#[tokio::test]
async fn replay_stays_within_the_allocation_budget() {
    let state = sole_envelope::budget_state("medulla-sole-envelope-budget").await;
    for (index, (label, method, _read)) in members().into_iter().enumerate() {
        let replays = sole_envelope::replay_member(&state, index, label, &method, || {
            ALLOCATED.with(Cell::get)
        })
        .await;
        assert!(
            replays.max_allocated < REPLAY_ALLOC_BUDGET_BYTES,
            "{label}: a replay allocated {} bytes, over {REPLAY_ALLOC_BUDGET_BYTES}",
            replays.max_allocated
        );
    }
}
