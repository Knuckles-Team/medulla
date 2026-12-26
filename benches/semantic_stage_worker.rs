//! Wake-to-first-claim latency of the engine's semantic stage worker
//! (MEDULLA-FEDERATED-QUERY-R756).
//!
//! Provisions a served state with the bookmark pack, starts the worker and writes bookmarks one
//! at a time through the real served ingest path. Each write wakes an idle worker; the bench
//! reads the worker's own claim counter (`medulla_semantic_worker_claimed_total`, the count
//! Introspect reports) and records the time from the start of the commit that signals the wake
//! to the first lease the worker claims for it. The commit's own duration is inside that
//! interval, so the figure bounds the wake-to-claim latency from above. Between samples the
//! bench waits for the worker to finish the generation, so every sample finds it idle.
//!
//! Exits non-zero when the p99 is above the row's budget of 50 ms. The budget is the row's
//! (MEDULLA-FEDERATED-QUERY-R756: wake to first claim at most 50 ms at p99 on an idle engine);
//! it is never taken from a measurement. The nightly job runs it; it never gates a pull request.
//!
//! Run: cargo bench --features full --bench semantic_stage_worker

use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_exec::exec::HashEmbedder;
use medulla_kernel::metrics::semantic_worker::snapshot;
use medulla_served_test_harness::connector_pack_harness::Served;
use medulla_server_api::state::TextEmbedderOverride;
use serde_json::json;

const SAMPLES: usize = 40;
/// The row's budget: wake to first claim, p99, on an idle engine.
const P99_BUDGET_MS: f64 = 50.0;
const WAIT_BOUND: Duration = Duration::from_secs(120);

fn percentile_ms(sorted: &[f64], fraction: f64) -> f64 {
    sorted
        .get(((sorted.len().max(1) - 1) as f64 * fraction).round() as usize)
        .copied()
        .unwrap_or(0.0)
}

fn record(index: usize) -> (String, serde_json::Value) {
    let key = format!("sample-{index:03}");
    let text = format!("a note number {index} on rust ownership");
    (
        format!("record-{key}"),
        json!({
            "bookmark_id": format!("bm-{key}"),
            "record_key": key,
            "text": text,
            "body": text,
            "source_offset": index as u64 + 1,
            "file_sha256": format!("{:0>64}", format!("{key}f11e")),
            "export_revision": "export-1",
            "vocabulary_revision": "vocabulary-1",
            "vocabulary_sha256": "0".repeat(64),
            "hashtags": [], "mentions": [], "tools": [], "urls": [], "domains": [],
        }),
    )
}

async fn run() -> Vec<f64> {
    let embedder = TextEmbedderOverride::new(
        Arc::new(HashEmbedder::default()),
        "builtin:hash",
        "builtin:hash",
        "1",
    )
    .expect("the hash embedder embeds text");
    let served = Served::provisioned_activating(
        "semantic-worker-bench",
        "bookmark-source",
        &[("bookmarks", "Bookmark")],
        "semantic-worker-bench",
        Some(embedder),
    )
    .await;
    let wake = served.state().read().await.semantic_wake.clone();
    medulla_server_workers::semantic_stage_worker::spawn(Arc::clone(served.state()));
    let mut samples = Vec::with_capacity(SAMPLES);
    // Each write starts a generation that indexes every bookmark written so far, so the
    // finished S5 count after sample `n` is the nth triangular number.
    let mut finished = snapshot().completed_s5;
    for index in 0..SAMPLES {
        let claimed = snapshot().claimed;
        let (id, payload) = record(index);
        let mut passes = wake.subscribe_passes();
        let started = Instant::now();
        served.ingest("bookmarks", &[(id.as_str(), payload)]).await;
        // The first lease the worker claims for this write.
        tokio::time::timeout(WAIT_BOUND, async {
            while snapshot().claimed == claimed {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("the worker claimed a lease for the write");
        samples.push(started.elapsed().as_secs_f64() * 1_000.0);
        finished += index as u64 + 1;
        tokio::time::timeout(
            WAIT_BOUND,
            passes.wait_for(|_| snapshot().completed_s5 >= finished),
        )
        .await
        .expect("the worker finished the generation")
        .expect("the pass channel stays open");
    }
    samples
}

fn main() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .expect("tokio runtime");
    let mut samples = runtime.block_on(run());
    samples.sort_by(f64::total_cmp);
    let (p50, p99) = (percentile_ms(&samples, 0.50), percentile_ms(&samples, 0.99));
    println!(
        "semantic_stage_worker samples={SAMPLES} p50={p50:.2}ms p99={p99:.2}ms (budget p99<{P99_BUDGET_MS}ms)"
    );
    if p99 > P99_BUDGET_MS {
        eprintln!("semantic_stage_worker: p99 {p99:.2}ms exceeds the {P99_BUDGET_MS}ms budget");
        std::process::exit(1);
    }
}
