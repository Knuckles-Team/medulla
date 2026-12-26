//! Entity-level three-way merge (MEDULLA-BRANCH-MERGE-R004).
//!
//! `handle_branch_merge` (R003) calls [`merge_entities`] when the merge
//! outcome is neither `up_to_date` nor `fast_forward`. The three versions of
//! each entity are read from the pinned snapshots of the base, source and
//! target heads (R006 `BranchReadAt`) and compared entity by entity:
//!
//! - unchanged on both sides stays on the target without row copy;
//! - changed on one side is adopted;
//! - changed on both sides becomes a conflict for R005's `ConflictRecord` —
//!   unless both sides made the identical change, which converges: it reads
//!   as unchanged, publishes nothing and records no conflict.
//!
//! Every entity whose version differs from the base passes schema, constraint
//! and ABox validation through the authority of
//! MEDULLA-DECISION-ENGINE-R102.1 ([`SchemaRepairActivation`]); this module
//! adds no second validator. A single failure refuses the whole merge with
//! [`MergeAdoptionRefusal`] (`MERGE_ADOPTION_INVALID{entity}`) and publishes
//! nothing. File-level line merge for source files is the separate row
//! MEDULLA-BRANCH-MERGE-R010. Writes: none until R007 publishes the atomic
//! result.

use std::collections::{BTreeMap, BTreeSet};

use medulla_catalog_schema_types::graph_schema::shadow_branch::SchemaRepairActivation;

/// One entity's identity inside one graph (MEDULLA-REPO-INGEST-R009.1).
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum EntityIdentity {
    /// A node: `(tenant, type, key)`.
    Node {
        tenant: String,
        node_type: String,
        key: String,
    },
    /// An edge: `(source, target, relation_type)`.
    Edge {
        source: String,
        target: String,
        relation_type: String,
    },
}

impl EntityIdentity {
    /// The wire description rendered inside `MERGE_ADOPTION_INVALID{entity}`.
    pub fn describe(&self) -> String {
        match self {
            Self::Node {
                tenant,
                node_type,
                key,
            } => format!("node({tenant},{node_type},{key})"),
            Self::Edge {
                source,
                target,
                relation_type,
            } => format!("edge({source},{target},{relation_type})"),
        }
    }
}

/// One pinned-snapshot version of an entity: its ordered property values.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EntityVersion {
    /// Ordered property values; two versions are equal iff every property is.
    pub properties: BTreeMap<String, String>,
}

/// The pinned-snapshot read of one branch head (R006 `BranchReadAt`): every
/// entity present at that head and its version. Absence from the snapshot is
/// a deletion.
pub type EntitySnapshot = BTreeMap<EntityIdentity, EntityVersion>;

/// The R102.1 activation authority recorded for each entity whose version the
/// merge claims. The merge itself adds no second validator: each recorded
/// gate is checked through
/// [`SchemaRepairActivation::checked_for_activation`], and nothing else.
pub type ValidationGates = BTreeMap<EntityIdentity, SchemaRepairActivation>;

/// The planned target state of one three-way merge; R007 publishes it
/// atomically. A merge that cannot complete never produces one.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MergePlan {
    /// One-sided changes adopted from the source: `Some(version)` is the row
    /// R007 copies into the target, `None` is a deletion R007 removes from it.
    pub adopted_from_source: BTreeMap<EntityIdentity, Option<EntityVersion>>,
    /// One-sided changes held on the target: already there, no row copy.
    pub held_on_target: BTreeMap<EntityIdentity, EntityVersion>,
    /// Unchanged on both sides: stays on the target without row copy. A
    /// change both sides made identically (a re-merge of an already-published
    /// write) converges here too: the target's row is that change.
    pub unchanged: Vec<EntityIdentity>,
    /// Changed on both sides: R005 raises a `ConflictRecord` per identity.
    pub conflicts: Vec<EntityIdentity>,
}

impl MergePlan {
    /// The target state after R007 publishes: the current target rows plus the
    /// adopted source rows (a deletion adoption removes the row). Conflicts
    /// keep the target's row until R005 resolves them.
    pub fn published_target(&self, target: &EntitySnapshot) -> EntitySnapshot {
        let mut published = target.clone();
        for (identity, version) in &self.adopted_from_source {
            match version {
                Some(version) => {
                    published.insert(identity.clone(), version.clone());
                }
                None => {
                    published.remove(identity);
                }
            }
        }
        published
    }
}

/// Refuses the whole merge: an entity the merge claims failed the R102.1
/// authority (or has no recorded gate). Nothing publishes; R007 never runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MergeAdoptionRefusal {
    /// The entity whose claimed version failed validation.
    pub entity: EntityIdentity,
    /// The authority's refusal detail.
    pub detail: String,
}

impl MergeAdoptionRefusal {
    /// The registered refusal code.
    pub const CODE: &'static str = "MERGE_ADOPTION_INVALID";

    /// The refusal code carried by this refusal.
    pub fn code(&self) -> &'static str {
        Self::CODE
    }

    /// The wire message: `MERGE_ADOPTION_INVALID{entity}`.
    pub fn message(&self) -> String {
        format!("{}{{{}}}", Self::CODE, self.entity.describe())
    }
}

impl std::fmt::Display for MergeAdoptionRefusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for MergeAdoptionRefusal {}

/// The entity-level three-way merge (MEDULLA-BRANCH-MERGE-R004).
///
/// `base`, `source` and `target` are the pinned snapshots of the merge base,
/// the source head and the target head (R006 `BranchReadAt`). `gates` records
/// the R102.1 activation authority of every entity whose version the merge
/// claims.
///
/// Outcomes per entity: unchanged on both sides stays on the target without
/// row copy; changed on one side is adopted (from the source, or held on the
/// target); changed on both sides becomes a conflict for R005 — unless the
/// two sides made the identical change, which converges (unchanged, no row
/// copy, no conflict). Every claimed entity must pass
/// [`SchemaRepairActivation::checked_for_activation`]; one failure refuses the
/// whole merge with [`MergeAdoptionRefusal`] and publishes nothing.
pub fn merge_entities(
    base: &EntitySnapshot,
    source: &EntitySnapshot,
    target: &EntitySnapshot,
    gates: &ValidationGates,
) -> Result<MergePlan, MergeAdoptionRefusal> {
    // Every identity present in any snapshot; `BTreeSet` order keeps the
    // refusal deterministic when more than one claim fails.
    let mut identities: BTreeSet<&EntityIdentity> = base.keys().collect();
    identities.extend(source.keys());
    identities.extend(target.keys());

    let mut plan = MergePlan::default();
    let mut claimed: BTreeSet<EntityIdentity> = BTreeSet::new();
    for identity in identities {
        let base_v = base.get(identity);
        let source_v = source.get(identity);
        let target_v = target.get(identity);
        match (base_v != source_v, base_v != target_v) {
            (false, false) => plan.unchanged.push(identity.clone()),
            (true, false) => {
                plan.adopted_from_source
                    .insert(identity.clone(), source_v.cloned());
                claimed.insert(identity.clone());
            }
            (false, true) => {
                plan.held_on_target.insert(
                    identity.clone(),
                    target_v.cloned().expect("changed implies present"),
                );
                claimed.insert(identity.clone());
            }
            (true, true) if source_v == target_v => {
                // Both sides made the identical change — a re-merge of a
                // write the target already holds: the target's row is that
                // change, so nothing publishes and nothing conflicts
                // (specs/branch-merge/plan.md, 2026-12-14).
                plan.unchanged.push(identity.clone());
            }
            (true, true) => plan.conflicts.push(identity.clone()),
        }
    }

    for identity in claimed {
        let gate = match gates.get(&identity) {
            Some(gate) => gate,
            None => {
                return Err(MergeAdoptionRefusal {
                    entity: identity,
                    detail: "no recorded R102.1 activation gate".to_string(),
                });
            }
        };
        if let Err(detail) = gate.checked_for_activation() {
            return Err(MergeAdoptionRefusal {
                entity: identity,
                detail,
            });
        }
    }

    Ok(plan)
}
