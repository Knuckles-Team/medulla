//! Physical identity of one durable owner file: its incarnation, its persisted
//! root, its scope bindings, and its read-only validation handle.

pub mod binding;
pub mod clean_marker;
pub mod creation;
pub(crate) mod fault_latch;
mod kept_bindings;
pub mod manifest;
pub mod open_stores;
pub mod root;
