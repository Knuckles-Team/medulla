//! medulla-h-admin-agent-library: method handlers (admin) for the agent library, component content, skill admission,
//! introspection, backup, resharding, namespace migration and knowledge bundles. Split out of `medulla-h-admin-schema`
//! (MEDULLA-CONTRACT-R077.3); layer 5 of the crate layering (MEDULLA-CONTRACT-R056).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

/// Admin handlers served by the agent library.
pub mod admin;

/// The Agent Library projection worker (MEDULLA-ORCH-VOCAB-R003.6.1).
pub mod agent_library_projection;

/// The knowledge bundle handlers (MEDULLA-DURABLE-KERNEL-R877.2).
#[cfg(all(feature = "rdf", feature = "blob", feature = "redb"))]
pub mod knowledge_bundle;

/// The boot-time namespace migration task.
pub mod namespace_migration;

/// The Raft membership admin handlers.
pub mod raft_admin;

// The ambient auth posture these tests run under (MEDULLA-CONTRACT-R056.18).
#[cfg(test)]
use medulla_test_ambient_auth as _;
