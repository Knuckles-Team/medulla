//! Layer: service.
//! medulla-server-request-context: the moved partition of `medulla-server-api`
//!
//! Hard cutover: no re-exports of the old paths (MEDULLA-CONTRACT-R076.3).
//!
//! Budget: 15,000 lines of Rust.

#[allow(missing_docs)]
pub mod carrier;

/// The rows a write statement sees and changes (MEDULLA-IDENTITY-R760.9).
pub mod caller_rows;
/// The rows of the media runtime, which no other writer touches (MEDULLA-IDENTITY-R760.10).
pub mod media_rows;
pub mod violation_rows;

#[allow(missing_docs)]
pub mod http1;

pub mod knob_config;

pub mod mutation_batch;

#[cfg(feature = "redb")]
#[allow(missing_docs)]
pub mod outbox_operator;

/// Read scope: visible knowledge units and tenant placement (MEDULLA-IDENTITY-R023.3).
/// Moved down from medulla-server-api: the carrier's security read path consumes it
/// across the crate seam, and the knob/config split that moved the carrier left
/// this module behind (MEDULLA-CONTRACT-R076.3 crate-isolation repair).
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod read_scope;

mod rights_rows;

/// What one verified request sees of one row (MEDULLA-IDENTITY-R944).
pub mod row_sight;

/// The rows of a graph one caller sees, judged one by one (MEDULLA-IDENTITY-R760.22).
pub mod rows_touched;
pub mod seen_rows;

#[allow(missing_docs)]
pub mod routed_write_coalescer;

#[allow(missing_docs)]
pub mod batch_compile;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
