//! The row rewrites of the offline owner-store upgrades. Each function works on a
//! transaction that only the storage authority can open.

pub mod capacity_lease_state;
pub mod component_kinds;
pub mod problems;
pub mod reservation_tombstone;
pub mod stored_query_owner;
mod stored_rows;
