//! medulla-isolation: Tenant isolation, RBAC persistence and dependency scopes.
//!
//! Layer L3 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates of a lower level. Budget: 25,000 lines of Rust. Specs that land here: engine-identity-and-scope, placement-and-worker-policy (scope).

#![forbid(unsafe_code)]
#![deny(missing_docs)]

#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod isolation;
/// The stored-profile read rule shared by the profile store and `Decide`.
#[cfg(feature = "security")]
pub mod profile_access;
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rbac;
/// CONCEPT:MEDULLA-KG.compute.durable-rbac-identity-persistence — durable RBAC/identity persistence (redb-backed, feature `security`).
#[cfg(feature = "security")]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod rbac_persist;
#[cfg(all(any(test, feature = "test-support"), feature = "security"))]
#[doc(hidden)]
#[allow(missing_docs)]
pub mod test_scope_grant;
#[cfg(all(test, feature = "security"))]
pub(crate) mod test_threads;
