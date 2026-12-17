//! The `nodes` provider's pushdown registry (CONCEPT:AU-KG.retrieval.architecture-report).
//!
//! Split out of `providers.rs` (a file-size split, not a rename: `providers.rs` keeps its
//! own path, the `IndexKey` type, `scalar_to_key` and every caller; this module holds only
//! the registry and its lazily-built, bounded per-column equality index).

use std::collections::HashMap;
use std::sync::RwLock;

use arrow::array::{Array, BooleanArray, Float64Array, Int64Array, StringArray};
use arrow::datatypes::{DataType, SchemaRef};
use arrow::record_batch::RecordBatch;
use datafusion::logical_expr::Expr;

use super::{column_eq_literal, scalar_to_key, IndexKey};

/// The single secondary-index registry behind the `nodes` provider's pushdown
/// (CONCEPT:AU-KG.retrieval.architecture-report, equality policy CONCEPT:MEDULLA-KG.query.concept-12). Owns the lazily-built,
/// bounded per-column equality index (`column → value → row positions`) over the
/// materialized batch, and answers:
///   * [`PushdownRegistry::indexable_eq`] — "is this predicate a pushable
///     equality?" (the registry equivalent of medulla-core `IndexManager::index_for`);
///   * [`PushdownRegistry::lookup`] — resolve a `(column, value)` equality to row
///     positions, or `None` when the column can't be indexed under the bound
///     (caller full-scans).
///
/// Index policy (bounded + demand-driven, mirroring medulla-core CONCEPT:MEDULLA-KG.query.concept-12): a
/// column is indexed on its FIRST resolved equality and cached, up to
/// `MEDULLA_MAX_INDEXED_PROPERTIES` columns (default 32); columns named in
/// `MEDULLA_INDEXED_PROPERTIES` are pre-seeded on the first build.
#[derive(Debug)]
pub(crate) struct PushdownRegistry {
    pub(super) schema: SchemaRef,
    pub(super) batch: RecordBatch,
    /// `column name → (value → row positions)`, built lazily under the bound.
    index: RwLock<HashMap<String, HashMap<IndexKey, Vec<u32>>>>,
    /// The bounded-index caps and seeds, resolved once at composition.
    policy: medulla_graph_core::graph::IndexPolicy,
}

impl PushdownRegistry {
    pub fn new(schema: SchemaRef, batch: RecordBatch) -> Self {
        Self::with_policy(
            schema,
            batch,
            medulla_graph_core::graph::IndexPolicy::from_env(),
        )
    }

    pub fn with_policy(
        schema: SchemaRef,
        batch: RecordBatch,
        policy: medulla_graph_core::graph::IndexPolicy,
    ) -> Self {
        Self {
            schema,
            batch,
            index: RwLock::new(HashMap::new()),
            policy,
        }
    }

    /// Columns that are equality-indexable: `id` and every scalar property column.
    /// The `props` (Binary) column is the raw-blob escape hatch — never indexed.
    fn is_indexable_column(&self, name: &str) -> bool {
        match self.schema.column_with_name(name) {
            Some((_, f)) => matches!(
                f.data_type(),
                DataType::Utf8 | DataType::Boolean | DataType::Int64 | DataType::Float64
            ),
            None => false,
        }
    }

    /// Canonical string form of an Arrow cell at `(col, row)`, or `None` for null /
    /// a non-scalar column. Matches the literal canonicalization in
    /// [`scalar_to_key`] so a pushed `col = literal` lands on the right bucket.
    pub(super) fn cell_key(col: &dyn Array, row: usize) -> Option<IndexKey> {
        if col.is_null(row) {
            return None;
        }
        match col.data_type() {
            DataType::Utf8 => col
                .as_any()
                .downcast_ref::<StringArray>()
                .map(|a| a.value(row).to_string()),
            DataType::Boolean => col
                .as_any()
                .downcast_ref::<BooleanArray>()
                .map(|a| a.value(row).to_string()),
            DataType::Int64 => col
                .as_any()
                .downcast_ref::<Int64Array>()
                .map(|a| a.value(row).to_string()),
            DataType::Float64 => col
                .as_any()
                .downcast_ref::<Float64Array>()
                .map(|a| a.value(row).to_string()),
            _ => None,
        }
    }

    /// Build the `value → row positions` map for one column over the materialized
    /// batch. One linear pass; the result is cached.
    fn build_column_index(&self, name: &str) -> HashMap<IndexKey, Vec<u32>> {
        let mut by_value: HashMap<IndexKey, Vec<u32>> = HashMap::new();
        if let Some((idx, _)) = self.schema.column_with_name(name) {
            let col = self.batch.column(idx);
            for row in 0..self.batch.num_rows() {
                if let Some(k) = Self::cell_key(col.as_ref(), row) {
                    by_value.entry(k).or_default().push(row as u32);
                }
            }
        }
        by_value
    }

    /// Ensure `name` is indexed (honoring the cap + the env pre-seed) and return the
    /// row positions matching `value`, or `None` if the column cannot be indexed
    /// under the bound (caller falls back to a full scan for that predicate).
    pub(super) fn lookup(&self, name: &str, value: &IndexKey) -> Option<Vec<u32>> {
        {
            let guard = self.index.read().unwrap();
            if let Some(by_value) = guard.get(name) {
                return Some(by_value.get(value).cloned().unwrap_or_default());
            }
        }
        let mut guard = self.index.write().unwrap();
        let cap = self.policy.max_properties;
        if guard.is_empty() {
            for seed in self.policy.property_seeds.clone() {
                if guard.len() >= cap {
                    break;
                }
                if !guard.contains_key(&seed) && self.is_indexable_column(&seed) {
                    let m = self.build_column_index(&seed);
                    guard.insert(seed, m);
                }
            }
        }
        if !guard.contains_key(name) {
            if guard.len() >= cap {
                return None; // cap reached — full-scan fallback for this column.
            }
            let m = self.build_column_index(name);
            guard.insert(name.to_string(), m);
        }
        Some(
            guard
                .get(name)
                .and_then(|m| m.get(value).cloned())
                .unwrap_or_default(),
        )
    }

    /// "Is this predicate a pushable equality?" — extract `(column, canonical-value)`
    /// from a `col = literal` / `literal = col` equality on an indexable column;
    /// `None` for anything else. The one place a predicate's pushability is decided.
    pub(super) fn indexable_eq(&self, expr: &Expr) -> Option<(String, IndexKey)> {
        let (col, lit) = column_eq_literal(expr)?;
        if !self.is_indexable_column(&col.name) {
            return None;
        }
        scalar_to_key(lit).map(|k| (col.name.clone(), k))
    }
}
