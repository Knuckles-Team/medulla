//! A read that keeps the query policies of a graph (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! The session of such a read holds one relation, and the relation holds only what the caller may
//! see: the rows that meet the row filters, the columns the statement names, and the masked value
//! where a mask covers one. It is made here, row by row, before anything is planned. So no operator
//! of the plan meets a hidden row or value, and neither an error nor the name or the type of a
//! column tells of one.

use std::sync::Arc;

use arrow::array::{Array, ArrayRef, BooleanArray, StringArray};
use arrow::compute::filter_record_batch;
use arrow::datatypes::{DataType, Field, Schema, SchemaRef};
use arrow::record_batch::RecordBatch;
use datafusion::catalog::TableProvider;
use datafusion::common::tree_node::TreeNodeRecursion;
use datafusion::common::TableReference;
use datafusion::datasource::MemTable;
use datafusion::error::DataFusionError;
use datafusion::execution::context::SessionContext;
use datafusion::logical_expr::LogicalPlan;
use datafusion::sql::parser::Statement as SessionStatement;
use futures_util::StreamExt;
use medulla_graph_core::graph::GraphView;
use medulla_sql_lang::sql::governed_read::{ColumnMask, GovernedRead};
use medulla_sql_lang::sql::typed_result::TypedQueryResult;
use medulla_table_store::tables::TableStore;
use serde_json::Value;

use super::exec::{batches_to_typed, cell_to_json};
use super::providers::{infer_kept_nodes, EdgesTableProvider};
use super::spill::{collect_default, CancellationToken};

/// Why the plan of a governed read is not run.
const UNGOVERNED: &str =
    "POLICY_REWRITE_UNSUPPORTED_QUERY: the plan of the statement does not keep the query policies";
/// Why a table is not read.
const NO_TABLE: &str =
    "POLICY_REWRITE_UNSUPPORTED_QUERY: it reads something other than a table of the graph";
/// Why a table is not read under a row filter.
const NO_FILTER_COLUMN: &str =
    "POLICY_REWRITE_UNSUPPORTED_QUERY: a row filter of the graph reads a column the table lacks";
/// The one answer to every statement that fails, so that the text tells nothing of the data.
const FAILED: &str = "INVALID_ARGUMENT: the statement cannot be answered under the query policies \
                      of the graph: a column it names is missing, or a value does not compare with \
                      the literal beside it";

/// Run `read` over `view` and the tables in `store`.
pub fn exec_governed_read(
    view: &GraphView,
    store: &TableStore,
    read: &GovernedRead,
    cancel: &CancellationToken,
) -> Result<TypedQueryResult, String> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .map_err(|error| format!("runtime build: {error}"))?;
    runtime.block_on(async {
        let ctx = SessionContext::new_with_config(
            super::exec::session_config().with_information_schema(false),
        );
        let (schema, batches) = relation(&ctx, view, store, read, cancel).await?;
        let table = MemTable::try_new(schema, vec![batches]).map_err(failed)?;
        ctx.register_table(TableReference::bare(read.table.as_str()), Arc::new(table))
            .map_err(failed)?;
        let statement = SessionStatement::Statement(Box::new(read.statement.clone()));
        let plan = ctx
            .state()
            .statement_to_plan(statement)
            .await
            .map_err(failed)?;
        super::bounded_plan::admit(&plan)?;
        if !plain(&plan, &read.table).map_err(failed)? {
            return Err(UNGOVERNED.to_owned());
        }
        let schema = Arc::clone(plan.schema().inner());
        let frame = ctx.execute_logical_plan(plan).await.map_err(failed)?;
        let mut batches = collect_default(frame, cancel).await.map_err(|_| {
            tracing::warn!("a statement under query policies failed while it ran");
            FAILED.to_owned()
        })?;
        if batches.is_empty() {
            batches.push(RecordBatch::new_empty(schema));
        }
        batches_to_typed(&batches)
    })
}

/// The answer to a failed step. The log names the kind of the error only: its text can hold values.
fn failed(error: DataFusionError) -> String {
    let kind = match error.find_root() {
        DataFusionError::SchemaError(..) => "schema",
        DataFusionError::Plan(_) => "plan",
        DataFusionError::ArrowError(..) => "value",
        DataFusionError::ResourcesExhausted(_) => "resources",
        _ => "other",
    };
    tracing::warn!(kind, "a statement under query policies failed");
    FAILED.to_owned()
}

/// Whether `plan` is made of the steps a judged statement needs, over the relation `table` alone.
/// The relation holds only filtered and masked rows, so there is no filter or mask to look for here.
fn plain(plan: &LogicalPlan, table: &str) -> Result<bool, DataFusionError> {
    let mut plain = true;
    plan.apply_with_subqueries(|node| {
        plain &= match node {
            LogicalPlan::Projection(_)
            | LogicalPlan::Filter(_)
            | LogicalPlan::Sort(_)
            | LogicalPlan::Limit(_)
            | LogicalPlan::SubqueryAlias(_) => true,
            LogicalPlan::TableScan(scan) => scan.table_name == TableReference::bare(table),
            _ => false,
        };
        Ok(TreeNodeRecursion::Continue)
    })?;
    Ok(plain)
}

/// Whether every row filter of `read` keeps the row whose values `value` tells.
fn keeps(read: &GovernedRead, value: &dyn Fn(&str) -> Option<Value>) -> bool {
    read.row_filters
        .iter()
        .all(|filter| filter.holds(value) == Some(true))
}

/// What the caller may see of the table of `read`, in the columns the statement names.
async fn relation(
    ctx: &SessionContext,
    view: &GraphView,
    store: &TableStore,
    read: &GovernedRead,
    cancel: &CancellationToken,
) -> Result<(SchemaRef, Vec<RecordBatch>), String> {
    let (schema, kept) = match read.table.as_str() {
        "nodes" => {
            let (schema, batch) = infer_kept_nodes(view, |id, object| {
                // No filter is judged on a row that cannot be read, so it keeps none of them.
                if object.is_none() && !read.row_filters.is_empty() {
                    return None;
                }
                let value = |column: &str| match column {
                    "id" => Some(Value::String(id.to_owned())),
                    _ => object.as_ref()?.get(column).cloned(),
                };
                keeps(read, &value).then(|| {
                    object.map(|mut object| {
                        object.retain(|key, _| read.held.iter().any(|(column, _)| column == key));
                        object
                    })
                })
            })?;
            (schema, vec![batch])
        }
        "edges" => {
            let edges = EdgesTableProvider::new(Arc::new(view.clone()));
            kept_rows(ctx, Arc::new(edges), read, cancel).await?
        }
        name => {
            let stored = store.list_tables()?.into_iter().find(|stored| {
                // The name a session without policies registers it under.
                TableReference::from(stored.as_str()).table() == name
            });
            let schema = match &stored {
                Some(stored) => store.get_schema(stored)?,
                None => None,
            };
            let schema = schema.ok_or(NO_TABLE)?;
            let table = crate::provider::UserTableProvider::new(store.clone(), schema);
            kept_rows(ctx, Arc::new(table), read, cancel).await?
        }
    };
    let mut fields = Vec::new();
    let mut at = Vec::new();
    for (column, mask) in &read.held {
        // A column no visible row has is missing in the plan, and refused there.
        let Ok(index) = schema.index_of(column) else {
            continue;
        };
        at.push((index, *mask));
        fields.push(match mask {
            Some(_) => Field::new(column, DataType::Utf8, true),
            None => schema.field(index).clone(),
        });
    }
    let shown: SchemaRef = Arc::new(Schema::new(fields));
    let batches = kept.iter().map(|batch| {
        let columns = at.iter().map(|(index, mask)| match mask {
            Some(mask) => masked(batch.column(*index), *mask),
            None => Ok(Arc::clone(batch.column(*index))),
        });
        let columns = columns.collect::<Result<Vec<ArrayRef>, String>>()?;
        let options =
            arrow::record_batch::RecordBatchOptions::new().with_row_count(Some(batch.num_rows()));
        RecordBatch::try_new_with_options(Arc::clone(&shown), columns, &options)
            .map_err(|error| failed(error.into()))
    });
    let batches = batches.collect::<Result<_, String>>()?;
    Ok((shown, batches))
}

/// The rows of `table` the row filters of `read` keep. The columns of such a table are declared,
/// not inferred, so no row has a part in them.
async fn kept_rows(
    ctx: &SessionContext,
    table: Arc<dyn TableProvider>,
    read: &GovernedRead,
    cancel: &CancellationToken,
) -> Result<(SchemaRef, Vec<RecordBatch>), String> {
    let declared = table.schema();
    let mut filtered = Vec::new();
    for filter in &read.row_filters {
        filter.columns(&mut filtered);
    }
    if filtered.iter().any(|name| declared.index_of(name).is_err()) {
        return Err(NO_FILTER_COLUMN.to_owned());
    }
    let wanted: Vec<usize> = declared
        .fields()
        .iter()
        .enumerate()
        .filter(|(_, field)| {
            filtered.contains(&field.name().as_str())
                || read.held.iter().any(|(column, _)| column == field.name())
        })
        .map(|(index, _)| index)
        .collect();
    let schema = Arc::new(
        declared
            .project(&wanted)
            .map_err(|error| failed(error.into()))?,
    );
    let state = ctx.state();
    let scan = table
        .scan(&state, Some(&wanted), &[], None)
        .await
        .map_err(failed)?;
    let mut rows =
        datafusion::physical_plan::execute_stream(scan, ctx.task_ctx()).map_err(failed)?;
    let mut kept = Vec::new();
    while let Some(batch) = rows.next().await {
        if cancel.is_cancelled() {
            break;
        }
        let batch = batch.map_err(failed)?;
        let keep = (0..batch.num_rows())
            .map(|row| {
                let value = |column: &str| cell(&batch, column, row);
                Some(keeps(read, &value))
            })
            .collect::<BooleanArray>();
        kept.push(filter_record_batch(&batch, &keep).map_err(|error| failed(error.into()))?);
    }
    Ok((schema, kept))
}

/// The value of `column` in one row; a decimal is a number, which its JSON form does not say.
fn cell(batch: &RecordBatch, column: &str, row: usize) -> Option<Value> {
    let values = batch.column_by_name(column)?;
    let value = cell_to_json(values.as_ref(), row).ok()?;
    match (values.data_type(), &value) {
        (DataType::Decimal128(..) | DataType::Decimal256(..), Value::String(text)) => {
            serde_json::from_str(text).ok()
        }
        _ => Some(value),
    }
}

/// The values the caller sees in place of `values`.
fn masked(values: &ArrayRef, mask: ColumnMask) -> Result<ArrayRef, String> {
    let text = |row: usize| -> Result<Option<String>, String> {
        Ok(match cell_to_json(values.as_ref(), row)? {
            Value::Null => None,
            Value::String(text) => Some(text),
            other => Some(other.to_string()),
        })
    };
    let rows = 0..values.len();
    let shown = match mask {
        ColumnMask::Null => StringArray::new_null(values.len()),
        ColumnMask::Redact => rows.map(|_| Some("[REDACTED]")).collect(),
        ColumnMask::Hash => rows
            .map(|row| {
                use sha2::Digest;
                Ok(text(row)?.map(|text| hex::encode(sha2::Sha256::digest(text.as_bytes()))))
            })
            .collect::<Result<_, String>>()?,
        ColumnMask::Partial => rows
            .map(|row| Ok(text(row)?.map(|text| medulla_sql_udfs::udfs::partial_mask(&text))))
            .collect::<Result<_, String>>()?,
    };
    Ok(Arc::new(shown))
}
