//! EH-390: store authority is proved once per write transaction and each
//! member's scope binding once per binding epoch, through the real group
//! admission path, and the check still fails closed at the boundary.

use super::scope_group::{graph_identity, shard};
use medulla_storage_recovery::physical::write_authority::WriteValidationCounts;

fn delta(before: WriteValidationCounts, after: WriteValidationCounts) -> (u64, u64) {
    (
        after.store_authority - before.store_authority,
        after.scope_bindings - before.scope_bindings,
    )
}

/// A whole group drain (admit, owner rows, finish, seal, commit) runs the
/// store-authority census exactly once and reads each member's binding
/// exactly once, although `verify_scope` is called at every one of those
/// stages. Before EH-390 each call re-ran the full census.
// spec: MEDULLA-DURABLE-KERNEL-R021
#[test]
fn a_group_commit_validates_store_authority_exactly_once() {
    let dir = tempfile::tempdir().unwrap();
    let shard = shard(&dir.path().join("graph-0.redb"), &["graph-a", "graph-b"]);
    let before = shard.fixture.kernel.write_validation_counts();

    let (group, batches) = shard.admit_current("1").unwrap();
    shard.finish_and_commit_current(group, &batches);

    let after = shard.fixture.kernel.write_validation_counts();
    assert_eq!(
        delta(before, after),
        (1, 3),
        "one store-authority check, one binding read per member (control + 2)"
    );
}

/// A binding retired inside the transaction invalidates every cached proof:
/// the retired member is refused on its next use, and the others re-read.
#[test]
fn a_binding_retired_mid_transaction_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let shard = shard(&dir.path().join("graph-0.redb"), &["graph-a"]);
    let (group, _batches) = shard.admit_current("1").unwrap();
    let member = group.member(1).unwrap();
    member
        .verify_scope_for_test(&graph_identity("graph-a"))
        .unwrap();
    let before = shard.fixture.kernel.write_validation_counts();

    member.retire_scope_binding_for_test().unwrap();
    let refused = member
        .verify_scope_for_test(&graph_identity("graph-a"))
        .expect_err("a retired binding must not verify from a stale proof");
    assert!(refused.contains("not bound"), "{refused}");
    group
        .control()
        .verify_scope_for_test(&graph_identity(medulla_storage::GRAPH_SHARD_CONTROL_GRAPH))
        .expect("an untouched member re-proves its own binding");
    assert_eq!(
        delta(before, shard.fixture.kernel.write_validation_counts()).1,
        2
    );
    shard.fixture.mutations.abort_group(group).unwrap();
}

/// A revoked authority fails the NEXT transaction at its boundary: a binding
/// retired and committed in one transaction cannot be admitted in the next.
#[test]
fn a_revoked_binding_fails_the_next_transaction() {
    let dir = tempfile::tempdir().unwrap();
    let shard = shard(&dir.path().join("graph-0.redb"), &["graph-a"]);
    let revoke = shard
        .fixture
        .mutations_authority()
        .write_capability(&shard.graphs[0])
        .unwrap();
    revoke.retire_scope_binding().unwrap();
    revoke.commit().unwrap();

    let refused = shard
        .admit_current("after-revoke")
        .err()
        .expect("the next transaction must not admit a revoked scope");
    assert!(refused.contains("not bound"), "{refused}");
}

/// Every scoped read looks whether the path still names the file that was opened. The look is one
/// call and resolves nothing, for as long as nothing moved.
// spec: MEDULLA-DURABLE-KERNEL-R004.10
#[cfg(target_os = "linux")]
#[test]
fn a_thousand_reads_do_not_resolve_the_path_again() {
    let dir = tempfile::tempdir().unwrap();
    let shard = shard(&dir.path().join("graph-0.redb"), &["graph-a"]);
    let kernel = &shard.fixture.kernel;
    let before = kernel.write_validation_counts().path_resolutions;
    for _ in 0..1_000 {
        kernel.read_scope(&shard.graphs[0]).unwrap();
    }
    assert_eq!(
        kernel.write_validation_counts().path_resolutions - before,
        0
    );
}

const MOVED: &str = "mutation store physical root identity changed";

/// The next read after the file was replaced refuses, and reads again once the file is back.
// spec: MEDULLA-DURABLE-KERNEL-R004.10
#[test]
fn a_replaced_file_is_refused_by_the_next_read() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("graph-0.redb");
    let shard = shard(&path, &["graph-a"]);
    let read = || shard.fixture.kernel.read_scope(&shard.graphs[0]).map(drop);
    read().unwrap();

    let aside = dir.path().join("aside.redb");
    std::fs::rename(&path, &aside).unwrap();
    assert!(read().is_err(), "the path names nothing");
    std::fs::copy(&aside, &path).unwrap();
    assert_eq!(read().unwrap_err(), MOVED);

    std::fs::rename(&aside, &path).unwrap();
    read().unwrap();
}

/// A link in any part of the path is refused, also when it leads to the very same file.
// spec: MEDULLA-DURABLE-KERNEL-R004.10
#[cfg(unix)]
#[test]
fn a_link_in_the_path_is_refused_by_the_next_read() {
    let dir = tempfile::tempdir().unwrap();
    let (data, moved) = (dir.path().join("data"), dir.path().join("moved"));
    std::fs::create_dir(&data).unwrap();
    let path = data.join("graph-0.redb");
    let shard = shard(&path, &["graph-a"]);
    let read = || shard.fixture.kernel.read_scope(&shard.graphs[0]).map(drop);
    read().unwrap();

    std::fs::rename(&data, &moved).unwrap();
    std::os::unix::fs::symlink(&moved, &data).unwrap();
    assert_eq!(read().unwrap_err(), MOVED, "a folder became a link");
    std::fs::remove_file(&data).unwrap();
    std::fs::rename(&moved, &data).unwrap();
    read().unwrap();

    let aside = data.join("aside.redb");
    std::fs::rename(&path, &aside).unwrap();
    std::os::unix::fs::symlink(&aside, &path).unwrap();
    assert_eq!(read().unwrap_err(), MOVED, "the file became a link");
}

/// The bindings of a store are decoded once, however often its scopes are read and written.
// spec: MEDULLA-DURABLE-KERNEL-R004.11
#[test]
fn reads_and_writes_decode_the_binding_of_a_scope_once() {
    let dir = tempfile::tempdir().unwrap();
    let shard = shard(&dir.path().join("graph-0.redb"), &["graph-a", "graph-b"]);
    let kernel = &shard.fixture.kernel;
    let before = kernel.write_validation_counts();
    for step in 0..50 {
        for graph in &shard.graphs {
            kernel.read_scope(graph).unwrap();
        }
        let (group, _batches) = shard.admit_current(&format!("step-{step}")).unwrap();
        shard.fixture.mutations.abort_group(group).unwrap();
    }
    let after = kernel.write_validation_counts();
    assert_eq!(after.scope_bindings - before.scope_bindings, 150);
    assert!(
        after.binding_decodes <= 3,
        "one for each scope at most, not {}",
        after.binding_decodes
    );
}
