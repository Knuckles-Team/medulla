#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod family;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod knowledge_flag;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
mod stat_gold_guarantee;
#[cfg(feature = "decide")]
mod stat_grounded_eval;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_jobs;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_memory_change;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod stat_skill_eval;
// MEDULLA-DECISION-ENGINE-R142.101: the served local-skill certification.
#[cfg(feature = "decide")]
mod stat_certification;
#[cfg(feature = "decide")]
mod stat_ranking_eval;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_replay;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_task_plan_hi;
#[allow(missing_docs)] // docs pending: reached across the crate split
// EH-528: walk-forward replay evaluation (its validation kernels are finance's).
#[cfg(all(feature = "decide", feature = "finance"))]
mod stat_walk_forward;
// EH-394..398: the retrieval-learning relations of the decision views.
#[cfg(all(feature = "decide", feature = "query"))]
mod stat_retrieval_views;
// EH-525: the learned reputation relation of the decision views.
#[cfg(all(feature = "decide", feature = "query"))]
pub(super) mod stat_reputation_hi;
#[allow(missing_docs)] // docs pending: reached across the crate split
// EH-066 — the decision record views (SQL catalog relations + the UQL `DECISIONS` source).
#[cfg(all(feature = "decide", feature = "query"))]
pub mod stat_view;
#[allow(missing_docs)] // docs pending: reached across the crate split
