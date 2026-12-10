//! medulla-identity-core-types: Issuer, principal, scope, ACL and identity-store types.
//!
//! Layer L1 (MEDULLA-CONTRACT-R056.11); it may depend only
//! on crates earlier in `[types_split].chain`. Budget: 15,000 lines of Rust. Specs that land here: engine-identity-and-scope (types).
//!
//! The authority/replay evidence, source-authority audit, credential use receipt,
//! served source coverage, knowledge-unit sharing scope, tenancy and denial samples
//! live in the new crate `medulla-identity-core-types-relations` (same layer).
//!
//! The identity store itself (`IdentityStore`, its transitions, the RBAC projection, the
//! SQL relations and the policy-bundle binding) lives in `medulla-identity-core-types-store`.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// The access-control vocabulary: roles, grants, resource selectors and request context claims
// (MEDULLA-SDLC-R021.4 moved it here from `medulla-types`).
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod acl;
// MEDULLA-SCM-R013 — graph-native symbol edits.
#[cfg(any(test, feature = "test-support"))]
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod identity_fixtures;
// The engine-owned identity store: principals, credentials,
// sessions, roles/groups/IdPs, the auth-mode singleton and scope classes.
#[allow(missing_docs)] // docs pending: moved facade module (doc-fill lane removes this)
pub mod identity;
