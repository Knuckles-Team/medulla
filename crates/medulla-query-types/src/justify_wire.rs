//! The served justification wire types (MEDULLA-LEAN-JUSTIFICATION-R002/R003):
//! the body of `Method::JustifyClaim`. Pure serde; the justification pass is
//! `medulla_prover::dispatch` and the bound proof shape is the R006 proof
//! contract (`medulla_types::proof::Proof`) — no second wire shape.

use medulla_types::proof::Proof;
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
    /// the reference to its checked proof artifact.
    Theorem {
        /// The formalized theorem statement the backend admits and checks.
        theorem_statement: String,
        /// The reference to the checked proof artifact.
        proof_artifact: String,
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
/// the claim that was justified and the checked proof bound as the R006 proof
/// contract. A refusal is never a result — it is the typed `Response::err`
/// code (`CLAIM_NOT_DECIDABLE`, `PROVER_BUDGET_EXCEEDED`, `PROVER_UNAVAILABLE`,
/// `PROOF_DIGEST_MISMATCH`, `PROOF_GENERATION_STALE`), and the claim's prior
/// justification state is served unchanged (plan decision D4).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct JustifyClaimResult {
    /// The claim that was justified.
    pub claim_id: String,
    /// The checked proof bound as the R006 proof contract
    /// (MEDULLA-FEDERATED-QUERY-R006): each premise is the theorem-statement
    /// digest plus the toolchain digest, and `generation` names the serving
    /// generation the proof was checked under.
    pub proof: Proof,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // The served justification result round-trips through the wire unchanged:
    // the bound R006 proof survives serde exactly, and the content wire
    // mirror carries its tag (the theorem shape and a refused shape).
    #[test]
    fn justification_result_round_trips_through_the_wire() {
        let result = JustifyClaimResult {
            claim_id: "claim-arith".to_string(),
            proof: Proof {
                premises: vec![
                    "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
                        .to_string(),
                    "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
                        .to_string(),
                ],
                generation: "gen-1".to_string(),
                rule_digests: Vec::new(),
            },
        };
        let wire = serde_json::to_string(&result).unwrap();
        let back: JustifyClaimResult = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, result);

        let theorem = serde_json::to_string(&JustifyClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            proof_artifact: "rfl".to_string(),
        })
        .unwrap();
        assert_eq!(
            theorem,
            r#"{"kind":"theorem","theorem_statement":"2 + 2 = 4","proof_artifact":"rfl"}"#
        );
        let testimony = serde_json::to_string(&JustifyClaimContent::Testimony).unwrap();
        assert_eq!(testimony, r#"{"kind":"testimony"}"#);
    }
}
