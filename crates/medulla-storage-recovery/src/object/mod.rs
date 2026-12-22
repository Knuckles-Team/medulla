//! The object-store namespace of the storage layer: archive segments
//! (`archive`, R006), the row-page segment (`rows`, R002 and R003.2), the
//! commit-before-ack path (`commit`, R003), the read path (`fetch`, R002), and
//! the comparative-cost action counter (`counting`, R005). Each is a single
//! declaration point over the shared `object_store` trait.

#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
/// Archive segments over an object store.
#[allow(missing_docs)] // docs pending: moved partition of medulla-storage
pub mod archive;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod commit;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod counting;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod fetch;
#[allow(missing_docs)] // docs pending: moved partition of medulla-storage
pub mod rows;
