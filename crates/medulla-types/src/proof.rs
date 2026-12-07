//! The R006 proof contract: `Proof{premises, generation, rule_digests}`
//! (MEDULLA-FEDERATED-QUERY-R006) — the ONE proof shape, created here at
//! its cited anchor (`crates/medulla-types/src/proof.rs`).
//!
//! A proof attaches to a served result (the `proof` response field, carried
//! unchanged through the hand-written Python client) or to a recorded claim
//! justification: MEDULLA-LEAN-JUSTIFICATION-R003 binds a machine-checked
//! proof as this shape — each premise is the theorem-statement digest plus
//! the toolchain digest, and `generation` names the serving generation. The
//! R006 query instantiation keeps each premise a fact id plus revision; the
//! shape carries both instantiations without a second wire type (no parallel
//! proof surface). A stale serving generation refuses
//! `PROOF_GENERATION_STALE`; the claim is never silently dropped.

use serde::{Deserialize, Serialize};

/// A proof attached to a served result or a recorded claim justification.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct Proof {
    /// The premises the proof rests on: a fact id plus revision for a query
    /// proof (MEDULLA-FEDERATED-QUERY-R006); the theorem-statement digest
    /// plus the toolchain digest for a machine-checked justification
    /// (MEDULLA-LEAN-JUSTIFICATION-R003).
    pub premises: Vec<String>,
    /// The serving generation the proof was checked under. A read whose
    /// serving generation differs refuses `PROOF_GENERATION_STALE`.
    pub generation: String,
    /// The digests of the derivation rules the proof rests on; empty for a
    /// machine-checked justification, whose kernel check rests on the
    /// toolchain's standard axioms rather than user rules.
    pub rule_digests: Vec<String>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // The R006 shape round-trips through the wire unchanged: the served
    // `proof` field and the hand-written Python client preserve it. The
    // premises carry the R003 instantiation (theorem-statement digest +
    // toolchain digest, the digests of a decidable arithmetic claim).
    #[test]
    fn proof_round_trips_through_the_wire() {
        let proof = Proof {
            premises: vec![
                "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c".to_string(),
                "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46".to_string(),
            ],
            generation: "gen-1".to_string(),
            rule_digests: Vec::new(),
        };
        let wire = serde_json::to_string(&proof).unwrap();
        let back: Proof = serde_json::from_str(&wire).unwrap();
        assert_eq!(back, proof);
    }
}
