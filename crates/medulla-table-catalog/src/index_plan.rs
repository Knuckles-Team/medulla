//! The decoded `CREATE [UNIQUE] INDEX` plan shared by the SQL classifier and the
//! table store (MEDULLA-ENGINE-PARITY-R010.2): the ordinary scalar index, as opposed
//! to the pgvector ANN registration in [`super::ann_plan`].

use medulla_tables::index::IndexExpr;
use medulla_tables::schema::CheckExpr;
use serde::{Deserialize, Serialize};

/// One key column of a `CREATE INDEX`, with the optional closed-set expression
/// applied to it (`lower(email)`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexColumnPlan {
    /// The indexed column.
    pub column: String,
    /// The expression applied to the column, if any.
    pub expr: Option<IndexExpr>,
    /// Whether the key sorts descending.
    pub descending: bool,
}

/// A decoded `CREATE [UNIQUE] INDEX [IF NOT EXISTS] [name] ON table (cols) [WHERE
/// predicate]`. `name` is `None` when the statement leaves it to the engine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IndexPlan {
    /// The index name, or `None` when the engine names it.
    pub name: Option<String>,
    /// The indexed table.
    pub table: String,
    /// The key columns in order.
    pub columns: Vec<IndexColumnPlan>,
    /// The partial-index predicate, if any.
    pub predicate: Option<CheckExpr>,
    /// Whether the index enforces uniqueness.
    pub unique: bool,
    /// Whether `IF NOT EXISTS` was given.
    pub if_not_exists: bool,
}

impl IndexPlan {
    /// The index name: the statement's, or `<table>_<columns>_idx` like Postgres.
    pub fn resolved_name(&self) -> String {
        match &self.name {
            Some(name) => name.clone(),
            None => {
                let columns: Vec<&str> = self.columns.iter().map(|c| c.column.as_str()).collect();
                format!("{}_{}_idx", self.table, columns.join("_"))
            }
        }
    }
}
