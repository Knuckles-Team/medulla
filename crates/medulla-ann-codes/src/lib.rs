//! medulla-ann-codes: Semantic ANN code books: quantisation, encode and decode.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 25,000 lines of Rust. Specs that land here: none yet.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Durable ANN code tier: one index generation's buffers in the `medulla_ann` owner
/// table of `OwnerLayout::SemanticIndex`, written as one admitted
/// `Native(SemanticIndex)` mutation (RF-RULING-007).
#[cfg(feature = "ann-redb")]
pub mod semantic_ann_codes;
/// RF-RULING-007 layer (c): the call-graph gate over the semantic regions. Test-only.
#[cfg(test)]
mod semantic_arch_gate;
/// The test-only scope-grant verifier every store opened by a test uses. Compiled only
/// under `cfg(test)` or the `test-support` feature, never in a production build.
#[cfg(all(any(test, feature = "test-support"), feature = "ann-redb"))]
pub mod test_scope_grant;
