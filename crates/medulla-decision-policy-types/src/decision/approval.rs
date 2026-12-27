//! The approval receipt checked before a recommendation commits
//! (MEDULLA-DECISION-ENGINE-R019.100.2).
//!
//! A policy that sets `approval_required` commits a record only when the request names a
//! [`RecordedApproval`] of that record's id and digest, recorded within
//! `commit.approval_max_age`. The approver records it in a session of their own.

use serde::{Deserialize, Serialize};

use medulla_decision_statistical_types::decision::policy::DecisionPolicy;
use medulla_decision_statistical_types::decision::promotion_tier::SkillTier;
use {
    medulla_decision_statistical_types::decision::knobs::KnobSafety,
    medulla_decision_statistical_types::decision::knobs::KnobSpec,
    medulla_decision_statistical_types::decision::knobs::KnobValue,
};

/// What somebody approves: one record at one digest, or one revision of a skill for one tier on
/// the evidence it was judged by.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "approves", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ApprovalSubject {
    /// The decision record the reviewer saw.
    Record {
        record_id: String,
        record_digest: String,
    },
    /// A tiered promotion: the revision, the tier it takes and the receipt of its evidence.
    SkillTier {
        skill_ref: String,
        tier: SkillTier,
        revision: String,
        receipt_digest: String,
    },
}

/// One recorded approval. The engine writes it from the verified caller and its own clock; a
/// commit names it by `approval_ref`, so no request states who approved.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RecordedApproval {
    pub approval_ref: String,
    pub subject: ApprovalSubject,
    /// The verified principal that approved.
    pub reviewer_principal: String,
    /// Unix milliseconds of the engine's clock.
    pub approved_at_ms: u64,
}

/// Index of `commit.approval_max_age` in [`KNOBS`].
pub const APPROVAL_MAX_AGE: usize = 0;

/// Every `commit.*` approval knob. The age bound is `Fixed`: a knob-set
/// revision never loosens it; only a pinned policy sets it.
pub const KNOBS: &[KnobSpec] = &[KnobSpec {
    name: "commit.approval_max_age",
    unit: "s",
    default: KnobValue::Integer(86_400),
    min: KnobValue::Integer(60),
    max: KnobValue::Integer(604_800),
    safety: KnobSafety::Fixed,
}];

/// The oldest an approval may be, in seconds: the knob the pinned policy sets,
/// or its default.
pub fn approval_max_age_s(policy: &DecisionPolicy) -> u64 {
    match policy.knob(&KNOBS[APPROVAL_MAX_AGE]) {
        KnobValue::Integer(seconds) => seconds.clamp(60, 604_800) as u64,
        _ => 86_400,
    }
}

/// Why an approval does not admit a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ApprovalRefusal {
    /// The policy requires an approval and the request carries none.
    Missing,
    /// The approval names another record id or digest.
    DigestMismatch,
    /// The approval is dated after the clock or older than the age bound.
    Stale,
    /// Another record was committed under the approval.
    Used,
    /// The approver may not approve any more.
    Withdrawn,
}

impl ApprovalRefusal {
    /// The wire code of the refusal.
    pub const fn code(self) -> &'static str {
        match self {
            Self::Missing => "APPROVAL_MISSING",
            Self::DigestMismatch => "APPROVAL_DIGEST_MISMATCH",
            Self::Stale => "APPROVAL_STALE",
            Self::Used => "APPROVAL_USED",
            Self::Withdrawn => "APPROVAL_WITHDRAWN",
        }
    }

    /// The refusal as `<CODE>: <detail>`.
    pub fn message(self) -> String {
        let detail = match self {
            Self::Missing => "no recorded approval is named that the caller's tenant holds",
            Self::DigestMismatch => "the approval was given for something else",
            Self::Stale => {
                "the approval is dated after the clock or older than commit.approval_max_age"
            }
            Self::Used => "the approval was used for another record",
            Self::Withdrawn => "the approver does not hold the right to approve any more",
        };
        format!("{}: {detail}", self.code())
    }
}

/// Check `approval` against what it must cover, at `now_ms`.
pub fn check_approval(
    approval: Option<&RecordedApproval>,
    subject: &ApprovalSubject,
    now_ms: u64,
    max_age_s: u64,
) -> Result<(), ApprovalRefusal> {
    let approval = approval.ok_or(ApprovalRefusal::Missing)?;
    if approval.subject != *subject {
        return Err(ApprovalRefusal::DigestMismatch);
    }
    if approval.approved_at_ms > now_ms
        || now_ms - approval.approved_at_ms > max_age_s.saturating_mul(1000)
    {
        return Err(ApprovalRefusal::Stale);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn record(id: &str) -> ApprovalSubject {
        ApprovalSubject::Record {
            record_id: id.to_string(),
            record_digest: "sha256:d".to_string(),
        }
    }

    fn receipt(at_ms: u64) -> RecordedApproval {
        RecordedApproval {
            approval_ref: "approval:1".to_string(),
            subject: record("r"),
            reviewer_principal: "reviewer".to_string(),
            approved_at_ms: at_ms,
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R019.100.2
    #[test]
    fn age_bounds_and_future_receipts() {
        let now = 10_000_000;
        let check = |approval: Option<&RecordedApproval>, at: u64| {
            check_approval(approval, &record("r"), at, 60)
        };
        assert_eq!(check(None, now), Err(ApprovalRefusal::Missing));
        assert_eq!(check(Some(&receipt(now)), now), Ok(()));
        // Exactly at the age bound is admitted; one millisecond past is stale.
        assert_eq!(check(Some(&receipt(now - 60_000)), now), Ok(()));
        assert_eq!(
            check(Some(&receipt(now - 60_001)), now),
            Err(ApprovalRefusal::Stale)
        );
        // A receipt dated after the clock is stale.
        assert_eq!(
            check(Some(&receipt(now + 1)), now),
            Err(ApprovalRefusal::Stale)
        );
        // Another record id or digest is a mismatch before age is read.
        assert_eq!(
            check_approval(Some(&receipt(now)), &record("other"), now, 60),
            Err(ApprovalRefusal::DigestMismatch)
        );
        assert_eq!(
            check_approval(
                Some(&receipt(now)),
                &ApprovalSubject::Record {
                    record_id: "r".to_string(),
                    record_digest: "sha256:other".to_string(),
                },
                now,
                60
            ),
            Err(ApprovalRefusal::DigestMismatch)
        );
        assert!(ApprovalRefusal::Missing
            .message()
            .starts_with("APPROVAL_MISSING: "));
    }
}
