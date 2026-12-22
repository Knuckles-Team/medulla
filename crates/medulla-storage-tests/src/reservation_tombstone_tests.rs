use medulla_storage::owner::identity::PhysicalStoreIdentity;
use medulla_storage::owner::lineage::GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL;
use medulla_storage::owner::offline_upgrade::{
    registered_offline_upgrade, OfflineUpgradeInspectionOptions,
};
use medulla_storage::owner::persisted_layout::create_predecessor_owner_file;
use medulla_storage_recovery::physical::integrity::StoredRowCipher;
use medulla_storage_recovery::shard_tables::{CAPACITY_LEASES, RESOURCE_RESERVATIONS};
use redb::{ReadableDatabase, ReadableTable};
use serde_json::json;
use serde_json::Value;
use std::path::Path;

fn identity() -> PhysicalStoreIdentity {
    PhysicalStoreIdentity::new("physical:test:reservation-tombstone").unwrap()
}

fn options(path: &Path) -> OfflineUpgradeInspectionOptions {
    OfflineUpgradeInspectionOptions::new(
        path.parent()
            .unwrap()
            .join("reservation-tombstone-inspection"),
        256 * 1024 * 1024,
    )
    .unwrap()
}

fn old_row(state: &str, tombstone: bool) -> Vec<u8> {
    rmp_serde::to_vec_named(&json!({
        "record": { "reservation_id": "r", "state": state, "tombstone": tombstone, "revision": 3 },
        "held_cpu_weight": 0,
        "fairness_debt": 0,
    }))
    .unwrap()
}

fn seed(path: &Path, rows: &[(&str, &str, Vec<u8>)]) {
    let database = redb::Database::open(path).unwrap();
    let write = database.begin_write().unwrap();
    {
        let mut table = write.open_table(RESOURCE_RESERVATIONS).unwrap();
        for (graph, id, bytes) in rows {
            table.insert((*graph, *id), bytes.as_slice()).unwrap();
        }
    }
    write.commit().unwrap();
}

fn upgrade(path: &Path) -> Result<(), String> {
    upgrade_with(path, options(path))
}

fn upgrade_with(path: &Path, options: OfflineUpgradeInspectionOptions) -> Result<(), String> {
    registered_offline_upgrade(&GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL)
        .expect("the predecessor has a registered upgrade")
        .inspect(path, identity(), None, options)?
        .apply()
        .map(drop)
}

/// A stand-in for the engine's at-rest cipher: a sealed blob is the plaintext XOR a key byte
/// behind a marker, and a blob without the marker fails closed as a real cipher's does.
struct MarkerCipher;

impl StoredRowCipher for MarkerCipher {
    fn unseal(&self, stored: &[u8]) -> Result<Vec<u8>, String> {
        let body = stored.strip_prefix(b"SEALED:").ok_or("not sealed")?;
        Ok(body.iter().map(|byte| byte ^ 0x5a).collect())
    }

    fn seal(&self, plaintext: &[u8]) -> Vec<u8> {
        let mut sealed = b"SEALED:".to_vec();
        sealed.extend(plaintext.iter().map(|byte| byte ^ 0x5a));
        sealed
    }
}

// spec: MEDULLA-PLACEMENT-R781.4
#[test]
fn consistent_rows_are_rewritten() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    seed(
        &path,
        &[
            ("graph-a", "live", old_row("reserved", false)),
            ("graph-a", "done", old_row("released", true)),
            ("graph-b", "gone", old_row("expired", true)),
        ],
    );
    upgrade(&path).unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    let table = read.open_table(RESOURCE_RESERVATIONS).unwrap();
    let mut seen = 0;
    for row in table.iter().unwrap() {
        let (_, value) = row.unwrap();
        let decoded: Value = rmp_serde::from_slice(value.value()).unwrap();
        assert!(decoded["record"].get("tombstone").is_none());
        assert_eq!(decoded["record"]["revision"], 3);
        seen += 1;
    }
    assert_eq!(seen, 3);
}

// spec: MEDULLA-PLACEMENT-R781.4
#[test]
fn a_disagreeing_row_fails_the_upgrade_with_its_id() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    seed(
        &path,
        &[
            ("graph-a", "fine", old_row("released", true)),
            ("graph-a", "bad", old_row("reserved", true)),
        ],
    );
    let error = upgrade(&path).unwrap_err();
    assert_eq!(error, "RESERVATION_TOMBSTONE_DISAGREES: graph-a/bad");
    // The file is untouched: it still refuses an ordinary open as the predecessor.
    let refused = medulla_storage::StorageKernel::open_owner::<medulla_storage::GraphShardOwner>(
        &path,
        identity(),
        None,
    )
    .err()
    .expect("a failed upgrade leaves the predecessor layout");
    assert!(
        refused.starts_with("GRAPH_SHARD_FORMAT_UPGRADE_REQUIRED:"),
        "{refused}"
    );
}

// spec: MEDULLA-PLACEMENT-R781.4
#[test]
fn an_encrypted_shard_converts_through_the_at_rest_cipher() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    seed(
        &path,
        &[
            (
                "graph-a",
                "live",
                MarkerCipher.seal(&old_row("reserved", false)),
            ),
            (
                "graph-a",
                "done",
                MarkerCipher.seal(&old_row("released", true)),
            ),
        ],
    );
    upgrade_with(
        &path,
        options(&path).with_row_cipher(std::sync::Arc::new(MarkerCipher)),
    )
    .unwrap();
    let database = redb::Database::open(&path).unwrap();
    let read = database.begin_read().unwrap();
    let table = read.open_table(RESOURCE_RESERVATIONS).unwrap();
    let mut seen = 0;
    for row in table.iter().unwrap() {
        let (_, value) = row.unwrap();
        let opened = MarkerCipher
            .unseal(value.value())
            .expect("the converted row is sealed again");
        let decoded: Value = rmp_serde::from_slice(&opened).unwrap();
        assert!(decoded["record"].get("tombstone").is_none());
        assert_eq!(decoded["record"]["revision"], 3);
        seen += 1;
    }
    assert_eq!(seen, 2);
}

// spec: MEDULLA-PLACEMENT-R781.4
#[test]
fn an_encrypted_shard_without_the_key_fails_naming_its_row() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    seed(
        &path,
        &[(
            "graph-a",
            "live",
            MarkerCipher.seal(&old_row("reserved", false)),
        )],
    );
    assert_eq!(
        upgrade(&path).unwrap_err(),
        "RESERVATION_ROW_UNREADABLE: graph-a/live"
    );
}

fn old_lease(state: &str) -> Vec<u8> {
    rmp_serde::to_vec_named(&json!({
        "lease_id": "l", "state": state, "fence_token": u64::MAX, "expires_at_ms": 7,
    }))
    .unwrap()
}

// spec: MEDULLA-PLACEMENT-R786.2
#[test]
fn capacity_leases_of_the_earlier_machine_are_rewritten() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    for sealed in [false, true] {
        let path = directory
            .path()
            .join(format!("graph-{}.redb", u8::from(sealed)));
        create_predecessor_owner_file(
            &path,
            identity(),
            &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
        )
        .unwrap();
        let states = [
            ("active", "granted"),
            ("reclaimed", "expired"),
            ("released", "released"),
        ];
        let database = redb::Database::open(&path).unwrap();
        let write = database.begin_write().unwrap();
        for (before, _) in states {
            let row = old_lease(before);
            let row = if sealed { MarkerCipher.seal(&row) } else { row };
            write
                .open_table(CAPACITY_LEASES)
                .unwrap()
                .insert(("graph-a", before), row.as_slice())
                .unwrap();
        }
        write.commit().unwrap();
        drop(database);
        let inspection = if sealed {
            options(&path).with_row_cipher(std::sync::Arc::new(MarkerCipher))
        } else {
            options(&path)
        };
        upgrade_with(&path, inspection).unwrap();
        let database = redb::Database::open(&path).unwrap();
        let read = database.begin_read().unwrap();
        let table = read.open_table(CAPACITY_LEASES).unwrap();
        for (before, after) in states {
            let stored = table.get(("graph-a", before)).unwrap().unwrap();
            let plain = if sealed {
                MarkerCipher.unseal(stored.value()).unwrap()
            } else {
                stored.value().to_vec()
            };
            let lease: Value = rmp_serde::from_slice(&plain).unwrap();
            assert_eq!(lease["state"], after);
            assert_eq!(lease["fence_token"], u64::MAX);
            assert_eq!(lease["expires_at_ms"], 7);
        }
    }
}

// spec: MEDULLA-PLACEMENT-R786.2
#[test]
fn an_unreadable_capacity_lease_fails_the_upgrade_with_its_id() {
    let directory = medulla_direct_state::direct_state::private_local_tempdir();
    let path = directory.path().join("graph-0.redb");
    create_predecessor_owner_file(
        &path,
        identity(),
        &GRAPH_SHARD_BEFORE_RESERVATION_TOMBSTONE_REMOVAL,
    )
    .unwrap();
    let database = redb::Database::open(&path).unwrap();
    let write = database.begin_write().unwrap();
    write
        .open_table(CAPACITY_LEASES)
        .unwrap()
        .insert(("graph-a", "l"), [0xc1].as_slice())
        .unwrap();
    write.commit().unwrap();
    drop(database);
    assert_eq!(
        upgrade(&path).unwrap_err(),
        "CAPACITY_LEASE_ROW_UNREADABLE: graph-a/l"
    );
}
