//! medulla-identity-core-types-relations: authority and replay evidence,
//! source-authority audits, credential-use receipts, served source coverage,
//! knowledge-unit sharing scope, tenancy, denial samples and derived
//! tenancy claims — the self-contained data half split out of
//! medulla-identity-core-types.
//!
//! Layer L1 (MEDULLA-CONTRACT-R056.11); it depends only on
//! `medulla-types-contract`. Budget: 15,000 lines of Rust.

#![forbid(unsafe_code)]
#![deny(missing_docs)]

// Immutable authority and replay evidence consumed by the mutation kernel.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod authority;
// RF-RULING-004 — typed audit entries for source selection evidence.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod authority_audit;
// MEDULLA-IDENTITY-R753 — the credential use receipt.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod credential_receipt;
// MEDULLA-IDENTITY-R610 — a bounded, rate-limited sample of authorization denials.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod denials;
// MEDULLA-SRC-AUTH-R004 — principal-owned knowledge units with explicit sharing scope.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod segment;
// MEDULLA-SRC-AUTH-R004.6.1 — the wire verdicts and reply of the served SourceCoverage.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod source_coverage;
// MEDULLA-IDENTITY-R610 — tenant parent chains, secured reads and ownership claims.
#[allow(missing_docs)] // docs pending: moved module (doc-fill lane removes this)
pub mod tenancy;
