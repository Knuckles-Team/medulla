//! Nightly receipt for the `rendition_read` case of MEDULLA-DURABLE-KERNEL-R042.8: an
//! in-process HOT `q8` rendition read of 16 MiB through
//! `SharedKvStoreBackend::fetch_checked`, p99 at most 4 ms. The case lives here, in the
//! facade, because the backend is not in the leaf crate; the predictor cases are in
//! `crates/medulla-kvcache/benches/promote.rs`. Writes one `BenchmarkClaim` receipt to
//! `benches/receipts/<release>/promote_rendition_read.json` and exits non-zero on a
//! missed budget. Runs in the nightly job and never gates a pull request.
//!
//! Run: `cargo bench --no-default-features --features kvcache-server,kv,redb --bench kvcache_rendition`

#[path = "common/claim.rs"]
mod claim;

use std::path::Path;
use std::sync::Arc;
use std::time::Instant;

use medulla_kvcache::{rendition_key, DataVersion, KvPrecision};
use medulla_server_blob::kv::KvStore;
use medulla_wire_msg::kvcache_http::{
    SharedKvStoreBackend, StoreOutcome, TierBudgets, DEFAULT_BLOCK_POLICY, DEFAULT_TIER_BUDGETS,
};

/// Bytes of the rendition read.
const RENDITION_BYTES: usize = 16 * 1024 * 1024;
/// Reads timed after one warm-up read.
const READS: usize = 200;
/// p99 budget of one HOT read, in nanoseconds.
const READ_P99_BUDGET_NS: u64 = 4_000_000;

fn main() {
    let dir = tempfile::tempdir().expect("temporary persist dir");
    let kv = KvStore::open(Some(dir.path().to_str().expect("utf-8 path"))).expect("open kv store");
    let backend = SharedKvStoreBackend::with_tiers(
        Arc::new(kv),
        "bench",
        DEFAULT_BLOCK_POLICY,
        TierBudgets {
            hot_bytes: 4 * RENDITION_BYTES as u64,
            ..DEFAULT_TIER_BUDGETS
        },
    );
    let key = rendition_key("long-context-block", KvPrecision::Q8);
    let body: Vec<u8> = (0..RENDITION_BYTES)
        .map(|i| (i * 31 + i / 7) as u8)
        .collect();
    let stored = backend
        .store_block_priced(&key, body, DataVersion::Agnostic, Some(60_000))
        .expect("store the rendition");
    assert_eq!(stored, StoreOutcome::Created);
    // One read confirms the rendition is HOT before anything is timed.
    let block = backend
        .fetch_checked(&key)
        .expect("fetch")
        .expect("the rendition is stored");
    assert_eq!(block.len(), RENDITION_BYTES);

    let mut samples: Vec<u64> = (0..READS)
        .map(|_| {
            let started = Instant::now();
            let read = backend.fetch_checked(&key).expect("fetch");
            let elapsed = started.elapsed().as_nanos() as u64;
            assert_eq!(read.map(|b| b.len()), Some(RENDITION_BYTES));
            elapsed
        })
        .collect();
    samples.sort_unstable();
    let p50 = samples[samples.len() / 2];
    let p99 = samples[((samples.len() as f64 * 0.99) as usize).min(samples.len() - 1)];
    let mut breaches = Vec::new();
    if p99 > READ_P99_BUDGET_NS {
        breaches.push(format!(
            "rendition read p99 {p99} ns > {READ_P99_BUDGET_NS}"
        ));
    }

    let release = std::env::var("MEDULLA_BENCH_RELEASE").unwrap_or_else(|_| "dev".to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("benches/receipts");
    let receipt = serde_json::json!({
        "release": release,
        "case": "promote_rendition_read",
        "configuration": format!("q8 rendition of {RENDITION_BYTES} bytes, HOT, {READS} reads, in process"),
        "measured_result": format!("read p50 {p50} ns, p99 {p99} ns"),
        "passed": breaches.is_empty(),
        "breaches": breaches,
        "p50_ns": p50,
        "p99_ns": p99,
        "bytes": RENDITION_BYTES,
    });
    let path = claim::write_receipt(&root, &release, "promote_rendition_read", &receipt)
        .expect("write the receipt");
    println!("receipt {}: {}", path.display(), receipt["measured_result"]);
    if !breaches.is_empty() {
        eprintln!("rendition read budget missed: {}", breaches.join("; "));
        std::process::exit(1);
    }
}
