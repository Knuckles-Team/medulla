//! medulla-prover: the prover-backend port, its one lean-mcp client
//! adapter, the decidability dispatch for machine-checked claim
//! justification, and the proof-payload verification of pack imports
//! (MEDULLA-LEAN-JUSTIFICATION).
//!
//! Layer 5 (query/reasoning), beside `medulla-reasoner`; it may depend only on
//! lower layers. The engine gains ONE justification source — a prover backend —
//! not a second reasoning stack. The proof shape (MEDULLA-FEDERATED-QUERY-R006),
//! the served surfaces (`WITH PROOF` R068, `EpistemicStatus`), the derivation
//! budget (R001/R003, the `StepMeter` family) and the retraction authority
//! (MEDULLA-DECISION-ENGINE-R034) are cited and reused, never re-implemented.
//!
//! The port has exactly ONE adapter — the lean-mcp CLIENT adapter
//! (`lean_adapter`): the engine never spawns the Lean toolchain, no elan and
//! no `lean` or `lake` process ever runs inside the engine. Check execution
//! is the connector's `lean_check` tool through the arbora door
//! (CONN-LEAN-MCP-R001): the adapter holds the connector workspace's
//! check-target references only, and the receipt is the only thing the engine
//! sees. The registry ([`port::ProverRegistry`]) accepts exactly one
//! registration, so a second backend never enters the engine. The
//! deployment toolchain pin (`MEDULLA_LEAN_TOOLCHAIN_PIN`) and the door
//! endpoint (`MEDULLA_LEAN_DOOR_URL`) are out-of-band prerequisites: when
//! either is absent, unreachable or mismatched the adapter refuses
//! `PROVER_UNAVAILABLE` and the prior justification state is served
//! unchanged (fail closed, R001/D4).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

use std::sync::{Arc, OnceLock};

pub mod dispatch;
pub mod job;
pub mod lean_adapter;
pub mod port;
pub mod proof_payload;

pub use dispatch::{dispatch, Claim, ClaimContent, DispatchDecision, DispatchOutcome};
pub use job::{admit_receipt, JobBinding, ToolchainPin, MAX_CHECKER_RUN_ID_CHARS};
pub use lean_adapter::{
    theorem_digest, toolchain_version_digest, DoorTransport, LeanAdapter, LeanCheckCall,
    LeanCheckReply, LeanCheckTransport,
};
pub use port::{
    bind_proof, CheckFailure, CheckRequest, ConnectorRefusal, ProofCheck, ProverBackend,
    ProverRefusal, ProverRefusalCode, ProverRegistry,
};
pub use proof_payload::{
    verify_proof_payloads, PayloadVerification, ProofPayload, ProofPayloadFailure,
    PROOF_PAYLOAD_CLAIM, PROOF_PAYLOAD_CLASS, PROOF_PAYLOAD_DECLARATION, PROOF_PAYLOAD_FILE,
    PROOF_PAYLOAD_PROJECT_DIR, PROOF_PAYLOAD_STATEMENT, PROOF_PAYLOAD_THEOREM_DIGEST,
    PROOF_PAYLOAD_TOOLCHAIN_DIGEST,
};

/// The environment variable the production adapter reads its pin from
/// (MEDULLA-LEAN-JUSTIFICATION-R001): the lowercase-hex SHA-256 of the
/// trimmed `lean --version` output of the toolchain release the deployment
/// validated — an operational control, not a stored field (R007). With the
/// variable absent the one adapter installs with an empty pin and refuses
/// every check `PROVER_UNAVAILABLE` — the engine never proves without a pin
/// (fail closed, R001/D4).
pub const LEAN_TOOLCHAIN_PIN_ENV: &str = "MEDULLA_LEAN_TOOLCHAIN_PIN";

/// The environment variable the production adapter reads its door endpoint
/// from (MEDULLA-LEAN-JUSTIFICATION-R001): the arbora-door URL the
/// connector's `lean_check` call is POSTed to (the outbound-env precedent is
/// `MEDULLA_OPENLINEAGE_URL`). With the variable absent the one adapter
/// installs without a transport and refuses every check `PROVER_UNAVAILABLE`
/// without a door call (fail closed, R001/D4).
pub const LEAN_DOOR_URL_ENV: &str = "MEDULLA_LEAN_DOOR_URL";

/// The engine's ONE prover-backend registry: the single slot that accepts
/// exactly one adapter (MEDULLA-LEAN-JUSTIFICATION-R001). The production
/// path installs through it, so the one-adapter guarantee holds on every
/// route, not only the test route.
static REGISTRY: port::ProverRegistry = port::ProverRegistry::new();

/// Install-once latch of the production registration.
static INSTALLED: OnceLock<()> = OnceLock::new();

/// The production prover backend: the one lean-mcp client adapter, installed
/// lazily on first use through the single-slot registry (MEDULLA-
/// LEAN-JUSTIFICATION-R001/R003).
///
/// The toolchain pin is read from [`LEAN_TOOLCHAIN_PIN_ENV`] and the door
/// endpoint from [`LEAN_DOOR_URL_ENV`]; with the pin or the door absent (or
/// the door unreachable, the toolchain refused or the check timed out) the
/// adapter refuses every check `PROVER_UNAVAILABLE` and the engine serves
/// prior justification state unchanged. A concurrent install can only lose
/// the race: the slot already holds the one adapter, and the second
/// registration is refused (never an overwrite), so the port has one
/// implementor on every route.
pub fn production_backend() -> Option<&'static Arc<dyn ProverBackend>> {
    INSTALLED.get_or_init(|| {
        let _ = REGISTRY.register(Arc::new(LeanAdapter::from_env()));
    });
    REGISTRY.backend()
}
