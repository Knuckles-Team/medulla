//! Object-store seams moved from medulla-storage's object module: the
//! commit-before-ack path (`commit`, R003), the read path (`fetch`, R002), and
//! the comparative-cost action counter (`counting`, R005). Each is a single
//! declaration point over the shared `object_store` trait.

#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod commit;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod counting;
#[allow(missing_docs)] // docs pending: moved partition (MEDULLA-CONTRACT-R076.3 row 9)
pub mod fetch;
