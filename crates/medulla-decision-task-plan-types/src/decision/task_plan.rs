//! Bounded, explicit dependency planning (MEDULLA-DECISION-ENGINE-R134.111).
//!
//! Prompts and edges are caller claims, never authorization or inferred policy.
//! The engine canonicalizes a DAG; Arbora admits it and AU executes it.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use medulla_decision_statistical_types::decision::task_plan::agent_plan::{
    AgentChoice, AGENT_TIE, EMPTY_AGENT_INDEX, NO_AGENT_FOR_STEP,
};
use medulla_method_contract::contract::BoundedVec;
use medulla_method_contract::plan_step::StepAgent;
use medulla_method_contract::reasoning::{ReasoningSetting, StepReasoning};
use medulla_method_contract::refusal_code::RefusalCode;
use medulla_method_contract::start_order::{
    start_order, OrderRefusal, OrderedStep, StartOrder, MAX_PLAN_STEPS,
};

use medulla_query_types::solve_scalar::digest_text;

pub mod aggregation;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod branch_breadth;
pub mod call;
pub mod control;
pub mod critical_path;
pub mod decompose;
pub mod limits;
pub mod workflow;
pub use limits::PlanLimits;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod fanout;
pub mod horizon;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod pairwise;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod trajectory;
pub use aggregation::{
    AggregationOp, TaskPlanAggregation, PLAN_AGGREGATION_INVALID, PLAN_AGGREGATION_NOT_OUTPUT,
};
pub use call::{
    task_bindings, ForeachSource, TaskPlanBinding, TaskPlanCall, TaskPlanForeach, BINDING_KEY,
    FOREACH_BOUNDS, FOREACH_NESTED, FOREACH_SOURCE_INVALID, FOREACH_WITHOUT_CALL,
    ITEM_INDEX_REFERENCE, ITEM_REF_OUTSIDE_FOREACH, MAX_BINDINGS_PER_CALL, MAX_BINDING_PATH_BYTES,
    MAX_BINDING_PATH_SEGMENTS, MAX_CALL_ARGUMENT_BYTES, MAX_FOREACH_ITEMS,
};
pub use control::{
    control_fact, ApprovalSpec, BranchArm, BranchComparison, BranchCondition,
    BranchDecisionCondition, BranchKind, BranchSpec, CompareOp, DecisionSpec, JoinSpec,
    APPROVAL_TIMEOUT_OUT_OF_RANGE, BRANCH_ARM_UNKNOWN, BRANCH_JOIN_UNMATCHED, BRANCH_NO_DEFAULT,
    CONTROL_STEP_INVALID, MAX_APPROVAL_TIMEOUT_S, MAX_DECISION_IRI_BYTES, MIN_APPROVAL_TIMEOUT_S,
    STEP_KIND_CONFLICT,
};
pub use critical_path::{
    attach_critical_chain, critical_chain, CriticalChain, CriticalPathKnobs,
    CRITICAL_PATH_INVALID_DURATION, CRITICAL_PATH_OVERFLOW, CRITICAL_PATH_WEIGHT_MISSING,
};
pub use decompose::{
    decompose_task, independent_count, independent_ids, topology_requirements, DecomposeFacts,
    DecomposeKnobs, DecomposeSubtask, SpecialistScore, NO_SPECIALIST_FOR_SUBTASK,
};
pub use horizon::{
    attach_horizons, check_horizon_checkpoint, checkpoint_key, partition_horizons, Horizon,
    HorizonCheckpoint, HorizonKnobs, HorizonPartition,
};

pub const TASK_PLAN_POLICY_REVISION: &str = "bounded-explicit-dag-v3";

/// The Agent Library component id a host publishes the canonical task-plan
/// feature schema under (MEDULLA-DECISION-ENGINE-R134.111.7).
pub const TASK_PLAN_FEATURE_SCHEMA_COMPONENT_ID: &str = "task-plan-features";

/// The canonical feature schema a `task_plan` Decide request pins.
///
/// A task-plan decision resolves by constraint and never builds a feature
/// matrix, but every Decide request pins a published `FeatureSchema`. One
/// engine-defined body means every host publishes the same bytes, so one
/// tenant's pin is reproducible and checkable at start-up. The single feature
/// reads each task's declared position and abstains when it is absent. Two
/// more describe a tool step's call and its binding count
/// (MEDULLA-DECISION-ENGINE-R134.111.12). The last names the step kind: a
/// prompt, call, branch, join, decision or approval (R134.111.17). The fifth
/// reads a tool step's foreach bound (R134.111.21).
pub fn task_plan_feature_schema() -> super::statistical::features::FeatureSchemaBody {
    use super::statistical::features::{
        FeatureKind, FeatureSchemaBody, FeatureSpec, MissingValue, FEATURE_SCHEMA_VERSION,
    };
    FeatureSchemaBody {
        schema_version: FEATURE_SCHEMA_VERSION,
        features: BoundedVec::new(
            [
                "task_position",
                "task_call",
                "task_call_bindings",
                "task_step_kind",
                "task_foreach",
            ]
            .into_iter()
            .map(|name| FeatureSpec {
                name: name.to_string(),
                kind: FeatureKind::Number {
                    key: name.to_string(),
                },
                missing: MissingValue::Abstain,
            })
            .collect(),
        )
        .expect("five features are within the schema bound"),
    }
}
/// The one candidate a question may declare instead of every task id, so that a plan is not
/// bound by the number of candidates (MEDULLA-DECISION-ENGINE-R134.111.27).
pub const PLAN_CANDIDATE: &str = "task_plan";

/// A prompt step uses the host's already-bound agent. It cannot select
/// credentials, models or a different principal. A task with `call` is a tool
/// step: no model runs it and `prompt` is only its label. The call is a caller
/// claim and grants no authority to invoke the tool.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TaskPlanTask {
    pub task_id: String,
    pub prompt: String,
    #[serde(default)]
    pub depends_on: BoundedVec<String, MAX_PLAN_STEPS>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub call: Option<TaskPlanCall>,
    /// How the output task combines its dependency outputs (R134.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub aggregation: Option<TaskPlanAggregation>,
    /// The component id of the chosen skill or specialist (R134.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assignee: Option<String>,
    /// The agent that runs the step, pinned to one definition
    /// (MEDULLA-DECISION-ENGINE-R134.111.26). Only a step that a model runs has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent: Option<StepAgent>,
    /// Whether the step changes something outside its run. Absent is not stated, and a runner
    /// takes such a step for one that changes something.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub changes: Option<bool>,
    /// A tool step that maps its call over an array output of a direct dependency
    /// (R134.111.19). It needs `call`; the engine validates the bounds and never runs a step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreach: Option<TaskPlanForeach>,
    /// A branch step: its arms become ready when their condition holds
    /// (R134.111.14). At most one of `call`, `branch`, `join`, `decision` and
    /// `approval` is set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub branch: Option<BranchSpec>,
    /// A join step that waits on every arm path of a branch.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub join: Option<JoinSpec>,
    /// A decision step naming the decision the host asks.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decision: Option<DecisionSpec>,
    /// An approval wait with a role and a timeout.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<ApprovalSpec>,
    /// The step's expected duration in milliseconds, positive when present
    /// (R134.15). When any task carries a duration or a priority weight, every
    /// task carries both.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u32>,
    /// The step's priority weight in units of `task_plan.weight_scale` (R134.15).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub priority_weight: Option<u32>,
    /// The wish for the reasoning of the model that runs this step
    /// (MEDULLA-DECISION-ENGINE-R134.111.25). Only a step that a model runs has one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reasoning: Option<StepReasoning>,
}

/// The setting the engine chose for one step.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StepSetting {
    pub task_id: String,
    pub setting: ReasoningSetting,
}

/// The one typed artifact a plan's designated coordinator delivers
/// (MEDULLA-DECISION-ENGINE-R134.101). The coordinator is the plan's
/// `output_task_id`; the plan keeps one output sink and adds no second
/// orchestrator.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FinalArtifactDecl {
    pub schema_id: String,
    pub schema_version: u32,
    pub kind: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TaskPlanProposal {
    pub tasks: BoundedVec<TaskPlanTask, MAX_PLAN_STEPS>,
    pub output_task_id: String,
    pub max_concurrency: u16,
    pub max_steps: u16,
    /// The final artifact the output task delivers, when the plan declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_artifact: Option<FinalArtifactDecl>,
}

/// Canonical task order is a topological order with lexical ready-task ties.
/// The input digest retains the submitted order; the plan digest binds the
/// canonical executable body and policy, independent of declaration order.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct TaskPlan {
    pub tasks: BoundedVec<TaskPlanTask, MAX_PLAN_STEPS>,
    pub output_task_id: String,
    pub max_concurrency: u16,
    pub max_steps: u16,
    /// The final artifact the output task delivers, when the plan declares one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_artifact: Option<FinalArtifactDecl>,
    pub total_tasks: u16,
    /// The bounds of the policy the plan was checked with; the policy digest covers them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub limits: Option<PlanLimits>,
    pub policy_revision: String,
    pub policy_digest: String,
    pub input_digest: String,
    pub plan_digest: String,
    /// Why each ranked step has its agent (MEDULLA-DECISION-ENGINE-R134.111.30). Like the run
    /// context it explains the plan and is no part of what the plan digest covers.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub agent_choices: BoundedVec<AgentChoice, MAX_PLAN_STEPS>,
    /// The ranked skill tree of each subtask of a `skill_query` plan
    /// (MEDULLA-DECISION-ENGINE-R134.9); absent for every other plan, whose
    /// bytes stay unchanged.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub skill_trees: BoundedVec<
        medulla_decision_statistical_types::decision::task_plan::skill_tree::TaskSkillTree,
        MAX_PLAN_STEPS,
    >,
    /// The weighted critical chain, present when the tasks carry durations and
    /// priority weights (R134.15). The plan digest covers it when present.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub critical_chain: Option<CriticalChain>,
    /// The horizon partition (R134.11), present on a served plan. A plan within
    /// the horizon limit has one horizon. The plan digest covers it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub horizons: Option<horizon::HorizonPartition>,
    /// The rank each step starts by, present on a served plan
    /// (MEDULLA-DECISION-ENGINE-R134.111.23). A runner that takes the ready step with the
    /// lowest rank whenever a place is free starts them the longest way first. The plan digest
    /// covers it, so a run that goes on from a checkpoint keeps the order.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub start_order: Option<StartOrder>,
    /// The reasoning setting of each step that states a wish
    /// (MEDULLA-DECISION-ENGINE-R134.111.25). The plan digest covers it.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub reasoning: BoundedVec<StepSetting, MAX_PLAN_STEPS>,
    /// The trajectory decision the request asked for, when it asked for one
    /// (MEDULLA-DECISION-ENGINE-R140.104). It is not part of the plan digest:
    /// the executable body is the same with or without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub trajectory: Option<trajectory::TrajectoryDecision>,
    /// The run context of the requirement row the question named, sealed as the body of the
    /// record (MEDULLA-SDLC-R015.3). Its digest is the `task_context.digest` premise. It is
    /// not part of the plan digest: the executable body is the same with or without it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context:
        Option<medulla_decision_statistical_types::decision::task_plan::context::TaskContext>,
}

/// The policy digest includes every bound and ordering rule.
pub fn task_plan_policy_digest(limits: &PlanLimits) -> String {
    digest_text(
        "eg/task-plan-policy/v1",
        &(
            TASK_PLAN_POLICY_REVISION,
            limits,
            (
                MAX_BINDINGS_PER_CALL,
                MAX_CALL_ARGUMENT_BYTES,
                MAX_BINDING_PATH_SEGMENTS,
                MAX_BINDING_PATH_BYTES,
            ),
            "lexical_ready_ids;sorted_dependencies;single_output_sink;no_retries;\
             canonical_calls;direct_dependency_bindings;no_inferred_edges;\
             aggregation_on_output_only;reducer_iff_reduce;explicit_assignee",
        ),
    )
}

/// A `task_plan` request carries zero or more than one proposer parameter
/// (MEDULLA-DECISION-ENGINE-R134.5).
pub const PLAN_PARAMETER_CONFLICT: &str = "PLAN_PARAMETER_CONFLICT";

/// A step names its agent by less than id, version and definition digest.
pub const PLAN_AGENT_INVALID: &str = "PLAN_AGENT_INVALID";

/// The `task_plan` family's refusal table (MEDULLA-DECISION-ENGINE-R134.6): every
/// code the planner and its proposers raise, upper snake on the wire.
pub const TASK_PLAN_REFUSALS: &[RefusalCode] = &[
    RefusalCode::new("EMPTY_PLAN"),
    RefusalCode::new("PLAN_BOUNDS"),
    RefusalCode::new("INVALID_TASK_ID"),
    RefusalCode::new("PLAN_TEXT_BOUNDS"),
    RefusalCode::new("DUPLICATE_DEPENDENCY"),
    RefusalCode::new("MISSING_DEPENDENCY"),
    RefusalCode::new("DUPLICATE_TASK_ID"),
    RefusalCode::new("PLAN_CYCLE"),
    RefusalCode::new("INVALID_OUTPUT_TASK"),
    RefusalCode::new("DISCONNECTED_OUTPUT"),
    RefusalCode::new("CALL_BOUNDS"),
    RefusalCode::new("CALL_INVALID"),
    RefusalCode::new("BINDING_BAD_PATH"),
    RefusalCode::new("BINDING_UNKNOWN_TASK"),
    RefusalCode::new("BINDING_CYCLE"),
    RefusalCode::new("BINDING_NOT_DEPENDENCY"),
    RefusalCode::new(FOREACH_WITHOUT_CALL),
    RefusalCode::new(FOREACH_SOURCE_INVALID),
    RefusalCode::new(FOREACH_BOUNDS),
    RefusalCode::new(ITEM_REF_OUTSIDE_FOREACH),
    RefusalCode::new(FOREACH_NESTED),
    RefusalCode::new(
        medulla_decision_statistical_types::decision::task_plan::skill_plan::NO_SKILL_FOR_SUBTASK,
    ),
    RefusalCode::new(NO_SPECIALIST_FOR_SUBTASK),
    RefusalCode::new(
        medulla_decision_statistical_types::decision::task_plan::skill_plan::EMPTY_SKILL_INDEX,
    ),
    RefusalCode::new(PLAN_AGGREGATION_NOT_OUTPUT),
    RefusalCode::new(PLAN_AGGREGATION_INVALID),
    RefusalCode::new(PLAN_PARAMETER_CONFLICT),
    RefusalCode::new(CRITICAL_PATH_WEIGHT_MISSING),
    RefusalCode::new(CRITICAL_PATH_INVALID_DURATION),
    RefusalCode::new(CRITICAL_PATH_OVERFLOW),
    RefusalCode::new(horizon::HORIZON_UNSPLITTABLE),
    RefusalCode::new(medulla_method_contract::plan_step::AGENT_UNKNOWN),
    RefusalCode::new(medulla_method_contract::plan_step::AGENT_AMBIGUOUS),
    RefusalCode::new(medulla_method_contract::plan_step::AGENT_DIGEST_CHANGED),
    RefusalCode::new(medulla_method_contract::plan_step::AGENT_TAKES_NO_NEW_WORK),
    RefusalCode::new(PLAN_AGENT_INVALID),
    RefusalCode::new(NO_AGENT_FOR_STEP),
    RefusalCode::new(AGENT_TIE),
    RefusalCode::new(EMPTY_AGENT_INDEX),
    RefusalCode::new(workflow::NO_WORKFLOW_FOR_QUESTION),
    RefusalCode::new(workflow::WORKFLOW_TIE),
    RefusalCode::new(workflow::WORKFLOW_NOT_ACTIVE),
    RefusalCode::new(workflow::WORKFLOW_NOT_STARTABLE),
];

fn error(code: &str, detail: impl std::fmt::Display) -> String {
    format!("{code}: {detail}")
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_.:-".contains(&b))
}

fn validate_plan_bounds(proposal: &TaskPlanProposal, limits: &PlanLimits) -> Result<(), String> {
    if proposal.tasks.is_empty() {
        return Err(error("EMPTY_PLAN", "at least one task is required"));
    }
    if proposal.max_steps == 0
        || proposal.max_steps > limits.max_tasks
        || proposal.tasks.len() > usize::from(proposal.max_steps)
    {
        return Err(error(
            "PLAN_BOUNDS",
            format!(
                "{} tasks with max_steps {}; the policy allows {} (task_plan.max_tasks)",
                proposal.tasks.len(),
                proposal.max_steps,
                limits.max_tasks
            ),
        ));
    }
    if proposal.max_concurrency == 0
        || proposal.max_concurrency > limits.max_concurrency.min(proposal.max_steps)
    {
        return Err(error(
            "PLAN_BOUNDS",
            format!(
                "max_concurrency {} with max_steps {}; the policy allows {} \
                 (task_plan.max_concurrency)",
                proposal.max_concurrency, proposal.max_steps, limits.max_concurrency
            ),
        ));
    }
    Ok(())
}

/// The refusal of a text that is empty or larger than the policy allows.
fn text_bounds(task: &TaskPlanTask, limits: &PlanLimits) -> String {
    error(
        "PLAN_TEXT_BOUNDS",
        format!(
            "{}: a prompt holds 1 to {} bytes (task_plan.max_prompt_bytes) and a plan {} \
             (task_plan.max_total_prompt_bytes)",
            task.task_id, limits.max_prompt_bytes, limits.max_total_prompt_bytes
        ),
    )
}

fn canonical_task(
    task: &TaskPlanTask,
    bytes: &mut usize,
    limits: &PlanLimits,
) -> Result<TaskPlanTask, String> {
    if !valid_id(&task.task_id) {
        return Err(error("INVALID_TASK_ID", &task.task_id));
    }
    let total = limits.max_total_prompt_bytes as usize;
    *bytes += task.prompt.len();
    if task.prompt.trim().is_empty()
        || task.prompt.len() > limits.max_prompt_bytes as usize
        || *bytes > total
    {
        return Err(text_bounds(task, limits));
    }
    control::check_kind(task)?;
    call::check_foreach_has_call(task)?;
    if (task.reasoning.is_some() || task.agent.is_some())
        && (task.call.is_some() || control::control_fact(task).is_some())
    {
        return Err(error(
            STEP_KIND_CONFLICT,
            format!(
                "{}: no model runs this step, so it has no agent and no reasoning",
                task.task_id
            ),
        ));
    }
    if task
        .agent
        .as_ref()
        .is_some_and(|agent| !agent.is_complete())
    {
        return Err(error(
            PLAN_AGENT_INVALID,
            format!(
                "{}: an agent is named by its id, its version and its definition digest",
                task.task_id
            ),
        ));
    }
    if let Some(reasoning) = &task.reasoning {
        reasoning.wish.validate()?;
    }
    let mut canonical = task.clone();
    control::canonicalize(task, &mut canonical)?;
    canonical.foreach = call::canonical_foreach(task)?;
    if let Some(raw) = &task.call {
        let (call, _, call_bytes) =
            call::canonical_call(&task.task_id, raw, task.foreach.is_some())?;
        *bytes += call_bytes;
        if *bytes > total {
            return Err(text_bounds(task, limits));
        }
        canonical.call = Some(call);
    }
    let mut deps = task.depends_on.as_slice().to_vec();
    deps.sort();
    if deps.windows(2).any(|pair| pair[0] == pair[1]) {
        return Err(error("DUPLICATE_DEPENDENCY", &task.task_id));
    }
    canonical.depends_on = BoundedVec::new(deps).expect("same bounded length");
    Ok(canonical)
}

fn validate_dependencies(tasks: &BTreeMap<String, TaskPlanTask>) -> Result<(), String> {
    for task in tasks.values() {
        for dependency in task.depends_on.iter() {
            if !tasks.contains_key(dependency) {
                return Err(error("MISSING_DEPENDENCY", dependency));
            }
        }
    }
    Ok(())
}

fn index(
    proposal: &TaskPlanProposal,
    limits: &PlanLimits,
) -> Result<BTreeMap<String, TaskPlanTask>, String> {
    validate_plan_bounds(proposal, limits)?;
    let mut tasks = BTreeMap::new();
    let mut bytes = 0usize;
    for task in proposal.tasks.iter() {
        let canonical = canonical_task(task, &mut bytes, limits)?;
        if tasks.insert(task.task_id.clone(), canonical).is_some() {
            return Err(error("DUPLICATE_TASK_ID", &task.task_id));
        }
    }
    validate_dependencies(&tasks)?;
    Ok(tasks)
}

fn ordered(tasks: &BTreeMap<String, TaskPlanTask>) -> Result<Vec<TaskPlanTask>, String> {
    let mut open: BTreeMap<&str, usize> = BTreeMap::new();
    let mut dependents: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for (id, task) in tasks {
        open.insert(id, task.depends_on.len());
        for dependency in task.depends_on.iter() {
            dependents.entry(dependency).or_default().push(id);
        }
    }
    let mut ready: BTreeSet<&str> = open
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(id, _)| *id)
        .collect();
    let mut output = Vec::with_capacity(tasks.len());
    while let Some(id) = ready.pop_first() {
        output.push(tasks[id].clone());
        for waiting in dependents.remove(id).unwrap_or_default() {
            let count = open.get_mut(waiting).expect("a dependent is a task");
            *count -= 1;
            if *count == 0 {
                ready.insert(waiting);
            }
        }
    }
    if output.len() < tasks.len() {
        return Err(error("PLAN_CYCLE", "dependency graph is cyclic"));
    }
    Ok(output)
}

fn check_final_artifact(decl: &FinalArtifactDecl) -> Result<(), String> {
    if decl.schema_version == 0 || decl.kind.trim().is_empty() || decl.schema_id.trim().is_empty() {
        return Err(error(
            "invalid_final_artifact",
            "schema_version must be positive and schema_id and kind must be non-empty",
        ));
    }
    Ok(())
}

fn check_output(tasks: &BTreeMap<String, TaskPlanTask>, output: &str) -> Result<(), String> {
    if !tasks.contains_key(output) {
        return Err(error("INVALID_OUTPUT_TASK", output));
    }
    let mut covered = BTreeSet::new();
    let mut pending = vec![output];
    while let Some(id) = pending.pop() {
        if covered.insert(id) {
            pending.extend(tasks[id].depends_on.iter().map(String::as_str));
        }
    }
    if covered.len() != tasks.len() {
        return Err(error(
            "DISCONNECTED_OUTPUT",
            "every task must feed the output sink",
        ));
    }
    Ok(())
}

/// Derive a bounded executable DAG from explicit caller claims. No model,
/// external service, mutable state or authorization mechanism is consulted.
pub fn plan_explicit_tasks(proposal: &TaskPlanProposal) -> Result<TaskPlan, String> {
    plan_tasks_within(proposal, &PlanLimits::default())
}

/// [`plan_explicit_tasks`] with the bounds of a decision policy.
pub fn plan_tasks_within(
    proposal: &TaskPlanProposal,
    limits: &PlanLimits,
) -> Result<TaskPlan, String> {
    limits.check()?;
    let tasks = index(proposal, limits)?;
    let canonical = ordered(&tasks)?;
    call::check_bindings(&tasks)?;
    call::check_foreach(&tasks, limits)?;
    control::check_control(&tasks)?;
    check_output(&tasks, &proposal.output_task_id)?;
    if let Some(decl) = &proposal.final_artifact {
        check_final_artifact(decl)?;
    }
    aggregation::check_aggregation(&tasks, &proposal.output_task_id)?;
    let mut plan = TaskPlan {
        total_tasks: canonical.len() as u16,
        tasks: BoundedVec::new(canonical).expect("validated task bound"),
        output_task_id: proposal.output_task_id.clone(),
        max_concurrency: proposal.max_concurrency,
        max_steps: proposal.max_steps,
        final_artifact: proposal.final_artifact.clone(),
        limits: Some(*limits),
        policy_revision: TASK_PLAN_POLICY_REVISION.to_string(),
        policy_digest: task_plan_policy_digest(limits),
        input_digest: digest_text("eg/task-plan-input/v1", proposal),
        plan_digest: String::new(),
        skill_trees: BoundedVec::default(),
        critical_chain: None,
        horizons: None,
        start_order: None,
        reasoning: BoundedVec::default(),
        agent_choices: BoundedVec::default(),
        trajectory: None,
        context: None,
    };
    plan.plan_digest = compute_plan_digest(&plan);
    Ok(plan)
}

/// The plan digest: the canonical body and policy, plus the critical chain when
/// the plan carries one (R134.15) and the final-artifact declaration when the plan
/// declares one (R134.101). A plan with a start order or a reasoning setting digests all of
/// them together (R134.111.23, R134.111.25); a plan without any of them digests as before.
pub fn compute_plan_digest(plan: &TaskPlan) -> String {
    let body = (
        &plan.tasks,
        &plan.output_task_id,
        plan.max_concurrency,
        plan.max_steps,
        plan.total_tasks,
        &plan.policy_revision,
        &plan.policy_digest,
    );
    if plan.start_order.is_some() || !plan.reasoning.is_empty() {
        digest_text(
            "eg/task-plan/v4",
            &(
                body,
                &plan.critical_chain,
                &plan.horizons,
                &plan.final_artifact,
                &plan.start_order,
                &plan.reasoning,
            ),
        )
    } else if let Some(decl) = &plan.final_artifact {
        digest_text(
            "eg/task-plan/v3",
            &(body, &plan.critical_chain, &plan.horizons, decl),
        )
    } else if plan.critical_chain.is_none() && plan.horizons.is_none() {
        digest_text("eg/task-plan/v1", &body)
    } else {
        digest_text(
            "eg/task-plan/v2",
            &(body, &plan.critical_chain, &plan.horizons),
        )
    }
}

/// The plan as `plan_explicit_tasks` derives it, without the engine-derived
/// critical chain, horizons, start order, reasoning settings and run context a served plan adds.
pub fn without_derived(plan: &TaskPlan) -> TaskPlan {
    let mut base = plan.clone();
    base.critical_chain = None;
    base.horizons = None;
    base.start_order = None;
    base.reasoning = BoundedVec::default();
    base.agent_choices = BoundedVec::default();
    base.context = None;
    base.plan_digest = compute_plan_digest(&base);
    base
}

/// The plan with the bounds of the engine default, for a comparison with a digest that was
/// compiled without a decision policy.
pub fn under_default_limits(plan: &TaskPlan) -> TaskPlan {
    let mut base = without_derived(plan);
    let limits = PlanLimits::default();
    base.limits = Some(limits);
    base.policy_digest = task_plan_policy_digest(&limits);
    base.plan_digest = compute_plan_digest(&base);
    base
}

/// The proposal of a plan: its tasks in their canonical order. A plan that the engine drew up from
/// it has this input digest, so a runner can bind the plan with nothing but the answer.
pub fn proposal_of_plan(plan: &TaskPlan) -> TaskPlanProposal {
    TaskPlanProposal {
        tasks: plan.tasks.clone(),
        output_task_id: plan.output_task_id.clone(),
        max_concurrency: plan.max_concurrency,
        max_steps: plan.max_steps,
        final_artifact: plan.final_artifact.clone(),
    }
}

/// The steps of a plan as the start order reads them.
pub fn ordered_steps(plan: &TaskPlan) -> Vec<OrderedStep> {
    plan.tasks
        .iter()
        .map(|task| OrderedStep {
            step_id: task.task_id.clone(),
            depends_on: task.depends_on.as_slice().to_vec(),
            duration_ms: task.duration_ms,
            priority_weight: task.priority_weight,
        })
        .collect()
}

/// Attach the start order and the reasoning settings, before the critical chain and the
/// horizons: those name the digest of the plan they were computed over, so a checkpoint of a
/// horizon is bound to the order and the settings too.
pub fn attach_run_settings(plan: &mut TaskPlan, reasoning: Vec<StepSetting>) -> Result<(), String> {
    plan.start_order = Some(start_order(&ordered_steps(plan)).map_err(
        |refused| match refused {
            OrderRefusal::ZeroDuration(step) => error(
                CRITICAL_PATH_INVALID_DURATION,
                format!("{step} has a zero duration"),
            ),
            other => error("PLAN_CYCLE", other),
        },
    )?);
    plan.reasoning = BoundedVec::new(reasoning).map_err(|detail| error("PLAN_BOUNDS", detail))?;
    plan.plan_digest = compute_plan_digest(plan);
    Ok(())
}

#[cfg(test)]
mod tests;
