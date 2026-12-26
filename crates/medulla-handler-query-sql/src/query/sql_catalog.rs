use super::*;

pub async fn exec_sql_property_graph(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    sql_method: Method,
    store: &medulla_table_store::tables::TableStore,
    read_store: &medulla_table_store::tables::TableStore,
    read_core: &Arc<GraphCore>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    match kind {
        K::PropertyGraphDdlRequiresCatalogAdmission(_) => {
            exec_sql_property_graph_ddl(req_id, scope, sql_method, store).await
        }
        K::PropertyGraphPrivilegeRequiresCatalogAdmission(_) => {
            exec_sql_property_graph_privilege(req_id, scope, sql_method, store).await
        }
        K::GraphTableReadRequiresCatalogAdmission(query) => {
            exec_sql_graph_table_read(req_id, read_store.clone(), read_core.clone(), query).await
        }
        _ => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: read routed to write path".to_string(),
        ),
    }
}

/// Bind a property-graph privilege change to the current object identity before
/// the shared transaction authorizer checks owner/admin authority and commits.
#[cfg(feature = "query")]
pub async fn exec_sql_property_graph_privilege(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    sql_method: Method,
    store: &medulla_table_store::tables::TableStore,
) -> Response {
    let Method::Sql { query, .. } = &sql_method else {
        return Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: property-graph privilege change needs its SQL text"
                .to_string(),
        );
    };
    let statement = match medulla_sql_lang::sql::pgq::parse_property_graph_privilege(query) {
        Ok(statement) => statement,
        Err(error) => return Response::err(req_id, sql_refusal(error)),
    };
    let record = match store.property_graph(scope.tenant_scope, &statement.name) {
        Ok(Some(record)) => record,
        Ok(None) => {
            return Response::err(
                req_id,
                sql_refusal(medulla_server_auth::sql_catalog_acl::ACCESS_DENIED),
            );
        }
        Err(error) => return Response::err(req_id, sql_refusal(error)),
    };
    let (op, tag) = medulla_table_catalog::PropertyGraphTxnOp::from_privilege_statement(
        statement,
        scope.tenant_scope,
        record.object_id,
    );
    let mut txn = medulla_table_catalog::TableTxn::new();
    txn.push(medulla_table_catalog::TxnOp::PropertyGraphDdl(op));
    commit_sql_catalog_txn(req_id, scope, sql_method.clone(), store, txn, tag).await
}

/// Commit one `CREATE`/`ALTER`/`DROP PROPERTY GRAPH` through the SQL catalog
/// MutationBatch kernel every other catalog DDL commits through.
#[cfg(feature = "query")]
pub async fn exec_sql_property_graph_ddl(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    sql_method: Method,
    store: &medulla_table_store::tables::TableStore,
) -> Response {
    let Method::Sql { query, .. } = &sql_method else {
        return Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: property-graph DDL needs its SQL text".to_string(),
        );
    };
    let actor = scope.caller.unwrap_or(scope.tenant_scope).to_string();
    let statement =
        match medulla_sql_lang::sql::pgq::parse_property_graph_ddl(query, scope.tenant_scope) {
            Ok(statement) => statement,
            Err(error) => return Response::err(req_id, sql_refusal(error)),
        };
    let (op, tag) = medulla_table_catalog::PropertyGraphTxnOp::from_statement(statement, &actor);
    let mut txn = medulla_table_catalog::TableTxn::new();
    txn.push(medulla_table_catalog::TxnOp::PropertyGraphDdl(op));
    commit_sql_catalog_txn(req_id, scope, sql_method.clone(), store, txn, tag).await
}

/// Execute a SQL/PGQ `GRAPH_TABLE` read.
///
/// The read store is the same per-request authorized projection used for plain
/// SQL reads. It contains a property-graph definition only when the caller has
/// graph SELECT and SELECT/RLS access to every pinned base table, so lowering
/// cannot bypass the tenant catalog's source authorization.
///
/// Lowering runs on the blocking pool, exactly like every other SQL read on
/// this route (`handle_sql`'s read arm, `exec_sql_write_insert_select`, and the
/// pgwire `run_read` path all wrap their call the same way). `medulla_query`'s
/// executor builds and `block_on`s its OWN current-thread runtime, which panics
/// with "Cannot start a runtime from within a runtime" if it is entered from a
/// reactor worker -- so calling it inline here made every `GRAPH_TABLE` query
/// panic rather than answer.
#[cfg(feature = "query")]
pub async fn exec_sql_graph_table_read(
    req_id: u64,
    store: medulla_table_store::tables::TableStore,
    read_core: Arc<GraphCore>,
    query: medulla_sql_lang::sql::pgq::GraphTableQuery,
) -> Response {
    let rows = compute_off_lock(req_id, move || graph_table_rows(&store, &read_core, &query)).await;
    match rows {
        Ok(Ok(typed)) => typed_sql_response(req_id, typed, Vec::new()),
        Ok(Err(error)) => Response::err(req_id, sql_refusal(error)),
        Err(response) => response,
    }
}

#[cfg(feature = "query")]
pub fn graph_table_rows(
    store: &medulla_table_store::tables::TableStore,
    read_core: &Arc<GraphCore>,
    query: &medulla_sql_lang::sql::pgq::GraphTableQuery,
) -> Result<medulla_sql_lang::sql::typed_result::TypedQueryResult, String> {
    // The authorized projection re-admits visible graphs under its own private
    // index scope. Resolve and lower against that scope rather than the source
    // tenant name, which intentionally is not copied into the projection.
    let projection_scope = store.index_scope();
    // A graph absent from this caller's authorized projection resolves exactly
    // like a graph that does not exist; the raw tenant catalog is never read.
    let record = store
        .property_graph(projection_scope, &query.graph)?
        .ok_or_else(|| {
            format!(
                "property graph `{}` does not exist",
                query.graph.leaf().value()
            )
        })?;
    // Read-time proof that every pinned base relation still has its admitted
    // schema digest -- defence in depth behind the base-DDL fence.
    store.verify_property_graph_dependencies(&record)?;
    medulla_sql::sql::exec_graph_table_typed_with_tables(
        &read_core.analysis_snapshot(),
        store,
        query,
        &record.accepted_definition,
        projection_scope,
    )
}

/// A scalar cell (from a resolved SELECT row) coerced to the string node-id form the
/// engine stores (CONCEPT:MEDULLA-KG.query.insert-into-nodes-select/047).
#[cfg(feature = "query")]
pub fn cell_to_node_id(v: &serde_json::Value) -> Result<String, String> {
    match v {
        serde_json::Value::String(s) => Ok(s.clone()),
        serde_json::Value::Number(n) => Ok(n.to_string()),
        serde_json::Value::Bool(b) => Ok(b.to_string()),
        serde_json::Value::Null => Err("resolved a NULL `id` for a node write".to_string()),
        other => Err(format!("`id` must be a scalar, got {other}")),
    }
}

/// Build a `QueryResult`-shaped write ack and map the off-lock outcome (CONCEPT:MEDULLA-KG.query.mirrors-pgwire).
#[cfg(feature = "query")]
pub fn sql_write_ack(
    req_id: u64,
    tag: &str,
    outcome: Result<Result<usize, String>, Response>,
) -> Response {
    match outcome {
        Ok(Ok(n)) => {
            let row = match msgpack_bytes(&vec![serde_json::Value::from(n as u64)]) {
                Ok(row) => row,
                Err(error) => return Response::err(req_id, error),
            };
            let result = medulla_protocol_contracts::support_01::QueryResult {
                columns: vec![tag.to_string()],
                rows: vec![row],
                warnings: Vec::new(),
            };
            dynamic_response::<query_results::Sql, _>(req_id, &result)
        }
        Ok(Err(msg)) => Response::err(req_id, msg),
        Err(resp) => resp,
    }
}

/// Commit the SQL catalog mutation inside the source-authority guard. Keeping this
/// synchronous helper separate leaves the async coordinator with one blocking
/// closure and keeps the authority callback at one nesting level.
#[cfg(feature = "query")]
struct SqlCatalogWork<'a> {
    req_id: u64,
    tenant_scope: &'a str,
    graph_name: &'a str,
    caller: Option<&'a str>,
    authority: &'a medulla_server_request_context::carrier::CarrierAuthority,
    persist_dir: &'a std::path::Path,
    store: &'a medulla_table_store::tables::TableStore,
    txn: &'a mut medulla_table_catalog::TableTxn,
    sql_method: &'a Method,
    wire: Option<&'a Arc<dyn medulla_server_ops::api::query_txn::WireApi>>,
}

#[cfg(feature = "query")]
fn commit_sql_catalog_work(work: SqlCatalogWork<'_>) -> Result<usize, String> {
    let SqlCatalogWork {
        req_id,
        tenant_scope,
        graph_name,
        caller,
        authority,
        persist_dir,
        store,
        txn,
        sql_method,
        wire,
    } = work;
    let Some(wire) = wire else {
        return Err("INTERNAL: wire seam is not installed".to_string());
    };
    let batch_id = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "sql-catalog",
        authority.owner_scope(),
        authority.idempotency_key(),
    );
    let created_at_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|duration| duration.as_millis() as u64)
        .unwrap_or(0);
    medulla_server_auth::sql_catalog_acl::with_source_authority_write(
        persist_dir,
        authority,
        |source| {
            let expected_version = store.mutation_version(tenant_scope, graph_name)?;
            let batch =
                medulla_server_batch_compile::batch_compile::compile::compile_opaque_method(
                    medulla_server_batch_compile::batch_compile::compile::CompileBatch {
                        status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                        batch_id: &batch_id,
                        request_id: req_id,
                        attempt_nonce: authority.attempt_nonce(),
                        principal: caller,
                        tenant: tenant_scope,
                        graph: graph_name,
                        placement_epoch: 0,
                        idempotency_key: authority.idempotency_key(),
                        expected_graph_version: Some(expected_version),
                        fencing_token: None,
                        created_at_ms,
                        default_surface:
                            medulla_mutation_types::mutation_scope::MutationSurface::Query,
                        authoritative_state: None,
                    },
                    sql_method,
                    medulla_mutation_types::mutation_scope::MutationSurface::Query,
                    medulla_mutation_types::mutation_scope::DurabilityDomain::SqlCatalog,
                    "sql_catalog_operation",
                )?;
            let committed_replay = wire
                .committed_sql_replay_receipt(store, authority, &batch)?
                .is_some();
            let created_tables = wire.authorize_table_txn(source, store, txn, committed_replay)?;
            let committed = match store.commit_txn_batch(txn, &batch, created_at_ms) {
                Ok(committed) => committed.record,
                Err(message) if message.contains("IDEMPOTENCY_CONFLICT") => wire
                    .committed_sql_replay_receipt(store, authority, &batch)?
                    .ok_or(message)?,
                Err(message) => return Err(message),
            };
            let owner_operation_id =
                medulla_server_auth::sql_catalog_acl::stable_source_operation_id(&batch_id);
            for schema in &created_tables {
                medulla_server_auth::sql_catalog_acl::register_owner_after_create_in(
                    source,
                    &schema.name,
                    owner_operation_id,
                )
                .map_err(|error| format!("SQL_OWNER_REPAIR_PENDING: {error}"))?;
            }
            let bytes = committed
                .result_msgpack
                .as_deref()
                .ok_or_else(|| "committed SQL MutationBatch has no result".to_string())?;
            medulla_types::msgpack::decode_bounded::<usize>(
                bytes,
                medulla_types::msgpack::MsgpackLimits::new(64, 1, 1),
            )
            .map_err(|_| "committed SQL result is corrupt".to_string())
        },
    )
}

/// SQL catalog/table native coordinator. The user-table rows/catalog, terminal
/// MutationBatch record, SQL-domain OCC/fence, idempotency result and outbox land
/// in one tenant-scoped SQL-catalog transaction. Query text and parameters are represented
/// only by a SHA-256 operation digest in durable metadata.
#[cfg(feature = "query")]
pub async fn commit_sql_catalog_txn(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    sql_method: Method,
    store: &medulla_table_store::tables::TableStore,
    txn: medulla_table_catalog::TableTxn,
    tag: &'static str,
) -> Response {
    let SqlWriteScope {
        graph_name,
        tenant_scope,
        caller,
        authority,
        persist_dir,
        wire,
    } = scope;
    let wire = wire.cloned();
    let tenant_scope = tenant_scope.to_string();
    let graph_name = graph_name.to_string();
    let caller = caller.map(ToOwned::to_owned);
    let authority = authority.clone();
    let persist_dir = persist_dir.to_path_buf();
    let store = store.clone();
    let mut txn = txn;
    let outcome = compute_off_lock(req_id, move || {
        commit_sql_catalog_work(SqlCatalogWork {
            req_id,
            tenant_scope: &tenant_scope,
            graph_name: &graph_name,
            caller: caller.as_deref(),
            authority: &authority,
            persist_dir: &persist_dir,
            store: &store,
            txn: &mut txn,
            sql_method: &sql_method,
            wire: wire.as_ref(),
        })
    })
    .await;
    sql_write_ack(req_id, tag, outcome)
}

/// Resolve the node ids a WHERE selects (CONCEPT:MEDULLA-KG.query.mirrors-pgwire). `Id` is the fast path (the
/// node if it exists); `Predicate` (CONCEPT:MEDULLA-KG.query.compound-predicate-decode) scans the node store once,
/// decodes each blob to a row map (with the synthetic `id` column injected) and
/// evaluates the compound predicate. The matched ids are re-checked under the write
/// guard by the caller (`compare_and_set_fields_if`/`remove_node_if`).
#[cfg(feature = "query")]
pub fn matched_node_ids(
    core: &GraphCore,
    selector: &medulla_sql_lang::sql::classify::WhereEq,
) -> Vec<String> {
    match selector {
        medulla_sql_lang::sql::classify::WhereEq::Id(id) => {
            if core.has_node(id) {
                vec![id.clone()]
            } else {
                Vec::new()
            }
        }
        medulla_sql_lang::sql::classify::WhereEq::Predicate { pred, .. } => {
            let mut out = Vec::new();
            for (id, blob) in core.get_nodes() {
                if let Ok(mut obj) = medulla_types::msgpack::decode_property_object(&blob) {
                    obj.entry("id".to_string())
                        .or_insert_with(|| serde_json::Value::String(id.clone()));
                    if pred.eval(&obj) {
                        out.push(id);
                    }
                }
            }
            out
        }
    }
}

/// Shared parser-to-catalog conversion owned by `medulla-query`. Keep the historical
/// local name because `sql_write` imports this module's helpers, while the
/// implementation itself has one canonical owner for every SQL transport.
#[cfg(feature = "query")]
use medulla_sql::columns_from_defs as to_store_columns;

/// Lower a decoded `ALTER TABLE` action into the shared transactional table-store
/// operation. The SQL native coordinator can then apply the catalog change and its
/// MutationBatch metadata in one redb transaction.
#[cfg(feature = "query")]
pub fn alter_table_txn_op(
    plan: medulla_sql_lang::sql::classify::AlterTablePlan,
) -> Result<medulla_table_catalog::TxnOp, String> {
    use medulla_sql_lang::sql::classify::AlterTableAction as A;
    match plan.action {
        A::AddColumn(col) => {
            let columns = to_store_columns(std::slice::from_ref(&col))?;
            let column = columns.into_iter().next().ok_or("ALTER TABLE: no column")?;
            Ok(medulla_table_catalog::TxnOp::AddColumn {
                table: plan.name,
                column,
            })
        }
        A::DropColumn { column, if_exists } => Ok(medulla_table_catalog::TxnOp::DropColumn {
            table: plan.name,
            column,
            if_exists,
        }),
        A::RenameColumn { from, to } => Ok(medulla_table_catalog::TxnOp::RenameColumn {
            table: plan.name,
            from,
            to,
        }),
        A::RenameTable { new_name } => Ok(medulla_table_catalog::TxnOp::RenameTable {
            table: plan.name,
            new_name,
        }),
        A::AlterColumnType { column, new_type } => {
            let ty = medulla_tables::schema::ColumnType::parse(&new_type)?;
            Ok(medulla_table_catalog::TxnOp::AlterColumnType {
                table: plan.name,
                column,
                new_type: ty,
            })
        }
        A::DropConstraint {
            constraint,
            if_exists,
        } => Ok(medulla_table_catalog::TxnOp::DropConstraint {
            table: plan.name,
            constraint,
            if_exists,
        }),
        // MEDULLA-DURABLE-KERNEL-R035.2: pg_restore replays `pg_dump`'s
        // `ALTER TABLE … ADD CONSTRAINT …` through the same op the store's
        // `add_constraint` serves (it re-validates existing rows).
        A::AddConstraint(constraint) => Ok(medulla_table_catalog::TxnOp::AddConstraint {
            table: plan.name,
            constraint,
        }),
    }
}

/// The key of the view `narrow_view` makes. A read without a verified authority holds no
/// marking, and its key can not meet one of a verified read.
#[cfg(all(
    feature = "security",
    any(feature = "query", feature = "cypher", feature = "graphql")
))]
fn view_key(
    caller: &str,
    rls: &medulla_isolation::isolation::IsolationLayer,
    authority: Option<&GraphReadAuthority>,
) -> String {
    authority.map_or_else(|| rls.read_key(caller), GraphReadAuthority::view_cache_key)
}

/// The per-(actor,version) `FilteredViewCache` probe-then-build used by every
/// `result-cache` MISS across the Sql/UnifiedQuery/Uql/GraphQl/
/// CypherQuery arms (mirrors `rls_snapshot` below, which is the SAME idiom for a
/// `not(result-cache)` build) — pure extract-method out of each of those arms'
/// bodies, no behaviour change. The `not(feature = "security")` fallback
/// (`core.analysis_snapshot_versioned()`, no filtering) stays inline at each call
/// site — it is a single unbranched call, so extracting it here would only add an
/// indirection, not remove any complexity.
#[cfg(all(
    feature = "result-cache",
    any(feature = "query", feature = "cypher", feature = "graphql")
))]
pub fn versioned_rls_snapshot(
    core: &Arc<GraphCore>,
    caller: &str,
    rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    authority: Option<&GraphReadAuthority>,
) -> (Arc<medulla_graph_core::graph::GraphView>, u64) {
    let reader = view_key(caller, rls, authority);
    let probe_version = core.version();
    match core.cached_filtered_view(&reader, probe_version) {
        Some(cached) => (cached, probe_version),
        None => {
            let generation = core.filtered_view_cache_generation();
            let (mut fresh, built_version) = core.analysis_snapshot_versioned();
            medulla_server_request_context::row_sight::narrow_view(
                authority, rls, caller, &mut fresh,
            );
            let fresh = Arc::new(fresh);
            core.put_cached_filtered_view(reader, built_version, generation, fresh.clone());
            (fresh, built_version)
        }
    }
}

/// Produce the off-lock `GraphView` the query planner consumes, with per-agent
/// Row-Level Security applied IN the read/plan path (CONCEPT:MEDULLA-KG.sharding.row-level-security). Under the
/// `security` feature the owned snapshot is filtered down to the rows `caller` may
/// see BEFORE it reaches any query surface (SQL/Cypher/unified), so no surface can
/// exfiltrate a forbidden row. Without the feature this is exactly
/// `core.analysis_snapshot()` (zero overhead, behavior unchanged). Used on the
/// `not(result-cache)` path; with the result cache the same `filter_view` is applied
/// inline on the versioned snapshot so the version pairs atomically with the filter.
#[cfg(all(
    any(feature = "query", feature = "cypher", feature = "graphql"),
    not(feature = "result-cache")
))]
pub fn rls_snapshot(
    core: &Arc<GraphCore>,
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<&GraphReadAuthority>,
) -> Arc<medulla_graph_core::graph::GraphView> {
    // perf/row-visibility-index (B-sweep): this ONE helper backs FIVE `Method`
    // arms in a `not(result-cache)` build (Sql/UnifiedQuery/Uql/
    // GraphQl/CypherQuery — every `rls_snapshot(...)` call site in this file), so
    // wiring the per-(actor,version) `FilteredViewCache` here amortizes the
    // per-node RLS decode for all of them in one place, mirroring EXACTLY
    // `Method::CypherQuery`'s own result-cache-build probe-then-build shape
    // above (same cache, same RLS-safety argument: keyed by (actor, version),
    // never a cross-actor share, invalidated on every whole-image transition
    // alongside `project_core`'s own cache).
    //
    // ONE deliberate difference from that reference implementation:
    // `analysis_snapshot_versioned` (an atomically-paired (view, version) read
    // under one topology lock) is itself gated `feature = "result-cache"` — and
    // this whole function only compiles when `result-cache` is OFF — so it is
    // unavailable here. `probe_version` is instead read via a separate
    // `core.version()` call BEFORE building the plain `analysis_snapshot()`,
    // exactly the same "captured before the scan so the stamp is a safe LOWER
    // BOUND" idiom `get_nodes_by_label_page` already documents for its own
    // index stamp: a concurrent write racing between the two reads can only
    // make the snapshot reflect content NEWER than `probe_version` claims,
    // never older. Since `GraphCore::version()` is monotonic, no future caller
    // ever probes at that same (now-stale) version again, so a mis-stamped
    // entry is simply orphaned (an inert cache slot, evicted eventually by
    // LRU) — never served to a caller who didn't ask for exactly that version.
    // The unsafe direction (reading version AFTER the snapshot, which could
    // label OLDER content with a NEWER version and later serve a stale RLS
    // decision to a caller who has since had access revoked) is never taken.
    #[cfg(feature = "security")]
    {
        let reader = view_key(caller, rls, authority);
        let probe_version = core.version();
        if let Some(cached) = core.cached_filtered_view(&reader, probe_version) {
            return cached;
        }
        let generation = core.filtered_view_cache_generation();
        let mut fresh = core.analysis_snapshot();
        medulla_server_request_context::row_sight::narrow_view(authority, rls, caller, &mut fresh);
        let fresh = Arc::new(fresh);
        core.put_cached_filtered_view(reader, probe_version, generation, fresh.clone());
        fresh
    }
    #[cfg(not(feature = "security"))]
    {
        Arc::new(core.analysis_snapshot())
    }
}

/// ⚠ THE RLS-AWARE RESULT-CACHE KEY (CONCEPT:MEDULLA-KG.coordination.distributed-cache-coherence × KG-2.231 — the headline
/// reconciliation). RLS makes a query's RESULT agent-specific: agent A and agent B
/// running the SAME query text see DIFFERENT rows (A cannot see B's private nodes).
/// The result cache is keyed by `(query-hash, version)`; if that hash ignored the
/// caller, agent A's cached (A-filtered) result could be served to agent B for the
/// same query text — a cross-agent data leak.
///
/// The caller's RLS context is always folded into the hash
/// `kind` so a different caller keys to a different cache slot. `IsolationLayer::read_key`
/// is the complete RLS visibility key: `filter_view`/`can_see_row` resolve a row's
/// visibility from the caller's agent_id and its registered identity (System role,
/// managed agents, teams, roles), and the key holds both. Two requests with the same key
/// get the byte-identical filtered view, and an answer computed before a change of the
/// caller's rights is not served after it. A verified read adds its tenant, principal and
/// markings (`GraphReadAuthority::view_cache_key`), because its answer is narrowed by them too. A build without the `security` feature uses the plain `(kind, payload)`.
#[cfg(all(
    feature = "result-cache",
    any(feature = "query", feature = "cypher", feature = "graphql")
))]
pub fn rls_cache_hash(
    kind: &str,
    payload: &[u8],
    #[cfg(feature = "security")] caller: &str,
    #[cfg(feature = "security")] rls: &Arc<medulla_isolation::isolation::IsolationLayer>,
    #[cfg(feature = "security")] authority: Option<&GraphReadAuthority>,
) -> u128 {
    #[cfg(feature = "security")]
    {
        let reader =
            authority.map_or_else(|| rls.read_key(caller), GraphReadAuthority::view_cache_key);
        let salted_kind = format!("rls:{reader}:{kind}");
        ResultCache::hash_query(&salted_kind, payload)
    }
    #[cfg(not(feature = "security"))]
    {
        ResultCache::hash_query(kind, payload)
    }
}
