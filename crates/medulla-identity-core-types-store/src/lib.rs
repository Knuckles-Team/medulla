//! medulla-identity-core-types-store: the identity store.
//!
//! `IdentityStore`, its one `apply` entry point and every transition, the RBAC
//! projection, the SQL relations and the policy-bundle binding. Split from
//! `medulla-identity-core-types`, which keeps the data model, ops, requests and
//! views this crate applies.
//!
//! Layer L1 (MEDULLA-CONTRACT-R056.11); it depends on `medulla-identity-core-types`.
//! Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

mod policy_bundle;
mod projection;
mod relations;
// The engine-owned identity store: principals, credentials,
// sessions, roles/groups/IdPs, the auth-mode singleton and scope classes.
pub mod store;
#[cfg(test)]
mod tests;
