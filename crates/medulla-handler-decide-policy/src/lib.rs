//! Layer: handlers.
//! medulla-handler-decide-policy: the policy-activation / generation-cycle
//! partition of `medulla-handler-decide-admission` moved out as a sibling crate (hard cutover,
//! no re-exports).
//!
//! Layer 5 of the crate layering (MEDULLA-CONTRACT-R056.11). The modules moved here
//! are the moved-node partition of the decide host of medulla-handler-decide-admission.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod decide;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
