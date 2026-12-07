//! medulla-prover: the prover-backend port, its one Lean adapter, the
//! decidability dispatch for machine-checked claim justification, and the
//! proof-payload verification of pack imports (MEDULLA-LEAN-JUSTIFICATION).
//!
//! Layer 5 (query/reasoning), beside `medulla-reasoner`; it may depend only on
//! lower layers. The engine gains ONE justification source — a prover backend —
//! not a second reasoning stack. The proof shape (MEDULLA-FEDERATED-QUERY-R006),
//! the served surfaces (`WITH PROOF` R068, `EpistemicStatus`), the derivation
//! budget (R001/R003, the `StepMeter` family) and the retraction authority
//! (MEDULLA-DECISION-ENGINE-R034) are cited and reused, never re-implemented.
//!
//! The port has exactly ONE adapter (the Lean 4 backend, `lean_adapter`); the
//! registry ([`port::ProverRegistry`]) accepts exactly one registration, so a
//! second backend never enters the engine. The Lean toolchain (elan +
//! `leanprover/lean4:stable`) is an out-of-band external prerequisite: when its
//! digest is absent or mismatched the adapter refuses `PROVER_UNAVAILABLE` and
//! the prior justification state is served unchanged.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::sync::{Arc, OnceLock};

pub mod dispatch;
pub mod lean_adapter;
pub mod port;
pub mod proof_payload;

pub use dispatch::{dispatch, Claim, ClaimContent, DispatchDecision, DispatchOutcome};
pub use lean_adapter::{theorem_digest, LeanAdapter, LEAN_TOOLCHAIN_SPEC};
pub use port::{
    bind_proof, CheckRequest, ProofCheck, ProverBackend, ProverRefusal, ProverRefusalCode,
    ProverRegistry,
};
pub use proof_payload::{
    verify_proof_payloads, PayloadVerification, ProofPayload, PROOF_PAYLOAD_ARTIFACT,
    PROOF_PAYLOAD_CLAIM, PROOF_PAYLOAD_CLASS, PROOF_PAYLOAD_STATEMENT,
    PROOF_PAYLOAD_THEOREM_DIGEST, PROOF_PAYLOAD_TOOLCHAIN_DIGEST,
};

/// The environment variable the production adapter reads its pin from
/// (MEDULLA-LEAN-JUSTIFICATION-R001): the lowercase-hex SHA-256 of the
/// trimmed `lean --version` output of the toolchain release the build
/// validated. With the variable absent the one adapter installs with an
/// empty pin and refuses every check `PROVER_UNAVAILABLE` — the engine
/// never proves without a pin (fail closed, R001/D4).
pub const LEAN_TOOLCHAIN_PIN_ENV: &str = "MEDULLA_LEAN_TOOLCHAIN_PIN";

/// The engine's ONE prover-backend registry: the single slot that accepts
/// exactly one adapter (MEDULLA-LEAN-JUSTIFICATION-R001). The production
/// path installs through it, so the one-adapter guarantee holds on every
/// route, not only the test route.
static REGISTRY: port::ProverRegistry = port::ProverRegistry::new();

/// Install-once latch of the production registration.
static INSTALLED: OnceLock<()> = OnceLock::new();

/// The production prover backend: the one Lean adapter, installed lazily on
/// first use through the single-slot registry (MEDULLA-LEAN-JUSTIFICATION-
/// R001/R003).
///
/// The toolchain pin is read from [`LEAN_TOOLCHAIN_PIN_ENV`]; with the pin
/// absent (or the toolchain absent or mismatched) the adapter refuses every
/// check `PROVER_UNAVAILABLE` and the engine serves prior justification
/// state unchanged. A concurrent install can only lose the race: the slot
/// already holds the one adapter, and the second registration is refused
/// (never an overwrite), so the port has one implementor on every route.
pub fn production_backend() -> Option<&'static Arc<dyn ProverBackend>> {
    INSTALLED.get_or_init(|| {
        let pin = std::env::var(LEAN_TOOLCHAIN_PIN_ENV).unwrap_or_default();
        let _ = REGISTRY.register(Arc::new(LeanAdapter::new(pin)));
    });
    REGISTRY.backend()
}
