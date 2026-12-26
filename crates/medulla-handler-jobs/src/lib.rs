//! Layer: handlers.
//! medulla-handler-jobs: method handlers (jobs).

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "jobs")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod jobs;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
/// MEDULLA-DECISION-ENGINE-R073.6: the one reader of the claim store's memory event rows.
#[cfg(feature = "statechart")]
pub mod memory_event_publisher;

/// Moved from the facade (MEDULLA-CONTRACT-R056).
#[cfg(feature = "statechart")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod statechart;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
