//! The parts of a task given to the agents of the tenant (MEDULLA-DECISION-ENGINE-R134.111.30).
//!
//! Every part stays one step. The relevance of an agent is the BM25 score of the part against
//! what the agent says of itself, over the agents of the tenant that take new work, saturated as
//! `s / (s + k)`. No trained model is asked.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_decision_program_types::decision::task_plan::{
    plan_tasks_within, proposal_of_plan, PlanLimits, TaskPlanProposal, TaskPlanTask,
};
use medulla_decision_statistical_types::decision::task_plan::agent_plan::{
    AgentChoice, AgentPlanKnobs, AgentPlanQuery, AGENT_TIE, EMPTY_AGENT_INDEX, NO_AGENT_FOR_STEP,
};
use medulla_decision_stats::decision::quant::q32;
use medulla_decision_stats::decision::skill_plan::relevance_reaches;
use medulla_decision_stats_records::decision::bm25::WordIndex;
use medulla_persistence_records::agent_library::offered::OfferedAgent;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_types_contract::contract::BoundedVec;
use parking_lot::Mutex;

use crate::decide::features::capability_text::content_words;

/// Most words a choice names.
const MAX_NAMED_WORDS: usize = 16;
/// Most parts an abstention names.
const MAX_NAMED_PARTS: usize = 16;

/// The words of the agents offered to a tenant, made once for each set of them.
#[derive(Default)]
pub struct AgentIndex {
    agents: Arc<Vec<OfferedAgent>>,
    /// The words of each agent, by position.
    said: Vec<BTreeSet<String>>,
    words: WordIndex,
}

/// The index of each tenant, kept beside the store.
#[derive(Default)]
struct AgentIndexes(Mutex<BTreeMap<String, Arc<AgentIndex>>>);

impl AgentIndex {
    /// The index of `agents`.
    pub fn new(agents: Arc<Vec<OfferedAgent>>) -> Self {
        let said: Vec<Vec<String>> = agents.iter().map(|a| content_words(&a.text)).collect();
        Self {
            words: WordIndex::new(said.iter().map(|words| words.join(" "))),
            said: said.into_iter().map(BTreeSet::from_iter).collect(),
            agents,
        }
    }

    /// The index of the agents that `store` offers to the tenant now.
    pub fn of(store: &AgentLibraryStore, tenant_id: &str) -> Result<Arc<Self>, String> {
        let agents = store.offered_agents(tenant_id)?;
        let slot = store.derived_slot::<AgentIndexes>("decide.agent_index");
        if let Some(index) = slot.0.lock().get(tenant_id) {
            if Arc::ptr_eq(&index.agents, &agents) {
                return Ok(Arc::clone(index));
            }
        }
        let index = Arc::new(Self::new(agents));
        let mut kept = slot.0.lock();
        kept.insert(tenant_id.to_string(), Arc::clone(&index));
        Ok(index)
    }
}

/// The parts as steps with their agents, and why each has the agent it has.
pub struct AgentPlan {
    /// The parts in canonical order, each with its agent.
    pub proposal: TaskPlanProposal,
    /// One entry for each part that the engine ranked agents for.
    pub choices: Vec<AgentChoice>,
}

fn named(parts: &[String]) -> String {
    let more = parts.len().saturating_sub(MAX_NAMED_PARTS);
    let mut told = parts[..parts.len() - more].join("; ");
    if more > 0 {
        told.push_str(&format!("; and {more} more"));
    }
    told
}

/// Plan `query` over the agents of `offered` that are shown to who `may_read` the graphs of
/// connector packs: the most relevant agent for each part. A part that no agent
/// reaches the floor for, and one that two agents suit equally well, are named and give no plan.
pub fn plan_over_agents(
    query: &AgentPlanQuery,
    offered: &AgentIndex,
    may_read: &dyn Fn(&str) -> bool,
    knobs: &AgentPlanKnobs,
    limits: &PlanLimits,
) -> Result<AgentPlan, String> {
    let AgentIndex {
        agents,
        said,
        words: index,
    } = offered;
    let seen: Vec<bool> = agents
        .iter()
        .map(|agent| agent.shown_to(may_read))
        .collect();
    if !seen.contains(&true) && query.parts.iter().any(|part| part.agent.is_none()) {
        return Err(format!(
            "{EMPTY_AGENT_INDEX}: no published agent takes new work"
        ));
    }
    let saturation = knobs.bm25_saturation_micros as f64 / 1_000_000.0;
    let (mut choices, mut without, mut ties) = (Vec::new(), Vec::new(), Vec::new());
    let mut tasks = Vec::with_capacity(query.parts.len());
    for part in query.parts.iter() {
        let agent = match &part.agent {
            Some(agent) => Some(agent.clone()),
            None => {
                let asked = content_words(&part.text);
                let mut ranked = Vec::new();
                for (at, score) in index.scores(&asked.join(" "), &seen) {
                    let relevance = q32(score / (score + saturation)).map_err(|r| r.render())?;
                    ranked.push((relevance.value, &agents[at as usize].agent, at as usize));
                }
                ranked.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
                let first = ranked
                    .first()
                    .filter(|(relevance, ..)| {
                        relevance_reaches(*relevance, knobs.relevance_floor_micros)
                    })
                    .copied();
                let next = ranked.get(1);
                match first {
                    None => {
                        without.push(part.id.clone());
                        None
                    }
                    Some((relevance, agent, _)) if next.is_some_and(|n| n.0 == relevance) => {
                        let equal = ranked.iter().take_while(|other| other.0 == relevance);
                        let equal: Vec<&str> =
                            equal.map(|(_, agent, _)| agent.agent_id.as_str()).collect();
                        ties.push(format!("{}: {}", part.id, equal.join(", ")));
                        Some(agent.clone())
                    }
                    Some((relevance_q32, agent, at)) => {
                        let words: BTreeSet<String> = asked
                            .into_iter()
                            .filter(|word| said[at].contains(word))
                            .collect();
                        choices.push(AgentChoice {
                            task_id: part.id.clone(),
                            agent_id: agent.agent_id.clone(),
                            relevance_q32,
                            words: words.into_iter().take(MAX_NAMED_WORDS).collect(),
                            next_agent_id: next.map(|(_, agent, _)| agent.agent_id.clone()),
                            next_relevance_q32: next.map(|(relevance, ..)| *relevance),
                        });
                        Some(agent.clone())
                    }
                }
            }
        };
        tasks.push(TaskPlanTask {
            task_id: part.id.clone(),
            prompt: part.text.clone(),
            depends_on: part.depends_on.clone(),
            call: None,
            aggregation: None,
            assignee: None,
            agent,
            changes: part.changes,
            foreach: None,
            branch: None,
            join: None,
            decision: None,
            approval: None,
            duration_ms: None,
            priority_weight: None,
            reasoning: part.reasoning.clone(),
        });
    }
    if !without.is_empty() {
        return Err(format!("{NO_AGENT_FOR_STEP}: {}", named(&without)));
    }
    if !ties.is_empty() {
        return Err(format!("{AGENT_TIE}: {}", named(&ties)));
    }
    let count = u16::try_from(tasks.len()).unwrap_or(u16::MAX);
    let proposal = TaskPlanProposal {
        tasks: BoundedVec::new(tasks).map_err(|detail| format!("PLAN_BOUNDS: {detail}"))?,
        output_task_id: query.output_task_id.clone(),
        max_concurrency: query
            .max_concurrency
            .map_or_else(|| limits.places(count.into()), |places| places.min(count)),
        max_steps: count,
        final_artifact: None,
    };
    // In canonical order, so that the tasks of the answer are the proposal that binds it.
    let plan = plan_tasks_within(&proposal, limits)?;
    Ok(AgentPlan {
        proposal: proposal_of_plan(&plan),
        choices,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
    use medulla_decision_statistical_types::decision::task_plan::agent_plan::AgentPart;
    use medulla_types_contract::plan_step::StepAgent;

    fn agent(id: &str, text: &str) -> OfferedAgent {
        OfferedAgent {
            agent: StepAgent {
                agent_id: id.into(),
                version: "1.0.0".into(),
                definition_digest: format!("digest-{id}"),
            },
            text: format!("{id} {text}"),
            pack_graph: None,
        }
    }

    fn agents() -> Vec<OfferedAgent> {
        vec![
            agent(
                "ledger",
                "Reads the general ledger and sums revenue and costs",
            ),
            agent("logs", "Searches logs and metrics of the services"),
            agent("writer", "Writes reports and summaries for people"),
        ]
    }

    fn part(id: &str, text: &str, depends_on: &[&str]) -> AgentPart {
        AgentPart {
            id: id.into(),
            text: text.into(),
            depends_on: BoundedVec::new(depends_on.iter().map(|id| id.to_string()).collect())
                .unwrap(),
            agent: None,
            changes: None,
            reasoning: None,
        }
    }

    fn query(parts: Vec<AgentPart>) -> AgentPlanQuery {
        AgentPlanQuery {
            output_task_id: parts.last().unwrap().id.clone(),
            parts: BoundedVec::new(parts).unwrap(),
            max_concurrency: None,
        }
    }

    fn plan(query: &AgentPlanQuery, agents: &[OfferedAgent]) -> Result<AgentPlan, String> {
        let knobs = AgentPlanKnobs::from_policy(&DecisionPolicy::engine_default());
        let offered = AgentIndex::new(Arc::new(agents.to_vec()));
        plan_over_agents(
            query,
            &offered,
            &|graph| graph != "pack__shut",
            &knobs,
            &PlanLimits::default(),
        )
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.30
    #[test]
    fn each_part_goes_to_the_agent_that_speaks_of_it() {
        let asked = query(vec![
            part("a", "Sum the revenue of this quarter", &[]),
            part("b", "Sum the costs of this quarter", &[]),
            part("c", "Write the report", &["a", "b"]),
        ]);
        let found = plan(&asked, &agents()).unwrap();
        let ids: Vec<_> = found
            .proposal
            .tasks
            .iter()
            .map(|task| task.agent.as_ref().unwrap().agent_id.as_str())
            .collect();
        // Two parts of one agent stay two steps.
        assert_eq!(ids, ["ledger", "ledger", "writer"]);
        assert_eq!(found.proposal.max_concurrency, 3);
        assert_eq!(found.choices.len(), 3);
        assert_eq!(found.choices[0].words, ["revenue", "sum"]);
        assert!(found.choices.iter().all(|c| c.relevance_q32 > 0));
        // The order of the library changes nothing.
        let mut turned = agents();
        turned.reverse();
        assert_eq!(plan(&asked, &turned).unwrap().choices, found.choices);
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.33
    #[test]
    fn the_agent_of_a_pack_is_not_there_for_who_may_not_read_the_pack() {
        let asked = query(vec![part("a", "Sum the revenue of this quarter", &[])]);
        let mut all = agents();
        all[0].pack_graph = Some("pack__open".into());
        let first = plan(&asked, &all).unwrap().proposal;
        let given = first.tasks.as_slice()[0].agent.as_ref().unwrap();
        assert_eq!(given.agent_id, "ledger");
        all[0].pack_graph = Some("pack__shut".into());
        let told = plan(&asked, &all).err().unwrap();
        assert_eq!(told, "NO_AGENT_FOR_STEP: a");
        let told = plan(&asked, &all[..1]).err().unwrap();
        assert!(told.starts_with(EMPTY_AGENT_INDEX), "{told}");
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.30
    #[test]
    fn a_part_without_an_agent_and_a_tie_are_named() {
        let asked = query(vec![
            part("a", "Translate the manual", &[]),
            part("b", "Paint the fence", &["a"]),
        ]);
        let told = plan(&asked, &agents()).err().unwrap();
        assert_eq!(told, "NO_AGENT_FOR_STEP: a; b");
        let mut twins = agents();
        let mut twin = twins[2].clone();
        twin.agent.agent_id = "writer-two".into();
        twins.push(twin.clone());
        let mut asked = query(vec![part("c", "Write the report", &[])]);
        let told = plan(&asked, &twins).err().unwrap();
        assert_eq!(told, "AGENT_TIE: c: writer, writer-two");
        // The asker decides a tie by naming the agent.
        let mut parts = asked.parts.as_slice().to_vec();
        parts[0].agent = Some(twin.agent.clone());
        asked.parts = BoundedVec::new(parts).unwrap();
        let decided = plan(&asked, &twins).unwrap();
        assert_eq!(decided.proposal.tasks.as_slice()[0].agent, Some(twin.agent));
        assert!(decided.choices.is_empty());
        let asked = query(vec![part("c", "Write the report", &[])]);
        let told = plan(&asked, &[]).err().unwrap();
        assert!(told.starts_with(EMPTY_AGENT_INDEX), "{told}");
    }
}
