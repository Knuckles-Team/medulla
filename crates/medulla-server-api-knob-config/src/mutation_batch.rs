//! Admission steps that run before a write set is compiled into a durable batch.

pub mod edit_status;
pub mod identity_metadata;
pub mod node_stamp;
