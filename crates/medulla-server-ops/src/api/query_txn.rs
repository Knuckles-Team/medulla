//! Query, transaction and wire seams (`QueryApi`, `TxnApi`, `WireApi`).

#[cfg(all(any(test, feature = "test-support"), feature = "query"))]
pub mod edge_test_support;
/// Owner-scoped foreign-source catalog (CONCEPT:MEDULLA-KG.query.query-federation, EH-373): the one
/// place a caller's verified owner (tenant+principal) selects which sources a plan may resolve.
#[cfg(feature = "federation")]
pub mod foreign_catalog;
/// MEDULLA-UNIFIED-DATA-PLANE-R038.2.1 — metadata-only discovery of a registered source.
#[cfg(feature = "federation")]
pub mod foreign_discovery;
/// MEDULLA-UNIFIED-DATA-PLANE-R770 — row-count and sampled-key parity of a registered source.
#[cfg(feature = "federation")]
pub mod foreign_parity;
/// MEDULLA-FEDERATED-QUERY-R722.3 — bounded host-driven foreign-read executions.
#[cfg(feature = "federation")]
pub mod foreign_read;
/// Explicit RBAC-grant sharing of an owner-scoped foreign source (EH-378).
#[cfg(feature = "federation")]
pub mod foreign_share;
/// MEDULLA-UNIFIED-DATA-PLANE-R038.4.3 — the caller-scoped metastore sources of a `hive()` query.
#[cfg(feature = "federation")]
pub mod hive_sources;
#[cfg(feature = "federation")]
pub mod inline_source;
pub mod query_support;
/// MEDULLA-UNIFIED-DATA-PLANE-R768.7 — the foreign-read execution lifecycle as a state machine.
pub mod session_machine;
pub mod txn_intent;
pub mod txn_support;

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

/// Query handler behaviour reachable from crates below `medulla-h-query`.
#[async_trait::async_trait]
pub trait QueryApi: Send + Sync {
    /// Derive the column edges of one SQL query against `catalog` on the shared parser, naming
    /// output columns `<target>.<column>` (MEDULLA-UNIFIED-DATA-PLANE-R763.3). The lineage drain
    /// reaches the parser through this seam; it never calls `medulla-h-query`.
    #[allow(unused_variables)]
    fn derive_column_lineage(
        &self,
        sql: &str,
        dialect: medulla_catalog_source_types::lineage::LineageDialect,
        catalog: &medulla_catalog_source_types::attached_catalog::AttachedCatalogGraph,
        target: &str,
    ) -> Result<
        medulla_catalog_source_types::lineage::LineageResult,
        medulla_catalog_source_types::lineage::LineageError,
    > {
        Err(medulla_catalog_source_types::lineage::LineageError::Parse(
            "ENGINE_UNAVAILABLE: column lineage needs the federation-sql build".to_string(),
        ))
    }

    /// The semantic owner of an EXISTING binding, for operator reads: unlike opening a
    /// binding it never creates an owner file for a binding that was never admitted.
    #[cfg(feature = "ann-redb")]
    #[allow(unused_variables)]
    fn existing_semantic_service(
        &self,
        persist_dir: &std::path::Path,
        tenant: &str,
        binding_id: &str,
    ) -> Result<Arc<medulla_semantic_index_service::SemanticIndexService>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Run `plan` over a staged (transaction-overlaid) view with the core indexes, committed
    /// and staged embeddings, and the caller's governed foreign and time-series legs bound,
    /// projecting the rows as `[id, score|nil]`.
    #[cfg(feature = "query")]
    #[allow(unused_variables)]
    fn run_unified_staged_rows(
        &self,
        plan: medulla_query_types::wire::Plan,
        view: &medulla_graph_core::graph::GraphView,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        staged: &[(String, Vec<f32>)],
        #[cfg(feature = "federation")] foreign: Option<
            &medulla_federation_engine::federation::ForeignSourceRegistry,
        >,
        #[cfg(feature = "tsdb")] tsdb_ctx: query_support::TsdbLegBind<'_>,
    ) -> Result<Vec<medulla_types::unified_row::UnifiedRow>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Run one saved read-only UQL text as the verified caller and return the node ids of its
    /// rows (MEDULLA-DECISION-ENGINE-R656.3). The statement runs through the ordinary query
    /// dispatch, so the caller's row and tenant scope apply; a result longer than `max_rows`
    /// refuses `INVALID_ARGUMENT`.
    #[cfg(feature = "query")]
    #[allow(unused_variables)]
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the query dispatch context
    async fn saved_query_iris(
        &self,
        state: &Arc<RwLock<ServerState>>,
        graph_name: &str,
        read_authority: &medulla_server_api_knob_config::carrier::GraphReadAuthority,
        caller: &str,
        core: &Arc<medulla_graph_core::graph::GraphCore>,
        text: &str,
        max_rows: usize,
    ) -> Result<Vec<String>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Route one gateway-routed data-mining method (`Mine*`) through the mining handler's
    /// commit gateway; `None` hands a method it does not own back to the caller.
    #[cfg(feature = "mining")]
    #[allow(unused_variables)]
    async fn mining_gateway_try_handle(
        &self,
        ctx: &medulla_server_mutation::mutation::MutationCtx<'_>,
        plan: &medulla_server_mutation::mutation::MutationPlan,
        method: &medulla_protocol_types::protocol::Method,
        graph_name: &str,
        read_authority: Option<&medulla_server_api_knob_config::carrier::GraphReadAuthority>,
        #[cfg(all(feature = "query", feature = "tsdb"))] tsdb_store: Option<
            &Arc<medulla_tsdb::store::SeriesStore>,
        >,
    ) -> Option<medulla_protocol_types_result_contract::support_04::Response> {
        None
    }
}

/// Transaction handler behaviour reachable from crates below `medulla-h-txn`.
#[async_trait::async_trait]
pub trait TxnApi: Send + Sync {
    /// Route one transaction-family method through the transaction handler.
    async fn try_handle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        caller: &str,
        verified_context: &medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
        method: medulla_protocol_types::protocol::Method,
    ) -> Result<
        medulla_protocol_types_result_contract::support_04::Response,
        medulla_protocol_types::protocol::Method,
    >;

    /// Route one `Ts*` method through the time-series handler.
    #[cfg(feature = "tsdb")]
    #[allow(unused_variables)]
    #[allow(clippy::too_many_arguments)] // seam signature mirrors the moved handler parameters
    async fn timeseries_try_handle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        graph: &str,
        placement_epoch: u64,
        fencing_token: Option<u64>,
        method: medulla_protocol_types::protocol::Method,
    ) -> Result<
        medulla_protocol_types_result_contract::support_04::Response,
        medulla_protocol_types::protocol::Method,
    > {
        Err(method)
    }

    /// Land a staged cross-modal transaction durably with an optional replay nonce.
    async fn commit_cross_modal_txn_with_nonce(
        &self,
        state: &Arc<RwLock<ServerState>>,
        request_id: u64,
        caller: Option<&str>,
        coordinator_id: &str,
        txn: medulla_server_api::txn::GraphTxnState,
        attempt_nonce: Option<medulla_types_contract::contract::Nonce>,
    ) -> Result<bool, String>;

    /// Land a GraphQL-staged cross-modal transaction durably.
    #[cfg(feature = "graphql")]
    #[allow(unused_variables)]
    async fn commit_graphql_cross_modal(
        &self,
        ctx: txn_support::GraphQlCrossModalCommit<'_>,
    ) -> Result<bool, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Admit a GraphQL begin/stage/read/rollback operation to the transaction lifecycle saga.
    #[cfg(feature = "graphql")]
    #[allow(unused_variables)]
    async fn begin_graphql_lifecycle(
        &self,
        state: &Arc<RwLock<ServerState>>,
        req_id: u64,
        caller: &str,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        method: &medulla_protocol_types::protocol::Method,
    ) -> Result<txn_support::GraphQlLifecycleAdmission, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Terminalize an admitted GraphQL lifecycle operation with its result.
    #[cfg(feature = "graphql")]
    #[allow(unused_variables)]
    fn finish_graphql_lifecycle(
        &self,
        token: txn_support::LifecycleToken,
        result: medulla_protocol_types_result_contract::support_04::ResultPayload,
    ) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Reload every persisted materialized view into the in-RAM index; returns the count.
    #[cfg(any(feature = "compute-dist", feature = "matview"))]
    #[allow(unused_variables)]
    async fn reload_matviews(&self, state: &Arc<RwLock<ServerState>>) -> Result<usize, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Start the task that runs the due shadow checks of incremental plan views
    /// (MEDULLA-INCREMENTAL-VIEWS-R008.3). Must run inside a tokio runtime.
    #[cfg(feature = "matview")]
    #[allow(unused_variables)]
    fn spawn_shadow_checks(&self, state: Arc<RwLock<ServerState>>) -> Result<(), String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// Run the due shadow checks of incremental plan views once, in the caller's task, and
    /// answer the names of the views this run demoted to recompute
    /// (MEDULLA-INCREMENTAL-VIEWS-R008.4). The same tick the spawned task runs, without its
    /// timer, so a served test drives it directly.
    #[cfg(feature = "matview")]
    #[allow(unused_variables)]
    async fn run_shadow_tick(
        &self,
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<Vec<String>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }
}

/// Wire protocol behaviour reachable from crates below `medulla-wire`.
pub trait WireApi: Send + Sync {
    /// Authorize (and RLS-rewrite in place) every op of a buffered table transaction before it
    /// may be committed; returns the schemas of the tables the batch creates. The error is
    /// the caller-facing message.
    #[cfg(feature = "query")]
    #[allow(unused_variables)]
    fn authorize_table_txn(
        &self,
        source: &medulla_server_auth::sql_catalog_acl::SqlSourceAuthorityWrite<'_, '_>,
        table_store: &medulla_table_store::tables::TableStore,
        txn: &mut medulla_table_catalog::TableTxn,
        committed_replay: bool,
    ) -> Result<Vec<medulla_tables::schema::TableSchema>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }

    /// The committed SQL receipt that authorizes owner repair for a crash replay.
    #[cfg(feature = "query")]
    #[allow(unused_variables)]
    fn committed_sql_replay_receipt(
        &self,
        store: &medulla_table_store::tables::TableStore,
        authority: &medulla_server_api_knob_config::carrier::CarrierAuthority,
        batch: &medulla_protocol_types::mutation_batch::MutationBatch,
    ) -> Result<Option<medulla_protocol_types::mutation_batch::MutationBatchRecord>, String> {
        Err("this seam method is not built into the installed implementation".to_string())
    }
}

/// The installed query seam of `state`, or `None` before installation.
pub async fn query_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn QueryApi>> {
    state
        .read()
        .await
        .seams
        .query
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn QueryApi>>())
        .cloned()
}

/// Install the query seam; `false` when it was already installed.
pub fn install_query_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn QueryApi>,
) -> bool {
    reg.query
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// The installed txn seam of `state`, or `None` before installation.
pub async fn txn_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn TxnApi>> {
    state
        .read()
        .await
        .seams
        .txn
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn TxnApi>>())
        .cloned()
}

/// Install the txn seam; `false` when it was already installed.
pub fn install_txn_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn TxnApi>,
) -> bool {
    reg.txn
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// The installed wire seam of `state`, or `None` before installation.
pub async fn wire_seam(state: &Arc<RwLock<ServerState>>) -> Option<Arc<dyn WireApi>> {
    state
        .read()
        .await
        .seams
        .wire
        .get()
        .and_then(|h| h.downcast_ref::<Arc<dyn WireApi>>())
        .cloned()
}

/// Install the wire seam; `false` when it was already installed.
pub fn install_wire_seam(
    reg: &medulla_server_api::api::registry::SeamRegistry,
    api: Arc<dyn WireApi>,
) -> bool {
    reg.wire
        .set(Arc::new(api) as medulla_server_api::state::ErasedHandle)
        .is_ok()
}

/// Typed access to the foreign-source catalog and read sessions `ServerState`
/// holds type-erased (MEDULLA-CONTRACT-R056.8). An untouched slot lazily
/// becomes an empty catalog or session table.
#[cfg(feature = "federation")]
pub trait ForeignStateExt {
    /// The registered foreign-source catalog.
    fn foreign_sources(&self) -> Arc<foreign_catalog::ForeignSourceCatalog>;
    /// The host-driven foreign-read page buffers.
    fn foreign_reads(&self) -> Arc<foreign_read::ForeignReadSessions>;
}

#[cfg(feature = "federation")]
impl ForeignStateExt for ServerState {
    fn foreign_sources(&self) -> Arc<foreign_catalog::ForeignSourceCatalog> {
        Arc::clone(self.foreign_sources.get_or_init(|| {
            Arc::new(foreign_catalog::ForeignSourceCatalog::with_allow(
                medulla_federation_engine::federation_ssrf::OutboundAllow::from_entries(
                    self.federation_allow.iter().cloned(),
                ),
            )) as medulla_server_api::state::ErasedHandle
        }))
        .downcast::<foreign_catalog::ForeignSourceCatalog>()
        .expect("foreign_sources slot holds ForeignSourceCatalog")
    }

    fn foreign_reads(&self) -> Arc<foreign_read::ForeignReadSessions> {
        Arc::clone(self.foreign_reads.get_or_init(|| {
            Arc::new(foreign_read::ForeignReadSessions::default())
                as medulla_server_api::state::ErasedHandle
        }))
        .downcast::<foreign_read::ForeignReadSessions>()
        .expect("foreign_reads slot holds ForeignReadSessions")
    }
}

#[cfg(all(test, feature = "federation"))]
mod foreign_state_tests {
    use super::ForeignStateExt;
    use medulla_isolation::isolation::IsolationLayer;
    use medulla_server_api::state::ServerState;

    #[test]
    fn untouched_state_has_an_empty_catalog() {
        let state = ServerState::new(
            "secret",
            IsolationLayer::new(),
            std::sync::Arc::new(
                medulla_server_api_knob_config::server_context::ServerContext::fixture(),
            ),
        );
        assert!(state.foreign_sources().is_empty());
    }
}
