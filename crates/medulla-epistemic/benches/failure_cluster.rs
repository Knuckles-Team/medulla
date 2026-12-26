//! Clustering latency of the failure-pattern kernel (MEDULLA-DECISION-ENGINE-R701.2).
//!
//! Workload: fixtures of 10, 1,000 and 100,000 failed runs cluster into three patterns.
//! Budget: each clustering pass stays under 5 s. The unit test holds the functional claims
//! (three patterns, counts sum to the input, determinism); the bound is a timing claim, so it
//! is enforced here, in the release profile.
//!
//! Run: `cargo bench -p medulla-epistemic --bench failure_cluster`

use std::time::{Duration, Instant};

use medulla_decision_statistical_types::failure_patterns::FailureRecord;
use medulla_epistemic::failure_patterns::{cluster, ClusterParams};
use medulla_method_contract::contract::BoundedVec;

/// The budget of the row: 5 s per pass at the largest fixture.
const CLUSTER_BUDGET: Duration = Duration::from_secs(5);

const PARAMS: ClusterParams = ClusterParams {
    context_steps: 2,
    min_count: 3,
};

fn record(id: usize, class: &str, tool: &str, at_ms: u64) -> FailureRecord {
    FailureRecord {
        record_id: format!("r{id}"),
        run_trace_id: format!("rt{id}"),
        error_class: class.to_string(),
        tool: tool.to_string(),
        step_kind: "tool_call".to_string(),
        steps: BoundedVec::new(
            ["plan", "read", "search", "answer"]
                .iter()
                .map(ToString::to_string)
                .collect(),
        )
        .unwrap(),
        failing_index: 2,
        at_ms,
    }
}

fn fixture(n: usize) -> Vec<FailureRecord> {
    (0..n)
        .map(|i| match i % 3 {
            0 => record(i, "Timeout after 30 s", "search", i as u64),
            1 => record(
                i,
                &format!(
                    "HTTP {} at 7c9e6679-7425-40de-944b-e07fc1f90ae7",
                    500 + i % 7
                ),
                "fetch",
                i as u64,
            ),
            _ => record(i, &format!("bad id deadbeef{i:08x}"), "write", i as u64),
        })
        .collect()
}

// spec: MEDULLA-DECISION-ENGINE-R701.2
fn main() {
    for n in [10_usize, 1_000, 100_000] {
        let records = fixture(n);
        let started = Instant::now();
        let patterns = cluster(&records, &PARAMS);
        let elapsed = started.elapsed();
        assert_eq!(patterns.len(), 3, "n = {n}");
        println!("failure_cluster n={n}: {elapsed:?}");
        assert!(
            elapsed < CLUSTER_BUDGET,
            "clustering {n} items took {elapsed:?}"
        );
    }
}
