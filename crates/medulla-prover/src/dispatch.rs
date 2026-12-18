//! The pure decidability dispatch of the justification pass
//! (MEDULLA-LEAN-JUSTIFICATION-R002).
//!
//! [`dispatch`] takes a claim from the epistemic layer — its identity, the
//! evidence class the epistemic layer holds for it, and its formalized
//! content — and dispatches ONLY claims whose content is a formalization
//! admitted by the backend ([`ClaimContent::Theorem`]: a reviewed theorem
//! statement plus the connector workspace's check target — the `lean_check`
//! arguments, held as references only). A claim whose content is an
//! empirical measurement, a testimony record, or an unformalized
//! natural-language statement is NEVER sent to the backend: the pass
//! refuses it `CLAIM_NOT_DECIDABLE` and the claim's evidence class is left
//! unchanged (T-005). Natural language may produce a previewed formalization
//! candidate only; an unreviewed candidate is not decided (spec non-goal:
//! natural-language extraction is never authority).
//!
//! The decision is pure: no store, no clock, no writes — recording is R003.
//! The backend is injected, so the bound tests exercise the checked-proof
//! path through a test double while the production registry still refuses a
//! second adapter.

use medulla_reasoner::owl::{BudgetExhausted, DerivationBudget, StepMeter};
use medulla_types::evidence_class::EvidenceClass;
use medulla_types::proof::CheckTarget;

use crate::lean_adapter::theorem_digest;
use crate::port::{
    CheckFailure, CheckRequest, ConnectorRefusal, ProofCheck, ProverBackend, ProverRefusal,
};

/// The claim's formalized content as the justification pass reads it from
/// the epistemic layer (R002).
///
/// Only [`ClaimContent::Theorem`] is a formalization the backend admits;
/// every other variant is refused `CLAIM_NOT_DECIDABLE` without a backend
/// invocation. A [`ClaimContent::Theorem`] exists only once its
/// formalization is reviewed — a previewed natural-language candidate is
/// never decided (spec non-goal).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClaimContent {
    /// A reviewed formalization the backend admits: a theorem statement plus
    /// the connector workspace's check target — the `lean_check` arguments
    /// (the project directory, the file and the declaration), held as
    /// references only (R001).
    Theorem {
        /// The formalized theorem statement the backend admits and checks.
        theorem_statement: String,
        /// The connector workspace's check target the backend checks against.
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

impl ClaimContent {
    /// Whether the backend admits this content for checking. Exactly one
    /// variant does: the reviewed formalization (R002, plan decision D3 —
    /// open-world: absence of a proof is never refutation, and testimony,
    /// empirical and unformalized content stay out of the prover path).
    pub const fn is_backend_admitted(&self) -> bool {
        matches!(self, Self::Theorem { .. })
    }
}

/// The claim the justification pass dispatches: its identity, the evidence
/// class the epistemic layer holds for it, and its formalized content.
///
/// Dispatch never changes the evidence class: the class travels through
/// [`DispatchDecision`] exactly as the epistemic layer holds it (R002/T-005,
/// R004: a claim left unjustified keeps its prior evidence class).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Claim<'a> {
    /// The claim's identity in the epistemic layer.
    pub claim_id: &'a str,
    /// The evidence class the epistemic layer holds for the claim.
    pub evidence_class: EvidenceClass,
    /// The claim's formalized content.
    pub content: &'a ClaimContent,
}

/// The justification pass's decision for one claim.
///
/// `evidence_class` is the claim's class exactly as the epistemic layer held
/// it — dispatch hands it back unchanged on every path, so a refusal can
/// never launder a claim into another class (R002/T-005, R004).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DispatchDecision {
    /// The claim's evidence class, unchanged.
    pub evidence_class: EvidenceClass,
    /// The decision itself.
    pub outcome: DispatchOutcome,
}

/// The decision itself: checked, or refused with a typed code.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DispatchOutcome {
    /// The content was a backend-admitted formalization and the backend
    /// checked it: the check result carries the theorem digest and the
    /// connector's receipt verbatim (R001) — a failing or `sorry` receipt
    /// rides it (R007 rule 5), and the R006 proof binds only from a passing,
    /// sorry-free receipt ([`crate::port::bind_proof`]).
    Checked(ProofCheck),
    /// The content was not a backend-admitted formalization (testimony,
    /// empirical measurement, unformalized natural language): the typed
    /// refusal `CLAIM_NOT_DECIDABLE`, the evidence class unchanged (R002).
    /// The carried refusal always carries the `CLAIM_NOT_DECIDABLE` code.
    NotDecidable(ProverRefusal),
    /// The backend refused the check with the engine's typed refusal
    /// (`PROVER_UNAVAILABLE` on an absent pin or door endpoint, an
    /// unreachable door, a connector toolchain refusal or a check timeout;
    /// `PROOF_DIGEST_MISMATCH` on the payload verification's actual digest
    /// mismatch). The claim keeps its prior evidence class and the engine
    /// serves prior justification state unchanged (R001/R004, D4).
    Refused(ProverRefusal),
    /// The connector refused the check at tool level: its own typed error
    /// passes through to the caller unchanged (R001, T-013 / US2 scenario 4)
    /// — never a prover refusal code and never a result. The claim keeps its
    /// prior evidence class.
    ConnectorRefused(ConnectorRefusal),
    /// The metered backend work exhausted the derivation budget (R004):
    /// the typed refusal `PROVER_BUDGET_EXCEEDED`, the budget family's own
    /// exhaustion outcome, and the partial proof the work produced —
    /// NEVER a silent full proof. The partial proof carries the statement
    /// digest and NO receipt ([`crate::port::bind_proof`] never binds it),
    /// the backend was never invoked, the claim keeps its prior evidence
    /// class, and the engine serves prior justification state unchanged
    /// (R004/D4).
    BudgetExhausted {
        /// The typed refusal `PROVER_BUDGET_EXCEEDED`.
        refusal: ProverRefusal,
        /// The budget family's own exhaustion outcome: the step limit spent
        /// (the reused [`BudgetExhausted`], no second budget type).
        budget: BudgetExhausted,
        /// The partial proof: the theorem-statement digest (a pure function
        /// of the statement, R001's convention) with no receipt — never
        /// presented as a full proof.
        partial: ProofCheck,
    },
}

/// The justification pass (R002): dispatch one claim's formalized content
/// to the backend, or refuse it.
///
/// `max_steps` is the knob-bounded derivation-step value
/// (`reasoning.prover_max_steps`) the backend work is metered against (R004;
/// the metering rides the existing `StepMeter` family, no second counter).
/// Exactly the backend-admitted content reaches `backend`; every other
/// content refuses `CLAIM_NOT_DECIDABLE` without an invocation.
pub fn dispatch(
    backend: &dyn ProverBackend,
    claim: &Claim<'_>,
    max_steps: u64,
) -> DispatchDecision {
    DispatchDecision {
        evidence_class: claim.evidence_class,
        outcome: dispatch_outcome(backend, claim, max_steps),
    }
}

fn dispatch_outcome(
    backend: &dyn ProverBackend,
    claim: &Claim<'_>,
    max_steps: u64,
) -> DispatchOutcome {
    match claim.content {
        ClaimContent::Theorem {
            theorem_statement,
            check_target,
        } => {
            // R004: the backend work is metered through the ONE derivation-
            // step counter family (`StepMeter`/`DerivationBudget`, the
            // reasoner's owl budget): one step per backend invocation,
            // bounded by the knob value. No second counter, no second
            // budget type. The charge precedes the invocation exactly like
            // the completion's derived facts: a spent budget refuses the
            // step and the backend is never invoked.
            let budget = DerivationBudget::new(max_steps);
            let mut meter = StepMeter::limited(budget);
            if !meter.charge() {
                // Exhaustion fails closed (R004/D4): the typed refusal, the
                // budget family's own exhaustion outcome, and the partial
                // proof — never a silent full proof. The partial proof's
                // theorem digest is a pure function of the statement; it
                // carries NO receipt (no backend was invoked), and it never
                // binds ([`crate::port::bind_proof`] binds only a passing,
                // sorry-free receipt).
                return DispatchOutcome::BudgetExhausted {
                    refusal: ProverRefusal::budget_exceeded(),
                    budget: BudgetExhausted { max_steps },
                    partial: ProofCheck {
                        theorem_digest: theorem_digest(theorem_statement),
                        receipt: None,
                    },
                };
            }
            match backend.check(&CheckRequest {
                claim_id: claim.claim_id.to_string(),
                theorem_statement: theorem_statement.clone(),
                check_target: check_target.clone(),
                max_steps,
            }) {
                Ok(check) => DispatchOutcome::Checked(check),
                Err(CheckFailure::Refusal(refusal)) => DispatchOutcome::Refused(refusal),
                // The connector's own typed error passes through unchanged
                // (R001/T-013) — never a prover code, never a result.
                Err(CheckFailure::Connector(refusal)) => DispatchOutcome::ConnectorRefused(refusal),
            }
        }
        // Testimony, empirical measurement, unformalized natural language:
        // never sent to the backend (R002/T-005).
        ClaimContent::Testimony | ClaimContent::Measurement | ClaimContent::NaturalLanguage => {
            DispatchOutcome::NotDecidable(ProverRefusal::not_decidable())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::port::ProverRefusalCode;
    use medulla_types::proof::{ProofReceipt, ProofVerdict};
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A well-formed receipt in the pinned checker vocabulary.
    fn receipt() -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: "Lean 4.0.0-test".to_string(),
            declaration: "arith_two_plus_two".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["propext".to_string()],
            has_sorry: false,
            verdict: ProofVerdict::Pass,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    /// The check target the tests carry: connector workspace references,
    /// passed through unchanged.
    fn target() -> CheckTarget {
        CheckTarget {
            project_dir: "/connector-workspace/lean".to_string(),
            file: "Arith.lean".to_string(),
            declaration: "arith_two_plus_two".to_string(),
        }
    }

    /// A test-only backend implementing the port: it counts how many checks
    /// reached it and verifies every request. The receipt-bound check path is
    /// exercised through this double in unit tests; the production registry
    /// still refuses a second adapter.
    #[derive(Default)]
    struct CountingBackend {
        checks: AtomicUsize,
    }

    impl CountingBackend {
        fn new() -> Self {
            Self {
                checks: AtomicUsize::new(0),
            }
        }

        fn check_count(&self) -> usize {
            self.checks.load(Ordering::SeqCst)
        }
    }

    impl ProverBackend for CountingBackend {
        fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            Ok(ProofCheck {
                theorem_digest: format!("digest-of:{}", request.theorem_statement),
                receipt: Some(receipt()),
            })
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R002
    // proves T-005: a testimony record and an empirical measurement claim
    // both refuse CLAIM_NOT_DECIDABLE; their evidence classes are unchanged;
    // of the three claim shapes (decidable arithmetic, testimony record,
    // empirical measurement) exactly one reaches the backend.
    #[test]
    fn testimony_and_measurement_claims_refuse_not_decidable() {
        let backend = CountingBackend::new();
        let arithmetic_content = ClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            check_target: target(),
        };
        let testimony_content = ClaimContent::Testimony;
        let measurement_content = ClaimContent::Measurement;
        let claims = [
            Claim {
                claim_id: "claim-arith",
                evidence_class: EvidenceClass::Proof,
                content: &arithmetic_content,
            },
            Claim {
                claim_id: "claim-testimony",
                evidence_class: EvidenceClass::Claim,
                content: &testimony_content,
            },
            Claim {
                claim_id: "claim-measurement",
                evidence_class: EvidenceClass::Observation,
                content: &measurement_content,
            },
        ];
        let decisions: Vec<_> = claims
            .iter()
            .map(|claim| dispatch(&backend, claim, 100))
            .collect();

        // Exactly one claim reached the backend: the decidable arithmetic one.
        assert_eq!(backend.check_count(), 1);
        assert!(matches!(decisions[0].outcome, DispatchOutcome::Checked(_)));

        // The testimony record and the empirical measurement refuse
        // CLAIM_NOT_DECIDABLE, each with its typed refusal.
        for decision in &decisions[1..] {
            match &decision.outcome {
                DispatchOutcome::NotDecidable(refusal) => {
                    assert_eq!(refusal.code, ProverRefusalCode::ClaimNotDecidable);
                }
                other => panic!("expected CLAIM_NOT_DECIDABLE, got {other:?}"),
            }
        }

        // The evidence classes are unchanged: every decision hands back the
        // class the epistemic layer held, on every path.
        assert_eq!(decisions[0].evidence_class, EvidenceClass::Proof);
        assert_eq!(decisions[1].evidence_class, EvidenceClass::Claim);
        assert_eq!(decisions[2].evidence_class, EvidenceClass::Observation);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R002
    // An unformalized natural-language statement is never decided: it
    // refuses CLAIM_NOT_DECIDABLE like the other non-formalized shapes, and
    // a backend refusal (pin or door absent, toolchain refusal, timeout)
    // travels as the typed refusal with the class unchanged (R001/R004, D4).
    // The connector's own tool-level refusal passes through unchanged
    // (R001/T-013): never a prover code, never a result, class unchanged.
    #[test]
    fn natural_language_and_backend_refusals_keep_the_class() {
        struct RefusingBackend;
        impl ProverBackend for RefusingBackend {
            fn check(&self, _request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
                Err(CheckFailure::Refusal(ProverRefusal::unavailable()))
            }
        }

        let natural_language_content = ClaimContent::NaturalLanguage;
        let natural_language = Claim {
            claim_id: "claim-nl",
            evidence_class: EvidenceClass::Claim,
            content: &natural_language_content,
        };
        let decision = dispatch(&RefusingBackend, &natural_language, 100);
        assert!(matches!(decision.outcome, DispatchOutcome::NotDecidable(_)));
        assert_eq!(decision.evidence_class, EvidenceClass::Claim);

        let arithmetic_content = ClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            check_target: target(),
        };
        let arithmetic = Claim {
            claim_id: "claim-arith",
            evidence_class: EvidenceClass::Proof,
            content: &arithmetic_content,
        };
        let refusal_decision = dispatch(&RefusingBackend, &arithmetic, 100);
        match refusal_decision.outcome {
            DispatchOutcome::Refused(refusal) => {
                assert_eq!(refusal.code, ProverRefusalCode::ProverUnavailable);
            }
            other => panic!("expected a typed backend refusal, got {other:?}"),
        }
        assert_eq!(refusal_decision.evidence_class, EvidenceClass::Proof);

        // The connector's tool-level refusal passes through as the
        // connector's own typed error — never a prover refusal code.
        struct ConnectorRefusingBackend;
        impl ProverBackend for ConnectorRefusingBackend {
            fn check(&self, _request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
                Err(CheckFailure::Connector(ConnectorRefusal::new(
                    "FILE_NOT_FOUND",
                    "the file does not exist",
                )))
            }
        }
        let connector_decision = dispatch(&ConnectorRefusingBackend, &arithmetic, 100);
        match connector_decision.outcome {
            DispatchOutcome::ConnectorRefused(refusal) => {
                assert_eq!(refusal.code, "FILE_NOT_FOUND");
                assert_eq!(refusal.detail.as_deref(), Some("the file does not exist"));
            }
            other => panic!("expected the connector's own refusal, got {other:?}"),
        }
        assert_eq!(connector_decision.evidence_class, EvidenceClass::Proof);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R004
    // proves T-007: the metered budget exhaustion fails closed with the typed
    // refusal PROVER_BUDGET_EXCEEDED and the partial proof the work produced
    // — never a silent full proof. The backend is never invoked, the partial
    // proof carries the theorem-statement digest with NO receipt, and the
    // budget family's own exhaustion outcome names the spent limit. The
    // metering rides the ONE StepMeter family (no second counter).
    #[test]
    fn exhausted_budget_returns_partial_proof() {
        let backend = CountingBackend::new();
        let statement = "2 + 2 = 4";
        let content = ClaimContent::Theorem {
            theorem_statement: statement.to_string(),
            check_target: target(),
        };
        let claim = Claim {
            claim_id: "claim-budget",
            evidence_class: EvidenceClass::Proof,
            content: &content,
        };

        // A spent budget (the knob's lower bound: zero steps of backend work
        // allowed) refuses the one invocation before it happens.
        let decision = dispatch(&backend, &claim, 0);
        match decision.outcome {
            DispatchOutcome::BudgetExhausted {
                refusal,
                budget,
                partial,
            } => {
                assert_eq!(refusal.code, ProverRefusalCode::ProverBudgetExceeded);
                assert_eq!(budget.max_steps, 0);
                assert!(
                    partial.receipt.is_none(),
                    "a partial proof carries no receipt"
                );
                assert_eq!(
                    partial.theorem_digest,
                    crate::lean_adapter::theorem_digest(statement)
                );
            }
            other => panic!("expected budget exhaustion, got {other:?}"),
        }

        // The backend was never invoked: exhaustion refuses the step before
        // the kernel work.
        assert_eq!(backend.check_count(), 0);

        // A budget that allows the invocation checks normally: the metered
        // path and the unmetered one agree on the checked proof.
        let checked = dispatch(&backend, &claim, 1);
        assert!(matches!(checked.outcome, DispatchOutcome::Checked(_)));
        assert_eq!(backend.check_count(), 1);
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R004
    // The claim's evidence class is unchanged after a budget refusal: the
    // decision hands back the class the epistemic layer held on every path
    // (R004: a claim left unjustified keeps its prior evidence class), and
    // the partial proof never binds — no surface can report it proven.
    #[test]
    fn budget_exhaustion_keeps_the_evidence_class() {
        let backend = CountingBackend::new();
        let content = ClaimContent::Theorem {
            theorem_statement: "2 + 2 = 4".to_string(),
            check_target: target(),
        };
        for held in [
            EvidenceClass::Proof,
            EvidenceClass::Observation,
            EvidenceClass::Claim,
        ] {
            let claim = Claim {
                claim_id: "claim-class",
                evidence_class: held,
                content: &content,
            };
            let decision = dispatch(&backend, &claim, 0);
            assert_eq!(decision.evidence_class, held);
            if let DispatchOutcome::BudgetExhausted { partial, .. } = &decision.outcome {
                // The partial proof never binds: a receipt-less check never
                // proves (R004/D4, R007 rule 1).
                assert!(crate::port::bind_proof(partial, "gen-1").is_none());
            } else {
                panic!("expected budget exhaustion, got {:?}", decision.outcome);
            }
        }
        assert_eq!(backend.check_count(), 0);
    }
}
