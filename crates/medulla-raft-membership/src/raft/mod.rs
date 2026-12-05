//! medulla-raft-membership: the membership-shrink partition of in-engine Raft
//! replication (CONCEPT:AU-KG.ingest.source-sync-canonical, the `cluster` tier).
//!
//! The self-contained membership-shrink admission contract ([`membership_shrink`])
//! plus the two root names it names through this root: `GroupId` (defined by
//! `medulla_direct_state::direct_state`, imported here — private use bindings are
//! visible to descendant modules) and `NodeId`.
//!
//! MEDULLA-CONTRACT-R076.3 row-23 honest partial: the split driver's routed
//! full-root copy was not mechanically viable on this side — the shared type
//! machinery (MedullaRaft/RaftHandle/AppCtx) names `store::MedullaStore` and the
//! stayed submodule set, neither of which exists in this crate, and the copy
//! arrived with its items detached from their docs/attrs. Nothing outside this
//! crate references the new side's raft root beyond `membership_shrink::*` (the
//! origin's multi/placement/membership_removal and the served-vocabulary proofs),
//! so the type machinery stays in medulla-raft and this root carries only the
//! moved partition's own names.
//!
//! Budget: 15,000 lines of Rust.

#![cfg(feature = "raft")]

use medulla_direct_state::direct_state::GroupId;

/// Raft node id — a small integer assigned per cluster member.
pub type NodeId = u64;

/// Durable drain/safety contract for Raft membership shrink.
pub mod membership_shrink;
