//! The bounds a plan is checked with (MEDULLA-DECISION-ENGINE-R134.111.27). They are values of the
//! decision policy; the policy digest of the plan covers them.

use serde::{Deserialize, Serialize};

use medulla_decision_statistical_types::decision::knob_families::task_plan as knobs;
use medulla_decision_statistical_types::decision::knobs::{KnobSpec, KnobValue};
use medulla_decision_statistical_types::decision::policy::DecisionPolicy;

use super::error;

/// The bounds of one plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct PlanLimits {
    /// `task_plan.max_tasks`.
    pub max_tasks: u16,
    /// `task_plan.max_concurrency`.
    pub max_concurrency: u16,
    /// `task_plan.max_prompt_bytes`.
    pub max_prompt_bytes: u32,
    /// `task_plan.max_total_prompt_bytes`.
    pub max_total_prompt_bytes: u32,
    /// `task_plan.max_expanded_calls`.
    pub max_expanded_calls: u32,
}

fn integer(value: &KnobValue) -> u32 {
    match value {
        KnobValue::Integer(value) => u32::try_from(*value).unwrap_or(0),
        _ => 0,
    }
}

impl PlanLimits {
    /// The largest bounds a policy can state.
    pub fn largest() -> Self {
        Self::read(|spec| integer(&spec.max))
    }

    fn read(value: impl Fn(&KnobSpec) -> u32) -> Self {
        let small = |spec| u16::try_from(value(spec)).unwrap_or(u16::MAX);
        Self {
            max_tasks: small(&knobs::MAX_TASKS),
            max_concurrency: small(&knobs::MAX_CONCURRENCY),
            max_prompt_bytes: value(&knobs::MAX_PROMPT_BYTES),
            max_total_prompt_bytes: value(&knobs::MAX_TOTAL_PROMPT_BYTES),
            max_expanded_calls: value(&knobs::MAX_EXPANDED_CALLS),
        }
    }

    /// The bounds `policy` states.
    pub fn from_policy(policy: &DecisionPolicy) -> Self {
        Self::read(|spec| integer(&policy.knob(spec)))
    }

    /// Refuse bounds that no policy can state: a plan that a caller hands in carries its own.
    pub fn check(&self) -> Result<(), String> {
        let most = Self::largest();
        if self.max_tasks > most.max_tasks
            || self.max_concurrency > most.max_concurrency
            || self.max_prompt_bytes > most.max_prompt_bytes
            || self.max_total_prompt_bytes > most.max_total_prompt_bytes
            || self.max_expanded_calls > most.max_expanded_calls
        {
            return Err(error("PLAN_BOUNDS", "no policy allows these limits"));
        }
        Ok(())
    }

    /// The places of a plan of `tasks` tasks that names none.
    pub fn places(&self, tasks: usize) -> u16 {
        u16::try_from(tasks)
            .unwrap_or(u16::MAX)
            .clamp(1, self.max_concurrency.max(1))
    }
}

impl Default for PlanLimits {
    fn default() -> Self {
        Self::read(|spec| integer(&spec.default))
    }
}
