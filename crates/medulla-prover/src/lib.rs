//! medulla-prover: the prover-backend port, its one Lean adapter, and the
//! decidability dispatch for machine-checked claim justification
//! (MEDULLA-LEAN-JUSTIFICATION).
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

pub mod dispatch;
pub mod lean_adapter;
pub mod port;

pub use dispatch::{dispatch, Claim, ClaimContent, DispatchDecision, DispatchOutcome};
pub use lean_adapter::{LeanAdapter, LEAN_TOOLCHAIN_SPEC};
pub use port::{
    bind_proof, CheckRequest, ProofCheck, ProverBackend, ProverRefusal, ProverRefusalCode,
    ProverRegistry,
};
