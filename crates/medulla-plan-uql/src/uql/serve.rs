//! Running a parsed UQL [`Statement`] (UQL-07/08/09): rows with named score channels,
//! `EXPLAIN` (canonical + optimized plan, per-stage estimated rows, incremental
//! maintainability) and `PROFILE` (execute, per-stage actual rows and time).
//!
//! The executor is unchanged: a plan without `RETURN` runs through [`crate::execute`]
//! exactly as `UnifiedQuery` does. A plan WITH `RETURN` (or under `PROFILE`) runs the
//! optimized plan stage by stage through the same `apply` dispatch, recording after each
//! scoring stage its score under the stage's channel ([`OpKind::score_channel`]), plus the
//! exact value channels a stage carries (`TSSCAN`'s `v0..vk`, `DERIVE` aliases, EH-521) —
//! so the channels are a side table keyed by row id and the `RowSet` currency itself is
//! untouched. Channel values are `f64` on the wire; a score channel is its `f32` widened.
//! Deterministic: the side table is ordered, the stage order is the optimizer's.
//!
//! `LET … FROM/JOIN` programs get the same three modes node by node ([`dag`], EH-449), and
//! `WITH PROOF` / `WITH KNOWLEDGE` annotate the finished rows from the same snapshot
//! ([`annotate`], EH-448/EH-450).

use std::collections::BTreeMap;
use std::time::Instant;

use medulla_query_types::wire::{
    op_kind, uql_modality, Op, Plan, UqlResult, UqlRow, UqlStageReport,
};

use medulla_uql::{Body, Mode, Statement};

mod annotate;
mod dag;
mod proof;
use medulla_exec::cost::{Cardinality, ModalityCardinality, PlanStats};
use medulla_exec::exec::{apply, apply_with_channels, plan_optimize, StageChannels};
use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::rowset::{RowSet, StageInput};

// UQL-12, read-only by construction: the op dispatch every stage runs through takes the
// snapshot context by SHARED reference and returns a new RowSet — it has no path to a
// graph write. (The capability policy side is `medulla-capabilities`' `uql_surfaces_are_read_only`.)
const _READ_ONLY_DISPATCH: for<'a> fn(&Op, StageInput, &PlanCtx<'a>) -> Result<RowSet, String> =
    apply;

/// Row id → channel → value.
type ChannelTable = BTreeMap<String, BTreeMap<String, f64>>;

/// Every op of a statement, for the server's leg binding (text/spatial/foreign/tsdb
/// indexes are bound when ANY stage needs them, whatever the body shape).
pub fn binding_plan(stmt: &Statement) -> Plan {
    match &stmt.body {
        Body::Pipeline(plan) => plan.clone(),
        Body::Dag(nodes) => Plan::new(nodes.iter().map(|n| n.op.clone()).collect()),
    }
}

/// Run `stmt` over `ctx`.
pub fn run_statement(stmt: &Statement, ctx: &PlanCtx) -> Result<UqlResult, String> {
    #[cfg(feature = "federation")]
    apply_federation_budget(stmt, ctx)?;
    let warnings: Vec<String> = stmt
        .warnings
        .iter()
        .map(|w| format!("{}: {}", w.code.as_str(), w.msg))
        .collect();
    check_policies(stmt, ctx)?;
    let mut result = match (&stmt.body, stmt.mode) {
        (Body::Pipeline(plan), Mode::Run) => run(plan, ctx, warnings),
        (Body::Pipeline(plan), Mode::Explain) => explain(plan, ctx, warnings),
        (Body::Pipeline(plan), Mode::Profile) => profile(plan, ctx, warnings),
        (Body::Dag(nodes), Mode::Run) => dag::run(nodes, ctx, warnings),
        (Body::Dag(nodes), Mode::Explain) => dag::explain(nodes, ctx, warnings),
        (Body::Dag(nodes), Mode::Profile) => dag::profile(nodes, ctx, warnings),
    }?;
    #[cfg(feature = "federation")]
    attach_federation_report(&mut result, stmt, ctx);
    annotate::annotate(&mut result, stmt, ctx)?;
    Ok(result)
}

/// MEDULLA-FEDERATED-QUERY-R706.13: only the plain run of one pipeline applies the policies of the
/// graph; a statement that runs its stages one by one, or reads knowledge beside its rows, refuses.
fn check_policies(stmt: &Statement, ctx: &PlanCtx) -> Result<(), String> {
    let principal = ctx.principal.map_or("", |principal| principal.0);
    let bound = binds(ctx);
    if let (Some(set), Body::Pipeline(plan), Mode::Explain) = (ctx.policies, &stmt.body, stmt.mode)
    {
        // A plan its run refuses is not explained either.
        set.check_plan(plan, principal)?;
    }
    let plain = match (&stmt.body, stmt.mode) {
        (Body::Pipeline(_), Mode::Explain) => true,
        (Body::Pipeline(plan), Mode::Run) => {
            returned_channels(&plan.ops).is_empty()
                && !groups(&plan.ops)
                && !has_risk_history(&plan.ops)
                && !stmt.annotations.any()
        }
        _ => false,
    };
    if bound && !plain {
        return Err(format!(
            "{}: the statement does not apply the policies of the graph",
            medulla_exec_incremental::policy_doors::UNSUPPORTED
        ));
    }
    Ok(())
}

/// Whether a query policy of the graph binds the caller.
fn binds(ctx: &PlanCtx) -> bool {
    let principal = ctx.principal.map_or("", |principal| principal.0);
    ctx.policies.is_some_and(|set| set.binds(principal))
}

#[cfg(feature = "federation")]
fn apply_federation_budget(stmt: &Statement, ctx: &PlanCtx) -> Result<(), String> {
    if let Some(budget) = stmt.federation_budget {
        let bound = ctx
            .federation
            .is_some_and(|foreign| foreign.narrow_budget(budget));
        if !bound {
            return Err(
                "FEDERATION_BUDGET_HINT_REQUIRES_SESSION: bind a per-query federation session"
                    .to_string(),
            );
        }
    }
    Ok(())
}

/// The existing UQL stage report is the wire surface for remote/local sections.
/// EXPLAIN is plan-only; PROFILE adds actual fragments from the same request session.
#[cfg(feature = "federation")]
pub(crate) fn attach_federation_report(result: &mut UqlResult, stmt: &Statement, ctx: &PlanCtx) {
    use medulla_federation::federation_opt::explain_source;

    fn remote_ops(ops: &[Op], reports: &mut Vec<UqlStageReport>) {
        for op in ops {
            if let Some(source) = explain_source(op) {
                reports.push(UqlStageReport::planned(
                    format!("REMOTE {source} strategy=planned estimate=pending"),
                    medulla_query_types::wire::UqlModality::Foreign,
                    0.0,
                ));
            }
            #[cfg(feature = "text")]
            if let Op::FuseRrf { branches, .. } = op {
                for branch in branches {
                    remote_ops(branch, reports);
                }
            }
        }
    }

    let ops = binding_plan(stmt).ops;
    let mut planned = Vec::new();
    remote_ops(&ops, &mut planned);
    if planned.is_empty() {
        return;
    }
    match result {
        UqlResult::Explain {
            stages,
            plan_node_count,
            ..
        } => {
            stages.push(UqlStageReport::planned(
                "LOCAL evaluation (per-stage reports above)".into(),
                medulla_query_types::wire::UqlModality::Graph,
                0.0,
            ));
            stages.extend(planned);
            // MEDULLA-FEDERATED-QUERY-R720.6: the node count is the number of stages reported.
            *plan_node_count = u32::try_from(stages.len()).unwrap_or(u32::MAX);
        }
        UqlResult::Profile { stages, .. } => {
            stages.push(UqlStageReport::planned(
                "LOCAL evaluation (per-stage reports above)".into(),
                medulla_query_types::wire::UqlModality::Graph,
                0.0,
            ));
            if let Some(foreign) = ctx.federation {
                stages.extend(foreign.fragment_reports().into_iter().map(|fragment| {
                    UqlStageReport::profiled(
                        fragment.label,
                        medulla_query_types::wire::UqlModality::Foreign,
                        fragment.estimated_rows,
                        fragment.rows,
                        fragment.micros,
                    )
                }));
            }
        }
        UqlResult::Rows { .. } => {}
    }
}

/// The channels the LAST `RETURN` names (empty without one).
fn returned_channels(ops: &[Op]) -> Vec<String> {
    ops.iter()
        .rev()
        .find_map(|op| {
            if let Op::Project { channels } = op {
                Some(channels.clone())
            } else {
                None
            }
        })
        .unwrap_or_default()
}

fn rows_of(rows: &RowSet, columns: &[String], table: &ChannelTable) -> Vec<UqlRow> {
    rows.rows()
        .iter()
        .map(|r| UqlRow {
            id: r.id.clone(),
            score: r.score,
            channels: row_channels(&r.id, columns, table),
            knowledge: None,
            proof: None,
            provenance: rows.row_texts(&r.id),
        })
        .collect()
}

/// Microseconds since `started`, saturating.
fn micros_since(started: Instant) -> u64 {
    u64::try_from(started.elapsed().as_micros()).unwrap_or(u64::MAX)
}

/// One row's value for each requested channel (`None` where no stage wrote it).
fn row_channels(id: &str, columns: &[String], table: &ChannelTable) -> Vec<Option<f64>> {
    let row = table.get(id);
    columns
        .iter()
        .map(|c| row.and_then(|m| m.get(c.as_str()).copied()))
        .collect()
}

/// Whether a `PROPAGATE` stage carries `RISK HISTORY` (MEDULLA-FEDERATED-QUERY-R032.100).
fn has_risk_history(ops: &[Op]) -> bool {
    ops.iter().any(|op| {
        matches!(
            op,
            Op::Propagate {
                risk_history: Some(_),
                ..
            }
        )
    })
}

/// The statement's warnings followed by the ones its stages raised.
fn merged(mut warnings: Vec<String>, stage_warnings: Vec<String>) -> Vec<String> {
    warnings.extend(stage_warnings);
    warnings
}

/// Whether the plan aggregates with a `GROUP` stage (MEDULLA-FEDERATED-QUERY-R733).
fn groups(ops: &[Op]) -> bool {
    ops.iter().any(|op| matches!(op, Op::Group { .. }))
}

fn run(plan: &Plan, ctx: &PlanCtx, warnings: Vec<String>) -> Result<UqlResult, String> {
    let columns = returned_channels(&plan.ops);
    if columns.is_empty() && groups(&plan.ops) {
        // A GROUP answer with no RETURN returns its own numeric columns (the aggregates)
        // in column order; the keys are the row id and the row's text columns.
        let traced = traced(plan, ctx)?;
        let columns = traced.rows.numeric_columns();
        return Ok(UqlResult::Rows {
            rows: rows_of(&traced.rows, &columns, &traced.table),
            columns,
            warnings: merged(warnings, traced.warnings),
            snapshot_revision: 0,
            knowledge_revision: 0,
            source_coverage: Vec::new(),
            historical_risk: traced.risks,
            cost: None,
        });
    }
    if columns.is_empty() && !has_risk_history(&plan.ops) {
        let rows = medulla_exec::exec::execute(plan, ctx)?;
        // A no-`RETURN` answer carries the numeric columns the stages wrote
        // (MEDULLA-FEDERATED-QUERY-R737, amendment 2026-12-14): the GROUP
        // answer's shape on the fast path — the typed channel's numeric cells,
        // read straight off the RowSet. A plan whose stages wrote no numeric
        // column still answers with no channels.
        let columns = rows.numeric_columns();
        let table = rows.numeric_values();
        return Ok(UqlResult::Rows {
            rows: rows_of(&rows, &columns, &table),
            columns,
            warnings,
            snapshot_revision: 0,
            knowledge_revision: 0,
            source_coverage: Vec::new(),
            historical_risk: Vec::new(),
            cost: None,
        });
    }
    let traced = traced(plan, ctx)?;
    Ok(UqlResult::Rows {
        rows: rows_of(&traced.rows, &columns, &traced.table),
        columns,
        warnings: merged(warnings, traced.warnings),
        snapshot_revision: 0,
        knowledge_revision: 0,
        source_coverage: Vec::new(),
        historical_risk: traced.risks,
        cost: None,
    })
}

/// A stage-by-stage run of the optimized plan.
struct Traced {
    rows: RowSet,
    table: ChannelTable,
    /// (stage, rows out, micros) per stage.
    stages: Vec<(Op, u64, u64)>,
    /// The `RISK HISTORY` reports of the plan's `PROPAGATE` stages, one per seed row.
    risks: Vec<medulla_query_types::impact_risk::HistoricalRisk>,
    /// The warnings those stages raised (`HISTORY_MALFORMED`).
    warnings: Vec<String>,
}

fn traced(plan: &Plan, ctx: &PlanCtx) -> Result<Traced, String> {
    let optimized = plan_optimize(plan.clone(), ctx);
    let mut cur = StageInput::NoneYet;
    let mut table = ChannelTable::new();
    let mut stages = Vec::with_capacity(optimized.ops.len());
    let mut risks = Vec::new();
    let mut warnings = Vec::new();
    for op in &optimized.ops {
        let started = Instant::now();
        let none = RowSet::new();
        let given = match &cur {
            StageInput::NoneYet => &none,
            StageInput::Rows(rows) => rows,
        };
        if let Some((stage_risks, stage_warnings)) =
            medulla_exec::exec::propagate_history::stage_report(op, given, ctx)?
        {
            risks.extend(stage_risks);
            warnings.extend(stage_warnings);
        }
        let (next, extra) = apply_with_channels(op, cur, ctx)?;
        let micros = micros_since(started);
        record_channel(op, &next, &extra, &mut table);
        stages.push((op.clone(), next.len() as u64, micros));
        cur = StageInput::Rows(next);
    }
    let cur = cur.into_rows();
    ctx.budget.check_result(cur.len())?;
    Ok(Traced {
        rows: cur,
        table,
        stages,
        risks,
        warnings,
    })
}

/// Record a stage's per-row value channels (EH-521/522), its score under its
/// channel, and its secondary channels (EH-523/525).
fn record_channel(op: &Op, rows: &RowSet, extra: &StageChannels, table: &mut ChannelTable) {
    // Every numeric cell of the one typed tabular channel (MEDULLA-FEDERATED-QUERY-R737):
    // float value channels and the int counts a GROUP writes.
    for (id, values) in rows.numeric_values() {
        let row = table.entry(id.clone()).or_default();
        row.extend(values.iter().map(|(name, &v)| (name.clone(), v)));
    }
    if let Some(channel) = op_kind(op).score_channel() {
        let scored = rows
            .rows()
            .iter()
            .filter_map(|r| Some((r.id.clone(), r.score?)));
        record(table, channel, scored);
    }
    for &(channel, ref values) in extra {
        record(table, channel, values.iter().cloned());
    }
}

fn record(table: &mut ChannelTable, channel: &str, values: impl Iterator<Item = (String, f32)>) {
    for (id, value) in values {
        table
            .entry(id)
            .or_default()
            .insert(channel.to_string(), f64::from(value));
    }
}

/// Per-stage estimated output rows under the cost model's catalog.
fn estimates(ops: &[Op], ctx: &PlanCtx) -> Vec<f64> {
    let model = ModalityCardinality::new(PlanStats::collect(ctx));
    let mut card = 0.0;
    ops.iter()
        .map(|op| {
            card = model.rows_out(op, card, ctx);
            card
        })
        .collect()
}

fn stage_text(op: &Op) -> String {
    medulla_query_types::wire::uql_op(op).unwrap_or_else(|e| format!("<unprintable: {e}>"))
}

/// What a plan is explained without while a query policy binds the caller: the statistics of the
/// graph count the rows and values the policy holds back, and the optimizer orders by them
/// (MEDULLA-FEDERATED-QUERY-R706.13).
const ESTIMATES_WITHHELD: &str =
    "POLICY_ESTIMATES_WITHHELD: a query policy of the graph binds the \
                                  caller; the plan stands as written, without estimates";

fn explain(plan: &Plan, ctx: &PlanCtx, mut warnings: Vec<String>) -> Result<UqlResult, String> {
    let withheld = binds(ctx);
    let (optimized, estimated) = if withheld {
        warnings.push(ESTIMATES_WITHHELD.to_string());
        (plan.clone(), vec![0.0; plan.ops.len()])
    } else {
        let optimized = plan_optimize(plan.clone(), ctx);
        let estimated = estimates(&optimized.ops, ctx);
        (optimized, estimated)
    };
    let stages = optimized
        .ops
        .iter()
        .zip(estimated)
        .map(|(op, estimated_rows)| {
            UqlStageReport::planned(stage_text(op), uql_modality(op), estimated_rows)
        })
        .collect();
    let (incremental, incremental_note) =
        match medulla_exec_incremental::incremental::Circuit::compile(plan) {
            Ok(_) => (true, String::new()),
            Err(why) => (false, why.to_string()),
        };
    // MEDULLA-FEDERATED-QUERY-R091.5: the kept plans of the foreign sources the plan reads.
    #[cfg(feature = "federation")]
    let foreign = ctx.federation.filter(|_| !withheld);
    #[cfg(feature = "federation")]
    let kept_plans = foreign
        .map(|foreign| foreign.kept_plans(&optimized.ops))
        .unwrap_or_default();
    #[cfg(not(feature = "federation"))]
    let kept_plans = Vec::new();
    // MEDULLA-CQ-ORCH-R011.3: with no kept plan, the baseline plan in force.
    #[cfg(feature = "federation")]
    let baseline_digest = if kept_plans.is_empty() {
        foreign.and_then(|foreign| foreign.baseline_digest(&optimized.ops))
    } else {
        None
    };
    #[cfg(not(feature = "federation"))]
    let baseline_digest: Option<String> = None;
    Ok(UqlResult::Explain {
        plan_digest: None,
        query_digest: None,
        canonical: plan.to_uql().map_err(|e| e.to_string())?,
        optimized: optimized.to_uql().map_err(|e| e.to_string())?,
        stages,
        incremental,
        incremental_note,
        warnings,
        plan_node_count: u32::try_from(optimized.ops.len()).unwrap_or(u32::MAX),
        // A linear pipeline is a chain: its last stage is the one root.
        plan_root_count: u32::from(!optimized.ops.is_empty()),
        plan_id_count: 0,
        plan_scope_tenant: plan.scope.as_ref().map(|scope| scope.tenant.clone()),
        plan_scope_predicates: plan_scope_predicates(plan),
        // MEDULLA-FEDERATED-QUERY-R706.5: the records of the one rewrite `execute` runs.
        applied_policies: medulla_exec::exec::mask_plan(plan, ctx).1,
        kept_plans,
        baseline_digest,
    })
}

/// MEDULLA-FEDERATED-QUERY-R078.5: the scope predicates the executed plan carries,
/// for `EXPLAIN` and the `PROFILE` trace; empty for a plan without a scope.
fn plan_scope_predicates(plan: &Plan) -> Vec<String> {
    plan.scope
        .as_ref()
        .map(medulla_query_types::wire::PlanScope::predicate_texts)
        .unwrap_or_default()
}

fn profile(plan: &Plan, ctx: &PlanCtx, warnings: Vec<String>) -> Result<UqlResult, String> {
    let traced = traced(plan, ctx)?;
    let ops: Vec<Op> = traced.stages.iter().map(|(op, _, _)| op.clone()).collect();
    let stages = traced
        .stages
        .iter()
        .zip(estimates(&ops, ctx))
        .map(|((op, rows, micros), estimated_rows)| {
            UqlStageReport::profiled(
                stage_text(op),
                uql_modality(op),
                estimated_rows,
                *rows,
                *micros,
            )
        })
        .collect();
    let columns = returned_channels(&plan.ops);
    Ok(UqlResult::Profile {
        rows: rows_of(&traced.rows, &columns, &traced.table),
        columns,
        stages,
        warnings: merged(warnings, traced.warnings),
        snapshot_revision: 0,
        knowledge_revision: 0,
        plan_scope_tenant: plan.scope.as_ref().map(|scope| scope.tenant.clone()),
        plan_scope_predicates: plan_scope_predicates(plan),
    })
}
