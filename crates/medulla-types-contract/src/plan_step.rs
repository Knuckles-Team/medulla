//! The agent of a plan step and the start of that step as a work item
//! (MEDULLA-DECISION-ENGINE-R134.111.26, R134.111.28).

use serde::{Deserialize, Serialize};

/// The agent that runs a step, pinned to one definition: an agent of the library, or a template
/// under its own id.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepAgent {
    /// The id of the agent or the template of the tenant.
    pub agent_id: String,
    /// The version its entry states.
    pub version: String,
    /// The digest of the definition the step was planned with.
    pub definition_digest: String,
}

impl StepAgent {
    /// Whether every part names something.
    pub fn is_complete(&self) -> bool {
        ![&self.agent_id, &self.version, &self.definition_digest]
            .into_iter()
            .any(|part| part.trim().is_empty())
    }
}

/// The run that holds the plan has no live plan of the caller.
pub const PLAN_NOT_BOUND: &str = "PLAN_NOT_BOUND";
/// The run holds another plan than the one the start names.
pub const PLAN_DIGEST_CHANGED: &str = "PLAN_DIGEST_CHANGED";
/// The plan has no such step, or the step has another agent.
pub const PLAN_STEP_UNKNOWN: &str = "PLAN_STEP_UNKNOWN";
/// The tenant has no published agent of this id.
pub const AGENT_UNKNOWN: &str = "AGENT_UNKNOWN";
/// The tenant has a published agent and a published template of this id, and both take steps.
pub const AGENT_AMBIGUOUS: &str = "AGENT_AMBIGUOUS";
/// The published agent has another version or definition than the step names.
pub const AGENT_DIGEST_CHANGED: &str = "AGENT_DIGEST_CHANGED";
/// The agent is published and takes no new work.
pub const AGENT_TAKES_NO_NEW_WORK: &str = "AGENT_TAKES_NO_NEW_WORK";

/// The metadata key of a work item that starts a plan step.
pub const PLAN_STEP_KEY: &str = "plan_step";

/// The step of a bound plan that a work item starts.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PlanStepStart {
    /// The run that holds the plan.
    pub run_id: String,
    /// The digest of the plan the runner works through.
    pub plan_digest: String,
    /// The step.
    pub task_id: String,
    /// The agent of the step, as the plan names it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<StepAgent>,
}

impl PlanStepStart {
    /// Whether the plan `plan_digest` with these steps holds the step this start names.
    pub fn check<'a>(
        &self,
        plan_digest: &str,
        steps: impl IntoIterator<Item = (&'a str, Option<&'a StepAgent>)>,
    ) -> Result<(), String> {
        if self.plan_digest != plan_digest {
            return Err(format!(
                "{PLAN_DIGEST_CHANGED}: run {} holds the plan {plan_digest}",
                self.run_id
            ));
        }
        match steps.into_iter().find(|(id, _)| *id == self.task_id) {
            Some((_, agent)) if agent == self.agent.as_ref() => Ok(()),
            Some(_) => Err(format!(
                "{PLAN_STEP_UNKNOWN}: the plan names another agent for step {}",
                self.task_id
            )),
            None => Err(format!(
                "{PLAN_STEP_UNKNOWN}: the plan has no step {}",
                self.task_id
            )),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-DECISION-ENGINE-R134.111.28
    #[test]
    fn a_start_names_the_bound_plan_its_step_and_the_agent_of_the_step() {
        let agent = |digest: &str| StepAgent {
            agent_id: "reader".into(),
            version: "1.0.0".into(),
            definition_digest: digest.into(),
        };
        let held = agent("d1");
        let steps = [("read", Some(&held)), ("sum", None)];
        let start = |plan: &str, task: &str, agent: Option<StepAgent>| PlanStepStart {
            run_id: "run".into(),
            plan_digest: plan.into(),
            task_id: task.into(),
            agent,
        };
        let code = |start: PlanStepStart| {
            start
                .check("p1", steps)
                .map_err(|refused| refused.split(':').next().unwrap().to_string())
        };
        assert_eq!(code(start("p1", "read", Some(agent("d1")))), Ok(()));
        assert_eq!(code(start("p1", "sum", None)), Ok(()));
        let refused = |code: &str| Err(code.to_string());
        assert_eq!(
            code(start("p0", "read", Some(agent("d1")))),
            refused(PLAN_DIGEST_CHANGED)
        );
        for (task, named) in [
            ("none", None),
            ("read", None),
            ("read", Some(agent("d2"))),
            ("sum", Some(agent("d1"))),
        ] {
            assert_eq!(code(start("p1", task, named)), refused(PLAN_STEP_UNKNOWN));
        }
    }
}
