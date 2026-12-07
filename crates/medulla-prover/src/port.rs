//! The prover-backend port, its single-adapter registry, and the typed
//! result/refusal vocabulary of machine-checked justification
//! (MEDULLA-LEAN-JUSTIFICATION-R001).
//!
//! The engine gains exactly ONE prover-backend port with exactly ONE adapter
//! (the Lean 4 backend, `lean_adapter`). [`ProverRegistry`] accepts exactly one
//! registration: a second adapter never enters the engine. The port is
//! check-only — it writes nothing at check time; justification recording is
//! R003. Decidable formalized content is checked by the backend; everything
//! else is refused with a typed code (`dispatch`).

use std::sync::{Arc, OnceLock};

use medulla_types::proof::Proof;
use serde::{Deserialize, Serialize};

/// The typed reason a proof backend refused a check.
///
/// Each code is the exact wire token registered in
/// `medulla_types::contract::ServerErrorCode` and routed in
/// `medulla_capabilities::error_routing` (MEDULLA-LEAN-JUSTIFICATION-R002,
/// -R004, and the R006 `PROOF_GENERATION_STALE` refusal). `BackendAlreadyRegistered`
/// is the registry's own refusal of a second adapter and never reaches the wire.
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
    /// The backend is unavailable: the toolchain digest is absent or mismatched,
    /// or the backend crashed or timed out. The prior justification state is
    /// served unchanged (R001/R004).
    #[serde(rename = "PROVER_UNAVAILABLE")]
    ProverUnavailable,
    /// A proof's digest does not verify against the recorded toolchain — a
    /// `sorry`-marked or mismatched proof. The justification is refused and no
    /// surface reports it proven (R003/R005).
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

    /// The backend is unavailable — absent/mismatched toolchain, crash, or
    /// timeout (R001/R004).
    pub const fn unavailable() -> Self {
        Self::new(ProverRefusalCode::ProverUnavailable)
    }

    /// The proof digest does not verify against the recorded toolchain
    /// (R003/R005).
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

/// One formalized claim the justification pass asks the backend to check.
///
/// `theorem_statement` is the backend-admitted formalization (a Lean theorem
/// statement); `proof_artifact` references the checked proof artifact.
/// `max_steps` is the knob-bounded derivation-step value
/// (`reasoning.prover_max_steps`) the backend work is metered against (R004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckRequest {
    /// The claim this request checks.
    pub claim_id: String,
    /// The formalized theorem statement the backend admits and checks.
    pub theorem_statement: String,
    /// A reference to the checked proof artifact.
    pub proof_artifact: String,
    /// The knob-bounded derivation-step value the backend work is metered
    /// against (`reasoning.prover_max_steps`).
    pub max_steps: u64,
}

/// The result of a checked proof.
///
/// The theorem digest and toolchain digest the proof is bound to, the premises
/// it rests on, and whether the check succeeded. `checked: false` is never
/// presented as a full proof — exhaustion returns a partial proof, never a
/// silent full proof (R004).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProofCheck {
    /// The digest of the theorem statement this proof checks.
    pub theorem_digest: String,
    /// The digest of the toolchain that checked it.
    pub toolchain_digest: String,
    /// The premises the proof rests on.
    pub premises: Vec<String>,
    /// Whether the kernel check succeeded.
    pub checked: bool,
}

/// Bind a checked proof to its claim as the R006 proof contract
/// (MEDULLA-FEDERATED-QUERY-R006; recorded per MEDULLA-LEAN-JUSTIFICATION-R003):
/// each premise is the theorem-statement digest plus the toolchain digest,
/// `generation` names the serving generation, and `rule_digests` is empty —
/// the kernel check rests on the toolchain's standard axioms, not user
/// derivation rules. The R006 shape is the one proof shape (created at its
/// cited anchor `crates/medulla-types/src/proof.rs`); this binds through it,
/// there is no second wire shape.
///
/// A partial proof (`checked: false`) is never bound: it fails closed with
/// `PROVER_BUDGET_EXCEEDED`, the code that accompanies every partial proof
/// (R004, plan decision D4).
pub fn bind_proof(check: &ProofCheck, generation: &str) -> Result<Proof, ProverRefusal> {
    if !check.checked {
        return Err(ProverRefusal::budget_exceeded());
    }
    Ok(Proof {
        premises: vec![check.theorem_digest.clone(), check.toolchain_digest.clone()],
        generation: generation.to_string(),
        rule_digests: Vec::new(),
    })
}

/// The prover-backend port (MEDULLA-LEAN-JUSTIFICATION-R001).
///
/// Exactly ONE adapter implements it (the Lean 4 backend); [`ProverRegistry`]
/// accepts exactly one registration. The port is check-only: it writes nothing,
/// and justification recording is R003.
pub trait ProverBackend: Send + Sync {
    /// Check one formalized claim: the kernel checks the theorem statement
    /// against the proof artifact and returns the checked proof bound to the
    /// theorem digest and toolchain digest, or a typed refusal.
    fn check(&self, request: &CheckRequest) -> Result<ProofCheck, ProverRefusal>;

    /// Batched kernel invocation: check a batch of formalized claims in as few
    /// kernel invocations as the backend can manage. The default checks each
    /// request individually; the Lean adapter overrides it to batch.
    fn check_batch(&self, requests: &[CheckRequest]) -> Vec<Result<ProofCheck, ProverRefusal>> {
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
    use std::sync::atomic::{AtomicUsize, Ordering};

    /// A test-only backend implementing the port. The checked-proof path is
    /// exercised through this double in unit tests; the production registry
    /// still refuses a second adapter. It counts how many checks reached it.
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
        fn check(&self, request: &CheckRequest) -> Result<ProofCheck, ProverRefusal> {
            self.checks.fetch_add(1, Ordering::SeqCst);
            Ok(ProofCheck {
                theorem_digest: format!("digest-of:{}", request.theorem_statement),
                toolchain_digest: "lean4-stable".to_string(),
                premises: vec![request.claim_id.clone()],
                checked: true,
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
    // digest + toolchain digest, generation = serving generation, and no
    // derivation rules. A partial proof is never bound: it refuses with the
    // code that accompanies every partial proof (R004/D4) — the claim is
    // never silently dropped, and no surface can report it proven.
    #[test]
    fn a_checked_proof_binds_as_the_r006_shape() {
        let check = ProofCheck {
            theorem_digest: "e93dff0d1076b537cd1bd659d14bb77d5fd47db13204a227cb3cd66e81dd454c"
                .to_string(),
            toolchain_digest: "1511aab37e728b0c911083b592a1aef35e9cd146bd097a6545a358764cd37e46"
                .to_string(),
            premises: vec!["premises-the-backend-reported".to_string()],
            checked: true,
        };
        let proof = bind_proof(&check, "gen-1").expect("a checked proof binds");
        assert_eq!(
            proof.premises,
            vec![check.theorem_digest.clone(), check.toolchain_digest.clone()]
        );
        assert_eq!(proof.generation, "gen-1");
        assert!(proof.rule_digests.is_empty());

        let partial = ProofCheck {
            checked: false,
            ..check.clone()
        };
        let refusal = bind_proof(&partial, "gen-1").expect_err("a partial proof is never bound");
        assert_eq!(refusal.code, ProverRefusalCode::ProverBudgetExceeded);
    }
}
