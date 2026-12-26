//! Admission steps that run before a write set is compiled into a durable batch.

pub mod edit_status;
pub mod identity_metadata;
pub mod node_stamp;
pub mod node_transaction_time;
pub mod person_rows;
