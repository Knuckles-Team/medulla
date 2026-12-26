//! Maintained-ANN narrowing of the served SQL read projection (RF-019).
//!
//! The served read path copies every table the caller may select into an
//! ephemeral projection, row-level security applied, and runs the statement
//! there. For a nearest-neighbour read of a user table that copy would be a full
//! scan per query; instead the tenant catalog's maintained ANN authority returns
//! the table's nearest `LIMIT + OFFSET` rows with the caller's row-level-security
//! predicate — and the statement's admissible `WHERE` — applied INSIDE the probe,
//! and only those rows enter the projection. A row whose visibility identity is
//! unresolved (a NULL or absent discriminator) is admitted by nothing, exactly as
//! in [`AuthorizedTable::select`] (the CX-022 fail-closed invariant).
//!
//! The projection also carries the managed-index status rows the caller may see
//! (EH-352), so `information_schema.medulla_index_status` is answered under the same
//! ACL as the tables: only indexes of tables the caller may `SELECT`.

use std::path::Path;
use std::sync::Arc;

use medulla_tables::schema::Cell;

use medulla_table_store::tables::nearest::{NearestProbe, NearestRanking};
use medulla_table_store::tables::TableStore;

use medulla_sql::sql::UserAnnDecision;

use medulla_sql::sql::UserAnnPushdown;

use super::{
    open_authorized_table, project_read_store, selectable_tables, AuthorizedReadStore,
    AuthorizedTable, CopyRows, SqlPrivilege, ACCESS_DENIED,
};
use medulla_graph_core::graph::GraphCore;

/// The request graph of a served read: its edge indexes' statuses join the
/// status relation beside the tenant's table indexes (EH-352).
#[derive(Clone)]
pub struct RequestGraph {
    pub name: String,
    pub core: Arc<GraphCore>,
}
use crate::sql_tables;
use medulla_server_request_context::carrier::CarrierAuthority;

/// The authorized read projection for `query`. When `query` is a maintained-ANN
/// read of a user table, that table holds only its nearest visible rows; every
/// other table is the full visible copy [`super::authorized_read_store`] makes. The
/// caller's read-only relations (EH-066) join the projection when `query` can see them.
/// A `NEAREST` read (MEDULLA-FEDERATED-QUERY-R077.5) passes the probe its column's live
/// generation answered: the probed table then holds only the visible rows that are hits, and
/// the projection carries their ranking. The pgwire caller passes `None`.
pub fn authorized_read_store_for_query(
    authority: &CarrierAuthority,
    persist_dir: &Path,
    query: &str,
    read_only: Option<&dyn super::ReadOnlyRelations>,
    graph: &RequestGraph,
    nearest: Option<&NearestProbe>,
) -> Result<AuthorizedReadStore, String> {
    let tenant = sql_tables::tenant_table_store(authority.tenant_scope(), persist_dir)?;
    let narrowing = match medulla_sql::sql::user_ann_decision(query, &tenant)? {
        UserAnnDecision::Pushdown(pushdown) => Some(*pushdown),
        UserAnnDecision::Declined(reason) => {
            tracing::debug!(
                ?reason,
                "maintained ANN narrowing declined for a served read"
            );
            None
        }
        UserAnnDecision::NotApplicable => None,
    };
    let read_only = read_only.filter(|_| super::wants_read_only_relations(query));
    let projection = project_read_store(
        authority,
        persist_dir,
        narrowing.as_ref(),
        read_only,
        nearest,
    )?;
    adopt_index_status(authority, persist_dir, &tenant, projection.store())?;
    adopt_edge_index_status(&tenant, graph, projection.store())?;
    Ok(projection)
}

/// The request graph's edge-index statuses, after installing every edge index
/// the tenant registered for it, so an index is listed even before its first
/// edge operation after a restart. The ONE builder every served read path
/// (Method::Sql, KnowledgeStream, pgwire) goes through.
fn adopt_edge_index_status(
    tenant: &TableStore,
    graph: &RequestGraph,
    projection: &TableStore,
) -> Result<(), String> {
    medulla_edge_index::edge_index::install_edge_indexes(tenant, &graph.name, &graph.core)?;
    projection
        .ann_authority()
        .adopt_statuses(graph.core.indexes().managed_statuses());
    Ok(())
}

/// The table of ANN index `name` when THIS caller may ALTER it. An index on a
/// table the caller may not alter is reported exactly like a missing one, so
/// `DROP INDEX [IF EXISTS]` never discloses an index across an authorization
/// boundary (EH-352).
pub fn alterable_index_table(
    authority: &CarrierAuthority,
    persist_dir: &Path,
    name: &str,
) -> Result<Option<String>, String> {
    let tenant = sql_tables::tenant_table_store(authority.tenant_scope(), persist_dir)?;
    let table = match tenant.ann_index_table(name)? {
        Some(table) => table,
        None => match tenant.secondary_index_table(name)? {
            Some(table) => table,
            None => return Ok(None),
        },
    };
    match open_authorized_table(authority, persist_dir, &table, SqlPrivilege::Alter) {
        Ok(_) => Ok(Some(table)),
        Err(error) if error == ACCESS_DENIED => Ok(None),
        Err(error) => Err(error),
    }
}

/// Hand `projection` the tenant's managed-index status rows the caller may see:
/// those of tables it may `SELECT`, with no row count for a table under
/// row-level security (the count would include rows hidden from the caller).
fn adopt_index_status(
    authority: &CarrierAuthority,
    persist_dir: &Path,
    tenant: &TableStore,
    projection: &TableStore,
) -> Result<(), String> {
    let selectable = selectable_tables(authority, persist_dir)?;
    let mut visible = Vec::new();
    for mut status in tenant.managed_index_status()? {
        let relation = status.target.relation();
        let Some(table) = selectable
            .iter()
            .find(|name| name.eq_ignore_ascii_case(relation))
        else {
            continue;
        };
        let authorized =
            open_authorized_table(authority, persist_dir, table, SqlPrivilege::Select)?;
        if authorized.rls_column.is_some() {
            status.indexed = None;
        }
        visible.push(status);
    }
    projection.ann_authority().adopt_statuses(visible);
    Ok(())
}

/// The rows of `table` the projection holds: the maintained nearest rows when
/// `narrowing` targets it, else every visible row.
pub(super) fn visible_rows(
    authorized: &AuthorizedTable,
    table: &str,
    narrowing: Option<&UserAnnPushdown>,
) -> Result<CopyRows, String> {
    match narrowing.filter(|pushdown| pushdown.table().eq_ignore_ascii_case(table)) {
        Some(pushdown) => Ok(numbered(authorized.ann_top_k(pushdown)?)),
        None => authorized.select_rows(None),
    }
}

/// Narrowed rows under row ids of their own: a narrowed table lives for one request, so its
/// rows never have to be matched with the tenant's again.
pub(super) fn numbered(rows: Vec<Vec<Cell>>) -> CopyRows {
    (0..).zip(rows).collect()
}

impl AuthorizedTable {
    /// The visible rows of this table that are hits of `probe`, and their ranking
    /// (MEDULLA-FEDERATED-QUERY-R077.5). It scans the rows [`Self::select`] returns, so the
    /// caller's row-level security applies and a hidden row that ranks in the top `k` is
    /// dropped. There is no reverse index from a source entity id to a row, so the scan is
    /// linear in the visible rows, as the projection copy already is. Each kept row's entity
    /// id is derived from its primary key exactly as the ingest of the binding derived it.
    pub(super) fn select_nearest(
        &self,
        probe: &NearestProbe,
    ) -> Result<(Vec<Vec<Cell>>, NearestRanking), String> {
        use medulla_index_types::semantic_index::{
            SemanticDigest, SemanticSqlSourceIdentity, SqlColumnRef, SEMANTIC_SQL_CATALOG_ID,
            SEMANTIC_SQL_SCHEMA_ID,
        };
        let schema = self.schema()?;
        let column_index = schema
            .column_index(&probe.column)
            .ok_or_else(|| ACCESS_DENIED.to_string())?;
        let primary_key = super::primary_key_indexes(&schema)?;
        let selector = SqlColumnRef {
            catalog_id: SEMANTIC_SQL_CATALOG_ID.to_string(),
            schema_id: SEMANTIC_SQL_SCHEMA_ID.to_string(),
            table_id: probe.table.clone(),
            column_id: probe.column.clone(),
        };
        let distances: std::collections::HashMap<&str, f32> = probe
            .hits
            .iter()
            .map(|(id, distance)| (id.as_str(), *distance))
            .collect();
        let mut kept = Vec::new();
        let mut ranking = NearestRanking {
            explain: probe.explain_line(),
            ..NearestRanking::default()
        };
        for row in self.select(None)? {
            let Some(Cell::Text(text)) = row.get(column_index) else {
                continue;
            };
            // A row with no usable primary key was never ingested, so it is no hit.
            let Ok(digest) = super::semantic_record_identity_digest(
                self.authority.tenant_scope(),
                &selector,
                &schema,
                &row,
                &primary_key,
            ) else {
                continue;
            };
            let entity = SemanticSqlSourceIdentity::create(
                &selector,
                self.authority.tenant_scope(),
                SemanticDigest::from_bytes(digest),
            )
            .source_entity_id();
            if let Some(distance) = distances.get(entity.as_str()) {
                ranking.record(text.clone(), f64::from(*distance));
                kept.push(row);
            }
        }
        Ok((kept, ranking))
    }

    /// The nearest rows of `pushdown` this actor may see: row-level security AND
    /// the statement's admissible `WHERE` run inside the maintained probe, under
    /// the same current-authority check as [`Self::select`].
    fn ann_top_k(&self, pushdown: &UserAnnPushdown) -> Result<Vec<Vec<Cell>>, String> {
        self.with_current_authority(|| {
            let prefilter = self.combined_predicate(pushdown.filter.as_ref());
            Ok(self
                .store
                .ann_top_k(&pushdown.request(Some(&prefilter)))?
                .rows)
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::projection_cache_stats;
    use super::super::{
        create_owned_table, grant, open_authorized_table, set_row_level_column, SqlPrivilege,
    };
    use super::*;
    use crate::sql_tables::test_persist_dir;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;
    use medulla_table_catalog::ann_plan::AnnIndexPlan;
    use medulla_table_catalog::ann_plan::AnnMethod;
    use medulla_table_catalog::ann_plan::VectorMetric;
    use medulla_table_store::tables::AnnRefreshPolicy;
    use medulla_table_store::tables::AnnServingPath;
    use medulla_tables::schema::Column;
    use medulla_tables::schema::ColumnType;
    use medulla_tables::schema::TableSchema;
    use serde_json::{json, Value};

    const TENANT: &str = "tenant-ann-projection";
    const QUERY: [f32; 4] = [1.0, 1.0, 1.0, 1.0];

    fn authority(agent_id: &str) -> CarrierAuthority {
        CarrierAuthority::from_verified(&VerifiedRequestContext::verified_for_test_in_tenant(
            agent_id, TENANT,
        ))
        .unwrap()
    }

    fn row(id: &str, scale: f32) -> Vec<Value> {
        vec![json!(id), json!(QUERY.map(|x| x * scale))]
    }

    /// `docs` with row-level security on `owner_tag`: bob's rows are the nearest,
    /// then an owner-less row (CX-022's unresolved identity), then alice's.
    fn tenant_docs(dir: &Path) -> AnnIndexPlan {
        let alice = authority("alice");
        let schema = TableSchema::new(
            "docs",
            vec![
                Column::new("id", ColumnType::Text, false, true),
                Column::new("emb", ColumnType::Vector(Some(4)), true, false),
                Column::new("owner_tag", ColumnType::Text, true, false),
            ],
        );
        create_owned_table(&alice, dir, &schema, false).unwrap();
        set_row_level_column(dir, &alice, "docs", Some("owner_tag"), uuid::Uuid::new_v4()).unwrap();
        let privileges = [SqlPrivilege::Select, SqlPrivilege::Insert];
        grant(
            dir,
            &alice,
            "docs",
            "bob",
            &privileges,
            uuid::Uuid::new_v4(),
        )
        .unwrap();
        let columns = ["id".to_string(), "emb".to_string()];
        let insert = |who: &CarrierAuthority, rows: &[Vec<Value>]| {
            open_authorized_table(who, dir, "docs", SqlPrivilege::Insert)
                .unwrap()
                .insert(&columns, rows)
                .unwrap();
        };
        insert(&alice, &[row("a1", 3.0), row("a2", 4.0), row("a3", 5.0)]);
        insert(&authority("bob"), &[row("b1", 1.0), row("b2", 1.1)]);
        let tenant = sql_tables::tenant_table_store(alice.tenant_scope(), dir).unwrap();
        // The unresolved-identity row, written beneath the ACL layer on purpose.
        tenant
            .insert_rows("docs", &columns, &[row("orphan", 1.0)])
            .unwrap();
        let index = AnnIndexPlan {
            name: Some("docs_emb".to_string()),
            table: "docs".to_string(),
            column: "emb".to_string(),
            method: AnnMethod::Hnsw,
            metric: VectorMetric::L2,
            if_not_exists: false,
        };
        tenant.put_ann_index(&index).unwrap();
        tenant
            .refresh_ann_generations(AnnRefreshPolicy::Immediate)
            .unwrap();
        index
    }

    fn no_graph() -> RequestGraph {
        RequestGraph {
            name: "ann-projection-graph".to_string(),
            core: Arc::new(GraphCore::new()),
        }
    }

    fn projected_rows(dir: &Path, who: &str, sql: &str) -> Vec<Vec<Value>> {
        let projection =
            authorized_read_store_for_query(&authority(who), dir, sql, None, &no_graph(), None)
                .unwrap();
        let view = medulla_graph_core::graph::GraphView::default();
        medulla_sql::sql::exec_sql_typed_with_tables(&view, projection.store(), sql)
            .unwrap()
            .rows
    }

    fn projected_ids(dir: &Path, who: &str, sql: &str) -> Vec<String> {
        projected_rows(dir, who, sql)
            .iter()
            .map(|cells| cells[0].as_str().unwrap().to_string())
            .collect()
    }

    #[test]
    fn a_served_ann_read_probes_with_row_level_security_inside_the_probe() {
        let dir = test_persist_dir();
        tenant_docs(&dir);
        let sql = "SELECT id FROM docs ORDER BY emb <-> '[1,1,1,1]' LIMIT 2";

        assert_eq!(projected_ids(&dir, "alice", sql), ["a1", "a2"]);
        assert_eq!(projected_ids(&dir, "bob", sql), ["b1", "b2"]);

        let tenant =
            sql_tables::tenant_table_store(authority("alice").tenant_scope(), &dir).unwrap();
        let receipts = tenant.ann_authority().recent_receipts();
        assert_eq!(
            receipts.len(),
            2,
            "both reads went through the maintained authority"
        );
        assert!(receipts.iter().all(|receipt| matches!(
            receipt.path,
            AnnServingPath::MaintainedIndex { generation: 1 }
        )));
        assert!(
            receipts.iter().all(|receipt| receipt.returned_rows == 2),
            "hidden rows never occupy the k slots"
        );
    }

    #[test]
    fn an_unresolved_visibility_identity_is_never_served() {
        let dir = test_persist_dir();
        tenant_docs(&dir);
        let sql = "SELECT id FROM docs ORDER BY emb <-> '[1,1,1,1]' LIMIT 10";

        for who in ["alice", "bob"] {
            let ids = projected_ids(&dir, who, sql);
            assert!(!ids.contains(&"orphan".to_string()), "{who} saw {ids:?}");
        }
        let with_filter =
            "SELECT id FROM docs WHERE id = 'orphan' ORDER BY emb <-> '[1,1,1,1]' LIMIT 1";
        assert!(projected_ids(&dir, "alice", with_filter).is_empty());
    }

    /// A narrowed table another table depends on cannot be replaced in a copy of the shared
    /// base, so that read builds a projection of its own: counted, and still correct
    /// (MEDULLA-ENGINE-PARITY-R008.2).
    #[test]
    fn a_narrowed_table_with_a_dependent_foreign_key_builds_its_own_projection_and_counts_it() {
        let dir = test_persist_dir();
        tenant_docs(&dir);
        let alice = authority("alice");
        let notes = TableSchema::new(
            "notes",
            vec![
                Column::new("note", ColumnType::Text, false, true),
                Column::new("doc_id", ColumnType::Text, true, false),
            ],
        )
        .with_constraints(vec![medulla_tables::schema::TableConstraint::ForeignKey {
            name: None,
            columns: vec!["doc_id".to_string()],
            ref_table: "docs".to_string(),
            ref_columns: vec!["id".to_string()],
            on_delete: medulla_tables::schema::RefAction::NoAction,
            on_update: medulla_tables::schema::RefAction::NoAction,
            deferrable: false,
            initially_deferred: false,
        }]);
        create_owned_table(&alice, &dir, &notes, false).unwrap();
        let sql = "SELECT id FROM docs ORDER BY emb <-> '[1,1,1,1]' LIMIT 2";

        // Alice's base holds `notes`, whose foreign key names `docs`: her narrowed read falls
        // back. Bob cannot select `notes`, so his base has no dependent and he layers.
        assert_eq!(projected_ids(&dir, "alice", sql), ["a1", "a2"]);
        assert_eq!(projection_cache_stats(&dir).fallback_builds, 1);
        assert_eq!(projected_ids(&dir, "bob", sql), ["b1", "b2"]);
        assert_eq!(projection_cache_stats(&dir).fallback_builds, 1);
        assert_eq!(projected_ids(&dir, "alice", sql), ["a1", "a2"]);
        assert_eq!(projection_cache_stats(&dir).fallback_builds, 2);

        // A read that narrows nothing shares the base and counts no fallback.
        let plain = "SELECT id FROM docs ORDER BY id";
        assert_eq!(projected_ids(&dir, "alice", plain), ["a1", "a2", "a3"]);
        assert_eq!(projected_ids(&dir, "alice", plain), ["a1", "a2", "a3"]);
        assert_eq!(projection_cache_stats(&dir).fallback_builds, 2);
    }

    /// `secrets`: alice's own indexed table, no grant, no row-level security.
    fn tenant_secrets(dir: &Path) {
        let alice = authority("alice");
        let schema = TableSchema::new(
            "secrets",
            vec![
                Column::new("id", ColumnType::Text, false, true),
                Column::new("emb", ColumnType::Vector(Some(4)), true, false),
            ],
        );
        create_owned_table(&alice, dir, &schema, false).unwrap();
        open_authorized_table(&alice, dir, "secrets", SqlPrivilege::Insert)
            .unwrap()
            .insert(&["id".to_string(), "emb".to_string()], &[row("s1", 2.0)])
            .unwrap();
        let tenant = sql_tables::tenant_table_store(alice.tenant_scope(), dir).unwrap();
        tenant
            .put_ann_index(&AnnIndexPlan {
                name: Some("secrets_emb".to_string()),
                table: "secrets".to_string(),
                column: "emb".to_string(),
                method: AnnMethod::Hnsw,
                metric: VectorMetric::L2,
                if_not_exists: false,
            })
            .unwrap();
        tenant
            .refresh_ann_generations(AnnRefreshPolicy::Immediate)
            .unwrap();
    }

    fn status_rows(dir: &Path, who: &str) -> Vec<Vec<Value>> {
        let sql = "SELECT index_name, state, indexed FROM information_schema.medulla_index_status \
                   ORDER BY index_name";
        projected_rows(dir, who, sql)
    }

    /// EH-352: the status relation is answered under the table ACL — a caller
    /// sees only the indexes of tables it may select, and no row count of a
    /// table under row-level security.
    #[test]
    fn the_index_status_relation_shows_only_what_the_caller_may_select() {
        let dir = test_persist_dir();
        tenant_docs(&dir);
        tenant_secrets(&dir);

        assert_eq!(
            status_rows(&dir, "bob"),
            vec![vec![json!("docs_emb"), json!("active"), Value::Null]],
            "bob may select docs only; its row count is RLS-withheld"
        );
        assert_eq!(
            status_rows(&dir, "alice"),
            vec![
                vec![json!("docs_emb"), json!("active"), Value::Null],
                vec![json!("secrets_emb"), json!("active"), json!(1)],
            ]
        );
        assert!(status_rows(&dir, "mallory").is_empty());
    }

    /// MEDULLA-FEDERATED-QUERY-R077.5: a `NEAREST` probe keeps only the visible rows whose
    /// entity id is a hit, and ranks their column text by the hit distance.
    // spec: MEDULLA-FEDERATED-QUERY-R077.5
    #[test]
    fn select_nearest_keeps_the_visible_hits_and_ranks_their_text() {
        use medulla_index_types::semantic_index::{
            SemanticDigest, SemanticSqlSourceIdentity, SqlColumnRef,
        };
        let dir = test_persist_dir();
        let alice = authority("alice");
        let schema = TableSchema::new(
            "notes",
            vec![
                Column::new("id", ColumnType::Text, false, true),
                Column::new("body", ColumnType::Text, true, false),
            ],
        );
        create_owned_table(&alice, &dir, &schema, false).unwrap();
        let columns = ["id".to_string(), "body".to_string()];
        let rows = vec![
            vec![json!("n1"), json!("alpha")],
            vec![json!("n2"), json!("beta")],
            vec![json!("n3"), json!("gamma")],
        ];
        open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Insert)
            .unwrap()
            .insert(&columns, &rows)
            .unwrap();
        let selector = SqlColumnRef {
            catalog_id: "tenant".into(),
            schema_id: "public".into(),
            table_id: "notes".into(),
            column_id: "body".into(),
        };
        let entity = |id: &str| {
            let row = vec![Cell::Text(id.to_string()), Cell::Text(String::new())];
            let digest = super::super::semantic_record_identity_digest(
                alice.tenant_scope(),
                &selector,
                &schema,
                &row,
                &[0],
            )
            .unwrap();
            SemanticSqlSourceIdentity::create(
                &selector,
                alice.tenant_scope(),
                SemanticDigest::from_bytes(digest),
            )
            .source_entity_id()
        };
        let probe = NearestProbe {
            table: "notes".into(),
            column: "body".into(),
            binding_id: selector.binding_id(),
            generation: 2,
            space: "model-digest".into(),
            // n3 is not a hit; an unknown entity matches no row.
            hits: vec![
                (entity("n2"), 0.1),
                (entity("n1"), 0.4),
                ("semantic-sql-source:absent".into(), 0.0),
            ],
        };
        let authorized =
            open_authorized_table(&alice, &dir, "notes", SqlPrivilege::Select).unwrap();
        let (kept, ranking) = authorized.select_nearest(&probe).unwrap();
        let texts: Vec<&Cell> = kept.iter().map(|row| &row[1]).collect();
        assert_eq!(texts.len(), 2, "{kept:?}");
        assert!(kept.iter().any(|row| row[1] == Cell::Text("alpha".into())));
        assert!(kept.iter().any(|row| row[1] == Cell::Text("beta".into())));
        assert_eq!(ranking.distances["beta"], f64::from(0.1_f32));
        assert_eq!(ranking.distances["alpha"], f64::from(0.4_f32));
        assert_eq!(
            ranking.explain,
            "VectorScan binding=binding:notes.body space=model-digest generation=2"
        );
        // Another caller with no grant on the table is refused before any probe is read.
        assert!(
            open_authorized_table(&authority("mallory"), &dir, "notes", SqlPrivilege::Select)
                .is_err()
        );
    }
}
