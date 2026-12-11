#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod belief_revise;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
#[cfg(feature = "redb")]
pub mod capability_feed;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod coverage;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod execution_answer;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod failure_ingest;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod family;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod feature_ledger;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod friction;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod guardrail;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod jobs;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod log;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod participant_ask;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod skill_telemetry;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_calibration;
#[cfg(feature = "decide")]
#[allow(missing_docs)]
pub mod stat_decide;
// The freshness refresh machinery moved down to the commit partition
// (MEDULLA-CONTRACT-R077.3); the decide facade keeps the served path stable.
#[cfg(feature = "decide")]
pub use medulla_h_decide_commit::decide::stat_freshness;
#[cfg(feature = "decide")]
mod stat_learning;
#[cfg(feature = "decide")]
pub(super) mod stat_log_commit;
#[cfg(feature = "decide")]
pub(super) mod stat_log_serve;
#[cfg(feature = "decide")]
mod stat_nl;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_replay_hi;
#[cfg(feature = "decide")]
pub(super) mod stat_retention_hi;
#[cfg(feature = "decide")]
mod stat_team;
#[allow(missing_docs)] // docs pending: reached across the crate split
pub mod statistical;
// MEDULLA-DECISION-ENGINE-R824: capacity adjustment proposals.
#[cfg(feature = "decide")]
mod stat_capacity;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_run_credit;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod stat_session_note;
#[cfg(all(
    any(test, feature = "test-support"),
    feature = "redb",
    feature = "decide"
))]
#[allow(missing_docs)]
pub mod stat_test_support;
#[allow(missing_docs)] // docs pending: reached across the crate split
#[allow(missing_docs)] // docs pending: reached across the crate split
#[cfg(feature = "decide")]
pub mod triage;
