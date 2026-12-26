//! Layer: service.
//! medulla-server-request-identity: Who asks and on whose authority: OIDC, authority, server context and replay protection.
//! Budget: 15,000 lines of Rust.

/// The module `authority_context`.
#[allow(missing_docs)]
pub mod authority_context;
/// The module `client_session`.
pub mod client_session;
/// The module `identity_view`.
#[allow(missing_docs)]
pub mod identity_view;
/// The module `oidc`.
#[cfg(feature = "oidc")]
#[allow(missing_docs)]
pub mod oidc;
/// / The opaque key of an identity.
pub mod opaque_key;
/// / The authority of a request as a replicated graph write carries it.
pub mod raft_authority;
/// The module `request_replay`.
#[allow(missing_docs)]
pub mod request_replay;
/// The module `server_context`.
pub mod server_context;
/// The module `work_item_submitter`.
pub mod work_item_submitter;
