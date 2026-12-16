//! Canonical durable mutation-batch contract.
//!
//! Graph and native stores share one typed logical identity and explicit version
//! semantics. Persistence commits authoritative rows, receipt, idempotency, OCC,
//! fencing, and outbox state atomically before serving projections are published.

mod fault;
mod model;
mod validation;
pub use validation::MAX_MUTATION_OPERATIONS;

// MEDULLA-CONTRACT-R076.3 row 8: the shard fan-out report moved to
// medulla-protocol-types-result-contract::fanout (result_contract::transactions
// carries it, and the new crate must not reach back up for it).
pub use fault::apply_certification_fault;
pub use model::*;

use medulla_mutation_types::mutation_scope::*;
