//! MEDULLA-DECISION-ENGINE-R803: wires the contrastive harness composition
//! decision into the `HarnessContrast` `Decide` question kind.
//!
//! The caller declares each candidate component version as an option
//! (`CandidateSource::Declared`: option id = the version's node id, the four
//! measured deltas as declared numbers, the probe trace id as a declared
//! text) and names the task, the task class, the baseline trace, the
//! identical probe conditions and the evidence graph as typed request
//! params. The handler reads the held versions, the probe runs and the
//! stored contrasts out of the RLS-filtered graph snapshot, runs the pure
//! kernel (`medulla_decision_types::decision::harness_contrast::decide_contrast`) and
//! seals the decision as an `Explored` or `Abstained` outcome over an
//! inline matrix that carries exactly the pinned per-candidate deltas.

use std::collections::{BTreeMap, BTreeSet};

use medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption;
use medulla_decision_stats::decision::features::FeatureMatrix;
use medulla_decision_stats::decision::ladder::LadderResult;
use medulla_decision_types::decision::record::outcome::RefusalOrigin;
use medulla_decision_types::{
    decision::harness_contrast::decide_contrast, decision::harness_contrast::matrix_values,
    decision::harness_contrast::ContrastCandidate, decision::harness_contrast::ContrastEvidence,
    decision::harness_contrast::ContrastKnobs, decision::harness_contrast::HarnessContrastRefusal,
    decision::harness_contrast::CONTRAST_FEATURE_NAMES,
};
use medulla_work_types_orchestration::orchestration::is_harness_component_write;
use medulla_work_types_orchestration::{
    orchestration::improvement::decode_harness_contrast_write,
    orchestration::improvement::decode_harness_probe_run_write,
    orchestration::improvement::HarnessContrast, orchestration::improvement::HarnessProbeRun,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::CandidateSource,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::StatisticalOutcome,
    medulla_decision_types::decision::statistical::TypedValue,
};
use {
    medulla_decision_statistical_types::decision::UnitRationalWire,
    medulla_decision_types::decision::record::AbstainReason,
};

use super::run_record::read_run_trace;
use super::stat_executor::{Executed, ExecutionContext};
use super::stat_support::{filtered_view, invalid_parameter};
use medulla_decision_types::decision::harness_contrast::{measure_contrast, MeasuredRun};
use medulla_persistence_catalog_ledgers::usage_ledger::UsageLedgerExt;

/// The closed set of typed params a `harness_contrast` question must carry.
const PARAM_TASK_REF: &str = "task_ref";
const PARAM_TASK_CLASS: &str = "task_class";
const PARAM_CONDITIONS_DIGEST: &str = "conditions_digest";
const PARAM_BASELINE_TRACE: &str = "baseline_trace_id";
const PARAM_GRAPH: &str = "graph";

/// One declared candidate, pulled from its option's facts.
struct DeclaredCandidate {
    version_ref: String,
    probe_trace_id: Option<String>,
    deltas: HarnessContrast,
}

fn typed_param<'a>(request: &'a DecideRequest, name: &str, what: &str) -> Result<&'a str, String> {
    request
        .params
        .iter()
        .find(|param| param.name == name)
        .and_then(|param| match &param.value {
            TypedValue::Text(text) if !text.trim().is_empty() => Some(text.as_str()),
            TypedValue::Iri(iri) if !iri.trim().is_empty() => Some(iri.as_str()),
            _ => None,
        })
        .ok_or_else(|| {
            invalid_parameter(format!(
                "a question that reads a named graph requires a {name} ({what}) param"
            ))
        })
}

/// The probe trace id one option declares, if it names one.
fn declared_trace(option: &DeclaredOption) -> Result<Option<String>, String> {
    match option
        .texts
        .iter()
        .find(|text| text.key == "probe_trace_id")
    {
        None => Ok(None),
        Some(text) if text.text.trim().is_empty() => Ok(None),
        Some(text) => Ok(Some(text.text.clone())),
    }
}

/// Open the evidence graph of a `harness_contrast` question before any
/// read: named by its `graph` typed param, read through the same
/// RLS-filtered snapshot a graph-sourced candidate plan gets.
pub async fn contrast_evidence_view(
    state: &std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    verified: &medulla_server_request_identity::authority_context::VerifiedRequestContext,
    request: &DecideRequest,
) -> Result<medulla_graph_core::graph::GraphView, String> {
    let graph = typed_param(request, PARAM_GRAPH, "text")?;
    filtered_view(state, verified, graph).await
}

/// `Some` only for a `HarnessContrast` question: the executed decision to
/// seal in place of the ordinary scored ladder.
pub fn contrast_executed(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    policy: &medulla_decision_statistical_types::decision::DecisionPolicy,
    graph_view: Option<&medulla_graph_core::graph::GraphView>,
) -> Option<Result<Executed, String>> {
    (request.question.kind == QuestionKind::HarnessContrast).then(|| {
        compute(
            ctx,
            request,
            &ContrastKnobs::from_policy(policy),
            graph_view,
        )
    })
}

/// The stored probe run behind one trace id, when the view holds a
/// well-formed record there.
fn probe_run(
    view: &medulla_graph_core::graph::GraphView,
    trace_id: &str,
) -> Option<HarnessProbeRun> {
    view.node_row_object(&format!("harness-probe-run:{trace_id}"))
        .and_then(|props| decode_harness_probe_run_write(&props).ok())
}

/// The stored contrast behind one node id, when the view holds a
/// well-formed record there.
fn stored_contrast(
    view: &medulla_graph_core::graph::GraphView,
    node_id: &str,
) -> Option<HarnessContrast> {
    view.node_row_object(node_id)
        .and_then(|props| decode_harness_contrast_write(&props).ok())
}

/// The relationship name of the edge from a `:Score` node to the run it scores
/// (the `scoresRun` object property of the dataplatform ontology).
const SCORES_RUN: &str = "scoresRun";

/// The independent `:Score` values of one run in the view, in millionths of
/// each row's range: the `:Score` nodes with a `scoresRun` edge to the run's
/// node and whose grader kind may decide a promotion
/// (MEDULLA-DECISION-ENGINE-R803.7). `scoresRun` is an object property, so it is
/// read as an edge, never as a literal on the score node.
fn run_scores_ppm(view: &medulla_graph_core::graph::GraphView, run_id: &str) -> Vec<i64> {
    run_scores_graded(view, run_id)
        .into_iter()
        .filter_map(|(ppm, independent)| independent.then_some(ppm))
        .collect()
}

/// Every `:Score` of one run in the view as `(ppm, independent)`, in score id
/// order: `independent` is whether the score's grader kind may decide a
/// promotion. A score with no grader kind is not independent. The bundle
/// promotion evidence (MEDULLA-DECISION-ENGINE-R805.12) reads the same
/// scores and requires every one of them independent.
pub(super) fn run_scores_graded(
    view: &medulla_graph_core::graph::GraphView,
    run_id: &str,
) -> Vec<(i64, bool)> {
    let mut rows: Vec<(&String, i64, bool)> = Vec::new();
    for ((score_id, target), blobs) in &view.edge_properties {
        if target != run_id
            || !blobs.iter().any(|blob| {
                medulla_types::msgpack::decode_property_value(blob)
                    .ok()
                    .and_then(|v| {
                        v.get("relationship")
                            .and_then(|r| r.as_str())
                            .map(|r| r == SCORES_RUN)
                    })
                    .unwrap_or(false)
            })
        {
            continue;
        }
        let Some(blob) = view.node_properties.get(score_id) else {
            continue;
        };
        let Ok(serde_json::Value::Object(props)) =
            medulla_types::msgpack::decode_property_value(blob)
        else {
            continue;
        };
        if props.get("node_type").and_then(|v| v.as_str()) != Some("Score") {
            continue;
        }
        let independent = props
            .get("grader_kind")
            .and_then(|v| {
                serde_json::from_value::<
                    medulla_decision_policy_types::decision::held_out::GraderKind,
                >(v.clone())
                .ok()
            })
            .is_some_and(|kind| kind.decides_promotion());
        let number = |key: &str| props.get(key).and_then(|v| v.as_f64());
        let (Some(value), Some(min), Some(max)) =
            (number("value"), number("range_min"), number("range_max"))
        else {
            continue;
        };
        if max <= min {
            continue;
        }
        let ppm = ((value - min) / (max - min) * 1_000_000.0).round() as i64;
        rows.push((score_id, ppm.clamp(0, 1_000_000), independent));
    }
    rows.sort();
    rows.into_iter()
        .map(|(_, ppm, independent)| (ppm, independent))
        .collect()
}

fn refusal_text(
    kind: HarnessContrastRefusal,
    options: &[DeclaredOption],
    held: &BTreeSet<String>,
    knobs: &ContrastKnobs,
) -> String {
    use HarnessContrastRefusal as K;
    let detail = match kind {
        K::MinCandidates => {
            format!(
                "a contrast decides over at least {} candidate versions",
                knobs.min_candidates
            )
        }
        K::TooManyCandidates => {
            format!(
                "a contrast decides over at most {} candidate versions",
                knobs.max_candidates
            )
        }
        K::VersionUnknown => {
            let missing = options
                .iter()
                .find(|option| !held.contains(&option.option_id))
                .map(|option| option.option_id.clone())
                .unwrap_or_default();
            if missing.is_empty() {
                "the graph does not hold a candidate version".to_string()
            } else {
                format!("the graph does not hold {missing}")
            }
        }
        K::TraceMismatch => {
            "the named probe trace does not agree with the stored evidence".to_string()
        }
    };
    let code =
        AbstainReason::from_refusal(RefusalOrigin::Decide(QuestionKind::HarnessContrast), &kind)
            .code();
    format!("{}: {detail}", code.as_str())
}

/// Read the evidence out of the view and run the kernel.
fn compute(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    knobs: &ContrastKnobs,
    graph_view: Option<&medulla_graph_core::graph::GraphView>,
) -> Result<Executed, String> {
    let view = graph_view.ok_or_else(|| {
        invalid_parameter("a harness_contrast question reads its evidence from a named graph")
    })?;
    let task_ref = typed_param(request, PARAM_TASK_REF, "text")?;
    let task_class = typed_param(request, PARAM_TASK_CLASS, "iri")?;
    let conditions_digest = typed_param(request, PARAM_CONDITIONS_DIGEST, "text")?;
    let baseline_trace_id = typed_param(request, PARAM_BASELINE_TRACE, "text")?;
    let CandidateSource::Declared { options } = &request.candidates else {
        return Err(invalid_parameter(
            "a harness_contrast question declares its own candidates",
        ));
    };
    if options.len() < knobs.min_candidates || options.len() > knobs.max_candidates {
        return Err(invalid_parameter(format!(
            "a contrast decides over {} to {} declared candidates",
            knobs.min_candidates, knobs.max_candidates
        )));
    }
    let baseline_trace = read_run_trace(ctx, baseline_trace_id)?;
    let catalog = medulla_decision_policy_types::usage::PriceCatalog {
        aliases: BTreeMap::new(),
        entries: ctx
            .store
            .price_entries(ctx.tenant_id)
            .map_err(|e| e.to_string())?,
    };
    let mut declared: Vec<DeclaredCandidate> = Vec::with_capacity(options.len());
    let mut held_versions = BTreeSet::new();
    let mut probe_runs: BTreeMap<String, HarnessProbeRun> = BTreeMap::new();
    let mut stored_contrasts: BTreeMap<String, HarnessContrast> = BTreeMap::new();
    for option in options {
        let probe_trace_id = declared_trace(option)?;
        let candidate_trace = match &probe_trace_id {
            Some(trace) => read_run_trace(ctx, trace)?,
            None => None,
        };
        let measured = match (&baseline_trace, &candidate_trace) {
            (Some(base), Some(cand)) => {
                let cost = |run: &str| {
                    ctx.store
                        .run_cost_micro(ctx.tenant_id, run, &catalog)
                        .map_err(|e| e.to_string())
                };
                let (base_scores, cand_scores) = (
                    run_scores_ppm(view, &base.run_id),
                    run_scores_ppm(view, &cand.run_id),
                );
                measure_contrast(
                    task_ref,
                    conditions_digest,
                    &MeasuredRun {
                        trace: base,
                        scores_ppm: &base_scores,
                        cost_micro: cost(&base.run_id)?,
                    },
                    &MeasuredRun {
                        trace: cand,
                        scores_ppm: &cand_scores,
                        cost_micro: cost(&cand.run_id)?,
                    },
                )
            }
            _ => None,
        };
        // An absent trace, score or price leaves the candidate unprobed: the
        // kernel abstains `insufficient_evidence` and no number is invented.
        let probe_trace_id = probe_trace_id.filter(|_| measured.is_some());
        let deltas = measured.unwrap_or_else(|| HarnessContrast {
            task_ref: task_ref.to_string(),
            conditions_digest: conditions_digest.to_string(),
            run_a_trace_id: baseline_trace_id.to_string(),
            run_b_trace_id: String::new(),
            retry_delta: 0,
            tool_selection_delta: 0,
            eval_score_delta: 0,
            cost_delta: 0,
        });
        if view
            .node_row_object(&option.option_id)
            .is_some_and(|props| is_harness_component_write(&props))
        {
            held_versions.insert(option.option_id.clone());
        }
        if let Some(trace) = &probe_trace_id {
            if let Some(run) = probe_run(view, trace) {
                probe_runs.insert(trace.clone(), run);
            }
        }
        if let Some(baseline) = probe_run(view, baseline_trace_id) {
            probe_runs.insert(baseline_trace_id.to_string(), baseline);
        }
        if let Some(contrast) = stored_contrast(view, &deltas.node_id()) {
            stored_contrasts.insert(deltas.node_id(), contrast);
        }
        declared.push(DeclaredCandidate {
            version_ref: option.option_id.clone(),
            probe_trace_id,
            deltas,
        });
    }
    let evidence = ContrastEvidence {
        held_versions: &held_versions,
        probe_runs: &probe_runs,
        stored_contrasts: &stored_contrasts,
    };
    let candidates: Vec<ContrastCandidate<'_>> = declared
        .iter()
        .map(|candidate| ContrastCandidate {
            version_ref: &candidate.version_ref,
            probe_trace_id: candidate.probe_trace_id.as_deref(),
            deltas: &candidate.deltas,
        })
        .collect();
    let decision = decide_contrast(
        task_ref,
        task_class,
        conditions_digest,
        baseline_trace_id,
        &candidates,
        &evidence,
        knobs,
    )
    .map_err(|kind| refusal_text(kind, options.as_slice(), &held_versions, knobs))?;
    let outcome = match &decision.adopted_version_ref {
        Some(ref_) => StatisticalOutcome::Explored {
            option_id: ref_.clone(),
            propensity: UnitRationalWire::new(1, 1)
                .map_err(|detail| invalid_parameter(format!("propensity: {detail}")))?,
        },
        None => StatisticalOutcome::Abstained {
            reasons: medulla_method_contract::contract::BoundedVec::new(vec![
                AbstainReason::InsufficientConfidence,
            ])
            .expect("one reason is inside the bound"),
        },
    };
    Ok(Executed {
        matrix: Some(FeatureMatrix {
            candidate_ids: decision.candidate_version_refs.iter().cloned().collect(),
            feature_names: CONTRAST_FEATURE_NAMES
                .iter()
                .map(|name| name.to_string())
                .collect(),
            values: matrix_values(&decision),
        }),
        ladder: LadderResult {
            outcome,
            calibration: None,
            explained: None,
            audit: None,
            logging: Vec::new(),
        },
        reading: None,
        seed: [0u8; 32],
        harness_contrast: Some(decision),
        family: None,
        family_premises: Vec::new(),
        route: None,
    })
}
