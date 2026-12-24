//! A read that keeps the query policies of a graph (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! The session of such a read holds one relation: the table it names with the row filters applied
//! and every masked column replaced. The rows of the table, a view, a catalog and the other tables
//! are not in it, so no statement reaches them. The plan is judged once more before it runs.

use std::sync::Arc;

use datafusion::common::tree_node::TreeNodeRecursion;
use datafusion::common::TableReference;
use datafusion::datasource::{provider_as_source, ViewTable};
use datafusion::execution::context::SessionContext;
use datafusion::logical_expr::{Expr, LogicalPlan, LogicalPlanBuilder};
use datafusion::sql::parser::Statement as SessionStatement;
use datafusion::sql::sqlparser::ast::{Expr as SqlExpr, ExprWithAlias};
use medulla_graph_core::graph::GraphView;
use medulla_sql_lang::sql::governed_read::GovernedRead;
use medulla_sql_lang::sql::typed_result::TypedQueryResult;
use medulla_table_store::tables::TableStore;

use super::spill::{collect_default, CancellationToken};

/// Why the plan of a governed read is not run.
const UNGOVERNED: &str =
    "POLICY_REWRITE_UNSUPPORTED_QUERY: the plan of the statement does not keep the query policies";

/// Run `read` over `view` and the tables in `store`.
pub fn exec_governed_read(
    view: &GraphView,
    store: &TableStore,
    read: &GovernedRead,
    cancel: &CancellationToken,
) -> Result<TypedQueryResult, String> {
    let ctx = super::exec::governed_session(view, store)?;
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime build: {error}"))?;
    runtime.block_on(async {
        let plan = governed_plan(&ctx, read).await?;
        let schema = Arc::clone(plan.schema().inner());
        let frame = ctx.execute_logical_plan(plan).await.map_err(refused)?;
        let mut batches = collect_default(frame, cancel).await?;
        if batches.is_empty() {
            batches.push(arrow::record_batch::RecordBatch::new_empty(schema));
        }
        super::exec::batches_to_typed(&batches)
    })
}

fn refused(error: datafusion::error::DataFusionError) -> String {
    format!("sql: {error}")
}

/// The plan of `read`, with the relation it reads as the only one `ctx` holds.
async fn governed_plan(ctx: &SessionContext, read: &GovernedRead) -> Result<LogicalPlan, String> {
    let relation = relation(ctx, read).await?;
    let names = ctx
        .catalog("datafusion")
        .and_then(|catalog| catalog.schema("public"))
        .map(|schema| schema.table_names())
        .unwrap_or_default();
    for name in names {
        ctx.deregister_table(TableReference::bare(name))
            .map_err(refused)?;
    }
    let held = Arc::new(ViewTable::new(relation.clone(), None));
    ctx.register_table(TableReference::bare(read.table.as_str()), held)
        .map_err(refused)?;
    let statement = SessionStatement::Statement(Box::new(read.statement.clone()));
    let plan = ctx
        .state()
        .statement_to_plan(statement)
        .await
        .map_err(refused)?;
    if reads_only(&plan, &relation).map_err(refused)? && masks_hold(&relation, read) {
        Ok(plan)
    } else {
        Err(UNGOVERNED.to_owned())
    }
}

/// The rows of the table of `read` that meet its row filters, with the values it may show.
async fn relation(ctx: &SessionContext, read: &GovernedRead) -> Result<LogicalPlan, String> {
    let table = TableReference::bare(read.table.as_str());
    let provider = ctx.table_provider(table.clone()).await.map_err(|_| {
        "POLICY_REWRITE_UNSUPPORTED_QUERY: it reads something other than a table of the graph"
            .to_owned()
    })?;
    let state = ctx.state();
    let mut plan =
        LogicalPlanBuilder::scan(table, provider_as_source(provider), None).map_err(refused)?;
    let schema = Arc::clone(plan.schema());
    let planned = |expr: &SqlExpr| {
        let expr = ExprWithAlias {
            expr: expr.clone(),
            alias: None,
        };
        state
            .create_logical_expr_from_sql_expr(expr, &schema)
            .map_err(refused)
    };
    for filter in &read.row_filters {
        plan = plan.filter(planned(filter)?).map_err(refused)?;
    }
    let values = read
        .values
        .iter()
        .map(|(name, value)| Ok(planned(value)?.alias(name)))
        .collect::<Result<Vec<Expr>, String>>()?;
    plan.project(values)
        .and_then(LogicalPlanBuilder::build)
        .map_err(refused)
}

/// Whether every table `plan` scans is scanned inside `relation`.
fn reads_only(
    plan: &LogicalPlan,
    relation: &LogicalPlan,
) -> Result<bool, datafusion::error::DataFusionError> {
    let mut kept = true;
    plan.apply_with_subqueries(|node| {
        if node == relation {
            return Ok(TreeNodeRecursion::Jump);
        }
        kept &= !matches!(node, LogicalPlan::TableScan(_));
        Ok(TreeNodeRecursion::Continue)
    })?;
    Ok(kept)
}

/// Whether `relation` is the values of `read` over all its row filters over one scan, and shows a
/// column as it is stored only where `read` does.
fn masks_hold(relation: &LogicalPlan, read: &GovernedRead) -> bool {
    let LogicalPlan::Projection(shown) = relation else {
        return false;
    };
    let mut filters = 0;
    let mut below = shown.input.as_ref();
    while let LogicalPlan::Filter(filter) = below {
        filters += 1;
        below = filter.input.as_ref();
    }
    let columns = shown.expr.len() == read.values.len()
        && shown
            .expr
            .iter()
            .zip(&read.values)
            .all(|(expr, (name, value))| {
                let plain = matches!(expr.clone().unalias(), Expr::Column(_));
                expr.schema_name().to_string() == *name
                    && plain == matches!(value, SqlExpr::Identifier(_))
            });
    columns && filters == read.row_filters.len() && matches!(below, LogicalPlan::TableScan(_))
}
