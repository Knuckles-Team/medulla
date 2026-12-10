//! The engine's outbound TLS configuration, re-exported from its one home in
//! `medulla-outbound-tls` (MEDULLA-DURABLE-KERNEL-R881.1), plus the object-store
//! HTTP connector built over it (MEDULLA-DURABLE-KERNEL-R881.3).

pub use medulla_outbound_tls::*;

/// The object-store HTTP connector over the explicit TLS configuration
/// (MEDULLA-DURABLE-KERNEL-R881.3).
#[cfg(feature = "outbound-tls-object-store")]
mod object_store_connector;
#[cfg(feature = "outbound-tls-object-store")]
pub use object_store_connector::{s3_builder_from_env, ObjectStoreTlsConnector};

#[cfg(all(test, feature = "outbound-tls-object-store"))]
mod tests;
