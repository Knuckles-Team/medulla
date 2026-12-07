//! Proof payloads in `ConnectorPack.Import`
//! (MEDULLA-LEAN-JUSTIFICATION-R005).
//!
//! A pack carries machine-checked justifications as TYPED INDIVIDUALS in its
//! ontology entries: one proof-payload individual type in the pack vocabulary
//! ([`PROOF_PAYLOAD_CLASS`], under the one ontology base), each naming its
//! claim IRI, the formalized theorem statement, the claimed theorem-statement
//! digest, the claimed toolchain digest and the reference to the checked
//! proof artifact. At import the engine verifies each payload's digests
//! against the registered backend (R001) through [`verify_proof_payloads`]:
//! ONE function, not a second validation path — one batched backend
//! invocation metered through the ONE derivation-step counter family (R004),
//! then per-payload digest verification against the digests the backend
//! binds. A mismatch refuses the payload `PROOF_DIGEST_MISMATCH` and the pack
//! imports without that justification; an unverified payload never becomes a
//! `PROVEN` justification, and a pack with no proof payloads verifies nothing
//! and invokes no backend work.

use medulla_reasoner::owl::{DerivationBudget, StepMeter};

use crate::port::{CheckRequest, ProverBackend, ProverRefusal};

/// The proof-payload individual type in the pack vocabulary
/// (MEDULLA-LEAN-JUSTIFICATION-R005): one class, under the one ontology base,
/// that a pack's ontology entries type their proof payload individuals with.
pub const PROOF_PAYLOAD_CLASS: &str = medulla_types::ontology_iri!("prover#ProofPayload");

/// The payload property naming the claim IRI the payload justifies.
pub const PROOF_PAYLOAD_CLAIM: &str = medulla_types::ontology_iri!("prover#claim");

/// The payload property naming the formalized theorem statement the backend
/// checks: the R001 check contract takes the statement itself — a claimed
/// digest alone cannot be checked — and the claimed digest is what the
/// verification verifies against.
pub const PROOF_PAYLOAD_STATEMENT: &str = medulla_types::ontology_iri!("prover#theoremStatement");

/// The payload property naming the claimed theorem-statement digest.
pub const PROOF_PAYLOAD_THEOREM_DIGEST: &str = medulla_types::ontology_iri!("prover#theoremDigest");

/// The payload property naming the claimed toolchain digest: the digest the
/// payload claims its proof was checked under, verified against the
/// registered backend's verified toolchain (R001).
pub const PROOF_PAYLOAD_TOOLCHAIN_DIGEST: &str =
    medulla_types::ontology_iri!("prover#toolchainDigest");

/// The payload property referencing the checked proof artifact.
pub const PROOF_PAYLOAD_ARTIFACT: &str = medulla_types::ontology_iri!("prover#proofArtifact");

/// One proof payload individual a pack declares (MEDULLA-
/// LEAN-JUSTIFICATION-R005): the claim IRI, the formalized theorem
/// statement, the claimed theorem-statement digest, the claimed toolchain
/// digest, and the reference to the checked proof artifact.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofPayload {
    /// The IRI of the claim this payload justifies.
    pub claim_iri: String,
    /// The formalized theorem statement the backend checks.
    pub theorem_statement: String,
    /// The claimed theorem-statement digest (lowercase-hex SHA-256).
    pub theorem_digest: String,
    /// The claimed toolchain digest (lowercase-hex SHA-256).
    pub toolchain_digest: String,
    /// The reference to the checked proof artifact.
    pub artifact_ref: String,
}

/// The verified digest record of one proof payload: the digests the backend
/// bound, which on success are exactly the digests the payload claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadVerification {
    /// The IRI of the claim the payload justifies.
    pub claim_iri: String,
    /// The verified theorem-statement digest.
    pub theorem_digest: String,
    /// The verified toolchain digest.
    pub toolchain_digest: String,
}

/// Verify a batch of proof payload individuals against the registered
/// backend (MEDULLA-LEAN-JUSTIFICATION-R005): ONE function, not a second
/// validation path. The whole batch rides ONE batched backend invocation
/// (the port's batch contract — as few kernel invocations as the backend can
/// manage), metered through the ONE derivation-step counter family with the
/// knob-bounded step value exactly like the justification pass (R004): one
/// step per invocation, spent budget refuses every payload and the backend
/// is never invoked.
///
/// Per payload the digests the backend binds are verified against the
/// digests the payload claims: a payload whose theorem-statement digest or
/// toolchain digest does not verify — or whose proof the kernel rejects —
/// refuses `PROOF_DIGEST_MISMATCH`; a backend crash, timeout or absent
/// toolchain refuses `PROVER_UNAVAILABLE` and leaves every payload unverified.
/// An unverified payload is never a proof: the result is the typed refusal,
/// never a silent success. The results are parallel to `payloads`.
pub fn verify_proof_payloads(
    payloads: &[ProofPayload],
    backend: &dyn ProverBackend,
    max_steps: u64,
) -> Vec<Result<PayloadVerification, ProverRefusal>> {
    // A pack with zero proof payloads verifies nothing: no backend work, no
    // error (the edge case the spec names — an empty justification set).
    if payloads.is_empty() {
        return Vec::new();
    }
    // R004: the backend work is metered through the ONE derivation-step
    // counter family — one step per batched invocation, bounded by the knob
    // value. No second counter, no second budget type.
    let budget = DerivationBudget::new(max_steps);
    let mut meter = StepMeter::limited(budget);
    if !meter.charge() {
        return payloads
            .iter()
            .map(|_| Err(ProverRefusal::budget_exceeded()))
            .collect();
    }
    let requests: Vec<CheckRequest> = payloads
        .iter()
        .map(|payload| CheckRequest {
            claim_id: payload.claim_iri.clone(),
            theorem_statement: payload.theorem_statement.clone(),
            proof_artifact: payload.artifact_ref.clone(),
            max_steps,
        })
        .collect();
    backend
        .check_batch(&requests)
        .into_iter()
        .zip(payloads)
        .map(|(result, payload)| match result {
            // The digests the backend binds are the digests the payload
            // claimed: verified, and only then recorded.
            Ok(check)
                if check.checked
                    && check.theorem_digest == payload.theorem_digest
                    && check.toolchain_digest == payload.toolchain_digest =>
            {
                Ok(PayloadVerification {
                    claim_iri: payload.claim_iri.clone(),
                    theorem_digest: check.theorem_digest,
                    toolchain_digest: check.toolchain_digest,
                })
            }
            // A kernel rejection of the batch's proofs, or a payload whose
            // claimed digest does not verify against the backend: a mismatch
            // refuses the payload, never a silent full proof (R003/D4).
            Ok(_) => Err(ProverRefusal::digest_mismatch()),
            Err(refusal) => Err(refusal),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::port::{ProofCheck, ProverRefusalCode};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A test-only backend implementing the port: it counts the batched
    /// invocations that reached it. The checked-proof path is exercised
    /// through this double in unit tests; the production registry still
    /// refuses a second adapter.
    #[derive(Default)]
    struct CountingBatchBackend {
        batches: AtomicUsize,
    }

    impl CountingBatchBackend {
        fn new() -> Self {
            Self {
                batches: AtomicUsize::new(0),
            }
        }

        fn batch_count(&self) -> usize {
            self.batches.load(Ordering::SeqCst)
        }
    }

    impl ProverBackend for CountingBatchBackend {
        fn check(&self, request: &CheckRequest) -> Result<ProofCheck, ProverRefusal> {
            self.check_batch(std::slice::from_ref(request))
                .into_iter()
                .next()
                .expect("a batch of one answers")
        }

        fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, ProverRefusal>> {
            self.batches.fetch_add(1, Ordering::SeqCst);
            requests
                .iter()
                .map(|request| {
                    Ok(ProofCheck {
                        theorem_digest: format!("digest-of:{}", request.theorem_statement),
                        toolchain_digest: "lean4-stable".to_string(),
                        premises: vec![request.claim_id.clone()],
                        checked: true,
                    })
                })
                .collect()
        }
    }

    /// A double that refuses every batch `PROVER_UNAVAILABLE` (the absent
    /// toolchain shape): the payloads stay unverified.
    struct UnavailableBackend;

    impl ProverBackend for UnavailableBackend {
        fn check(&self, _request: &CheckRequest) -> Result<ProofCheck, ProverRefusal> {
            Err(ProverRefusal::unavailable())
        }

        fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, ProverRefusal>> {
            requests
                .iter()
                .map(|_| Err(ProverRefusal::unavailable()))
                .collect()
        }
    }

    fn payload(claim: &str, statement: &str, theorem_digest: &str) -> ProofPayload {
        ProofPayload {
            claim_iri: claim.to_string(),
            theorem_statement: statement.to_string(),
            theorem_digest: theorem_digest.to_string(),
            toolchain_digest: "lean4-stable".to_string(),
            artifact_ref: "rfl".to_string(),
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves T-003's import half: a payload whose claimed digests are the
    // ones the backend binds verifies, and the whole batch rides ONE
    // batched invocation.
    #[test]
    fn matching_digests_verify_through_one_batched_invocation() {
        let backend = CountingBatchBackend::new();
        let payloads = vec![
            payload("claim:a", "2 + 2 = 4", "digest-of:2 + 2 = 4"),
            payload("claim:b", "1 + 1 = 2", "digest-of:1 + 1 = 2"),
        ];
        let results = verify_proof_payloads(&payloads, &backend, 100);
        assert_eq!(backend.batch_count(), 1);
        assert_eq!(results.len(), 2);
        let verified = results[0].as_ref().expect("the first payload verifies");
        assert_eq!(verified.claim_iri, "claim:a");
        assert_eq!(verified.theorem_digest, "digest-of:2 + 2 = 4");
        assert_eq!(verified.toolchain_digest, "lean4-stable");
        assert!(results[1].is_ok());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the mismatch half of T-008's import refusal: a payload whose
    // claimed digest does not verify against the backend refuses
    // PROOF_DIGEST_MISMATCH, and its valid sibling still verifies.
    #[test]
    fn a_digest_that_does_not_verify_refuses_the_payload() {
        let backend = CountingBatchBackend::new();
        let payloads = vec![
            payload("claim:a", "2 + 2 = 4", "digest-of:2 + 2 = 4"),
            payload("claim:b", "1 + 1 = 2", "0".repeat(64).as_str()),
        ];
        let results = verify_proof_payloads(&payloads, &backend, 100);
        assert!(results[0].is_ok());
        let refusal = results[1]
            .as_ref()
            .expect_err("the mismatched payload refuses");
        assert_eq!(refusal.code, ProverRefusalCode::ProofDigestMismatch);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the claimed toolchain digest verifies against the registered
    // backend's toolchain: a payload claiming another toolchain's digest
    // refuses even though its theorem digest verifies.
    #[test]
    fn a_claimed_toolchain_that_does_not_verify_refuses_the_payload() {
        let backend = CountingBatchBackend::new();
        let mut payload = payload("claim:a", "2 + 2 = 4", "digest-of:2 + 2 = 4");
        payload.toolchain_digest = "0".repeat(64);
        let refusal = verify_proof_payloads(&[payload], &backend, 100)
            .into_iter()
            .next()
            .expect("a result per payload")
            .expect_err("the payload refuses");
        assert_eq!(refusal.code, ProverRefusalCode::ProofDigestMismatch);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the fail-closed shape (R001/D4): an absent or crashing backend
    // refuses every payload PROVER_UNAVAILABLE and leaves them all
    // unverified — no payload silently verifies.
    #[test]
    fn an_unavailable_backend_leaves_every_payload_unverified() {
        let payloads = vec![payload("claim:a", "2 + 2 = 4", "d1")];
        let results = verify_proof_payloads(&payloads, &UnavailableBackend, 100);
        let refusal = results
            .into_iter()
            .next()
            .expect("a result per payload")
            .expect_err("the payload refuses");
        assert_eq!(refusal.code, ProverRefusalCode::ProverUnavailable);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the budget discipline rides the ONE counter family (R004): a
    // spent budget refuses every payload and the backend is never invoked.
    #[test]
    fn an_exhausted_budget_refuses_without_invoking_the_backend() {
        let backend = CountingBatchBackend::new();
        let payloads = vec![
            payload("claim:a", "2 + 2 = 4", "d1"),
            payload("claim:b", "1 + 1 = 2", "d2"),
        ];
        let results = verify_proof_payloads(&payloads, &backend, 0);
        assert_eq!(backend.batch_count(), 0);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| matches!(
            result,
            Err(refusal) if refusal.code == ProverRefusalCode::ProverBudgetExceeded
        )));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the empty edge case: a pack with zero proof payloads verifies
    // nothing and invokes no backend work — an empty justification set, not
    // an error.
    #[test]
    fn an_empty_pack_never_invokes_the_backend() {
        let backend = CountingBatchBackend::new();
        let results = verify_proof_payloads(&[], &backend, 100);
        assert!(results.is_empty());
        assert_eq!(backend.batch_count(), 0);
    }
}
