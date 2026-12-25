//! What a transaction pins at `BEGIN` while another commit is in progress, and after a reopen
//! (MEDULLA-ENGINE-PARITY-R002.2).

use crate::as_request::AsRequest as _;
use crate::store_tests::{reopen, sql_batch_at};
use medulla_result_types::row_predicate::{CmpOp, RowPredicate};
use medulla_table_catalog::{TableTxn, TxnOp};
use medulla_table_store::tables::store::{SqlMutationCrashpoint, TableStore};
use medulla_tables::schema::{Cell, Column, ColumnType, TableSchema};
use std::sync::{Arc, Mutex};

fn commit(store: &TableStore, id: &str, txn: &TableTxn) -> Result<(), String> {
    let version = store.mutation_version("tenant-a", "graph-a")?;
    store
        .as_request()
        .commit_txn_batch(txn, &sql_batch_at(id, version), 100)
        .map(drop)
}

/// One account with balance 10.
fn account() -> (TableStore, std::path::PathBuf) {
    let (store, path) = TableStore::open_temp().unwrap();
    let columns = vec![
        Column::new("id", ColumnType::BigInt, false, true),
        Column::new("bal", ColumnType::BigInt, false, false),
    ];
    store
        .create_table(&TableSchema::new("acct", columns), false)
        .unwrap();
    let mut seed = TableTxn::new();
    seed.push(TxnOp::Insert {
        table: "acct".into(),
        col_order: vec!["id".into(), "bal".into()],
        rows: vec![vec![1i64.into(), 10i64.into()]],
    });
    commit(&store, "seed", &seed).unwrap();
    (store, path)
}

fn balance(store: &TableStore) -> i64 {
    match store.scan("acct").unwrap()[0][1] {
        Cell::Int(balance) => balance,
        ref other => panic!("balance {other:?}"),
    }
}

/// `UPDATE acct SET bal = <bal>`, in a transaction whose `BEGIN` pinned `pinned`.
fn set_balance(bal: i64, pinned: u64) -> TableTxn {
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Update {
        table: "acct".into(),
        set: serde_json::Map::from_iter([("bal".to_string(), bal.into())]),
        selector: RowPredicate::Cmp {
            col: "id".into(),
            op: CmpOp::Eq,
            value: 1.into(),
        },
    });
    txn.pin(pinned);
    txn
}

/// Commit balance 110 and let another session `BEGIN` and read when that commit reaches
/// `point`. Returns what the other session pinned and read.
fn begin_during_commit(store: &TableStore, point: SqlMutationCrashpoint) -> (u64, i64) {
    let seen = Arc::new(Mutex::new(None));
    let (session, slot) = (store.clone(), Arc::clone(&seen));
    store.hold_next_commit_for_test(point, move || {
        *slot.lock().unwrap() = Some((session.commit_seq(), balance(&session)));
    });
    commit(store, "first", &set_balance(110, store.commit_seq())).unwrap();
    let seen = seen.lock().unwrap().take();
    seen.expect("the commit reached the boundary")
}

// spec: MEDULLA-ENGINE-PARITY-R002.2
#[test]
fn a_begin_before_the_commit_point_does_not_overwrite_that_commit() {
    let (store, _path) = account();
    let (pinned, read) = begin_during_commit(&store, SqlMutationCrashpoint::BeforeCommit);
    assert_eq!(read, 10, "the other commit is not readable yet");
    let second = commit(&store, "second", &set_balance(read + 1, pinned));
    assert_eq!(balance(&store), 110, "the first commit was overwritten");
    let refused = second.expect_err("the session read the row before the first commit");
    assert!(refused.starts_with("TXN_CONFLICT"), "{refused}");
}

// spec: MEDULLA-ENGINE-PARITY-R002.2
#[test]
fn a_begin_right_after_the_commit_point_reads_the_commit_and_is_refused_at_worst() {
    let (store, _path) = account();
    let (pinned, read) = begin_during_commit(&store, SqlMutationCrashpoint::AfterCommitBeforeAck);
    assert_eq!(read, 110, "the commit is readable after its commit point");
    let refused = commit(&store, "second", &set_balance(read + 1, pinned))
        .expect_err("the sequence of the commit was not published yet");
    assert!(refused.starts_with("TXN_CONFLICT"), "{refused}");
    assert_eq!(balance(&store), 110);
    // The retry begins after the first commit was published.
    let retry = set_balance(balance(&store) + 1, store.commit_seq());
    commit(&store, "retry", &retry).unwrap();
    assert_eq!(balance(&store), 111);
}

// spec: MEDULLA-ENGINE-PARITY-R002.2
#[test]
fn a_reopened_store_continues_above_every_recorded_commit() {
    let (store, path) = account();
    let old_pin = store.commit_seq();
    for bal in 20..25 {
        let txn = set_balance(bal, store.commit_seq());
        commit(&store, &format!("bal-{bal}"), &txn).unwrap();
    }
    let last = store.commit_seq();
    assert!(last > old_pin);
    drop(store);

    let store = reopen(&path);
    assert!(
        store.commit_seq() >= last,
        "{} < {last}",
        store.commit_seq()
    );
    let refused = commit(&store, "old", &set_balance(11, old_pin))
        .expect_err("the commits since the old snapshot are not known any more");
    assert!(refused.starts_with("TXN_SNAPSHOT_EXPIRED"), "{refused}");
    assert_eq!(balance(&store), 24);
    commit(&store, "new", &set_balance(25, store.commit_seq())).unwrap();
    assert_eq!(balance(&store), 25);
}
