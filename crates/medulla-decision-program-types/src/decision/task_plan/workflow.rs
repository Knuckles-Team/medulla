//! The plan of a registered workflow (MEDULLA-DECISION-ENGINE-R134.111.29).
//!
//! A question names a registration by its identity. The engine reads it with the sight of the
//! caller and makes the plan of its stored steps; the caller sends no steps.

use medulla_decision_statistical_types::decision::knob_families::task_plan::{
    WORKFLOW_MATCH_FLOOR, WORKFLOW_MATCH_LEAD,
};
use medulla_decision_statistical_types::decision::knobs::KnobValue;
use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
use medulla_types_contract::contract::BoundedVec;
use medulla_work_types_orchestration::orchestration::workflows::{
    WorkflowIdentity, WorkflowLifecycle, WorkflowRegistrationEntry, WorkflowStep,
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

use super::{
    error, plan_tasks_within, proposal_of_plan, PlanLimits, TaskPlan, TaskPlanProposal,
    TaskPlanTask,
};

/// The parameter that names the workflow.
pub const WORKFLOW_PARAM: &str = "workflow";
/// The registration is withdrawn or stale.
pub const WORKFLOW_NOT_ACTIVE: &str = "WORKFLOW_NOT_ACTIVE";
/// The registration describes its steps and does not say how to run them.
pub const WORKFLOW_NOT_STARTABLE: &str = "WORKFLOW_NOT_STARTABLE";

/// The parameter that asks a registered workflow by a question.
pub const WORKFLOW_QUERY_PARAM: &str = "workflow_query";
/// No registered workflow answers the question.
pub const NO_WORKFLOW_FOR_QUESTION: &str = "NO_WORKFLOW_FOR_QUESTION";
/// Two workflows answer the question about equally well.
pub const WORKFLOW_TIE: &str = "WORKFLOW_TIE";

/// How well one registered workflow answers a question.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowMatch {
    pub identity: WorkflowIdentity,
    /// The likeness on the `Q32` scale.
    pub score_q32: i64,
    /// The summary or example question that is the most like the question.
    pub text: String,
}

/// The registered workflows as the engine ranked them for a question
/// (MEDULLA-DECISION-ENGINE-R134.111.31).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowRanking {
    /// How many workflows could be started.
    pub considered: u32,
    /// The best of them, best first; one that shares no word with the question is not named.
    pub matches: Vec<WorkflowMatch>,
    /// The registration of the first.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub best: Option<WorkflowRegistrationEntry>,
}

/// A question to answer with a registered workflow.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowQuery {
    pub text: String,
    /// Absent, the policy's `task_plan.max_concurrency` or the number of steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u16>,
    /// What the engine found. The engine writes it into the record; a question that carries one
    /// is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ranking: Option<WorkflowRanking>,
}

fn as_fraction(score_q32: i64) -> f64 {
    score_q32 as f64 / 4_294_967_296.0
}

impl WorkflowRanking {
    /// The workflow that answers the question, or the code and the reason why none does.
    pub fn chosen(
        &self,
        policy: &DecisionPolicy,
    ) -> Result<&WorkflowRegistrationEntry, (&'static str, String)> {
        let micros = |spec| match policy.knob(spec) {
            KnobValue::DecimalMicros(value) => i128::from(value),
            _ => 1_000_000,
        };
        let reaches =
            |score_q32: i64, floor: i128| i128::from(score_q32) * 1_000_000 >= floor << 32;
        let told = |found: &WorkflowMatch| {
            format!(
                "{} {} with {:.2}",
                found.identity.workflow_id,
                found.identity.version,
                as_fraction(found.score_q32)
            )
        };
        let (Some(first), Some(best)) = (self.matches.first(), &self.best) else {
            return Err((
                NO_WORKFLOW_FOR_QUESTION,
                format!("none of {} workflows speaks of it", self.considered),
            ));
        };
        if !reaches(first.score_q32, micros(&WORKFLOW_MATCH_FLOOR)) {
            let nearest = told(first);
            return Err((
                NO_WORKFLOW_FOR_QUESTION,
                format!("the nearest of {} is {nearest}", self.considered),
            ));
        }
        if let Some(second) = self.matches.get(1) {
            if !reaches(
                first.score_q32 - second.score_q32,
                micros(&WORKFLOW_MATCH_LEAD),
            ) {
                return Err((
                    WORKFLOW_TIE,
                    format!("{} and {}", told(first), told(second)),
                ));
            }
        }
        Ok(best)
    }
}

/// Start a registered workflow by its identity.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkflowStart {
    pub workflow_id: String,
    pub version: String,
    /// The `sha256:` digest of the registered content.
    pub content_digest: String,
    /// Absent, the policy's `task_plan.max_concurrency` or the number of steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u16>,
    /// The registration as the engine read it. The engine writes it into the record; a question
    /// that carries one is refused.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub registration: Option<WorkflowRegistrationEntry>,
}

impl WorkflowStart {
    pub fn identity(&self) -> WorkflowIdentity {
        WorkflowIdentity {
            workflow_id: self.workflow_id.clone(),
            version: self.version.clone(),
            content_digest: self.content_digest.clone(),
        }
    }
}

fn not_startable(detail: impl std::fmt::Display) -> String {
    error(WORKFLOW_NOT_STARTABLE, detail)
}

fn task_of(step: &WorkflowStep, weight: Option<u32>) -> Result<TaskPlanTask, String> {
    let (Some(agent), Some(prompt)) = (&step.agent, &step.prompt) else {
        return Err(not_startable(format!(
            "step {} names no agent or no prompt",
            step.step_id
        )));
    };
    Ok(TaskPlanTask {
        task_id: step.step_id.clone(),
        prompt: prompt.clone(),
        depends_on: BoundedVec::new(step.depends_on.clone())
            .map_err(|detail| error("PLAN_BOUNDS", detail))?,
        call: None,
        aggregation: None,
        assignee: None,
        agent: Some(agent.clone()),
        changes: step.changes,
        foreach: None,
        branch: None,
        join: None,
        decision: None,
        approval: None,
        // A plan has a duration at every step or at none, as its start order counts them.
        duration_ms: weight.and(step.duration_ms),
        priority_weight: weight,
        reasoning: step.reasoning.clone(),
    })
}

/// The proposal that the stored steps of `entry` make, in canonical order. `weight_scale` is
/// `knob task_plan.weight_scale`: every step of a workflow weighs one whole unit.
pub fn proposal_of_workflow(
    entry: &WorkflowRegistrationEntry,
    max_concurrency: Option<u16>,
    weight_scale: u64,
    limits: &PlanLimits,
) -> Result<TaskPlanProposal, String> {
    planned(entry, max_concurrency, weight_scale, limits).map(|plan| proposal_of_plan(&plan))
}

fn planned(
    entry: &WorkflowRegistrationEntry,
    max_concurrency: Option<u16>,
    weight_scale: u64,
    limits: &PlanLimits,
) -> Result<TaskPlan, String> {
    if entry.lifecycle != WorkflowLifecycle::Active {
        return Err(error(
            WORKFLOW_NOT_ACTIVE,
            format!(
                "{} is {}",
                entry.identity.workflow_id,
                entry.lifecycle.as_str()
            ),
        ));
    }
    let waited_for: BTreeSet<&str> = entry
        .steps
        .iter()
        .flat_map(|step| step.depends_on.iter().map(String::as_str))
        .collect();
    let last: Vec<&str> = entry
        .steps
        .iter()
        .map(|step| step.step_id.as_str())
        .filter(|id| !waited_for.contains(id))
        .collect();
    let [output] = last[..] else {
        return Err(not_startable(format!(
            "a workflow has exactly one last step and not {}: {}",
            last.len(),
            last.join(", ")
        )));
    };
    let timed = entry.steps.iter().all(|step| step.duration_ms.is_some());
    let weight = timed.then(|| u32::try_from(weight_scale).unwrap_or(u32::MAX).max(1));
    let tasks = entry
        .steps
        .iter()
        .map(|step| task_of(step, weight))
        .collect::<Result<Vec<_>, _>>()?;
    let count = u16::try_from(tasks.len())
        .map_err(|_| error("PLAN_BOUNDS", "more steps than a plan can hold"))?;
    let proposal = TaskPlanProposal {
        tasks: BoundedVec::new(tasks).map_err(|detail| error("PLAN_BOUNDS", detail))?,
        output_task_id: output.to_string(),
        // More places than steps are no fault of the caller: the workflow has no use for them.
        max_concurrency: max_concurrency
            .map_or_else(|| limits.places(count.into()), |places| places.min(count)),
        max_steps: count,
        final_artifact: None,
    };
    plan_tasks_within(&proposal, limits)
}

/// Refuse a registration that names an agent and can not be started. One that only describes its
/// steps is admitted as before.
pub fn check_startable(entry: &WorkflowRegistrationEntry) -> Result<(), String> {
    if entry.steps.iter().all(|step| step.agent.is_none())
        || entry.lifecycle != WorkflowLifecycle::Active
    {
        return Ok(());
    }
    planned(entry, None, 1, &PlanLimits::largest()).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_types_contract::plan_step::StepAgent;

    fn step(id: &str, depends_on: &[&str]) -> WorkflowStep {
        WorkflowStep {
            step_id: id.into(),
            depends_on: depends_on.iter().map(|id| id.to_string()).collect(),
            prompt: Some(format!("Work on {id}")),
            agent: Some(StepAgent {
                agent_id: format!("agent:{id}"),
                version: "1.0.0".into(),
                definition_digest: "d1".into(),
            }),
            changes: Some(id == "write"),
            ..WorkflowStep::default()
        }
    }

    fn entry(steps: Vec<WorkflowStep>) -> WorkflowRegistrationEntry {
        WorkflowRegistrationEntry {
            identity: WorkflowIdentity {
                workflow_id: "report".into(),
                version: "1.0.0".into(),
                content_digest: format!("sha256:{}", "a".repeat(64)),
            },
            owner: None,
            owner_ref: None,
            owner_scope: String::new(),
            lifecycle: WorkflowLifecycle::Active,
            summary: None,
            questions: Vec::new(),
            steps,
            steps_digest: None,
            skills: Vec::new(),
        }
    }

    fn steps() -> Vec<WorkflowStep> {
        vec![
            step("write", &["read", "ask"]),
            step("read", &[]),
            step("ask", &[]),
        ]
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.29
    #[test]
    fn the_plan_of_a_workflow_is_its_stored_steps_with_their_agents() {
        let limits = PlanLimits::default();
        let proposal = proposal_of_workflow(&entry(steps()), None, 100, &limits).unwrap();
        assert_eq!(proposal.output_task_id, "write");
        assert_eq!((proposal.max_concurrency, proposal.max_steps), (3, 3));
        let ids: Vec<&str> = proposal.tasks.iter().map(|t| t.task_id.as_str()).collect();
        assert_eq!(ids, ["ask", "read", "write"]);
        let last = &proposal.tasks.as_slice()[2];
        assert_eq!(last.depends_on.as_slice(), ["ask", "read"]);
        assert_eq!(last.agent, step("write", &[]).agent);
        assert_eq!((last.changes, last.duration_ms), (Some(true), None));
        // The answer alone is enough to bind the plan: its tasks are the proposal.
        let plan = plan_tasks_within(&proposal, &limits).unwrap();
        assert_eq!(proposal_of_plan(&plan), proposal);
        // The order in which the steps were declared makes no other plan.
        let mut turned = steps();
        turned.reverse();
        assert_eq!(
            proposal_of_workflow(&entry(turned), None, 100, &limits).unwrap(),
            proposal
        );
        let two = proposal_of_workflow(&entry(steps()), Some(2), 100, &limits).unwrap();
        assert_eq!(two.max_concurrency, 2);
    }

    // spec: MEDULLA-DECISION-ENGINE-R134.111.29
    #[test]
    fn durations_count_when_every_step_has_one() {
        let limits = PlanLimits::default();
        let mut some = steps();
        some[1].duration_ms = Some(30);
        let part = proposal_of_workflow(&entry(some.clone()), None, 100, &limits).unwrap();
        assert!(part
            .tasks
            .iter()
            .all(|t| t.duration_ms.is_none() && t.priority_weight.is_none()));
        some[0].duration_ms = Some(10);
        some[2].duration_ms = Some(20);
        let whole = proposal_of_workflow(&entry(some), None, 100, &limits).unwrap();
        let held: Vec<_> = whole
            .tasks
            .iter()
            .map(|t| (t.duration_ms, t.priority_weight))
            .collect();
        assert_eq!(
            held,
            [
                (Some(20), Some(100)),
                (Some(30), Some(100)),
                (Some(10), Some(100))
            ]
        );
    }

    // spec: MEDULLA-DECISION-ENGINE-R166.9
    #[test]
    fn a_registration_that_names_an_agent_can_be_started_or_is_refused() {
        assert_eq!(check_startable(&entry(steps())), Ok(()));
        // Steps that only describe the definition are admitted, and refused at a start.
        let mut described = steps();
        for step in &mut described {
            step.agent = None;
        }
        assert_eq!(check_startable(&entry(described.clone())), Ok(()));
        let refused = |steps: Vec<WorkflowStep>| {
            let told = check_startable(&entry(steps)).unwrap_err();
            told.split(':').next().unwrap().to_string()
        };
        let started =
            proposal_of_workflow(&entry(described), None, 100, &PlanLimits::default()).unwrap_err();
        assert!(started.starts_with(WORKFLOW_NOT_STARTABLE), "{started}");
        let mut without_prompt = steps();
        without_prompt[1].prompt = None;
        assert_eq!(refused(without_prompt), WORKFLOW_NOT_STARTABLE);
        let mut two_ends = steps();
        two_ends.push(step("other", &["read"]));
        assert_eq!(refused(two_ends), WORKFLOW_NOT_STARTABLE);
        let mut unnamed = steps();
        unnamed[1].agent.as_mut().unwrap().version.clear();
        assert_eq!(refused(unnamed), super::super::PLAN_AGENT_INVALID);
        let mut withdrawn = entry(steps());
        withdrawn.lifecycle = WorkflowLifecycle::Withdrawn;
        let told = proposal_of_workflow(&withdrawn, None, 100, &PlanLimits::default()).unwrap_err();
        assert!(told.starts_with(WORKFLOW_NOT_ACTIVE), "{told}");
    }
}
