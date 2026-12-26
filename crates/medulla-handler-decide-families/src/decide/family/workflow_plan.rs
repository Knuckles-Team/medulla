//! The registration a `task_plan` question starts by its identity
//! (MEDULLA-DECISION-ENGINE-R134.111.29).
//!
//! It is read with the sight of the caller: a registration the caller cannot see is an unknown
//! identity. A question in words is answered with the registration that is the most like it
//! (MEDULLA-DECISION-ENGINE-R134.111.31). The record keeps what was read, so the same question
//! is answered from it again.

use medulla_decision_statistical_types::decision::statistical::errors::StatisticalErrorCode;
use medulla_decision_task_plan_types::decision::task_plan::workflow::{
    WorkflowMatch, WorkflowQuery, WorkflowRanking, WorkflowStart, WORKFLOW_PARAM,
    WORKFLOW_QUERY_PARAM,
};
use medulla_decision_types::decision::statistical::{DecideRequest, TypedValue};
use medulla_handler_decide_ladder::decide::family::support::text_param;
use medulla_handler_decide_ladder::decide::stat_support::{
    decision_authority, invalid_parameter, readable_graph,
};
use medulla_handler_decide_ladder::decide::SharedState;
use medulla_method_contract::contract::BoundedVec;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use medulla_work_types_orchestration::orchestration::workflows::{
    read_registration, WorkflowLifecycle, WorkflowRegistrationEntry, WorkflowStep,
    WORKFLOW_NODE_TYPE,
};
use std::collections::BTreeMap;

use super::task_context::GRAPH_PARAM;
use crate::decide::features::capability_text::Q32_ONE;
use crate::decide::features::likeness::likeness;

async fn registration(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    graph: &str,
    start: &WorkflowStart,
) -> Result<WorkflowRegistrationEntry, String> {
    let (core, _) = readable_graph(
        state,
        verified.agent_id(),
        graph,
        StatisticalErrorCode::CandidatePlanRefused,
    )
    .await?;
    let authority = decision_authority(state, verified, &core).await?;
    let identity = start.identity();
    let node_id = WorkflowRegistrationEntry::node_id(&identity);
    let stored = core
        .get_node_properties(&node_id)
        .filter(|blob| authority.can_see_node(blob, core.is_schema_node(&node_id)))
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok());
    let scope = authority
        .carrier()
        .map(|carrier| carrier.tenant_scope())
        .unwrap_or_default();
    read_registration(stored.as_ref(), scope, &identity)
        .map_err(|refused| invalid_parameter(format!("{}: {node_id}", refused.code())))
}

/// Most workflows a ranking names.
const MAX_MATCHES: usize = 8;

/// The numbers of a version, for the newest of several registrations of one workflow.
fn version_key(version: &str) -> Vec<(u64, String)> {
    version
        .split(|c: char| !c.is_alphanumeric())
        .map(|part| (part.parse().unwrap_or(0), part.to_string()))
        .collect()
}

/// Rank the workflows `entries` that can be started for `text`. Of one workflow the newest active
/// version counts.
pub fn rank_workflows(text: &str, entries: Vec<WorkflowRegistrationEntry>) -> WorkflowRanking {
    let mut newest: BTreeMap<String, WorkflowRegistrationEntry> = BTreeMap::new();
    for entry in entries {
        let runs = |step: &WorkflowStep| step.agent.is_some() && step.prompt.is_some();
        if entry.lifecycle != WorkflowLifecycle::Active
            || entry.steps.is_empty()
            || !entry.steps.iter().all(runs)
        {
            continue;
        }
        let key = |entry: &WorkflowRegistrationEntry| {
            let identity = &entry.identity;
            (
                version_key(&identity.version),
                identity.content_digest.clone(),
            )
        };
        let id = entry.identity.workflow_id.clone();
        if newest.get(&id).is_none_or(|have| key(have) < key(&entry)) {
            newest.insert(id, entry);
        }
    }
    let entries: Vec<WorkflowRegistrationEntry> = newest.into_values().collect();
    let texts: Vec<Vec<&str>> = entries
        .iter()
        .map(|entry| {
            let said = entry.summary.iter().chain(&entry.questions);
            said.map(String::as_str).collect()
        })
        .collect();
    let mut found: Vec<(i64, usize, usize)> = likeness(text, &texts)
        .into_iter()
        .enumerate()
        .filter_map(|(at, best)| {
            let (score, of) = best?;
            Some(((score.clamp(0.0, 1.0) * Q32_ONE).round() as i64, at, of))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let matches = found
        .iter()
        .take(MAX_MATCHES)
        .map(|(score_q32, at, of)| WorkflowMatch {
            identity: entries[*at].identity.clone(),
            score_q32: *score_q32,
            text: texts[*at][*of].to_string(),
        })
        .collect();
    WorkflowRanking {
        considered: entries.len() as u32,
        matches,
        best: found.first().map(|(_, at, _)| entries[*at].clone()),
    }
}

/// The registrations of `graph` that the caller can see and that belong to its scope.
async fn registrations(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    graph: &str,
) -> Result<Vec<WorkflowRegistrationEntry>, String> {
    let (core, _) = readable_graph(
        state,
        verified.agent_id(),
        graph,
        StatisticalErrorCode::CandidatePlanRefused,
    )
    .await?;
    let authority = decision_authority(state, verified, &core).await?;
    let scope = authority
        .carrier()
        .map(|carrier| carrier.tenant_scope().to_string())
        .unwrap_or_default();
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        core.get_nodes_by_label(WORKFLOW_NODE_TYPE, usize::MAX)
            .into_iter()
            .filter(|(id, blob)| authority.can_see_node(blob, core.is_schema_node(id)))
            .filter_map(|(_, blob)| {
                let properties = medulla_types::msgpack::decode_property_object(&blob).ok()?;
                WorkflowRegistrationEntry::from_node_properties(&properties)
            })
            .filter(|entry| entry.owner_scope == scope)
            .collect()
    })
    .await
    .map_err(|error| format!("the read of the registered workflows failed: {error}"))
}

/// Read what a question asks of the registered workflows and record it in the question's own
/// parameter: the registration it names, or the ranking for its words.
pub async fn with_workflow(
    state: &SharedState,
    verified: &VerifiedRequestContext,
    mut request: DecideRequest,
) -> Result<DecideRequest, String> {
    let mut params = request.params.as_slice().to_vec();
    let Some(param) = params.iter_mut().find(|param| {
        matches!(
            (param.name.as_str(), &param.value),
            (WORKFLOW_PARAM, TypedValue::Workflow(_))
                | (WORKFLOW_QUERY_PARAM, TypedValue::WorkflowQuery(_))
        )
    }) else {
        return Ok(request);
    };
    let graph = text_param(&request, GRAPH_PARAM)?.ok_or_else(|| {
        invalid_parameter(format!("{} needs the text param {GRAPH_PARAM}", param.name))
    })?;
    let supplied = |what: &str| {
        invalid_parameter(format!(
            "the {what} is read by the engine and cannot be supplied"
        ))
    };
    match &mut param.value {
        TypedValue::Workflow(start) => {
            if start.registration.is_some() {
                return Err(supplied("registration"));
            }
            start.registration = Some(registration(state, verified, graph, start).await?);
        }
        TypedValue::WorkflowQuery(query) => {
            let WorkflowQuery { text, ranking, .. } = query.as_mut();
            if ranking.is_some() {
                return Err(supplied("ranking"));
            }
            let entries = registrations(state, verified, graph).await?;
            *ranking = Some(rank_workflows(text, entries));
        }
        _ => {}
    }
    request.params = BoundedVec::new(params).map_err(invalid_parameter)?;
    Ok(request)
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
    use medulla_decision_task_plan_types::decision::task_plan::workflow::{
        NO_WORKFLOW_FOR_QUESTION, WORKFLOW_TIE,
    };
    use medulla_method_contract::plan_step::StepAgent;
    use medulla_work_types_orchestration::orchestration::workflows::WorkflowIdentity;

    fn entry(id: &str, version: &str, questions: &[&str]) -> WorkflowRegistrationEntry {
        WorkflowRegistrationEntry {
            identity: WorkflowIdentity {
                workflow_id: id.into(),
                version: version.into(),
                content_digest: format!("sha256:{}", "a".repeat(64)),
            },
            owner_scope: String::new(),
            lifecycle: WorkflowLifecycle::Active,
            summary: None,
            questions: questions.iter().map(|text| text.to_string()).collect(),
            steps: vec![WorkflowStep {
                step_id: "a".into(),
                prompt: Some("Do it".into()),
                agent: Some(StepAgent {
                    agent_id: "agent".into(),
                    version: "1".into(),
                    definition_digest: "d".into(),
                }),
                ..WorkflowStep::default()
            }],
            steps_digest: None,
            skills: Vec::new(),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.31
    #[test]
    fn the_newest_active_version_of_the_nearest_workflow_is_chosen() {
        let policy = DecisionPolicy::engine_default();
        let outage = ["Which deployment caused the outage?"];
        let mut described = entry("described", "9.0.0", &outage);
        described.steps[0].agent = None;
        let mut withdrawn = entry("outage", "3.0.0", &outage);
        withdrawn.lifecycle = WorkflowLifecycle::Withdrawn;
        let entries = vec![
            entry("outage", "1.9.0", &outage),
            entry("outage", "1.10.0", &outage),
            entry("revenue", "1.0.0", &["How did revenue develop?"]),
            described,
            withdrawn,
        ];
        let ranked = rank_workflows("What deployment caused this outage?", entries.clone());
        assert_eq!(ranked.considered, 2);
        assert_eq!(ranked.matches.len(), 1);
        let chosen = ranked.chosen(&policy).unwrap();
        assert_eq!(chosen.identity.version, "1.10.0");
        let none = rank_workflows("Who paints the fence?", entries.clone());
        assert_eq!(
            none.chosen(&policy).unwrap_err().0,
            NO_WORKFLOW_FOR_QUESTION
        );
        let mut twins = entries;
        twins.push(entry("outage-two", "1.0.0", &outage));
        let tie = rank_workflows(outage[0], twins)
            .chosen(&policy)
            .unwrap_err();
        assert_eq!(tie.0, WORKFLOW_TIE);
        assert!(tie.1.contains("outage-two"), "{}", tie.1);
    }
}
