//! The engine side of the proof-check job: the engine's own pinned toolchain
//! record and the binding of a checker worker's receipt to its job
//! (MEDULLA-LEAN-JUSTIFICATION-R001, -R008).
//!
//! The engine never calls a checker. A checker worker pulls the job and
//! submits a receipt; [`admit_receipt`] is the one place that decides
//! whether that receipt binds to the job: its statement digest, its
//! declaration, its elaborated type digest and its toolchain digest. The
//! toolchain digest is compared with [`ToolchainPin`], the engine's own
//! record, never with a value derived from the receipt.

use medulla_types::contract::ServerErrorCode;
use medulla_types::proof::{CheckTarget, ProofReceipt};

use crate::port::{ProverRefusal, ProverRefusalCode};

/// The most characters a checker run id may hold (MEDULLA-LEAN-JUSTIFICATION-R008).
pub const MAX_CHECKER_RUN_ID_CHARS: usize = 128;

/// The engine's pinned toolchain record (MEDULLA-LEAN-JUSTIFICATION-R001):
/// the lowercase-hex SHA-256 of the trimmed `lean --version` output of the
/// toolchain release the deployment validated. Deployment configuration,
/// never a stored field and never taken from a receipt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ToolchainPin(String);

impl ToolchainPin {
    /// The pin from its configured text: exactly 64 lowercase-hex characters
    /// after trimming. Anything else refuses `PROVER_UNAVAILABLE`: the engine
    /// never checks against a pin it cannot compare.
    pub fn parse(configured: &str) -> Result<Self, ProverRefusal> {
        let pin = configured.trim();
        if is_sha256_hex(pin) {
            Ok(Self(pin.to_string()))
        } else {
            Err(ProverRefusal::with_detail(
                ProverRefusalCode::ProverUnavailable,
                "the toolchain pin is absent or is not 64 lowercase-hex characters",
            ))
        }
    }

    /// The pin from `MEDULLA_LEAN_TOOLCHAIN_PIN` ([`crate::LEAN_TOOLCHAIN_PIN_ENV`]).
    pub fn from_env() -> Result<Self, ProverRefusal> {
        Self::parse(&std::env::var(crate::LEAN_TOOLCHAIN_PIN_ENV).unwrap_or_default())
    }

    /// The pinned digest.
    pub fn digest(&self) -> &str {
        &self.0
    }
}

/// What the engine recorded on the job when it enqueued the check: the
/// statement digest it computed and the check target it named
/// (MEDULLA-LEAN-JUSTIFICATION-R001).
#[derive(Debug, Clone, Copy)]
pub struct JobBinding<'a> {
    /// The engine-computed digest of the job's theorem statement.
    pub statement_digest: &'a str,
    /// The check target the job named.
    pub check_target: &'a CheckTarget,
}

/// Decide whether a checker worker's receipt binds to its job
/// (MEDULLA-LEAN-JUSTIFICATION-R008). Admission of the caller and lease
/// fencing happen before this call; this is the receipt contract alone.
/// A receipt that binds is admitted whatever its verdict: a failing or
/// `sorry` receipt is recorded as-is and never proves (R007 rule 5, R009).
pub fn admit_receipt(
    receipt: &ProofReceipt,
    job: JobBinding<'_>,
    pin: &ToolchainPin,
) -> Result<(), ServerErrorCode> {
    receipt.check()?;
    let run_id_chars = receipt.checker_run_id.chars().count();
    if run_id_chars == 0
        || run_id_chars > MAX_CHECKER_RUN_ID_CHARS
        || receipt.checker_run_id.chars().any(char::is_control)
    {
        return Err(ServerErrorCode::ProofReceiptInvalid);
    }
    if receipt.statement_digest != job.statement_digest {
        return Err(ServerErrorCode::ProofStatementMismatch);
    }
    if receipt.declaration != job.check_target.declaration {
        return Err(ServerErrorCode::ProofDeclarationMismatch);
    }
    if receipt.type_digest != job.statement_digest {
        return Err(ServerErrorCode::ProofTypeMismatch);
    }
    if receipt.toolchain_digest != pin.digest() {
        return Err(ServerErrorCode::ProofToolchainMismatch);
    }
    Ok(())
}

/// Whether `text` is 64 lowercase-hex characters (the SHA-256 convention).
fn is_sha256_hex(text: &str) -> bool {
    text.len() == 64
        && text
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::lean_adapter::{theorem_digest, toolchain_version_digest};
    use medulla_types::proof::ProofVerdict;

    const TOOLCHAIN_VERSION: &str = "Lean 4.0.0-test";

    fn target() -> CheckTarget {
        CheckTarget {
            project_dir: "/connector-workspace/lean".to_string(),
            file: "Arith.lean".to_string(),
            declaration: "arith_two_plus_two".to_string(),
        }
    }

    fn pin() -> ToolchainPin {
        ToolchainPin::parse(&toolchain_version_digest(TOOLCHAIN_VERSION)).unwrap()
    }

    /// A receipt that binds to the job of `2 + 2 = 4` under the pin.
    fn bound() -> ProofReceipt {
        let statement = theorem_digest("2 + 2 = 4");
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: TOOLCHAIN_VERSION.to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["propext".to_string()],
            has_sorry: false,
            verdict: ProofVerdict::Pass,
            statement_digest: statement.clone(),
            type_digest: statement,
            toolchain_digest: toolchain_version_digest(TOOLCHAIN_VERSION),
            checker_run_id: "run-1".to_string(),
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R008
    // Each binding refuses with its own code; the toolchain is compared with
    // the engine's pin, so a receipt that names a self-consistent toolchain
    // other than the pinned one still refuses. A failing receipt that binds
    // is admitted (it records as-is and never proves).
    #[test]
    fn each_receipt_binding_refuses_with_its_code() {
        let statement = theorem_digest("2 + 2 = 4");
        let target = target();
        let job = JobBinding {
            statement_digest: &statement,
            check_target: &target,
        };
        assert_eq!(admit_receipt(&bound(), job, &pin()), Ok(()));

        let other_statement = theorem_digest("2 + 2 = 5");
        let cases = [
            (
                ProofReceipt {
                    statement_digest: other_statement.clone(),
                    type_digest: other_statement.clone(),
                    ..bound()
                },
                ServerErrorCode::ProofStatementMismatch,
            ),
            (
                ProofReceipt {
                    declaration: "some_other_theorem".to_string(),
                    ..bound()
                },
                ServerErrorCode::ProofDeclarationMismatch,
            ),
            (
                ProofReceipt {
                    type_digest: other_statement,
                    ..bound()
                },
                ServerErrorCode::ProofTypeMismatch,
            ),
            (
                ProofReceipt {
                    toolchain_version: "Lean 4.9.9-other".to_string(),
                    toolchain_digest: toolchain_version_digest("Lean 4.9.9-other"),
                    ..bound()
                },
                ServerErrorCode::ProofToolchainMismatch,
            ),
            // The receipt names the pinned release in its own text but its
            // toolchain digest is another release's: the text proves nothing,
            // only the digest is compared with the engine's pin.
            (
                ProofReceipt {
                    toolchain_digest: toolchain_version_digest("Lean 4.9.9-other"),
                    ..bound()
                },
                ServerErrorCode::ProofToolchainMismatch,
            ),
            (
                ProofReceipt {
                    checker_run_id: String::new(),
                    ..bound()
                },
                ServerErrorCode::ProofReceiptInvalid,
            ),
            (
                ProofReceipt {
                    checker_run_id: "r".repeat(MAX_CHECKER_RUN_ID_CHARS + 1),
                    ..bound()
                },
                ServerErrorCode::ProofReceiptInvalid,
            ),
            (
                ProofReceipt {
                    checker_id: "lean4-kernel".to_string(),
                    ..bound()
                },
                ServerErrorCode::ProofReceiptInvalid,
            ),
        ];
        for (receipt, code) in cases {
            assert_eq!(admit_receipt(&receipt, job, &pin()), Err(code));
        }

        let failing = ProofReceipt {
            verdict: ProofVerdict::Fail,
            has_sorry: true,
            ..bound()
        };
        assert_eq!(admit_receipt(&failing, job, &pin()), Ok(()));
        assert!(!failing.is_proven());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    // The engine's pin must be 64 lowercase-hex characters; anything else
    // refuses PROVER_UNAVAILABLE.
    #[test]
    fn an_absent_or_malformed_pin_refuses_unavailable() {
        let upper = "AB".repeat(32);
        let not_hex = "zz".repeat(32);
        for configured in ["", "   ", "abc", upper.as_str(), not_hex.as_str()] {
            let refusal = ToolchainPin::parse(configured).expect_err("refused");
            assert_eq!(refusal.code, ProverRefusalCode::ProverUnavailable);
        }
        let digest = toolchain_version_digest(TOOLCHAIN_VERSION);
        assert_eq!(
            ToolchainPin::parse(&format!("  {digest}\n"))
                .unwrap()
                .digest(),
            digest
        );
    }
}
