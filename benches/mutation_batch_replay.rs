//! Replay of an applied mutation through every store member's envelope
//! (MEDULLA-DURABLE-KERNEL-R043.101).
//!
//! Workload: for each member of the durable store (the graph shard, the key-value store, the
//! user-table store and the series store) one request is applied, then replayed 50 times as a
//! fresh signed envelope under the first request's idempotency key, through the real
//! `dispatch` entry (`tests/common/test_support.rs`; the fixtures are
//! `tests/common/sole_envelope.rs`, shared with the L3 test
//! `tests/mutation_batch_sole_envelope.rs`).
//! Budget: each replay answers under 5 ms at p99, for every member. The L3 test holds the
//! allocation budget (under 1 MiB); the latency budget is a timing bound, so it is enforced
//! here, in the release profile.
//!
//! Run: `cargo bench --features full --bench mutation_batch_replay`

#![allow(dead_code)]

#[path = "../tests/common/mod.rs"]
mod common;
#[path = "../tests/common/sole_envelope.rs"]
mod sole_envelope;
#[path = "../tests/common/test_support.rs"]
mod test_support;

use std::time::Duration;

use criterion::{criterion_group, criterion_main, Criterion};
use tokio::runtime::Builder;

/// The replay latency budget of the row: 5 ms at p99.
const REPLAY_P99_BUDGET: Duration = Duration::from_millis(5);

// spec: MEDULLA-DURABLE-KERNEL-R043.101
fn mutation_batch_replay(c: &mut Criterion) {
    let rt = Builder::new_multi_thread().enable_all().build().unwrap();
    let state = rt.block_on(sole_envelope::budget_state("medulla-sole-envelope-bench"));
    for (index, (label, method, _read)) in sole_envelope::members().into_iter().enumerate() {
        let replays = rt.block_on(sole_envelope::replay_member(
            &state,
            index,
            label,
            &method,
            || 0,
        ));
        eprintln!("mutation_batch_replay {label} p99={:?}", replays.p99);
        assert!(
            replays.p99 < REPLAY_P99_BUDGET,
            "{label}: replay p99 {:?} is over {REPLAY_P99_BUDGET:?}",
            replays.p99
        );
    }

    let mut round = 0u64;
    c.bench_function("mutation_batch_replay", |b| {
        b.iter(|| {
            round += 1;
            for (label, method, _read) in sole_envelope::members() {
                // The members were applied above under `budget-<label>-key`.
                let request = sole_envelope::signed(
                    900,
                    method,
                    &format!("budget-bench-nonce-{label}-{round}"),
                    &format!("budget-{label}-key"),
                );
                rt.block_on(sole_envelope::send(&state, request));
            }
        });
    });
}

criterion_group! {
    name = benches;
    config = Criterion::default().sample_size(10);
    targets = mutation_batch_replay
}
criterion_main!(benches);
