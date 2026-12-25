//! End-to-end tests for arbitrary user-defined relational tables (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside):
//! the FULL path a `psql`/ORM client drives — `classify` the statement, route DDL/DML
//! to the redb [`TableStore`], then read back through DataFusion via
//! `exec_sql_typed_with_tables`, including a JOIN between a user table and the graph
//! `nodes` table (the unified-engine payoff) and an `INSERT … SELECT`.
//!
//! These mirror exactly what `src/server/pgwire/mod.rs` wires for the wire protocol,
//! but exercised in-process so the increment is provably usable without a socket.

#![cfg(feature = "sql")]

use crate::as_request::AsRequest as _;
use medulla_graph_core::graph::{GraphCore, GraphView};
use medulla_sql::sql::exec_sql_typed_with_tables;
use medulla_sql_lang::{
    sql::classify::classify, sql::classify::AlterTableAction, sql::classify::StatementKind,
    sql::typed_result::PgColType, sql::typed_result::TypedQueryResult,
};
use medulla_table_store::tables::TableStore;
use medulla_tables::{schema::Cell, schema::Column, schema::ColumnType, schema::TableSchema};
// CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001/NE-002 — table-level constraints + the new scalar types are
// reachable via the fully-qualified `tables::schema` path (not yet added to the
// crate's top-level re-export list in `tables/mod.rs`, a file this track does not
// own — see the final report's "files touched outside the owned list" note).
use medulla_sql_lang::sql::pgq::parse_property_graph_ddl;
use medulla_table_catalog::PropertyGraphStatement;
use medulla_tables::schema::ArrayElemType;
use medulla_tables::schema::RefAction;
use medulla_tables::schema::TableConstraint;
use serde_json::{json, Value};

/// Resolve a `classify::ColumnDef` (raw type spelling) into a store `Column`.
fn to_store_column(c: &medulla_sql_lang::sql::classify::ColumnDef) -> Column {
    Column {
        name: c.name.clone(),
        ty: ColumnType::parse(&c.type_name).expect("known column type"),
        nullable: c.nullable,
        primary_key: c.primary_key,
        unique: c.unique,
        serial: c.serial,
        default: c.default.clone(),
        check: c.check.clone(),
    }
}

/// Drive ONE statement through the same classify → route path the pgwire shim uses.
/// Read statements return their typed result; writes/DDL return `None`.
fn run(store: &TableStore, view: &GraphView, sql: &str) -> Option<TypedQueryResult> {
    let kind = classify(sql).expect("classify");
    if matches!(kind, StatementKind::Read) {
        return Some(exec_sql_typed_with_tables(view, store, sql).expect("select"));
    }
    apply_write_statement(store, view, kind);
    None
}

/// `run`'s DDL + row-write dispatch, split out (extract-method) so every
/// function stays within the per-function complexity cap. Same routing, same
/// order, as `run`'s single match used to do inline.
fn apply_write_statement(store: &TableStore, view: &GraphView, kind: StatementKind) {
    if apply_ddl_statement(store, &kind) {
        return;
    }
    apply_row_write_statement(store, view, kind);
}

/// The DDL statement kinds `run` supports: table/view/function/index
/// definitions. Returns `false` (and does nothing) for a `kind` it doesn't own,
/// so [`apply_write_statement`] falls through to [`apply_row_write_statement`].
fn apply_ddl_statement(store: &TableStore, kind: &StatementKind) -> bool {
    match kind {
        StatementKind::CreateTable(plan) => {
            let schema = TableSchema::new(
                plan.name.clone(),
                plan.columns.iter().map(to_store_column).collect(),
            )
            .with_constraints(plan.constraints.clone());
            store.create_table(&schema, plan.if_not_exists).unwrap();
        }
        StatementKind::DropTable(plan) => {
            store.drop_table(&plan.name, plan.if_exists).unwrap();
        }
        // CONCEPT:MEDULLA-KG.query.register-user-tables-alongside ADD COLUMN + CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog the rest — mirror the facade.
        StatementKind::AlterTable(plan) => apply_alter_table(store, &plan.name, &plan.action),
        // CONCEPT:MEDULLA-KG.query.route-create-view-create — route CREATE VIEW / CREATE FUNCTION to the store so the
        // system-catalog tests can assert views (relkind='v') and functions (pg_proc)
        // are reflected. Mirrors the pgwire shim's routing.
        StatementKind::CreateView(plan) => {
            store
                .create_view(&plan.name, &plan.select_sql, plan.or_replace)
                .unwrap();
        }
        StatementKind::CreateFunction(plan) => {
            store.create_function(&plan.func, plan.or_replace).unwrap();
        }
        // CONCEPT:MEDULLA-KG.query.real-ann-top-k/MEDULLA-313 — route `CREATE INDEX … USING hnsw|ivfflat` to the
        // durable ANN index catalog so a matching `ORDER BY col <-> $1 LIMIT k` pushes
        // down to a real medulla-ann index. Mirrors the pgwire shim's routing.
        StatementKind::CreateAnnIndex(plan) => {
            store.put_ann_index(plan).unwrap();
        }
        _ => return false,
    }
    true
}

/// The row-write statement kinds `run` supports: INSERT/UPDATE/DELETE against a
/// user table. Panics on any other `kind` — `run` already routed `Read` and
/// [`apply_ddl_statement`] away, so reaching here with anything else is a bug
/// in this test helper, not a case to silently ignore.
fn apply_row_write_statement(store: &TableStore, view: &GraphView, kind: StatementKind) {
    match kind {
        StatementKind::InsertTable(ins) => {
            store
                .insert_rows(&ins.table, &ins.columns, &ins.rows)
                .unwrap();
        }
        StatementKind::InsertSelect(ins) => {
            // Run the SELECT through DataFusion (graph + user tables), then insert.
            let res = exec_sql_typed_with_tables(view, store, &ins.select_sql).expect("subselect");
            store
                .insert_rows(&ins.table, &ins.columns, &res.rows)
                .unwrap();
        }
        StatementKind::UpdateTable(upd) => {
            store
                .update_where(&upd.table, &upd.set, &upd.selector.pred)
                .unwrap();
        }
        StatementKind::DeleteTable(del) => {
            store.delete_where(&del.table, &del.selector.pred).unwrap();
        }
        other => panic!("unexpected statement kind for user-table test: {other:?}"),
    }
}

/// [`apply_ddl_statement`]'s `AlterTable` action dispatch, extracted
/// (extract-method) — same order, same store calls as before.
fn apply_alter_table(store: &TableStore, table: &str, action: &AlterTableAction) {
    use AlterTableAction as A;
    match action {
        A::AddColumn(col) => store.add_column(table, to_store_column(col)).unwrap(),
        A::DropColumn { column, if_exists } => {
            store.drop_column(table, column, *if_exists).unwrap()
        }
        A::RenameColumn { from, to } => store.rename_column(table, from, to).unwrap(),
        A::RenameTable { new_name } => store.rename_table(table, new_name).unwrap(),
        A::AlterColumnType { column, new_type } => store
            .alter_column_type(table, column, ColumnType::parse(new_type).unwrap())
            .unwrap(),
        A::DropConstraint {
            constraint,
            if_exists,
        } => store
            .drop_constraint(table, constraint, *if_exists)
            .unwrap(),
        // MEDULLA-DURABLE-KERNEL-R035.2: the SQL path pg_restore replays; the same
        // validated store API the store-level tests call directly.
        A::AddConstraint(constraint) => store.add_constraint(table, constraint.clone()).unwrap(),
    }
}

// ── NE-001/NE-002: SQL-text helpers that return `Result` instead of `.unwrap()`ing ──
// (`run` above panics on a store error, which is exactly right for the existing
// happy-path tests but unusable for asserting a REJECTED statement — a missing-parent
// FOREIGN KEY, a duplicate composite PRIMARY KEY, a CHECK violation, a blocked
// referential-action DELETE/UPDATE, …).

/// `CREATE TABLE` through the SAME classify → store path as `run`'s own branch, but
/// returning the store's `Result` (CONCEPT:MEDULLA-KG.query.table-schema-constraints/NE-001).
fn create_via_sql(store: &TableStore, sql: &str) -> Result<bool, String> {
    let StatementKind::CreateTable(plan) = classify(sql).expect("classify") else {
        panic!("expected CreateTable");
    };
    let schema = TableSchema::new(
        plan.name.clone(),
        plan.columns.iter().map(to_store_column).collect(),
    )
    .with_constraints(plan.constraints.clone());
    store.create_table(&schema, plan.if_not_exists)
}

/// `DELETE FROM ... WHERE ...` through classify → store, returning the `Result`.
fn delete_via_sql(store: &TableStore, sql: &str) -> Result<Vec<Vec<Cell>>, String> {
    let StatementKind::DeleteTable(del) = classify(sql).expect("classify") else {
        panic!("expected DeleteTable");
    };
    store.delete_where_returning(&del.table, &del.selector.pred)
}

/// `UPDATE ... SET ... WHERE ...` through classify → store, returning the `Result`.
fn update_via_sql(store: &TableStore, sql: &str) -> Result<Vec<Vec<Cell>>, String> {
    let StatementKind::UpdateTable(upd) = classify(sql).expect("classify") else {
        panic!("expected UpdateTable");
    };
    store.update_where_returning(&upd.table, &upd.set, &upd.selector.pred)
}

/// A graph with two `:Stock` nodes carrying a `symbol` property, for the JOIN test.
fn graph_with_stocks() -> GraphView {
    let core = GraphCore::new();
    for (id, symbol) in [("n1", "AAPL"), ("n2", "MSFT")] {
        core.add_node(
            id.into(),
            rmp_serde::to_vec_named(&json!({"symbol": symbol, "kind": "Stock"})).unwrap(),
        );
    }
    core.analysis_snapshot()
}

#[test]
fn create_insert_select_typed_columns_roundtrip() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();

    run(
        &store,
        &view,
        "CREATE TABLE prices (ts TIMESTAMP NOT NULL, symbol TEXT NOT NULL, \
         price DOUBLE, volume BIGINT, raw BYTEA, labels JSON, ok BOOLEAN)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (ts, symbol, price, volume, raw, labels, ok) VALUES \
         (1700000000000000, 'AAPL', 192.5, 1000000, 'abc', '[1,2,3]', true), \
         (1700000000000001, 'MSFT', 401.2, 2000000, 'xyz', '[4,5,6]', false)",
    );

    let res = run(
        &store,
        &view,
        "SELECT ts, symbol, price, volume, ok FROM prices ORDER BY symbol",
    )
    .unwrap();
    assert_eq!(res.rows.len(), 2);
    // Column order + typed round-trip.
    assert_eq!(res.columns[0].name, "ts");
    assert_eq!(res.rows[0][1], Value::String("AAPL".into()));
    assert_eq!(res.rows[0][2], json!(192.5));
    assert_eq!(res.rows[0][3], json!(1000000));
    assert_eq!(res.rows[0][4], Value::Bool(true));
    assert_eq!(res.rows[1][1], Value::String("MSFT".into()));
    // Timestamp round-trips as i64 micros.
    assert_eq!(res.rows[0][0], json!(1700000000000000i64));
}

#[test]
fn join_user_table_with_graph_nodes() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price) VALUES ('AAPL', 192.5), ('MSFT', 401.2)",
    );

    // The unified-engine query: JOIN a user table to the graph projection in ONE plan.
    let res = run(
        &store,
        &view,
        "SELECT n.id, p.price FROM nodes n JOIN prices p ON n.symbol = p.symbol \
         ORDER BY n.id",
    )
    .unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0][0], Value::String("n1".into())); // AAPL
    assert_eq!(res.rows[0][1], json!(192.5));
    assert_eq!(res.rows[1][0], Value::String("n2".into())); // MSFT
    assert_eq!(res.rows[1][1], json!(401.2));
}

#[test]
fn update_delete_alter_full_dml() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price) VALUES ('AAPL', 1.0), ('MSFT', 2.0), ('AAPL', 3.0)",
    );

    // UPDATE … WHERE.
    run(
        &store,
        &view,
        "UPDATE prices SET price = 9.9 WHERE symbol = 'AAPL'",
    );
    let res = run(
        &store,
        &view,
        "SELECT price FROM prices WHERE symbol = 'AAPL'",
    )
    .unwrap();
    assert_eq!(res.rows.len(), 2);
    assert!(res.rows.iter().all(|r| r[0] == json!(9.9)));

    // DELETE … WHERE.
    run(&store, &view, "DELETE FROM prices WHERE symbol = 'MSFT'");
    let res = run(&store, &view, "SELECT COUNT(*) AS c FROM prices").unwrap();
    assert_eq!(res.rows[0][0], json!(2));

    // ALTER TABLE ADD COLUMN — old rows read NULL.
    run(&store, &view, "ALTER TABLE prices ADD COLUMN currency TEXT");
    let res = run(&store, &view, "SELECT currency FROM prices").unwrap();
    assert_eq!(res.rows.len(), 2);
    assert!(res.rows.iter().all(|r| r[0] == Value::Null));
}

#[test]
fn insert_select_from_join() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price) VALUES ('AAPL', 192.5), ('MSFT', 401.2)",
    );
    // A second table populated by INSERT … SELECT over a user-table ↔ graph JOIN.
    run(
        &store,
        &view,
        "CREATE TABLE enriched (node TEXT, price DOUBLE)",
    );
    run(
        &store,
        &view,
        "INSERT INTO enriched (node, price) SELECT n.id, p.price \
         FROM nodes n JOIN prices p ON n.symbol = p.symbol",
    );
    let res = run(
        &store,
        &view,
        "SELECT node, price FROM enriched ORDER BY node",
    )
    .unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0][0], Value::String("n1".into()));
    assert_eq!(res.rows[1][1], json!(401.2));
}

#[test]
fn drop_table_then_select_errors() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a INT)");
    run(&store, &view, "INSERT INTO t (a) VALUES (1), (2)");
    run(&store, &view, "DROP TABLE t");
    // After DROP the table is gone — a SELECT against it fails to plan.
    assert!(classify("SELECT a FROM t").is_ok());
    assert!(exec_sql_typed_with_tables(&view, &store, "SELECT a FROM t").is_err());
    // And the catalog no longer knows it.
    assert!(store.get_schema("t").unwrap().is_none());
}

#[test]
fn create_table_cannot_shadow_graph_tables() {
    assert!(classify("CREATE TABLE nodes (id TEXT)").is_err());
    assert!(classify("CREATE TABLE edges (src TEXT)").is_err());
}

#[test]
fn create_view_over_nodes_and_select_through_it() {
    // CONCEPT:MEDULLA-KG.query.create-drop-view — a view over the graph `nodes` table registers as a read-only
    // relation, and a SELECT through it (even joined to a user table) resolves.
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();

    // CREATE VIEW stocks AS SELECT id, symbol FROM nodes.
    let StatementKind::CreateView(plan) =
        classify("CREATE VIEW stocks AS SELECT id, symbol FROM nodes").expect("classify")
    else {
        panic!("expected CreateView");
    };
    store
        .create_view(&plan.name, &plan.select_sql, plan.or_replace)
        .unwrap();

    // SELECT through the view.
    let res =
        exec_sql_typed_with_tables(&view, &store, "SELECT id, symbol FROM stocks ORDER BY id")
            .expect("select through view");
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0][0], Value::String("n1".into()));
    assert_eq!(res.rows[0][1], Value::String("AAPL".into()));

    // A view can be JOINed and filtered like any relation.
    let res2 =
        exec_sql_typed_with_tables(&view, &store, "SELECT symbol FROM stocks WHERE id = 'n2'")
            .expect("filtered view select");
    assert_eq!(res2.rows.len(), 1);
    assert_eq!(res2.rows[0][0], Value::String("MSFT".into()));

    // DROP VIEW removes it — a subsequent SELECT no longer resolves.
    store.drop_view("stocks", false).unwrap();
    assert!(exec_sql_typed_with_tables(&view, &store, "SELECT id FROM stocks").is_err());
}

/// A direct store-level proof that EVERY supported column type round-trips its cell
/// value (the scan returns the exact `Cell` that was coerced in).
#[test]
fn every_column_type_roundtrips() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let schema = TableSchema::new(
        "typed",
        vec![
            Column::new("i", ColumnType::Int, true, false),
            Column::new("b", ColumnType::BigInt, true, false),
            Column::new("f", ColumnType::Double, true, false),
            Column::new("t", ColumnType::Text, true, false),
            Column::new("o", ColumnType::Bool, true, false),
            Column::new("ts", ColumnType::Timestamp, true, false),
            Column::new("by", ColumnType::Bytes, true, false),
            Column::new("j", ColumnType::Json, true, false),
        ],
    );
    store.create_table(&schema, false).unwrap();
    let cols: Vec<String> = schema.columns().iter().map(|c| c.name.clone()).collect();
    store
        .insert_rows(
            "typed",
            &cols,
            &[vec![
                json!(7),
                json!(9_000_000_000i64),
                json!(1.5),
                json!("hello"),
                json!(true),
                json!(1700000000000000i64),
                json!("AB"),
                json!({"k": [1, 2]}),
            ]],
        )
        .unwrap();
    let rows = store.scan("typed").unwrap();
    assert_eq!(rows[0][0], Cell::Int(7));
    assert_eq!(rows[0][1], Cell::Int(9_000_000_000));
    assert_eq!(rows[0][2], Cell::Float(1.5));
    assert_eq!(rows[0][3], Cell::Text("hello".into()));
    assert_eq!(rows[0][4], Cell::Bool(true));
    assert_eq!(rows[0][5], Cell::Timestamp(1700000000000000));
    assert_eq!(rows[0][6], Cell::Bytes(b"AB".to_vec()));
    assert_eq!(rows[0][7], Cell::Json(json!({"k": [1, 2]})));
}

// ── pgvector vector type + distance operators (CONCEPT:MEDULLA-KG.query.pgvector-binary-wire) ───────────────

/// Create a `vector(3)` table with three orthonormal embeddings, then exercise the
/// `<->` (L2) and `<=>` (cosine) nearest-neighbour path end-to-end: `classify` (a
/// Read), operator desugaring to the `vector_*` UDFs, and brute-force evaluation over
/// the stored `List<Float32>` column. Also confirms the vector round-trips back to the
/// client as a JSON array of numbers.
#[test]
fn vector_column_distance_nearest_neighbour() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();

    run(&store, &view, "CREATE TABLE vecs (id INT, emb vector(3))");
    run(
        &store,
        &view,
        "INSERT INTO vecs (id, emb) VALUES \
         (1, '[1,0,0]'), (2, '[0,1,0]'), (3, '[0,0,1]')",
    );

    // The stored vector round-trips as a JSON array of numbers.
    let got = run(&store, &view, "SELECT emb FROM vecs WHERE id = 1").unwrap();
    assert_eq!(got.rows.len(), 1);
    assert_eq!(got.rows[0][0], json!([1.0, 0.0, 0.0]));

    // L2 nearest: a query near [1,0,0] ranks id 1 first, then 2, then 3.
    let l2 = run(
        &store,
        &view,
        "SELECT id FROM vecs ORDER BY emb <-> '[0.9, 0.1, 0]' LIMIT 2",
    )
    .unwrap();
    assert_eq!(l2.rows.len(), 2);
    assert_eq!(l2.rows[0][0], json!(1));
    assert_eq!(l2.rows[1][0], json!(2));

    // Cosine nearest (`<=>`): the same query is most similar to id 1.
    let cos = run(
        &store,
        &view,
        "SELECT id FROM vecs ORDER BY emb <=> '[0.9, 0.1, 0]' LIMIT 1",
    )
    .unwrap();
    assert_eq!(cos.rows.len(), 1);
    assert_eq!(cos.rows[0][0], json!(1));

    // The distance is projectable and computes the expected L2 to a matching vector.
    let d = run(
        &store,
        &view,
        "SELECT emb <-> '[1,0,0]' AS dist FROM vecs WHERE id = 1",
    )
    .unwrap();
    assert_eq!(d.rows[0][0], json!(0.0));
}

// ── pgvector real ANN top-k pushdown (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top) ────────────────────────

/// Seed a `vecs (id INT, emb vector(4))` table with `n` distinct deterministic
/// embeddings — the shared fixture for the MEDULLA-313 pushdown-vs-brute-force tests.
fn seed_vecs(store: &TableStore, view: &GraphView, n: usize) {
    run(store, view, "CREATE TABLE vecs (id INT, emb vector(4))");
    for i in 0..n {
        let v: Vec<f32> = (0..4)
            .map(|j| ((i * 5 + j * 2) % 13) as f32 + (i as f32) * 0.01)
            .collect();
        let lit = format!("[{},{},{},{}]", v[0], v[1], v[2], v[3]);
        run(
            store,
            view,
            &format!("INSERT INTO vecs (id, emb) VALUES ({i}, '{lit}')"),
        );
    }
}

/// The nearest ids the MEDULLA-115 brute-force `vector_l2()` scan returns for `query`,
/// LIMIT `k` — the ground-truth reference. Computed on a FRESH store with NO ANN index
/// registered, so the exec path takes the full-scan fallback.
fn brute_nearest_ids(query: &str, k: usize, n: usize, op: &str) -> Vec<Value> {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    seed_vecs(&store, &view, n);
    let sql = format!("SELECT id FROM vecs ORDER BY emb {op} '{query}' LIMIT {k}");
    run(&store, &view, &sql)
        .unwrap()
        .rows
        .into_iter()
        .map(|r| r[0].clone())
        .collect()
}

/// With a `hnsw` index registered, `ORDER BY emb <-> $q LIMIT k` pushes down to a real
/// medulla-ann HNSW index and returns the TRUE nearest-k — bit-identical to the brute-force
/// reference (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top).
#[test]
fn eg313_hnsw_pushdown_matches_brute_force_l2() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    let n = 12;
    seed_vecs(&store, &view, n);
    run(
        &store,
        &view,
        "CREATE INDEX ON vecs USING hnsw (emb vector_l2_ops)",
    );
    // RF-019: the maintenance worker's pass, so the reads below take the maintained
    // generation rather than the bounded exact path.
    store
        .refresh_ann_generations(medulla_table_store::tables::AnnRefreshPolicy::Immediate)
        .unwrap();
    assert_eq!(store.list_ann_indexes().unwrap().len(), 1);

    let q = "[6.2, 1.1, 8.3, 3.0]";
    for k in [1usize, 3, 5] {
        let pushed = run(
            &store,
            &view,
            &format!("SELECT id FROM vecs ORDER BY emb <-> '{q}' LIMIT {k}"),
        )
        .unwrap();
        let want = brute_nearest_ids(q, k, n, "<->");
        let got: Vec<Value> = pushed.rows.into_iter().map(|r| r[0].clone()).collect();
        assert_eq!(
            got, want,
            "MEDULLA-313 hnsw pushdown top-{k} must equal brute force"
        );
        let receipt = store.ann_authority().recent_receipts().pop().unwrap();
        assert!(matches!(
            receipt.path,
            medulla_table_store::tables::AnnServingPath::MaintainedIndex { .. }
        ));
    }
}

/// With an `ivfflat` index the pushdown consults a real medulla-ann IVF-PQ index; the true
/// nearest-k (after exact rerank) still equals the brute-force reference (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top).
#[test]
fn eg313_ivfflat_pushdown_matches_brute_force_l2() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    let n = 16;
    seed_vecs(&store, &view, n);
    run(
        &store,
        &view,
        "CREATE INDEX ON vecs USING ivfflat (emb vector_l2_ops)",
    );
    // RF-019: the maintenance worker's pass, so the reads below take the maintained
    // generation rather than the bounded exact path.
    store
        .refresh_ann_generations(medulla_table_store::tables::AnnRefreshPolicy::Immediate)
        .unwrap();

    let q = "[3.0, 9.0, 2.5, 7.0]";
    for k in [1usize, 4] {
        let pushed = run(
            &store,
            &view,
            &format!("SELECT id FROM vecs ORDER BY emb <-> '{q}' LIMIT {k}"),
        )
        .unwrap();
        let want = brute_nearest_ids(q, k, n, "<->");
        let got: Vec<Value> = pushed.rows.into_iter().map(|r| r[0].clone()).collect();
        assert_eq!(
            got, want,
            "MEDULLA-313 ivfflat pushdown top-{k} must equal brute force"
        );
        let receipt = store.ann_authority().recent_receipts().pop().unwrap();
        assert!(matches!(
            receipt.path,
            medulla_table_store::tables::AnnServingPath::MaintainedIndex { .. }
        ));
    }
}

/// A `vector_cosine_ops` (`<=>`) index pushes the cosine nearest-neighbour query down;
/// the result equals the cosine brute-force reference (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top).
#[test]
fn eg313_cosine_pushdown_matches_brute_force() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    let n = 12;
    seed_vecs(&store, &view, n);
    run(
        &store,
        &view,
        "CREATE INDEX ON vecs USING hnsw (emb vector_cosine_ops)",
    );

    let q = "[5.0, 4.0, 6.0, 2.0]";
    let pushed = run(
        &store,
        &view,
        &format!("SELECT id FROM vecs ORDER BY emb <=> '{q}' LIMIT 3"),
    )
    .unwrap();
    let want = brute_nearest_ids(q, 3, n, "<=>");
    let got: Vec<Value> = pushed.rows.into_iter().map(|r| r[0].clone()).collect();
    assert_eq!(
        got, want,
        "MEDULLA-313 cosine pushdown top-3 must equal brute force"
    );
}

/// No registered index ⇒ the exec path keeps the MEDULLA-115 brute-force fallback and still
/// returns the correct nearest-k (CONCEPT:MEDULLA-KG.query.real-pgvector-ann-top). A cosine `<=>` query with only an L2
/// index registered ALSO falls back (metric not covered), still correct.
#[test]
fn eg313_no_matching_index_falls_back_to_brute_force() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    let n = 10;
    seed_vecs(&store, &view, n);

    let q = "[7.0, 2.0, 5.0, 8.0]";
    // No index at all → fallback.
    assert!(store.list_ann_indexes().unwrap().is_empty());
    let no_index = run(
        &store,
        &view,
        &format!("SELECT id FROM vecs ORDER BY emb <-> '{q}' LIMIT 3"),
    )
    .unwrap();
    let want = brute_nearest_ids(q, 3, n, "<->");
    let got: Vec<Value> = no_index.rows.into_iter().map(|r| r[0].clone()).collect();
    assert_eq!(
        got, want,
        "MEDULLA-313 no-index must fall back to brute force"
    );

    // Register an L2-only index, then issue a COSINE query — metric not covered ⇒
    // fallback, still correct against the cosine brute-force reference.
    run(
        &store,
        &view,
        "CREATE INDEX ON vecs USING hnsw (emb vector_l2_ops)",
    );
    let cos = run(
        &store,
        &view,
        &format!("SELECT id FROM vecs ORDER BY emb <=> '{q}' LIMIT 3"),
    )
    .unwrap();
    let want_cos = brute_nearest_ids(q, 3, n, "<=>");
    let got_cos: Vec<Value> = cos.rows.into_iter().map(|r| r[0].clone()).collect();
    assert_eq!(
        got_cos, want_cos,
        "MEDULLA-313 uncovered metric must fall back to brute force"
    );
}

/// A `vector(n)` column rejects an embedding whose dimension disagrees with `n`.
#[test]
fn vector_dimension_mismatch_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE v2 (id INT, emb vector(3))");
    // classify accepts the literal INSERT; the store's typed coerce rejects the width.
    let StatementKind::InsertTable(ins) =
        classify("INSERT INTO v2 (id, emb) VALUES (1, '[1,2]')").expect("classify")
    else {
        panic!("expected InsertTable");
    };
    let err = store.insert_rows(&ins.table, &ins.columns, &ins.rows);
    assert!(
        err.is_err(),
        "a 2-d vector into a vector(3) column must be rejected"
    );
}

// ── Postgres system catalogs (CONCEPT:MEDULLA-KG.query.route-create-view-create) ────────────────────────────────
// A real psql/ORM introspects pg_catalog + information_schema over the live schema.
// These build a table + view + function, then assert the synthesized system views
// reflect them with the right relkind/types over the SAME exec path.

/// Set up a store+graph with a user table `prices`, a view `cheap` over it, and a SQL
/// function `add_two` — the three relation/routine kinds the catalogs must reflect.
fn catalog_fixture() -> (TableStore, GraphView) {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE, volume BIGINT, ok BOOLEAN)",
    );
    run(
        &store,
        &view,
        "CREATE VIEW cheap AS SELECT symbol, price FROM prices WHERE price < 300",
    );
    run(
        &store,
        &view,
        "CREATE FUNCTION add_two(a int, b int) RETURNS int AS $$ SELECT a + b $$ LANGUAGE sql",
    );
    (store, view)
}

/// Extend the existing catalog fixture with one admitted SQL/PGQ graph. The
/// graph is created through the durable TableStore API so the information_schema
/// projection exercises the same Phase 1 record path as a served DDL.
fn property_graph_catalog_fixture() -> (TableStore, GraphView) {
    let (store, view) = catalog_fixture();
    store
        .create_table(
            &TableSchema::new(
                "assets",
                vec![
                    Column::new("asset_id", ColumnType::Text, false, true),
                    Column::new("symbol", ColumnType::Text, true, false),
                ],
            ),
            false,
        )
        .unwrap();
    store
        .create_table(
            &TableSchema::new(
                "links",
                vec![
                    Column::new("link_id", ColumnType::Text, false, true),
                    Column::new("source_id", ColumnType::Text, true, false),
                    Column::new("target_id", ColumnType::Text, true, false),
                    Column::new("weight", ColumnType::Double, true, false),
                ],
            ),
            false,
        )
        .unwrap();

    let tenant = store.index_scope().to_string();
    let definition = match parse_property_graph_ddl(
        "CREATE PROPERTY GRAPH portfolio \
         VERTEX TABLES (assets KEY (asset_id) LABEL asset PROPERTIES (symbol)) \
         EDGE TABLES (links KEY (link_id) \
           SOURCE KEY (source_id) REFERENCES assets (asset_id) \
           DESTINATION KEY (target_id) REFERENCES assets (asset_id) \
           LABEL connects PROPERTIES (weight))",
        &tenant,
    )
    .unwrap()
    {
        PropertyGraphStatement::Create(definition) => definition,
        _ => panic!("expected CREATE PROPERTY GRAPH"),
    };
    store
        .create_property_graph(&tenant, &definition, "epistemic")
        .unwrap();
    (store, view)
}

#[test]
fn information_schema_property_graph_views_are_empty_without_admitted_graphs() {
    let (store, view) = catalog_fixture();
    let graphs = run(
        &store,
        &view,
        "SELECT * FROM information_schema.property_graphs",
    )
    .unwrap();
    let elements = run(
        &store,
        &view,
        "SELECT * FROM information_schema.pg_element_tables",
    )
    .unwrap();
    assert!(graphs.rows.is_empty());
    assert!(elements.rows.is_empty());
}

#[test]
fn information_schema_property_graph_views_reflect_admitted_elements() {
    let (store, view) = property_graph_catalog_fixture();
    let graphs = run(
        &store,
        &view,
        "SELECT * FROM information_schema.property_graphs",
    )
    .unwrap();
    assert_eq!(
        graphs
            .columns
            .iter()
            .map(|column| (column.name.clone(), column.ty))
            .collect::<Vec<_>>(),
        vec![
            ("property_graph_catalog".to_string(), PgColType::Text),
            ("property_graph_schema".to_string(), PgColType::Text),
            ("property_graph_name".to_string(), PgColType::Text),
        ]
    );
    assert_eq!(
        graphs.rows,
        vec![vec![json!(""), json!("public"), json!("portfolio"),]]
    );

    let elements = run(
        &store,
        &view,
        "SELECT * FROM information_schema.pg_element_tables \
         ORDER BY element_table_kind, element_table_name",
    )
    .unwrap();
    assert_eq!(
        elements
            .columns
            .iter()
            .map(|column| (column.name.clone(), column.ty))
            .collect::<Vec<_>>(),
        vec![
            ("property_graph_catalog".to_string(), PgColType::Text),
            ("property_graph_schema".to_string(), PgColType::Text),
            ("property_graph_name".to_string(), PgColType::Text),
            ("element_table_catalog".to_string(), PgColType::Text),
            ("element_table_schema".to_string(), PgColType::Text),
            ("element_table_name".to_string(), PgColType::Text),
            ("element_table_kind".to_string(), PgColType::Text),
        ]
    );
    assert_eq!(
        elements.rows,
        vec![
            vec![
                json!(""),
                json!("public"),
                json!("portfolio"),
                json!(""),
                json!("public"),
                json!("links"),
                json!("EDGE"),
            ],
            vec![
                json!(""),
                json!("public"),
                json!("portfolio"),
                json!(""),
                json!("public"),
                json!("assets"),
                json!("VERTEX"),
            ],
        ]
    );
}

/// `pg_catalog.pg_class` JOIN `pg_namespace` lists tables (`relkind='r'`) AND the view
/// (`relkind='v'`) under `public` — the ORM bootstrap "list relations" probe (MEDULLA-103).
#[test]
fn pg_class_lists_tables_and_views_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT c.relname, c.relkind FROM pg_catalog.pg_class c \
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         WHERE n.nspname = 'public' ORDER BY c.relname",
    )
    .unwrap();
    let got: Vec<(String, String)> = r
        .rows
        .iter()
        .map(|row| {
            (
                row[0].as_str().unwrap().to_string(),
                row[1].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert!(
        got.contains(&("nodes".to_string(), "r".to_string())),
        "{got:?}"
    );
    assert!(
        got.contains(&("edges".to_string(), "r".to_string())),
        "{got:?}"
    );
    assert!(
        got.contains(&("prices".to_string(), "r".to_string())),
        "{got:?}"
    );
    assert!(
        got.contains(&("cheap".to_string(), "v".to_string())),
        "view must be relkind='v': {got:?}"
    );
}

/// `information_schema.columns` lists a table's columns with their SQL `data_type` — the
/// query SQLAlchemy `reflect()` issues to learn a table's shape (MEDULLA-103).
#[test]
fn information_schema_columns_lists_table_columns_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT column_name, data_type FROM information_schema.columns \
         WHERE table_name = 'prices' ORDER BY ordinal_position",
    )
    .unwrap();
    let got: Vec<(String, String)> = r
        .rows
        .iter()
        .map(|row| {
            (
                row[0].as_str().unwrap().to_string(),
                row[1].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("symbol".to_string(), "text".to_string()),
            ("price".to_string(), "double precision".to_string()),
            ("volume".to_string(), "bigint".to_string()),
            ("ok".to_string(), "boolean".to_string()),
        ]
    );
}

/// `information_schema.tables` lists both the base tables and the view with the correct
/// `table_type` (MEDULLA-103).
#[test]
fn information_schema_tables_lists_tables_and_views_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT table_name, table_type FROM information_schema.tables \
         WHERE table_name IN ('prices','cheap') ORDER BY table_name",
    )
    .unwrap();
    let got: Vec<(String, String)> = r
        .rows
        .iter()
        .map(|row| {
            (
                row[0].as_str().unwrap().to_string(),
                row[1].as_str().unwrap().to_string(),
            )
        })
        .collect();
    assert_eq!(
        got,
        vec![
            ("cheap".to_string(), "VIEW".to_string()),
            ("prices".to_string(), "BASE TABLE".to_string()),
        ]
    );
}

/// The view's own columns are reflected in `information_schema.columns` too — read back
/// from the registered view provider (MEDULLA-103).
#[test]
fn information_schema_reflects_view_columns_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT column_name FROM information_schema.columns \
         WHERE table_name = 'cheap' ORDER BY ordinal_position",
    )
    .unwrap();
    let cols: Vec<String> = r
        .rows
        .iter()
        .map(|row| row[0].as_str().unwrap().to_string())
        .collect();
    assert_eq!(cols, vec!["symbol".to_string(), "price".to_string()]);
}

/// `pg_catalog.pg_proc` and `information_schema.routines` reflect the MEDULLA-118 SQL
/// function (MEDULLA-103).
#[test]
fn pg_proc_and_routines_reflect_function_eg103() {
    let (store, view) = catalog_fixture();
    let p = run(
        &store,
        &view,
        "SELECT proname, pronargs FROM pg_catalog.pg_proc WHERE proname = 'add_two'",
    )
    .unwrap();
    assert_eq!(p.rows.len(), 1, "add_two must appear in pg_proc");
    assert_eq!(p.rows[0][0], Value::String("add_two".into()));
    assert_eq!(p.rows[0][1], json!(2));

    let r = run(
        &store,
        &view,
        "SELECT routine_name, routine_type FROM information_schema.routines \
         WHERE routine_name = 'add_two'",
    )
    .unwrap();
    assert_eq!(r.rows.len(), 1);
    assert_eq!(r.rows[0][1], Value::String("FUNCTION".into()));
}

/// The catalog scalar functions resolve — BOTH bare and `pg_catalog.`-qualified (as psql
/// `\d` emits): `format_type`, `pg_table_is_visible`, `current_schema` (MEDULLA-103).
#[test]
fn catalog_functions_qualified_and_bare_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT pg_catalog.format_type(20, -1) AS t, \
                pg_catalog.pg_table_is_visible(16384) AS vis, \
                current_schema() AS sch",
    )
    .unwrap();
    assert_eq!(r.rows[0][0], Value::String("int8".into()));
    assert_eq!(r.rows[0][1], Value::Bool(true));
    assert_eq!(r.rows[0][2], Value::String("public".into()));
}

/// A psql `\d`-style query — JOIN `pg_class`/`pg_namespace`, filtered by
/// `pg_catalog.pg_table_is_visible(c.oid)` and `pg_catalog.format_type` in the select —
/// returns the live relations, exercising qualified table refs AND qualified function
/// calls together (MEDULLA-103).
#[test]
fn psql_backslash_d_style_query_eg103() {
    let (store, view) = catalog_fixture();
    let r = run(
        &store,
        &view,
        "SELECT c.relname, c.relkind \
         FROM pg_catalog.pg_class c \
         JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
         WHERE c.relkind IN ('r','v') \
           AND n.nspname = 'public' \
           AND pg_catalog.pg_table_is_visible(c.oid) \
         ORDER BY c.relname",
    )
    .unwrap();
    let names: Vec<String> = r
        .rows
        .iter()
        .map(|row| row[0].as_str().unwrap().to_string())
        .collect();
    for must in ["cheap", "edges", "nodes", "prices"] {
        assert!(
            names.contains(&must.to_string()),
            "missing {must}: {names:?}"
        );
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — ALTER TABLE beyond ADD COLUMN (DROP/RENAME COLUMN, RENAME TABLE,
// ALTER COLUMN TYPE with per-row coercion, DROP CONSTRAINT). Each exercises the full
// classify → route → redb store path and reads back through DataFusion.
// ─────────────────────────────────────────────────────────────────────────────

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — DROP COLUMN removes it from the schema AND drops its cell from
/// every stored row; the surviving columns keep their values.
#[test]
fn eg310_drop_column_removes_schema_and_cells() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE, note TEXT)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price, note) VALUES ('AAPL', 1.5, 'x'), ('MSFT', 2.5, 'y')",
    );

    run(&store, &view, "ALTER TABLE prices DROP COLUMN price");

    // Schema no longer has the column.
    let schema = store.get_schema("prices").unwrap().unwrap();
    assert!(schema.column("price").is_none());
    assert_eq!(schema.columns().len(), 2);
    // Stored rows were migrated: each cell for the dropped column is gone.
    for row in store.scan("prices").unwrap() {
        assert_eq!(row.len(), 2);
    }
    // Surviving columns still read their original values.
    let res = run(
        &store,
        &view,
        "SELECT symbol, note FROM prices ORDER BY symbol",
    )
    .unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0][0], json!("AAPL"));
    assert_eq!(res.rows[0][1], json!("x"));
    // Selecting the dropped column no longer plans.
    assert!(exec_sql_typed_with_tables(&view, &store, "SELECT price FROM prices").is_err());
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — RENAME COLUMN keeps every stored value (rows are positional); the
/// old name disappears and the new name projects the same data.
#[test]
fn eg310_rename_column_preserves_values() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price DOUBLE)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price) VALUES ('AAPL', 9.9)",
    );

    run(
        &store,
        &view,
        "ALTER TABLE prices RENAME COLUMN price TO amount",
    );

    let schema = store.get_schema("prices").unwrap().unwrap();
    assert!(schema.column("price").is_none());
    assert!(schema.column("amount").is_some());
    let res = run(&store, &view, "SELECT amount FROM prices").unwrap();
    assert_eq!(res.rows[0][0], json!(9.9));
    assert!(exec_sql_typed_with_tables(&view, &store, "SELECT price FROM prices").is_err());
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — RENAME TABLE moves the catalog entry, the sequence, and every stored
/// row; the old name is gone and SERIAL ids continue (never reused).
#[test]
fn eg310_rename_table_moves_rows() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (id SERIAL PRIMARY KEY, symbol TEXT)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol) VALUES ('AAPL'), ('MSFT')",
    );

    run(&store, &view, "ALTER TABLE prices RENAME TO quotes");

    assert!(store.get_schema("prices").unwrap().is_none());
    assert!(store.get_schema("quotes").unwrap().is_some());
    let res = run(&store, &view, "SELECT id, symbol FROM quotes ORDER BY id").unwrap();
    assert_eq!(res.rows.len(), 2);
    assert_eq!(res.rows[0][0], json!(1));
    assert_eq!(res.rows[1][1], json!("MSFT"));
    // Old name no longer plans.
    assert!(exec_sql_typed_with_tables(&view, &store, "SELECT id FROM prices").is_err());
    // SERIAL sequence carried forward — a new row gets id 3, not 1.
    run(&store, &view, "INSERT INTO quotes (symbol) VALUES ('GOOG')");
    let res = run(&store, &view, "SELECT id FROM quotes ORDER BY id").unwrap();
    assert_eq!(res.rows.last().unwrap()[0], json!(3));
}

/// Flatten an `EXPLAIN` `TypedQueryResult` into one text blob for substring
/// assertions (its rows are `(plan_type, plan)` string pairs).
fn explain_text(r: &TypedQueryResult) -> String {
    r.rows
        .iter()
        .flat_map(|row| {
            row.iter()
                .map(|c| c.as_str().unwrap_or_default().to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// `EXPLAIN` must show the user-table PK point-get pushdown (P10/W1.7-B acceptance
/// criterion) — the SAME `partial_filters=`/`unsupported_filters=` EXPLAIN signal
/// `explain_shows_edges_src_pushdown_and_rel_fallback` (medulla-query's own
/// `joins_udfs.rs`) verifies for `edges`, here for a `UserTableProvider`-backed
/// user table: an equality on the `SERIAL` PK is `Inexact` (pushed to the redb
/// point-get), so it shows under `partial_filters=`.
#[test]
fn explain_shows_user_table_serial_pk_pushdown() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (id SERIAL PRIMARY KEY, symbol TEXT)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol) VALUES ('AAPL'), ('MSFT')",
    );

    let r = exec_sql_typed_with_tables(
        &view,
        &store,
        "EXPLAIN SELECT symbol FROM prices WHERE id = 1",
    )
    .expect("explain");
    let text = explain_text(&r);
    assert!(
        text.contains("partial_filters=[prices.id"),
        "EXPLAIN must show the SERIAL PK equality pushed down as a partial \
         (Inexact) filter, not left unsupported/absent:\n{text}"
    );
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — ALTER COLUMN TYPE migrates every stored cell best-effort: numeric
/// text → bigint, int → double, and int → text all coerce correctly.
#[test]
fn eg310_alter_column_type_coerces_rows() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a TEXT, b INT, c INT)");
    run(
        &store,
        &view,
        "INSERT INTO t (a, b, c) VALUES ('42', 5, 7), ('100', 9, 11)",
    );

    // numeric text → bigint
    run(&store, &view, "ALTER TABLE t ALTER COLUMN a TYPE BIGINT");
    // int → double
    run(
        &store,
        &view,
        "ALTER TABLE t ALTER COLUMN b TYPE DOUBLE PRECISION",
    );
    // int → text
    run(&store, &view, "ALTER TABLE t ALTER COLUMN c TYPE TEXT");

    assert_eq!(
        store
            .get_schema("t")
            .unwrap()
            .unwrap()
            .column("a")
            .unwrap()
            .ty,
        ColumnType::BigInt
    );
    let res = run(&store, &view, "SELECT a, b, c FROM t ORDER BY a").unwrap();
    assert_eq!(res.rows[0][0], json!(42)); // '42' -> 42 (int)
    assert_eq!(res.rows[0][1], json!(5.0)); // 5 -> 5.0 (double)
    assert_eq!(res.rows[0][2], json!("7")); // 7 -> "7" (text)
    assert_eq!(res.rows[1][0], json!(100));
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — ALTER COLUMN TYPE rejects an incompatible value and rolls back the
/// WHOLE change: the schema type and every stored cell are left untouched.
#[test]
fn eg310_alter_column_type_rejects_incompatible() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a TEXT)");
    run(&store, &view, "INSERT INTO t (a) VALUES ('abc')");

    let err = store.alter_column_type("t", "a", ColumnType::Int);
    assert!(err.is_err(), "expected rejection coercing 'abc' -> int");

    // Rolled back: column still TEXT and the value is intact.
    assert_eq!(
        store
            .get_schema("t")
            .unwrap()
            .unwrap()
            .column("a")
            .unwrap()
            .ty,
        ColumnType::Text
    );
    let res = run(&store, &view, "SELECT a FROM t").unwrap();
    assert_eq!(res.rows[0][0], json!("abc"));
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — every ALTER rejects a nonexistent column/table; `IF EXISTS` turns the
/// DROP COLUMN into a harmless no-op.
#[test]
fn eg310_reject_nonexistent() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a INT)");

    assert!(store.drop_column("t", "nope", false).is_err());
    assert!(store.drop_column("t", "nope", true).is_ok()); // IF EXISTS no-op
    assert!(store.rename_column("t", "nope", "x").is_err());
    assert!(store.rename_column("nope", "a", "x").is_err()); // missing table
    assert!(store
        .alter_column_type("t", "nope", ColumnType::Text)
        .is_err());
    assert!(store.rename_table("nope", "x").is_err()); // missing source
                                                       // Dropping the only column is refused.
    assert!(store.drop_column("t", "a", false).is_err());
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — RENAME TABLE onto an existing name, and RENAME COLUMN onto an
/// existing column name, are both rejected (no clobber).
#[test]
fn eg310_reject_collisions() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE a (x INT, y INT)");
    run(&store, &view, "CREATE TABLE b (z INT)");

    assert!(store.rename_table("a", "b").is_err()); // target exists
    assert!(store.rename_column("a", "x", "y").is_err()); // target column exists
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — DROP CONSTRAINT clears a UNIQUE/PK constraint (matched by Postgres's
/// synthesized name), after which a previously-rejected duplicate insert succeeds.
#[test]
fn eg310_drop_constraint_relaxes_uniqueness() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE u (id INT PRIMARY KEY, email TEXT)",
    );
    run(&store, &view, "INSERT INTO u (id, email) VALUES (1, 'a@x')");
    // Duplicate PK rejected while the constraint stands.
    assert!(store
        .insert_rows(
            "u",
            &["id".into(), "email".into()],
            &[vec![json!(1), json!("b@x")]]
        )
        .is_err());

    // Drop the PK constraint (synthesized name `u_pkey`), then the dup id inserts.
    run(&store, &view, "ALTER TABLE u DROP CONSTRAINT u_pkey");
    run(&store, &view, "INSERT INTO u (id, email) VALUES (1, 'b@x')");
    let res = run(&store, &view, "SELECT COUNT(*) AS c FROM u WHERE id = 1").unwrap();
    assert_eq!(res.rows[0][0], json!(2));

    // A nonexistent constraint is rejected unless IF EXISTS.
    assert!(store.drop_constraint("u", "u_nope", false).is_err());
    assert!(store.drop_constraint("u", "u_nope", true).is_ok());
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — every ALTER persists across a store reopen (redb durability): the
/// migrated schema and rows survive dropping and re-opening the database file.
#[test]
fn eg310_persists_across_reopen() {
    let (store, path) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE prices (symbol TEXT, price INT, note TEXT)",
    );
    run(
        &store,
        &view,
        "INSERT INTO prices (symbol, price, note) VALUES ('AAPL', 42, 'x')",
    );
    run(&store, &view, "ALTER TABLE prices DROP COLUMN note");
    run(
        &store,
        &view,
        "ALTER TABLE prices RENAME COLUMN price TO amount",
    );
    run(
        &store,
        &view,
        "ALTER TABLE prices ALTER COLUMN amount TYPE TEXT",
    );
    run(&store, &view, "ALTER TABLE prices RENAME TO quotes");

    // Reopen the SAME redb file (drop every handle first).
    drop(store);
    let store = TableStore::open(
        &path,
        medulla_table_store::tables::store::dev_scope_grant::dev_verifier(),
        medulla_table_store::tables::store::dev_scope_grant::DEV_PRINCIPAL,
        medulla_table_store::tables::store::dev_scope_grant::DEV_PROOF,
    )
    .unwrap();

    assert!(store.get_schema("prices").unwrap().is_none());
    let schema = store.get_schema("quotes").unwrap().unwrap();
    assert!(schema.column("note").is_none());
    assert_eq!(schema.column("amount").unwrap().ty, ColumnType::Text);
    let res = run(&store, &view, "SELECT symbol, amount FROM quotes").unwrap();
    assert_eq!(res.rows[0][0], json!("AAPL"));
    assert_eq!(res.rows[0][1], json!("42")); // int -> text migration survived
}

/// CONCEPT:MEDULLA-KG.query.rename-table-moves-catalog — a multi-statement `BEGIN … ALTER … COMMIT` applies the ALTER in the
/// SAME redb write txn; an incompatible ALTER COLUMN TYPE aborts and rolls back the LOT.
#[test]
fn eg310_multi_statement_txn_atomic() {
    use medulla_table_catalog::{TableTxn, TxnOp};
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a TEXT, b INT)");
    run(&store, &view, "INSERT INTO t (a, b) VALUES ('abc', 1)");

    // A txn whose second op (ALTER a -> INT over 'abc') is incompatible must roll back
    // the FIRST op (ADD COLUMN c) too.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::AddColumn {
        table: "t".into(),
        column: Column::new("c", ColumnType::Int, true, false),
    });
    txn.push(TxnOp::AlterColumnType {
        table: "t".into(),
        column: "a".into(),
        new_type: ColumnType::Int,
    });
    assert!(store.commit_txn(&txn).is_err());

    // Nothing applied: no `c` column, `a` still TEXT.
    let schema = store.get_schema("t").unwrap().unwrap();
    assert!(schema.column("c").is_none());
    assert_eq!(schema.column("a").unwrap().ty, ColumnType::Text);

    // A well-typed txn commits both ops atomically.
    let mut txn = TableTxn::new();
    txn.push(TxnOp::AddColumn {
        table: "t".into(),
        column: Column::new("c", ColumnType::Int, true, false),
    });
    txn.push(TxnOp::RenameColumn {
        table: "t".into(),
        from: "b".into(),
        to: "qty".into(),
    });
    store.commit_txn(&txn).unwrap();
    let schema = store.get_schema("t").unwrap().unwrap();
    assert!(schema.column("c").is_some());
    assert!(schema.column("qty").is_some());
}

// ── NE-001: table-level constraints ────────────────────────────────────────────────

#[test]
fn composite_primary_key_accept_and_duplicate_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE order_items (order_id INT, product_id INT, qty INT, \
         PRIMARY KEY (order_id, product_id))",
    );
    run(
        &store,
        &view,
        "INSERT INTO order_items (order_id, product_id, qty) VALUES (1, 1, 5)",
    );
    // Same (order_id, product_id) pair, different qty ⇒ still a PK duplicate.
    let err = store
        .insert_rows(
            "order_items",
            &["order_id".into(), "product_id".into(), "qty".into()],
            &[vec![json!(1), json!(1), json!(9)]],
        )
        .unwrap_err();
    assert!(err.contains("unique"), "{err}");
    // A different product_id is a distinct composite key ⇒ fine.
    store
        .insert_rows(
            "order_items",
            &["order_id".into(), "product_id".into(), "qty".into()],
            &[vec![json!(1), json!(2), json!(9)]],
        )
        .unwrap();
    assert_eq!(store.scan("order_items").unwrap().len(), 2);
    // A table-level PRIMARY KEY implies NOT NULL on every participating column.
    let schema = store.get_schema("order_items").unwrap().unwrap();
    assert!(!schema.column("order_id").unwrap().nullable);
    assert!(!schema.column("product_id").unwrap().nullable);
}

#[test]
fn multi_column_unique_accept_and_violation() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE seats (show_id INT, seat_no INT, holder TEXT, \
         UNIQUE (show_id, seat_no))",
    );
    run(
        &store,
        &view,
        "INSERT INTO seats (show_id, seat_no, holder) VALUES (1, 10, 'alice')",
    );
    let err = store
        .insert_rows(
            "seats",
            &["show_id".into(), "seat_no".into(), "holder".into()],
            &[vec![json!(1), json!(10), json!("bob")]],
        )
        .unwrap_err();
    assert!(err.contains("unique"), "{err}");
    // Same seat_no but a different show_id ⇒ a distinct composite key ⇒ fine.
    store
        .insert_rows(
            "seats",
            &["show_id".into(), "seat_no".into(), "holder".into()],
            &[vec![json!(2), json!(10), json!("bob")]],
        )
        .unwrap();
    assert_eq!(store.scan("seats").unwrap().len(), 2);
}

#[test]
fn foreign_key_creation_against_missing_parent_table_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let err = create_via_sql(
        &store,
        "CREATE TABLE orders (id INT, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id))",
    )
    .unwrap_err();
    assert!(err.contains("does not exist"), "{err}");
    assert!(
        store.get_schema("orders").unwrap().is_none(),
        "not left half-created"
    );
}

#[test]
fn foreign_key_creation_against_non_unique_referenced_column_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    // `code` has no PK/UNIQUE, so REFERENCES customers(code) is ambiguous.
    run(
        &store,
        &view,
        "CREATE TABLE customers (id INT PRIMARY KEY, code TEXT)",
    );
    let err = create_via_sql(
        &store,
        "CREATE TABLE orders (id INT, customer_code TEXT, \
         FOREIGN KEY (customer_code) REFERENCES customers(code))",
    )
    .unwrap_err();
    assert!(err.contains("PRIMARY KEY or UNIQUE"), "{err}");
}

#[test]
fn foreign_key_child_insert_with_no_parent_row_rejected() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE customers (id INT PRIMARY KEY, name TEXT)",
    );
    create_via_sql(
        &store,
        "CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id))",
    )
    .unwrap();
    let err = store
        .insert_rows(
            "orders",
            &["id".into(), "customer_id".into()],
            &[vec![json!(1), json!(99)]],
        )
        .unwrap_err();
    assert!(err.contains("foreign key"), "{err}");
    // A NULL FK column is exempt (MATCH SIMPLE — Postgres's default).
    store
        .insert_rows(
            "orders",
            &["id".into(), "customer_id".into()],
            &[vec![json!(2), Value::Null]],
        )
        .unwrap();
    // Once the parent row exists, the same child value is accepted.
    run(
        &store,
        &view,
        "INSERT INTO customers (id, name) VALUES (99, 'Ann')",
    );
    store
        .insert_rows(
            "orders",
            &["id".into(), "customer_id".into()],
            &[vec![json!(3), json!(99)]],
        )
        .unwrap();
    // THREE inserts were attempted; the first was deliberately rejected as an
    // orphan, so TWO rows are stored. The prior `3` counted the rejected row --
    // i.e. it would have passed only if FK enforcement had silently let the
    // orphan through, which is the exact defect this test exists to catch.
    assert_eq!(store.scan("orders").unwrap().len(), 2);
}

/// `ON DELETE RESTRICT` (and the same-behaving `NO ACTION` default) blocks a parent
/// DELETE while a referencing child row exists, but not otherwise.
#[test]
fn foreign_key_on_delete_restrict_blocks_parent_delete_while_referenced() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE customers (id INT PRIMARY KEY)");
    create_via_sql(
        &store,
        "CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id) ON DELETE RESTRICT)",
    )
    .unwrap();
    run(&store, &view, "INSERT INTO customers (id) VALUES (1), (2)");
    run(
        &store,
        &view,
        "INSERT INTO orders (id, customer_id) VALUES (10, 1)",
    );
    let err = delete_via_sql(&store, "DELETE FROM customers WHERE id = 1").unwrap_err();
    assert!(err.contains("foreign key"), "{err}");
    assert_eq!(
        store.scan("customers").unwrap().len(),
        2,
        "rolled back, nothing removed"
    );
    // Customer 2 has no referencing orders ⇒ deletes fine.
    delete_via_sql(&store, "DELETE FROM customers WHERE id = 2").unwrap();
    assert_eq!(store.scan("customers").unwrap().len(), 1);
}

#[test]
fn foreign_key_on_delete_cascade_removes_children() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE customers (id INT PRIMARY KEY)");
    create_via_sql(
        &store,
        "CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id) ON DELETE CASCADE)",
    )
    .unwrap();
    run(&store, &view, "INSERT INTO customers (id) VALUES (1), (2)");
    run(
        &store,
        &view,
        "INSERT INTO orders (id, customer_id) VALUES (10, 1), (11, 1), (12, 2)",
    );
    delete_via_sql(&store, "DELETE FROM customers WHERE id = 1").unwrap();
    assert_eq!(
        store.scan("customers").unwrap().len(),
        1,
        "only customer 1 removed"
    );
    let remaining = store.scan("orders").unwrap();
    assert_eq!(
        remaining.len(),
        1,
        "orders 10 and 11 cascaded away, 12 untouched"
    );
}

#[test]
fn foreign_key_on_delete_set_null_nulls_children() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE customers (id INT PRIMARY KEY)");
    create_via_sql(
        &store,
        "CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id) ON DELETE SET NULL)",
    )
    .unwrap();
    run(&store, &view, "INSERT INTO customers (id) VALUES (1)");
    run(
        &store,
        &view,
        "INSERT INTO orders (id, customer_id) VALUES (10, 1)",
    );
    delete_via_sql(&store, "DELETE FROM customers WHERE id = 1").unwrap();
    let rows = store.scan("orders").unwrap();
    assert_eq!(rows.len(), 1, "the order row itself survives SET NULL");
    let schema = store.get_schema("orders").unwrap().unwrap();
    let ci = schema.column_index("customer_id").unwrap();
    assert_eq!(rows[0][ci], Cell::Null);
}

#[test]
fn foreign_key_on_update_cascade_propagates_new_key() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE customers (id INT PRIMARY KEY)");
    create_via_sql(
        &store,
        "CREATE TABLE orders (id INT PRIMARY KEY, customer_id INT, \
         FOREIGN KEY (customer_id) REFERENCES customers(id) ON UPDATE CASCADE)",
    )
    .unwrap();
    run(&store, &view, "INSERT INTO customers (id) VALUES (1)");
    run(
        &store,
        &view,
        "INSERT INTO orders (id, customer_id) VALUES (10, 1)",
    );
    update_via_sql(&store, "UPDATE customers SET id = 2 WHERE id = 1").unwrap();
    let rows = store.scan("orders").unwrap();
    let schema = store.get_schema("orders").unwrap().unwrap();
    let ci = schema.column_index("customer_id").unwrap();
    assert_eq!(
        rows[0][ci],
        Cell::Int(2),
        "child FK value followed the parent's new key"
    );
}

#[test]
fn self_referencing_foreign_key_cascade_delete() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    create_via_sql(
        &store,
        "CREATE TABLE tree_nodes (id INT PRIMARY KEY, parent_id INT, \
         FOREIGN KEY (parent_id) REFERENCES tree_nodes(id) ON DELETE CASCADE)",
    )
    .unwrap();
    run(
        &store,
        &view,
        "INSERT INTO tree_nodes (id, parent_id) VALUES (1, NULL), (2, 1), (3, 2)",
    );
    delete_via_sql(&store, "DELETE FROM tree_nodes WHERE id = 1").unwrap();
    assert_eq!(
        store.scan("tree_nodes").unwrap().len(),
        0,
        "cascade removed the whole chain, not just the root"
    );
}

/// A cyclic FOREIGN KEY across two tables (A → B and B → A, both ON DELETE CASCADE,
/// the second added via `ADD CONSTRAINT` since a cycle cannot exist in a single
/// CREATE TABLE) must terminate — the `visited` guard in
/// `enforce_fk_on_parent_change_in` is what makes this provably non-infinite rather
/// than merely "didn't happen to hang in this run".
#[test]
fn cyclic_foreign_key_across_two_tables_does_not_deadlock_or_infinitely_recurse() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    create_via_sql(&store, "CREATE TABLE tbl_b (id INT PRIMARY KEY, a_id INT)").unwrap();
    create_via_sql(
        &store,
        "CREATE TABLE tbl_a (id INT PRIMARY KEY, b_id INT, \
         FOREIGN KEY (b_id) REFERENCES tbl_b(id) ON DELETE CASCADE)",
    )
    .unwrap();
    store
        .add_constraint(
            "tbl_b",
            TableConstraint::ForeignKey {
                name: None,
                columns: vec!["a_id".into()],
                ref_table: "tbl_a".into(),
                ref_columns: vec!["id".into()],
                on_delete: RefAction::Cascade,
                on_update: RefAction::NoAction,
                deferrable: false,
                initially_deferred: false,
            },
        )
        .unwrap();

    run(
        &store,
        &view,
        "INSERT INTO tbl_a (id, b_id) VALUES (1, NULL)",
    );
    run(&store, &view, "INSERT INTO tbl_b (id, a_id) VALUES (1, 1)");
    update_via_sql(&store, "UPDATE tbl_a SET b_id = 1 WHERE id = 1").unwrap();

    // This call must RETURN (not hang) and leave both rows removed exactly once.
    delete_via_sql(&store, "DELETE FROM tbl_a WHERE id = 1").unwrap();
    assert_eq!(store.scan("tbl_a").unwrap().len(), 0);
    assert_eq!(store.scan("tbl_b").unwrap().len(), 0);
}

#[test]
fn compound_check_constraint_accept_and_violation() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE t (lo INT, hi INT, status TEXT, \
         CHECK (lo <= hi AND status IN ('a', 'b')))",
    );
    run(
        &store,
        &view,
        "INSERT INTO t (lo, hi, status) VALUES (1, 2, 'a')",
    );
    let err = store
        .insert_rows(
            "t",
            &["lo".into(), "hi".into(), "status".into()],
            &[vec![json!(5), json!(2), json!("a")]],
        )
        .unwrap_err();
    assert!(err.contains("check constraint"), "{err}");
    let err2 = store
        .insert_rows(
            "t",
            &["lo".into(), "hi".into(), "status".into()],
            &[vec![json!(1), json!(2), json!("z")]],
        )
        .unwrap_err();
    assert!(err2.contains("check constraint"), "{err2}");
    assert_eq!(
        store.scan("t").unwrap().len(),
        1,
        "both violations rolled back"
    );
}

#[test]
fn add_constraint_rejects_data_that_already_violates_it() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE t (a INT, b INT)");
    run(&store, &view, "INSERT INTO t (a, b) VALUES (1, 1), (1, 1)");
    let err = store
        .add_constraint(
            "t",
            TableConstraint::Unique {
                name: None,
                columns: vec!["a".into(), "b".into()],
            },
        )
        .unwrap_err();
    assert!(err.contains("unique"), "{err}");
    // The constraint was NOT persisted after the rejection.
    let schema = store.get_schema("t").unwrap().unwrap();
    assert!(schema.constraints().is_empty());
}

// spec: MEDULLA-DURABLE-KERNEL-R035.2
#[test]
fn alter_table_add_constraint_sql_path_lands_a_validated_pk() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(&store, &view, "CREATE TABLE pk_t (id INT, label TEXT)");
    run(
        &store,
        &view,
        "INSERT INTO pk_t (id, label) VALUES (1, 'a'), (2, 'b')",
    );
    // The SQL path pg_restore replays: `ALTER TABLE … ADD CONSTRAINT … PRIMARY KEY (…)`.
    run(
        &store,
        &view,
        "ALTER TABLE pk_t ADD CONSTRAINT pk_t_pkey PRIMARY KEY (id)",
    );
    let schema = store.get_schema("pk_t").unwrap().unwrap();
    assert!(
        schema.constraints().iter().any(|c| matches!(
            c,
            TableConstraint::PrimaryKey { columns, .. }
                if columns.len() == 1 && columns[0] == "id"
        )),
        "the PRIMARY KEY constraint landed: {:?}",
        schema.constraints()
    );
    // A second PRIMARY KEY is refused by the SAME validation CREATE TABLE runs, and
    // the rejected add leaves the schema untouched.
    assert!(
        store
            .add_constraint(
                "pk_t",
                TableConstraint::PrimaryKey {
                    name: Some("pk_t_pkey2".into()),
                    columns: vec!["id".into()],
                },
            )
            .is_err(),
        "a second PRIMARY KEY must be refused"
    );
    let schema = store.get_schema("pk_t").unwrap().unwrap();
    assert_eq!(
        schema
            .constraints()
            .iter()
            .filter(|c| matches!(c, TableConstraint::PrimaryKey { .. }))
            .count(),
        1,
        "the refused add left exactly one PRIMARY KEY"
    );
    // `NOT VALID` is refused at classification: the engine always validates.
    let err = classify("ALTER TABLE pk_t ADD CONSTRAINT pk_u UNIQUE (id) NOT VALID")
        .expect_err("NOT VALID must refuse");
    assert!(err.contains("NOT VALID"), "{err}");
}

// ── NE-002: column-type completeness ───────────────────────────────────────────────

#[test]
fn ne002_column_types_round_trip_through_insert_select_arrow() {
    let (store, _p) = TableStore::open_temp().unwrap();
    let view = graph_with_stocks();
    run(
        &store,
        &view,
        "CREATE TABLE typed (id UUID, amount NUMERIC(10,2), seen TIMESTAMPTZ, tags TEXT[])",
    );
    run(
        &store,
        &view,
        "INSERT INTO typed (id, amount, seen, tags) VALUES \
         ('A1A2A3A4-B1B2-C1C2-D1D2-E1E2E3E4E5E6', '123.40', '2024-01-01T00:00:00Z', '{a,b}')",
    );
    // Exercise the SQL read path, then assert the durable and Arrow contracts
    // directly. UUID/NUMERIC/ARRAY are no longer flattened to a text field.
    let res = run(&store, &view, "SELECT id, amount, seen, tags FROM typed").unwrap();
    assert_eq!(res.rows.len(), 1);

    let schema = store.get_schema("typed").unwrap().unwrap();
    let rows = store.scan("typed").unwrap();
    assert!(matches!(rows[0][0], Cell::Bytes(ref bytes) if bytes.len() == 16));
    assert_eq!(rows[0][1], Cell::Json(Value::String("123.40".to_string())));
    assert_eq!(rows[0][2], Cell::Timestamp(1_704_067_200_000_000i64));
    assert_eq!(
        rows[0][3],
        Cell::Json(Value::Array(vec![json!("a"), json!("b")]))
    );
    let arrow = medulla_sql::provider::arrow_schema(&schema);
    assert!(matches!(
        arrow.field(0).data_type(),
        arrow::datatypes::DataType::FixedSizeBinary(16)
    ));
    assert_eq!(
        arrow.field(1).data_type(),
        &arrow::datatypes::DataType::Decimal128(10, 2)
    );
    assert!(matches!(
        arrow.field(2).data_type(),
        arrow::datatypes::DataType::Timestamp(_, Some(_))
    ));
    assert!(matches!(
        arrow.field(3).data_type(),
        arrow::datatypes::DataType::List(_)
    ));
    assert_eq!(schema.column("id").unwrap().ty, ColumnType::Uuid);
    assert_eq!(
        schema.column("amount").unwrap().ty,
        ColumnType::Numeric(Some((10, 2)))
    );
    assert_eq!(schema.column("seen").unwrap().ty, ColumnType::TimestampTz);
    assert_eq!(
        schema.column("tags").unwrap().ty,
        ColumnType::Array(ArrayElemType::Text)
    );
}

use crate::commit_batch;

fn occ_accounts() -> TableSchema {
    TableSchema::new(
        "acct",
        vec![
            Column::new("id", ColumnType::BigInt, false, true),
            Column::new("bal", ColumnType::BigInt, false, false),
        ],
    )
}

fn occ_update(id: i64, bal: i64) -> medulla_table_catalog::TableTxn {
    use medulla_table_catalog::{TableTxn, TxnOp};
    let mut set = serde_json::Map::new();
    set.insert("bal".into(), json!(bal));
    let mut txn = TableTxn::new();
    txn.push(TxnOp::Update {
        table: "acct".into(),
        set,
        selector: medulla_result_types::row_predicate::RowPredicate::Cmp {
            col: "id".into(),
            op: medulla_result_types::row_predicate::CmpOp::Eq,
            value: json!(id),
        },
    });
    txn
}

// spec: MEDULLA-ENGINE-PARITY-R002.2
#[test]
fn stale_snapshot_commit_refuses() {
    use medulla_table_catalog::{TableTxn, TxnOp};
    let (store, _path) = TableStore::open_temp().expect("temporary table store");
    store.create_table(&occ_accounts(), false).expect("create");
    let mut seed = TableTxn::new();
    seed.push(TxnOp::Insert {
        table: "acct".into(),
        col_order: vec!["id".into(), "bal".into()],
        rows: vec![
            vec![1i64.into(), 10i64.into()],
            vec![2i64.into(), 20i64.into()],
        ],
    });
    store
        .as_request()
        .commit_txn_batch(&seed, &commit_batch::batch(&store, "seed", "idem-seed"), 1)
        .expect("seed");

    // Two sessions begin at the same snapshot.
    let pinned = store.commit_seq();
    let mut a = occ_update(1, 11);
    a.pin(pinned);
    let mut b = occ_update(1, 12);
    b.pin(pinned);
    let mut other = occ_update(2, 21);
    other.pin(pinned);

    store
        .as_request()
        .commit_txn_batch(&b, &commit_batch::batch(&store, "b", "idem-b"), 2)
        .expect("first writer commits");
    // The second writer of the same row refuses, naming the key, and the
    // first writer's value stays.
    let err = store
        .as_request()
        .commit_txn_batch(&a, &commit_batch::batch(&store, "a", "idem-a"), 3)
        .expect_err("stale snapshot refuses");
    assert!(err.starts_with("TXN_CONFLICT"), "{err}");
    assert!(err.contains("acct/"), "{err}");
    let bal = |id: i64| {
        store
            .scan("acct")
            .unwrap()
            .iter()
            .find(|r| r.first() == Some(&Cell::Int(id)))
            .and_then(|r| r.get(1).cloned())
    };
    assert_eq!(bal(1), Some(Cell::Int(12)));
    // A disjoint row from the same snapshot still commits.
    store
        .as_request()
        .commit_txn_batch(&other, &commit_batch::batch(&store, "o", "idem-o"), 4)
        .expect("disjoint row commits");
    assert_eq!(bal(2), Some(Cell::Int(21)));
    // An auto-commit (unpinned) write is never refused by an old snapshot.
    store
        .as_request()
        .commit_txn_batch(
            &occ_update(1, 13),
            &commit_batch::batch(&store, "c", "idem-c"),
            5,
        )
        .expect("unpinned commit");
}

/// Eight sessions add 1 to the same balance, each in a transaction that reads the row after its
/// `BEGIN` and writes the sum it computed: every accepted commit is in the final balance.
// spec: MEDULLA-ENGINE-PARITY-R002.2
#[test]
fn concurrent_read_modify_write_loses_no_accepted_commit() {
    use medulla_table_catalog::{TableTxn, TxnOp};
    let (store, _path) = TableStore::open_temp().expect("temporary table store");
    store.create_table(&occ_accounts(), false).expect("create");
    let mut seed = TableTxn::new();
    seed.push(TxnOp::Insert {
        table: "acct".into(),
        col_order: vec!["id".into(), "bal".into()],
        rows: vec![vec![1i64.into(), 0i64.into()]],
    });
    store
        .as_request()
        .commit_txn_batch(&seed, &commit_batch::batch(&store, "seed", "idem-seed"), 1)
        .expect("seed");
    let balance = || match store.scan("acct").unwrap()[0][1] {
        Cell::Int(balance) => balance,
        ref other => panic!("balance {other:?}"),
    };
    let accepted = std::sync::atomic::AtomicI64::new(0);
    std::thread::scope(|scope| {
        for writer in 0..8 {
            let (store, balance, accepted) = (&store, &balance, &accepted);
            scope.spawn(move || {
                for round in 0..40 {
                    let pinned = store.commit_seq();
                    let mut txn = occ_update(1, balance() + 1);
                    txn.pin(pinned);
                    let id = format!("w{writer}-{round}");
                    let batch = commit_batch::batch(store, &id, &format!("idem-{id}"));
                    match store.as_request().commit_txn_batch(&txn, &batch, 2) {
                        Ok(_) => {
                            accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                        }
                        Err(error) => assert!(
                            error.starts_with("TXN_CONFLICT")
                                || error.starts_with("WRITE_CONFLICT"),
                            "{error}"
                        ),
                    }
                }
            });
        }
    });
    let accepted = accepted.into_inner();
    assert!(accepted > 0);
    assert_eq!(balance(), accepted, "an accepted commit was overwritten");
}

// spec: MEDULLA-ENGINE-PARITY-R004.2
#[test]
fn retry_bound_refuses() {
    use medulla_table_catalog::occ::retry_on_conflict;
    use medulla_table_catalog::{TableTxn, TxnOp};
    let (store, _path) = TableStore::open_temp().expect("temporary table store");
    store.create_table(&occ_accounts(), false).expect("create");
    let mut seed = TableTxn::new();
    seed.push(TxnOp::Insert {
        table: "acct".into(),
        col_order: vec!["id".into(), "bal".into()],
        rows: vec![vec![1i64.into(), 10i64.into()]],
    });
    store
        .as_request()
        .commit_txn_batch(&seed, &commit_batch::batch(&store, "seed", "idem-seed"), 1)
        .expect("seed");

    // Every attempt pins a snapshot, then a rival commits the same row before
    // the attempt commits: four conflicts in a row, one more than 3 retries.
    // A batch id is the scope's durable receipt key, bound to one idempotency
    // key, so every attempt and every rival proposes under its own batch id.
    let mut attempts = 0u32;
    let mut rival = 100i64;
    let err = retry_on_conflict(3, || {
        attempts += 1;
        let mut mine = occ_update(1, 11);
        mine.pin(store.commit_seq());
        rival += 1;
        store
            .as_request()
            .commit_txn_batch(
                &occ_update(1, rival),
                &commit_batch::batch(
                    &store,
                    &format!("r-{rival}"),
                    &format!("idem-rival-{rival}"),
                ),
                2,
            )
            .expect("rival commits");
        store.as_request().commit_txn_batch(
            &mine,
            &commit_batch::batch(
                &store,
                &format!("m-{attempts}"),
                &format!("idem-mine-{attempts}"),
            ),
            3,
        )
    })
    .expect_err("four conflicts exhaust three retries");
    assert_eq!(attempts, 4, "one attempt plus three retries");
    assert!(err.starts_with("TXN_RETRY_EXHAUSTED"), "{err}");
    assert!(err.contains("TXN_CONFLICT"), "{err}");

    // A conflict that clears within the bound commits on a fresh snapshot.
    let mut tries = 0u32;
    retry_on_conflict(3, || {
        tries += 1;
        let mut mine = occ_update(1, 50);
        mine.pin(store.commit_seq());
        if tries < 3 {
            rival += 1;
            store
                .as_request()
                .commit_txn_batch(
                    &occ_update(1, rival),
                    &commit_batch::batch(
                        &store,
                        &format!("r2-{rival}"),
                        &format!("idem-r2-{rival}"),
                    ),
                    4,
                )
                .expect("rival commits");
        }
        store.as_request().commit_txn_batch(
            &mine,
            &commit_batch::batch(&store, &format!("m2-{tries}"), &format!("idem-m2-{tries}")),
            5,
        )
    })
    .expect("third attempt commits");
    assert_eq!(tries, 3);

    // The store entry point retries only an auto-commit UPDATE or DELETE: it
    // commits an unpinned update, and a pinned (explicit) one refuses at once.
    store
        .as_request()
        .commit_txn_batch_retrying(
            &occ_update(1, 60),
            &commit_batch::batch(&store, "auto", "idem-auto"),
            6,
            3,
        )
        .expect("auto-commit update commits");
    let pinned_stale = store.commit_seq();
    let mut explicit = occ_update(1, 70);
    explicit.pin(pinned_stale);
    store
        .as_request()
        .commit_txn_batch(
            &occ_update(1, 61),
            &commit_batch::batch(&store, "x", "idem-x"),
            7,
        )
        .expect("rival commits");
    let refused = store
        .as_request()
        .commit_txn_batch_retrying(&explicit, &commit_batch::batch(&store, "e", "idem-e"), 8, 3)
        .expect_err("explicit transaction never retries");
    assert!(refused.starts_with("TXN_CONFLICT"), "{refused}");
}

/// A scoped store, so an ordinary secondary index can be defined on it.
fn scoped_catalog_store(tag: &str) -> TableStore {
    let path = std::env::temp_dir().join(format!(
        "medulla_user_tables_{tag}_{}_{}.redb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    TableStore::open_scoped(
        &path,
        "tenant-a",
        medulla_table_store::tables::store::dev_scope_grant::dev_verifier(),
        medulla_table_store::tables::store::dev_scope_grant::DEV_PRINCIPAL,
        medulla_table_store::tables::store::dev_scope_grant::DEV_PROOF,
    )
    .unwrap()
}

/// Rows of a catalog query as one string per row, cells joined with `|`.
fn catalog_rows(store: &TableStore, view: &GraphView, sql: &str) -> Vec<String> {
    let res = exec_sql_typed_with_tables(view, store, sql).expect("catalog select");
    res.rows
        .iter()
        .map(|row| {
            row.iter()
                .map(|cell| match cell {
                    Value::String(s) => s.clone(),
                    other => other.to_string(),
                })
                .collect::<Vec<_>>()
                .join("|")
        })
        .collect()
}

// spec: MEDULLA-ENGINE-PARITY-R008.1
#[test]
fn catalog_lists_constraints_and_indexes() {
    let store = scoped_catalog_store("catalog");
    let view = graph_with_stocks();
    create_via_sql(
        &store,
        "CREATE TABLE owners (id INT PRIMARY KEY, name TEXT)",
    )
    .unwrap();
    create_via_sql(
        &store,
        "CREATE TABLE pets (id INT PRIMARY KEY, owner_id INT, nick TEXT, \
         FOREIGN KEY (owner_id) REFERENCES owners(id) ON DELETE CASCADE)",
    )
    .unwrap();
    let pets = store.get_schema("pets").unwrap().unwrap();
    let spec = store
        .secondary_index_spec(
            "pets",
            "pets_nick_idx",
            vec![medulla_tables::index::SecondaryIndexColumn::ascending(
                "nick",
            )],
            &pets,
        )
        .unwrap();
    assert!(store.create_secondary_index(&spec, false).unwrap());

    // pg_constraint: the primary keys and the foreign key, with the referenced table
    // and the cascade action.
    let constraints = catalog_rows(
        &store,
        &view,
        "SELECT c.conname, c.contype, r.relname, f.relname, c.confdeltype, c.conkey, c.confkey \
         FROM pg_catalog.pg_constraint c \
         JOIN pg_catalog.pg_class r ON r.oid = c.conrelid \
         LEFT JOIN pg_catalog.pg_class f ON f.oid = c.confrelid \
         ORDER BY c.conname",
    );
    assert_eq!(
        constraints,
        vec![
            "owners_pkey|p|owners|null|\u{20}|{1}|{}",
            "pets_owner_id_fkey|f|pets|owners|c|{2}|{1}",
            "pets_pkey|p|pets|null|\u{20}|{1}|{}",
        ]
    );

    // pg_index: the secondary index on pets(nick), column number 3.
    let indexes = catalog_rows(
        &store,
        &view,
        "SELECT r.relname, i.indnatts, i.indisunique, i.indisprimary, i.indkey \
         FROM pg_catalog.pg_index i JOIN pg_catalog.pg_class r ON r.oid = i.indrelid",
    );
    assert_eq!(indexes, vec!["pets|1|false|false|3"]);

    // information_schema: the constraint list, then the key columns in order.
    let listed = catalog_rows(
        &store,
        &view,
        "SELECT table_name, constraint_name, constraint_type \
         FROM information_schema.table_constraints ORDER BY constraint_name",
    );
    assert_eq!(
        listed,
        vec![
            "owners|owners_pkey|PRIMARY KEY",
            "pets|pets_owner_id_fkey|FOREIGN KEY",
            "pets|pets_pkey|PRIMARY KEY",
        ]
    );
    let key_columns = catalog_rows(
        &store,
        &view,
        "SELECT table_name, constraint_name, column_name, ordinal_position \
         FROM information_schema.key_column_usage ORDER BY constraint_name, ordinal_position",
    );
    assert_eq!(
        key_columns,
        vec![
            "owners|owners_pkey|id|1",
            "pets|pets_owner_id_fkey|owner_id|1",
            "pets|pets_pkey|id|1",
        ]
    );

    // pg_roles answers the one role every owner column names.
    let roles = catalog_rows(
        &store,
        &view,
        "SELECT oid, rolname FROM pg_catalog.pg_roles",
    );
    assert_eq!(roles, vec!["10|postgres"]);

    // The shaped-empty relations answer with no rows; an absent relation keeps 42P01.
    for relation in [
        "pg_extension",
        "pg_collation",
        "pg_description",
        "pg_depend",
        "pg_enum",
        "pg_range",
        "pg_am",
        "pg_tablespace",
        "pg_stat_activity",
    ] {
        let rows = catalog_rows(
            &store,
            &view,
            &format!("SELECT * FROM pg_catalog.{relation}"),
        );
        assert!(rows.is_empty(), "{relation} is shaped and empty");
    }
    let absent = exec_sql_typed_with_tables(&view, &store, "SELECT * FROM pg_catalog.pg_no_such");
    assert!(absent.is_err(), "an unlisted catalog relation still errors");
}
