//! Typed retention-cleanup policy (MEDULLA-DURABLE-KERNEL-R700.1).
//!
//! `RetentionPolicy { age, batch, holds }`. The shapes MEDULLA-DURABLE-KERNEL-R700.4
//! refuses cannot be built: `holds` is a required field, a policy without any
//! hold check is refused at construction and on decode, and zero age or batch is
//! refused. Scanning and removal are MEDULLA-DURABLE-KERNEL-R700.2 onwards.

use serde::{Deserialize, Serialize};

/// The largest batch one cleanup step may remove in a single `MutationBatch`.
pub const MAX_RETENTION_BATCH: u32 = 10_000;

/// The refusal code of a policy with zero age or an out-of-range batch
/// (MEDULLA-DURABLE-KERNEL-R700.4).
pub const RETENTION_POLICY_INVALID: &str = "RETENTION_POLICY_INVALID";
/// The refusal code of a policy that declares no hold check
/// (MEDULLA-DURABLE-KERNEL-R700.4).
pub const RETENTION_HOLD_CHECK_REQUIRED: &str = "RETENTION_HOLD_CHECK_REQUIRED";

/// A check that keeps a candidate from removal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HoldCheck {
    /// A live inbound reference keeps the node.
    LiveReference,
    /// A legal hold keeps the node.
    LegalHold,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct RetentionPolicy {
    age_ms: u64,
    batch: u32,
    holds: Vec<HoldCheck>,
    /// The operator that installed this policy (MEDULLA-PLACEMENT-R790.3, the
    /// Retention-cleanup row): the originator the cleanup steps run as. A
    /// policy installed without one names no originator, and its steps are
    /// refused with a typed code — never run as a service actor.
    #[serde(skip_serializing_if = "Option::is_none")]
    principal: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum RetentionPolicyError {
    #[error("RETENTION_HOLD_CHECK_REQUIRED: a retention policy must declare a hold check")]
    HoldCheckRequired,
    #[error("RETENTION_POLICY_INVALID: a retention policy age must be above zero")]
    ZeroAge,
    #[error(
        "RETENTION_POLICY_INVALID: a retention batch must be between 1 and {MAX_RETENTION_BATCH}"
    )]
    BatchOutOfRange,
}

impl RetentionPolicyError {
    /// The wire-stable refusal code of this error.
    pub fn code(&self) -> &'static str {
        match self {
            Self::HoldCheckRequired => RETENTION_HOLD_CHECK_REQUIRED,
            Self::ZeroAge | Self::BatchOutOfRange => RETENTION_POLICY_INVALID,
        }
    }
}

impl RetentionPolicy {
    pub fn new(
        age_ms: u64,
        batch: u32,
        mut holds: Vec<HoldCheck>,
    ) -> Result<Self, RetentionPolicyError> {
        holds.sort_unstable();
        holds.dedup();
        if holds.is_empty() {
            return Err(RetentionPolicyError::HoldCheckRequired);
        }
        if age_ms == 0 {
            return Err(RetentionPolicyError::ZeroAge);
        }
        if batch == 0 || batch > MAX_RETENTION_BATCH {
            return Err(RetentionPolicyError::BatchOutOfRange);
        }
        Ok(Self {
            age_ms,
            batch,
            holds,
            principal: None,
        })
    }

    /// Name the operator that installed this policy (MEDULLA-PLACEMENT-
    /// R790.3, the Retention-cleanup row): the cleanup steps then run as that
    /// principal. A blank principal names nobody and is stored as `None`, so
    /// the steps refuse with a typed code rather than fabricate an operator.
    pub fn with_principal(mut self, principal: String) -> Self {
        let trimmed = principal.trim();
        self.principal = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        };
        self
    }

    /// The operator that installed this policy, when it names one.
    pub fn principal(&self) -> Option<&str> {
        self.principal.as_deref()
    }

    pub fn age_ms(&self) -> u64 {
        self.age_ms
    }

    pub fn batch(&self) -> u32 {
        self.batch
    }

    pub fn holds(&self) -> &[HoldCheck] {
        &self.holds
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RetentionPolicyWire {
    age_ms: u64,
    batch: u32,
    holds: Vec<HoldCheck>,
    /// Optional since MEDULLA-PLACEMENT-R790.3: a policy installed before the
    /// originator row carries no principal and decodes as `None`.
    #[serde(default)]
    principal: Option<String>,
}

impl<'de> Deserialize<'de> for RetentionPolicy {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let wire = RetentionPolicyWire::deserialize(deserializer)?;
        let mut policy =
            Self::new(wire.age_ms, wire.batch, wire.holds).map_err(serde::de::Error::custom)?;
        policy.principal = wire.principal.and_then(|principal| {
            let trimmed = principal.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        });
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOLDEN: &str =
        r#"{"age_ms":2592000000,"batch":500,"holds":["live_reference","legal_hold"]}"#;

    // spec: MEDULLA-DURABLE-KERNEL-R700.1
    #[test]
    fn golden_vector_round_trips() {
        let policy = RetentionPolicy::new(
            2_592_000_000,
            500,
            vec![
                HoldCheck::LegalHold,
                HoldCheck::LiveReference,
                HoldCheck::LegalHold,
            ],
        )
        .unwrap();
        assert_eq!(serde_json::to_string(&policy).unwrap(), GOLDEN);
        assert_eq!(
            serde_json::from_str::<RetentionPolicy>(GOLDEN).unwrap(),
            policy
        );
        let packed = rmp_serde::to_vec_named(&policy).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<RetentionPolicy>(&packed).unwrap(),
            policy
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R700.1
    #[test]
    fn invalid_shapes_cannot_be_built_or_decoded() {
        assert_eq!(
            RetentionPolicy::new(1, 1, vec![]),
            Err(RetentionPolicyError::HoldCheckRequired)
        );
        assert_eq!(
            RetentionPolicy::new(0, 1, vec![HoldCheck::LegalHold]),
            Err(RetentionPolicyError::ZeroAge)
        );
        for batch in [0, MAX_RETENTION_BATCH + 1] {
            assert_eq!(
                RetentionPolicy::new(1, batch, vec![HoldCheck::LegalHold]),
                Err(RetentionPolicyError::BatchOutOfRange)
            );
        }
        for bad in [
            r#"{"age_ms":1,"batch":1}"#,
            r#"{"age_ms":1,"batch":1,"holds":[]}"#,
            r#"{"age_ms":1,"batch":1,"holds":["none"]}"#,
            r#"{"age_ms":0,"batch":1,"holds":["legal_hold"]}"#,
            r#"{"age_ms":1,"batch":1,"holds":["legal_hold"],"extra":1}"#,
        ] {
            assert!(
                serde_json::from_str::<RetentionPolicy>(bad).is_err(),
                "{bad}"
            );
        }
        let err = serde_json::from_str::<RetentionPolicy>(r#"{"age_ms":1,"batch":1,"holds":[]}"#)
            .unwrap_err();
        assert!(err.to_string().contains("RETENTION_HOLD_CHECK_REQUIRED"));
        let err = serde_json::from_str::<RetentionPolicy>(
            r#"{"age_ms":0,"batch":1,"holds":["legal_hold"]}"#,
        )
        .unwrap_err();
        assert!(err.to_string().starts_with("RETENTION_POLICY_INVALID"));
        assert_eq!(
            RetentionPolicyError::BatchOutOfRange.code(),
            RETENTION_POLICY_INVALID
        );
        assert_eq!(
            RetentionPolicyError::HoldCheckRequired.code(),
            RETENTION_HOLD_CHECK_REQUIRED
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_policy_names_the_operator_that_installed_it() {
        // The install JSON names the principal; it decodes onto the policy and
        // rides the serialization back out.
        let with_operator =
            r#"{"age_ms":1,"batch":1,"holds":["legal_hold"],"principal":"operator:sha256:x"}"#;
        let policy: RetentionPolicy = serde_json::from_str(with_operator).unwrap();
        assert_eq!(policy.principal(), Some("operator:sha256:x"));
        assert_eq!(serde_json::to_string(&policy).unwrap(), with_operator);
        let packed = rmp_serde::to_vec_named(&policy).unwrap();
        assert_eq!(
            rmp_serde::from_slice::<RetentionPolicy>(&packed).unwrap(),
            policy
        );

        // A policy installed before the originator row carries no principal:
        // it decodes as None and serializes exactly as before, naming no
        // originator for the cleanup to run as.
        let legacy: RetentionPolicy = serde_json::from_str(GOLDEN).unwrap();
        assert_eq!(legacy.principal(), None);
        assert_eq!(serde_json::to_string(&legacy).unwrap(), GOLDEN);

        // A blank principal names nobody: stored as None, so the steps refuse
        // with a typed code rather than run as a service actor.
        let blank: RetentionPolicy = serde_json::from_str(
            r#"{"age_ms":1,"batch":1,"holds":["legal_hold"],"principal":"   "}"#,
        )
        .unwrap();
        assert_eq!(blank.principal(), None);

        // The builder trims, and refuses to fabricate an operator.
        let built = RetentionPolicy::new(1, 1, vec![HoldCheck::LegalHold])
            .unwrap()
            .with_principal("  operator:sha256:x ".into());
        assert_eq!(built.principal(), Some("operator:sha256:x"));
        assert_eq!(
            RetentionPolicy::new(1, 1, vec![HoldCheck::LegalHold])
                .unwrap()
                .with_principal(" ".into())
                .principal(),
            None
        );
    }
}
