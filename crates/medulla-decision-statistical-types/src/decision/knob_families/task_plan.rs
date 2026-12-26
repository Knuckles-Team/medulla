//! The `task_plan.*` and `skill_plan.*` knobs (MEDULLA-DECISION-ENGINE-R134.3,
//! R134.4). They are decision-policy knobs, pinned through the decision policy
//! and sealed with its digest.

use crate::decision::knobs::{KnobSafety, KnobSpec, KnobValue};

/// The most tasks one plan may hold (MEDULLA-DECISION-ENGINE-R134.111.27).
pub const MAX_TASKS: KnobSpec = KnobSpec {
    name: "task_plan.max_tasks",
    unit: "tasks",
    default: KnobValue::Integer(1_000),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(10_000),
    safety: KnobSafety::Tunable,
};

/// The most tasks of one plan that may run side by side.
pub const MAX_CONCURRENCY: KnobSpec = KnobSpec {
    name: "task_plan.max_concurrency",
    unit: "tasks",
    default: KnobValue::Integer(256),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(10_000),
    safety: KnobSafety::Tunable,
};

/// The most bytes of one prompt.
pub const MAX_PROMPT_BYTES: KnobSpec = KnobSpec {
    name: "task_plan.max_prompt_bytes",
    unit: "bytes",
    default: KnobValue::Integer(1_048_576),
    min: KnobValue::Integer(256),
    max: KnobValue::Integer(8_388_608),
    safety: KnobSafety::Tunable,
};

/// The most bytes of all prompts and call arguments of one plan together.
pub const MAX_TOTAL_PROMPT_BYTES: KnobSpec = KnobSpec {
    name: "task_plan.max_total_prompt_bytes",
    unit: "bytes",
    default: KnobValue::Integer(4_194_304),
    min: KnobValue::Integer(256),
    max: KnobValue::Integer(16_777_216),
    safety: KnobSafety::Tunable,
};

/// The most calls one plan expands to: a foreach step counts its `max_items`, every other tool
/// step counts one.
pub const MAX_EXPANDED_CALLS: KnobSpec = KnobSpec {
    name: "task_plan.max_expanded_calls",
    unit: "calls",
    default: KnobValue::Integer(10_000),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(100_000),
    safety: KnobSafety::Tunable,
};

/// The lowest `Q32` specialist score, as a fraction, that qualifies.
pub const SPECIALIST_MIN_SCORE: KnobSpec = KnobSpec {
    name: "task_plan.specialist_min_score",
    unit: "fraction",
    default: KnobValue::DecimalMicros(200_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// The BM25 score at which relevance reaches one half.
pub const SKILL_BM25_SATURATION: KnobSpec = KnobSpec {
    name: "skill_plan.bm25_saturation",
    unit: "bm25",
    default: KnobValue::DecimalMicros(2_000_000),
    min: KnobValue::DecimalMicros(100_000),
    max: KnobValue::DecimalMicros(20_000_000),
    safety: KnobSafety::Tunable,
};

/// The lowest relevance at which a skill covers a subtask.
pub const SKILL_RELEVANCE_FLOOR: KnobSpec = KnobSpec {
    name: "skill_plan.relevance_floor",
    unit: "fraction",
    default: KnobValue::DecimalMicros(200_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// The prompt size at which subtasks stop merging and a subtask splits.
pub const SKILL_SPLIT_PROMPT_BYTES: KnobSpec = KnobSpec {
    name: "skill_plan.split_prompt_bytes",
    unit: "bytes",
    default: KnobValue::Integer(4096),
    min: KnobValue::Integer(256),
    max: KnobValue::Integer(16384),
    safety: KnobSafety::Tunable,
};

/// The BM25 score at which the relevance of an agent reaches one half
/// (MEDULLA-DECISION-ENGINE-R134.111.30).
pub const AGENT_BM25_SATURATION: KnobSpec = KnobSpec {
    name: "agent_plan.bm25_saturation",
    unit: "bm25",
    default: KnobValue::DecimalMicros(2_000_000),
    min: KnobValue::DecimalMicros(100_000),
    max: KnobValue::DecimalMicros(20_000_000),
    safety: KnobSafety::Tunable,
};

/// The lowest relevance at which an agent takes a part of a task.
pub const AGENT_RELEVANCE_FLOOR: KnobSpec = KnobSpec {
    name: "agent_plan.relevance_floor",
    unit: "fraction",
    default: KnobValue::DecimalMicros(200_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// The lowest likeness of a question to a registered workflow at which the workflow answers it
/// (MEDULLA-DECISION-ENGINE-R134.111.31).
pub const WORKFLOW_MATCH_FLOOR: KnobSpec = KnobSpec {
    name: "workflow_match.floor",
    unit: "fraction",
    default: KnobValue::DecimalMicros(500_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// How far the best workflow must lead the next one.
pub const WORKFLOW_MATCH_LEAD: KnobSpec = KnobSpec {
    name: "workflow_match.min_lead",
    unit: "fraction",
    default: KnobValue::DecimalMicros(50_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// The fewest matching prior outcomes at which a skill's outcome rate moves its score.
pub const SKILL_TREE_MIN_OUTCOMES: KnobSpec = KnobSpec {
    name: "skill_tree.min_outcomes",
    unit: "count",
    default: KnobValue::Integer(5),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(1000),
    safety: KnobSafety::Tunable,
};

/// How far the outcome rate moves a skill's score from its relevance.
pub const SKILL_TREE_OUTCOME_WEIGHT: KnobSpec = KnobSpec {
    name: "skill_tree.outcome_weight",
    unit: "fraction",
    default: KnobValue::DecimalMicros(300_000),
    min: KnobValue::DecimalMicros(0),
    max: KnobValue::DecimalMicros(1_000_000),
    safety: KnobSafety::Tunable,
};

/// The most skills one task's tree keeps.
pub const SKILL_TREE_MAX_NODES: KnobSpec = KnobSpec {
    name: "skill_tree.max_nodes",
    unit: "count",
    default: KnobValue::Integer(8),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(32),
    safety: KnobSafety::Tunable,
};

/// The knobs a ranked skill tree reads (MEDULLA-DECISION-ENGINE-R134.9).
pub const SKILL_TREE_KNOBS: &[KnobSpec] = &[
    SKILL_TREE_MIN_OUTCOMES,
    SKILL_TREE_OUTCOME_WEIGHT,
    SKILL_TREE_MAX_NODES,
];

/// Every `task_plan.*`, `skill_plan.*` and `skill_tree.*` knob, each `Tunable`.
/// The units of a step's priority weight that make one whole weight
/// (MEDULLA-DECISION-ENGINE-R134.15): the critical chain's total is the sum of
/// `duration_ms * priority_weight` over its steps divided by this scale.
pub const WEIGHT_SCALE: KnobSpec = KnobSpec {
    name: "task_plan.weight_scale",
    unit: "units per whole weight",
    default: KnobValue::Integer(100),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(10_000),
    safety: KnobSafety::Tunable,
};

/// The most steps one horizon holds (MEDULLA-DECISION-ENGINE-R134.11).
pub const HORIZON_MAX_STEPS: KnobSpec = KnobSpec {
    name: "horizon.max_steps",
    unit: "steps",
    default: KnobValue::Integer(8),
    min: KnobValue::Integer(1),
    max: KnobValue::Integer(10_000),
    safety: KnobSafety::Tunable,
};

/// The credit ceiling each horizon is accounted against.
pub const HORIZON_CREDIT_CEILING: KnobSpec = KnobSpec {
    name: "horizon.credit_ceiling",
    unit: "tokens",
    default: KnobValue::Integer(200_000),
    min: KnobValue::Integer(1_000),
    max: KnobValue::Integer(10_000_000),
    safety: KnobSafety::Tunable,
};

/// Every `task_plan.*`, `skill_plan.*` and `horizon.*` knob, each `Tunable`.
pub const KNOBS: &[KnobSpec] = &[
    MAX_TASKS,
    MAX_CONCURRENCY,
    MAX_PROMPT_BYTES,
    MAX_TOTAL_PROMPT_BYTES,
    MAX_EXPANDED_CALLS,
    HORIZON_MAX_STEPS,
    HORIZON_CREDIT_CEILING,
    WEIGHT_SCALE,
    AGENT_BM25_SATURATION,
    AGENT_RELEVANCE_FLOOR,
    WORKFLOW_MATCH_FLOOR,
    WORKFLOW_MATCH_LEAD,
    SPECIALIST_MIN_SCORE,
    SKILL_BM25_SATURATION,
    SKILL_RELEVANCE_FLOOR,
    SKILL_SPLIT_PROMPT_BYTES,
    SKILL_TREE_MIN_OUTCOMES,
    SKILL_TREE_OUTCOME_WEIGHT,
    SKILL_TREE_MAX_NODES,
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decision::policy::DecisionPolicy;

    // spec: MEDULLA-DECISION-ENGINE-R134.3
    #[test]
    fn defaults_are_inside_bounds_and_a_pinned_knob_moves_the_floor() {
        for spec in KNOBS {
            assert!(spec.admits(&spec.default), "{}", spec.name);
            assert_eq!(spec.safety, KnobSafety::Tunable);
        }
        let mut policy = DecisionPolicy::engine_default();
        assert_eq!(
            policy.knob(&SPECIALIST_MIN_SCORE),
            KnobValue::DecimalMicros(200_000)
        );
        policy.knobs.insert(
            SPECIALIST_MIN_SCORE.knob_name(),
            KnobValue::DecimalMicros(900_000),
        );
        assert_eq!(
            policy.knob(&SPECIALIST_MIN_SCORE),
            KnobValue::DecimalMicros(900_000)
        );
    }
}
