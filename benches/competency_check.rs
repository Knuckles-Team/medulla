//! Competency checks over a staging graph (MEDULLA-INGEST-WORKER-R002.17).
//!
//! Nightly bench group `ingest/competency_check`: 64 questions over a staging graph of 10,000
//! facts. Budget per question: p50 below 50 ms, p99 below 250 ms; peak resident memory (`VmHWM`)
//! below 256 MiB. The run exits non-zero when a budget is exceeded. A service level, not a pull
//! request gate.
//!
// spec: MEDULLA-INGEST-WORKER-R002.17
//!
//! Run: cargo bench --bench competency_check --features blob,rdf

use std::collections::BTreeSet;
use std::time::{Duration, Instant};

use medulla_graph_core::graph::GraphCore;
use medulla_handler_ingest_repository::competency_check::check_competency;
use medulla_ingestion_types::competency_check::{
    CompetencyCheckRequest, CompetencyQuestion, CqExpect,
};

const NS: &str = "http://example.org/family#";
const FACTS: usize = 10_000;
const QUESTIONS: usize = 64;
const BUDGET_P50: Duration = Duration::from_millis(50);
const BUDGET_P99: Duration = Duration::from_millis(250);
const BUDGET_MIB: f64 = 256.0;

fn high_water_mib() -> f64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|status| {
            status
                .lines()
                .find(|line| line.starts_with("VmHWM:"))
                .and_then(|line| line.split_whitespace().nth(1)?.parse::<f64>().ok())
        })
        .map_or(0.0, |kib| kib / 1024.0)
}

fn main() {
    let core = GraphCore::new();
    let triples: Vec<_> = (0..FACTS)
        .map(|n| {
            let triple = format!(
                "<{NS}Person{}> <{NS}hasParent> <{NS}Person{}> .",
                n % 5_000,
                (n * 3 + 1) % 5_000
            );
            medulla_rdf::mapping::parse_turtle(&triple)
                .expect("bench triple parses")
                .remove(0)
        })
        .collect();
    medulla_rdf::mapping::load_triples(
        &core,
        &mut medulla_rdf::mapping::IriStore::default(),
        "staging",
        triples,
    )
    .expect("bench graph loads");
    let view = core.analysis_snapshot();
    let declared: BTreeSet<String> = BTreeSet::from([format!("{NS}hasParent")]);
    let mut samples = Vec::with_capacity(QUESTIONS);
    for question in 0..QUESTIONS {
        let request = CompetencyCheckRequest {
            proposal_id: "proposal".into(),
            sample_id: "sample".into(),
            questions: vec![CompetencyQuestion {
                id: format!("q{question}"),
                text: "Who has this parent?".into(),
                sparql: format!(
                    "SELECT ?child WHERE {{ ?child <{NS}hasParent> <{NS}Person{}> }}",
                    question % 5_000
                ),
                expect: CqExpect::NonEmpty,
            }],
        };
        let started = Instant::now();
        let results = check_competency(&request, &declared, &core, &view).expect("question runs");
        samples.push(started.elapsed());
        assert_eq!(results.len(), 1);
    }
    samples.sort();
    let p50 = samples[samples.len() / 2];
    let p99 = samples[(samples.len() * 99 / 100).min(samples.len() - 1)];
    let peak = high_water_mib();
    println!(
        "ingest/competency_check p50 = {p50:?} (budget {BUDGET_P50:?}) p99 = {p99:?} (budget {BUDGET_P99:?}) peak_mib = {peak:.1} (budget {BUDGET_MIB})"
    );
    assert!(p50 < BUDGET_P50, "p50 {p50:?} exceeds {BUDGET_P50:?}");
    assert!(p99 < BUDGET_P99, "p99 {p99:?} exceeds {BUDGET_P99:?}");
    assert!(
        peak < BUDGET_MIB,
        "peak {peak:.1} MiB exceeds {BUDGET_MIB} MiB"
    );
}
