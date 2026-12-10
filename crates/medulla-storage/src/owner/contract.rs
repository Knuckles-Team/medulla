//! The closed table contract every declared physical table carries.
//!
//! One entry per table name: its redb key/value types, its codecs, its
//! ownership and scope class, and its capability mask. The owner manifest is
//! the hash of exactly these contracts, so a divergent redeclaration anywhere
//! fails the manifest digest closed.

use crate::owner::graph_shard;
use crate::owner::layout::{OwnerLayout, OWNER_LAYOUT_DOMAINS};
use crate::owner::persisted_layout::LayoutPredecessor;
use crate::owner::registry::owner_table_names;
use crate::physical::manifest::{TableContract, TableOwnership, TableScope};
use medulla_storage_schema::graph_shard::is_derived_index;
use medulla_storage_schema::{key_type_id, logical_codec_id, table_capabilities, value_type_id};

pub(crate) fn expected_table_contracts(layout: OwnerLayout) -> Vec<TableContract> {
    medulla_storage_recovery::tables::ledger_table_names()
        .into_iter()
        .map(|name| table_contract(name, None))
        .chain(
            owner_table_names(layout)
                .iter()
                .map(|name| table_contract(name, Some(layout))),
        )
        .collect()
}

/// The contracts of a declared predecessor of `layout` whose owner tables are `owner_tables`:
/// the current ones, then the tables the current layout retired (see
/// `dropped_owner_table_names`), so a predecessor's frozen digest is reproduced exactly. A
/// table renamed in place keeps its position under its retired name only in a predecessor
/// that still carries the retired name; a later predecessor already has the current one.
pub(crate) fn predecessor_table_contracts(
    layout: OwnerLayout,
    owner_tables: &[&str],
) -> Vec<TableContract> {
    let mut contracts = expected_table_contracts(layout);
    for (retired, current) in super::registry::renamed_owner_table_names(layout)
        .iter()
        .filter(|(retired, _)| owner_tables.contains(retired))
    {
        if let Some(slot) = contracts
            .iter_mut()
            .find(|contract| contract.table_id == *current)
        {
            *slot = table_contract(retired, Some(layout));
        }
    }
    contracts.extend(
        super::registry::dropped_owner_table_names(layout)
            .iter()
            .map(|name| table_contract(name, Some(layout))),
    );
    contracts
}

/// The graph-shard table whose stored row shape moved to logical schema revision 2 when the
/// reservation record lost its `tombstone` field (MEDULLA-PLACEMENT-R781.4).
const RESERVATIONS_TABLE: &str = "resource_reservations";

/// The logical schema revision a declared predecessor froze for the reservation table. Every
/// graph-shard predecessor up to and including the one declared by R781.4 carries revision 1.
fn frozen_reservation_schema_id(predecessor: &LayoutPredecessor) -> String {
    format!(
        "eg.logical.{RESERVATIONS_TABLE}.v{}",
        crate::owner::lineage::frozen_reservation_revision(predecessor)
    )
}

/// Reset to the revision `predecessor` froze every table contract whose logical schema revision
/// the current layout has moved past, so a predecessor's frozen digest is reproduced exactly.
pub(crate) fn freeze_logical_revisions(
    predecessor: &LayoutPredecessor,
    contracts: &mut [TableContract],
) {
    if predecessor.layout != OwnerLayout::GraphShard {
        return;
    }
    let frozen = frozen_reservation_schema_id(predecessor);
    for contract in contracts
        .iter_mut()
        .filter(|contract| contract.table_id == RESERVATIONS_TABLE)
    {
        contract.logical_schema_id = frozen.clone();
    }
}

/// Whether the reservation table of `tables` carries the revision `predecessor` froze. A
/// predecessor of any other layout has no revised table and always agrees.
pub(crate) fn frozen_revisions_agree(
    predecessor: &LayoutPredecessor,
    tables: &[TableContract],
) -> bool {
    if predecessor.layout != OwnerLayout::GraphShard {
        return true;
    }
    let frozen = frozen_reservation_schema_id(predecessor);
    tables
        .iter()
        .filter(|contract| contract.table_id == RESERVATIONS_TABLE)
        .all(|contract| contract.logical_schema_id == frozen)
}

/// The contracts of one declared predecessor: [`predecessor_table_contracts`] at the logical
/// schema revisions that predecessor froze.
pub(crate) fn predecessor_contracts_of(predecessor: &LayoutPredecessor) -> Vec<TableContract> {
    let mut contracts = predecessor_table_contracts(predecessor.layout, predecessor.owner_tables);
    freeze_logical_revisions(predecessor, &mut contracts);
    contracts
}

/// The current logical schema revision of one table. Every table is at revision 1 except the
/// graph-shard reservation table, whose row shape lost its `tombstone` field.
fn logical_schema_revision(name: &str, owner: Option<OwnerLayout>) -> u32 {
    match (owner, name) {
        (Some(OwnerLayout::GraphShard), RESERVATIONS_TABLE) => 2,
        _ => 1,
    }
}

/// Contract for one ledger table, which no owner layout owns.
pub(crate) fn ledger_table_contract(name: &str) -> TableContract {
    table_contract(name, None)
}

/// Contract for one owner table under the layout that declares it.
pub(crate) fn expected_owner_table_contract(name: &str, layout: OwnerLayout) -> TableContract {
    table_contract(name, Some(layout))
}

pub(crate) fn table_contract(name: &str, owner: Option<OwnerLayout>) -> TableContract {
    let ownership = if owner.is_some() {
        TableOwnership::Owner
    } else {
        TableOwnership::Ledger
    };
    let index = matches!(
        name,
        "mutation_outbox_topic_index"
            | "analytics_job_ready_by_priority"
            | "analytics_job_ready_by_capability"
            | "analytics_job_scheduler_meta"
            | "analytics_job_lease_by_worker"
            | "analytics_job_lease_by_expiry"
            | "analytics_job_active_totals_by_tenant"
            | "analytics_job_by_deadline"
            | "analytics_job_cancellation_reconcile"
            | "analytics_job_task_queue_totals"
            | "analytics_job_task_queue_oldest"
            | "semantic_binding_heads"
            | "semantic_lexical_manifests"
            | "semantic_ann_manifests"
            | "semantic_vectors"
    ) || (owner == Some(OwnerLayout::GraphShard) && is_derived_index(name));
    let shared = matches!(name, "cas_chunks" | "cas_refcount");
    let key_type_id = key_type_id(name);
    let value_type_id = value_type_id(name);
    TableContract {
        table_id: name.to_string(),
        schema_id: format!("eg.redb.{name}.v1"),
        key_type_id: key_type_id.to_string(),
        value_type_id: value_type_id.to_string(),
        key_codec: "redb-native-key-v1".to_string(),
        value_codec: "redb-native-value-v1".to_string(),
        logical_schema_id: format!(
            "eg.logical.{name}.v{}",
            logical_schema_revision(name, owner)
        ),
        logical_codec_id: logical_codec_id(name).to_string(),
        ownership,
        domain: owner.map(|layout| OWNER_LAYOUT_DOMAINS[layout as usize]),
        scope: if shared {
            TableScope::SharedService
        } else if let Some(scope) = shard_scope(name, owner) {
            scope
        } else if matches!(
            owner,
            Some(
                OwnerLayout::Rbac
                    | OwnerLayout::Jobs
                    | OwnerLayout::Statechart
                    | OwnerLayout::Kv
                    | OwnerLayout::PathIndex
                    | OwnerLayout::Blob
                    | OwnerLayout::RequestReplay
                    | OwnerLayout::VizProvenance
                    | OwnerLayout::ColdTier
                    | OwnerLayout::TenantCatalog
                    | OwnerLayout::NodeInfo
                    | OwnerLayout::ClusterHierarchy
                    | OwnerLayout::AgentLibrary
                    | OwnerLayout::BranchRegistry
                    | OwnerLayout::RetrievalState
                    | OwnerLayout::SchedulerConfig
                    | OwnerLayout::GraphSourceBindings
                    | OwnerLayout::ObserveStartup
            )
        ) {
            TableScope::StorePrivate
        } else if owner.is_some()
            || !matches!(name, "mutation_store_root" | "mutation_owner_manifest")
        {
            TableScope::Serving
        } else {
            TableScope::Physical
        },
        capabilities: table_capabilities(name),
        index,
        derived: index,
    }
}

/// The graph shard classifies its tables' scope per table rather than per
/// layout: most keys lead with the graph name (the serving scope), while the
/// Raft, cross-shard, matview, canary and series rows belong to the file.
fn shard_scope(name: &str, owner: Option<OwnerLayout>) -> Option<TableScope> {
    if owner != Some(OwnerLayout::GraphShard) {
        return None;
    }
    graph_shard::scope(name)
}
