//! The wire form of planning over the agents of the tenant
//! (MEDULLA-DECISION-ENGINE-R134.111.30).

use serde::{Deserialize, Serialize};

use super::super::knob_families::task_plan::{AGENT_BM25_SATURATION, AGENT_RELEVANCE_FLOOR};
use super::super::knobs::KnobValue;
use super::super::policy::DecisionPolicy;
use medulla_method_contract::contract::BoundedVec;
use medulla_method_contract::plan_step::StepAgent;
use medulla_method_contract::reasoning::StepReasoning;
use medulla_method_contract::start_order::MAX_PLAN_STEPS;

/// A part of the task has no agent at or above `agent_plan.relevance_floor`.
pub const NO_AGENT_FOR_STEP: &str = "NO_AGENT_FOR_STEP";
/// Two agents suit a part of the task equally well.
pub const AGENT_TIE: &str = "AGENT_TIE";
/// The tenant has no published agent that takes new work.
pub const EMPTY_AGENT_INDEX: &str = "EMPTY_AGENT_INDEX";

/// One part of the task. It stays one step of the plan, whichever agent takes it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentPart {
    pub id: String,
    /// What the agent is asked to do; the prompt of the step.
    pub text: String,
    #[serde(default)]
    pub depends_on: BoundedVec<String, MAX_PLAN_STEPS>,
    /// The agent, when the asker has chosen it already; the engine then ranks none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<StepAgent>,
    /// Whether the step changes something outside its run.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<bool>,
    /// The wish for the reasoning of the model that runs the step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<StepReasoning>,
}

/// The parts to give to agents. The output task is one of them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentPlanQuery {
    pub parts: BoundedVec<AgentPart, MAX_PLAN_STEPS>,
    pub output_task_id: String,
    /// Absent, the policy's `task_plan.max_concurrency` or the number of parts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_concurrency: Option<u16>,
}

/// Why an agent has a step: how well it suits the part, by which words, and which came next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AgentChoice {
    pub task_id: String,
    pub agent_id: String,
    /// The relevance on the `Q32` scale.
    pub relevance_q32: i64,
    /// The words of the part that the agent speaks of.
    pub words: Vec<String>,
    /// The next best agent, if another one shares a word with the part.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_agent_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub next_relevance_q32: Option<i64>,
}

/// The knobs of the choice of an agent, resolved from the pinned decision policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AgentPlanKnobs {
    /// `agent_plan.bm25_saturation` in millionths of a BM25 unit.
    pub bm25_saturation_micros: i64,
    /// `agent_plan.relevance_floor` in millionths.
    pub relevance_floor_micros: i64,
}

impl AgentPlanKnobs {
    pub fn from_policy(policy: &DecisionPolicy) -> Self {
        let micros = |spec, fallback| match policy.knob(spec) {
            KnobValue::DecimalMicros(value) => value,
            _ => fallback,
        };
        Self {
            bm25_saturation_micros: micros(&AGENT_BM25_SATURATION, 2_000_000),
            relevance_floor_micros: micros(&AGENT_RELEVANCE_FLOOR, 200_000),
        }
    }
}
