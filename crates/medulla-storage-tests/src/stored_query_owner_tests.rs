use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL;
use medulla_storage::owner::offline_upgrade::{
    registered_offline_upgrade, OfflineUpgradeInspectionOptions,
};
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage_recovery::shard_tables::NODES;
use redb::ReadableDatabase;
use serde_json::{json, Value};

fn version(name: &str, version: u32, share: &str) -> Value {
    json!({
        "type": "StoredQuery", "name": name, "version": version, "author": "usr:ann",
        "author_tenant": "t1", "query": { "name": name, "share": share },
    })
}

fn head(name: &str, latest: u32) -> Value {
    json!({ "type": "StoredQueryHead", "name": name, "author": "usr:ann", "latest": latest })
}

// spec: MEDULLA-FEDERATED-QUERY-R708.13
#[test]
fn a_stored_query_without_an_owner_gets_its_authors_tags() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    let identity = || PhysicalStoreIdentity::new("physical:test:stored-query-owner").unwrap();
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    let mut owned = version("owned", 1, "tenant");
    owned["_owner_id"] = json!("usr:bob");
    let rows = [
        ("a", "stored_query:mine:1", version("mine", 1, "private")),
        ("a", "stored_query_head:mine", head("mine", 1)),
        ("b", "stored_query:ours:x:1", version("ours:x", 1, "tenant")),
        (
            "b",
            "stored_query:ours:x:2",
            version("ours:x", 2, "private"),
        ),
        ("b", "stored_query_head:ours:x", head("ours:x", 2)),
        ("b", "stored_query:owned:1", owned),
        ("b", "stored_query_head:alone", head("alone", 1)),
        ("b", "stored_queryx", json!({ "author": "usr:ann" })),
        ("b", "note", json!({ "text": "kept" })),
    ];
    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    {
        let mut table = write.open_table(NODES).unwrap();
        for (graph, id, row) in &rows {
            let bytes = rmp_serde::to_vec_named(row).unwrap();
            table.insert((*graph, *id), bytes.as_slice()).unwrap();
        }
        table
            .insert(("b", "stored_query:broken:1"), b"\xc1".as_slice())
            .unwrap();
    }
    write.commit().unwrap();
    drop(database);

    let scratch = directory.path().join("inspection");
    registered_offline_upgrade(&GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL)
        .expect("the predecessor has a registered upgrade")
        .inspect(
            &path,
            identity(),
            None,
            OfflineUpgradeInspectionOptions::new(scratch, 256 * 1024 * 1024).unwrap(),
        )
        .unwrap()
        .apply()
        .unwrap();

    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    let table = read.open_table(NODES).unwrap();
    let scopes = [
        ("a", "stored_query:mine:1", "private"),
        ("a", "stored_query_head:mine", "private"),
        ("b", "stored_query:ours:x:1", "org"),
        ("b", "stored_query:ours:x:2", "private"),
        ("b", "stored_query_head:ours:x", "org"),
    ];
    for (graph, id, before) in rows {
        let stored = table.get((graph, id)).unwrap().unwrap();
        let after: Value = rmp_serde::from_slice(stored.value()).unwrap();
        let mut expected = before;
        if let Some((_, _, scope)) = scopes.iter().find(|row| (row.0, row.1) == (graph, id)) {
            expected["_owner_id"] = json!("usr:ann");
            expected["_shared_scope"] = json!(scope);
            expected["tenant"] = json!("t1");
        }
        assert_eq!(after, expected, "{graph}/{id}");
    }
    let broken = table.get(("b", "stored_query:broken:1")).unwrap().unwrap();
    assert_eq!(broken.value(), b"\xc1");
}
