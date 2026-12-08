//! The engine semantic stage worker's series (MEDULLA-FEDERATED-QUERY-R756.8).
//!
//! `medulla_semantic_worker_claimed_total{stage}`, `medulla_semantic_worker_completed_total{stage}`,
//! `medulla_semantic_worker_refused_total{code}` and the gauge `medulla_semantic_worker_lag_ms`.
//! No label holds a source text, a tenant name or a lease id. The same counts are kept in
//! process atomics so `Method::Introspect` reads them in a build without the `metrics` feature.

use std::sync::atomic::{AtomicI64, AtomicU64, Ordering};

use super::KernelMetrics;

/// The stages the worker runs, in order; the index of a stage in the counters.
pub const STAGES: [&str; 5] = ["S1", "S2", "S3", "S4", "S5"];

/// The refusal codes the worker counts (MEDULLA-FEDERATED-QUERY-R756.1).
pub const CODES: [&str; 7] = [
    "SEMANTIC_WORKER_NO_EMBEDDER",
    "SEMANTIC_WORKER_SOURCE_STALE",
    "SEMANTIC_WORKER_LEASE_LOST",
    "SEMANTIC_WORKER_STAGE_FAILED",
    "SEMANTIC_WORKER_STAGE_TIMEOUT",
    "SEMANTIC_WORKER_BACKPRESSURE",
    "SEMANTIC_WORKER_GENERATION_SUPERSEDED",
];

#[derive(Default)]
struct Counts {
    claimed: [AtomicU64; 5],
    completed: [AtomicU64; 5],
    refused: [AtomicU64; 7],
    lag_ms: AtomicU64,
    in_flight: AtomicI64,
    /// The most leases in flight at once since the process started.
    peak_in_flight: AtomicI64,
    /// The most leases one claim returned since the process started.
    max_claim: AtomicU64,
    /// Passes the worker has run since the process started.
    passes: AtomicU64,
}

fn counts() -> &'static Counts {
    static COUNTS: std::sync::OnceLock<Counts> = std::sync::OnceLock::new();
    COUNTS.get_or_init(Counts::default)
}

/// What the worker has done since the process started.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SemanticWorkerSnapshot {
    /// Leases claimed, over all stages.
    pub claimed: u64,
    /// Leases completed, over all stages.
    pub completed: u64,
    /// Completions of S5, which hand a generation to S6.
    pub completed_s5: u64,
    /// Leases refused or deferred, over all codes.
    pub refused: u64,
    /// The age of the oldest pending lease at the last pass.
    pub lag_ms: u64,
    /// Leases claimed and not yet completed or released.
    pub in_flight: u64,
    /// The most leases in flight at once.
    pub peak_in_flight: u64,
    /// The most leases one claim returned.
    pub max_claim: u64,
    /// Passes the worker has run.
    pub passes: u64,
    /// Passes and targets stopped at a cap and re-armed (`SEMANTIC_WORKER_BACKPRESSURE`).
    pub backpressure: u64,
}

fn stage_index(stage: &str) -> Option<usize> {
    STAGES.iter().position(|known| *known == stage)
}

/// The counts and lag now.
pub fn snapshot() -> SemanticWorkerSnapshot {
    let counts = counts();
    let sum = |cells: &[AtomicU64]| cells.iter().map(|cell| cell.load(Ordering::Relaxed)).sum();
    SemanticWorkerSnapshot {
        claimed: sum(&counts.claimed),
        completed: sum(&counts.completed),
        completed_s5: counts.completed[4].load(Ordering::Relaxed),
        refused: sum(&counts.refused),
        lag_ms: counts.lag_ms.load(Ordering::Relaxed),
        in_flight: u64::try_from(counts.in_flight.load(Ordering::Relaxed)).unwrap_or(0),
        peak_in_flight: u64::try_from(counts.peak_in_flight.load(Ordering::Relaxed)).unwrap_or(0),
        max_claim: counts.max_claim.load(Ordering::Relaxed),
        passes: counts.passes.load(Ordering::Relaxed),
        backpressure: refused_count("SEMANTIC_WORKER_BACKPRESSURE"),
    }
}

/// Move the in-flight lease count by `delta` (a claim adds, a completion or release subtracts).
pub fn add_in_flight(delta: i64) {
    let now = counts().in_flight.fetch_add(delta, Ordering::Relaxed) + delta;
    counts().peak_in_flight.fetch_max(now, Ordering::Relaxed);
}

/// Record that one claim returned `leases` leases.
pub fn record_claim(leases: u64) {
    counts().max_claim.fetch_max(leases, Ordering::Relaxed);
}

/// Record that the worker finished one pass.
pub fn record_pass() {
    counts().passes.fetch_add(1, Ordering::Relaxed);
}

/// The refusals counted under `code` since the process started.
pub fn refused_count(code: &str) -> u64 {
    CODES
        .iter()
        .position(|known| *known == code)
        .map_or(0, |at| counts().refused[at].load(Ordering::Relaxed))
}

#[cfg(feature = "metrics")]
impl KernelMetrics {
    /// Count one lease of `stage` (`S1` to `S5`) claimed.
    pub fn semantic_worker_claimed(&self, stage: &str) {
        if let Some(at) = stage_index(stage) {
            counts().claimed[at].fetch_add(1, Ordering::Relaxed);
            self.semantic_worker_claimed_total
                .with_label_values(&[stage])
                .inc();
        }
    }

    /// Count one lease of `stage` completed.
    pub fn semantic_worker_completed(&self, stage: &str) {
        if let Some(at) = stage_index(stage) {
            counts().completed[at].fetch_add(1, Ordering::Relaxed);
            self.semantic_worker_completed_total
                .with_label_values(&[stage])
                .inc();
        }
    }

    /// Count one refusal or deferral under `code`.
    pub fn semantic_worker_refused(&self, code: &str) {
        if let Some(at) = CODES.iter().position(|known| *known == code) {
            counts().refused[at].fetch_add(1, Ordering::Relaxed);
            self.semantic_worker_refused_total
                .with_label_values(&[code])
                .inc();
        }
    }

    /// Publish the worker's lag: the age of its oldest pending lease.
    pub fn set_semantic_worker_lag_ms(&self, lag_ms: u64) {
        counts().lag_ms.store(lag_ms, Ordering::Relaxed);
        self.semantic_worker_lag_ms
            .set(i64::try_from(lag_ms).unwrap_or(i64::MAX));
    }
}

#[cfg(not(feature = "metrics"))]
impl KernelMetrics {
    /// Count one lease of `stage` (`S1` to `S5`) claimed.
    pub fn semantic_worker_claimed(&self, stage: &str) {
        if let Some(at) = stage_index(stage) {
            counts().claimed[at].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Count one lease of `stage` completed.
    pub fn semantic_worker_completed(&self, stage: &str) {
        if let Some(at) = stage_index(stage) {
            counts().completed[at].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Count one refusal or deferral under `code`.
    pub fn semantic_worker_refused(&self, code: &str) {
        if let Some(at) = CODES.iter().position(|known| *known == code) {
            counts().refused[at].fetch_add(1, Ordering::Relaxed);
        }
    }

    /// Publish the worker's lag: the age of its oldest pending lease.
    pub fn set_semantic_worker_lag_ms(&self, lag_ms: u64) {
        counts().lag_ms.store(lag_ms, Ordering::Relaxed);
    }
}
