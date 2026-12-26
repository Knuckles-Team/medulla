//! The weighted critical chain over a task plan (MEDULLA-DECISION-ENGINE-R134.15).
//!
//! Each step carries an expected duration and a priority weight. A step's
//! weight is `duration_ms * priority_weight`; the chain is the dependency path
//! with the heaviest total, ending at the output task. Equal totals choose the
//! lexicographically smallest sequence of step ids, so the answer is
//! deterministic. The chain is data on the plan; it grants nothing.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use medulla_query_types::solve_scalar::digest_text;

use super::{compute_plan_digest, TaskPlan};
use medulla_decision_statistical_types::decision::knob_families::task_plan::WEIGHT_SCALE;
use medulla_decision_statistical_types::decision::knobs::KnobValue;
use medulla_decision_statistical_types::decision::policy::DecisionPolicy;

/// Some tasks carry a duration or priority weight and others do not, or a task
/// carries only one of the two.
pub const CRITICAL_PATH_WEIGHT_MISSING: &str = "CRITICAL_PATH_WEIGHT_MISSING";
/// A task's duration is zero.
pub const CRITICAL_PATH_INVALID_DURATION: &str = "CRITICAL_PATH_INVALID_DURATION";
/// A step weight or a path total does not fit in `u64`.
pub const CRITICAL_PATH_OVERFLOW: &str = "CRITICAL_PATH_OVERFLOW";

/// The knobs the critical chain reads, resolved from the pinned decision policy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CriticalPathKnobs {
    /// `task_plan.weight_scale`: units of priority weight in one whole weight.
    pub weight_scale: u64,
}

impl CriticalPathKnobs {
    pub fn from_policy(policy: &DecisionPolicy) -> Self {
        let weight_scale = match policy.knob(&WEIGHT_SCALE) {
            KnobValue::Integer(value) => u64::try_from(value).ok().filter(|v| *v > 0),
            _ => None,
        };
        Self {
            weight_scale: weight_scale.unwrap_or(100),
        }
    }
}

/// The heaviest weighted path of a plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CriticalChain {
    /// The step ids of the chain, first step to the output task.
    pub critical_chain_step_ids: Vec<String>,
    /// The chain's summed `duration_ms * priority_weight`, in weight units.
    pub total_weight_units: u64,
    /// The summed weight divided by `weight_scale`, rounded down.
    pub total_weighted_duration_ms: u64,
    /// `task_plan.weight_scale` the total was computed with.
    pub weight_scale: u64,
    pub policy_revision: String,
    /// The digest of the plan the chain was computed over, without the chain.
    pub plan_digest: String,
    /// The digest over every task's duration and weight.
    pub input_digest: String,
}

fn refuse(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{code}: {detail}")
}

/// Whether any task of the plan carries a duration or a priority weight.
pub fn carries_weights(plan: &TaskPlan) -> bool {
    plan.tasks
        .iter()
        .any(|t| t.duration_ms.is_some() || t.priority_weight.is_some())
}

/// The weights of every task: `(duration_ms, priority_weight)` by task id.
fn weights(plan: &TaskPlan) -> Result<BTreeMap<&str, (u32, u32)>, String> {
    let mut out = BTreeMap::new();
    for task in plan.tasks.iter() {
        let (Some(duration), Some(weight)) = (task.duration_ms, task.priority_weight) else {
            return Err(refuse(
                CRITICAL_PATH_WEIGHT_MISSING,
                format!(
                    "{} must carry both duration_ms and priority_weight",
                    task.task_id
                ),
            ));
        };
        if duration == 0 {
            return Err(refuse(
                CRITICAL_PATH_INVALID_DURATION,
                format!("{} has a zero duration", task.task_id),
            ));
        }
        out.insert(task.task_id.as_str(), (duration, weight));
    }
    Ok(out)
}

/// The weighted critical chain of `plan`, ending at its output task.
pub fn critical_chain(plan: &TaskPlan, knobs: &CriticalPathKnobs) -> Result<CriticalChain, String> {
    let weights = weights(plan)?;
    // The canonical order is topological, so every dependency is settled first.
    let mut step: BTreeMap<&str, u64> = BTreeMap::new();
    let mut before: BTreeMap<&str, u64> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for task in plan.tasks.iter() {
        let id = task.task_id.as_str();
        let (duration, weight) = weights[id];
        let own = u64::from(duration)
            .checked_mul(u64::from(weight))
            .ok_or_else(|| refuse(CRITICAL_PATH_OVERFLOW, format!("step weight of {id}")))?;
        let mut heaviest = 0;
        for dependency in task.depends_on.iter().map(String::as_str) {
            heaviest = heaviest.max(before[dependency]);
            dependents.entry(dependency).or_default().push(id);
        }
        let total = heaviest
            .checked_add(own)
            .ok_or_else(|| refuse(CRITICAL_PATH_OVERFLOW, format!("path total at {id}")))?;
        step.insert(id, own);
        before.insert(id, total);
    }
    // Every step feeds the output, so the heaviest way from a step on ends there. The totals are
    // sums of the same steps as above, so none overflows.
    let mut from: BTreeMap<&str, u64> = BTreeMap::new();
    for task in plan.tasks.iter().rev() {
        let id = task.task_id.as_str();
        let after = dependents
            .get(id)
            .into_iter()
            .flatten()
            .map(|next| from[next])
            .max()
            .unwrap_or(0);
        from.insert(id, step[id] + after);
    }
    let total = before[plan.output_task_id.as_str()];
    // The smallest id at each step gives the smallest sequence among equal totals.
    let mut path = Vec::new();
    let mut at = plan
        .tasks
        .iter()
        .filter(|task| task.depends_on.is_empty())
        .map(|task| task.task_id.as_str())
        .filter(|id| from[id] == total)
        .min();
    while let Some(id) = at {
        path.push(id);
        let rest = from[id] - step[id];
        at = dependents
            .get(id)
            .into_iter()
            .flatten()
            .copied()
            .filter(|next| from[next] == rest)
            .min();
    }
    let input: Vec<(&str, u32, u32)> = weights
        .iter()
        .map(|(id, (duration, weight))| (*id, *duration, *weight))
        .collect();
    Ok(CriticalChain {
        critical_chain_step_ids: path.into_iter().map(str::to_string).collect(),
        total_weight_units: total,
        total_weighted_duration_ms: total / knobs.weight_scale,
        weight_scale: knobs.weight_scale,
        policy_revision: plan.policy_revision.clone(),
        plan_digest: plan.plan_digest.clone(),
        input_digest: digest_text("eg/task-plan-critical-path-input/v1", &input),
    })
}

/// Compute the chain of a plan whose tasks carry weights and attach it,
/// recomputing the plan digest so it covers the chain. A plan with no weights
/// is left as it is.
pub fn attach_critical_chain(plan: &mut TaskPlan, knobs: &CriticalPathKnobs) -> Result<(), String> {
    if !carries_weights(plan) {
        return Ok(());
    }
    plan.critical_chain = None;
    plan.plan_digest = compute_plan_digest(plan);
    let chain = critical_chain(plan, knobs)?;
    plan.critical_chain = Some(chain);
    plan.plan_digest = compute_plan_digest(plan);
    Ok(())
}
