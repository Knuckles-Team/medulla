//! The relations the engine answers from its own records, as tables of a statement
//! (MEDULLA-TYPED-PACKS-R106.17).

use std::sync::Arc;

use arrow::datatypes::SchemaRef;
use async_trait::async_trait;
use datafusion::catalog::{Session, TableProvider};
use datafusion::common::tree_node::TreeNodeRecursion;
use datafusion::common::ScalarValue;
use datafusion::datasource::{source_as_provider, MemTable};
use datafusion::error::{DataFusionError, Result as DfResult};
use datafusion::logical_expr::{Expr, LogicalPlan, TableProviderFilterPushDown, TableType};
use medulla_tables::schema::{Cell, TableSchema};
use medulla_tables::system_relation::{SystemRelations, SystemScan};

use super::filter_shape::{classify_pushdown, column_eq_literal, ScanPlan};
use crate::provider::{arrow_schema, materialize};

/// Refuse a statement that names a relation its caller may not read, also through a view. An
/// `EXPLAIN` never fails in a scan: it answers the refusal as the text of a plan.
pub(crate) fn admit(plan: &LogicalPlan) -> Result<(), String> {
    let mut refused = Ok(());
    let _ = plan.apply_with_subqueries(|node| {
        if let LogicalPlan::TableScan(scan) = node {
            if let Some(view) = scan.source.get_logical_plan() {
                refused = admit(&view);
            } else if let Ok(provider) = source_as_provider(&scan.source) {
                if let Some(relation) = provider.downcast_ref::<SystemRelation>() {
                    refused = relation.relations.admit();
                }
            }
        }
        Ok(match refused {
            Ok(()) => TreeNodeRecursion::Continue,
            Err(_) => TreeNodeRecursion::Stop,
        })
    });
    refused
}

/// One relation. It reads its records when a statement scans it, and only the columns that the
/// statement reads.
#[derive(Debug)]
pub(crate) struct SystemRelation {
    schema: TableSchema,
    arrow_schema: SchemaRef,
    relations: Arc<dyn SystemRelations>,
}

impl SystemRelation {
    pub(crate) fn new(schema: TableSchema, relations: Arc<dyn SystemRelations>) -> Self {
        Self {
            arrow_schema: arrow_schema(&schema),
            schema,
            relations,
        }
    }

    /// The column and the text of an equality on a text.
    fn equal(&self, filter: &Expr) -> Option<(usize, String)> {
        let (column, value) = column_eq_literal(filter)?;
        let (ScalarValue::Utf8(Some(text))
        | ScalarValue::LargeUtf8(Some(text))
        | ScalarValue::Utf8View(Some(text))) = value
        else {
            return None;
        };
        let mut columns = self.schema.columns().iter();
        let position = columns.position(|held| held.name == column.name)?;
        Some((position, text.clone()))
    }

    /// The rows of one scan with `columns` alone, in their order.
    fn read(&self, columns: &[usize], scan: &SystemScan) -> Result<MemTable, String> {
        let rows = self.relations.scan(&self.schema.name, scan)?;
        let held = self.schema.columns();
        let narrow = columns.iter().map(|column| held[*column].clone());
        let narrow = TableSchema::new(self.schema.name.clone(), narrow.collect());
        let rows: Vec<Vec<Cell>> = rows
            .into_iter()
            .map(|mut row| {
                let mut take = |column: &usize| std::mem::replace(&mut row[*column], Cell::Null);
                columns.iter().map(&mut take).collect()
            })
            .collect();
        let (schema, batch) = materialize(&narrow, &rows)?;
        MemTable::try_new(schema, vec![vec![batch]]).map_err(|error| error.to_string())
    }
}

#[async_trait]
impl TableProvider for SystemRelation {
    fn schema(&self) -> SchemaRef {
        self.arrow_schema.clone()
    }

    fn table_type(&self) -> TableType {
        TableType::View
    }

    fn supports_filters_pushdown(
        &self,
        filters: &[&Expr],
    ) -> DfResult<Vec<TableProviderFilterPushDown>> {
        Ok(classify_pushdown(filters, |f| self.equal(f).is_some()))
    }

    async fn scan(
        &self,
        state: &dyn Session,
        projection: Option<&Vec<usize>>,
        filters: &[Expr],
        limit: Option<usize>,
    ) -> ScanPlan {
        let every = || (0..self.schema.columns().len()).collect();
        let asked: Vec<usize> = projection.cloned().unwrap_or_else(every);
        // A count reads no column, but the rows must be there.
        let read = if asked.is_empty() {
            vec![0]
        } else {
            asked.clone()
        };
        let scan = SystemScan {
            columns: read.clone(),
            equal: filters.iter().filter_map(|f| self.equal(f)).collect(),
            limit: limit.filter(|_| filters.is_empty()),
        };
        let rows = self
            .read(&read, &scan)
            .map_err(DataFusionError::Execution)?;
        let shown: Vec<usize> = (0..asked.len()).collect();
        rows.scan(state, Some(&shown), &[], limit).await
    }
}
