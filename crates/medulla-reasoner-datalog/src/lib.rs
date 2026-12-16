//! medulla-reasoner-datalog: Datalog rules and forward-chaining reasoning closure.
//!
//! Moved partition of medulla-reasoner (an ABOVE cut): the rule engine reads the
//! origin's `owl` module, so this crate's one cross-crate dependency is the origin.
//! Layer L3 (MEDULLA-CONTRACT-R056.11). Specs that land here:
//! federated-query-and-reasoning (reasoning), durable-graph-kernel (forward chaining).

#![deny(unsafe_code)]
#![deny(missing_docs)]

#[cfg(feature = "reasoning")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod reasoning;
#[cfg(feature = "reasoning")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod reasoning_closure;
/// MEDULLA-021 — user-defined custom rules + instance-level (ABox) OWL 2 RL / Datalog
/// reasoning with `owl:sameAs` equality, run in one confidence-propagating
/// forward-chaining fixpoint. The second Stardog-parity gap (custom rules) plus the
/// instance side of the broader OWL-2 axioms (`owl.rs` covers the TBox/concept side).
/// [`rules::run_rule_reasoning`] / [`rules::run_rule_reasoning_on_view`] are the
/// server-op-ready entry points (a `RunRules` op is a thin pass-through). Behind `owl`.
#[cfg(feature = "owl")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rules;
