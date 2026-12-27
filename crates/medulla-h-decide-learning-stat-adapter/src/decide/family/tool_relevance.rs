//! The `tool_relevance` question family (MEDULLA-DECISION-ENGINE-R134.110.3).
//!
//! Which tools a role should see for one task. The model is
//! `medulla_decision_types::decision::tool_relevance`. The family reads the
//! tenant's [`ToolIndex`](crate::decide::tool_index::ToolIndex) (R134.110.7),
//! fuses the lexical and embedding arms (`fuse_tool_ranks`, R134.110.2),
//! ranks and selects a covering subset (`rank_tools_by_relevance`, R134.2) and
//! seals an advisory answer with one scored option per selected tool, in rank
//! order. Visibility and tenant filtering happen before any score: the index
//! holds only the tenant's published tools the library serves to it. A catalog
//! change reaches the ranking through the library generation the index
//! compares; there is no second catalog hook. Nothing is written.

use medulla_decision_statistical_types::decision::tool_set::ToolSet;
use medulla_decision_stats::decision::tool_relevance::{
    fuse_tool_ranks, rank_tools_by_relevance, SeenTools,
};
use medulla_decision_types::decision::tool_relevance::{
    rrf_k_from_policy, AssignedTool, ToolAssignmentRequest, ToolRankingKnobs, ToolRelevanceRefusal,
    UNKNOWN_ROLE,
};
use medulla_graph_core::graph::GraphView;
use medulla_h_decide_base::decide::family::support::seen_of;
use medulla_types::evidence_class::EvidenceClass;
use medulla_types_contract::contract::BoundedVec;
use std::collections::BTreeMap;
use std::sync::Arc;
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
    medulla_decision_types::decision::statistical::TypedValue,
};

use {
    medulla_h_decide_base::decide::stat_executor::Executed,
    medulla_h_decide_base::decide::stat_executor::ExecutionContext,
    medulla_h_decide_base::decide::stat_executor::FamilyPremise,
    medulla_h_decide_base::decide::stat_executor::FamilyPremiseSource,
};
use {
    medulla_h_decide_base::decide::tool_index::ToolIndex,
    medulla_h_decide_base::decide::tool_index::ToolIndexCache,
};

use {
    medulla_h_decide_base::decide::family::support::abstained,
    medulla_h_decide_base::decide::family::support::advisory,
    medulla_h_decide_base::decide::family::support::invalid,
};

use medulla_h_decide_base::decide::family::DecisionFamily;

/// The parameter carrying the typed assignment request.
pub const PARAM_ASSIGNMENT: &str = "tool_assignment";

/// The most tools of unknown cost an answer names; it counts all of them.
const MAX_NAMED_LEFT_OUT: usize = 5;

/// The family of the `tool_relevance` question kind.
pub struct ToolRelevanceFamily;

/// The assignment a tool_relevance question asks for: its one parameter. The guard of `Decide` and
/// the ranking read the same one, so a second parameter can not stand for the set of the first.
pub fn assignment(request: &DecideRequest) -> Result<&ToolAssignmentRequest, String> {
    match request.params.as_slice() {
        [param] if param.name == PARAM_ASSIGNMENT => match &param.value {
            TypedValue::ToolAssignment(assignment) => Ok(assignment.as_ref()),
            _ => Err(invalid(format!(
                "parameter {PARAM_ASSIGNMENT} is not a tool_assignment"
            ))),
        },
        _ => Err(invalid(format!(
            "a tool_relevance question requires exactly one parameter, {PARAM_ASSIGNMENT}"
        ))),
    }
}

fn claim(fact: String, field: &'static str) -> FamilyPremise {
    FamilyPremise {
        subject: "tool_relevance".into(),
        fact,
        class: PremiseClass::Claim,
        source: FamilyPremiseSource::Request(field),
    }
}

/// The ranking of one question with the index it was read from.
pub struct FusedRanking {
    pub index: Arc<ToolIndex>,
    /// The tools of the question's set that are shown to the asker.
    pub set: ToolSet,
    pub tools: Vec<AssignedTool>,
}

/// The tenant's tool index and the fused ranking of its visible tools for `asked`, best first.
/// An empty catalog answers an empty ranking before the role is looked up. The one route to a
/// tool ranking: the `tool_relevance` family and the process plan family (MEDULLA-CQ-ORCH-R704.3)
/// both read it.
pub fn fused_ranking(
    ctx: &ExecutionContext,
    policy: &DecisionPolicy,
    asked: &ToolAssignmentRequest,
) -> Result<FusedRanking, String> {
    let set = seen_of(&asked.tool_set(), ctx.reader);
    let index = ToolIndexCache::of(ctx.store)
        .get(ctx.store, ctx.tenant_id)
        .map_err(invalid)?;
    if index.catalog.tools().is_empty() {
        return Ok(FusedRanking {
            index,
            set,
            tools: Vec::new(),
        });
    }
    let seen = SeenTools::new(set.clone(), role_tools(&index, asked)?);
    let tools = fuse_tool_ranks(&index.catalog, asked, &seen, rrf_k_from_policy(policy))
        .map_err(|error| invalid(error.to_string()))?;
    Ok(FusedRanking { index, set, tools })
}

/// The tools that the role of `asked` allows, or `None` when it names no role.
fn role_tools<'a>(
    index: &'a ToolIndex,
    asked: &ToolAssignmentRequest,
) -> Result<Option<&'a [String]>, String> {
    let role = &asked.agent_role_iri;
    if role.is_empty() {
        return Ok(None);
    }
    match index.roles.get(role) {
        Some(allowed) => Ok(Some(allowed.as_slice())),
        None => Err(invalid(format!(
            "{}: {role} names no published toolset",
            UNKNOWN_ROLE.as_str()
        ))),
    }
}

/// How many tools the ranking held, and which it could not hold
/// (MEDULLA-DECISION-ENGINE-R134.110.5). A role nobody published allows no tool.
fn considered(
    index: &ToolIndex,
    set: &ToolSet,
    asked: &ToolAssignmentRequest,
    ranked: usize,
) -> FamilyPremise {
    let allowed = role_tools(index, asked).unwrap_or(Some(&[]));
    let left_out = index
        .catalog
        .left_out(&SeenTools::new(set.clone(), allowed));
    let named = &left_out[..left_out.len().min(MAX_NAMED_LEFT_OUT)];
    let fact = format!(
        "tools_considered={ranked};unknown_cost={};first={}",
        left_out.len(),
        named.join(",")
    );
    claim(fact, PARAM_ASSIGNMENT)
}

fn conclude(
    ctx: &ExecutionContext,
    request: &DecideRequest,
    policy: &DecisionPolicy,
) -> Result<Executed, String> {
    let asked = assignment(request)?;
    asked
        .validate()
        .map_err(|error| invalid(error.to_string()))?;
    let FusedRanking {
        index,
        set,
        tools: fused,
    } = fused_ranking(ctx, policy, asked)?;
    let kind = QuestionKind::ToolRelevance;
    if fused.is_empty() {
        let mut empty = abstained(kind, &ToolRelevanceRefusal::EmptyCatalog);
        empty.family_premises = vec![considered(&index, &set, asked, 0)];
        return Ok(empty);
    }
    let tool = |assigned: &AssignedTool| {
        index
            .catalog
            .tool(&assigned.tool_id)
            .map(|tool| &tool.entry)
    };
    let affordable = |assigned: &AssignedTool| {
        tool(assigned).is_some_and(|entry| entry.token_cost <= asked.context_budget_tokens)
    };
    if !fused.iter().any(affordable) {
        return Ok(abstained(kind, &ToolRelevanceRefusal::BudgetBelowMinimum));
    }
    let mut knobs = ToolRankingKnobs::from_policy(policy);
    knobs.top_k = knobs.top_k.min(asked.top_k);
    // The ranking keeps the best `top_k`, and `fused` names them first.
    let best = &fused[..fused.len().min(knobs.top_k as usize)];
    let entries: Vec<_> = best.iter().filter_map(tool).cloned().collect();
    let relevance: BTreeMap<String, i64> = best
        .iter()
        .map(|assigned| (assigned.tool_id.clone(), assigned.relevance_q32))
        .collect();
    let ranking = match rank_tools_by_relevance(
        &entries,
        &relevance,
        &asked.required_capabilities,
        asked.context_budget_tokens,
        &knobs,
    ) {
        Ok(ranking) => ranking,
        Err(refused) => return Ok(abstained(kind, &refused)),
    };
    // One scored option per selected tool; `best` is in rank order.
    let chosen: Vec<_> = best
        .iter()
        .filter(|assigned| ranking.selected_tool_ids.contains(&assigned.tool_id))
        .collect();
    let mut executed = advisory(
        chosen
            .iter()
            .map(|assigned| assigned.tool_id.clone())
            .collect(),
    )?;
    if let StatisticalOutcome::Advisory { scores, .. } = &mut executed.ladder.outcome {
        let rescored: Vec<_> = scores
            .iter()
            .zip(&chosen)
            .map(|(option, assigned)| {
                let mut option = option.clone();
                option.score.value = assigned.relevance_q32;
                option
            })
            .collect();
        *scores = BoundedVec::new(rescored)?;
        let mut ranked = scores.as_slice().to_vec();
        for (option, assigned) in ranked.iter_mut().zip(&chosen) {
            option.score.value = assigned.relevance_q32;
        }
        *scores = BoundedVec::new(ranked).map_err(invalid)?;
    }
    let rank_text = |rank: Option<u32>| rank.map_or("none".to_string(), |rank| rank.to_string());
    let numbers = index.numbers(&set);
    let mut premises: Vec<FamilyPremise> = chosen
        .iter()
        .map(|assigned| FamilyPremise {
            subject: "tool_relevance".into(),
            fact: format!(
                "tool_rank:tool={};lexical={};embedding={};fused_rank={};index_revision={}",
                assigned.tool_id,
                rank_text(assigned.lexical_rank),
                rank_text(assigned.embedding_rank),
                assigned.rank,
                numbers.revision
            ),
            class: PremiseClass::Claim,
            source: match index.definition_digest(&assigned.tool_id) {
                Some(digest) => FamilyPremiseSource::Publisher {
                    component_id: assigned.tool_id.clone(),
                    definition_digest: digest.to_string(),
                },
                None => FamilyPremiseSource::Request(PARAM_ASSIGNMENT),
            },
        })
        .collect();
    let mut digest = claim(
        format!("catalog_digest={}", numbers.digest),
        PARAM_ASSIGNMENT,
    );
    digest.class = PremiseClass::Definition;
    premises.push(digest);
    premises.push(considered(&index, &set, asked, fused.len()));
    executed.family_premises = premises;
    Ok(executed)
}

impl DecisionFamily for ToolRelevanceFamily {
    fn constraints(&self, request: &DecideRequest) -> Result<(), String> {
        assignment(request)?
            .validate()
            .map_err(|error| invalid(error.to_string()))
    }

    fn conclude(
        &self,
        ctx: &ExecutionContext,
        request: &DecideRequest,
        policy: &DecisionPolicy,
        _graph_view: Option<&GraphView>,
    ) -> Option<Result<Executed, String>> {
        Some(conclude(ctx, request, policy))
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
        Some(EvidenceClass::Claim)
    }
}
