//! `LET … FROM/JOIN` programs under every mode (EH-449): rows with `RETURN` channels,
//! `EXPLAIN` and `PROFILE`, node by node.
//!
//! A program runs through [`medulla_exec::dag_exec::execute_dag`] exactly as written — there is
//! no DAG cost reordering — so `EXPLAIN` reports the program itself as both the canonical
//! and the optimized plan, with one stage per node (`#id <- #parents clause`). A node's
//! estimate is the cost model's output for its op given its input estimate: nothing for a
//! source, the parent's for one input, the smallest parent's for a `JOIN` (an
//! intersection never exceeds it). `PROFILE` and `RETURN` trace the run through
//! `execute_dag_with`'s per-node hook, which applies the same op dispatch under the
//! node's own scoped context (the same per-node as-of window the run path applies —
//! MEDULLA-DURABLE-KERNEL-R079) and records each
//! node's rows, time and score channel; nodes run in the DAG's topological order, so when
//! two branches score the same channel for a row the later node's value is the one kept.

use std::time::Instant;

use medulla_query_types::wire::{uql_modality, Op, UqlResult, UqlStageReport};

use super::{micros_since, record_channel, returned_channels, rows_of, stage_text, ChannelTable};
use medulla_exec::cost::{Cardinality, ModalityCardinality, PlanStats};
use medulla_exec::exec::apply_with_channels;
use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::rowset::RowSet;
use medulla_uql::DagNode;

/// Why a program's `EXPLAIN` reports `incremental: false`.
const DAG_NOTE: &str = "a LET … FROM/JOIN program runs node by node as written (no cost \
                        reordering) and is not incrementally maintained; EXPLAIN a binding \
                        as a pipeline to see either";

/// A program's rows: plain execution, or a traced run when it `RETURN`s channels.
pub(super) fn run(
    nodes: &[DagNode],
    ctx: &PlanCtx,
    warnings: Vec<String>,
) -> Result<UqlResult, String> {
    let columns = returned_channels(&node_ops(nodes));
    let (rows, table, columns) = if columns.is_empty() {
        let rows = medulla_exec::dag_exec::execute_dag(&medulla_uql::to_plan_dag(nodes), ctx)?;
        ctx.budget.check_result(rows.len())?;
        // A no-`RETURN` answer carries the numeric columns the stages wrote
        // (MEDULLA-FEDERATED-QUERY-R737, amendment 2026-12-14) — the GROUP
        // answer's shape, read straight off the RowSet. A plan whose stages
        // wrote no numeric column still answers with no channels.
        let columns = rows.numeric_columns();
        let table = rows.numeric_values();
        (rows, table, columns)
    } else {
        let trace = traced(nodes, ctx)?;
        (trace.rows, trace.table, columns)
    };
    Ok(UqlResult::Rows {
        rows: rows_of(&rows, &columns, &table),
        columns,
        warnings,
        snapshot_revision: 0,
        knowledge_revision: 0,
        source_coverage: Vec::new(),
        historical_risk: Vec::new(),
        cost: None,
    })
}

/// The program, its per-node estimates, and why it is not incrementally maintained.
pub(super) fn explain(
    nodes: &[DagNode],
    ctx: &PlanCtx,
    warnings: Vec<String>,
) -> Result<UqlResult, String> {
    let program = medulla_uql::print::dag_to_uql(nodes).map_err(|e| e.to_string())?;
    let stages = reports(nodes, ctx, None);
    Ok(UqlResult::Explain {
        plan_digest: None,
        query_digest: None,
        canonical: program.clone(),
        optimized: program,
        stages,
        incremental: false,
        incremental_note: DAG_NOTE.to_string(),
        warnings,
        plan_node_count: u32::try_from(nodes.len()).unwrap_or(u32::MAX),
        plan_root_count: root_count(nodes),
        plan_id_count: 0,
        plan_scope_tenant: None,
        plan_scope_predicates: Vec::new(),
        applied_policies: Vec::new(),
        kept_plans: Vec::new(),
        baseline_digest: None,
    })
}

/// How many nodes no other node consumes: the roots of the program's DAG.
fn root_count(nodes: &[DagNode]) -> u32 {
    let consumed: std::collections::BTreeSet<usize> = nodes
        .iter()
        .flat_map(|n| n.inputs.iter().copied())
        .collect();
    let roots = (0..nodes.len()).filter(|id| !consumed.contains(id)).count();
    u32::try_from(roots).unwrap_or(u32::MAX)
}

/// Execute, recording each node's actual rows and time beside its estimate.
pub(super) fn profile(
    nodes: &[DagNode],
    ctx: &PlanCtx,
    warnings: Vec<String>,
) -> Result<UqlResult, String> {
    let trace = traced(nodes, ctx)?;
    let columns = returned_channels(&node_ops(nodes));
    Ok(UqlResult::Profile {
        rows: rows_of(&trace.rows, &columns, &trace.table),
        columns,
        stages: reports(nodes, ctx, Some(&trace.stages)),
        warnings,
        snapshot_revision: 0,
        knowledge_revision: 0,
        plan_scope_tenant: None,
        plan_scope_predicates: Vec::new(),
    })
}

fn node_ops(nodes: &[DagNode]) -> Vec<Op> {
    nodes.iter().map(|n| n.op.clone()).collect()
}

/// One stage report per node; `actual` carries each node's (rows, micros) under PROFILE.
fn reports(nodes: &[DagNode], ctx: &PlanCtx, actual: Option<&[(u64, u64)]>) -> Vec<UqlStageReport> {
    nodes
        .iter()
        .enumerate()
        .zip(node_estimates(nodes, ctx))
        .map(|((id, node), estimated_rows)| {
            let measured = actual.and_then(|a| a.get(id)).copied();
            match measured {
                Some((rows, micros)) => UqlStageReport::profiled(
                    node_stage(id, node),
                    uql_modality(&node.op),
                    estimated_rows,
                    rows,
                    micros,
                ),
                None => UqlStageReport::planned(
                    node_stage(id, node),
                    uql_modality(&node.op),
                    estimated_rows,
                ),
            }
        })
        .collect()
}

/// `#id clause`, or `#id <- #p1,#p2 clause` for a node with inputs.
fn node_stage(id: usize, node: &DagNode) -> String {
    let clause = stage_text(&node.op);
    if node.inputs.is_empty() {
        return format!("#{id} {clause}");
    }
    let parents: Vec<String> = node.inputs.iter().map(|p| format!("#{p}")).collect();
    format!("#{id} <- {} {clause}", parents.join(","))
}

/// Estimated output rows per node (inputs precede their consumers in node order).
fn node_estimates(nodes: &[DagNode], ctx: &PlanCtx) -> Vec<f64> {
    let model = ModalityCardinality::new(PlanStats::collect(ctx));
    let mut out: Vec<f64> = Vec::with_capacity(nodes.len());
    for node in nodes {
        let input = node
            .inputs
            .iter()
            .filter_map(|&p| out.get(p).copied())
            .reduce(f64::min)
            .unwrap_or(0.0);
        out.push(model.rows_out(&node.op, input, ctx));
    }
    out
}

/// A node-by-node run of a program.
struct Trace {
    rows: RowSet,
    table: ChannelTable,
    /// (rows out, micros) per node id.
    stages: Vec<(u64, u64)>,
}

fn traced(nodes: &[DagNode], ctx: &PlanCtx) -> Result<Trace, String> {
    let dag = medulla_uql::to_plan_dag(nodes);
    let mut table = ChannelTable::new();
    let mut stages = vec![(0, 0); nodes.len()];
    let rows = medulla_exec::dag_exec::execute_dag_with(&dag, ctx, |id, node, input, node_ctx| {
        let started = Instant::now();
        let (out, extra) = apply_with_channels(&node.op, input.clone(), node_ctx)?;
        if let Some(slot) = stages.get_mut(id) {
            *slot = (out.len() as u64, micros_since(started));
        }
        record_channel(&node.op, &out, &extra, &mut table);
        Ok(Some(out))
    })?;
    ctx.budget.check_result(rows.len())?;
    Ok(Trace {
        rows,
        table,
        stages,
    })
}
