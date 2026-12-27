//! The `insight_selection` question family (MEDULLA-DECISION-ENGINE-R135.10,
//! R135.12, R135.13, R135.14).
//!
//! Which stored run-derived insights apply to one context signature. The model
//! is `medulla_decision_types::decision::program_store::insight`. The family
//! reads every row `DecisionLog` stored under `run_record/insight/` in the
//! caller's tenant, selects with `select_insights` under the policy's
//! `insight.*` knobs and writes nothing. A context signature that is empty, or
//! matches no stored insight, abstains with `UNKNOWN_CONTEXT_SIGNATURE`.

use medulla_decision_statistical_types::decision::statistical::declared::DeclaredOption;
use medulla_decision_stats_records::decision::insight::{
    matches_context, select_insights, text_key,
};
use medulla_graph_core::graph::GraphView;
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_query_types::solve_scalar::digest_text;
use medulla_types::evidence_class::EvidenceClass;
use std::collections::BTreeMap;
use {
    medulla_decision_statistical_types::decision::program_store::insight::Insight,
    medulla_decision_statistical_types::decision::program_store::insight::InsightKnobs,
    medulla_decision_statistical_types::decision::program_store::insight::UnknownContextSignature,
    medulla_decision_statistical_types::decision::program_store::insight::INSIGHT_KEY_PREFIX,
};
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_statistical_types::decision::record::premise::PremiseRef,
    medulla_decision_statistical_types::decision::DecisionPolicy,
    medulla_decision_types::decision::record::ResolutionKind,
};
use {
    medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    medulla_decision_types::decision::statistical::DecideRequest,
    medulla_decision_types::decision::statistical::StatisticalOutcome,
};

use {
    medulla_h_decide_base::decide::stat_executor::Executed,
    medulla_h_decide_base::decide::stat_executor::ExecutionContext,
    medulla_h_decide_base::decide::stat_executor::FamilyPremise,
    medulla_h_decide_base::decide::stat_executor::FamilyPremiseSource,
};

use medulla_h_decide_base::decide::family::DecisionFamily;
use {
    medulla_h_decide_base::decide::family::support::abstained,
    medulla_h_decide_base::decide::family::support::advisory,
    medulla_h_decide_base::decide::family::support::invalid,
    medulla_h_decide_base::decide::family::support::single_option,
    medulla_h_decide_base::decide::family::support::text_param,
};

/// The one option an insight selection question declares.
pub const INSIGHT_OPTION: &str = "insight";
/// The request parameter naming the context signature.
pub const PARAM_CONTEXT_SIGNATURE: &str = "context_signature";
/// The prefix of an answer option that names one selected insight.
pub const ANSWER_PREFIX: &str = "insight:";

/// The family of the `insight_selection` question kind.
pub struct InsightSelectionFamily;

fn signature(request: &DecideRequest) -> Result<&str, String> {
    Ok(text_param(request, PARAM_CONTEXT_SIGNATURE)?.unwrap_or(""))
}

/// The insights stored for the caller's tenant that can be selected in `context_signature`:
/// those whose text has a survivor that matches it. The rows are walked twice, and between the
/// walks only the id of each text's survivor is held.
fn stored(
    ctx: &ExecutionContext,
    context_signature: &str,
    knobs: &InsightKnobs,
) -> Result<Vec<Insight>, String> {
    let walk = || {
        ctx.store
            .decision_rows(ctx.tenant_id, INSIGHT_KEY_PREFIX)
            .map(|row| {
                let insight: Insight = decode_artifact(&row?.1, "insight")?;
                insight.validate().map_err(|error| {
                    invalid(format!("the stored insight is unreadable: {error}"))
                })?;
                Ok::<_, String>(insight)
            })
    };
    let text = |insight: &Insight| digest_text("medulla/insight-text", &text_key(&insight.text));
    let mut survivors: BTreeMap<String, (String, bool)> = BTreeMap::new();
    for insight in walk() {
        let insight = insight?;
        let lowest = survivors.get(&text(&insight));
        if lowest.is_none_or(|(id, _)| insight.insight_id < *id) {
            let matches = matches_context(&insight, context_signature, knobs);
            survivors.insert(text(&insight), (insight.insight_id, matches));
        }
    }
    walk()
        .filter(|insight| match insight {
            Ok(insight) => survivors.get(&text(insight)).is_some_and(|held| held.1),
            Err(_) => true,
        })
        .collect()
}

fn observation(fact: String) -> FamilyPremise {
    FamilyPremise {
        subject: "insight_selection".into(),
        fact,
        class: PremiseClass::Observation,
        source: FamilyPremiseSource::Request(PARAM_CONTEXT_SIGNATURE),
    }
}

impl DecisionFamily for InsightSelectionFamily {
    fn validate_candidates(
        &self,
        options: &[DeclaredOption],
        _principal: &str,
    ) -> Result<(), String> {
        single_option(options, INSIGHT_OPTION)
    }

    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        signature(request).map(|_| ())
    }

    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some((|| {
            let context_signature = signature(request)?;
            let unknown = || {
                abstained(
                    QuestionKind::InsightSelection,
                    &UnknownContextSignature {
                        context_signature: context_signature.to_string(),
                    },
                )
            };
            if context_signature.trim().is_empty() {
                return Ok(unknown());
            }
            let knobs = InsightKnobs::from_policy(policy);
            let selected = select_insights(
                &stored(ctx, context_signature, &knobs)?,
                context_signature,
                &knobs,
            );
            if selected.is_empty() {
                return Ok(unknown());
            }
            let mut executed = advisory(
                selected
                    .iter()
                    .map(|chosen| format!("{ANSWER_PREFIX}{}", chosen.insight.insight_id))
                    .collect(),
            )?;
            executed.family_premises = selected
                .iter()
                .map(|chosen| {
                    observation(format!(
                        "insight:id={};sources={};match_q32={};selection_revision={}",
                        chosen.insight.insight_id,
                        chosen
                            .insight
                            .source_run_ids
                            .iter()
                            .cloned()
                            .collect::<Vec<_>>()
                            .join(","),
                        chosen.match_q32,
                        chosen.insight.selection_revision
                    ))
                })
                .collect();
            Ok(executed)
        })())
    }

    fn premises(
        &self,
        _request: &DecideRequest,
        executed: &Executed,
        policy_digest: &str,
    ) -> Vec<PremiseRef> {
        executed
            .family_premises
            .iter()
            .map(|premise| premise.seal(policy_digest))
            .collect()
    }

    fn resolution_kind(&self, _outcome: &StatisticalOutcome) -> Option<ResolutionKind> {
        Some(ResolutionKind::Statistical)
    }

    fn evidence_class(&self, _outcome: &StatisticalOutcome) -> Option<EvidenceClass> {
        Some(EvidenceClass::Observation)
    }
}
