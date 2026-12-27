//! The shard file's fixed durable shape: its reserved control scope and the
//! kernel-owned GraphShard table census.

use super::control::{
    clear_xshard_decision, get_xshard_decision, get_xshard_decision_retain, put_xshard_decision,
    put_xshard_recoverable_pending,
};
#[cfg(feature = "compute-dist")]
use super::control::{put_matview, scan_matviews};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_storage::GRAPH_SHARD_CONTROL_GRAPH as SHARD_CONTROL_GRAPH;
use medulla_store::redb_store::shard::Shard;
use medulla_store::redb_store::shard::ShardWrite;
use medulla_store::redb_store::{
    reject_reserved_graph, sanitize, write_graph_meta_with_incarnation, DurableCrypto,
};
use medulla_store_apply::redb_store::store_cleanup::purge_graph_rows;
use medulla_store_apply::redb_store::store_control::commit_ops;

fn temp_path(tag: &str) -> std::path::PathBuf {
    std::env::temp_dir().join(format!(
        "medulla-shard-control-{tag}-{}-{}.redb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

/// Materialize a shard file exactly as the production composition root does.
fn bootstrap(path: &std::path::Path) -> Shard {
    Shard::open(path).unwrap()
}

/// The kernel and the durable tier name the SAME reserved scope.
#[test]
fn the_kernel_reserves_the_same_control_scope_the_durable_tier_refuses() {
    assert_eq!(
        medulla_storage::reserved_control_graph(medulla_storage::OwnerLayout::GraphShard),
        Some(SHARD_CONTROL_GRAPH)
    );
    assert!(reject_reserved_graph(medulla_storage::GRAPH_SHARD_CONTROL_GRAPH).is_err());
}

#[test]
fn the_reserved_control_scope_is_not_a_usable_graph_name() {
    assert!(reject_reserved_graph(SHARD_CONTROL_GRAPH).is_err());
    assert_eq!(sanitize(SHARD_CONTROL_GRAPH), SHARD_CONTROL_GRAPH);
    assert!(reject_reserved_graph(&sanitize(SHARD_CONTROL_GRAPH)).is_err());
    for allowed in ["__commons__", "graph-a", "tenant/graph", ""] {
        assert!(reject_reserved_graph(allowed).is_ok(), "{allowed}");
    }
}

/// Each durable chokepoint refuses, so every entrypoint above it does too.
#[test]
fn every_durable_chokepoint_refuses_the_reserved_control_scope() {
    let path = temp_path("chokepoints");
    let shard = bootstrap(&path);

    assert!(write_graph_meta_with_incarnation(
        &shard,
        SHARD_CONTROL_GRAPH,
        SHARD_CONTROL_GRAPH,
        GraphType::Global,
        None,
        "inc-1",
    )
    .is_err());

    let node = |id: &str| Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(
            &std::collections::BTreeMap::<String, String>::new(),
        )
        .unwrap(),
    };
    let mut ops = vec![
        ("graph-a".to_string(), node("n1")),
        (SHARD_CONTROL_GRAPH.to_string(), node("n2")),
    ];
    let mut log = Vec::new();
    assert!(commit_ops(
        &shard,
        medulla_store_apply::redb_store::store_control::DrainInput {
            ops: &mut ops,
            raft_log_ops: &mut log,
            write_counts: &mut Vec::new(),
            drain_id: "control-chokepoint",
            committed_at_ms: 0
        },
        DurableCrypto::none(),
        #[cfg(feature = "security")]
        &mut medulla_store::redb_store::AuditTailCache::new()
    )
    .is_err());
    let handle = shard.graph("graph-a").unwrap();
    let read = shard.read(&handle).unwrap();
    let nodes = medulla_store::redb_store::StoredRows::open(&read, DurableCrypto::none()).unwrap();
    assert!(!nodes.holds("n1").unwrap());

    assert!(purge_graph_rows(&shard, SHARD_CONTROL_GRAPH).is_err());
    drop(shard);
    let _ = std::fs::remove_file(&path);
}

/// The owner layout is the canonical physical census. The retired private
/// mutation tables must not appear in it; the kernel materializes this exact
/// declaration when `Shard::open` creates the file.
#[test]
fn the_canonical_bootstrap_matches_the_declared_shard_census() {
    let path = temp_path("census");
    let shard = bootstrap(&path);
    let declared = medulla_storage::owner_table_names(medulla_storage::OwnerLayout::GraphShard);
    // 58 -> 59: the tenant-scoped operation audit-append idempotency index
    // `audit_requests`.
    // 59 -> 60: the private current-plan snapshot table `work_item_current_plans`.
    // 60 -> 61: the private checkpoint table `work_item_run_checkpoints`.
    // 61 -> 63: the effect tables `work_item_effect_receipts` and
    // `work_item_admitted_requests` (MEDULLA-DURABLE-KERNEL-R820.1).
    // 63 -> 64: the coordinator-decision certificate table
    // `xshard_decision_certificate` (MEDULLA-DECISION-ENGINE-R036.105.1).
    // 64 -> 66: the per-graph write ledger `write_days` and `graph_creator`
    // (MEDULLA-IDENTITY-R700.7).
    // 66 -> 67: the WorkItem transition ledger `work_item_transitions`
    // (MEDULLA-DURABLE-KERNEL-R028.2.1).
    // 67 -> 68: the tenant observer event log `observer_events`
    // (MEDULLA-IDENTITY-R023.16).
    // 68 -> 67: the mutation ledger of a graph is kept in memory only
    // (MEDULLA-DURABLE-KERNEL-R064.8).
    // 67 -> 68: `nodes` and `edges` become `graph_blocks`, `graph_heads` and `graph_pieces`
    // (MEDULLA-FEDERATED-QUERY-R768.7).
    assert_eq!(declared.len(), 68);

    for retired in [
        "ledger",
        "mutation_batches",
        "mutation_idempotency",
        "mutation_outbox",
        "mutation_lifecycle_head",
        "mutation_graph_version",
        "mutation_fence",
        "mutation_outbox_delivery",
        "mutation_projection_cursor",
    ] {
        assert!(
            !declared.contains(&retired),
            "retired table remains declared: {retired}"
        );
    }

    // Exercise both owner classes through their capabilities. A graph member
    // cannot open file-wide rows, and the control member cannot open graph rows;
    // this is the scope boundary the census makes enforceable.
    let names = vec!["graph-a".to_string()];
    let members = shard.graph_members(&names).unwrap();
    let (group, batches) = shard.admit_maintenance(&members, "census-probe").unwrap();
    let write = ShardWrite::open(&shard, &group, &members, &batches).unwrap();
    write
        .control()
        .open_table(medulla_store::redb_store::GRAPH_META)
        .unwrap();
    let member = write.graph("graph-a").unwrap();
    drop(member.nodes(DurableCrypto::none()).unwrap());
    write.finish().unwrap();
    shard.commit_drain(group, &batches, 0).unwrap();

    drop(shard);
    let _ = std::fs::remove_file(&path);
}

/// A control-row write is REPEATABLE, not first-wins.
///
/// `control_write!` admits the control member as a ledgered maintenance write
/// keyed by its operation id, and the kernel's maintenance claim is first-wins
/// by design: the SECOND write presenting the same claim key resolves as a
/// replay, and a replayed member refuses owner rows
/// ("owner write requires an admitted mutation batch"). Every control operation
/// id used to be derived from its SUBJECT alone -- `matview/put/{name}`,
/// `xshard/decision-clear/{txn_id}` -- so each of these tables could be written
/// exactly ONCE per subject for the life of the store, and every later write
/// failed closed:
///
/// * a materialized view could never be refreshed after its first
///   materialization, and
/// * cross-shard decision cleanup could never run twice for one transaction,
///   which is precisely what crash recovery does when it re-reconciles an
///   in-doubt transaction.
///
/// These writes carry no replay requirement -- their durability is the caller's
/// own 2PC record or refresh protocol, not a first-wins claim -- so their claim
/// key is per ATTEMPT, the same rule `shard::drain_batch` states for the drain
/// id. Note what the assertion below is: the second `put_matview` must WIN, not
/// merely not-error. A replay treated as a silent no-op would look like a fix
/// and would durably drop every refresh after the first.
#[test]
fn control_rows_are_repeatable_writes_not_first_wins_claims() {
    let path = temp_path("control-repeat");
    let shard = bootstrap(&path);

    #[cfg(feature = "compute-dist")]
    {
        put_matview(&shard, "view-1", b"first").unwrap();
        put_matview(&shard, "view-1", b"second").unwrap();
        let stored = scan_matviews(&shard).unwrap();
        assert_eq!(
            stored
                .iter()
                .find(|(name, _)| name == "view-1")
                .map(|(_, blob)| blob.as_slice()),
            Some(&b"second"[..]),
            "a matview refresh must replace the materialization, not be swallowed"
        );
    }

    put_xshard_decision(&shard, "txn-1", true, false).unwrap();
    clear_xshard_decision(&shard, "txn-1").unwrap();
    // Recovery re-reconciling the same in-doubt transaction repeats this step.
    clear_xshard_decision(&shard, "txn-1").unwrap();

    drop(shard);
    let _ = std::fs::remove_file(&path);
}

#[test]
fn coordinator_decision_conflicts_preserve_durable_outcome_after_reopen() {
    for first in [false, true] {
        let path = temp_path("decision-monotonic");
        let shard = bootstrap(&path);
        put_xshard_recoverable_pending(&shard, "txn").unwrap();
        put_xshard_decision(&shard, "txn", first, false).unwrap();
        put_xshard_decision(&shard, "txn", first, false).unwrap();
        assert!(put_xshard_decision(&shard, "txn", !first, true).is_err());
        assert!(put_xshard_recoverable_pending(&shard, "txn").is_err());
        drop(shard);

        let shard = bootstrap(&path);
        assert_eq!(get_xshard_decision(&shard, "txn").unwrap(), Some(first));
        assert!(get_xshard_decision_retain(&shard, "txn").unwrap());
        clear_xshard_decision(&shard, "txn").unwrap();
        clear_xshard_decision(&shard, "txn").unwrap();
        assert_eq!(get_xshard_decision(&shard, "txn").unwrap(), None);
        drop(shard);
        std::fs::remove_file(path).unwrap();
    }
}

#[test]
fn competing_coordinator_decisions_have_one_winner() {
    let path = temp_path("decision-race");
    let shard = std::sync::Arc::new(bootstrap(&path));
    let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
    let contender = |decision| {
        let shard = std::sync::Arc::clone(&shard);
        let barrier = std::sync::Arc::clone(&barrier);
        std::thread::spawn(move || {
            medulla_kernel::test_rendezvous::meet(&barrier, "coordinator decision contenders");
            put_xshard_decision(&shard, "race", decision, true)
        })
    };
    let commit = contender(true);
    let abort = contender(false);
    let commit =
        medulla_kernel::test_rendezvous::join_bounded(commit, "coordinator commit contender");
    let abort = medulla_kernel::test_rendezvous::join_bounded(abort, "coordinator abort contender");
    assert_ne!(commit.is_ok(), abort.is_ok());
    assert_eq!(
        get_xshard_decision(&shard, "race").unwrap(),
        Some(commit.is_ok())
    );
    drop(shard);
    let shard = bootstrap(&path);
    assert_eq!(
        get_xshard_decision(&shard, "race").unwrap(),
        Some(commit.is_ok())
    );
    drop(shard);
    std::fs::remove_file(path).unwrap();
}
