//! What a caller sees of a SQL table through the public access functions of
//! `medulla_server_auth::sql_catalog_acl`: grants, row-level security, and the semantic text
//! snapshot. The tests that read that module's private state stay beside it.

use medulla_index_types::semantic_index::{
    SemanticSourceSelector, SqlColumnRef, SEMANTIC_SQL_CATALOG_ID, SEMANTIC_SQL_SCHEMA_ID,
};
use medulla_result_types::row_predicate::{CmpOp, RowPredicate};
use medulla_server_auth::sql_catalog_acl::{
    create_owned_table, grant, open_authorized_table, revoke, set_row_level_column, SqlPrivilege,
    ACCESS_DENIED,
};
use medulla_server_auth::sql_tables::test_persist_dir;
use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use medulla_tables::schema::{Cell, Column, ColumnType, TableSchema};
use serde_json::Value;

const SEMANTIC_CURSOR_SECRET: &[u8; 32] = b"semantic-cursor-test-secret-0001";

fn authority(agent_id: &str, tenant: &str) -> CarrierAuthority {
    CarrierAuthority::from_verified(&VerifiedRequestContext::verified_for_test_in_tenant(
        agent_id, tenant,
    ))
    .unwrap()
}

fn mutation_id() -> uuid::Uuid {
    uuid::Uuid::new_v4()
}

fn schema(name: &str, columns: Vec<Column>) -> TableSchema {
    TableSchema::new(name, columns)
}

fn text_col(name: &str) -> Column {
    Column::new(name, ColumnType::Text, false, false)
}

fn semantic_selector(table: &str, column: &str) -> SemanticSourceSelector {
    SemanticSourceSelector::SqlColumnRef(SqlColumnRef {
        catalog_id: SEMANTIC_SQL_CATALOG_ID.to_string(),
        schema_id: SEMANTIC_SQL_SCHEMA_ID.to_string(),
        table_id: table.to_string(),
        column_id: column.to_string(),
    })
}

#[test]
fn granted_actor_can_read_owners_table_and_ungranted_actor_cannot() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-shared");
    let bob = authority("bob", "tenant-shared");

    assert!(create_owned_table(
        &alice,
        &dir,
        &schema("orders", vec![text_col("id"), text_col("item")]),
        false,
    )
    .unwrap());

    let alice_table = open_authorized_table(&alice, &dir, "orders", SqlPrivilege::Insert).unwrap();
    alice_table
        .insert(
            &["id".to_string(), "item".to_string()],
            &[vec![
                Value::String("1".to_string()),
                Value::String("widget".to_string()),
            ]],
        )
        .unwrap();

    // Bob has no grant yet — denied, and the denial is the generic string.
    let denied = open_authorized_table(&bob, &dir, "orders", SqlPrivilege::Select).unwrap_err();
    assert_eq!(denied, ACCESS_DENIED);

    // Alice (owner) grants Bob SELECT.
    grant(
        &dir,
        &alice,
        "orders",
        "bob",
        &[SqlPrivilege::Select],
        mutation_id(),
    )
    .unwrap();

    let bob_table = open_authorized_table(&bob, &dir, "orders", SqlPrivilege::Select).unwrap();
    let rows = bob_table.select(None).unwrap();
    assert_eq!(rows.len(), 1, "bob must see alice's row through the grant");

    // Bob still cannot INSERT — SELECT was the only privilege granted.
    let insert_denied =
        open_authorized_table(&bob, &dir, "orders", SqlPrivilege::Insert).unwrap_err();
    assert_eq!(insert_denied, ACCESS_DENIED);
}

#[test]
fn revoke_takes_effect_immediately() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-revoke");
    let bob = authority("bob", "tenant-revoke");

    create_owned_table(&alice, &dir, &schema("t", vec![text_col("id")]), false).unwrap();
    grant(
        &dir,
        &alice,
        "t",
        "bob",
        &[SqlPrivilege::Select],
        mutation_id(),
    )
    .unwrap();
    assert!(open_authorized_table(&bob, &dir, "t", SqlPrivilege::Select).is_ok());

    revoke(
        &dir,
        &alice,
        "t",
        "bob",
        &[SqlPrivilege::Select],
        mutation_id(),
    )
    .unwrap();
    let denied = open_authorized_table(&bob, &dir, "t", SqlPrivilege::Select).unwrap_err();
    assert_eq!(denied, ACCESS_DENIED);
}

#[test]
fn denial_is_indistinguishable_from_nonexistence() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-indist");
    let carol = authority("carol", "tenant-indist");

    create_owned_table(&alice, &dir, &schema("real", vec![text_col("id")]), false).unwrap();

    let denied_real =
        open_authorized_table(&carol, &dir, "real", SqlPrivilege::Select).unwrap_err();
    let denied_fake =
        open_authorized_table(&carol, &dir, "does_not_exist", SqlPrivilege::Select).unwrap_err();
    assert_eq!(denied_real, denied_fake);
    assert_eq!(denied_real, ACCESS_DENIED);
}

#[test]
fn row_level_security_constrains_reads_and_writes_and_resists_override() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-rls");
    let bob = authority("bob", "tenant-rls");

    create_owned_table(
        &alice,
        &dir,
        &schema(
            "notes",
            vec![text_col("id"), text_col("body"), text_col("owner_tag")],
        ),
        false,
    )
    .unwrap();
    set_row_level_column(&dir, &alice, "notes", Some("owner_tag"), mutation_id()).unwrap();
    grant(
        &dir,
        &alice,
        "notes",
        "bob",
        &[
            SqlPrivilege::Select,
            SqlPrivilege::Insert,
            SqlPrivilege::Update,
            SqlPrivilege::Delete,
        ],
        mutation_id(),
    )
    .unwrap();

    let alice_table = open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Insert).unwrap();
    // Alice tries to insert a row STAMPED as bob's — must be forced back to hers.
    alice_table
        .insert(
            &[
                "id".to_string(),
                "body".to_string(),
                "owner_tag".to_string(),
            ],
            &[vec![
                Value::String("a1".to_string()),
                Value::String("alice's secret".to_string()),
                Value::String("bob".to_string()), // attempted override
            ]],
        )
        .unwrap();

    let bob_table = open_authorized_table(&bob, &dir, "notes", SqlPrivilege::Insert).unwrap();
    bob_table
        .insert(
            &["id".to_string(), "body".to_string()], // owner_tag omitted entirely
            &[vec![
                Value::String("b1".to_string()),
                Value::String("bob's note".to_string()),
            ]],
        )
        .unwrap();

    let alice_select = open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Select).unwrap();
    let alice_rows = alice_select.select(None).unwrap();
    assert_eq!(
        alice_rows.len(),
        1,
        "alice must see only her own row, override or not"
    );

    let bob_select = open_authorized_table(&bob, &dir, "notes", SqlPrivilege::Select).unwrap();
    let bob_rows = bob_select.select(None).unwrap();
    assert_eq!(bob_rows.len(), 1, "bob must see only his own row");

    // Bob tries to UPDATE/DELETE alice's row by id — a caller-supplied WHERE
    // that would match it under a naive (non-RLS) predicate. Zero rows affected.
    let bob_update = open_authorized_table(&bob, &dir, "notes", SqlPrivilege::Update).unwrap();
    let mut set = serde_json::Map::new();
    set.insert("body".to_string(), Value::String("tampered".to_string()));
    let updated = bob_update
        .update(
            set,
            Some(RowPredicate::Cmp {
                col: "id".to_string(),
                op: CmpOp::Eq,
                value: Value::String("a1".to_string()),
            }),
        )
        .unwrap();
    assert_eq!(updated, 0, "bob's UPDATE must not reach alice's row");

    let bob_delete = open_authorized_table(&bob, &dir, "notes", SqlPrivilege::Delete).unwrap();
    let deleted = bob_delete
        .delete(Some(RowPredicate::Cmp {
            col: "id".to_string(),
            op: CmpOp::Eq,
            value: Value::String("a1".to_string()),
        }))
        .unwrap();
    assert_eq!(deleted, 0, "bob's DELETE must not reach alice's row");

    // Alice's row is intact.
    let alice_recheck = open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Select).unwrap();
    let rows = alice_recheck.select(None).unwrap();
    assert_eq!(rows.len(), 1);
    assert!(rows[0].contains(&Cell::Text("alice's secret".to_string())));
}

#[test]
fn only_owner_or_admin_may_grant_or_revoke() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-admin");
    let bob = authority("bob", "tenant-admin");

    create_owned_table(&alice, &dir, &schema("t", vec![text_col("id")]), false).unwrap();

    // Bob is neither owner nor admin — his grant attempt is denied.
    let denied = grant(
        &dir,
        &bob,
        "t",
        "carol",
        &[SqlPrivilege::Select],
        mutation_id(),
    )
    .unwrap_err();
    assert_eq!(denied, ACCESS_DENIED);
}

#[test]
fn semantic_text_snapshot_requires_canonical_selector_text_and_primary_key() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-semantic-validation");
    create_owned_table(
        &alice,
        &dir,
        &schema(
            "notes",
            vec![Column::new("body", ColumnType::Text, true, false)],
        ),
        false,
    )
    .unwrap();
    let table = open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Select).unwrap();
    assert_eq!(
        table
            .semantic_text_snapshot(
                &semantic_selector("notes", "body"),
                SEMANTIC_CURSOR_SECRET,
                None,
            )
            .unwrap_err(),
        "semantic SQL source requires a primary key"
    );

    let mut wrong_schema = semantic_selector("notes", "body");
    let medulla_index_types::semantic_index::SemanticSourceSelector::SqlColumnRef(selector) =
        &mut wrong_schema
    else {
        unreachable!()
    };
    selector.schema_id = "private".to_string();
    assert_eq!(
        table
            .semantic_text_snapshot(&wrong_schema, SEMANTIC_CURSOR_SECRET, None)
            .unwrap_err(),
        ACCESS_DENIED
    );

    let mut wrong_catalog = semantic_selector("notes", "body");
    let medulla_index_types::semantic_index::SemanticSourceSelector::SqlColumnRef(selector) =
        &mut wrong_catalog
    else {
        unreachable!()
    };
    selector.catalog_id = "other-tenant".to_string();
    assert_eq!(
        table
            .semantic_text_snapshot(&wrong_catalog, SEMANTIC_CURSOR_SECRET, None)
            .unwrap_err(),
        ACCESS_DENIED
    );
    assert_eq!(
        table
            .semantic_text_snapshot(
                &semantic_selector("other", "body"),
                SEMANTIC_CURSOR_SECRET,
                None,
            )
            .unwrap_err(),
        ACCESS_DENIED
    );

    create_owned_table(
        &alice,
        &dir,
        &schema(
            "metrics",
            vec![
                Column::new("id", ColumnType::BigInt, false, true),
                Column::new("body", ColumnType::Text, true, false),
            ],
        ),
        false,
    )
    .unwrap();
    let metrics = open_authorized_table(&alice, &dir, "metrics", SqlPrivilege::Select).unwrap();
    assert_eq!(
        metrics
            .semantic_text_snapshot(
                &semantic_selector("metrics", "id"),
                SEMANTIC_CURSOR_SECRET,
                None,
            )
            .unwrap_err(),
        ACCESS_DENIED
    );
}

#[test]
fn semantic_text_snapshot_rejects_stale_acl_revision() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-semantic-revision");
    create_owned_table(
        &alice,
        &dir,
        &schema(
            "documents",
            vec![
                Column::new("id", ColumnType::Text, false, true),
                Column::new("body", ColumnType::Text, true, false),
            ],
        ),
        false,
    )
    .unwrap();
    let table = open_authorized_table(&alice, &dir, "documents", SqlPrivilege::Select).unwrap();
    grant(
        &dir,
        &alice,
        "documents",
        "bob",
        &[SqlPrivilege::Select],
        mutation_id(),
    )
    .unwrap();
    assert_eq!(
        table
            .semantic_text_snapshot(
                &semantic_selector("documents", "body"),
                SEMANTIC_CURSOR_SECRET,
                None,
            )
            .unwrap_err(),
        ACCESS_DENIED
    );
}

#[test]
fn semantic_text_snapshot_bounds_sparse_rls_traversal_without_counting_hidden_rows() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-semantic-sparse");
    let bob = authority("bob", "tenant-semantic-sparse");
    create_owned_table(
        &alice,
        &dir,
        &schema(
            "documents",
            vec![
                Column::new("id", ColumnType::BigInt, false, true),
                Column::new("body", ColumnType::Text, false, false),
                Column::new("owner_tag", ColumnType::Text, false, false),
            ],
        ),
        false,
    )
    .unwrap();
    set_row_level_column(&dir, &alice, "documents", Some("owner_tag"), mutation_id()).unwrap();
    grant(
        &dir,
        &alice,
        "documents",
        "bob",
        &[SqlPrivilege::Insert],
        mutation_id(),
    )
    .unwrap();
    let bob_insert = open_authorized_table(&bob, &dir, "documents", SqlPrivilege::Insert).unwrap();
    let hidden = (0..medulla_table_store::tables::store::ROW_SNAPSHOT_MAX_RECORDS)
        .map(|id| vec![Value::from(id as i64), Value::from("hidden")])
        .collect::<Vec<_>>();
    bob_insert
        .insert(&["id".to_string(), "body".to_string()], &hidden)
        .unwrap();
    let alice_insert =
        open_authorized_table(&alice, &dir, "documents", SqlPrivilege::Insert).unwrap();
    alice_insert
        .insert(
            &["id".to_string(), "body".to_string()],
            &[vec![Value::from(256), Value::from("visible")]],
        )
        .unwrap();

    let table = open_authorized_table(&alice, &dir, "documents", SqlPrivilege::Select).unwrap();
    let selector = semantic_selector("documents", "body");
    let first = table
        .semantic_text_snapshot(&selector, SEMANTIC_CURSOR_SECRET, None)
        .unwrap();
    assert!(first.records.is_empty());
    assert_eq!(first.visible_null_count, 0);
    assert_eq!(first.skipped_count, 0);
    let cursor = first
        .next_cursor
        .expect("bounded sparse page must continue");

    let second = table
        .semantic_text_snapshot(&selector, SEMANTIC_CURSOR_SECRET, Some(&cursor))
        .unwrap();
    assert_eq!(second.records.len(), 1);
    assert_eq!(second.records[0].text, "visible");
    assert_eq!(second.visible_null_count, 0);
    assert_eq!(second.skipped_count, 0);
    assert_eq!(second.next_cursor, None);
}

#[test]
fn semantic_text_snapshot_enforces_authorized_payload_byte_limit() {
    let dir = test_persist_dir();
    let alice = authority("alice", "tenant-semantic-bytes");
    create_owned_table(
        &alice,
        &dir,
        &schema(
            "documents",
            vec![
                Column::new("id", ColumnType::BigInt, false, true),
                Column::new("body", ColumnType::Text, false, false),
            ],
        ),
        false,
    )
    .unwrap();
    let insert = open_authorized_table(&alice, &dir, "documents", SqlPrivilege::Insert).unwrap();
    insert
        .insert(
            &["id".to_string(), "body".to_string()],
            &[
                vec![Value::from(1), Value::from("a".repeat(5 * 1024 * 1024))],
                vec![Value::from(2), Value::from("b".repeat(4 * 1024 * 1024))],
            ],
        )
        .unwrap();
    let table = open_authorized_table(&alice, &dir, "documents", SqlPrivilege::Select).unwrap();
    let selector = semantic_selector("documents", "body");
    let first = table
        .semantic_text_snapshot(&selector, SEMANTIC_CURSOR_SECRET, None)
        .unwrap();
    assert_eq!(first.records.len(), 1);
    let cursor = first.next_cursor.expect("authorized payload must be paged");
    let second = table
        .semantic_text_snapshot(&selector, SEMANTIC_CURSOR_SECRET, Some(&cursor))
        .unwrap();
    assert_eq!(second.records.len(), 1);
    assert_eq!(second.next_cursor, None);

    create_owned_table(
        &alice,
        &dir,
        &schema(
            "oversized",
            vec![
                Column::new("id", ColumnType::BigInt, false, true),
                Column::new("body", ColumnType::Text, false, false),
            ],
        ),
        false,
    )
    .unwrap();
    let oversized_insert =
        open_authorized_table(&alice, &dir, "oversized", SqlPrivilege::Insert).unwrap();
    oversized_insert
        .insert(
            &["id".to_string(), "body".to_string()],
            &[vec![
                Value::from(1),
                Value::from(
                    "x".repeat(medulla_table_store::tables::store::ROW_SNAPSHOT_MAX_BYTES + 1),
                ),
            ]],
        )
        .unwrap();
    let oversized = open_authorized_table(&alice, &dir, "oversized", SqlPrivilege::Select).unwrap();
    assert_eq!(
        oversized
            .semantic_text_snapshot(
                &semantic_selector("oversized", "body"),
                SEMANTIC_CURSOR_SECRET,
                None,
            )
            .unwrap_err(),
        "semantic SQL source text exceeds snapshot byte limit"
    );
}
