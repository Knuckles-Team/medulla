//! The tier a skill champion holds (MEDULLA-DECISION-ENGINE-R714.2 to R714.4).
//!
//! A tiered promotion seals the premise `tier:target=<tier>`. When the champion pointer moves on
//! that record, the tier is stored beside it under `skill-tier:<skill_ref>` by compare-and-set, so
//! the gate and the load set read one durable row per skill. The always-on set is every row whose
//! tier is `AlwaysOn`.

use std::collections::BTreeMap;

use crate::decide::SharedState;
use medulla_decision_policy_types::decision::approval::{approval_max_age_s, ApprovalSubject};
use medulla_decision_policy_types::decision::held_out::RevisionSubject;
use medulla_decision_statistical_types::decision::DecisionPolicy;
use medulla_decision_types::decision::statistical::{
    CandidateSource, DecideRequest, TypedParam, TypedValue,
};
use medulla_graph_core::graph::GraphView;
use medulla_persistence_records::agent_library::{AgentLibraryStateExt, AgentLibraryStore};
use medulla_persistence_records::decision_jobs::{decode_artifact, encode_artifact};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_types_contract::contract::BoundedVec;
use {
    medulla_decision_statistical_types::decision::promotion_tier::SkillTier,
    medulla_decision_statistical_types::decision::promotion_tier::TierReview,
    medulla_decision_statistical_types::decision::promotion_tier::PARAM_TIER_REVIEWER,
    medulla_decision_statistical_types::decision::promotion_tier::PARAM_TIER_REVIEWER_TEAMS,
    medulla_decision_statistical_types::decision::promotion_tier::PERSONA_CLASS,
    medulla_decision_statistical_types::decision::promotion_tier::PERSONA_INCLUDES,
    medulla_decision_statistical_types::decision::promotion_tier::SCOPE_REVIEW,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_KEY_PREFIX,
    medulla_decision_statistical_types::decision::promotion_tier::TIER_REVIEW_SCOPE_REQUIRED,
};

use super::stat_support::edges_named;

fn tier_key(skill_ref: &str) -> String {
    format!("{TIER_KEY_PREFIX}{skill_ref}")
}

/// The tier `skill_ref` holds, when it holds one.
pub fn read_tier(
    store: &AgentLibraryStore,
    tenant: &str,
    skill_ref: &str,
) -> Result<Option<SkillTier>, String> {
    store
        .decision_artifact(tenant, &tier_key(skill_ref))?
        .map(|bytes| decode_artifact::<SkillTier>(&bytes, "skill tier"))
        .transpose()
}

/// Store the tier of `skill_ref`; a row that already holds it is left alone.
pub fn write_tier(
    store: &AgentLibraryStore,
    tenant: &str,
    skill_ref: &str,
    tier: SkillTier,
) -> Result<(), String> {
    let key = tier_key(skill_ref);
    let current = store.decision_artifact(tenant, &key)?;
    let bytes = encode_artifact(&tier)?;
    if current.as_deref() != Some(bytes.as_slice()) {
        store.swap_decision_artifact(tenant, &key, current, bytes)?;
    }
    Ok(())
}

/// Every skill of `tenant` that holds a tier, with the tier.
pub fn read_tiers(
    store: &AgentLibraryStore,
    tenant: &str,
) -> Result<BTreeMap<String, SkillTier>, String> {
    let mut tiers = BTreeMap::new();
    for row in store.decision_rows(tenant, TIER_KEY_PREFIX) {
        let (key, bytes) = row?;
        if let Some(skill_ref) = key.strip_prefix(TIER_KEY_PREFIX) {
            tiers.insert(
                skill_ref.to_string(),
                decode_artifact(&bytes, "skill tier")?,
            );
        }
    }
    Ok(tiers)
}

/// The always-on skills, in reference order.
pub fn always_on_set(tiers: &BTreeMap<String, SkillTier>) -> Vec<String> {
    tiers
        .iter()
        .filter(|(_, tier)| **tier == SkillTier::AlwaysOn)
        .map(|(skill, _)| skill.clone())
        .collect()
}

/// The refusal of a tiered review without its scope.
pub fn review_scope_required() -> String {
    format!(
        "{}: a tiered promotion needs the scope {SCOPE_REVIEW}",
        TIER_REVIEW_SCOPE_REQUIRED.as_str()
    )
}

/// The one text a request states under `name`.
fn text_of<'a>(request: &'a DecideRequest, name: &str) -> Option<&'a str> {
    let param = request.params.iter().find(|param| param.name == name)?;
    match &param.value {
        TypedValue::Text(text) => Some(text),
        _ => None,
    }
}

/// Who reviews the tiered promotion `request` asks, and the approval that says so
/// (MEDULLA-IDENTITY-R739). A person who asks in a session of their own reviews; a service, an
/// agent and a run refer to the approval of a person, which the engine reads from its store.
/// Without one nobody it knows approved, and the family abstains.
async fn reviewer_of(
    (state, store): (&SharedState, &AgentLibraryStore),
    verified: &VerifiedRequestContext,
    request: &DecideRequest,
    now_ms: u64,
) -> Result<Option<(String, Option<String>)>, String> {
    let review: TierReview = match text_of(request, "tier_review").map(serde_json::from_str) {
        Some(Ok(review)) => review,
        // The family refuses it with its own reason.
        _ => return Ok(None),
    };
    let Some(approval_ref) = review.approval_ref else {
        if !verified.is_person_in_session() {
            return Ok(None);
        }
        if !verified.allows_action(SCOPE_REVIEW) {
            return Err(review_scope_required());
        }
        return Ok(Some((verified.principal().to_owned(), None)));
    };
    let subject = text_of(request, "subject").map(serde_json::from_str::<RevisionSubject>);
    let (Some(Ok(RevisionSubject::Skill { skill_ref, .. })), Some(receipt)) =
        (subject, text_of(request, "receipt_digest"))
    else {
        return Ok(None);
    };
    let revision = match &request.candidates {
        CandidateSource::Declared { options } => options.iter().next(),
        _ => None,
    };
    let Some(revision) = revision else {
        return Ok(None);
    };
    let approved = ApprovalSubject::SkillTier {
        skill_ref,
        tier: review.tier,
        revision: revision.option_id.clone(),
        receipt_digest: receipt.to_owned(),
    };
    let max_age_s = approval_max_age_s(&DecisionPolicy::engine_default());
    let bounds = (&approved, now_ms, max_age_s);
    let approval =
        super::stat_approval::admitted(state, store, verified.tenant(), &approval_ref, bounds)
            .await?;
    Ok(Some((approval.reviewer_principal, Some(approval_ref))))
}

/// The review chokepoint of a tiered skill promotion (MEDULLA-IDENTITY-R739). A request that
/// carries a `tier_review` needs the scope `skills:review`; the reviewer the engine found is
/// bound here as the parameter `tier_reviewer` whatever the request named, together with the teams
/// an administrator registered for it. No row of a graph makes a member of a team. The promotion
/// family then refuses the author.
pub async fn bind_reviewer(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    mut request: DecideRequest,
) -> Result<DecideRequest, String> {
    let mut params = request.params.as_slice().to_vec();
    params.retain(|param| {
        param.name != PARAM_TIER_REVIEWER && param.name != PARAM_TIER_REVIEWER_TEAMS
    });
    if params.iter().any(|param| param.name == "tier_review") {
        if !verified.allows_action(SCOPE_REVIEW) {
            return Err(review_scope_required());
        }
        let store = state.write().await.ensure_agent_library()?;
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        if let Some((reviewer, _)) =
            reviewer_of((state, &store), verified, &request, now_ms).await?
        {
            params.push(TypedParam {
                name: PARAM_TIER_REVIEWER_TEAMS.to_owned(),
                value: TypedValue::Text(teams_of(state, &reviewer).await?),
            });
            params.push(TypedParam {
                name: PARAM_TIER_REVIEWER.to_owned(),
                value: TypedValue::Text(reviewer),
            });
        }
    }
    request.params = BoundedVec::new(params).map_err(super::stat_support::invalid_parameter)?;
    Ok(request)
}

/// The approval a promotion record was decided on, for its commit. The reviewer the record
/// states is found again, so a record that somebody wrote with another name is refused.
pub async fn committed_reviewer(
    (state, store): (&SharedState, &AgentLibraryStore),
    verified: &VerifiedRequestContext,
    request: &DecideRequest,
    now_ms: u64,
) -> Result<Option<String>, String> {
    let stated = text_of(request, PARAM_TIER_REVIEWER);
    let found = reviewer_of((state, store), verified, request, now_ms).await?;
    if stated != found.as_ref().map(|(reviewer, _)| reviewer.as_str()) {
        return Err("ACCESS_DENIED: the record names a reviewer nobody bound".into());
    }
    if let Some((reviewer, _)) = &found {
        let teams = teams_of(state, reviewer).await?;
        if text_of(request, PARAM_TIER_REVIEWER_TEAMS) != Some(teams.as_str()) {
            return Err("ACCESS_DENIED: the record names teams the reviewer is not in".into());
        }
    }
    Ok(found.and_then(|(_, approval_ref)| approval_ref))
}

/// The teams an administrator registered for `principal`, as a sorted JSON list.
async fn teams_of(state: &SharedState, principal: &str) -> Result<String, String> {
    let mut teams = state
        .read()
        .await
        .isolation
        .get_identity(principal)
        .map(|identity| identity.teams)
        .unwrap_or_default();
    teams.sort_unstable();
    teams.dedup();
    serde_json::to_string(&teams).map_err(|error| error.to_string())
}

/// Whether `principal` authored the skill revision node `skill_ref`: the node names it as its
/// owner, its author or the one who brought it in. `None` when the view does not hold the skill,
/// so nobody can say who wrote it.
pub fn is_author(view: &GraphView, skill_ref: &str, principal: &str) -> Option<bool> {
    let row = view.node_row_object(skill_ref)?;
    let named = ["_owner", "_owner_id", "authored_by", "_brought_in_by"]
        .iter()
        .filter_map(|key| row.get(*key).and_then(|value| value.as_str()))
        .any(|found| found == principal);
    Some(named)
}

/// The tier a decision record promoted to: the value of its `tier:target=` premise.
pub(super) fn tier_of_premises<'a>(facts: impl IntoIterator<Item = &'a str>) -> Option<SkillTier> {
    use medulla_decision_statistical_types::decision::promotion_tier::PREMISE_TARGET;
    facts
        .into_iter()
        .find_map(|fact| fact.strip_prefix(PREMISE_TARGET))
        .and_then(SkillTier::parse)
}

/// The persona nodes of the view with the skill revisions each includes, both sorted. A persona
/// that includes nothing is present with an empty list.
pub(super) fn personas_of(view: &GraphView) -> BTreeMap<String, Vec<String>> {
    let mut personas: BTreeMap<String, Vec<String>> = view
        .node_properties
        .keys()
        .filter(|id| {
            view.node_row_object(id).is_some_and(|row| {
                ["type", "node_type"]
                    .iter()
                    .any(|key| row.get(*key).and_then(|v| v.as_str()) == Some(PERSONA_CLASS))
            })
        })
        .map(|id| (id.clone(), Vec::new()))
        .collect();
    for (source, target) in edges_named(view, PERSONA_INCLUDES) {
        if let Some(included) = personas.get_mut(&source) {
            included.push(target);
        }
    }
    personas
}
