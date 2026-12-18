//! Proof payloads in `ConnectorPack.Import`
//! (MEDULLA-LEAN-JUSTIFICATION-R005).
//!
//! A pack carries machine-checked justifications as TYPED INDIVIDUALS in its
//! ontology entries: one proof-payload individual type in the pack vocabulary
//! ([`PROOF_PAYLOAD_CLASS`], under the one ontology base), each naming its
//! claim IRI ([`PROOF_PAYLOAD_CLAIM`]), the formalized theorem statement
//! ([`PROOF_PAYLOAD_STATEMENT`]), the claimed theorem-statement digest
//! ([`PROOF_PAYLOAD_THEOREM_DIGEST`]), the claimed toolchain digest
//! ([`PROOF_PAYLOAD_TOOLCHAIN_DIGEST`]) and the connector workspace's check
//! target ([`PROOF_PAYLOAD_PROJECT_DIR`], [`PROOF_PAYLOAD_FILE`],
//! [`PROOF_PAYLOAD_DECLARATION`] — the `lean_check` arguments, R001). At
//! import the engine verifies each payload through [`verify_proof_payloads`]:
//! ONE function, not a second validation path — ONE batched backend
//! invocation metered through the ONE derivation-step counter family (R004),
//! then per-payload digest verification against what the connector's check
//! reports: the claimed theorem-statement digest against the SHA-256 of the
//! statement the payload names, and the claimed toolchain digest against the
//! SHA-256 of the receipt's trimmed toolchain-version string. A mismatch
//! refuses the payload `PROOF_DIGEST_MISMATCH` and the pack imports without
//! that justification.
//!
//! A payload whose check does not come back as a passing, `sorry`-free
//! receipt never becomes a `PROVEN` justification
//! ([`ProofPayloadFailure::ReceiptNotPassing`]): the pack imports without
//! that justification and the warning names the payload through the
//! proof-payload warning channel — `PROOF_DIGEST_MISMATCH` stays reserved
//! for actual digest mismatches, and a failing receipt is never laundered
//! into a proof (R007 rule 5). The connector's own tool-level refusals pass
//! through as [`ProofPayloadFailure::Connector`], verbatim — never a prover
//! refusal code. An unverified payload never becomes a `PROVEN`
//! justification; a pack with zero proof payloads imports with an empty
//! justification set, not an error, and invokes no backend work.

use medulla_reasoner::owl::{DerivationBudget, StepMeter};
use medulla_types::proof::CheckTarget;

use crate::lean_adapter::{theorem_digest, toolchain_version_digest};
use crate::port::{
    CheckFailure, CheckRequest, ConnectorRefusal, ProofCheck, ProverBackend, ProverRefusal,
};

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

/// The payload property naming the claimed toolchain digest: the SHA-256 of
/// the receipt's trimmed toolchain-version string the payload claims its
/// proof was checked under (R005/R007: the version string is
/// record-normative; its SHA-256 is the deployment pin convention).
pub const PROOF_PAYLOAD_TOOLCHAIN_DIGEST: &str =
    medulla_types::ontology_iri!("prover#toolchainDigest");

/// The payload property naming the connector workspace's project directory —
/// the first `lean_check` argument (R001/R005).
pub const PROOF_PAYLOAD_PROJECT_DIR: &str = medulla_types::ontology_iri!("prover#projectDir");

/// The payload property naming the file the check covers, relative to the
/// project — the second `lean_check` argument (R001/R005); empty for the
/// whole project.
pub const PROOF_PAYLOAD_FILE: &str = medulla_types::ontology_iri!("prover#file");

/// The payload property naming the declaration the check covers — the third
/// `lean_check` argument (R001/R005); it needs the file, and is empty for
/// every theorem the covered scope holds.
pub const PROOF_PAYLOAD_DECLARATION: &str = medulla_types::ontology_iri!("prover#declaration");

/// One proof payload individual a pack declares (MEDULLA-
/// LEAN-JUSTIFICATION-R005): the claim IRI, the formalized theorem
/// statement, the claimed theorem-statement digest, the claimed toolchain
/// digest, and the connector workspace's check target — the `lean_check`
/// arguments, held as references only; artifact ownership stays with the
/// connector (R001).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProofPayload {
    /// The IRI of the claim this payload justifies.
    pub claim_iri: String,
    /// The formalized theorem statement the backend checks.
    pub theorem_statement: String,
    /// The claimed theorem-statement digest (lowercase-hex SHA-256 of the
    /// statement).
    pub theorem_digest: String,
    /// The claimed toolchain digest (lowercase-hex SHA-256 of the receipt's
    /// trimmed toolchain-version string).
    pub toolchain_digest: String,
    /// The connector workspace's check target the backend checks against.
    pub check_target: CheckTarget,
}

/// The verified digest record of one proof payload: the digests the
/// verification bound, which on success are exactly the digests the payload
/// claimed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PayloadVerification {
    /// The IRI of the claim the payload justifies.
    pub claim_iri: String,
    /// The verified theorem-statement digest.
    pub theorem_digest: String,
    /// The verified toolchain digest.
    pub toolchain_digest: String,
}

/// Why one proof payload did not verify (MEDULLA-
/// LEAN-JUSTIFICATION-R005/R007): the engine's typed refusal, the
/// connector's own tool-level refusal passed through verbatim, or a check
/// that answered with a receipt which is not passing and `sorry`-free. The
/// three never mix: a failing receipt is never laundered into a proof and
/// never refused `PROOF_DIGEST_MISMATCH` (R007 rule 5 reserves that code
/// for actual digest mismatches).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProofPayloadFailure {
    /// The engine's typed refusal (the digest mismatch, the unavailable
    /// backend or the exhausted budget).
    Refusal(ProverRefusal),
    /// The connector's own tool-level refusal, verbatim (R001) — the
    /// payload's check target did not resolve; never a prover code.
    Connector(ConnectorRefusal),
    /// The check answered, but its receipt is not a passing, `sorry`-free
    /// receipt: a failing verdict, a `sorry` marker, a malformed receipt or
    /// no receipt at all. The payload never becomes a `PROVEN`
    /// justification, and the warning names it through the proof-payload
    /// warning channel — never `PROOF_DIGEST_MISMATCH` (R005/R007 rule 5).
    ReceiptNotPassing,
}

impl From<CheckFailure> for ProofPayloadFailure {
    fn from(failure: CheckFailure) -> Self {
        match failure {
            CheckFailure::Refusal(refusal) => Self::Refusal(refusal),
            CheckFailure::Connector(refusal) => Self::Connector(refusal),
        }
    }
}

impl std::fmt::Display for ProofPayloadFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refusal(refusal) => refusal.fmt(f),
            Self::Connector(refusal) => refusal.fmt(f),
            Self::ReceiptNotPassing => f.write_str(
                "the connector's check answered with a receipt that is not passing and sorry-free",
            ),
        }
    }
}

impl std::error::Error for ProofPayloadFailure {}

/// Verify a batch of proof payload individuals against the registered
/// backend (MEDULLA-LEAN-JUSTIFICATION-R005): ONE function, not a second
/// validation path. The whole batch rides ONE batched backend invocation
/// (the port's batch contract — as few kernel invocations as the backend can
/// manage), metered through the ONE derivation-step counter family with the
/// knob-bounded step value exactly like the justification pass (R004): one
/// step per invocation, spent budget refuses every payload and the backend
/// is never invoked.
///
/// Per payload the digests the verification binds are verified against the
/// digests the payload claims: the claimed theorem-statement digest against
/// the SHA-256 of the statement the payload names, and the claimed
/// toolchain digest against the SHA-256 of the receipt's trimmed
/// toolchain-version string the connector's check reports. A mismatch
/// refuses `PROOF_DIGEST_MISMATCH`; a payload whose check does not come
/// back as a passing, `sorry`-free receipt refuses
/// [`ProofPayloadFailure::ReceiptNotPassing`] — never with the digest code
/// (R007 rule 5). A backend refusal travels as the engine's typed refusal
/// or, for the connector's own tool-level refusals, verbatim (R001). An
/// unverified payload is never a proof: the result is the typed failure,
/// never a silent success. The results are parallel to `payloads`.
pub fn verify_proof_payloads(
    payloads: &[ProofPayload],
    backend: &dyn ProverBackend,
    max_steps: u64,
) -> Vec<Result<PayloadVerification, ProofPayloadFailure>> {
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
            .map(|_| {
                Err(ProofPayloadFailure::Refusal(
                    ProverRefusal::budget_exceeded(),
                ))
            })
            .collect();
    }
    let requests: Vec<CheckRequest> = payloads
        .iter()
        .map(|payload| CheckRequest {
            claim_id: payload.claim_iri.clone(),
            theorem_statement: payload.theorem_statement.clone(),
            check_target: payload.check_target.clone(),
            max_steps,
        })
        .collect();
    backend
        .check_batch(&requests)
        .into_iter()
        .zip(payloads)
        .map(|(result, payload)| verify_payload(&payload, result))
        .collect()
}

/// The per-payload verification (R005): a backend failure travels as the
/// engine's typed refusal or the connector's verbatim refusal; otherwise the
/// claimed digests verify against what the check reports, and the receipt
/// must be a passing, `sorry`-free receipt for the payload to become a
/// recorded justification.
fn verify_payload(
    payload: &ProofPayload,
    result: Result<ProofCheck, CheckFailure>,
) -> Result<PayloadVerification, ProofPayloadFailure> {
    let check = match result {
        Ok(check) => check,
        Err(failure) => return Err(ProofPayloadFailure::from(failure)),
    };
    // The claimed theorem-statement digest verifies against the SHA-256 the
    // check bound: the backend binds the statement the payload names, so
    // the claim and the bound digest are the two sides of one comparison —
    // a payload claiming another statement's digest refuses here.
    if payload.theorem_digest != check.theorem_digest {
        return Err(ProofPayloadFailure::Refusal(
            ProverRefusal::digest_mismatch(),
        ));
    }
    // The check answered with its receipt (R007 rule 5): without a receipt
    // there is no passing, sorry-free receipt, and the payload never becomes
    // a PROVEN justification.
    let Some(receipt) = check.receipt.as_ref() else {
        return Err(ProofPayloadFailure::ReceiptNotPassing);
    };
    // The claimed toolchain digest verifies against the SHA-256 of the
    // receipt's trimmed toolchain-version string.
    let verified_toolchain_digest = toolchain_version_digest(&receipt.toolchain_version);
    if verified_toolchain_digest != payload.toolchain_digest {
        return Err(ProofPayloadFailure::Refusal(
            ProverRefusal::digest_mismatch(),
        ));
    }
    // A passing, sorry-free, well-formed receipt in the pinned checker
    // vocabulary is what makes the payload a justification; anything else
    // refuses ReceiptNotPassing — never PROOF_DIGEST_MISMATCH (R005/R007).
    if !receipt.is_proven() {
        return Err(ProofPayloadFailure::ReceiptNotPassing);
    }
    // The digests the verification bound are the digests the payload
    // claimed: verified, and only then recorded.
    Ok(PayloadVerification {
        claim_iri: payload.claim_iri.clone(),
        theorem_digest: check.theorem_digest,
        toolchain_digest: verified_toolchain_digest,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::port::{CheckFailure, ProverRefusalCode};
    use medulla_types::proof::{ProofReceipt, ProofVerdict};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// The stub toolchain version the test receipts carry (the served stub
    /// door's canned receipt).
    const STUB_TOOLCHAIN_VERSION: &str = "Lean 4.0.0-test";

    /// A well-formed receipt in the pinned checker vocabulary: the
    /// connector's shape, a passing verdict, no sorry.
    fn receipt(verdict: ProofVerdict, has_sorry: bool) -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: STUB_TOOLCHAIN_VERSION.to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["propext".to_string()],
            has_sorry,
            verdict,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    /// A test-only backend implementing the port: it answers every request
    /// with a passing receipt-bound check and counts the batched invocations
    /// that reached it. The checked-proof path is exercised through this
    /// double in unit tests; the production registry still refuses a second
    /// adapter.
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
        fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
            self.check_batch(std::slice::from_ref(request))
                .into_iter()
                .next()
                .expect("a batch of one answers")
        }

        fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, CheckFailure>> {
            self.batches.fetch_add(1, Ordering::SeqCst);
            requests
                .iter()
                .map(|request| {
                    Ok(ProofCheck {
                        theorem_digest: theorem_digest(&request.theorem_statement),
                        receipt: Some(receipt(ProofVerdict::Pass, false)),
                    })
                })
                .collect()
        }
    }

    /// A double that refuses every batch `PROVER_UNAVAILABLE` (the absent
    /// door or pin shape): the payloads stay unverified.
    struct UnavailableBackend;

    impl ProverBackend for UnavailableBackend {
        fn check(&self, _request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
            Err(CheckFailure::Refusal(ProverRefusal::unavailable()))
        }

        fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, CheckFailure>> {
            requests
                .iter()
                .map(|_| Err(CheckFailure::Refusal(ProverRefusal::unavailable())))
                .collect()
        }
    }

    /// A payload for a decidable statement, claiming the digests the
    /// stub toolchain and the statement bind.
    fn payload(claim: &str, statement: &str) -> ProofPayload {
        ProofPayload {
            claim_iri: claim.to_string(),
            theorem_statement: statement.to_string(),
            theorem_digest: theorem_digest(statement),
            toolchain_digest: toolchain_version_digest(STUB_TOOLCHAIN_VERSION),
            check_target: CheckTarget {
                project_dir: "/connector-workspace/lean".to_string(),
                file: "Arith.lean".to_string(),
                declaration: "arith_two_plus_two".to_string(),
            },
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the import half of T-003: a payload whose claimed digests are
    // the ones the verification binds verifies, and the whole batch rides
    // ONE batched invocation.
    #[test]
    fn matching_digests_verify_through_one_batched_invocation() {
        let backend = CountingBatchBackend::new();
        let payloads = vec![
            payload("claim:a", "2 + 2 = 4"),
            payload("claim:b", "1 + 1 = 2"),
        ];
        let results = verify_proof_payloads(&payloads, &backend, 100);
        assert_eq!(backend.batch_count(), 1);
        assert_eq!(results.len(), 2);
        let verified = results[0].as_ref().expect("the first payload verifies");
        assert_eq!(verified.claim_iri, "claim:a");
        assert_eq!(verified.theorem_digest, theorem_digest("2 + 2 = 4"));
        assert_eq!(
            verified.toolchain_digest,
            toolchain_version_digest(STUB_TOOLCHAIN_VERSION)
        );
        assert!(results[1].is_ok());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the mismatch half of the bound refusal: a payload whose claimed
    // theorem-statement digest does not verify against the SHA-256 of the
    // statement it names refuses PROOF_DIGEST_MISMATCH, and its valid
    // sibling still verifies.
    #[test]
    fn a_digest_that_does_not_verify_refuses_the_payload() {
        let backend = CountingBatchBackend::new();
        let mut wrong = payload("claim:b", "1 + 1 = 2");
        wrong.theorem_digest = "0".repeat(64);
        let results =
            verify_proof_payloads(&[payload("claim:a", "2 + 2 = 4"), wrong], &backend, 100);
        assert!(results[0].is_ok());
        let failure = results[1]
            .as_ref()
            .expect_err("the mismatched payload refuses");
        assert!(matches!(
            failure,
            ProofPayloadFailure::Refusal(refusal)
                if refusal.code == ProverRefusalCode::ProofDigestMismatch
        ));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the claimed toolchain digest verifies against the receipt's
    // trimmed toolchain-version string the check reports: a payload claiming
    // another toolchain's digest refuses even though its theorem digest
    // verifies.
    #[test]
    fn a_claimed_toolchain_that_does_not_verify_refuses_the_payload() {
        let backend = CountingBatchBackend::new();
        let mut payload = payload("claim:a", "2 + 2 = 4");
        payload.toolchain_digest = "0".repeat(64);
        let failure = verify_proof_payloads(&[payload], &backend, 100)
            .into_iter()
            .next()
            .expect("a result per payload")
            .expect_err("the payload refuses");
        assert!(matches!(
            failure,
            ProofPayloadFailure::Refusal(refusal)
                if refusal.code == ProverRefusalCode::ProofDigestMismatch
        ));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005/R007 rule 5
    // proves a non-passing receipt never becomes a PROVEN justification and
    // is never refused PROOF_DIGEST_MISMATCH: a failing verdict and a
    // sorry-marked receipt both refuse ReceiptNotPassing, while their
    // claimed digests still verify.
    #[test]
    fn a_non_passing_receipt_never_verifies_as_proven() {
        struct FailingBackend {
            receipt: ProofReceipt,
        }
        impl ProverBackend for FailingBackend {
            fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
                Ok(ProofCheck {
                    theorem_digest: theorem_digest(&request.theorem_statement),
                    receipt: Some(self.receipt.clone()),
                })
            }
        }
        for receipt in [
            receipt(ProofVerdict::Fail, false),
            receipt(ProofVerdict::Fail, true),
        ] {
            let failure = verify_proof_payloads(
                &[payload("claim:a", "2 + 2 = 4")],
                &FailingBackend {
                    receipt: receipt.clone(),
                },
                100,
            )
            .into_iter()
            .next()
            .expect("a result per payload")
            .expect_err("the payload does not verify");
            assert_eq!(
                failure,
                ProofPayloadFailure::ReceiptNotPassing,
                "a {receipt:?} is not a passing, sorry-free receipt"
            );
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005/R001
    // proves the connector's tool-level refusal passes through the
    // verification verbatim — never a prover refusal code.
    #[test]
    fn a_connector_refusal_passes_through_unchanged() {
        struct OneShotConnectorRefusingBackend;
        impl ProverBackend for OneShotConnectorRefusingBackend {
            fn check(&self, _request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
                Err(CheckFailure::Connector(ConnectorRefusal::new(
                    "FILE_NOT_FOUND",
                    "the file does not exist",
                )))
            }
        }
        let failure = verify_proof_payloads(
            &[payload("claim:a", "2 + 2 = 4")],
            &OneShotConnectorRefusingBackend,
            100,
        )
        .into_iter()
        .next()
        .expect("a result per payload")
        .expect_err("the payload refuses");
        match failure {
            ProofPayloadFailure::Connector(refusal) => {
                assert_eq!(refusal.code, "FILE_NOT_FOUND");
                assert_eq!(refusal.detail.as_deref(), Some("the file does not exist"));
            }
            other => panic!("the connector's refusal never becomes a prover code: {other:?}"),
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005
    // proves the fail-closed shape (R001/D4): an absent or unreachable
    // backend refuses every payload PROVER_UNAVAILABLE and leaves them all
    // unverified — no payload silently verifies.
    #[test]
    fn an_unavailable_backend_leaves_every_payload_unverified() {
        let payloads = vec![payload("claim:a", "2 + 2 = 4")];
        let results = verify_proof_payloads(&payloads, &UnavailableBackend, 100);
        let failure = results
            .into_iter()
            .next()
            .expect("a result per payload")
            .expect_err("the payload refuses");
        assert!(matches!(
            failure,
            ProofPayloadFailure::Refusal(refusal)
                if refusal.code == ProverRefusalCode::ProverUnavailable
        ));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R005/R004
    // proves the budget discipline rides the ONE counter family (R004): a
    // spent budget refuses every payload and the backend is never invoked.
    #[test]
    fn an_exhausted_budget_refuses_without_invoking_the_backend() {
        let backend = CountingBatchBackend::new();
        let payloads = vec![
            payload("claim:a", "2 + 2 = 4"),
            payload("claim:b", "1 + 1 = 2"),
        ];
        let results = verify_proof_payloads(&payloads, &backend, 0);
        assert_eq!(backend.batch_count(), 0);
        assert_eq!(results.len(), 2);
        assert!(results.iter().all(|result| matches!(
            result,
            Err(ProofPayloadFailure::Refusal(refusal))
                if refusal.code == ProverRefusalCode::ProverBudgetExceeded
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
