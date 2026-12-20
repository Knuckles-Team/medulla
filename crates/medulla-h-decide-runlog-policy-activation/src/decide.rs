#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod family;
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_generation_cycle;
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_generation_hi;
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_generation_space;
// MEDULLA-ORCH-VOCAB-R012.7.3: the policy review record, the activation guard and the loader.
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod policy_activation;
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_task_plan;
// EH-394/395: retrieval outcomes on the decision log.
#[cfg(feature = "decide")]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_retrieval;
// EH-525: the learned reputation relation of the decision views.
#[cfg(all(feature = "decide", feature = "query"))]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_reputation;
// EH-066 — the decision record views (SQL catalog relations + the UQL `DECISIONS` source).
#[cfg(all(feature = "decide", feature = "query"))]
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_view_lo;
// MEDULLA-CONTRACT-R076.3 (row-30 upward-ref resolution): steps_read is pub because
// the origin's decide::assemble (decide-gated) calls steps_read::read across crates.
#[cfg(feature = "decide")]
pub mod steps_read;
