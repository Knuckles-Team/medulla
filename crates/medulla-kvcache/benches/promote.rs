//! Nightly receipts for MEDULLA-DURABLE-KERNEL-R042.8: replay a synthetic attention
//! trace (seed `0x5eed`, 4 096 blocks, 2 000 steps, Zipf 1.1, 1 percent of the hot set
//! moving every 50 steps) over `PromotionPredictor`. Cases: `promote_plan` (capacity
//! 256, plan p50 at most 250 microseconds and p99 at most 1 ms), `promote_recall` (each
//! plan covers at least 0.90 of the oracle top-256 by mass over the next 16 steps) and
//! `promote_memory` (at most 48 bytes of predictor state per tracked block). The
//! `rendition_read` case lives in the facade bench `benches/kvcache_rendition.rs`.
//! Writes one `BenchmarkClaim` receipt per case to
//! `benches/receipts/<release>/<case>.json` and exits non-zero on a missed budget. Runs in
//! the nightly job and never gates a pull request.

#[path = "../../../benches/common/claim.rs"]
mod claim;
#[path = "promote/trace.rs"]
mod trace;

use std::path::Path;
use std::time::Instant;

use medulla_kvcache::{AttentionReport, BlockMass, PromoteKnobs, PromotionPredictor};
use serde_json::{json, Value};

/// Blocks the connector may hold promoted.
const CAPACITY: u32 = 256;
/// Plan latency budgets, in nanoseconds.
const PLAN_P50_BUDGET_NS: u64 = 250_000;
const PLAN_P99_BUDGET_NS: u64 = 1_000_000;
/// Share of the oracle top-256 each plan must cover.
const RECALL_BUDGET: f64 = 0.90;
/// Steps the oracle looks ahead.
const HORIZON: usize = 16;
/// Bytes of predictor state per tracked block.
const MEMORY_BUDGET_BYTES_PER_BLOCK: f64 = 48.0;

/// The knobs of the replay: the defaults, with no neighbour expansion because the trace
/// places hot blocks at random token positions, so a neighbour carries no signal.
fn knobs() -> PromoteKnobs {
    PromoteKnobs {
        neighbor_radius: 0,
        ..PromoteKnobs::default()
    }
}

struct Replay {
    plan_ns: Vec<u64>,
    recalls: Vec<f64>,
    bytes_per_block: f64,
    tracked_blocks: usize,
}

fn replay(trace: &trace::AttentionTrace) -> Replay {
    let hashes = trace::hashes(trace.spec.blocks);
    let knobs = knobs();
    let mut predictor = PromotionPredictor::new();
    let mut selected = vec![false; trace.spec.blocks];
    let mut out = Replay {
        plan_ns: Vec::new(),
        recalls: Vec::new(),
        bytes_per_block: 0.0,
        tracked_blocks: trace.spec.blocks,
    };
    for (step, masses) in trace.masses.iter().enumerate() {
        let report = AttentionReport {
            model_id: "bench".into(),
            model_version: "r1".into(),
            step: step as u64,
            capacity_blocks: CAPACITY,
            resident: hashes
                .iter()
                .zip(&selected)
                .filter(|(_, held)| **held)
                .map(|(hash, _)| hash.clone())
                .collect(),
            blocks: hashes
                .iter()
                .zip(masses)
                .map(|(hash, mass)| BlockMass {
                    hash: hash.clone(),
                    mass: *mass,
                })
                .collect(),
        };
        let started = Instant::now();
        let plan = predictor
            .observe("bench", &report, &knobs, step as u64)
            .expect("the bench report is valid");
        out.plan_ns.push(started.elapsed().as_nanos() as u64);
        for hash in &plan.demote {
            selected[hashes.binary_search(hash).expect("known block")] = false;
        }
        for hash in &plan.promote {
            selected[hashes.binary_search(hash).expect("known block")] = true;
        }
        if step + HORIZON < trace.masses.len() {
            let oracle = trace.oracle_top(step, CAPACITY as usize, HORIZON);
            out.recalls.push(trace::recall(&selected, &oracle));
        }
    }
    let session = predictor.session("bench").expect("the session is live");
    out.bytes_per_block = session.heap_bytes() as f64 / session.tracked_blocks() as f64;
    out
}

fn percentile(sorted: &[u64], q: f64) -> u64 {
    sorted[((sorted.len() as f64 * q) as usize).min(sorted.len() - 1)]
}

fn claim(
    release: &str,
    case: &str,
    configuration: String,
    measured: String,
    breaches: Vec<String>,
    extra: Value,
) -> Value {
    let mut value = json!({
        "release": release,
        "case": case,
        "configuration": configuration,
        "measured_result": measured,
        "passed": breaches.is_empty(),
        "breaches": breaches,
    });
    if let (Some(map), Some(more)) = (value.as_object_mut(), extra.as_object()) {
        map.extend(more.clone());
    }
    value
}

fn main() {
    let spec = trace::TraceSpec::default();
    let trace = trace::generate(&spec);
    let measured = replay(&trace);
    let release = std::env::var("MEDULLA_BENCH_RELEASE").unwrap_or_else(|_| "dev".to_string());
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../benches/receipts");
    let configuration = format!(
        "seed {:#x}, {} blocks, {} steps, Zipf {}, capacity {CAPACITY}",
        spec.seed, spec.blocks, spec.steps, spec.exponent
    );

    let mut sorted = measured.plan_ns.clone();
    sorted.sort_unstable();
    let (p50, p99) = (percentile(&sorted, 0.50), percentile(&sorted, 0.99));
    let mut plan_breaches = Vec::new();
    if p50 > PLAN_P50_BUDGET_NS {
        plan_breaches.push(format!("plan p50 {p50} ns > {PLAN_P50_BUDGET_NS}"));
    }
    if p99 > PLAN_P99_BUDGET_NS {
        plan_breaches.push(format!("plan p99 {p99} ns > {PLAN_P99_BUDGET_NS}"));
    }
    let min_recall = measured
        .recalls
        .iter()
        .cloned()
        .fold(f64::INFINITY, f64::min);
    let mean_recall = measured.recalls.iter().sum::<f64>() / measured.recalls.len() as f64;
    let mut recall_breaches = Vec::new();
    if min_recall < RECALL_BUDGET {
        recall_breaches.push(format!("minimum recall {min_recall:.3} < {RECALL_BUDGET}"));
    }
    let mut memory_breaches = Vec::new();
    if measured.bytes_per_block > MEMORY_BUDGET_BYTES_PER_BLOCK {
        memory_breaches.push(format!(
            "{:.1} bytes per block > {MEMORY_BUDGET_BYTES_PER_BLOCK}",
            measured.bytes_per_block
        ));
    }

    let receipts = [
        claim(
            &release,
            "promote_plan",
            configuration.clone(),
            format!("plan p50 {p50} ns, p99 {p99} ns over {} reports", sorted.len()),
            plan_breaches,
            json!({ "p50_ns": p50, "p99_ns": p99, "reports": sorted.len() }),
        ),
        claim(
            &release,
            "promote_recall",
            configuration.clone(),
            format!("minimum recall {min_recall:.4}, mean {mean_recall:.4} over {HORIZON}-step oracle top-{CAPACITY}"),
            recall_breaches,
            json!({ "min_recall": min_recall, "mean_recall": mean_recall, "horizon_steps": HORIZON }),
        ),
        claim(
            &release,
            "promote_memory",
            configuration,
            format!(
                "{:.2} bytes of predictor state per tracked block over {} blocks",
                measured.bytes_per_block, measured.tracked_blocks
            ),
            memory_breaches,
            json!({ "bytes_per_block": measured.bytes_per_block, "tracked_blocks": measured.tracked_blocks }),
        ),
    ];
    let mut missed = Vec::new();
    for receipt in &receipts {
        let case = receipt["case"].as_str().expect("case name");
        let path = claim::write_receipt(&root, &release, case, receipt).expect("write the receipt");
        println!("receipt {}: {}", path.display(), receipt["measured_result"]);
        for breach in receipt["breaches"].as_array().into_iter().flatten() {
            missed.push(format!("{case}: {}", breach.as_str().unwrap_or("")));
        }
    }
    if !missed.is_empty() {
        eprintln!("promote budgets missed: {}", missed.join("; "));
        std::process::exit(1);
    }
}
