//! A deleted graph leaves no row that a new graph of the same name could find
//! (MEDULLA-DURABLE-KERNEL-R007.3).

use std::collections::BTreeSet;

use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
use medulla_protocol_types::mutation_batch::{MutationOperation, VersionExpectation};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage::{owner_row_key, owner_table_names, OwnerLayout, RowKey};
use medulla_store::redb_store::shard::{DrainCommit, Shard, ShardWrite};
use medulla_store::redb_store::store_read::{read_graph_identity, read_mutation_graph_version};
use medulla_store::redb_store::DurableCrypto;
use medulla_store_apply::redb_store::crossmodal::{commit_crossmodal, CrossModalStaged};
use medulla_store_apply::redb_store::dump::{
    read_graph_dump_page, read_graph_table_rows, PageCursorRef,
};
use medulla_store_apply::redb_store::mutation_fixtures::{batch, commit_at, node, open};
use medulla_store_apply::redb_store::store_cleanup::purge_graph_rows;
use medulla_store_apply::redb_store::store_control::{commit_ops, DrainInput};

use super::restore_round_trip_tests::SeedFloorRows;

const GRAPH: &str = "graph-a";
const NEIGHBOUR: &str = "graph-b";

/// A delete refuses while a graph holds a live reservation or lane, so these hold no row.
const DRAINED: [&str; 3] = [
    "development_lane_holds",
    "resource_reservation_tenant_index",
    "resource_reservations",
];
/// The audit record of a graph outlives the graph.
const KEPT: [&str; 2] = ["audit_chain", "audit_requests"];

/// Every table that holds a row of `graph`.
fn tables_with_rows(shard: &Shard, graph: &str) -> BTreeSet<String> {
    let mut found: BTreeSet<String> = read_graph_table_rows(shard, graph)
        .unwrap()
        .into_iter()
        .filter(|table| !table.rows.is_empty())
        .map(|table| table.table)
        .collect();
    let first = PageCursorRef {
        node_offset: 0,
        edge_offset: 0,
        node_after: None,
        edge_after: None,
        page_size: 100,
    };
    let page = read_graph_dump_page(shard, graph, DurableCrypto::none(), first).unwrap();
    if let Some(page) = page {
        if !page.nodes.is_empty() {
            found.insert("nodes".to_string());
        }
        if !page.edges.is_empty() {
            found.insert("edges".to_string());
        }
    }
    found
}

/// Every table a graph can own a row in, without the ones a delete needs drained.
fn seeded_tables() -> BTreeSet<String> {
    owner_table_names(OwnerLayout::GraphShard)
        .iter()
        .filter(|name| owner_row_key(name, OwnerLayout::GraphShard) == RowKey::ScopePrefixed)
        .filter(|name| !DRAINED.contains(name))
        .map(|name| name.to_string())
        .collect()
}

fn drain(shard: &Shard, id: &str, ops: Vec<(String, Method)>) {
    let mut ops = ops;
    commit_ops(
        shard,
        DrainInput {
            ops: &mut ops,
            raft_log_ops: &mut Vec::new(),
            write_counts: &mut Vec::new(),
            drain_id: id,
            committed_at_ms: 1,
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut medulla_store::redb_store::AuditTailCache::new(),
    )
    .unwrap();
}

/// Put a row of `graph` into every table of [`seeded_tables`].
fn seed(shard: &Shard, graph: &str, id: &str) {
    drain(
        shard,
        &format!("{id}-rows"),
        vec![
            (graph.to_string(), node("a", 1)),
            (graph.to_string(), node("b", 2)),
            (
                graph.to_string(),
                Method::AddEdge {
                    source_id: "a".to_string(),
                    target_id: "b".to_string(),
                    properties_msgpack: rmp_serde::to_vec_named(
                        &serde_json::json!({"relationship": "links"}),
                    )
                    .unwrap(),
                },
            ),
        ],
    );
    let mut skipped = DRAINED.to_vec();
    // The drain above wrote a true first line; a second one would break the chain.
    skipped.push("audit_chain");
    let members = shard.graph_members(&[graph]).unwrap();
    let (group, batches) = shard.admit_maintenance(&members, id).unwrap();
    let write = ShardWrite::open(shard, &group, &members, &batches).unwrap();
    let seeded = (|| {
        let member = write.graph(graph)?;
        medulla_storage::visit_graph_scoped_tables(&mut SeedFloorRows {
            member,
            graph,
            skipped: &skipped,
        })
    })();
    let finished = write.finish();
    seeded.unwrap();
    finished.unwrap();
    shard
        .commit_drain_with(group, &batches, 2, DrainCommit::default())
        .unwrap();
    assert_eq!(tables_with_rows(shard, graph), seeded_tables());
}

/// Commit one lifecycle batch, as a served create or delete does.
fn lifecycle(shard: &Shard, id: &str, method: Method) {
    let mut batch = batch(id, &format!("{id}-key"));
    batch.version_expectation =
        VersionExpectation::Graph(read_mutation_graph_version(shard, GRAPH).unwrap());
    batch.operations = vec![MutationOperation {
        ordinal: 0,
        surface: MutationSurface::Lifecycle,
        domain: DurabilityDomain::Lifecycle,
        method,
    }]
    .into();
    batch
        .reseal_envelope(medulla_types_contract::contract::Digest256::from_bytes(
            [1_u8; 32],
        ))
        .unwrap();
    commit_at(shard, &batch, None).unwrap();
}

fn create() -> Method {
    Method::CreateGraph {
        graph_name: GRAPH.to_string(),
        graph_type: GraphType::Global,
    }
}

fn delete() -> Method {
    Method::DeleteGraph {
        graph_name: GRAPH.to_string(),
    }
}

fn delete_by_batch(shard: &Shard) {
    lifecycle(shard, "delete", delete());
}

fn delete_by_drain(shard: &Shard) {
    drain(shard, "delete", vec![(GRAPH.to_string(), delete())]);
}

fn delete_by_crossmodal(shard: &Shard) {
    commit_crossmodal(
        shard,
        GRAPH,
        CrossModalStaged {
            methods: &[delete()],
            vectors: &[],
            blob_refs: &[],
            measurements: &[],
        },
        "delete",
        3,
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut medulla_store::redb_store::AuditTailCache::new(),
    )
    .unwrap();
}

fn delete_by_purge(shard: &Shard) {
    purge_graph_rows(shard, GRAPH).unwrap();
}

fn only_kept(shard: &Shard) -> Vec<String> {
    tables_with_rows(shard, GRAPH)
        .into_iter()
        .filter(|table| !KEPT.contains(&table.as_str()))
        .collect()
}

/// The tables where a graph that was just created holds a row that a graph of that name in a store
/// without any graph before it does not hold. A new graph writes that its list entries are whole.
fn found_by_the_new_graph(shard: &Shard) -> Vec<String> {
    let first = open(&medulla_store::redb_store::temp_path(
        "medulla-delete",
        "first",
    ));
    lifecycle(&first, "create", create());
    let own = read_graph_table_rows(&first, GRAPH).unwrap();
    let rows = read_graph_table_rows(shard, GRAPH).unwrap();
    only_kept(shard)
        .into_iter()
        .filter(|name| {
            let of = |tables: &[_]| -> Option<_> {
                let mut tables = tables.iter();
                tables
                    .find(|table: &&medulla_storage_recovery::tables::TableRows| {
                        table.table == *name
                    })
                    .cloned()
            };
            of(&own).is_none() || of(&own) != of(&rows)
        })
        .collect()
}

// spec: MEDULLA-DURABLE-KERNEL-R007.3
#[test]
fn every_way_to_delete_a_graph_empties_every_table_of_that_graph_only() {
    type Delete = fn(&Shard);
    let ways: [(&str, Delete); 4] = [
        ("batch", delete_by_batch),
        ("drain", delete_by_drain),
        ("crossmodal", delete_by_crossmodal),
        ("purge", delete_by_purge),
    ];
    let mut left = Vec::new();
    for (way, delete) in ways {
        let shard = open(&medulla_store::redb_store::temp_path("medulla-delete", way));
        lifecycle(&shard, "create", create());
        seed(&shard, GRAPH, "seed-a");
        seed(&shard, NEIGHBOUR, "seed-b");
        let neighbour = read_graph_table_rows(&shard, NEIGHBOUR).unwrap();

        delete(&shard);
        let rows = only_kept(&shard);
        if !rows.is_empty() {
            left.push(format!("{way} leaves {rows:?}"));
        }
        if read_graph_identity(&shard, GRAPH).unwrap().is_some() {
            left.push(format!("{way} leaves the catalog row"));
        }
        assert_eq!(
            read_graph_table_rows(&shard, NEIGHBOUR).unwrap(),
            neighbour,
            "{way} changed another graph"
        );

        lifecycle(&shard, "create-again", create());
        let rows = found_by_the_new_graph(&shard);
        if !rows.is_empty() {
            left.push(format!("after {way} a new graph finds {rows:?}"));
        }
    }
    assert!(left.is_empty(), "{left:#?}");
}

/// A store written by an earlier version holds rows of graphs that were deleted there.
// spec: MEDULLA-DURABLE-KERNEL-R007.3
#[test]
fn a_new_graph_starts_without_the_rows_an_earlier_version_left() {
    let shard = open(&medulla_store::redb_store::temp_path(
        "medulla-delete",
        "leftovers",
    ));
    seed(&shard, GRAPH, "seed-a");
    medulla_store::redb_store::remove_graph_catalog_row(&shard, GRAPH).unwrap();

    lifecycle(&shard, "create", create());
    assert_eq!(found_by_the_new_graph(&shard), Vec::<String>::new());

    // A create of a graph that exists removes nothing.
    seed(&shard, GRAPH, "seed-live");
    lifecycle(&shard, "create-existing", create());
    assert_eq!(tables_with_rows(&shard, GRAPH), seeded_tables());
}

/// `ClearGraph` empties a graph that goes on existing. What it keeps is the behaviour of
/// 3.3.6 as documented in the operations runbook, not a promise that it is complete.
// spec: MEDULLA-DURABLE-KERNEL-R007.3
#[test]
fn clear_graph_keeps_exactly_the_documented_tables() {
    let shard = open(&medulla_store::redb_store::temp_path(
        "medulla-delete",
        "clear",
    ));
    lifecycle(&shard, "create", create());
    seed(&shard, GRAPH, "seed-a");
    drain(
        &shard,
        "clear",
        vec![(GRAPH.to_string(), Method::ClearGraph)],
    );
    let kept: Vec<String> = tables_with_rows(&shard, GRAPH).into_iter().collect();
    let documented = [
        "audit_chain",
        "audit_requests",
        "change_blobs",
        "change_cursors",
        "change_envelopes",
        "change_evidence",
        "change_features",
        "change_lineage",
        "change_policies",
        "content_versions",
        "graph_creator",
        "observer_events",
        "provenance_anchor_members",
        "work_item_admitted_requests",
        "work_item_current_plans",
        "work_item_effect_receipts",
        "work_item_run_checkpoints",
        "work_item_transitions",
        "write_days",
    ];
    assert_eq!(kept, documented);
}
