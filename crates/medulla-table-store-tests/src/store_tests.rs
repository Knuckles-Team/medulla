//! The durable user-table store's white-box tests (moved from
//! `medulla_table_store::tables::store`): DDL, DML, constraints, transactions,
//! schema migrations, crash recovery and the bounded row snapshots.

/// Reopen the store at `path` through the development composition root --
/// the same grant `open_temp` opened it with. RF-RULING-004 makes the
/// verifier the composition root's, so a reopen has to present it again.
pub(crate) fn reopen(path: &std::path::Path) -> TableStore {
    TableStore::open(
        path,
        dev_scope_grant::dev_verifier(),
        dev_scope_grant::DEV_PRINCIPAL,
        dev_scope_grant::DEV_PROOF,
    )
    .unwrap()
}
use crate::as_request::{served, AsRequest as _};
use medulla_mutation_types::mutation_scope::DurabilityDomain;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_protocol_types::mutation_batch::MutationBatch;
use medulla_table_catalog::ann_plan::HypertablePlan;
use medulla_table_catalog::layout::{decode_stored, MAX_SQL_STORED_VALUE_BYTES};
use medulla_table_catalog::{TableTxn, TxnOp};
use medulla_table_store::tables::store::{
    dev_scope_grant, sql_scope_identity_for_test, ConflictAction, SqlMutationCrashpoint,
    TableStore, ROW_SNAPSHOT_MAX_RECORDS, ROW_SNAPSHOT_MAX_SCAN_BYTES,
};
use medulla_tables::migration::{SchemaMigration, SchemaMigrationOperation};
use medulla_tables::schema::{Cell, Column, StoredFunction, TableSchema};
use serde_json::Value;
// The mutation ledger is the kernel's now, so the store itself no longer
// imports these; the fixtures that build a `MutationBatch` still need them.
use medulla_tables::schema::CmpOp;
use medulla_tables::schema::ColCheck;
use medulla_tables::schema::ColumnType;
// The mutation ledger is the kernel's now, so the store itself no longer
// imports these; the fixtures that build a `MutationBatch` still need them.
use medulla_mutation_types::mutation_scope::IncarnationId;
use medulla_mutation_types::mutation_scope::LogicalName;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationSurface;
use medulla_mutation_types::mutation_scope::ScopeTenantId;
use medulla_mutation_types::mutation_scope::COMPILED_BATCH_INCARNATION;
use medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION;
use medulla_protocol_types::mutation_batch::MutationBatchStatus;
use medulla_protocol_types::mutation_batch::MutationEnvelope;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::mutation_batch::VersionExpectation;

#[test]
fn stored_sql_decoder_rejects_declared_allocation_bombs() {
    let bomb = [0xdd, 0xff, 0xff, 0xff, 0xff];
    assert!(decode_stored::<Vec<Cell>>(&bomb, "row").is_err());
}

fn col(name: &str, ty: ColumnType, nullable: bool) -> Column {
    Column::new(name, ty, nullable, false)
}

fn metrics_schema() -> TableSchema {
    TableSchema::new(
        "metrics",
        vec![
            col("ts", ColumnType::Timestamp, false),
            col("name", ColumnType::Text, false),
            col("value", ColumnType::Double, true),
        ],
    )
}

/// A hypertable's time axis is a timestamp or an integer, as in Timescale; any other
/// column type is refused.
// spec: MEDULLA-ENGINE-PARITY-R009.3
#[test]
fn hypertable_time_column_is_a_timestamp_or_an_integer() {
    let (store, _p) = TableStore::open_temp().unwrap();
    for (table, ty) in [
        ("ht_ts", ColumnType::Timestamp),
        ("ht_int", ColumnType::Int),
        ("ht_big", ColumnType::BigInt),
    ] {
        let schema = TableSchema::new(
            table,
            vec![col("t", ty, false), col("v", ColumnType::Double, true)],
        );
        store.create_table(&schema, false).unwrap();
        store
            .put_hypertable(&HypertablePlan {
                table: table.to_string(),
                time_column: "t".to_string(),
            })
            .unwrap_or_else(|e| panic!("{table}: {e}"));
    }
    let text = TableSchema::new("ht_text", vec![col("t", ColumnType::Text, false)]);
    store.create_table(&text, false).unwrap();
    let refused = store
        .put_hypertable(&HypertablePlan {
            table: "ht_text".to_string(),
            time_column: "t".to_string(),
        })
        .unwrap_err();
    assert!(
        refused.contains("must be a timestamp or an integer"),
        "{refused}"
    );
}

#[test]
fn create_insert_scan_roundtrip() {
    let (store, _p) = TableStore::open_temp().unwrap();
    assert!(store.create_table(&metrics_schema(), false).unwrap());
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    let n = store
        .insert_rows(
            "metrics",
            &cols,
            &[
                vec![1700000000000000i64.into(), "cpu".into(), 0.5.into()],
                vec![1700000000000001i64.into(), "mem".into(), 0.9.into()],
            ],
        )
        .unwrap();
    assert_eq!(n, 2);
    let rows = store.scan("metrics").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0][0], Cell::Timestamp(1700000000000000));
    assert_eq!(rows[0][1], Cell::Text("cpu".into()));
    assert_eq!(rows[0][2], Cell::Float(0.5));
    assert_eq!(rows[1][1], Cell::Text("mem".into()));
}

/// `get_row` is a true point get: it returns exactly the row at the given
/// PHYSICAL rowid — the first insert into a fresh table allocates rowids
/// sequentially from 0 (`alloc_rowids`'s own `unwrap_or(0)` default) — and
/// `None`, not an error, for a rowid that was never allocated.
#[test]
fn get_row_is_a_true_point_get_by_physical_rowid() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[
                vec![1i64.into(), "cpu".into(), 0.5.into()],
                vec![2i64.into(), "mem".into(), 0.9.into()],
            ],
        )
        .unwrap();
    let r0 = store.get_row("metrics", 0).unwrap().unwrap();
    assert_eq!(r0[1], Cell::Text("cpu".into()));
    let r1 = store.get_row("metrics", 1).unwrap().unwrap();
    assert_eq!(r1[1], Cell::Text("mem".into()));
    assert_eq!(
        store.get_row("metrics", 99).unwrap(),
        None,
        "no row ever occupied rowid 99"
    );
}

/// A table whose schema exists but has never had a committed INSERT has no
/// physical row table yet — `get_row` returns `None`, mirroring `scan`'s own
/// "no rows table yet ⇒ empty, not an error" behavior.
#[test]
fn get_row_before_any_insert_is_none_not_an_error() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    assert_eq!(store.get_row("metrics", 0).unwrap(), None);
}

/// A nonexistent table errors, exactly like `scan`.
#[test]
fn get_row_on_a_nonexistent_table_errors_like_scan() {
    let (store, _p) = TableStore::open_temp().unwrap();
    assert!(store.scan("ghost").is_err());
    assert!(store.get_row("ghost", 0).is_err());
}

#[test]
fn update_and_delete_where() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[
                vec![1i64.into(), "cpu".into(), 0.5.into()],
                vec![2i64.into(), "cpu".into(), 0.6.into()],
                vec![3i64.into(), "mem".into(), 0.9.into()],
            ],
        )
        .unwrap();
    let mut set = serde_json::Map::new();
    set.insert("value".into(), 0.0.into());
    let upd = store
        .update_where(
            "metrics",
            &set,
            &medulla_result_types::row_predicate::RowPredicate::Cmp {
                col: "name".into(),
                op: medulla_result_types::row_predicate::CmpOp::Eq,
                value: "cpu".into(),
            },
        )
        .unwrap();
    assert_eq!(upd, 2);
    let del = store
        .delete_where(
            "metrics",
            &medulla_result_types::row_predicate::RowPredicate::Cmp {
                col: "name".into(),
                op: medulla_result_types::row_predicate::CmpOp::Eq,
                value: "mem".into(),
            },
        )
        .unwrap();
    assert_eq!(del, 1);
    let rows = store.scan("metrics").unwrap();
    assert_eq!(rows.len(), 2);
    assert!(rows.iter().all(|r| r[2] == Cell::Float(0.0)));
}

#[test]
fn compound_predicate_update_and_delete() {
    // CONCEPT:MEDULLA-KG.query.compound-predicate-decode — AND / range / IN predicates select rows in the store.
    use medulla_result_types::{row_predicate::CmpOp, row_predicate::RowPredicate};
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[
                vec![1i64.into(), "cpu".into(), 0.2.into()],
                vec![2i64.into(), "cpu".into(), 0.8.into()],
                vec![3i64.into(), "mem".into(), 0.9.into()],
                vec![4i64.into(), "disk".into(), 0.5.into()],
            ],
        )
        .unwrap();
    // UPDATE … WHERE name = 'cpu' AND value > 0.5  → only row 2.
    let mut set = serde_json::Map::new();
    set.insert("value".into(), 0.0.into());
    let n = store
        .update_where(
            "metrics",
            &set,
            &RowPredicate::And(vec![
                RowPredicate::Cmp {
                    col: "name".into(),
                    op: CmpOp::Eq,
                    value: "cpu".into(),
                },
                RowPredicate::Cmp {
                    col: "value".into(),
                    op: CmpOp::Gt,
                    value: 0.5.into(),
                },
            ]),
        )
        .unwrap();
    assert_eq!(n, 1);
    // DELETE … WHERE name IN ('mem', 'disk') → rows 3 and 4.
    let n = store
        .delete_where(
            "metrics",
            &RowPredicate::In {
                col: "name".into(),
                values: vec!["mem".into(), "disk".into()],
            },
        )
        .unwrap();
    assert_eq!(n, 2);
    let rows = store.scan("metrics").unwrap();
    assert_eq!(rows.len(), 2);
}

#[test]
fn drop_removes_table_and_rows() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[vec![1i64.into(), "cpu".into(), 0.5.into()]],
        )
        .unwrap();
    assert!(store.drop_table("metrics", false).unwrap());
    assert!(store.get_schema("metrics").unwrap().is_none());
    assert!(store.drop_table("metrics", false).is_err());
    assert!(!store.drop_table("metrics", true).unwrap());
}

#[test]
fn alter_add_column_backfills_null() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[vec![1i64.into(), "cpu".into(), 0.5.into()]],
        )
        .unwrap();
    store
        .add_column("metrics", col("labels", ColumnType::Json, true))
        .unwrap();
    let rows = store.scan("metrics").unwrap();
    assert_eq!(rows[0].len(), 4);
    assert_eq!(
        rows[0][3],
        Cell::Null,
        "pre-existing row reads new column NULL"
    );
    let cols2 = vec![
        "ts".to_string(),
        "name".to_string(),
        "value".to_string(),
        "labels".to_string(),
    ];
    store
        .insert_rows(
            "metrics",
            &cols2,
            &[vec![
                2i64.into(),
                "mem".into(),
                0.9.into(),
                serde_json::json!({"host": "a"}),
            ]],
        )
        .unwrap();
    let rows = store.scan("metrics").unwrap();
    assert_eq!(rows[1][3], Cell::Json(serde_json::json!({"host": "a"})));
}

#[test]
fn schema_persists_across_reopen() {
    let (store, path) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    store
        .insert_rows(
            "metrics",
            &cols,
            &[vec![42i64.into(), "cpu".into(), 1.0.into()]],
        )
        .unwrap();
    drop(store);
    let store2 = reopen(&path);
    let schema = store2.get_schema("metrics").unwrap().unwrap();
    assert_eq!(schema.columns().len(), 3);
    assert_eq!(schema.columns()[0].ty, ColumnType::Timestamp);
    let rows = store2.scan("metrics").unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0][0], Cell::Timestamp(42));
}

#[test]
fn create_if_not_exists_is_noop() {
    let (store, _p) = TableStore::open_temp().unwrap();
    assert!(store.create_table(&metrics_schema(), false).unwrap());
    assert!(store.create_table(&metrics_schema(), false).is_err());
    assert!(!store.create_table(&metrics_schema(), true).unwrap());
}

#[test]
fn not_null_column_rejected_when_missing() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let err = store
        .insert_rows("metrics", &["value".to_string()], &[vec![0.1.into()]])
        .unwrap_err();
    assert!(err.contains("NOT NULL"), "{err}");
}

// ── constraints + transactions + sequences (CONCEPT:MEDULLA-KG.query.register-each-user-table) ───────────────

/// A table with a SERIAL PK, a UNIQUE text column, a DEFAULT, and a CHECK.
fn constrained_schema() -> TableSchema {
    let mut id = Column::new("id", ColumnType::BigInt, false, true);
    id.serial = true;
    let mut sku = Column::new("sku", ColumnType::Text, false, false);
    sku.unique = true;
    let mut qty = Column::new("qty", ColumnType::Int, true, false);
    qty.default = Some(Value::Number(0.into()));
    qty.check = Some(ColCheck {
        op: CmpOp::Ge,
        value: Value::Number(0.into()),
    });
    TableSchema::new("items", vec![id, sku, qty])
}

#[test]
fn serial_and_default_filled_on_insert() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    // Supply only `sku`; `id` SERIAL and `qty` DEFAULT auto-fill.
    store
        .insert_rows(
            "items",
            &["sku".into()],
            &[vec!["A".into()], vec!["B".into()]],
        )
        .unwrap();
    let rows = store.scan("items").unwrap();
    assert_eq!(rows[0][0], Cell::Int(1), "SERIAL starts at 1");
    assert_eq!(rows[1][0], Cell::Int(2), "SERIAL increments");
    assert_eq!(rows[0][2], Cell::Int(0), "DEFAULT 0 filled");
}

#[test]
fn unique_violation_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    store
        .insert_rows("items", &["sku".into()], &[vec!["A".into()]])
        .unwrap();
    let err = store
        .insert_rows("items", &["sku".into()], &[vec!["A".into()]])
        .unwrap_err();
    assert!(err.contains("unique"), "{err}");
    // The rejected insert left no row behind (rolled back).
    assert_eq!(store.scan("items").unwrap().len(), 1);
}

#[test]
fn check_violation_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    let err = store
        .insert_rows(
            "items",
            &["sku".into(), "qty".into()],
            &[vec!["A".into(), Value::Number((-5).into())]],
        )
        .unwrap_err();
    assert!(err.contains("CHECK"), "{err}");
}

#[test]
fn txn_commits_all_or_rolls_back_on_error() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    // A transaction whose 2nd insert duplicates the UNIQUE sku must roll BOTH back.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Insert {
        table: "items".into(),
        col_order: vec!["sku".into()],
        rows: vec![vec!["X".into()]],
    });
    txn.push(TxnOp::Insert {
        table: "items".into(),
        col_order: vec!["sku".into()],
        rows: vec![vec!["X".into()]],
    });
    let err = store.commit_txn(&txn).unwrap_err();
    assert!(err.contains("unique"), "{err}");
    assert_eq!(
        store.scan("items").unwrap().len(),
        0,
        "whole txn rolled back"
    );

    // A clean transaction commits all ops atomically.
    let mut ok = TableTxn::new();
    ok.push(TxnOp::Insert {
        table: "items".into(),
        col_order: vec!["sku".into()],
        rows: vec![vec!["Y".into()]],
    });
    ok.push(TxnOp::Insert {
        table: "items".into(),
        col_order: vec!["sku".into()],
        rows: vec![vec!["Z".into()]],
    });
    assert_eq!(store.commit_txn(&ok).unwrap(), 2);
    assert_eq!(store.scan("items").unwrap().len(), 2);
}

// ── ON CONFLICT + RETURNING (CONCEPT:MEDULLA-KG.query.delete-returning-sees-row) ──────────────────────────────

#[test]
fn on_conflict_do_nothing_skips_duplicate() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    store
        .insert_rows("items", &["sku".into()], &[vec!["A".into()]])
        .unwrap();
    // A duplicate `sku` under DO NOTHING is skipped (not an error, no new row).
    let affected = store
        .insert_rows_on_conflict(
            "items",
            &["sku".into()],
            &[vec!["A".into()], vec!["B".into()]],
            &ConflictAction::DoNothing,
        )
        .unwrap();
    assert_eq!(affected.len(), 1, "only the non-conflicting `B` inserted");
    assert_eq!(store.scan("items").unwrap().len(), 2);
}

#[test]
fn on_conflict_do_update_merges_existing() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();
    store
        .insert_rows(
            "items",
            &["sku".into(), "qty".into()],
            &[vec!["A".into(), 1.into()]],
        )
        .unwrap();
    let mut set = serde_json::Map::new();
    set.insert("qty".into(), 42.into());
    let affected = store
        .insert_rows_on_conflict(
            "items",
            &["sku".into(), "qty".into()],
            &[vec!["A".into(), 9.into()]],
            &ConflictAction::DoUpdate(set),
        )
        .unwrap();
    assert_eq!(affected.len(), 1);
    let rows = store.scan("items").unwrap();
    assert_eq!(rows.len(), 1, "no new row — the existing one was updated");
    assert_eq!(rows[0][2], Cell::Int(42), "DO UPDATE merged qty");
}

#[test]
fn on_conflict_directory_tracks_same_batch_inserts_and_unique_updates() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&constrained_schema(), false).unwrap();

    let rows: Vec<Vec<Value>> = (0..128)
        .flat_map(|i| {
            let sku = Value::String(format!("sku-{i:03}"));
            [vec![sku.clone()], vec![sku]]
        })
        .collect();
    let affected = store
        .insert_rows_on_conflict("items", &["sku".into()], &rows, &ConflictAction::DoNothing)
        .unwrap();
    assert_eq!(affected.len(), 128);
    assert_eq!(store.scan("items").unwrap().len(), 128);

    // Move one unique value, then address the moved value again in the same
    // batch. The derived directory must observe the update immediately.
    let mut set = serde_json::Map::new();
    set.insert("sku".into(), "renamed".into());
    let updated = store
        .insert_rows_on_conflict(
            "items",
            &["sku".into()],
            &[vec!["sku-000".into()], vec!["renamed".into()]],
            &ConflictAction::DoUpdate(set),
        )
        .unwrap();
    assert_eq!(updated.len(), 2);
    assert_eq!(store.scan("items").unwrap().len(), 128);
}

#[test]
fn insert_update_delete_returning_rows() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let cols = vec!["ts".to_string(), "name".to_string(), "value".to_string()];
    let ins = store
        .insert_rows_returning(
            "metrics",
            &cols,
            &[vec![1i64.into(), "cpu".into(), 0.5.into()]],
        )
        .unwrap();
    assert_eq!(ins.len(), 1);
    assert_eq!(ins[0][1], Cell::Text("cpu".into()));

    let mut set = serde_json::Map::new();
    set.insert("value".into(), 0.9.into());
    let upd = store
        .update_where_returning(
            "metrics",
            &set,
            &medulla_result_types::row_predicate::RowPredicate::Cmp {
                col: "name".into(),
                op: medulla_result_types::row_predicate::CmpOp::Eq,
                value: "cpu".into(),
            },
        )
        .unwrap();
    assert_eq!(upd.len(), 1);
    assert_eq!(
        upd[0][2],
        Cell::Float(0.9),
        "RETURNING sees post-update value"
    );

    let del = store
        .delete_where_returning(
            "metrics",
            &medulla_result_types::row_predicate::RowPredicate::Cmp {
                col: "name".into(),
                op: medulla_result_types::row_predicate::CmpOp::Eq,
                value: "cpu".into(),
            },
        )
        .unwrap();
    assert_eq!(del.len(), 1);
    assert_eq!(
        del[0][2],
        Cell::Float(0.9),
        "RETURNING sees pre-removal row"
    );
    assert_eq!(store.scan("metrics").unwrap().len(), 0);
}

// ── view catalog (CONCEPT:MEDULLA-KG.query.create-drop-view) ─────────────────────────────────────────

#[test]
fn view_catalog_create_get_drop() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store
        .create_view("agents", "SELECT id FROM nodes WHERE type = 'Agent'", false)
        .unwrap();
    assert_eq!(
        store.get_view("agents").unwrap().as_deref(),
        Some("SELECT id FROM nodes WHERE type = 'Agent'")
    );
    // Duplicate without OR REPLACE errors; with OR REPLACE it overwrites.
    assert!(store.create_view("agents", "SELECT 1", false).is_err());
    store
        .create_view("agents", "SELECT id FROM nodes", true)
        .unwrap();
    assert_eq!(store.list_views().unwrap().len(), 1);
    assert!(store.drop_view("agents", false).unwrap());
    assert!(store.get_view("agents").unwrap().is_none());
    assert!(store.drop_view("agents", false).is_err());
    assert!(!store.drop_view("agents", true).unwrap());
}

#[test]
fn view_persists_across_reopen() {
    let (store, path) = TableStore::open_temp().unwrap();
    store
        .create_view("v", "SELECT id FROM nodes", false)
        .unwrap();
    drop(store);
    let store2 = reopen(&path);
    assert_eq!(
        store2.get_view("v").unwrap().as_deref(),
        Some("SELECT id FROM nodes")
    );
}

// ── function catalog (CONCEPT:MEDULLA-KG.query.create-drop-function) ──────────────────────────────────────

fn sample_add_fn() -> StoredFunction {
    use medulla_tables::{schema::FunctionArg, schema::FunctionLanguage, schema::FunctionReturns};
    StoredFunction {
        name: "add".to_string(),
        args: vec![
            FunctionArg {
                name: "a".to_string(),
                type_name: "int".to_string(),
            },
            FunctionArg {
                name: "b".to_string(),
                type_name: "int".to_string(),
            },
        ],
        returns: FunctionReturns::Scalar("int".to_string()),
        body: "SELECT a + b".to_string(),
        language: FunctionLanguage::Sql,
    }
}

#[test]
fn function_catalog_create_get_drop_eg118() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let f = sample_add_fn();
    store.create_function(&f, false).unwrap();
    assert_eq!(store.get_function("add").unwrap().as_ref(), Some(&f));
    // Duplicate without OR REPLACE errors; with OR REPLACE it overwrites.
    assert!(store.create_function(&f, false).is_err());
    store.create_function(&f, true).unwrap();
    assert_eq!(store.list_functions().unwrap().len(), 1);
    assert!(store.drop_function("add", false).unwrap());
    assert!(store.get_function("add").unwrap().is_none());
    assert!(store.drop_function("add", false).is_err());
    assert!(!store.drop_function("add", true).unwrap());
}

#[test]
fn function_persists_across_reopen_eg118() {
    let (store, path) = TableStore::open_temp().unwrap();
    let f = sample_add_fn();
    store.create_function(&f, false).unwrap();
    drop(store);
    let store2 = reopen(&path);
    assert_eq!(store2.get_function("add").unwrap().as_ref(), Some(&f));
}

#[test]
fn hypertable_catalog_validates_and_tracks_schema_changes() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let plan = HypertablePlan {
        table: "metrics".to_string(),
        time_column: "ts".to_string(),
    };
    store.put_hypertable(&plan).unwrap();
    assert_eq!(store.list_hypertables().unwrap(), vec![plan]);

    let mut rename_column = TableTxn::new();
    rename_column.push(TxnOp::RenameColumn {
        table: "metrics".to_string(),
        from: "ts".to_string(),
        to: "observed_at".to_string(),
    });
    store.commit_txn(&rename_column).unwrap();
    assert_eq!(
        store.list_hypertables().unwrap(),
        vec![HypertablePlan {
            table: "metrics".to_string(),
            time_column: "observed_at".to_string(),
        }]
    );

    let mut drop_time = TableTxn::new();
    drop_time.push(TxnOp::DropColumn {
        table: "metrics".to_string(),
        column: "observed_at".to_string(),
        if_exists: false,
    });
    assert!(drop_time.ops.len() == 1 && store.commit_txn(&drop_time).is_err());

    let mut rename_table = TableTxn::new();
    rename_table.push(TxnOp::RenameTable {
        table: "metrics".to_string(),
        new_name: "measurements".to_string(),
    });
    store.commit_txn(&rename_table).unwrap();
    assert_eq!(
        store.list_hypertables().unwrap(),
        vec![HypertablePlan {
            table: "measurements".to_string(),
            time_column: "observed_at".to_string(),
        }]
    );

    store.drop_table("measurements", false).unwrap();
    assert!(store.list_hypertables().unwrap().is_empty());
}

#[test]
fn hypertable_requires_a_timestamp_column() {
    let (store, _p) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    assert!(store
        .put_hypertable(&HypertablePlan {
            table: "metrics".to_string(),
            time_column: "name".to_string(),
        })
        .is_err());
}

/// The operation envelope a fixture SQL batch carries.
///
/// A served SQL statement HAS a caller, so it is an operation envelope: the
/// actor is the caller's fingerprint and the serving principal is the SQL
/// owner file's, which is exactly the split the deleted overloaded
/// `context.principal` could not express.
/// Re-mint a fixture batch's envelope from its CURRENT content and actor.
///
/// A producer compiles the envelope from the body it is about to commit, so
/// a test that changes the body must do the same; leaving the original
/// envelope on a changed body is a state no producer can reach and would
/// prove nothing about the identity rule.
fn remint_sql_envelope(batch: &mut MutationBatch, actor: &str) {
    let key = batch.idempotency_key().to_string();
    let method = medulla_method_contract::contract::MethodId::new("sql_catalog_operation").unwrap();
    batch.envelope = MutationEnvelope::for_scope(
        medulla_protocol_types::mutation_batch::CompiledScope {
            identity: &batch.identity,
            actor,
            serving_principal: &format!("principal:sha256:{}", "a".repeat(64)),
            request_id: 7,
            idempotency_key: &key,
            nonce: medulla_method_contract::contract::Nonce::minted(),
            now_ms: 0,
        },
        medulla_protocol_types::mutation_batch::CompiledOperation {
            method_schema_id: medulla_protocol_types::mutation_batch::method_schema_id(&method)
                .unwrap(),
            method,
            method_schema_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [0_u8; 32],
            ),
            canonical_payload_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [0_u8; 32],
            ),
            outbox_digest: medulla_method_contract::contract::Digest256::from_bytes([0_u8; 32]),
        },
    )
    .unwrap();
    // Then bind it to the body it actually describes, through the one
    // function every producer mints with.
    batch
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [0_u8; 32],
        ))
        .expect("a re-minted fixture envelope reseals");
}

fn sql_test_envelope(identity: &MutationScopeIdentity, batch_id: &str) -> MutationEnvelope {
    let actor = format!("principal:sha256:{}", "a".repeat(64));
    let method = medulla_method_contract::contract::MethodId::new("sql_catalog_operation").unwrap();
    MutationEnvelope::for_scope(
        medulla_protocol_types::mutation_batch::CompiledScope {
            identity,
            actor: &actor,
            serving_principal: &actor,
            request_id: 7,
            idempotency_key: &format!("idem-{batch_id}"),
            nonce: medulla_method_contract::contract::Nonce::minted(),
            now_ms: 0,
        },
        medulla_protocol_types::mutation_batch::CompiledOperation {
            method_schema_id: medulla_protocol_types::mutation_batch::method_schema_id(&method)
                .unwrap(),
            method,
            method_schema_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [0_u8; 32],
            ),
            canonical_payload_digest: medulla_method_contract::contract::Digest256::from_bytes(
                [1_u8; 32],
            ),
            outbox_digest: medulla_method_contract::contract::Digest256::from_bytes([1_u8; 32]),
        },
    )
    .unwrap()
}

fn sql_batch(batch_id: &str) -> MutationBatch {
    sql_batch_at(batch_id, 0)
}

/// [`sql_batch`] for a scope whose committed version is `version`.
pub(crate) fn sql_batch_at(batch_id: &str, version: u64) -> MutationBatch {
    let identity = MutationScopeIdentity::native(
        ScopeTenantId::new("tenant-a").unwrap(),
        DurabilityDomain::SqlCatalog,
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new(COMPILED_BATCH_INCARNATION).unwrap(),
    )
    .unwrap();
    let mut batch = MutationBatch {
        graph_owner_tenant: None,
        schema_version: MUTATION_BATCH_VERSION,
        batch_id: batch_id.to_string(),
        envelope: sql_test_envelope(&identity, batch_id),
        identity,
        placement_epoch: 0,
        version_expectation: VersionExpectation::Native(version),
        fencing_token: None,
        authoritative_state: None,
        operations: vec![MutationOperation {
            ordinal: 0,
            surface: MutationSurface::Query,
            domain: DurabilityDomain::SqlCatalog,
            method: medulla_protocol_types::protocol::Method::ApplyMutation {
                event_type: "sql_catalog_operation".to_string(),
                query: "sha256:0000000000000000000000000000000000000000000000000000000000000000"
                    .to_string(),
                idempotency_key: None,
            },
        }]
        .into(),
        outbox: vec![MutationOutboxIntent {
            topic: "engine.projection.rebuild".to_string(),
            key: batch_id.to_string(),
            payload: vec![1],
            headers: Default::default(),
        }]
        .into(),
        created_at_ms: 100,
    };
    batch
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [0_u8; 32],
        ))
        .expect("a fixture SQL batch reseals its envelope");
    batch
}

/// Successor of `sql_record_decoder_validates_native_receipt_semantics`.
///
/// The retired private ledger decoded its own receipts and re-checked, on
/// every read, that each one named this store, a native SQL scope and a
/// terminal status. `MutationKernel` owns the receipt now, so those
/// properties move to where a batch is admitted: the SQL layout accepts only
/// `DurabilityDomain::SqlCatalog`, a graph-scoped batch has no native resource
/// name to bind, and a receipt is only ever written by `finish`, which is
/// only reachable for a terminally committing batch.
#[test]
fn a_batch_that_is_not_a_native_sql_catalog_mutation_is_refused_before_admission() {
    let (store, _path) = TableStore::open_temp().unwrap();

    // A graph scope has no native resource, so there is no SQL scope to bind.
    let mut graph_scoped = sql_batch("graph-scoped");
    graph_scoped.identity = MutationScopeIdentity::graph(
        ScopeTenantId::new("tenant-a").unwrap(),
        LogicalName::new("graph-a").unwrap(),
        IncarnationId::new(COMPILED_BATCH_INCARNATION).unwrap(),
    );
    graph_scoped.version_expectation =
        medulla_protocol_types::mutation_batch::VersionExpectation::Graph(0);
    // The identity is part of the canonical payload, so re-mint the
    // envelope against it -- otherwise the envelope-coverage rule refuses
    // the batch before it can reach the native-scope check under test.
    graph_scoped
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [0_u8; 32],
        ))
        .expect("a re-scoped fixture batch reseals its envelope");
    let error = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &graph_scoped, 101)
        .unwrap_err();
    assert!(error.contains("native"), "{error}");

    // A non-SqlCatalog operation is refused before anything is admitted.
    let mut wrong_domain = sql_batch("wrong-domain");
    for operation in &mut wrong_domain.operations {
        operation.domain = DurabilityDomain::KvStore;
    }
    // Same reason as above: the operations changed, so the envelope has to
    // be re-minted from them before the domain-mismatch check can be the
    // thing that refuses this batch.
    wrong_domain
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [0_u8; 32],
        ))
        .expect("a re-domained fixture batch reseals its envelope");
    // `MutationBatch::validate_write_budget` refuses it first: a native
    // scope's domain must equal every operation's.
    let error = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &wrong_domain, 102)
        .unwrap_err();
    assert!(
        error.contains("native mutation scope domain does not match its operation"),
        "{error}"
    );

    // Nothing above reached the ledger.
    let batch = sql_batch("wrong-domain");
    assert!(store
        .mutation_batch(&batch.identity, &batch.batch_id)
        .unwrap()
        .is_none());
    assert_eq!(store.mutation_version("tenant-a", "graph-a").unwrap(), 0);
}

/// Successor of `sql_replay_comparator_covers_the_complete_batch_identity`.
///
/// The store no longer owns a replay comparator of its own -- that was a
/// second replay authority, which RF-RULING-004 forbids. The kernel's rule
/// is the STABLE OPERATION IDENTITY, not byte-identity of the whole batch:
/// a retry keeps the idempotency key, operations and outbox and mints a
/// FRESH attempt nonce, and that replays. A nonce is single-use, so
/// resubmitting the byte-identical value is a duplicated attempt and is
/// refused by name -- which is why every retry below is built through
/// `sql_batch` again rather than by resubmitting one value twice. The same
/// field-by-field coverage is asserted through the commit path: route
/// metadata replays, and a changed payload under the same key conflicts.
#[test]
fn the_kernel_replay_rule_covers_the_complete_batch_identity() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let stored = sql_batch("complete-replay-identity");
    assert!(
        !store
            .as_request()
            .commit_txn_batch(&create_metrics_txn(), &stored, 100)
            .unwrap()
            .replayed
    );
    // Reapplying CREATE TABLE would fail, so a successful replay proves the
    // stored result was returned rather than the SQL re-executed. The retry
    // carries a fresh nonce over the unchanged key and content.
    let retry = sql_batch("complete-replay-identity");
    assert!(
        store
            .as_request()
            .commit_txn_batch(&create_metrics_txn(), &retry, 101)
            .unwrap()
            .replayed
    );

    // The ROUTE is attempt metadata, not identity: a retry legitimately
    // re-observes a different placement epoch and fencing token, so it must
    // REPLAY. Under the whole-batch byte rule these three cases conflicted,
    // which is precisely the defect RF-RULING-004's stable operation
    // identity removes -- the fields are not in it.
    for (label, mutate) in [
        (
            "placement epoch and fencing token",
            Box::new(|b: &mut MutationBatch| {
                b.placement_epoch = 1;
                b.fencing_token = Some(1);
            }) as Box<dyn Fn(&mut MutationBatch)>,
        ),
        (
            "fencing token",
            Box::new(|b: &mut MutationBatch| b.fencing_token = Some(1)),
        ),
        (
            "created_at_ms",
            Box::new(|b: &mut MutationBatch| b.created_at_ms = 999),
        ),
    ] {
        // Built fresh, so each attempt carries its own nonce -- otherwise
        // the retry is refused as a duplicated attempt before the route
        // fields under test are ever compared.
        let mut changed = sql_batch("complete-replay-identity");
        mutate(&mut changed);
        assert!(
            store
                .as_request()
                .commit_txn_batch(&create_metrics_txn(), &changed, 102)
                .unwrap_or_else(|error| panic!("changing the {label} must replay: {error}"))
                .replayed,
            "changing the {label} must replay, not conflict"
        );
    }

    // The PAYLOAD is identity: a batch whose operations or outbox differ is a
    // different operation under the same key, and conflicts. Each case
    // re-mints the envelope from the changed content, exactly as a producer
    // would compile it -- mutating the body alone would leave an envelope
    // that disagrees with its own batch, which is not a state any producer
    // can reach.
    for (label, mutate) in [
        (
            "outbox",
            Box::new(|b: &mut MutationBatch| {
                b.outbox.push(MutationOutboxIntent {
                    topic: "caller.event".to_string(),
                    key: "another".to_string(),
                    payload: vec![2],
                    headers: Default::default(),
                })
            }) as Box<dyn Fn(&mut MutationBatch)>,
        ),
        (
            "operations",
            Box::new(|b: &mut MutationBatch| {
                b.operations[0].method = medulla_protocol_types::protocol::Method::ApplyMutation {
                    event_type: "sql_catalog_operation".to_string(),
                    query: format!("sha256:{}", "1".repeat(64)),
                    idempotency_key: None,
                }
            }),
        ),
    ] {
        let mut changed = stored.clone();
        mutate(&mut changed);
        remint_sql_envelope(
            &mut changed,
            &format!("principal:sha256:{}", "a".repeat(64)),
        );
        let error = store
            .as_request()
            .commit_txn_batch(&create_metrics_txn(), &changed, 102)
            .unwrap_err();
        assert!(
            error.contains("IDEMPOTENCY_CONFLICT"),
            "changing the {label} must conflict, got: {error}"
        );
    }

    // So is the ACTOR: the caller is inside the stable identity, which is
    // what makes a cross-actor reuse of one key a named conflict instead of
    // an anonymous replay (the M1 review's P1).
    let mut changed = stored.clone();
    remint_sql_envelope(
        &mut changed,
        &format!("principal:sha256:{}", "b".repeat(64)),
    );
    let error = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &changed, 102)
        .unwrap_err();
    assert!(
        error.contains("IDEMPOTENCY_CONFLICT"),
        "changing the actor must conflict, got: {error}"
    );

    // A SQL batch may not carry a graph state descriptor at all: it is
    // rejected by the batch's own validation, before admission.
    let mut changed = stored.clone();
    changed.authoritative_state = Some(
        medulla_protocol_types::mutation_batch::MutationStateDescriptor {
            algorithm: "sha256".to_string(),
            digest: "0".repeat(64),
            source_graph_version: 0,
            target_graph_version: 1,
        },
    );
    remint_sql_envelope(
        &mut changed,
        &format!("principal:sha256:{}", "a".repeat(64)),
    );
    let error = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &changed, 103)
        .unwrap_err();
    assert!(
        error.contains("authoritative graph state source version must equal"),
        "{error}"
    );
}

/// RF-RULING-004/006, the version half: EVERY admitted mutation advances the
/// scope's authoritative version by exactly one -- the caller's statement
/// batches AND the one-shot DDL/DML the store admits as maintenance -- and a
/// batch whose `version_expectation` no longer equals it is STALE_VERSION.
///
/// The retired ledger's counter moved only on a `commit_txn_batch`; the
/// kernel's moves on every ledgered write, which is what makes an
/// un-ledgered owner write impossible to hide.
#[test]
fn every_admitted_sql_mutation_advances_its_scope_version_by_one() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let scope = || store.mutation_version("tenant-a", "graph-a").unwrap();
    assert_eq!(scope(), 0);

    let first = sql_batch("version-1");
    store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &first, 100)
        .unwrap();
    assert_eq!(scope(), 1);

    // A second batch must observe the advanced version.
    let mut stale = sql_batch("version-2");
    assert_eq!(stale.version_expectation, VersionExpectation::Native(0));
    let error = store
        .as_request()
        .commit_txn_batch(&insert_one_metric(), &stale, 101)
        .unwrap_err();
    assert!(error.contains("WRITE_CONFLICT"), "{error}");
    assert_eq!(scope(), 1, "a refused batch advances nothing");

    stale.version_expectation = VersionExpectation::Native(1);
    store
        .as_request()
        .commit_txn_batch(&insert_one_metric(), &stale, 102)
        .unwrap();
    assert_eq!(scope(), 2);

    // The store's OWN bootstrap scope is a different scope, and its
    // maintenance writes advance it, not the caller's.
    let before_bootstrap = store.bootstrap_scope_version_for_test().unwrap();
    store.create_view("v", "SELECT 1", false).unwrap();
    assert_eq!(
        store.bootstrap_scope_version_for_test().unwrap(),
        before_bootstrap + 1,
        "a one-shot DDL is a ledgered maintenance mutation"
    );
    assert_eq!(scope(), 2, "and it does not touch the caller's scope");
}

/// RF-RULING-004/006, the fence half: a batch from a superseded placement
/// epoch or fencing token is refused, and a fresher one is accepted.
#[test]
fn a_superseded_sql_coordinator_is_fenced_out() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let mut fresh = sql_batch("fence-1");
    fresh.placement_epoch = 2;
    fresh.fencing_token = Some(5);
    store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &fresh, 100)
        .unwrap();

    for (label, epoch, token) in [
        ("an older placement epoch", 1u64, Some(9u64)),
        ("an older fencing token at the same epoch", 2, Some(4)),
    ] {
        let mut superseded = sql_batch("fence-stale");
        superseded.placement_epoch = epoch;
        superseded.fencing_token = token;
        superseded.version_expectation = VersionExpectation::Native(1);
        let error = store
            .as_request()
            .commit_txn_batch(&insert_one_metric(), &superseded, 101)
            .unwrap_err();
        assert!(error.contains("STALE_FENCE"), "{label}: {error}");
    }

    let mut newer = sql_batch("fence-2");
    newer.placement_epoch = 3;
    newer.fencing_token = Some(1);
    newer.version_expectation = VersionExpectation::Native(1);
    store
        .as_request()
        .commit_txn_batch(&insert_one_metric(), &newer, 102)
        .unwrap();
}

/// The receipt a SQL commit returns is the kernel's durable one: readable
/// back by scope and batch id, terminal, carrying the affected-row result
/// and exactly the outbox intents the batch declared.
#[test]
fn a_committed_sql_batch_leaves_the_kernel_receipt_and_its_declared_outbox() {
    let (store, _path) = TableStore::open_temp().unwrap();
    store.create_table(&metrics_schema(), false).unwrap();
    let mut batch = sql_batch("receipt");
    batch.version_expectation =
        VersionExpectation::Native(store.mutation_version("tenant-a", "graph-a").unwrap());
    let commit = store
        .as_request()
        .commit_txn_batch(&insert_one_metric(), &batch, 100)
        .unwrap();
    assert!(!commit.replayed);

    let stored = store
        .mutation_batch(&batch.identity, &batch.batch_id)
        .unwrap()
        .expect("the kernel ledger holds the receipt");
    assert_eq!(stored.status, MutationBatchStatus::Committed);
    assert_eq!(stored.batch.batch_id, batch.batch_id);
    let affected: usize = rmp_serde::from_slice(stored.result_msgpack.as_ref().unwrap()).unwrap();
    assert_eq!(affected, 1);

    let outbox = store
        .mutation_outbox(&batch.identity, &batch.batch_id)
        .unwrap();
    assert_eq!(outbox.len(), batch.outbox.len());
    assert_eq!(outbox[0].intent.topic, "engine.projection.rebuild");
    assert_eq!(outbox[0].ordinal, 0);

    // Another scope's reader sees nothing: ledger rows are scope-bounded.
    let other = sql_scope_identity_for_test("tenant-a", "graph-b").unwrap();
    assert!(store
        .mutation_batch(&other, &batch.batch_id)
        .unwrap()
        .is_none());
}

fn insert_one_metric() -> TableTxn {
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Insert {
        table: "metrics".into(),
        col_order: vec!["ts".into(), "name".into(), "value".into()],
        rows: vec![vec![1i64.into(), "cpu".into(), 1.0.into()]],
    });
    txn
}

fn create_metrics_txn() -> TableTxn {
    let mut txn = TableTxn::new();
    txn.push(TxnOp::CreateTable {
        schema: metrics_schema(),
        if_not_exists: false,
    });
    txn
}

#[test]
fn mutation_batch_crash_before_commit_recovers_neither_half() {
    for (point, crash) in [
        (
            SqlMutationCrashpoint::BeforeRows,
            "before SQL mutation rows",
        ),
        (
            SqlMutationCrashpoint::AfterRowsBeforeMetadata,
            "after SQL mutation rows",
        ),
        (
            SqlMutationCrashpoint::BeforeCommit,
            "before SQL mutation commit",
        ),
    ] {
        let (store, path) = TableStore::open_temp().unwrap();
        let batch = sql_batch(&format!("before-{point:?}"));
        let create = create_metrics_txn();
        let crashed = served(|| {
            store.commit_txn_batch_inner_for_test(&create, &batch, 101, Some(point), None)
        });
        assert_eq!(crashed.unwrap_err(), format!("injected crash {crash}"));
        drop(store);
        let reopened = reopen(&path);
        assert!(reopened.get_schema("metrics").unwrap().is_none());
        assert!(reopened
            .mutation_batch(&batch.identity, &batch.batch_id)
            .unwrap()
            .is_none());
        assert!(reopened
            .mutation_outbox(&batch.identity, &batch.batch_id)
            .unwrap()
            .is_empty());
        assert_eq!(reopened.mutation_version("tenant-a", "graph-a").unwrap(), 0);
    }
}

#[test]
fn mutation_batch_write_budgets_leave_no_sql_or_receipt_effects() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let oversized = sql_batch("oversized-result");
    // The result alone fits the shared 64 MiB write budget, while the
    // complete encoded receipt necessarily exceeds the decoder ceiling.
    let result = vec![0; MAX_SQL_STORED_VALUE_BYTES];
    let error = store
        .as_request()
        .commit_txn_batch_result(&create_metrics_txn(), &oversized, result, 101)
        .unwrap_err();
    assert!(error.starts_with("ENGINE_RESOURCE_EXHAUSTED"), "{error}");
    assert!(store.get_schema("metrics").unwrap().is_none());
    assert!(store
        .mutation_batch(&oversized.identity, &oversized.batch_id)
        .unwrap()
        .is_none());
    assert!(store
        .mutation_outbox(&oversized.identity, &oversized.batch_id)
        .unwrap()
        .is_empty());
    assert_eq!(store.mutation_version("tenant-a", "graph-a").unwrap(), 0);

    let mut excessive_collection = sql_batch("excessive-collection");
    excessive_collection.outbox = vec![excessive_collection.outbox[0].clone(); 100_001].into();
    // The envelope covers the outbox, so only its size is wrong.
    remint_sql_envelope(
        &mut excessive_collection,
        &format!("principal:sha256:{}", "a".repeat(64)),
    );
    let error = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &excessive_collection, 102)
        .unwrap_err();
    assert!(error.contains("collection budget"), "{error}");
    assert!(store.get_schema("metrics").unwrap().is_none());
    assert!(store
        .mutation_batch(
            &excessive_collection.identity,
            &excessive_collection.batch_id
        )
        .unwrap()
        .is_none());
    assert_eq!(store.mutation_version("tenant-a", "graph-a").unwrap(), 0);
}

#[test]
fn mutation_batch_after_commit_replays_without_sql_reexecution() {
    let (store, path) = TableStore::open_temp().unwrap();
    let batch = sql_batch("after-commit");
    let create = create_metrics_txn();
    let crash = Some(SqlMutationCrashpoint::AfterCommitBeforeAck);
    let crashed =
        served(|| store.commit_txn_batch_inner_for_test(&create, &batch, 101, crash, None));
    assert_eq!(
        crashed.unwrap_err(),
        "injected crash after SQL mutation commit before ack"
    );
    drop(store);

    let reopened = reopen(&path);
    assert!(reopened.get_schema("metrics").unwrap().is_some());
    assert!(reopened
        .mutation_batch(&batch.identity, &batch.batch_id)
        .unwrap()
        .is_some());
    // ONE row, not two. The retired private ledger synthesized an extra
    // `engine.mutation.committed` intent per operation on top of the batch's
    // declared `outbox`; `MutationKernel` emits exactly the intents the
    // batch declares, which is the one outbox protocol RF-RULING-007 puts in
    // `medulla-transaction`.
    assert_eq!(
        reopened
            .mutation_outbox(&batch.identity, &batch.batch_id)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(reopened.mutation_version("tenant-a", "graph-a").unwrap(), 1);

    // The committed attempt nonce is consumed even when its acknowledgement
    // is lost. An exact retry is refused before owner rows can run.
    let consumed = reopened
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &batch, 102)
        .unwrap_err();
    assert!(consumed.contains("REPLAY_NONCE_CONSUMED"), "{consumed}");

    // Reapplying CREATE TABLE would fail. A fresh-nonce replay therefore
    // proves the durable result was returned without executing twice.
    let mut replay_batch = sql_batch("after-commit");
    replay_batch.version_expectation = VersionExpectation::Native(1);
    let replay = reopened
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &replay_batch, 103)
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(reopened.list_tables().unwrap(), vec!["metrics".to_string()]);
    assert_eq!(
        reopened
            .mutation_outbox(&batch.identity, &batch.batch_id)
            .unwrap()
            .len(),
        1
    );

    // Same key plus a changed operation is not a retry either.
    let mut conflict = sql_batch("after-commit");
    conflict.version_expectation = VersionExpectation::Native(1);
    conflict.operations[0].method = medulla_protocol_types::protocol::Method::ApplyMutation {
        event_type: "sql_catalog_operation".to_string(),
        query: "sha256:1111111111111111111111111111111111111111111111111111111111111111"
            .to_string(),
        idempotency_key: None,
    };
    conflict
        .reseal_envelope(medulla_method_contract::contract::Digest256::from_bytes(
            [0_u8; 32],
        ))
        .unwrap();
    let error = reopened
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &conflict, 104)
        .unwrap_err();
    assert!(error.contains("IDEMPOTENCY_CONFLICT"));
}

/// A source-owning adapter can ask the kernel about replay before opening
/// an external file. Replay consumes the fresh attempt nonce without
/// changing SQL state; Fresh is discarded and the later full commit still
/// re-admits against any writer that won while the source was being read.
#[test]
fn replay_probe_finalizes_nonce_and_fresh_probe_rechecks_commit_races() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let original = sql_batch("source-probe");
    store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &original, 101)
        .unwrap();
    let version = store.mutation_version("tenant-a", "graph-a").unwrap();
    let outbox = store
        .mutation_outbox(&original.identity, &original.batch_id)
        .unwrap();

    let mut retry = sql_batch("source-probe");
    retry.version_expectation = VersionExpectation::Native(version);
    let replay = store
        .probe_txn_batch_replay(&retry, |commit| Ok(commit.clone()))
        .unwrap()
        .expect("stable operation with a fresh nonce replays");
    assert!(replay.replayed);
    assert_eq!(
        store.mutation_version("tenant-a", "graph-a").unwrap(),
        version
    );
    assert_eq!(
        store
            .mutation_outbox(&original.identity, &original.batch_id)
            .unwrap(),
        outbox
    );
    let probe = || store.probe_txn_batch_replay(&retry, |commit| Ok(commit.clone()));
    let consumed = served(probe).unwrap_err();
    assert!(consumed.contains("REPLAY_NONCE_CONSUMED"), "{consumed}");

    let (racing_store, _path) = TableStore::open_temp().unwrap();
    let candidate = sql_batch("source-race");
    let probe = || racing_store.probe_txn_batch_replay(&candidate, |commit| Ok(commit.clone()));
    assert!(served(probe).unwrap().is_none());
    let winner = sql_batch("source-race");
    racing_store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &winner, 102)
        .unwrap();
    let reconciled = racing_store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &candidate, 103)
        .unwrap();
    assert!(reconciled.replayed);
    assert_eq!(racing_store.scan("metrics").unwrap().len(), 0);
    assert_eq!(
        racing_store
            .mutation_version("tenant-a", "graph-a")
            .unwrap(),
        1
    );
}

/// L-RLS-1-adjacent (WS-H, the served SQL context cache): [`TableStore::catalog_fingerprint`]
/// must change on EVERY committed SQL-domain write, regardless of which `(tenant,
/// scope)` pair the write's `MutationBatch` used -- not just the one a caller
/// happens to be asking about. `mutation_version("tenant-a", "graph-a")` alone
/// would miss a commit under a DIFFERENT scope string entirely (the exact shape
/// `src/server/handlers/sqlite_file.rs`'s sqlite-import gateway uses: a fixed
/// cross-graph scope independent of the calling graph) -- proving the fingerprint
/// closes that gap is the whole point of scanning every row instead of one key.
#[test]
fn catalog_fingerprint_changes_on_any_scope_commit_and_is_deterministic() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let empty = store.catalog_fingerprint().unwrap();
    // Determinism: re-reading with no intervening write returns the identical value.
    assert_eq!(store.catalog_fingerprint().unwrap(), empty);

    // A commit under "graph-a" (sql_batch's default scope) changes the fingerprint.
    let batch_a = sql_batch("fp-a");
    store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &batch_a, 101)
        .unwrap();
    let page_a = store.row_snapshot("metrics", None, None).unwrap();
    assert_eq!(page_a.source_epoch, 1);
    assert_ne!(page_a.source_authority_digest, [0; 32]);
    let after_a = store.catalog_fingerprint().unwrap();
    assert_ne!(
        after_a, empty,
        "a committed CREATE TABLE must change the fingerprint"
    );
    assert_eq!(
        store.catalog_fingerprint().unwrap(),
        after_a,
        "re-reading with no intervening write is deterministic"
    );

    // A SECOND commit under a DIFFERENT scope string ("graph-b" -- standing in for
    // the sqlite-import gateway's fixed cross-graph scope, which is never the
    // literal calling graph) must ALSO change the fingerprint: this is the
    // property `mutation_version(tenant, ONE_graph)` cannot offer on its own.
    let mut batch_b = sql_batch("fp-b");
    batch_b.identity = medulla_mutation_types::mutation_scope::MutationScopeIdentity::native(
        medulla_mutation_types::mutation_scope::ScopeTenantId::new("tenant-a").unwrap(),
        DurabilityDomain::SqlCatalog,
        medulla_mutation_types::mutation_scope::LogicalName::new("graph-b").unwrap(),
        medulla_mutation_types::mutation_scope::IncarnationId::new(COMPILED_BATCH_INCARNATION)
            .unwrap(),
    )
    .unwrap();
    // Re-mint the envelope for the new scope: the retry key lives inside it,
    // and so does the scope the identity is bound to, so a batch whose
    // identity moved must carry an envelope that says so.
    remint_sql_envelope(
        &mut batch_b,
        &format!("principal:sha256:{}", "a".repeat(64)),
    );
    let mut txn_b = TableTxn::new();
    txn_b.push(TxnOp::CreateTable {
        schema: TableSchema::new("other_table", vec![col("value", ColumnType::Text, false)]),
        if_not_exists: false,
    });
    store
        .as_request()
        .commit_txn_batch(&txn_b, &batch_b, 102)
        .unwrap();
    let page_b = store.row_snapshot("other_table", None, None).unwrap();
    assert_eq!(
        page_b.source_authority_digest,
        page_a.source_authority_digest
    );
    assert_eq!(page_b.source_epoch, 2);
    let replay = store
        .as_request()
        .commit_txn_batch(&create_metrics_txn(), &sql_batch("fp-a"), 103)
        .unwrap();
    assert!(replay.replayed);
    assert_eq!(
        store
            .row_snapshot("other_table", None, None)
            .unwrap()
            .source_epoch,
        2,
        "a fresh-nonce receipt replay does not advance the source epoch"
    );
    let after_b = store.catalog_fingerprint().unwrap();
    assert_ne!(
        after_b, after_a,
        "a committed write under a DIFFERENT scope string must ALSO change the \
         fingerprint -- a cache keyed on only ONE scope's mutation_version would \
         silently miss this commit"
    );
}

#[test]
fn schema_snapshot_reads_schema_and_revision_from_one_redb_snapshot() {
    let (store, _path) = TableStore::open_temp().unwrap();
    let initial = TableSchema::new(
        "items",
        vec![Column::new("id", ColumnType::Text, false, true)],
    );
    store.create_table(&initial, false).unwrap();
    let rtx = store.read_for_test().unwrap();
    let before = store
        .schema_snapshot_in_for_test(&rtx, "items")
        .unwrap()
        .unwrap();

    let migration = SchemaMigration::for_schema(
        "add-label",
        store.scope_for_test().to_string(),
        0,
        &initial,
        vec![SchemaMigrationOperation::AddColumn {
            column: Column::new("label", ColumnType::Text, true, false),
        }],
        Default::default(),
    )
    .unwrap();
    store.apply_schema_migration(&migration).unwrap();

    let still_before = store
        .schema_snapshot_in_for_test(&rtx, "items")
        .unwrap()
        .unwrap();
    assert_eq!(still_before, before);
    drop(rtx);
    let after = store.schema_snapshot("items").unwrap().unwrap();
    assert_eq!(after.version, 1);
    assert_eq!(after.schema_digest, migration.target_schema_digest);
    assert_ne!(after.schema_digest, before.schema_digest);
}

#[test]
fn schema_snapshot_detects_legacy_version_zero_shape_changes_by_digest() {
    let (store, _path) = TableStore::open_temp().unwrap();
    store
        .create_table(
            &TableSchema::new(
                "items",
                vec![Column::new("id", ColumnType::Text, false, true)],
            ),
            false,
        )
        .unwrap();
    let before = store.schema_snapshot("items").unwrap().unwrap();
    assert_eq!(before.version, 0);

    store.drop_table("items", false).unwrap();
    store
        .create_table(
            &TableSchema::new(
                "items",
                vec![
                    Column::new("id", ColumnType::Text, false, true),
                    Column::new("label", ColumnType::Text, true, false),
                ],
            ),
            false,
        )
        .unwrap();
    let after = store.schema_snapshot("items").unwrap().unwrap();
    assert_eq!(after.version, 0);
    assert_ne!(after.schema_digest, before.schema_digest);
}

fn semantic_rows_schema() -> TableSchema {
    TableSchema::new(
        "semantic_rows",
        vec![
            Column::new("id", ColumnType::BigInt, false, true),
            Column::new("body", ColumnType::Text, true, false),
        ],
    )
}

#[test]
fn row_snapshot_is_atomic_ordered_and_cursor_bounded() {
    let (store, _path) = TableStore::open_temp().unwrap();
    store.create_table(&semantic_rows_schema(), false).unwrap();
    let rows: Vec<Vec<Value>> = (0..258)
        .map(|id| vec![Value::from(id), Value::from(format!("body-{id}"))])
        .collect();
    store
        .insert_rows(
            "semantic_rows",
            &["id".to_string(), "body".to_string()],
            &rows,
        )
        .unwrap();

    let rtx = store.read_for_test().unwrap();
    let first = store
        .row_snapshot_in_for_test(&rtx, "semantic_rows", None, None)
        .unwrap();
    assert_eq!(first.rows.len(), ROW_SNAPSHOT_MAX_RECORDS);
    assert_eq!(first.rows.first().unwrap().row_id, 0);
    assert_eq!(first.rows.last().unwrap().row_id, 255);
    assert_eq!(first.next_cursor, Some(255));
    assert!(first.encoded_bytes <= ROW_SNAPSHOT_MAX_SCAN_BYTES);
    assert!(first.scanned_bytes <= ROW_SNAPSHOT_MAX_SCAN_BYTES);

    store
        .insert_rows(
            "semantic_rows",
            &["id".to_string(), "body".to_string()],
            &[vec![Value::from(258), Value::from("later")]],
        )
        .unwrap();
    let same_read = store
        .row_snapshot_in_for_test(&rtx, "semantic_rows", Some(255), None)
        .unwrap();
    assert_eq!(
        same_read
            .rows
            .iter()
            .map(|row| row.row_id)
            .collect::<Vec<_>>(),
        vec![256, 257]
    );
    assert_eq!(same_read.next_cursor, None);
    drop(rtx);

    let next_read = store
        .row_snapshot("semantic_rows", Some(255), None)
        .unwrap();
    assert_eq!(
        next_read
            .rows
            .iter()
            .map(|row| row.row_id)
            .collect::<Vec<_>>(),
        vec![256, 257, 258]
    );
    assert_eq!(next_read.next_cursor, None);
    assert!(store
        .row_snapshot("semantic_rows", Some(u64::MAX), None)
        .unwrap()
        .rows
        .is_empty());
}

#[test]
fn row_snapshot_visibility_precedes_output_byte_accounting() {
    let (store, _path) = TableStore::open_temp().unwrap();
    store
        .create_table(
            &TableSchema::new(
                "semantic_rows",
                vec![
                    Column::new("id", ColumnType::BigInt, false, true),
                    Column::new("body", ColumnType::Text, true, false),
                    Column::new("owner", ColumnType::Text, false, false),
                ],
            ),
            false,
        )
        .unwrap();
    store
        .insert_rows(
            "semantic_rows",
            &["id".to_string(), "body".to_string(), "owner".to_string()],
            &[
                vec![
                    Value::from(1),
                    Value::from("x".repeat(4 * 1024 * 1024)),
                    Value::from("other"),
                ],
                vec![
                    Value::from(2),
                    Value::from("y".repeat(5 * 1024 * 1024)),
                    Value::from("alice"),
                ],
            ],
        )
        .unwrap();
    let visible = medulla_result_types::row_predicate::RowPredicate::Cmp {
        col: "owner".to_string(),
        op: medulla_result_types::row_predicate::CmpOp::Eq,
        value: Value::from("alice"),
    };
    let page = store
        .row_snapshot("semantic_rows", None, Some(&visible))
        .unwrap();
    assert_eq!(page.rows.len(), 1);
    assert_eq!(page.rows[0].cells[0], Cell::Int(2));
    assert!(page.encoded_bytes < page.scanned_bytes);
    assert!(page.scanned_bytes <= ROW_SNAPSHOT_MAX_SCAN_BYTES);
    assert_eq!(page.next_cursor, None);
}

/// Every statement, import and copy into the store of a tenant is a transaction, and none gives a
/// table or a view the name of a relation of the engine.
// spec: MEDULLA-TYPED-PACKS-R106.17
#[test]
fn no_transaction_takes_the_name_of_a_relation_of_the_engine() {
    use medulla_tables::system_relation::{
        CATALOG_RELATION_NAMES, GRAPH_RELATION_NAMES, READ_ONLY_RELATION_NAMES,
    };
    let (store, _path) = TableStore::open_temp().unwrap();
    let mut txn = create_metrics_txn();
    store.commit_txn(&txn).unwrap();
    let names = [
        GRAPH_RELATION_NAMES,
        READ_ONLY_RELATION_NAMES,
        CATALOG_RELATION_NAMES,
        &["__identity__users"],
    ];
    for name in names.iter().flat_map(|names| names.iter()) {
        let mut schema = metrics_schema();
        schema.name = name.to_ascii_uppercase();
        for op in [
            TxnOp::CreateTable {
                schema: schema.clone(),
                if_not_exists: true,
            },
            TxnOp::RenameTable {
                table: "metrics".into(),
                new_name: name.to_string(),
            },
            TxnOp::CreateView {
                name: name.to_string(),
                select_sql: "SELECT 1".into(),
                or_replace: true,
            },
        ] {
            txn = TableTxn::new();
            txn.push(op);
            let refused = store.commit_txn(&txn).unwrap_err();
            assert!(refused.contains("reserved table"), "{name}: {refused}");
        }
        // A table that stands there anyway can be renamed or dropped.
        for gone in [
            TxnOp::RenameTable {
                table: schema.name.clone(),
                new_name: format!("was_{name}"),
            },
            TxnOp::DropTable {
                name: schema.name.clone(),
                if_exists: false,
            },
        ] {
            store.create_table(&schema, false).unwrap();
            txn = TableTxn::new();
            txn.push(gone);
            store.commit_txn(&txn).unwrap();
            assert!(store.get_schema(&schema.name).unwrap().is_none());
        }
    }
}
