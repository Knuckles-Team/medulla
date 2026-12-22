//! Constraints with deferred checking and prefixed violation codes
//! (MEDULLA-ENGINE-PARITY-R011.1), driven through the production `TableStore`.
#![cfg(feature = "sql")]

use std::path::{Path, PathBuf};

use medulla_sql_lang::sql::classify::{classify, StatementKind};
use medulla_table_catalog::{TableTxn, TxnOp};
use medulla_table_store::tables::TableStore;
use medulla_tables::schema::{Column, ColumnType, RefAction, TableConstraint, TableSchema};
use serde_json::json;

/// The pending bound the composition root installs from the registry knob
/// `tables.deferred_fk_pending_max`.
const PENDING_MAX: usize = 8;

fn open(path: &Path) -> TableStore {
    let store = TableStore::open_scoped(
        path,
        "tenant-a",
        medulla_table_store::tables::store::dev_scope_grant::dev_verifier(),
        medulla_table_store::tables::store::dev_scope_grant::DEV_PRINCIPAL,
        medulla_table_store::tables::store::dev_scope_grant::DEV_PROOF,
    )
    .unwrap();
    store.install_deferred_fk_pending_max(PENDING_MAX);
    store
}

fn fresh_path(tag: &str) -> PathBuf {
    std::env::temp_dir().join(format!(
        "medulla_constraint_{tag}_{}_{}.redb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ))
}

fn parent_and_child(store: &TableStore, deferrable: bool, initially_deferred: bool) {
    store
        .create_table(
            &TableSchema::new(
                "parents",
                vec![Column::new("id", ColumnType::BigInt, false, true)],
            ),
            false,
        )
        .unwrap();
    let fk = TableConstraint::ForeignKey {
        name: Some("children_parent_fk".to_string()),
        columns: vec!["parent_id".to_string()],
        ref_table: "parents".to_string(),
        ref_columns: vec!["id".to_string()],
        on_delete: RefAction::NoAction,
        on_update: RefAction::NoAction,
        deferrable,
        initially_deferred,
    };
    store
        .create_table(
            &TableSchema::new(
                "children",
                vec![
                    Column::new("id", ColumnType::BigInt, false, true),
                    Column::new("parent_id", ColumnType::BigInt, true, false),
                ],
            )
            .with_constraints(vec![fk]),
            false,
        )
        .unwrap();
}

fn insert(table: &str, cols: &[&str], row: Vec<serde_json::Value>) -> TxnOp {
    TxnOp::Insert {
        table: table.to_string(),
        col_order: cols.iter().map(|c| c.to_string()).collect(),
        rows: vec![row],
    }
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn deferred_foreign_key_checks_at_commit() {
    let path = fresh_path("deferred");
    let store = open(&path);
    parent_and_child(&store, true, true);

    // The child comes before its parent in one transaction: resolved at the end.
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(1), json!(10)],
    ));
    txn.push(insert("parents", &["id"], vec![json!(10)]));
    store.commit_txn(&txn).unwrap();
    assert_eq!(store.scan("children").unwrap().len(), 1);

    // A reference still unresolved after the last op refuses, names the
    // constraint, and writes nothing.
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(2), json!(99)],
    ));
    let error = store.commit_txn(&txn).unwrap_err();
    assert!(error.starts_with("FOREIGN_KEY_VIOLATION: "), "{error}");
    assert!(error.contains("children_parent_fk"), "{error}");
    assert_eq!(store.scan("children").unwrap().len(), 1);

    // Deleting a referenced parent is refused at the end unless the child moves.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Delete {
        table: "parents".to_string(),
        selector: medulla_result_types::row_predicate::RowPredicate::Cmp {
            col: "id".to_string(),
            op: medulla_result_types::row_predicate::CmpOp::Eq,
            value: json!(10),
        },
    });
    let error = store.commit_txn(&txn).unwrap_err();
    assert!(error.starts_with("FOREIGN_KEY_VIOLATION: "), "{error}");
    assert_eq!(store.scan("parents").unwrap().len(), 1);

    // The one-shot write paths are single-statement transactions: they check too.
    let error = store
        .insert_rows(
            "children",
            &["id".to_string(), "parent_id".to_string()],
            &[vec![json!(3), json!(77)]],
        )
        .unwrap_err();
    assert!(error.starts_with("FOREIGN_KEY_VIOLATION: "), "{error}");
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn immediate_foreign_key_checks_per_statement() {
    let path = fresh_path("immediate");
    let store = open(&path);
    parent_and_child(&store, false, false);
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(1), json!(10)],
    ));
    txn.push(insert("parents", &["id"], vec![json!(10)]));
    let error = store.commit_txn(&txn).unwrap_err();
    assert!(error.starts_with("FOREIGN_KEY_VIOLATION: "), "{error}");
    assert!(store.scan("children").unwrap().is_empty());
    // DEFERRABLE INITIALLY IMMEDIATE still checks per statement.
    let path2 = fresh_path("immediate2");
    let store2 = open(&path2);
    parent_and_child(&store2, true, false);
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(1), json!(10)],
    ));
    txn.push(insert("parents", &["id"], vec![json!(10)]));
    assert!(store2.commit_txn(&txn).is_err());
    let _ = std::fs::remove_file(&path);
    let _ = std::fs::remove_file(&path2);
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn violations_carry_the_four_codes() {
    let path = fresh_path("codes");
    let store = open(&path);
    let mut checked = Column::new("n", ColumnType::BigInt, true, false);
    checked.check = Some(medulla_tables::schema::ColCheck {
        op: medulla_tables::schema::CmpOp::Gt,
        value: json!(0),
    });
    store
        .create_table(
            &TableSchema::new(
                "t",
                vec![
                    Column::new("id", ColumnType::BigInt, false, true),
                    Column::new("name", ColumnType::Text, false, false),
                    checked,
                ],
            ),
            false,
        )
        .unwrap();
    let cols: Vec<String> = ["id", "name", "n"].iter().map(|c| c.to_string()).collect();
    store
        .insert_rows("t", &cols, &[vec![json!(1), json!("a"), json!(5)]])
        .unwrap();
    let unique = store
        .insert_rows("t", &cols, &[vec![json!(1), json!("b"), json!(5)]])
        .unwrap_err();
    assert!(unique.starts_with("UNIQUE_VIOLATION: "), "{unique}");
    let not_null = store
        .insert_rows("t", &cols, &[vec![json!(2), json!(null), json!(5)]])
        .unwrap_err();
    assert!(not_null.starts_with("NOT_NULL_VIOLATION: "), "{not_null}");
    assert!(not_null.contains("`name`"), "{not_null}");
    let check = store
        .insert_rows("t", &cols, &[vec![json!(3), json!("c"), json!(-1)]])
        .unwrap_err();
    assert!(check.starts_with("CHECK_VIOLATION: "), "{check}");
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn classify_parses_deferrable_initially_deferred() {
    let kind = classify(
        "CREATE TABLE c (id BIGINT PRIMARY KEY, p BIGINT, \
         CONSTRAINT c_p_fk FOREIGN KEY (p) REFERENCES parents(id) DEFERRABLE INITIALLY DEFERRED)",
    )
    .unwrap();
    let StatementKind::CreateTable(plan) = kind else {
        panic!("expected CREATE TABLE");
    };
    assert!(plan.constraints.iter().any(|c| matches!(
        c,
        TableConstraint::ForeignKey {
            deferrable: true,
            initially_deferred: true,
            ..
        }
    )));
    assert!(classify(
        "CREATE TABLE d (id BIGINT PRIMARY KEY, p BIGINT, \
         FOREIGN KEY (p) REFERENCES parents(id) NOT DEFERRABLE INITIALLY DEFERRED)"
    )
    .is_err());
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn deferred_check_touches_only_the_keys_the_transaction_wrote() {
    let path = fresh_path("probe");
    let store = open(&path);
    parent_and_child(&store, true, true);
    let cols: Vec<String> = ["id".to_string(), "parent_id".to_string()].to_vec();
    // A large child table: every row already resolved, written in batches the
    // pending bound allows.
    store
        .insert_rows("parents", &["id".to_string()], &[vec![json!(1)]])
        .unwrap();
    for batch in 0..20 {
        let rows: Vec<Vec<serde_json::Value>> = (0..PENDING_MAX)
            .map(|i| vec![json!(batch * 100 + i as i64 + 10), json!(1)])
            .collect();
        store.insert_rows("children", &cols, &rows).unwrap();
    }
    let before = store.deferred_fk_keys_checked();

    // One new child row of the large table: one key checked, not the table.
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(5000), json!(1)],
    ));
    store.commit_txn(&txn).unwrap();
    assert_eq!(store.deferred_fk_keys_checked() - before, 1);

    // Updating a child row that does not touch its key checks nothing.
    let before = store.deferred_fk_keys_checked();
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Update {
        table: "children".to_string(),
        set: serde_json::from_value(json!({"id": 5001})).unwrap(),
        selector: medulla_result_types::row_predicate::RowPredicate::Cmp {
            col: "id".to_string(),
            op: medulla_result_types::row_predicate::CmpOp::Eq,
            value: json!(5000),
        },
    });
    store.commit_txn(&txn).unwrap();
    assert_eq!(store.deferred_fk_keys_checked() - before, 0);

    // Deleting one referenced parent key checks that one key; a child row that
    // still references it refuses.
    let before = store.deferred_fk_keys_checked();
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Delete {
        table: "parents".to_string(),
        selector: medulla_result_types::row_predicate::RowPredicate::Cmp {
            col: "id".to_string(),
            op: medulla_result_types::row_predicate::CmpOp::Eq,
            value: json!(1),
        },
    });
    let error = store.commit_txn(&txn).unwrap_err();
    assert!(error.starts_with("FOREIGN_KEY_VIOLATION: "), "{error}");
    assert_eq!(store.deferred_fk_keys_checked() - before, 1);
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn deferred_pending_set_is_bounded_by_the_knob() {
    let path = fresh_path("bound");
    let store = open(&path);
    parent_and_child(&store, true, true);
    let parents: Vec<Vec<serde_json::Value>> =
        (0..=PENDING_MAX as i64).map(|i| vec![json!(i)]).collect();
    store
        .insert_rows("parents", &["id".to_string()], &parents)
        .unwrap();
    let cols: Vec<String> = ["id".to_string(), "parent_id".to_string()].to_vec();
    // One distinct parent key per child row: one more than the bound.
    let rows: Vec<Vec<serde_json::Value>> = (0..=PENDING_MAX as i64)
        .map(|i| vec![json!(i + 100), json!(i)])
        .collect();
    let error = store.insert_rows("children", &cols, &rows).unwrap_err();
    assert!(
        error.starts_with("DEFERRED_FK_PENDING_EXCEEDED: "),
        "{error}"
    );
    assert!(store.scan("children").unwrap().is_empty());
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.1
#[test]
fn ephemeral_store_without_an_installed_bound_commits_a_deferred_foreign_key() {
    // An ephemeral store (no composition root installed the knob value) uses the
    // registry default, never zero, so a deferred-key transaction commits.
    let (store, path) = TableStore::open_temp().unwrap();
    parent_and_child(&store, true, true);
    let mut txn = TableTxn::new();
    txn.push(insert(
        "children",
        &["id", "parent_id"],
        vec![json!(1), json!(10)],
    ));
    txn.push(insert("parents", &["id"], vec![json!(10)]));
    store.commit_txn(&txn).unwrap();
    assert_eq!(store.scan("children").unwrap().len(), 1);
    let _ = std::fs::remove_file(&path);
}

fn key_eq(
    col: &str,
    value: serde_json::Value,
) -> medulla_result_types::row_predicate::RowPredicate {
    medulla_result_types::row_predicate::RowPredicate::Cmp {
        col: col.to_string(),
        op: medulla_result_types::row_predicate::CmpOp::Eq,
        value,
    }
}

// spec: MEDULLA-ENGINE-PARITY-R011.4
#[test]
fn key_checks_hold_past_the_scan_bound() {
    // The whole-table check decoded every row and refused once the table held more
    // than the 100,000-row scan bound; the key directory probes only the keys a
    // statement wrote, so a write into a larger table still checks its keys.
    let path = fresh_path("key_directory_scale");
    let store = open(&path);
    store
        .create_table(
            &TableSchema::new(
                "big",
                vec![Column::new("id", ColumnType::BigInt, false, true)],
            ),
            false,
        )
        .unwrap();
    let cols = vec!["id".to_string()];
    let first: Vec<Vec<serde_json::Value>> = (0..50_000).map(|id| vec![json!(id)]).collect();
    store.insert_rows("big", &cols, &first).unwrap();
    let second: Vec<Vec<serde_json::Value>> = (50_000..100_001).map(|id| vec![json!(id)]).collect();
    store.insert_rows("big", &cols, &second).unwrap();
    store
        .insert_rows("big", &cols, &[vec![json!(100_001)]])
        .unwrap();
    let duplicate = store
        .insert_rows("big", &cols, &[vec![json!(42)]])
        .unwrap_err();
    assert!(duplicate.starts_with("UNIQUE_VIOLATION: "), "{duplicate}");
    let in_batch = store
        .insert_rows("big", &cols, &[vec![json!(200_000)], vec![json!(200_000)]])
        .unwrap_err();
    assert!(in_batch.starts_with("UNIQUE_VIOLATION: "), "{in_batch}");
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.4
#[test]
fn key_directory_keeps_the_whole_table_answers() {
    let path = fresh_path("key_directory_rules");
    let store = open(&path);
    let mut email = Column::new("email", ColumnType::Text, true, false);
    email.unique = true;
    let schema = TableSchema::new(
        "accounts",
        vec![
            Column::new("id", ColumnType::BigInt, false, true),
            email,
            Column::new("org", ColumnType::BigInt, true, false),
            Column::new("handle", ColumnType::Text, true, false),
        ],
    )
    .with_constraints(vec![TableConstraint::Unique {
        name: Some("accounts_org_handle_key".to_string()),
        columns: vec!["org".to_string(), "handle".to_string()],
    }]);
    store.create_table(&schema, false).unwrap();
    let cols: Vec<String> = ["id", "email", "org", "handle"]
        .iter()
        .map(|c| c.to_string())
        .collect();
    store
        .insert_rows(
            "accounts",
            &cols,
            &[
                vec![json!(1), json!("a@x"), json!(1), json!("ann")],
                vec![json!(2), json!(null), json!(1), json!(null)],
                vec![json!(3), json!(null), json!(1), json!(null)],
            ],
        )
        .unwrap();

    // Each group refuses its own duplicate and names it; NULL keys stay exempt.
    let single = store
        .insert_rows(
            "accounts",
            &cols,
            &[vec![json!(4), json!("a@x"), json!(2), json!("bob")]],
        )
        .unwrap_err();
    assert!(single.starts_with("UNIQUE_VIOLATION: "), "{single}");
    assert!(single.contains("`email`"), "{single}");
    let composite = store
        .insert_rows(
            "accounts",
            &cols,
            &[vec![json!(4), json!("b@x"), json!(1), json!("ann")]],
        )
        .unwrap_err();
    assert!(composite.contains("accounts_org_handle_key"), "{composite}");
    store
        .insert_rows(
            "accounts",
            &cols,
            &[vec![json!(4), json!(null), json!(1), json!(null)]],
        )
        .unwrap();

    // An UPDATE onto a held key refuses; rewriting a row with its own key passes.
    let mut set = serde_json::Map::new();
    set.insert("email".to_string(), json!("a@x"));
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Update {
        table: "accounts".to_string(),
        set: set.clone(),
        selector: key_eq("id", json!(2)),
    });
    let update = store.commit_txn(&txn).unwrap_err();
    assert!(update.starts_with("UNIQUE_VIOLATION: "), "{update}");
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Update {
        table: "accounts".to_string(),
        set,
        selector: key_eq("id", json!(1)),
    });
    store.commit_txn(&txn).unwrap();

    // A deleted row frees its keys, in the same transaction too.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Delete {
        table: "accounts".to_string(),
        selector: key_eq("id", json!(1)),
    });
    txn.push(insert(
        "accounts",
        &["id", "email", "org", "handle"],
        vec![json!(5), json!("a@x"), json!(1), json!("ann")],
    ));
    store.commit_txn(&txn).unwrap();

    // A schema change rebuilds the directory; its answers survive a reopen.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::AddColumn {
        table: "accounts".to_string(),
        column: Column::new("note", ColumnType::Text, true, false),
    });
    store.commit_txn(&txn).unwrap();
    drop(store);
    let store = open(&path);
    let after_reopen = store
        .insert_rows(
            "accounts",
            &cols,
            &[vec![json!(6), json!("a@x"), json!(3), json!("cy")]],
        )
        .unwrap_err();
    assert!(after_reopen.contains("`email`"), "{after_reopen}");

    // A dropped and recreated table starts with no keys held.
    store.drop_table("accounts", false).unwrap();
    store.create_table(&schema, false).unwrap();
    store
        .insert_rows(
            "accounts",
            &cols,
            &[vec![json!(5), json!("a@x"), json!(1), json!("ann")]],
        )
        .unwrap();
    assert_eq!(store.scan("accounts").unwrap().len(), 1);
    let _ = std::fs::remove_file(&path);
}

// spec: MEDULLA-ENGINE-PARITY-R011.4
#[test]
fn a_write_by_key_reads_its_row_through_the_directory() {
    // Past the 100,000-row scan bound a statement that reads the whole table refuses, so an
    // UPDATE or DELETE that succeeds here found its row through the key directory.
    let path = fresh_path("key_directory_dml");
    let store = open(&path);
    let mut code = Column::new("code", ColumnType::Text, false, false);
    code.unique = true;
    store
        .create_table(
            &TableSchema::new(
                "big",
                vec![
                    Column::new("id", ColumnType::BigInt, false, true),
                    code,
                    Column::new("n", ColumnType::BigInt, true, false),
                ],
            ),
            false,
        )
        .unwrap();
    let cols: Vec<String> = ["id", "code", "n"].iter().map(|c| c.to_string()).collect();
    for half in [0..50_001i64, 50_001..100_002] {
        let rows: Vec<Vec<serde_json::Value>> = half
            .map(|id| vec![json!(id), json!(format!("c{id}")), json!(0)])
            .collect();
        store.insert_rows("big", &cols, &rows).unwrap();
    }
    let mut set = serde_json::Map::new();
    set.insert("n".to_string(), json!(7));
    assert_eq!(
        store
            .update_where("big", &set, &key_eq("id", json!(99_999)))
            .unwrap(),
        1
    );
    // The rest of the predicate still decides the row the key names.
    let both = |code: &str| {
        medulla_result_types::row_predicate::RowPredicate::And(vec![
            key_eq("n", json!(7)),
            key_eq("code", json!(code)),
        ])
    };
    assert_eq!(store.delete_where("big", &both("c5")).unwrap(), 0);
    assert_eq!(store.delete_where("big", &both("c99999")).unwrap(), 1);
    assert_eq!(
        store
            .delete_where("big", &key_eq("id", json!(99_999)))
            .unwrap(),
        0
    );
    // A value the predicate compares by converting is not one key: the table is read, and
    // the same row is found while the table is inside the scan bound.
    assert_eq!(
        store
            .delete_where("big", &key_eq("id", json!(100_001)))
            .unwrap(),
        1
    );
    assert_eq!(
        store
            .update_where("big", &set, &key_eq("id", json!("42")))
            .unwrap(),
        1
    );
    let _ = std::fs::remove_file(&path);
}
