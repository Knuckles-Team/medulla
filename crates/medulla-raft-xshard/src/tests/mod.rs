//! Crate-level inventory tests.

// MEDULLA-CONTRACT-R067.15: the inventory names the drain lifecycle machine,
// which exists only with `raft`; the module follows that feature.
#[cfg(feature = "raft")]
mod machine_inventory;
