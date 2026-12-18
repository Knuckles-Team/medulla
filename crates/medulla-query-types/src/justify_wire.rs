//! The served justification wire types (MEDULLA-LEAN-JUSTIFICATION-R002/R003):
//! the body of `Method::JustifyClaim`. Pure serde; the justification pass is
//! `medulla_prover::dispatch`, the receipt type is the one anchored at
//! `medulla_types::proof` (MEDULLA-LEAN-JUSTIFICATION-R007 rule 2 — one
//! receipt type, one anchor, no mirror: the query layer cannot reach the
//! decision-statistical-types layer, and a mirrored receipt would be a second
//! wire shape), and the bound proof shape is the R006 proof contract
//! (`medulla_types::proof::Proof`) — no second wire shape.

use medulla_types::proof::{CheckTarget, Proof, ProofReceipt};
use serde::{Deserialize, Serialize};

/// The claim's formalized content as the served justification request carries
/// it (MEDULLA-LEAN-JUSTIFICATION-R002): the wire mirror of the dispatch
/// pass's `ClaimContent`. Only [`JustifyClaimContent::Theorem`] is a
/// formalization the backend admits; every other shape refuses
/// `CLAIM_NOT_DECIDABLE` without a backend invocation, and the claim's
/// evidence class is left unchanged. A [`JustifyClaimContent::Theorem`]
/// exists only once its formalization is reviewed — a previewed
/// natural-language candidate is never decided (spec non-goal).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum JustifyClaimContent {
    /// A reviewed formalization the backend admits: a theorem statement plus
    /// the connector workspace's check target — the `lean_check` arguments
    /// (MEDULLA-LEAN-JUSTIFICATION-R001), which the engine holds as
    /// references only and passes through unchanged.
    Theorem {
        /// The formalized theorem statement the backend admits and checks.
        theorem_statement: String,
        /// The connector workspace's check target: the project directory,
        /// the file and the declaration. The connector resolves them and
        /// enforces its own workspace boundary; artifact ownership stays
        /// with the connector.
        check_target: CheckTarget,
    },
    /// A testimony record: never sent to the backend (R002/T-005).
    Testimony,
    /// An empirical measurement: never sent to the backend (R002/T-005).
    Measurement,
    /// An unformalized natural-language statement: at most a previewed
    /// formalization candidate, never decided (R002 non-goal).
    NaturalLanguage,
}

/// The result of one served justification (MEDULLA-LEAN-JUSTIFICATION-R003):
/// the claim that was justified, the connector's receipt verbatim — the
/// receipt always rides the result, so a failing or `sorry` receipt surfaces
/// for recording (R007 rule 5) — and the checked proof bound as the R006
/// proof contract. The proof binds ONLY from a passing, `sorry`-free
/// receipt: a failing receipt, a `sorry` receipt or a check that bound no
/// proof ride without one, and no surface reports the claim proven from
/// them. A refusal is never a result — it is the typed `Response::err` code
/// (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`, `PROVER_UNAVAILABLE`,
/// `PROOF_DIGEST_MISMATCH`, `PROOF_GENERATION_STALE`), or the connector's
/// own tool-level code passed through to the caller unchanged
/// (MEDULLA-LEAN-JUSTIFICATION-R001) — and the claim's prior justification
/// state is served unchanged (plan decision D4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct JustifyClaimResult {
    /// The claim that was justified.
    pub claim_id: String,
    /// The connector's receipt, verbatim: it always rides the result (the
    /// receipt is the canonical record, R007 rule 1).
    pub receipt: ProofReceipt,
    /// The checked proof bound as the R006 proof contract
    /// (MEDULLA-FEDERATED-QUERY-R006): each premise is the theorem-statement
    /// digest plus the toolchain-version string (record-normative — the
    /// SHA-256 of the `lean --version` output is the deployment pin, an
    /// operational control and not a stored field, R007), `generation`
    /// names the serving generation the proof was checked under, and
    /// `rule_digests` is empty — the kernel check rests on the receipt's
    /// axioms, not user derivation rules. Absent unless the receipt is
    /// passing and `sorry`-free.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<Proof>,
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_types::proof::ProofVerdict;

    /// The decidable statement the served stub door checks, and the digest it
    /// binds to (the SHA-256 of `2 + 2 = 4`).
    const STATEMENT_DIGEST: &str =
        "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c";
    /// The stub toolchain version string, record-normative (R007).
    const TOOLCHAIN_VERSION: &str = "Lean 4.0.0-test";

    /// The connector's receipt for a passing check of the decidable
    /// statement: the seven fields, the pinned checker vocabulary, and the
    /// connector's real audit set — the three standard axioms `#print
    /// axioms` reports for it (the connector is the sole axiom source, R007
    /// rule 4; this is the comparison set, never a fabricated fixture).
    fn receipt(verdict: ProofVerdict, has_sorry: bool) -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: TOOLCHAIN_VERSION.to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec![
                "propext".to_string(),
                "Classical.choice".to_string(),
                "Quot.sound".to_string(),
            ],
            has_sorry,
            verdict,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    fn target() -> CheckTarget {
        CheckTarget {
            project_dir: "/connector-workspace/lean".to_string(),
            file: "Arith.lean".to_string(),
            declaration: "arith_two_plus_two".to_string(),
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // The served justification result round-trips through the wire unchanged:
    // the receipt rides and the bound R006 proof survives serde exactly. A
    // failing, `sorry`-marked receipt rides too, with no proof bound: the
    // wire omits `proof` and the receipt is recorded as-is (R007 rule 5).
    #[test]
    fn justification_result_round_trips_through_the_wire() {
        let result = JustifyClaimResult {
            claim_id: "claim-arith".to_string(),
            receipt: receipt(ProofVerdict::Pass, false),
            proof: Some(Proof {
                premises: vec![STATEMENT_DIGEST.to_string(), TOOLCHAIN_VERSION.to_string()],
                generation: "gen-1".to_string(),
                rule_digests: Vec::new(),
            }),
        };
        let wire = serde_json::to_string(&result).unwrap();
        let back: JustifyClaimResult = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, result);
        assert!(wire.contains("\"receipt\""));
        assert!(wire.contains("\"proof\""));

        // A sorry receipt: verdict fail with the marker, riding as-is; no
        // proof binds, and the wire omits the field.
        let sorry = JustifyClaimResult {
            claim_id: "claim-arith".to_string(),
            receipt: receipt(ProofVerdict::Fail, true),
            proof: None,
        };
        let wire = serde_json::to_string(&sorry).unwrap();
        assert!(!wire.contains("\"proof\""));
        assert!(wire.contains("\"has_sorry\":true"));
        let back: JustifyClaimResult = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, sorry);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R002
    // The content wire mirror carries its tag and the connector check target
    // verbatim (the theorem shape and a refused shape).
    #[test]
    fn content_wire_mirror_carries_the_check_target() {
        let theorem = serde_json::to_string(&JustifyClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            check_target: target(),
        })
        .unwrap();
        assert_eq!(
            theorem,
            r#"{"kind":"theorem","theorem_statement":"2 + 2 = 4","check_target":{"project_dir":"/connector-workspace/lean","file":"Arith.lean","declaration":"arith_two_plus_two"}}"#
        );
        let testimony = serde_json::to_string(&JustifyClaimContent::Testimony).unwrap();
        assert_eq!(testimony, r#"{"kind":"testimony"}"#);
    }
}
