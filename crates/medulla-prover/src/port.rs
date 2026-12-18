//! The prover-backend port, its single-adapter registry, and the typed
//! result/refusal vocabulary of machine-checked justification
//! (MEDULLA-LEAN-JUSTIFICATION-R001).
//!
//! The engine gains exactly ONE prover-backend port with exactly ONE adapter
//! (the lean-mcp client adapter, `lean_adapter`): the engine never spawns the
//! Lean toolchain — check execution is the connector's `lean_check` tool
//! through the arbora door (CONN-LEAN-MCP-R001). [`ProverRegistry`] accepts
//! exactly one registration: a second adapter never enters the engine. The
//! port is check-only — it writes nothing at check time; justification
//! recording is R003/R007. Decidable formalized content is checked by the
//! backend; everything else is refused with a typed code (`dispatch`).
//!
//! The check result carries the connector's receipt verbatim
//! ([`ProofCheck::receipt`]): a failing or `sorry` receipt rides the result
//! for recording (R007 rule 5), and the R006 proof binds only from a
//! passing, sorry-free receipt ([`bind_proof`]).

use std::sync::{Arc, OnceLock};

use medulla_types::proof::{CheckTarget, Proof, ProofReceipt};
use serde::{Deserialize, Serialize};

/// The typed reason a proof backend refused a check.
///
/// Each code is the exact wire token registered in
/// `medulla_types::contract::ServerErrorCode` and routed in
/// `medulla_capabilities::error_routing` (MEDULLA-LEAN-JUSTIFICATION-R002,
/// -R004, and the R006 `PROOF_GENERATION_STALE` refusal). `BackendAlreadyRegistered`
/// is the registry's own refusal of a second adapter and never reaches the wire.
/// The connector's own tool-level refusals are NOT part of this closed
/// vocabulary: they pass through as [`ConnectorRefusal`] (R001/T-013).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ProverRefusalCode {
    /// The claim's content is not a formalization the backend admits — a
    /// testimony record, an empirical measurement, or unformalized natural
    /// language. The claim's evidence class is left unchanged (R002).
    #[serde(rename = "CLAIM_NOT_DECIDABLE")]
    ClaimNotDecidable,
    /// The backend work exhausted the derivation budget
    /// (`reasoning.prover_max_steps`). A partial proof is returned, never a
    /// silent full proof (R004).
    #[serde(rename = "PROVER_BUDGET_EXCEEDED")]
    ProverBudgetExceeded,
    /// The backend is unavailable: the door endpoint or the toolchain pin is
    /// absent, the door is unreachable, the connector refused its toolchain
    /// or the check timed out. The prior justification state is served
    /// unchanged (R001/R004).
    #[serde(rename = "PROVER_UNAVAILABLE")]
    ProverUnavailable,
    /// A claimed proof digest does not verify against the check the backend
    /// reported — the pack payload verification's actual digest mismatch
    /// (R005). Reserved for it: a `sorry`-marked proof travels as its
    /// failing receipt, never refused with this code (R007 rule 5).
    #[serde(rename = "PROOF_DIGEST_MISMATCH")]
    ProofDigestMismatch,
    /// A stale serving generation — the R006 refusal. The claim is never
    /// silently dropped to unproven (R003).
    #[serde(rename = "PROOF_GENERATION_STALE")]
    ProofGenerationStale,
    /// The registry already holds its one adapter; a second registration is
    /// refused. This is the build-time structural guarantee that the port has
    /// one implementor; it is never a wire code.
    #[serde(rename = "PROVER_BACKEND_ALREADY_REGISTERED")]
    BackendAlreadyRegistered,
}

impl ProverRefusalCode {
    /// The exact wire token this code is reported under.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ClaimNotDecidable => "CLAIM_NOT_DECIDABLE",
            Self::ProverBudgetExceeded => "PROVER_BUDGET_EXCEEDED",
            Self::ProverUnavailable => "PROVER_UNAVAILABLE",
            Self::ProofDigestMismatch => "PROOF_DIGEST_MISMATCH",
            Self::ProofGenerationStale => "PROOF_GENERATION_STALE",
            Self::BackendAlreadyRegistered => "PROVER_BACKEND_ALREADY_REGISTERED",
        }
    }
}

/// A typed refusal from the proof backend.
///
/// `code` is the typed reason; `detail` is an optional human-readable
/// elaboration carried on the wire as the `"CODE: detail"` suffix.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProverRefusal {
    /// The typed reason the backend refused.
    pub code: ProverRefusalCode,
    /// An optional human-readable elaboration.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl ProverRefusal {
    /// A refusal carrying only its typed code.
    pub const fn new(code: ProverRefusalCode) -> Self {
        Self { code, detail: None }
    }

    /// A refusal with a human-readable detail.
    pub fn with_detail(code: ProverRefusalCode, detail: impl Into<String>) -> Self {
        Self {
            code,
            detail: Some(detail.into()),
        }
    }

    /// The claim's content is not decidable by the backend (R002).
    pub const fn not_decidable() -> Self {
        Self::new(ProverRefusalCode::ClaimNotDecidable)
    }

    /// The backend is unavailable — absent pin or door endpoint, unreachable
    /// door, connector toolchain refusal or check timeout (R001/R004).
    pub const fn unavailable() -> Self {
        Self::new(ProverRefusalCode::ProverUnavailable)
    }

    /// A claimed proof digest does not verify against the check the backend
    /// reported — the pack payload verification's actual digest mismatch
    /// (R005; reserved for it by R007 rule 5).
    pub const fn digest_mismatch() -> Self {
        Self::new(ProverRefusalCode::ProofDigestMismatch)
    }

    /// The backend work exhausted the derivation budget (R004).
    pub const fn budget_exceeded() -> Self {
        Self::new(ProverRefusalCode::ProverBudgetExceeded)
    }
}

impl std::fmt::Display for ProverRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code.as_str()),
            None => f.write_str(self.code.as_str()),
        }
    }
}

impl std::error::Error for ProverRefusal {}

/// The connector's own typed refusal, passed through unchanged
/// (MEDULLA-LEAN-JUSTIFICATION-R001, T-013 / US2 scenario 4): the code and
/// detail the `lean_check` tool refused with, verbatim — never a prover
/// refusal code and never a result. The codes are declared in the engine's
/// refusal registry and the `JustifyClaim` method family, so the served
/// response carries them to the caller unchanged.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConnectorRefusal {
    /// The connector's error code, verbatim (e.g. `FILE_NOT_FOUND`).
    pub code: String,
    /// The connector's human-readable detail, when it carried one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

impl ConnectorRefusal {
    /// A connector refusal carrying its code and detail.
    pub fn new(code: impl Into<String>, detail: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: Some(detail.into()),
        }
    }

    /// A connector refusal carrying only its code.
    pub fn without_detail(code: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            detail: None,
        }
    }
}

impl std::fmt::Display for ConnectorRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.detail {
            Some(detail) => write!(f, "{}: {detail}", self.code),
            None => f.write_str(&self.code),
        }
    }
}

impl std::error::Error for ConnectorRefusal {}

/// What one backend check ended with: the engine's typed refusal (the closed
/// prover vocabulary), or the connector's own typed refusal passed through
/// unchanged (MEDULLA-LEAN-JUSTIFICATION-R001). The two never mix: a
/// connector refusal is never laundered into a prover code.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum CheckFailure {
    /// The engine's typed refusal.
    Refusal(ProverRefusal),
    /// The connector's own typed refusal, verbatim.
    Connector(ConnectorRefusal),
}

impl std::fmt::Display for CheckFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Refusal(refusal) => refusal.fmt(f),
            Self::Connector(refusal) => refusal.fmt(f),
        }
    }
}

impl std::error::Error for CheckFailure {}

/// One formalized claim the justification pass asks the backend to check.
///
/// `theorem_statement` is the backend-admitted formalization (a Lean theorem
/// statement, digested engine-side and never re-typed by the backend);
/// `check_target` is the connector workspace's check target — the project
/// directory, the file and the declaration, the `lean_check` arguments —
/// which the engine holds as references only: artifact ownership stays with
/// the connector, which resolves the target and enforces its own workspace
/// boundary (R001). `max_steps` is the knob-bounded derivation-step value
/// (`reasoning.prover_max_steps`) the backend work is metered against (R004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRequest {
    /// The claim this request checks.
    pub claim_id: String,
    /// The formalized theorem statement the backend admits and checks.
    pub theorem_statement: String,
    /// The connector workspace's check target: the `lean_check` arguments,
    /// held as references only.
    pub check_target: CheckTarget,
    /// The knob-bounded derivation-step value the backend work is metered
    /// against (`reasoning.prover_max_steps`).
    pub max_steps: u64,
}

/// The result of a checked proof.
///
/// The theorem digest the statement digests to (engine-computed, a pure
/// function of the statement) and the connector's receipt verbatim: a pass,
/// a failing verdict or a `sorry` marker are all receipts (R007 rule 5), and
/// the receipt always rides the result so a failing or `sorry` receipt
/// surfaces for recording. A budget-exhausted partial carries the statement
/// digest and NO receipt — never a silent full proof (R004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofCheck {
    /// The digest of the theorem statement this proof checks.
    pub theorem_digest: String,
    /// The connector's receipt, verbatim. `None` only for a partial check
    /// the budget exhausted before any backend invocation (R004).
    pub receipt: Option<ProofReceipt>,
}

/// Bind a checked proof to its claim as the R006 proof contract
/// (MEDULLA-FEDERATED-QUERY-R006; recorded per MEDULLA-LEAN-JUSTIFICATION-
/// R003): each premise is the theorem-statement digest plus the
/// toolchain-version string (record-normative — the SHA-256 of the
/// `lean --version` output is the deployment pin, an operational control and
/// not a stored field), `generation` names the serving generation, and
/// `rule_digests` is empty — the kernel check rests on the receipt's axioms,
/// not user derivation rules. The R006 shape is the one proof shape (created
/// at its cited anchor `crates/medulla-types/src/proof.rs`); this binds
/// through it, there is no second wire shape.
///
/// The proof binds ONLY when the one predicate `ProofReceipt::is_proven`
/// holds (MEDULLA-LEAN-JUSTIFICATION-R009): a failing receipt, a `sorry`
/// receipt, a receipt resting on a user axiom, an unbound receipt or a
/// partial check with no receipt binds to `None` — the receipt itself still
/// rides the result for recording, and no surface can report the claim
/// proven from it.
pub fn bind_proof(check: &ProofCheck, generation: &str) -> Option<Proof> {
    let receipt = check.receipt.as_ref()?;
    if !receipt.is_proven() {
        return None;
    }
    Some(Proof {
        premises: vec![
            check.theorem_digest.clone(),
            receipt.toolchain_version.clone(),
        ],
        generation: generation.to_string(),
        rule_digests: Vec::new(),
    })
}

/// The prover-backend port (MEDULLA-LEAN-JUSTIFICATION-R001).
///
/// Exactly ONE adapter implements it (the lean-mcp client adapter);
/// [`ProverRegistry`] accepts exactly one registration. The port is
/// check-only: it writes nothing, and justification recording is R003/R007.
pub trait ProverBackend: Send + Sync {
    /// Check one formalized claim: the connector's `lean_check` runs through
    /// the door and answers with the receipt, or a typed refusal — the
    /// engine's own, or the connector's passed through unchanged.
    fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure>;

    /// Batched check: check a batch of formalized claims. The default checks
    /// each request individually — the connector's tool checks one target
    /// per call, so the batch is the individual calls; there is no second
    /// invocation route.
    fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, CheckFailure>> {
        requests.iter().map(|request| self.check(request)).collect()
    }
}

/// The single-slot registry of the prover backend.
///
/// It accepts EXACTLY ONE adapter: the slot is a single [`OnceLock`], so a
/// second registration is refused (it never overwrites the installed adapter).
/// That single slot is the build-time structural guarantee that the port has one
/// implementor; [`ProverRegistry::register`] returns the typed refusal on a
/// second call (test T-004).
#[derive(Default)]
pub struct ProverRegistry {
    backend: OnceLock<Arc<dyn ProverBackend>>,
}

impl ProverRegistry {
    /// An empty registry, before its one adapter is registered.
    pub const fn new() -> Self {
        Self {
            backend: OnceLock::new(),
        }
    }

    /// Register the one adapter.
    ///
    /// `Err` when a backend is already installed: the port has exactly one
    /// implementor, and a second registration is a refusal, never an overwrite.
    pub fn register(&self, backend: Arc<dyn ProverBackend>) -> Result<(), ProverRefusal> {
        self.backend
            .set(backend)
            .map_err(|_| ProverRefusal::new(ProverRefusalCode::BackendAlreadyRegistered))
    }

    /// The installed adapter, or `None` before registration.
    pub fn backend(&self) -> Option<&Arc<dyn ProverBackend>> {
        self.backend.get()
    }

    /// Whether the one adapter is registered.
    pub fn is_registered(&self) -> bool {
        self.backend.get().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_types::proof::ProofVerdict;
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A well-formed receipt in the pinned checker vocabulary.
    fn receipt(toolchain_version: &str, verdict: ProofVerdict) -> ProofReceipt {
        ProofReceipt {
            checker_id: "lean4".to_string(),
            toolchain_version: toolchain_version.to_string(),
            declaration: "Mathlib.Foo.bar".to_string(),
            artifact_digest: "ab".repeat(32),
            axioms: vec!["propext".to_string(), "Quot.sound".to_string()],
            has_sorry: false,
            verdict,
            statement_digest: "cd".repeat(32),
            type_digest: "cd".repeat(32),
            toolchain_digest: "ef".repeat(32),
            checker_run_id: "run-1".to_string(),
        }
    }

    /// A test-only backend implementing the port. The receipt-bound check
    /// path is exercised through this double in unit tests; the production
    /// registry still refuses a second adapter. It counts how many checks
    /// reached it.
    #[derive(Default)]
    struct TestBackend {
        checks: AtomicUsize,
    }

    impl TestBackend {
        fn new() -> Self {
            Self {
                checks: AtomicUsize::new(0),
            }
        }

        fn check_count(&self) -> usize {
            self.checks.load(Ordering::SeqCst)
        }
    }

    impl ProverBackend for TestBackend {
        fn check(&self, request: &CheckRequest) -> Result<ProofCheck, CheckFailure> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            Ok(ProofCheck {
                theorem_digest: format!("digest-of:{}", request.theorem_statement),
                receipt: Some(receipt("Lean 4.0.0-test", ProofVerdict::Pass)),
            })
        }
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    #[test]
    fn exactly_one_backend_registers() {
        let registry = ProverRegistry::new();
        assert!(!registry.is_registered());
        // The registry holds the adapter AS the trait object: the test's Arc
        // is annotated so the pointer comparison compares like with like.
        let backend: Arc<dyn ProverBackend> = Arc::new(TestBackend::new());
        registry
            .register(backend.clone())
            .expect("the first registration succeeds");
        assert!(registry.is_registered());
        assert!(Arc::ptr_eq(
            registry.backend().expect("installed"),
            &backend
        ));
    }

    // proves T-004: a second adapter is a refusal, never an overwrite
    // spec: MEDULLA-LEAN-JUSTIFICATION-R001
    #[test]
    fn a_second_adapter_registration_is_refused() {
        let registry = ProverRegistry::new();
        // As above: the installed Arc is compared as the trait object.
        let first: Arc<dyn ProverBackend> = Arc::new(TestBackend::new());
        registry
            .register(first.clone())
            .expect("first registration");
        let second = Arc::new(TestBackend::new());
        let refusal = registry
            .register(second)
            .expect_err("a second registration is refused");
        assert_eq!(refusal.code, ProverRefusalCode::BackendAlreadyRegistered);
        // The installed adapter is unchanged: still the first one.
        assert!(Arc::ptr_eq(registry.backend().expect("installed"), &first));
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R003
    // A checked proof binds as the R006 shape: premises = theorem-statement
    // digest + the toolchain-version string (record-normative), generation =
    // serving generation, and no derivation rules. The binding rides ONLY a
    // passing, sorry-free receipt: a failing receipt, a `sorry` receipt and a
    // partial check with no receipt all bind to None — the receipt itself
    // still rides the result for recording, and no surface can report the
    // claim proven from them (R007 rule 5).
    #[test]
    fn a_checked_proof_binds_as_the_r006_shape() {
        let check = ProofCheck {
            theorem_digest: "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
                .to_string(),
            receipt: Some(receipt("Lean 4.0.0-test", ProofVerdict::Pass)),
        };
        let proof = bind_proof(&check, "gen-1").expect("a passing receipt binds");
        assert_eq!(
            proof.premises,
            vec![check.theorem_digest.clone(), "Lean 4.0.0-test".to_string()]
        );
        assert_eq!(proof.generation, "gen-1");
        assert!(proof.rule_digests.is_empty());

        // A failing receipt rides the result but never binds a proof.
        let failing = ProofCheck {
            receipt: Some(receipt("Lean 4.0.0-test", ProofVerdict::Fail)),
            ..check.clone()
        };
        assert!(bind_proof(&failing, "gen-1").is_none());

        // A sorry receipt: verdict fail with the marker, never a proof.
        let sorry = ProofCheck {
            receipt: Some(ProofReceipt {
                has_sorry: true,
                verdict: ProofVerdict::Fail,
                ..receipt("Lean 4.0.0-test", ProofVerdict::Fail)
            }),
            ..check.clone()
        };
        assert!(bind_proof(&sorry, "gen-1").is_none());

        // A partial check (budget exhausted before any invocation): no
        // receipt, no proof.
        let partial = ProofCheck {
            receipt: None,
            ..check.clone()
        };
        assert!(bind_proof(&partial, "gen-1").is_none());
    }

    // spec: MEDULLA-LEAN-JUSTIFICATION-R009
    // A passing, sorry-free receipt that rests on a user axiom never binds a
    // proof: proof binding asks the one predicate, axiom rule included.
    #[test]
    fn a_receipt_on_a_user_axiom_binds_no_proof() {
        let mut on_user_axiom = receipt("Lean 4.0.0-test", ProofVerdict::Pass);
        on_user_axiom.axioms = vec!["propext".to_string(), "My.unsound_axiom".to_string()];
        let check = ProofCheck {
            theorem_digest: "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
                .to_string(),
            receipt: Some(on_user_axiom),
        };
        assert!(bind_proof(&check, "gen-1").is_none());
    }
}
