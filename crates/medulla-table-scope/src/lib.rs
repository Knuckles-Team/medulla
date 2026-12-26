//! Layer: engine.
//! medulla-table-scope: query-plan scope predicates (CONCEPT:MEDULLA-KG.query.plan-scope)
//! — the immutable `PlanScope` / `ScopePredicate` set and the `inject_scope` plan rewriter,
//! split from medulla-table-store.
//!
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// CONCEPT:MEDULLA-KG.query.plan-scope — the immutable scope model + plan rewriter.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod plan_scope;
