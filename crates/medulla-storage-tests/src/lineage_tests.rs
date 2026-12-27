//! The lineage gate (X11-T1..T5, T8): every layout is pinned, every declared
//! predecessor is refused by name through the real open and the manifest
//! chokepoint, and the operator doc is exactly what the registry renders.

use medulla_direct_state::direct_state::private_local_tempdir;
use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::layout::{layout_digest_over, OwnerLayout};
use medulla_storage::owner::lineage::*;
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage::owner::persisted_layout::LayoutPredecessor;
use medulla_storage::owner::registry::owner_table_names;
use medulla_storage::physical::manifest::OwnerManifest;
use medulla_storage_schema::predecessors::*;
use redb::ReadableDatabase;
use sha2::{Digest, Sha256};
use std::path::Path;

fn identity() -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new("physical:test:lineage").unwrap()
}

fn file_digest(path: &Path) -> Vec<u8> {
    Sha256::digest(std::fs::read(path).unwrap()).to_vec()
}

fn predecessor_manifest(predecessor: &LayoutPredecessor) -> OwnerManifest {
    let mut manifest = OwnerManifest::new(identity(), predecessor.layout).unwrap();
    // The predecessor's own contracts: a table the current layout renamed in place keeps its
    // retired name in a generation that predates the rename, and a retired table is carried.
    manifest.tables = medulla_storage::owner::contract::predecessor_contracts_of(predecessor)
        .into_iter()
        .filter(|table| {
            table.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                || predecessor.owner_tables.contains(&table.table_id.as_str())
        })
        .collect();
    manifest.layout_digest = layout_digest_over(manifest.layout, &manifest.tables);
    manifest
}

/// X11-T1/T6: changing any layout -- a table, a contract, a logical schema
/// revision -- without re-pinning it fails here, naming the layout.
#[test]
fn every_layout_digest_is_pinned() {
    let drifted: Vec<String> = ALL_LAYOUTS
        .iter()
        .filter(|layout| pinned_layout_digest(**layout) != layout_digest_hex(**layout))
        .map(|layout| {
            format!(
                "OwnerLayout::{layout:?} => \"{}\",",
                layout_digest_hex(*layout)
            )
        })
        .collect();
    assert!(
        drifted.is_empty(),
        "these layouts changed without a lineage declaration; declare the predecessor in \
         layout_predecessors and re-pin:\n{}",
        drifted.join("\n")
    );
}

#[test]
fn graph_shard_before_policy_revisions_matches_the_previous_pin() {
    let predecessor = &GRAPH_SHARD_BEFORE_POLICY_REVISIONS;
    let mut contracts: Vec<_> = medulla_storage::owner::contract::predecessor_table_contracts(
        OwnerLayout::GraphShard,
        predecessor.owner_tables,
    )
    .into_iter()
    .filter(|contract| {
        contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
            || predecessor
                .owner_tables
                .contains(&contract.table_id.as_str())
    })
    .collect();
    medulla_storage::owner::contract::freeze_logical_revisions(predecessor, &mut contracts);
    let digest: String = layout_digest_over(OwnerLayout::GraphShard, &contracts)
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect();
    assert_eq!(
        digest,
        "95ef6158378d0aaa4df732937cb0f1e08d6d0d104724de10bacbe110f146dcb6"
    );
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R040.3
#[test]
fn semantic_index_before_promotion_matches_the_previous_pin() {
    let predecessor = &SEMANTIC_INDEX_BEFORE_PROMOTION;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::SemanticIndex)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::SemanticIndex, &contracts),
        SEMANTIC_INDEX_PRE_PROMOTION_DIGEST
    );
}

// spec: MEDULLA-DECISION-ENGINE-R036.106
#[test]
fn rbac_before_profile_grants_matches_the_previous_pin() {
    let predecessor = &RBAC_BEFORE_PROFILE_GRANTS;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::Rbac)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::Rbac, &contracts),
        RBAC_PRE_PROFILE_GRANTS_DIGEST
    );
}

// spec: MEDULLA-TYPED-PACKS-R805.3
#[test]
fn rbac_before_data_products_matches_the_previous_pin() {
    let predecessor = &RBAC_BEFORE_DATA_PRODUCTS;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::Rbac)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::Rbac, &contracts),
        RBAC_PRE_DATA_PRODUCTS_DIGEST
    );
}

// proves R172.5.1: Reward persistence
// spec: MEDULLA-DECISION-ENGINE-R172.5.1
#[test]
fn agent_library_before_capability_reward_matches_the_previous_pin() {
    let predecessor = &AGENT_LIBRARY_BEFORE_CAPABILITY_REWARD;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::AgentLibrary)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::AgentLibrary, &contracts),
        AGENT_LIBRARY_PRE_CAPABILITY_REWARD_DIGEST
    );
}

#[test]
fn the_layout_list_is_complete_and_ordered() {
    for (index, layout) in ALL_LAYOUTS.iter().enumerate() {
        assert_eq!(*layout as usize, index, "{layout:?}");
    }
}

#[test]
fn every_predecessor_is_a_different_table_set_with_a_derived_code() {
    for layout in ALL_LAYOUTS {
        let current = owner_table_names(layout);
        let mut seen = std::collections::BTreeSet::new();
        for predecessor in layout_predecessors(layout) {
            assert_eq!(predecessor.layout, layout);
            // A generation is its table set and the logical schema revision it froze: a
            // generation that changed only a stored row shape keeps the table names
            // (MEDULLA-PLACEMENT-R781.4) and differs from the current layout by revision.
            let revision = frozen_reservation_revision(predecessor);
            assert!(
                predecessor.owner_tables != current
                    || (layout == OwnerLayout::GraphShard && revision < 2),
                "{}",
                predecessor.label
            );
            assert!(
                seen.insert((predecessor.owner_tables, revision)),
                "{}",
                predecessor.label
            );
            assert_eq!(
                predecessor.error_code(),
                format!(
                    "{}_FORMAT_UPGRADE_REQUIRED",
                    layout.canonical_name().to_ascii_uppercase()
                )
            );
        }
    }
}

/// X11-T2/T4: a genuine predecessor file is refused through the real open with
/// its named error and removal step, and its bytes are untouched.
// spec: MEDULLA-DURABLE-KERNEL-R060
#[test]
fn every_declared_predecessor_file_is_refused_by_name_without_a_write() {
    let dir = tempfile::tempdir().unwrap();
    for layout in ALL_LAYOUTS {
        for (generation, predecessor) in layout_predecessors(layout).iter().enumerate() {
            let path = dir
                .path()
                .join(format!("{}-{generation}.redb", layout.canonical_name()));
            create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
            let before = file_digest(&path);
            let error = medulla_storage::kernel::open_physical_with(
                &path,
                identity(),
                None,
                layout,
                medulla_storage::StoreOpenOptions::default(),
            )
            .err()
            .expect("a predecessor file must not open");
            assert!(
                error.starts_with(&predecessor.error_code()),
                "{layout:?}: {error}"
            );
            assert!(error.ends_with(&predecessor.operator_step()), "{error}");
            assert_eq!(file_digest(&path), before, "{layout:?}: refusal wrote");
        }
    }
}

/// X11-T5: the manifest chokepoint every open, adoption, classification and
/// restore reads through refuses a predecessor by name too.
#[test]
fn the_manifest_chokepoint_names_every_predecessor() {
    for layout in ALL_LAYOUTS {
        for predecessor in layout_predecessors(layout) {
            let error = validate_against_lineage(&predecessor_manifest(predecessor)).unwrap_err();
            assert!(error.starts_with(&predecessor.error_code()), "{error}");
        }
    }
}

/// X11-T3: a digest that is not in the lineage is UNKNOWN, never a
/// predecessor -- a damaged predecessor must not be mistaken for a genuine one.
#[test]
fn an_undeclared_digest_is_unknown_not_a_predecessor() {
    let mut manifest = predecessor_manifest(&AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS);
    manifest.layout_digest[0] ^= 1;
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("OWNER_STORE_FORMAT_UNKNOWN:"), "{error}");
    let current = OwnerManifest::new(identity(), OwnerLayout::Kv).unwrap();
    assert_eq!(validate_against_lineage(&current), Ok(()));
}

/// X11-T8: the operator doc rendered from the registry names the refusal and
/// is byte-stable; it is computed, never compared with a committed copy.
#[test]
fn the_owner_store_format_doc_is_rendered_from_the_registry() {
    let rendered = render_owner_store_formats();
    assert_eq!(
        rendered,
        render_owner_store_formats(),
        "rendering is byte-stable"
    );
    assert!(rendered.starts_with("# Owner-store formats\n"));
    assert!(rendered.contains("OWNER_STORE_FORMAT_UNKNOWN"));
    assert!(!rendered.contains("do not edit by hand"));
}

/// EH-150: a predecessor file that ALSO fails the table census -- a stray
/// undeclared table planted beside its predecessor tables -- is refused by its
/// named manifest error, never by the census. The census defect is real (it
/// fails on its own), so this proves the manifest check runs first and wins.
#[test]
fn the_named_manifest_refusal_wins_over_a_table_census_mismatch() {
    const STRAY: redb::TableDefinition<&str, &[u8]> =
        redb::TableDefinition::new("eh150_stray_undeclared_table");
    let dir = tempfile::tempdir().unwrap();
    let predecessor = &AGENT_LIBRARY_BEFORE_CONNECTOR_PACKS;
    let path = dir.path().join("agent_library.redb");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    {
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        write
            .open_table(STRAY)
            .unwrap()
            .insert("planted", &b"x"[..])
            .unwrap();
        write.commit().unwrap();
    }
    let census = {
        let database = redb::Database::open(&path).unwrap();
        let read = database.begin_read().unwrap();
        medulla_storage::owner::registry::validate_declared_owner_tables(&read, predecessor.layout)
            .unwrap_err()
    };
    assert!(!census.contains("FORMAT_UPGRADE_REQUIRED"), "{census}");

    // The manifest itself names the predecessor...
    let manifest = predecessor_manifest(predecessor);
    let error = manifest.validate().unwrap_err();
    assert!(error.starts_with(&predecessor.error_code()), "{error}");
    // ...and so does the real open of the doubly-defective file.
    let error = medulla_storage::kernel::open_physical_with(
        &path,
        identity(),
        None,
        predecessor.layout,
        medulla_storage::StoreOpenOptions::default(),
    )
    .err()
    .expect("a predecessor file must not open");
    assert!(error.starts_with(&predecessor.error_code()), "{error}");
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.1
#[test]
fn checkpoint_predecessor_preserves_the_last_sixty_table_layout() {
    let predecessor = &GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS;
    assert_eq!(predecessor.owner_tables.len(), 60);
    assert!(predecessor
        .owner_tables
        .contains(&"work_item_current_plans"));
    assert!(!predecessor
        .owner_tables
        .contains(&"work_item_run_checkpoints"));
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_RUN_CHECKPOINTS_DIGEST
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.1
#[test]
fn predecessor_document_reuses_only_compatible_table_sets() {
    let previous = LayoutPredecessor {
        label: "earlier table set",
        owner_tables: &["nodes", "ledger"],
        ..GRAPH_SHARD_BEFORE_RUN_CHECKPOINTS
    };
    let current = LayoutPredecessor {
        owner_tables: &["nodes", "work_item_run_checkpoints", "ledger"],
        ..previous
    };
    assert_eq!(
        render_predecessor_tables(&current, Some(&previous)),
        "Same table set as **earlier table set** above. Added tables: `work_item_run_checkpoints`."
    );
    assert_eq!(
        render_predecessor_tables(&previous, Some(&previous)),
        "Same table set as **earlier table set** above."
    );
    assert_eq!(
        render_predecessor_tables(&previous, Some(&current)),
        "`nodes`, `ledger`"
    );
    let foreign = LayoutPredecessor {
        layout: OwnerLayout::AgentLibrary,
        ..previous
    };
    assert_eq!(
        render_predecessor_tables(&previous, Some(&foreign)),
        "`nodes`, `ledger`"
    );
    assert_eq!(
        render_predecessor_tables(&previous, None),
        "`nodes`, `ledger`"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R028.1.1
#[test]
fn predecessor_document_keeps_operator_clauses_when_splitting_sentences() {
    assert_eq!(
        render_predecessor_prose(
            "rows remain; upgrade offline, or move the file aside, so re-ingest"
        ),
        "rows remain. upgrade offline. Alternatively, move the file aside. Thus, re-ingest"
    );
    assert_eq!(
        render_predecessor_prose("unchanged table data"),
        "unchanged table data"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R820.4
#[test]
fn effect_receipt_predecessor_refuses_naming_the_reload() {
    let predecessor = &GRAPH_SHARD_BEFORE_EFFECT_RECEIPTS;
    assert_eq!(predecessor.owner_tables.len(), 61);
    assert!(predecessor
        .owner_tables
        .contains(&"work_item_run_checkpoints"));
    assert!(!predecessor
        .owner_tables
        .contains(&"work_item_effect_receipts"));
    assert!(!predecessor
        .owner_tables
        .contains(&"work_item_admitted_requests"));
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_EFFECT_RECEIPTS_DIGEST
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
}

// spec: MEDULLA-DECISION-ENGINE-R036.105.1
#[test]
fn graph_shard_before_decision_certificates_is_a_frozen_predecessor() {
    let predecessor = &GRAPH_SHARD_BEFORE_DECISION_CERTIFICATES;
    assert_eq!(predecessor.owner_tables.len(), 63);
    assert!(predecessor.owner_tables.contains(&"xshard_decision"));
    assert!(predecessor
        .owner_tables
        .contains(&"work_item_admitted_requests"));
    assert!(!predecessor
        .owner_tables
        .contains(&"xshard_decision_certificate"));
    assert!(owner_table_names(OwnerLayout::GraphShard).contains(&"xshard_decision_certificate"));
    // The frozen digest is the layout digest of the table set it declares,
    // not whatever the current census reduces to.
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_DECISION_CERTIFICATES_DIGEST
    );
    assert_ne!(
        manifest.layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
    // An ordinary open of a file with that table list refuses by the same
    // named refusal and writes nothing.
    let directory = private_local_tempdir();
    let path = directory.path().join("graph-before-certificates.redb");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    let before = file_digest(&path);
    let refused = medulla_storage::StorageKernel::open_owner::<medulla_storage::GraphShardOwner>(
        &path,
        identity(),
        None,
    )
    .err()
    .expect("ordinary open refuses the predecessor");
    assert!(
        refused.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"),
        "{refused}"
    );
    assert_eq!(before, file_digest(&path), "a refused open writes nothing");
}

// spec: MEDULLA-DURABLE-KERNEL-R094.7.1
#[test]
fn agent_library_before_concept_lineage_matches_the_previous_pin() {
    let predecessor = &AGENT_LIBRARY_BEFORE_CONCEPT_LINEAGE;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::AgentLibrary)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::AgentLibrary, &contracts),
        AGENT_LIBRARY_PRE_CONCEPT_LINEAGE_DIGEST
    );
}

// spec: MEDULLA-DECISION-ENGINE-R113.3.1.1
#[test]
fn agent_library_before_retry_allowances_is_a_frozen_predecessor() {
    let predecessor = &AGENT_LIBRARY_BEFORE_RETRY_ALLOWANCES;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::AgentLibrary)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::AgentLibrary, &contracts),
        AGENT_LIBRARY_PRE_RETRY_ALLOWANCES_DIGEST
    );
    assert_ne!(
        AGENT_LIBRARY_PRE_RETRY_ALLOWANCES_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::AgentLibrary)
    );
    // The predecessor lacks exactly the three tables of this layout and has every other one.
    let added = [
        "agent_component_kinds",
        "connector_pack_releases",
        "decision_retry_allowance",
    ];
    let current = owner_table_names(OwnerLayout::AgentLibrary);
    for table in added {
        assert!(current.contains(&table));
        assert!(!predecessor.owner_tables.contains(&table));
    }
    let mut expected: Vec<&str> = current
        .iter()
        .copied()
        .filter(|table| !added.contains(table))
        .collect();
    expected.sort_unstable();
    let mut declared: Vec<&str> = predecessor.owner_tables.to_vec();
    declared.sort_unstable();
    assert_eq!(declared, expected);
    // It is declared last, recognised by name and never reported as an
    // unknown format.
    let declared_order = layout_predecessors(OwnerLayout::AgentLibrary);
    assert_eq!(declared_order.last(), Some(predecessor));
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("agent_library.redb");
    create_predecessor_owner_file(&path, identity(), predecessor).unwrap();
    let error = medulla_storage::kernel::open_physical_with(
        &path,
        identity(),
        None,
        OwnerLayout::AgentLibrary,
        medulla_storage::StoreOpenOptions::default(),
    )
    .err()
    .expect("a predecessor file must not open");
    assert!(
        error.starts_with("AGENT_LIBRARY_FORMAT_UPGRADE_REQUIRED"),
        "{error}"
    );
    assert!(error.contains(predecessor.label), "{error}");
}

/// The current GraphShard census without `removed`, as a sorted set. The shared census macro
/// fills its insertion slot with each generation's tables, so a table added to the current
/// layout does not sit at the end of the list: a predecessor is the current set with the retired
/// tables and minus the tables its successors added, compared by name, not by position.
fn graph_shard_census_without(removed: &[&str]) -> Vec<&'static str> {
    let mut tables: Vec<&'static str> = owner_table_names(OwnerLayout::GraphShard)
        .iter()
        .copied()
        // The tables every earlier generation had and the current one retired, and the reverse.
        .filter(|table| !["graph_blocks", "graph_heads", "graph_pieces"].contains(table))
        .chain(["nodes", "edges", "ledger"])
        .filter(|table| !removed.contains(table))
        .collect();
    tables.sort_unstable();
    tables
}

fn sorted_tables(tables: &[&'static str]) -> Vec<&'static str> {
    let mut tables = tables.to_vec();
    tables.sort_unstable();
    tables
}

// spec: MEDULLA-PLACEMENT-R781.4
#[test]
fn graph_shard_before_reservation_tombstone_removal_is_a_frozen_predecessor() {
    let predecessor = &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL;
    // The current table names without the two write-ledger tables added after it: only the
    // reservation row shape moved.
    assert_eq!(
        sorted_tables(predecessor.owner_tables),
        graph_shard_census_without(&[
            "write_days",
            "graph_creator",
            "work_item_transitions",
            "observer_events",
        ])
    );
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_RESERVATION_TOMBSTONE_REMOVAL_DIGEST
    );
    assert_ne!(
        manifest.layout_digest,
        medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
}

// spec: MEDULLA-IDENTITY-R700.7
#[test]
fn graph_shard_before_write_ledger_is_a_frozen_predecessor() {
    let predecessor = &GRAPH_SHARD_BEFORE_WRITE_LEDGER;
    // The current census without the ledger and creator tables, which close it.
    let current = owner_table_names(OwnerLayout::GraphShard);
    assert_eq!(
        sorted_tables(predecessor.owner_tables),
        graph_shard_census_without(&[
            "write_days",
            "graph_creator",
            "work_item_transitions",
            "observer_events",
        ])
    );
    assert!(!predecessor.owner_tables.contains(&"write_days"));
    assert!(!predecessor.owner_tables.contains(&"graph_creator"));
    assert!(current.contains(&"write_days"));
    assert!(current.contains(&"graph_creator"));
    assert_ne!(
        GRAPH_SHARD_PRE_WRITE_LEDGER_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
    );
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(manifest.layout_digest, GRAPH_SHARD_PRE_WRITE_LEDGER_DIGEST);
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
}

// spec: MEDULLA-DURABLE-KERNEL-R028.2.1
#[test]
fn graph_shard_before_work_item_transitions_is_a_frozen_predecessor() {
    let predecessor = &GRAPH_SHARD_BEFORE_WORK_ITEM_TRANSITIONS;
    // The current census without the transition ledger, which closes it.
    let current = owner_table_names(OwnerLayout::GraphShard);
    assert_eq!(
        sorted_tables(predecessor.owner_tables),
        graph_shard_census_without(&["work_item_transitions", "observer_events"])
    );
    assert!(!predecessor.owner_tables.contains(&"work_item_transitions"));
    assert!(current.contains(&"work_item_transitions"));
    // The write-ledger generation stays in the list: every earlier predecessor remains.
    assert!(predecessor.owner_tables.contains(&"write_days"));
    assert_ne!(
        GRAPH_SHARD_PRE_WORK_ITEM_TRANSITIONS_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
    );
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_WORK_ITEM_TRANSITIONS_DIGEST
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
}

// spec: MEDULLA-IDENTITY-R023.16
#[test]
fn graph_shard_before_observer_events_is_a_frozen_predecessor() {
    let predecessor = &GRAPH_SHARD_BEFORE_OBSERVER_EVENTS;
    let current = owner_table_names(OwnerLayout::GraphShard);
    assert_eq!(
        sorted_tables(predecessor.owner_tables),
        graph_shard_census_without(&["observer_events"])
    );
    assert!(!predecessor.owner_tables.contains(&"observer_events"));
    assert!(current.contains(&"observer_events"));
    assert!(predecessor.owner_tables.contains(&"work_item_transitions"));
    assert_ne!(
        GRAPH_SHARD_PRE_OBSERVER_EVENTS_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::GraphShard)
    );
    let manifest = predecessor_manifest(predecessor);
    assert_eq!(
        manifest.layout_digest,
        GRAPH_SHARD_PRE_OBSERVER_EVENTS_DIGEST
    );
    let error = validate_against_lineage(&manifest).unwrap_err();
    assert!(error.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"));
    assert!(error.contains(predecessor.label));
    assert!(error.contains("load them again"), "{error}");
}

// spec: MEDULLA-INGEST-WORKER-R001.4.1
#[test]
fn jobs_before_task_queue_is_a_frozen_predecessor() {
    let predecessor = &JOBS_BEFORE_TASK_QUEUE;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::Jobs)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::Jobs, &contracts),
        JOBS_PRE_TASK_QUEUE_DIGEST
    );
    assert_ne!(
        JOBS_PRE_TASK_QUEUE_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::Jobs)
    );
    // The predecessor lacks exactly the two task-queue tables and the dead-letter table the
    // next generation added (`jobs_before_task_dead_letter_is_a_frozen_predecessor`), and has
    // every other one.
    let current = owner_table_names(OwnerLayout::Jobs);
    let mut expected: Vec<&str> = current
        .iter()
        .copied()
        .filter(|table| !table.starts_with("analytics_job_task_queue_"))
        .filter(|table| *table != "analytics_job_task_dead_letters")
        .collect();
    expected.sort_unstable();
    let mut actual = predecessor.owner_tables.to_vec();
    actual.sort_unstable();
    assert_eq!(actual, expected);
    assert!(current.contains(&"analytics_job_task_queue_totals"));
    assert!(current.contains(&"analytics_job_task_queue_oldest"));
}

// spec: MEDULLA-INGEST-WORKER-R001.9
#[test]
fn jobs_before_task_dead_letter_is_a_frozen_predecessor() {
    let predecessor = &JOBS_BEFORE_TASK_DEAD_LETTER;
    let contracts: Vec<_> =
        medulla_storage::owner::contract::expected_table_contracts(OwnerLayout::Jobs)
            .into_iter()
            .filter(|contract| {
                contract.ownership == medulla_storage::physical::manifest::TableOwnership::Ledger
                    || predecessor
                        .owner_tables
                        .contains(&contract.table_id.as_str())
            })
            .collect();
    assert_eq!(
        layout_digest_over(OwnerLayout::Jobs, &contracts),
        JOBS_PRE_TASK_DEAD_LETTER_DIGEST
    );
    assert_ne!(
        JOBS_PRE_TASK_DEAD_LETTER_DIGEST,
        medulla_storage::test_access::layout_digest(OwnerLayout::Jobs)
    );
    assert!(owner_table_names(OwnerLayout::Jobs).contains(&"analytics_job_task_dead_letters"));
    assert!(!predecessor
        .owner_tables
        .contains(&"analytics_job_task_dead_letters"));
}
