//! Redb durable group-commit micro-linger reproduction (CONCEPT:MEDULLA-KG.backend.adaptive-linger-coalesce).
//!
//! Live profiling showed the single `medulla-redb-writer` thread pinned ~100% on ext4
//! writeback (disk ~83% util, ~50ms write latency, queue depth 42) while every tokio
//! worker sat idle — it is the ingestion write ceiling. The writer already
//! group-commits, but because every authoritative write carries a commit-before-ack
//! `done` oneshot, the barrier is ALWAYS set, so it commits the instant the channel
//! drains ⇒ with serial in-flight writes the batch is ~1 op ⇒ ~1 fsync/write.
//!
//! This bench fans N concurrent `record_durable` (authoritative, awaited) writes into
//! ONE redb backend and sweeps the linger knob:
//!   * `linger_us = 0`  → BASELINE: commit-on-drain, no accumulation window.
//!   * `linger_us > 0`  → AFTER: a bounded micro-linger lets concurrent writers
//!     coalesce into one fsync.
//!
//! It prints `commits / ops / avg_batch` per setting so the ops-per-fsync win is
//! visible alongside criterion's throughput (elements/sec).
//!
//! Run: cargo bench --features full --bench redb_group_commit_bench
//!
//! Gated to `--features full` (needs the redb backend + tokio server runtime); a
//! default `cargo check --benches` skips it.

#[path = "common/redb_fan_in.rs"]
mod redb_fan_in;

use std::sync::Arc;

use criterion::{criterion_group, criterion_main, BenchmarkId, Criterion, Throughput};
use medulla_persistence::redb_backend::{RedbBackend, RedbGroupCommitConfig};
use medulla_server_api::api::persistence::PersistenceBackend;
use redb_fan_in::fan_in;
use tokio::runtime::Builder;

fn bench_group_commit(c: &mut Criterion) {
    let rt = Builder::new_multi_thread()
        .worker_threads(8)
        .enable_all()
        .build()
        .expect("tokio runtime");

    const N: usize = 2_000;

    let mut group = c.benchmark_group("redb_group_commit_fan_in");
    group.throughput(Throughput::Elements(N as u64));
    group.sample_size(20);

    // Sweep the linger knob: 0 = baseline (commit-on-drain), >0 = micro-linger on.
    for &linger_us in &[0u64, 500, 1000, 2000] {
        // The writer reads its knobs once at open, so hand them to the open and use a fresh
        // backend (its own dir) per setting.
        let group_commit = RedbGroupCommitConfig {
            linger: std::time::Duration::from_micros(linger_us),
            shallow_threshold: 512,
            ..RedbGroupCommitConfig::default()
        };
        let dir = std::env::temp_dir().join(format!(
            "medulla-redb-gc-bench-{}-{linger_us}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        let backend = Arc::new(
            RedbBackend::open_with_group_commit_config(
                dir.to_string_lossy().to_string(),
                4096,
                group_commit,
            )
            .expect("open redb backend"),
        );

        let stats = backend.commit_stats();
        let counter = std::cell::Cell::new(0usize);
        group.bench_with_input(
            BenchmarkId::from_parameter(linger_us),
            &linger_us,
            |b, _| {
                b.iter(|| {
                    let base = counter.get();
                    counter.set(base + N);
                    rt.block_on(fan_in(&backend, N, base));
                });
            },
        );
        eprintln!(
            "[MEDULLA-024] linger_us={linger_us:<5} commits={:<8} ops={:<8} avg_batch={:.2} lingered={}",
            stats.commits(),
            stats.ops(),
            stats.avg_batch(),
            stats.lingered(),
        );
        backend.shutdown();
        let _ = std::fs::remove_dir_all(&dir);
    }
    group.finish();
}

criterion_group!(benches, bench_group_commit);
criterion_main!(benches);
