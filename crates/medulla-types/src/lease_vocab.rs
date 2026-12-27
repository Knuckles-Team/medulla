//! Control-lease bounds shared by the lease, elevation and governed-change
//! vocabularies, so none of them reaches into another for a constant.

/// Longest `hard_expires_at_ms - issued_at_ms` a lease may span (24 hours), except a question
/// ([`longest_span_ms`]).
pub const MAX_CONTROL_LEASE_SPAN_MS: u64 = 24 * 60 * 60 * 1000;
/// The kinds of the two leases a question is kept in: the approval that is asked for and the plan
/// that waits for it.
pub const QUESTION_KINDS: [&str; 2] = ["action.approval", "arbora.plan"];

/// Longest `hard_expires_at_ms - issued_at_ms` of a lease of `kind`; `None` for a question, whose
/// run waits for a person and whose limit is in the configuration of the engine
/// (`control_lease.question_max_secs`, MEDULLA-DURABLE-KERNEL-R039.7).
pub fn longest_span_ms(kind: &str) -> Option<u64> {
    (!QUESTION_KINDS.contains(&kind)).then_some(MAX_CONTROL_LEASE_SPAN_MS)
}

/// The reserved kind of a just-in-time RBAC elevation (EH-404,
/// `crate::rbac_elevation`). Only the two-person `RbacElevation` flow issues
/// one; `IssueControlLease` refuses it.
pub const RBAC_ELEVATION_KIND: &str = "rbac.elevation";
