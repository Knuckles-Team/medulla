//! medulla-core-lifecycle: the governance-side modules split from medulla-core. It holds
//! the derived development lifecycle (`lifecycle`: edges, defect intake, requirement
//! state and trace), the typed ontology edit and object-model layer (`ontology`), dashboard
//! asset rules, column-level sensitive-value scanning, document-chunk encoding windows
//! (`compute`), the source container hierarchy, the graph-derived architecture view, the
//! single-writer persist-dir guard and the compliance obligation machine.
//!
//! Layer below medulla-core, which it split from: medulla-core depends on it and it names
//! nothing in medulla-core. Budget: 15,000 lines of Rust.

// MEDULLA-SDLC — derived lifecycle edges, defect intake, requirement state and trace.
/// Data contract checks (MEDULLA-TYPED-PACKS-R805.2).
/// Dashboard asset rules: grants, revisions, soft delete and purge (MEDULLA-TYPED-PACKS-R109.2).
pub mod dashboard;
pub mod lifecycle;
/// CONCEPT:MEDULLA-KG.ontology.codegen-from-rust-vocabulary — deterministic ontology/SHACL-shape
/// text generated from a typed Rust vocabulary, with a byte-equality regeneration test
/// (MEDULLA-TYPED-PACKS-R090.1). The canonical ontology/shape corpus itself is owned by the
/// typed vocabulary, not hand-edited Turtle.
pub mod ontology;
// MEDULLA-TYPED-PACKS-R803.2: column scan for sensitive values.
/// Graph-derived architecture view (MEDULLA-CQ-ORCH-R010.2).
pub mod architecture_view;
/// Pure document-chunk encoding steps: windows, per-chunk encode calls, mean aggregation
/// (MEDULLA-FEDERATED-QUERY-R039.2).
pub mod compute;
/// The mark of a store whose content an upgrade still has to bring up to date.
pub mod content_upgrade;
/// MEDULLA-BUSINESS-OPS-R001.5 — the compliance obligation instance state machine.
pub mod obligation_machine;
/// Single-writer-per-persist-dir guard, hoisted down from the facade's
/// `src/persist_lock.rs` (same `engine.lock` `flock` mechanism, unchanged) so a
/// caller below the facade (`crates/medulla-pyengine`) can take the SAME exclusive lock a
/// second embedded engine on the same directory would be refused. Also the home of
/// `PersistMode`, the explicit-choice persist-dir contract (`plans/pyengine/
/// MEDULLA-PYENGINE-PLAN.md` §9.2 Gate A / BUG-PE-003) that makes an unconfigured silent
/// fallback path structurally unrepresentable.
pub mod persist_lock;
pub mod sensitive_scan;
pub mod source_hierarchy;
