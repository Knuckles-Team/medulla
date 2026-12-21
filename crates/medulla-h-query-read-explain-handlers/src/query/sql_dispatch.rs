use super::*;

#[cfg(feature = "query")]
struct SqlDispatchCtx<'a> {
    req_id: u64,
    scope: SqlWriteScope<'a>,
    sql_method: Method,
    core: &'a Arc<GraphCore>,
    store: &'a medulla_table_store::tables::TableStore,
    read_core: Arc<GraphCore>,
    authorized_read_store: Option<medulla_server_auth::sql_catalog_acl::AuthorizedReadStore>,
}

#[cfg(feature = "query")]
fn sql_needs_source_read(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(
        kind,
        K::InsertSelect(_)
            | K::CreateMatView(_)
            | K::RefreshMatView { .. }
            | K::InsertNodesSelect(_)
            | K::UpdateNodesJoin(_)
            | K::DeleteNodesJoin(_)
            | K::GraphTableReadRequiresCatalogAdmission(_)
    )
}

#[cfg(feature = "query")]
async fn authorized_sql_read_store(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    kind: &medulla_sql_lang::sql::classify::StatementKind,
) -> Result<Option<medulla_server_auth::sql_catalog_acl::AuthorizedReadStore>, Response> {
    if !sql_needs_source_read(kind) {
        return Ok(None);
    }
    let authority = scope.authority.clone();
    let persist_dir = scope.persist_dir.to_path_buf();
    let authorized = match compute_off_lock(req_id, move || {
        medulla_server_auth::sql_catalog_acl::authorized_read_store(&authority, &persist_dir)
    })
    .await
    {
        Ok(Ok(store)) => store,
        Ok(Err(error)) => return Err(Response::err(req_id, sql_refusal(error))),
        Err(response) => return Err(response),
    };
    Ok(Some(authorized))
}

#[cfg(feature = "query")]
fn sql_is_graph_statement(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(
        kind,
        K::InsertNodes(_)
            | K::UpdateNodes(_)
            | K::DeleteNodes(_)
            | K::InsertNodesSelect(_)
            | K::UpdateNodesJoin(_)
            | K::DeleteNodesJoin(_)
    )
}

#[cfg(feature = "query")]
pub async fn exec_sql_write(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    read_authority: &GraphReadAuthority,
    sql_method: Method,
    core: &Arc<GraphCore>,
    store: &medulla_table_store::tables::TableStore,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    let read_core = read_authority.project_core(core);
    let authorized_read_store = match authorized_sql_read_store(req_id, scope, &kind).await {
        Ok(result) => result,
        Err(response) => return response,
    };
    let dispatch = SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        core,
        store,
        read_core,
        authorized_read_store,
    };
    if sql_is_graph_statement(&kind) {
        exec_sql_graph_statement(dispatch, kind).await
    } else {
        exec_sql_catalog_statement(dispatch, kind).await
    }
}

#[cfg(feature = "query")]
async fn exec_sql_graph_statement(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        core,
        read_core,
        authorized_read_store,
        store,
        ..
    } = ctx;
    let read_store = authorized_read_store.as_ref().map_or(
        store,
        medulla_server_auth::sql_catalog_acl::AuthorizedReadStore::store,
    );
    match kind {
        K::InsertNodes(ins) => exec_sql_write_insert_nodes(req_id, core, &read_core, ins).await,
        K::UpdateNodes(upd) => {
            exec_sql_write_update_nodes(req_id, core, read_core.clone(), upd).await
        }
        K::DeleteNodes(del) => {
            exec_sql_write_delete_nodes(req_id, core, read_core.clone(), del).await
        }
        K::InsertNodesSelect(ins) => {
            exec_sql_write_insert_nodes_select(req_id, core, read_core, read_store, ins).await
        }
        K::UpdateNodesJoin(upd) => {
            exec_sql_write_update_nodes_join(req_id, core, &read_core, read_store, upd).await
        }
        K::DeleteNodesJoin(del) => {
            exec_sql_write_delete_nodes_join(req_id, core, &read_core, read_store, del).await
        }
        _ => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: unsupported graph write".to_string(),
        ),
    }
}

#[cfg(feature = "query")]
async fn commit_catalog_op(
    req_id: u64,
    scope: SqlWriteScope<'_>,
    sql_method: Method,
    store: &medulla_table_store::tables::TableStore,
    op: medulla_table_catalog::TxnOp,
    tag: &'static str,
) -> Response {
    let mut txn = medulla_table_catalog::TableTxn::new();
    txn.push(op);
    commit_sql_catalog_txn(req_id, scope, sql_method, store, txn, tag).await
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_statement(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    if sql_catalog_table_kind(&kind) {
        return exec_sql_catalog_table(ctx, kind).await;
    }
    if sql_catalog_insert_kind(&kind) {
        return exec_sql_catalog_insert(ctx, kind).await;
    }
    if sql_catalog_row_kind(&kind) {
        return exec_sql_catalog_row(ctx, kind).await;
    }
    if sql_catalog_matview_kind(&kind) {
        return exec_sql_catalog_matview(ctx, kind).await;
    }
    if sql_catalog_drop_kind(&kind) {
        return exec_sql_catalog_drop(ctx, kind).await;
    }
    if sql_catalog_create_kind(&kind) {
        return exec_sql_catalog_create(ctx, kind).await;
    }
    exec_sql_catalog_terminal(ctx, kind).await
}

#[cfg(feature = "query")]
fn sql_catalog_table_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(kind, K::CreateTable(_) | K::AlterTable(_))
}

#[cfg(feature = "query")]
fn sql_catalog_insert_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(kind, K::InsertTable(_) | K::InsertSelect(_))
}

#[cfg(feature = "query")]
fn sql_catalog_row_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(kind, K::UpdateTable(_) | K::DeleteTable(_))
}

#[cfg(feature = "query")]
fn sql_catalog_matview_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(
        kind,
        K::CreateMatView(_) | K::RefreshMatView { .. } | K::DropMatView { .. }
    )
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_matview(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        read_core,
        authorized_read_store,
        ..
    } = ctx;
    let read_store = authorized_read_store.as_ref().map_or(
        store,
        medulla_server_auth::sql_catalog_acl::AuthorizedReadStore::store,
    );
    sql_matview::exec_sql_matview(
        req_id, scope, sql_method, read_core, store, read_store, kind,
    )
    .await
}

#[cfg(feature = "query")]
fn sql_catalog_drop_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(
        kind,
        K::DropTable(_)
            | K::DropView(_)
            | K::DropExtension { .. }
            | K::DropSequence { .. }
            | K::DropTrigger { .. }
            | K::DropFunction(_)
            | K::DropIndex { .. }
    )
}

#[cfg(feature = "query")]
fn sql_catalog_create_kind(kind: &medulla_sql_lang::sql::classify::StatementKind) -> bool {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    matches!(
        kind,
        K::CreateView(_)
            | K::CreateExtension { .. }
            | K::CreateSequence { .. }
            | K::CreateTrigger(_)
            | K::CreateFunction(_)
            | K::CreateAnnIndex(_)
            | K::CreateIndex(_)
            | K::CreateHypertable(_)
            | K::CreateContinuousAggregate(_)
    )
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_table(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        ..
    } = ctx;
    match kind {
        K::CreateTable(plan) => {
            exec_sql_write_create_table(req_id, scope, sql_method, store, plan).await
        }
        K::AlterTable(plan) => {
            exec_sql_write_alter_table(req_id, scope, sql_method, store, plan).await
        }
        _ => unreachable!("catalog table statement was classified before dispatch"),
    }
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_insert(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        read_core,
        authorized_read_store,
        ..
    } = ctx;
    let read_store = authorized_read_store.as_ref().map_or(
        store,
        medulla_server_auth::sql_catalog_acl::AuthorizedReadStore::store,
    );
    match kind {
        K::InsertTable(ins) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::Insert {
                    table: ins.table,
                    col_order: ins.columns,
                    rows: ins.rows,
                },
                "INSERT",
            )
            .await
        }
        K::InsertSelect(ins) => {
            exec_sql_write_insert_select(
                req_id, scope, sql_method, read_core, store, read_store, ins,
            )
            .await
        }
        _ => unreachable!("catalog insert statement was classified before dispatch"),
    }
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_row(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        ..
    } = ctx;
    match kind {
        K::UpdateTable(upd) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::Update {
                    table: upd.table,
                    set: upd.set,
                    selector: upd.selector.pred,
                },
                "UPDATE",
            )
            .await
        }
        K::DeleteTable(del) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::Delete {
                    table: del.table,
                    selector: del.selector.pred,
                },
                "DELETE",
            )
            .await
        }
        _ => unreachable!("catalog row statement was classified before dispatch"),
    }
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_drop(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        ..
    } = ctx;
    match kind {
        K::DropTable(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropTable {
                    name: plan.name,
                    if_exists: plan.if_exists,
                },
                "DROP TABLE",
            )
            .await
        }
        K::DropView(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropView {
                    name: plan.name,
                    if_exists: plan.if_exists,
                },
                "DROP VIEW",
            )
            .await
        }
        K::DropExtension { name, if_exists } => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropExtension { name, if_exists },
                "DROP EXTENSION",
            )
            .await
        }
        K::DropTrigger { name, table } => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropTrigger { table, name },
                "DROP TRIGGER",
            )
            .await
        }
        K::DropSequence { name, if_exists } => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropSequence { name, if_exists },
                "DROP SEQUENCE",
            )
            .await
        }
        K::DropFunction(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::DropFunction {
                    name: plan.name,
                    if_exists: plan.if_exists,
                },
                "DROP FUNCTION",
            )
            .await
        }
        K::DropIndex { name, if_exists } => {
            let visible = medulla_server_auth::sql_catalog_acl::alterable_index_table(
                scope.authority,
                scope.persist_dir,
                &name,
            );
            let op = match visible {
                Ok(Some(table)) => {
                    medulla_table_catalog::IndexCatalogTxnOp::DropIndex { table, name }
                }
                Ok(None) if if_exists => return sql_write_ack(req_id, "DROP INDEX", Ok(Ok(0))),
                Ok(None) => {
                    return Response::err(
                        req_id,
                        format!("INVALID_ARGUMENT: SQL error: index `{name}` does not exist"),
                    )
                }
                Err(error) => return Response::err(req_id, sql_refusal(error)),
            };
            let op = medulla_table_catalog::TxnOp::IndexCatalog(op);
            commit_catalog_op(req_id, scope, sql_method, store, op, "DROP INDEX").await
        }
        _ => unreachable!("catalog drop statement was classified before dispatch"),
    }
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_create(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        store,
        ..
    } = ctx;
    match kind {
        K::CreateView(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateView {
                    name: plan.name,
                    select_sql: plan.select_sql,
                    or_replace: plan.or_replace,
                },
                "CREATE VIEW",
            )
            .await
        }
        K::CreateExtension {
            name,
            if_not_exists,
        } => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateExtension {
                    name,
                    if_not_exists,
                },
                "CREATE EXTENSION",
            )
            .await
        }
        K::CreateTrigger(plan) => {
            let spec = match medulla_table_store::tables::resolve_trigger_spec(
                scope.persist_dir,
                &plan.table,
                &plan.name,
                plan.timing,
                plan.events,
                &plan.machine_id,
            ) {
                Ok(spec) => spec,
                Err(error) => return Response::err(req_id, error),
            };
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateTrigger { spec },
                "CREATE TRIGGER",
            )
            .await
        }
        K::CreateSequence { def, if_not_exists } => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateSequence { def, if_not_exists },
                "CREATE SEQUENCE",
            )
            .await
        }
        K::CreateFunction(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateFunction {
                    function: plan.func,
                    or_replace: plan.or_replace,
                },
                "CREATE FUNCTION",
            )
            .await
        }
        K::CreateIndex(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::IndexCatalog(
                    medulla_table_catalog::IndexCatalogTxnOp::PutSecondaryIndex { plan },
                ),
                "CREATE INDEX",
            )
            .await
        }
        K::CreateAnnIndex(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::IndexCatalog(
                    medulla_table_catalog::IndexCatalogTxnOp::PutAnnIndex { plan },
                ),
                "CREATE INDEX",
            )
            .await
        }
        K::CreateHypertable(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::IndexCatalog(
                    medulla_table_catalog::IndexCatalogTxnOp::PutHypertable { plan },
                ),
                "CREATE TABLE",
            )
            .await
        }
        K::CreateContinuousAggregate(plan) => {
            commit_catalog_op(
                req_id,
                scope,
                sql_method,
                store,
                medulla_table_catalog::TxnOp::CreateView {
                    name: plan.name,
                    select_sql: plan.select_sql,
                    or_replace: true,
                },
                "CREATE MATERIALIZED VIEW",
            )
            .await
        }
        _ => unreachable!("catalog create statement was classified before dispatch"),
    }
}

#[cfg(feature = "query")]
enum SqlCatalogTerminalClass {
    TransactionControl,
    SessionReset,
    CopyIn,
    LockTable,
    PropertyGraph,
    Misclassified,
}

#[cfg(feature = "query")]
fn classify_sql_catalog_terminal(
    kind: &medulla_sql_lang::sql::classify::StatementKind,
) -> SqlCatalogTerminalClass {
    use medulla_sql_lang::sql::classify::StatementKind as K;
    match kind {
        K::Begin | K::Commit | K::Rollback => SqlCatalogTerminalClass::TransactionControl,
        K::DiscardAll => SqlCatalogTerminalClass::SessionReset,
        K::CopyIn(_) | K::CopyOut(_) => SqlCatalogTerminalClass::CopyIn,
        K::LockTable => SqlCatalogTerminalClass::LockTable,
        K::Read
        | K::Explain
        | K::PropertyGraphDdlRequiresCatalogAdmission(_)
        | K::PropertyGraphPrivilegeRequiresCatalogAdmission(_)
        | K::GraphTableReadRequiresCatalogAdmission(_) => SqlCatalogTerminalClass::PropertyGraph,
        K::InsertNodes(_)
        | K::InsertNodesSelect(_)
        | K::UpdateNodes(_)
        | K::UpdateNodesJoin(_)
        | K::DeleteNodes(_)
        | K::DeleteNodesJoin(_)
        | K::CreateTable(_)
        | K::DropTable(_)
        | K::AlterTable(_)
        | K::CreateView(_)
        | K::DropView(_)
        | K::InsertTable(_)
        | K::InsertSelect(_)
        | K::UpdateTable(_)
        | K::DeleteTable(_)
        | K::CreateExtension { .. }
        | K::DropExtension { .. }
        | K::CreateSequence { .. }
        | K::DropSequence { .. }
        | K::CreateTrigger(_)
        | K::DropTrigger { .. }
        | K::CreateAnnIndex(_)
        | K::CreateIndex(_)
        | K::DropIndex { .. }
        | K::CreateHypertable(_)
        | K::CreateContinuousAggregate(_)
        | K::CreateMatView(_)
        | K::RefreshMatView { .. }
        | K::DropMatView { .. }
        | K::CreateFunction(_)
        | K::DropFunction(_) => SqlCatalogTerminalClass::Misclassified,
    }
}

#[cfg(feature = "query")]
async fn exec_sql_catalog_terminal(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    exec_classified_sql_catalog_terminal(ctx, kind).await
}

#[cfg(feature = "query")]
async fn exec_classified_sql_catalog_terminal(
    ctx: SqlDispatchCtx<'_>,
    kind: medulla_sql_lang::sql::classify::StatementKind,
) -> Response {
    let SqlDispatchCtx {
        req_id,
        scope,
        sql_method,
        core: _,
        store,
        read_core,
        authorized_read_store,
    } = ctx;
    let read_store = authorized_read_store.as_ref().map_or(
        store,
        medulla_server_auth::sql_catalog_acl::AuthorizedReadStore::store,
    );
    match classify_sql_catalog_terminal(&kind) {
        SqlCatalogTerminalClass::TransactionControl => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: transaction control requires a stateful SQL wire connection"
                .to_string(),
        ),
        SqlCatalogTerminalClass::SessionReset => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: DISCARD ALL resets pgwire session state and requires a stateful SQL wire connection"
                .to_string(),
        ),
        SqlCatalogTerminalClass::CopyIn => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: COPY … FROM STDIN / TO STDOUT is a streaming pgwire operation, not available over Method::Sql"
                .to_string(),
        ),
        SqlCatalogTerminalClass::LockTable => Response::err(
            req_id,
            "INVALID_ARGUMENT: SQL error: LOCK TABLE is served on the pgwire wire only, not available over Method::Sql"
                .to_string(),
        ),
        SqlCatalogTerminalClass::PropertyGraph => {
            exec_sql_property_graph(
                req_id,
                scope,
                sql_method,
                store,
                read_store,
                &read_core,
                kind,
            )
            .await
        }
        SqlCatalogTerminalClass::Misclassified => {
            unreachable!("SQL statement was classified before terminal dispatch")
        }
    }
}
