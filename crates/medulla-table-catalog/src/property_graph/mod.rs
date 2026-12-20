//! SQL:2023 SQL/PGQ property-graph catalog model.
//!
//! A property graph is a read-only relational view. This module owns its
//! bounded, tenant-scoped definition and DDL model, but no data or executor.

mod alter;
mod catalog;
mod model;
/// Durable catalog rows, written by the store's sole SQL catalog transaction.
pub mod persist;
mod resolve;
mod validate;

use serde::{Deserialize, Serialize};

pub use catalog::*;
pub use model::*;
pub use validate::*;

/// Whether a graph element is a vertex or an edge table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ElementKind {
    /// A vertex table.
    Vertex,
    /// An edge table.
    Edge,
}

/// What a drop does to dependent objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum DropBehavior {
    /// Refuse the drop while dependents exist.
    Restrict,
    /// Drop the dependents too.
    Cascade,
}

/// Kind of relational object occupying the table/view/graph namespace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum RelationKind {
    /// A base table.
    Table,
    /// A view.
    View,
}

/// The owner named by `ALTER PROPERTY GRAPH … OWNER TO`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GraphOwner {
    /// The current user.
    CurrentUser,
    /// The session user.
    SessionUser,
    /// A named role.
    Role(SqlIdentifier),
}

/// The deliberately narrow Phase-2 privilege grammar: only graph-object
/// `SELECT`, for one exact principal at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PropertyGraphPrivilegeOperation {
    /// `GRANT SELECT`.
    Grant,
    /// `REVOKE SELECT`.
    Revoke,
}

/// A parsed `GRANT` or `REVOKE` of `SELECT` on one property graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PropertyGraphPrivilegeStatement {
    /// Whether the statement grants or revokes.
    pub operation: PropertyGraphPrivilegeOperation,
    /// The property graph the privilege applies to.
    pub name: SqlName,
    /// Exact verified actor identity. Quoted spelling preserves case and may
    /// exceed the SQL object-name limit; it is bounded like catalog owners.
    pub principal: String,
}
