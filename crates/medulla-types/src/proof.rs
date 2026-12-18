//! The R006 proof contract: `Proof{premises, generation, rule_digests}`
//! (MEDULLA-FEDERATED-QUERY-R006) — the ONE proof shape, created here at
//! its cited anchor (`crates/medulla-types/src/proof.rs`) — and the proof
//! receipt types (MEDULLA-DECISION-ENGINE-R652.10) anchored beside it
//! (MEDULLA-LEAN-JUSTIFICATION-R007 rule 2): one receipt type, one anchor,
//! no mirror. The justification wire carries the same receipt type the
//! evidence surface stores.
//!
//! A proof attaches to a served result (the `proof` response field, carried
//! unchanged through the hand-written Python client) or to a recorded claim
//! justification: MEDULLA-LEAN-JUSTIFICATION-R003 binds a machine-checked
//! proof as this shape — each premise is the theorem-statement digest plus
//! the toolchain-version string (record-normative; the SHA-256 of the
//! `lean --version` output is the deployment pin, an operational control
//! and not a stored field), and `generation` names the serving generation.
//! The R006 query instantiation keeps each premise a fact id plus revision;
//! the shape carries both instantiations without a second wire type (no
//! parallel proof surface). A stale serving generation refuses
//! `PROOF_GENERATION_STALE`; the claim is never silently dropped.

use crate::contract::ServerErrorCode;
use serde::{Deserialize, Serialize};

/// A proof attached to a served result or a recorded claim justification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Proof {
    /// The premises the proof rests on: a fact id plus revision for a query
    /// proof (MEDULLA-FEDERATED-QUERY-R006); the theorem-statement digest
    /// plus the toolchain-version string for a machine-checked justification
    /// (MEDULLA-LEAN-JUSTIFICATION-R003).
    pub premises: Vec<String>,
    /// The serving generation the proof was checked under. A read whose
    /// serving generation differs refuses `PROOF_GENERATION_STALE`.
    pub generation: String,
    /// The digests of the derivation rules the proof rests on; empty for a
    /// machine-checked justification, whose kernel check rests on the
    /// receipt's axioms rather than user rules.
    pub rule_digests: Vec<String>,
}

/// The connector workspace's check target — the `lean_check` arguments the
/// engine holds as references only (MEDULLA-LEAN-JUSTIFICATION-R001): the
/// project directory, the file and the declaration. The connector resolves
/// them and enforces its own workspace boundary; artifact ownership stays
/// with the connector (engine-written Lean source inside the connector
/// workspace violates ownership). `file` and `declaration` are empty when
/// the check covers the whole project.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CheckTarget {
    /// The connector workspace's project directory.
    pub project_dir: String,
    /// The file the check covers, relative to the project; empty for the
    /// whole project.
    pub file: String,
    /// The declaration the check covers; it needs `file`, and is empty for
    /// every theorem the covered scope holds.
    pub declaration: String,
}

/// The verdict of an external proof checker.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ProofVerdict {
    Pass,
    Fail,
}

/// The pinned closed checker vocabulary (MEDULLA-LEAN-JUSTIFICATION-R007
/// rule 3; MEDULLA-DECISION-ENGINE-R652.10): the `checker_id` values a
/// proof receipt may name. Initially exactly the lean-mcp connector's
/// `CHECKER_ID` (CONN-LEAN-MCP-R001). A receipt outside the vocabulary —
/// e.g. `lean4-kernel` — refuses `PROOF_RECEIPT_INVALID` at the evidence
/// write. The vocabulary changes with a release, not with configuration.
pub const PROOF_CHECKER_IDS: &[&str] = &["lean4"];

/// The axioms a machine-checked proof may rest on and still prove its
/// declaration (MEDULLA-DECISION-ENGINE-R652.11, MEDULLA-LEAN-JUSTIFICATION-R009).
/// A constant, not a knob: Lean names are case-sensitive and compare exactly,
/// and the set changes with a release.
pub const PROOF_STANDARD_AXIOMS: [&str; 3] = ["propext", "Classical.choice", "Quot.sound"];

/// Typed evidence that an external checker verified a formal declaration
/// (MEDULLA-DECISION-ENGINE-R652.10). Medulla never runs the checker: a
/// connector runs it and sends the receipt. Anchored here beside the R006
/// proof contract and re-exported from
/// `medulla_decision_statistical_types::claims` (MEDULLA-LEAN-JUSTIFICATION-
/// R007 rule 2): one receipt type, one anchor, no mirror — the
/// justification wire (`crates/medulla-query-types/src/justify_wire.rs`)
/// carries the same type the evidence surface stores, because the query
/// layer cannot reach the decision-statistical-types layer.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProofReceipt {
    pub checker_id: String,
    pub toolchain_version: String,
    pub declaration: String,
    /// SHA-256 of the checked artifact: 64 lower-case hex characters.
    pub artifact_digest: String,
    /// The axioms the proof depends on, sorted and deduplicated.
    pub axioms: Vec<String>,
    /// True when the proof holds an unfinished step.
    pub has_sorry: bool,
    pub verdict: ProofVerdict,
    /// The lowercase-hex SHA-256 of the theorem statement the checked job
    /// named (MEDULLA-LEAN-JUSTIFICATION-R008). Empty on a receipt recorded
    /// before the binding fields existed; such a receipt never proves.
    #[serde(default)]
    pub statement_digest: String,
    /// The checker's lowercase-hex SHA-256 of the declaration's elaborated
    /// type rendering; it must equal `statement_digest` (R008).
    #[serde(default)]
    pub type_digest: String,
    /// The lowercase-hex SHA-256 of the trimmed toolchain version the checker
    /// ran; the engine compares it with its own pinned record (R008).
    #[serde(default)]
    pub toolchain_digest: String,
    /// The checker's identifier of the run that produced the receipt (R008).
    #[serde(default)]
    pub checker_run_id: String,
}

impl ProofReceipt {
    /// Checks the receipt: every string field is non-empty, the digest is 64
    /// lower-case hex characters, the `checker_id` is a member of the pinned
    /// closed vocabulary [`PROOF_CHECKER_IDS`], and a `pass` verdict never
    /// carries `has_sorry`.
    pub fn check(&self) -> Result<(), ServerErrorCode> {
        let digest_ok = self.artifact_digest.len() == 64
            && self
                .artifact_digest
                .bytes()
                .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        if self.checker_id.is_empty()
            || self.toolchain_version.is_empty()
            || self.declaration.is_empty()
            || !digest_ok
        {
            return Err(ServerErrorCode::ProofReceiptInvalid);
        }
        if !PROOF_CHECKER_IDS.contains(&self.checker_id.as_str()) {
            return Err(ServerErrorCode::ProofReceiptInvalid);
        }
        if self.verdict == ProofVerdict::Pass && self.has_sorry {
            return Err(ServerErrorCode::ProofSorryPresent);
        }
        Ok(())
    }

    /// Whether the receipt is a well-formed pass with no unfinished step
    /// (MEDULLA-LEAN-JUSTIFICATION-R009): `check()` passes, the verdict is
    /// `pass` and `has_sorry` is false. The listing question of
    /// MEDULLA-DECISION-ENGINE-R652.13; it says nothing about the axioms.
    pub fn is_passing(&self) -> bool {
        self.check().is_ok() && self.verdict == ProofVerdict::Pass && !self.has_sorry
    }

    /// The ONE "is proven" predicate (MEDULLA-LEAN-JUSTIFICATION-R009,
    /// MEDULLA-DECISION-ENGINE-R652.11): the receipt is passing, its four
    /// binding fields are present, and every axiom it rests on is one of
    /// [`PROOF_STANDARD_AXIOMS`] (exact comparison). Proof binding and claim
    /// standing both ask this and nothing else.
    pub fn is_proven(&self) -> bool {
        self.is_passing()
            && !self.statement_digest.is_empty()
            && !self.type_digest.is_empty()
            && !self.toolchain_digest.is_empty()
            && !self.checker_run_id.is_empty()
            && self
                .axioms
                .iter()
                .all(|axiom| PROOF_STANDARD_AXIOMS.contains(&axiom.as_str()))
    }

    /// The receipt with `axioms` sorted and deduplicated.
    pub fn normalised(mut self) -> Self {
        self.axioms.sort();
        self.axioms.dedup();
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // The R006 shape round-trips through the wire unchanged: the served
    // `proof` field and the hand-written Python client preserve it. The
    // premises carry the R003 instantiation (theorem-statement digest +
    // the toolchain-version string, record-normative: the SHA-256 of the
    // `lean --version` output is the deployment pin, not a stored premise).
    #[test]
    fn proof_round_trips_through_the_wire() {
        let proof = Proof {
            premises: vec![
                "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c".to_string(),
                "Lean 4.0.0-test".to_string(),
            ],
            generation: "gen-1".to_string(),
            rule_digests: Vec::new(),
        };
        let wire = serde_json::to_string(&proof).unwrap();
        let back: Proof = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, proof);
    }

    /// A passing, sorry-free receipt carrying every binding field, over the
    /// standard axioms.
    fn bound_receipt() -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: "Lean 4.0.0-test".to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["Quot.sound".to_string(), "propext".to_string()],
            has_sorry: false,
            verdict: ProofVerdict::Pass,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R009
    // One predicate: pass, no sorry, a well-formed receipt, every binding
    // field present, and only the standard axioms (exact, case-sensitive).
    #[test]
    fn is_proven_needs_pass_no_sorry_bindings_and_standard_axioms() {
        assert!(bound_receipt().is_proven());
        let user_axiom = ProofReceipt {
            axioms: vec!["propext".to_string(), "My.axiom".to_string()],
            ..bound_receipt()
        };
        assert!(user_axiom.is_passing());
        assert!(!user_axiom.is_proven(), "a user axiom never proves");
        let lower = ProofReceipt {
            axioms: vec!["quot.sound".to_string()],
            ..bound_receipt()
        };
        assert!(!lower.is_proven(), "axiom names compare exactly");
        let failing = ProofReceipt {
            verdict: ProofVerdict::Fail,
            ..bound_receipt()
        };
        assert!(!failing.is_passing() && !failing.is_proven());
        let sorry = ProofReceipt {
            has_sorry: true,
            verdict: ProofVerdict::Fail,
            ..bound_receipt()
        };
        assert!(!sorry.is_proven());
        let malformed = ProofReceipt {
            artifact_digest: "not-hex".to_string(),
            ..bound_receipt()
        };
        assert!(!malformed.is_passing() && !malformed.is_proven());
        for unbound in [
            ProofReceipt {
                statement_digest: String::new(),
                ..bound_receipt()
            },
            ProofReceipt {
                type_digest: String::new(),
                ..bound_receipt()
            },
            ProofReceipt {
                toolchain_digest: String::new(),
                ..bound_receipt()
            },
            ProofReceipt {
                checker_run_id: String::new(),
                ..bound_receipt()
            },
        ] {
            assert!(unbound.is_passing());
            assert!(!unbound.is_proven(), "an unbound receipt never proves");
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R009
    // A receipt recorded before the binding fields existed decodes, and
    // reads unproven.
    #[test]
    fn a_receipt_without_binding_fields_decodes_and_never_proves() {
        let legacy = r#"{"checker_id":"lean4","toolchain_version":"Lean 4.0.0-test","declaration":"d","artifact_digest":"abababababababababababababababababababababababababababababababab","axioms":["propext"],"has_sorry":false,"verdict":"pass"}"#;
        let receipt: ProofReceipt = serde_json::from_str(legacy).unwrap();
        assert!(receipt.is_passing());
        assert!(!receipt.is_proven());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R007
    // The checker vocabulary is pinned: `lean4-kernel` refuses
    // PROOF_RECEIPT_INVALID and `lean4` passes.
    #[test]
    fn receipt_check_pins_the_checker_vocabulary() {
        assert_eq!(bound_receipt().check(), Ok(()));
        let drift = ProofReceipt {
            checker_id: "lean4-kernel".to_string(),
            ..bound_receipt()
        };
        assert_eq!(drift.check(), Err(ServerErrorCode::ProofReceiptInvalid));
    }
}
