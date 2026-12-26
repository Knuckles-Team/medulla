//! Shared server state + global limits (extracted from the server monolith).

use dashmap::DashMap;
use std::sync::Arc;
use tokio::sync::Semaphore;

use crate::txn::GraphTxnState;
use crate::txn::TxnIdGen;
use medulla_core::registry::GraphRegistry;
use medulla_isolation::isolation::IsolationLayer;
use medulla_kernel::channels::ChannelManager;
use parking_lot::Mutex;

/// A type-erased handle to a state-held service owned by an upper crate
/// (raft, agent library, cold tracker, observability, lakehouse). The owning
/// module exposes a typed accessor through an extension trait on `ServerState`
/// (MEDULLA-CONTRACT-R056.8).
pub type ErasedHandle = Arc<dyn std::any::Any + Send + Sync>;

/// Upper bound on ids/edges accepted by a single batch read op. Oversize batches
/// are rejected (not truncated) so a runaway request can't allocate a multi-GB
/// response and OOM the shared process.
pub const MAX_BATCH_IDS: usize = 100_000;

/// Default cap on the number of nodes a `GetNodes`-style FULL-graph dump may
/// return before the engine refuses to build the response (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation —
/// intelligent overload backstop). Tunable via
/// `MEDULLA_MAX_RESPONSE_NODES`. An unbounded `GetNodes` on a large
/// graph (e.g. `__commons__` with 166K+ nodes, each carrying a 1024-dim
/// embedding) serializes the WHOLE graph into ONE response frame — a
/// gigabyte-scale payload that overruns/resets the client connection (the
/// client sees `ConnectionReset`, which looks like a crash but the engine is
/// fine). Past this cap the handler returns a typed `RESULT_TOO_LARGE` error
/// telling the caller to use a bounded query (`get_nodes_by_label` /
/// pagination) INSTEAD of building the pathological frame.
pub const DEFAULT_MAX_RESPONSE_NODES: usize = 50_000;

/// Parse a positive runtime limit directly from the environment.
///
/// Unlike the served-response caps above, runtime maintenance limits are read
/// at each call so a process can observe an operator's current setting.
/// Trimming and rejecting zero preserve the contract shared by the maintenance
/// limit accessors; the concrete unsigned type remains with each caller.
pub fn positive_runtime_limit_from_env<T>(variable: &str, default: T) -> T
where
    T: std::str::FromStr + PartialOrd + Default,
{
    medulla_method_contract::runtime_limit::positive_from_env(variable, default)
}

/// The federation destination allow-list `MEDULLA_FEDERATION_ALLOW` names (comma-separated
/// exact entries), read once when a state is composed. An absent or oversized value names
/// nothing.
pub fn federation_allow_from_env() -> Vec<String> {
    const MAX_BYTES: usize = 64 * 1024;
    let raw = std::env::var("MEDULLA_FEDERATION_ALLOW").unwrap_or_default();
    if raw.len() > MAX_BYTES {
        return Vec::new();
    }
    raw.split(',')
        .map(|entry| entry.trim().to_string())
        .filter(|entry| !entry.is_empty())
        .take(1024)
        .collect()
}

/// The operator's bootstrap connector-pack importers, `MEDULLA_CONNECTOR_PACK_IMPORTERS`
/// (`<connector>=<agent id>,*=<agent id>`), read once when a state is composed. Absent or
/// empty names none.
pub fn connector_pack_importers_from_env() -> Option<String> {
    std::env::var("MEDULLA_CONNECTOR_PACK_IMPORTERS")
        .ok()
        .filter(|value| !value.trim().is_empty())
}

/// Whether this process is configured as a Raft cluster node (`MEDULLA_RAFT_NODE_ID` is set),
/// read once when a state is composed.
pub fn raft_node_configured_from_env() -> bool {
    std::env::var_os("MEDULLA_RAFT_NODE_ID").is_some()
}

/// The directory SQLite file transfer is confined to (`MEDULLA_SQLITE_TRANSFER_ROOT`), read
/// once when a state is composed. Absent or empty disables file transfer.
pub fn sqlite_transfer_root_from_env() -> Option<std::path::PathBuf> {
    std::env::var_os("MEDULLA_SQLITE_TRANSFER_ROOT")
        .filter(|value| !value.is_empty())
        .map(std::path::PathBuf::from)
}

/// Resolve the `GetNodes` full-dump node cap from `MEDULLA_MAX_RESPONSE_NODES`
/// (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation). [`ServerState::new`]
/// reads it once into [`ServerState::max_response_nodes`]; the handlers read the
/// field. Zero, absent, and non-parsable values resolve to
/// [`DEFAULT_MAX_RESPONSE_NODES`]; the served response bound cannot be disabled.
pub fn max_response_nodes_from_env() -> usize {
    medulla_method_contract::runtime_limit::positive_from_env(
        "MEDULLA_MAX_RESPONSE_NODES",
        DEFAULT_MAX_RESPONSE_NODES,
    )
}

/// Default cap on the number of edges a `GetEdges`-style FULL-graph dump may
/// return before the engine refuses to build the response — the edge-count
/// sibling of [`DEFAULT_MAX_RESPONSE_NODES`] (CONCEPT:MEDULLA-KG.ingest.resets-socket-so-assimilation). Tunable via
/// `MEDULLA_MAX_RESPONSE_EDGES`. An unbounded `GetEdges` on a large graph
/// materializes EVERY edge's property blob into ONE response frame — the same
/// gigabyte-scale, connection-resetting payload `GetNodes` was guarded against.
/// Past this cap the handler returns a typed `RESULT_TOO_LARGE` error telling the
/// caller to use `GetEdgesPage` (bounded pagination) instead of building the
/// pathological frame.
pub const DEFAULT_MAX_RESPONSE_EDGES: usize = 50_000;

/// The placement authority selected by the process composition.
///
/// A raft-enabled binary has three deliberately distinct states: an ordinary
/// single-node process owns the local, unplaced route; an active `MultiRaft`
/// process owns the durable placement catalog; and a configured raft process
/// without its catalog is incomplete and must fail closed.  Keeping this
/// distinction at the state seam prevents individual handlers from treating a
/// missing `MultiRaft` as either a local bypass or a valid clustered route.
#[cfg(feature = "raft")]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PlacementAuthorityKind {
    Local,
    MultiRaft,
    Missing,
}

#[cfg(feature = "raft")]
pub const MISSING_PLACEMENT_AUTHORITY: &str =
    "CLUSTER_CONFIGURATION_INVALID: MultiRaft placement authority is required";

#[cfg(feature = "raft")]
impl PlacementAuthorityKind {
    pub fn missing_error(self) -> Option<&'static str> {
        (self == Self::Missing).then_some(MISSING_PLACEMENT_AUTHORITY)
    }
}

#[cfg(feature = "raft")]
pub(crate) fn placement_authority_kind(
    raft_configured: bool,
    multi_raft_available: bool,
) -> PlacementAuthorityKind {
    match (raft_configured, multi_raft_available) {
        (false, false) => PlacementAuthorityKind::Local,
        (false, true) | (true, true) => PlacementAuthorityKind::MultiRaft,
        (true, false) => PlacementAuthorityKind::Missing,
    }
}

/// Resolve the `GetEdges` full-dump edge cap from `MEDULLA_MAX_RESPONSE_EDGES`,
/// the edge-count sibling of [`max_response_nodes_from_env`]; held by
/// [`ServerState::max_response_edges`]. Zero, absent, and non-parsable values
/// resolve to [`DEFAULT_MAX_RESPONSE_EDGES`].
pub fn max_response_edges_from_env() -> usize {
    medulla_method_contract::runtime_limit::positive_from_env(
        "MEDULLA_MAX_RESPONSE_EDGES",
        DEFAULT_MAX_RESPONSE_EDGES,
    )
}

/// Read the OCC-transaction TTL + open-txn caps from the environment
/// (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid), with the documented defaults. Centralized so every
/// `ServerState` construction site gets the same knobs without re-reading env.
/// Returns `(ttl_secs, max_per_graph, max_per_agent)`.
pub fn txn_limits_from_env() -> (u64, usize, usize) {
    fn env_usize(key: &str, default: usize) -> usize {
        std::env::var(key)
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(default)
    }
    let ttl = std::env::var("MEDULLA_TXN_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(300);
    (
        ttl,
        env_usize("MEDULLA_TXN_MAX_PER_GRAPH", 256),
        env_usize("MEDULLA_TXN_MAX_PER_AGENT", 256),
    )
}

use medulla_store::redb_store::observer_log::ObserverFeed;

/// Shared server state behind `Arc<RwLock<>>`.
pub struct ServerState {
    pub registry: GraphRegistry,
    pub isolation: IsolationLayer,
    pub channels: ChannelManager,
    pub auth_secret: String,
    /// The explicit process state of this server (MEDULLA-SDLC-R023): the
    /// request-context policy and the replay ledger.
    pub context: Arc<medulla_server_request_identity::server_context::ServerContext>,
    /// Explicit local anonymous store mode; never inferred from an empty secret.
    pub local_anonymous: bool,
    /// The memory-sync limits this engine runs under, resolved from the knobs when the engine
    /// is built (MEDULLA-DURABLE-KERNEL-R085.7). They belong to the engine, not the process: two
    /// engines in one process each hold their own.
    pub memory_sync: medulla_mutation_types::memory_sync::MemorySyncConfig,
    /// The decision policy this engine runs under, pinned by the operator, or `None`
    /// for the knob defaults. The semantic index build resolves its clustering knobs
    /// from it once per build (MEDULLA-CLUSTER-R002.6).
    pub pinned_policy: Option<Arc<medulla_decision_statistical_types::decision::DecisionPolicy>>,
    /// The reasoner this engine owns (MEDULLA-FEDERATED-QUERY-R010.2): what the OWL reasoning
    /// calls analyse for an immutable ontology is built once here and shared by every later
    /// call, and it goes away with the engine.
    #[cfg(feature = "owl")]
    pub reasoner: Arc<medulla_reasoner::owl::OwlReasoner>,
    pub persist_dir: Option<String>,
    /// The hold of an engine on a restored store (MEDULLA-DURABLE-KERNEL-R862.20): while it lasts,
    /// the engine fires no schedule, delivers no outbox row and hands out no work.
    pub hold: Arc<medulla_direct_state::hold::EngineHold>,
    /// Authoritative durable persistence tier (CONCEPT:MEDULLA-KG.storage.kg-kg).
    /// Served startup supplies this backend and every durable mutation awaits its
    /// commit barrier before acknowledgement. `None` is retained only for embedded
    /// read-only/test construction; mutation paths fail closed without a backend.
    pub persistence: Option<Arc<dyn crate::api::persistence::PersistenceBackend>>,
    /// EG-owned RF-020 Agent Library owner. The handle is opened lazily after
    /// startup has supplied `persist_dir`, then retained so backup/restore and
    /// every typed route use the same kernel authority.
    #[cfg(feature = "redb")]
    pub agent_library: Option<ErasedHandle>,
    /// Serializes physical opens while permitting the projection worker to open
    /// outside the global state lock. The slot retains the shared winning handle.
    #[cfg(feature = "redb")]
    pub agent_library_open: Arc<Mutex<Option<ErasedHandle>>>,
    /// The branch registry owner (MEDULLA-BRANCH-MERGE-R001), opened once
    /// under `persist_dir` by the first branch request and then shared.
    #[cfg(feature = "redb")]
    pub branch_registry: Arc<Mutex<Option<ErasedHandle>>>,
    /// The retrieval document-state store (MEDULLA-FEDERATED-QUERY-R081.101.1),
    /// opened once under `persist_dir` by the first state read or build.
    #[cfg(feature = "redb")]
    pub doc_state_store: Arc<Mutex<Option<ErasedHandle>>>,
    /// The scheduler policy store (MEDULLA-DURABLE-KERNEL-R076.2), opened once
    /// under `persist_dir` by the first policy read or write.
    #[cfg(feature = "redb")]
    pub scheduler_config_store: Arc<Mutex<Option<ErasedHandle>>>,
    /// The graph-sourced semantic binding registry (MEDULLA-MEDIA-VOCAB-R001.102.2), opened
    /// once under `persist_dir` by the first registration or the startup rebuild.
    #[cfg(feature = "redb")]
    pub graph_source_binding_store: Arc<Mutex<Option<ErasedHandle>>>,
    /// The startup reports of the last boots (MEDULLA-OBSERVE-R008.2), opened once under
    /// `persist_dir` by the boot maintenance.
    #[cfg(feature = "redb")]
    pub observe_startup_store: Arc<Mutex<Option<ErasedHandle>>>,
    /// The served worker registry (MEDULLA-DURABLE-KERNEL-R074.2): in-memory, owned
    /// per verified principal. A restart empties it and workers register again.
    pub worker_registry: Arc<Mutex<medulla_work_types::worker_registry::OwnedWorkerRegistry>>,
    /// The bounded queue engine producers send observer events through
    /// (MEDULLA-IDENTITY-R023.16); one drain task appends them to the tenant observer log.
    pub observer_feed: Arc<ObserverFeed>,
    /// The resident capability designation index (MEDULLA-DECISION-ENGINE-R172.7),
    /// opened once by the first designation read or feed write and then shared.
    /// The index stores nothing durable; the Agent Library is its source.
    pub capability_index: Arc<Mutex<Option<ErasedHandle>>>,
    /// Cold-tenant access tracker (CONCEPT:MEDULLA-KG.sharding.medulla-r6/MEDULLA-040, R6), feature `redb`. The
    /// dispatch read+write path calls `touch(graph)` on every graph access so the
    /// periodic cold-offload sweep (`offload_cold_tenants`) can hibernate graphs idle
    /// longer than a window to bound RAM across many tenants — recently-accessed graphs
    /// stay resident, idle ones offload (durably-gated, loss-free). A `touch` is one
    /// map upsert off the hot path; an empty tracker is a no-op.
    #[cfg(feature = "redb")]
    pub cold_tracker: Option<ErasedHandle>,
    /// Persistent native-visualization engine state (D-VZ-1 lane V4: persistent
    /// ColumnStore + content-addressed render cache + durable provenance),
    /// feature `viz-static-export`. `None` until the first `Method::Viz`
    /// request lazily initializes it (`medulla_handler_compute::viz::engine_state`) — almost
    /// every `ServerState` construction site (every test not exercising viz)
    /// never needs a real one, mirroring `blob`/`raft`/`tsdb_store`'s own
    /// `Option<..> = None`-almost-everywhere shape on this same struct.
    #[cfg(feature = "viz-static-export")]
    pub viz_engine: Option<Arc<crate::viz_engine::VizEngineState>>,
    /// Global backpressure: caps concurrent in-flight requests across all
    /// connections. Exhaustion yields a `BUSY` response so clients retry with
    /// jitter instead of the server queueing unbounded work (Plan 01 Step 8).
    pub max_in_flight: Arc<Semaphore>,
    /// Reserved READ-admission lane (CONCEPT:MEDULLA-KG.coordination.reserved-read-lane). A dedicated semaphore that ONLY
    /// read/query requests may acquire, held SEPARATELY from `max_in_flight` (which
    /// writes also contend for) and from the per-graph cap. The transport admits a
    /// read on the normal path first; if `max_in_flight` OR the per-graph cap is
    /// saturated (e.g. an ingestion firehose has filled both), the read FALLS BACK to
    /// this lane instead of being shed `BUSY`. Writes never touch it, so a flood of
    /// ingestion writes can never starve an interactive MCP read/query — "always at
    /// least one open lane for reads". Reads are cheap (a brief off-lock snapshot), so
    /// the reservation is small and auto-sized (`Capacity::read_reserved`); exhausting
    /// even this lane (a genuine read flood) still sheds `BUSY` so memory stays bounded.
    pub read_admission: Arc<Semaphore>,
    /// Per-graph backpressure (Phase C-D — multi-tenant fairness). A lazily
    /// created semaphore per graph caps how many of the GLOBAL in-flight slots
    /// any single graph may hold at once, so one hot tenant flooding requests
    /// cannot starve every other tenant. Lock-free on the hot path.
    pub per_graph_inflight: Arc<DashMap<String, Arc<Semaphore>>>,
    /// Max concurrent in-flight requests any single graph may hold.
    pub per_graph_inflight_limit: usize,
    /// How many calls may wait at the same time for a graph that is still being loaded.
    pub opening_places: Arc<crate::opening_wait::OpeningPlaces>,
    /// Woken each time the load of a graph ends, whatever its outcome.
    pub graph_opened: Arc<tokio::sync::Notify>,
    /// The joined views of the graphs that questions read together.
    #[cfg(feature = "sparql")]
    pub joined_views: Arc<crate::joined_views::JoinedViews>,
    /// Per-graph write coalescer (CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer). Lazily creates one batching
    /// writer per graph name (same lazy-keyed pattern as `per_graph_inflight`), so
    /// concurrent single-op writes to ONE hot graph (the `__commons__` ingestion
    /// firehose) collapse into one topology-lock acquisition per batch instead of
    /// serializing one-op-at-a-time. A new graph/connector gets a writer
    /// automatically with a bounded hardware-sized queue.
    pub write_coalescer: Arc<medulla_kernel::write_coalescer::WriteCoalescerRegistry>,
    /// Per-graph ROUTED-mutation coalescer (CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer, L18
    /// rewrite). Used by `mutation::commit_coalescable_mutation` for the five
    /// coalescable `GATEWAY_ROUTED` structural writes
    /// (`AddNode`/`RemoveNode`/`AddEdge`/`RemoveEdge`/CAS) — the ONLY live consumer
    /// of coalescing today (`write_coalescer` above is kept for
    /// `dispatch::try_coalesce_write`'s pre-gateway fallback path, which is
    /// unreachable for these same five methods since the mutation gateway now
    /// intercepts them first, but is left in place rather than removed as part
    /// of this fix). See `medulla_server::routed_write_coalescer`'s module docs for why
    /// this is a SEPARATE registry from `write_coalescer`: its worker queues
    /// the WHOLE prepare→durable-commit→RAM-publish sequence, not just the RAM
    /// apply, and needs no `core` handle (each queued job carries its own).
    pub routed_write_coalescer:
        Arc<medulla_server_request_context::routed_write_coalescer::RoutedWriteCoalescerRegistry>,
    /// Open server-staged OCC transactions (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid), keyed by the
    /// server-issued `txn_id`. A staged txn holds its write-set + read-set off the
    /// graph lock; the lock is taken only at commit. Each entry is behind a `Mutex`
    /// so the begin/stage/commit RPCs for one txn serialize without blocking other
    /// txns. Stateless requests thread `txn_id` in the body, so this is keyed by id
    /// (NOT by connection). A TTL sweep auto-rolls-back idle txns.
    pub open_txns: Arc<DashMap<String, Mutex<GraphTxnState>>>,
    /// Server-issued monotonic transaction-id source (no `rand`/`Date` dep).
    pub txn_id_gen: Arc<TxnIdGen>,
    /// The graphs that prepared replicated transactions hold on this replica.
    #[cfg(feature = "raft")]
    pub consensus_fences: Arc<crate::txn::ConsensusGraphFences>,
    /// Idle TTL (seconds) after which an open txn is auto-rolled-back by the sweep
    /// (`MEDULLA_TXN_TTL_SECS`, default 300).
    pub txn_ttl_secs: u64,
    /// Cap on concurrently-open txns per graph (`MEDULLA_TXN_MAX_PER_GRAPH`,
    /// default 256). `BeginTxn` over the cap is rejected — bounds memory the same
    /// way `per_graph_inflight` bounds request concurrency.
    pub txn_max_per_graph: usize,
    /// Cap on concurrently-open txns per verified opaque owner scope
    /// (`MEDULLA_TXN_MAX_PER_AGENT`, default 256). Transaction creation
    /// rejects an absent identity before this accounting map is reached; there is
    /// no shared empty or unauthenticated bucket.
    pub txn_max_per_agent: usize,
    /// Cap on a `GetNodes` full-graph dump, read from the environment when the
    /// state is built (`MEDULLA_MAX_RESPONSE_NODES`).
    pub max_response_nodes: usize,
    /// The page size of a paged lazy open of this state's graphs, when the builder injects
    /// one; `None` resolves `MEDULLA_LAZY_OPEN_PAGE_SIZE`, then the production default. A
    /// test sets this field instead of the process environment.
    pub lazy_open_page_size: Option<usize>,
    /// The exact destinations (bare hosts, `host:port` authorities, origins) a federated
    /// source may dial beyond public HTTPS, `MEDULLA_FEDERATION_ALLOW` read once when the
    /// state is composed. Empty refuses every internal destination. A test sets this field
    /// on its own state instead of the process environment, so it widens nothing else.
    pub federation_allow: Vec<String>,
    /// Whether this node is configured as a Raft cluster member, `MEDULLA_RAFT_NODE_ID` read
    /// once when the state is composed. A clustered build refuses SQL source authority that
    /// has no replicated ordering. A test sets this field instead of the process environment.
    pub raft_node_configured: bool,
    /// The directory SQLite file import and export are confined to,
    /// `MEDULLA_SQLITE_TRANSFER_ROOT` read once when the state is composed; `None` disables
    /// file transfer. A test sets this field instead of the process environment.
    pub sqlite_transfer_root: Option<std::path::PathBuf>,
    /// The bootstrap connector-pack importers, `MEDULLA_CONNECTOR_PACK_IMPORTERS` read once
    /// when the state is composed (MEDULLA-TYPED-PACKS-R015). A test sets this field instead
    /// of the process environment.
    pub connector_pack_importers: Option<String>,
    /// The policy of the repository enrichment, `MEDULLA_REPOSITORY_ENRICHMENT_*` read once when
    /// the state is composed (MEDULLA-INCREMENTAL-VIEWS-R018.8). A test sets this field instead
    /// of the process environment.
    pub repository_enrichment:
        Result<Option<crate::repository_enrichment::RepositoryEnrichmentPolicy>, String>,
    /// Cap on a `GetEdges` full-graph dump (`MEDULLA_MAX_RESPONSE_EDGES`).
    pub max_response_edges: usize,
    /// Streamed content-addressed BLOB substrate (CONCEPT:MEDULLA-KG.storage.blob-namespace), feature `blob`.
    /// Holds the CAS chunk store + the open upload/fetch cursors (DashMap keyed by a
    /// server-issued cursor id, with a TTL reaper like `open_txns`). `Some` when the
    /// engine is built `--features blob`; `None` otherwise (the Blob* variants then
    /// fall to the dispatch "not available" catch-all). The chunk bytes live in
    /// `{persist_dir}/blob.redb`, entirely off the inline node/edge KV.
    #[cfg(feature = "blob")]
    pub blob: Option<ErasedHandle>,
    /// Idle TTL (seconds) after which an open blob cursor is reaped
    /// (`MEDULLA_BLOB_CURSOR_TTL_SECS`, default 300).
    #[cfg(feature = "blob")]
    pub blob_cursor_ttl_secs: u64,
    /// In-engine Raft replication handle (CONCEPT:AU-KG.ingest.source-sync-canonical), cluster tier only.
    /// `None` ⇒ single-node: the dispatch write path is byte-for-byte unchanged.
    /// `Some` ⇒ durable mutations are routed through Raft consensus (the leader's
    /// `client_write`) BEFORE they are applied+acked — the replication barrier.
    /// Only ever populated when built `--features raft` AND configured at startup.
    #[cfg(feature = "raft")]
    pub raft: Option<ErasedHandle>,
    /// The per-node [`MultiRaft`] manager (CONCEPT:MEDULLA-KG.sharding.raft-resharding/2.222/2.224), cluster tier
    /// only. `Some` when a cluster is active. Held here (rather than leaked) so the
    /// USER-FACING surfaces that need cross-group routing reach it: the multi-graph
    /// `Commit` path (CONCEPT:MEDULLA-KG.txn.routes-cross-shard-txn — routes a cross-shard txn through the 2PC
    /// coordinator) and the online-reshard / tenant-hibernation ops (CONCEPT:MEDULLA-KG.storage.100m-tenant).
    /// `None` ⇒ single-node: a multi-graph txn falls back to applying each graph's
    /// slice locally (no consensus), and the commit path is otherwise unchanged.
    #[cfg(feature = "raft")]
    pub multi_raft: Option<ErasedHandle>,
    /// Native time-series store (CONCEPT:AU-KG.retrieval.god-nodes-communities, feature `tsdb`). `Some` when the
    /// engine booted with a series store: a durable `series.redb` beside the graph shards
    /// when a persist dir is set, else a process-temp file (in-memory deployments).
    /// The `Ts*` handlers append/scan/query through it after graph ACL + placement
    /// routing; served keys are canonical `(tenant, graph, series_id)` identities.
    /// redb holds an exclusive per-process file lock, so this is its
    /// OWN file — NOT a second handle on an authoritative graph shard.
    #[cfg(feature = "tsdb")]
    pub tsdb_store: Option<Arc<medulla_tsdb::store::SeriesStore>>,
    /// The in-process observability store (logs, remote-write metrics, spans;
    /// feature `obs`). `Some` once startup has opened it for the observability
    /// listener; `TelemetryDerive` (EH-408/EH-409) reads stored telemetry
    /// through this handle, never through the HTTP listener.
    #[cfg(feature = "obs")]
    pub obs: Option<ErasedHandle>,
    /// Change-Data-Capture hub (CONCEPT:MEDULLA-KG.query.streaming-cdc-subscriptions/230, feature `streaming`). `Some` on
    /// any `streaming` build (constructed unconditionally — it needs no persist dir,
    /// the in-memory ring IS the cursor surface). The dispatch write-side-effect block
    /// emits a `CdcEvent` into it after every successful durable mutation; the
    /// streaming handler reads the feed / maintains continuous queries / serves watch
    /// + triggers off it. PURE in-memory (bounded ring + Notify) — no second redb file.
    #[cfg(feature = "streaming")]
    pub cdc: std::sync::OnceLock<Option<ErasedHandle>>,
    /// WASM-sandboxed UDF catalog (CONCEPT:MEDULLA-KG.query.rowset-execution, feature `wasm-udf`). Holds the
    /// compiled, cached `UdfModule`s an agent pushed via `RegisterUdf`, keyed by
    /// `(verified owner, id)` — tenant+principal (EH-374); `RunUdf` looks up + runs only
    /// the caller's own modules sandboxed (fuel + memory limits, NO host caps), so no
    /// principal can run or shadow another's UDF. Always present (empty) with the
    /// feature on — not per-graph. Behind `Arc` so the off-lock compute path clones a
    /// handle cheaply.
    #[cfg(feature = "wasm-udf")]
    pub udf_registry: Arc<crate::udf_catalog::UdfCatalog>,
    /// Materialized views of distributed-compute results (CONCEPT:MEDULLA-KG.storage.feature, feature
    /// `compute-dist`). The in-RAM index of named, incrementally-maintained matviews;
    /// the durable copy lives in redb (the handler persists + reloads on boot). Mutex
    /// because a `CreateMatView`/`RefreshMatView` mutates it off the registry lock.
    #[cfg(feature = "compute-dist")]
    pub matviews: Arc<Mutex<crate::api::persistence::MatViewStore>>,
    /// Registered FOREIGN sources for query federation (CONCEPT:MEDULLA-KG.query.query-federation, feature
    /// `federation`), keyed by `(verified owner, name)` (EH-373), where the owner is the
    /// caller's tenant+principal (`CarrierAuthority::owner_scope`; one engine is bound to
    /// one tenant, so the principal is the working boundary). `RegisterForeignSource`
    /// records the caller's [`medulla_query_types::wire::ForeignSourceSpec`] under its owner, and every served
    /// plan path builds its executor `medulla_plan::federation::ForeignSourceRegistry` through
    /// [`medulla_server::api::query_txn::foreign_catalog::ForeignSourceCatalog::registry_for`], which copies
    /// only the caller's own entries — so a `Named` `Op::ForeignScan` / an
    /// `Op::Foreign` marker resolves only the caller's own sources
    /// (CONCEPT:MEDULLA-KG.query.closure-backed-source). The inline-spec `Op::ForeignScan` path
    /// carries its own spec and does not read it. Rows from a foreign source are NOT
    /// RLS-filtered (they are not in the local snapshot). Not per-graph; in memory only.
    /// Always present (empty) with the feature on.
    #[cfg(feature = "federation")]
    pub foreign_sources: std::sync::OnceLock<ErasedHandle>,
    /// Bounded host-driven foreign-read page buffers.  Durable approval remains
    /// in the Agent Library; this map is only request-scoped execution state.
    #[cfg(feature = "federation")]
    pub foreign_reads: std::sync::OnceLock<ErasedHandle>,
    /// Generic namespaced Key→Value store (CONCEPT:MEDULLA-KG.storage.namespaced-kv-surface, feature `kv`). `Some` on a
    /// `kv` build: a durable `{persist_dir}/kv.redb` when a persist dir is set, else an
    /// in-memory scratch map. The `Kv*` handlers get/put/delete/scan/cas through it; it
    /// is independent of the graph registry + the write-coalescer (KV pairs are keyed by
    /// `(namespace, key)`, not a graph). Its OWN redb file — NOT a second handle on
    /// graph shards. `None` ⇒ the Kv* variants fall to the dispatch "not available"
    /// catch-all.
    #[cfg(feature = "kv")]
    pub kv: Option<ErasedHandle>,
    /// LTAP lakehouse materialization manager (CONCEPT:MEDULLA-KG.storage.lsn-as-snapshot-returns engine-side seam, feature
    /// `lake`, INT-P2-3). Owns the in-process Iceberg-REST catalog + every table's
    /// [`medulla_lake::LakeTable`] (schema + durable LSN snapshot), the blob-CAS path index
    /// for the Parquet/Delta/Iceberg bytes it writes, and the bounded OpenLineage event
    /// ring. Always present (empty) on a `lake` build — process-global, like
    /// `udf_registry`/`foreign_sources` (a lake table is not per-graph). The periodic
    /// drain sweep (`MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS`) and the
    /// `lake-rest` Iceberg-REST listener both share this ONE handle.
    #[cfg(feature = "lake")]
    pub lake: Option<ErasedHandle>,
    /// Installed crate-split seam implementations (MEDULLA-CONTRACT-R056.8).
    pub seams: crate::api::registry::SeamRegistry,
    /// Policy applied to a stale `ApplyChangeEnvelope` version expectation
    /// (MEDULLA-DURABLE-KERNEL-R084.3). Startup sets it from `ServerArgs`;
    /// the default `Refuse` returns a typed `WRITE_CONFLICT`.
    pub write_conflict_strategy: medulla_mutation_types::write_conflict::MergeStrategy,
    /// The text embedder this state serves with, set by the harness that builds the state. The
    /// resolver checks it before the process-wide embedder (`MEDULLA_UQL_TEXT_EMBEDDER`), so a
    /// test binds its embedder per state and never sets a process environment variable
    /// (MEDULLA-MEDIA-VOCAB-R001.102.2). `None` leaves the process-wide resolution in force.
    #[cfg(feature = "query")]
    pub text_embedder_override: Option<TextEmbedderOverride>,
    /// The wake of the engine's semantic index stage worker (MEDULLA-FEDERATED-QUERY-R756.4).
    pub semantic_wake: SemanticWake,
}

/// The wake of the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756.4).
///
/// `Notify::notify_one` stores at most one permit, so a burst of commits is one wake and the
/// wake queue has depth one. The wake is process-wide: a commit reaches it through
/// [`SemanticWake::process`] from `MutationCtx`, which carries no server state, and a spurious
/// wake costs one empty pass of the worker.
#[derive(Clone, Debug)]
pub struct SemanticWake {
    notify: Arc<tokio::sync::Notify>,
    /// The count of passes the worker has finished; a waiter observes it without polling.
    passes: Arc<tokio::sync::watch::Sender<u64>>,
}

impl SemanticWake {
    /// The process-wide wake.
    pub fn process() -> Self {
        static WAKE: std::sync::OnceLock<SemanticWake> = std::sync::OnceLock::new();
        WAKE.get_or_init(|| Self {
            notify: Arc::new(tokio::sync::Notify::new()),
            passes: Arc::new(tokio::sync::watch::channel(0).0),
        })
        .clone()
    }

    /// Signal the process wake when `batch` holds a source-dirty wakeup. The durable commit
    /// chokepoint of the persistence backend calls this after every successful commit, so every
    /// write path wakes the engine's semantic stage worker (MEDULLA-FEDERATED-QUERY-R756.4).
    pub fn signal_for_batch(batch: &medulla_protocol_types::mutation_batch::MutationBatch) {
        if batch.outbox.iter().any(|intent| {
            intent.topic == medulla_index_types::semantic_index::SEMANTIC_SOURCE_DIRTY_TOPIC
        }) {
            Self::process().signal();
        }
    }

    /// Store one permit; a worker waiting on [`Self::notified`] runs one pass.
    pub fn signal(&self) {
        self.notify.notify_one();
    }

    /// Wait for a permit.
    pub async fn notified(&self) {
        self.notify.notified().await;
    }

    /// Record that the worker finished one pass.
    pub fn pass_finished(&self) {
        self.passes.send_modify(|count| *count += 1);
    }

    /// A receiver of the finished-pass count: a waiter checks its condition after each pass
    /// instead of sleeping.
    pub fn subscribe_passes(&self) -> tokio::sync::watch::Receiver<u64> {
        self.passes.subscribe()
    }
}

impl Default for SemanticWake {
    fn default() -> Self {
        Self::process()
    }
}

/// A text embedder bound to one [`ServerState`], with the registry identity its space is
/// pinned under. The width of the space is the length of the embedder's own vectors.
#[cfg(feature = "query")]
#[derive(Clone)]
pub struct TextEmbedderOverride {
    pub embedder: Arc<dyn medulla_exec_incremental::exec::TextEmbedder>,
    pub encoder_id: String,
    pub space_id: String,
    pub revision: String,
    pub dimensions: usize,
}

#[cfg(feature = "query")]
impl TextEmbedderOverride {
    /// Bind `embedder` as `encoder_id` in the space `space_id` at `revision`. The width is
    /// measured from the embedder; an embedder that cannot embed text is refused.
    pub fn new(
        embedder: Arc<dyn medulla_exec_incremental::exec::TextEmbedder>,
        encoder_id: impl Into<String>,
        space_id: impl Into<String>,
        revision: impl Into<String>,
    ) -> Result<Self, String> {
        let dimensions = embedder.embed("")?.len();
        Ok(Self {
            embedder,
            encoder_id: encoder_id.into(),
            space_id: space_id.into(),
            revision: revision.into(),
            dimensions,
        })
    }
}

#[cfg(feature = "raft")]
impl ServerState {
    /// Compose the local single-node authority explicitly.
    ///
    /// This is intentionally the only constructor seam that clears the two
    /// clustered handles.  A caller that has a Raft handle but has not wired
    /// the durable `MultiRaft` catalog must use the separate incomplete
    /// composition instead of accidentally looking like a local server.
    pub fn install_local_placement_authority(&mut self) {
        self.raft = None;
        self.multi_raft = None;
    }

    /// Resolve the placement authority from the process-owned state.
    ///
    /// `raft == None && multi_raft == None` is the explicit single-node
    /// composition: graph routes use the real local/unplaced authority.  A
    /// live `MultiRaft` owns the durable catalog.  `raft == Some` without a
    /// live `MultiRaft` is a configured-but-incomplete cluster and remains a
    /// typed denial; it must never silently fall back to local placement.
    pub fn placement_authority(&self) -> PlacementAuthorityKind {
        placement_authority_kind(self.raft.is_some(), self.multi_raft.is_some())
    }
}

#[cfg(all(test, feature = "raft"))]
mod placement_authority_tests {
    use super::{placement_authority_kind, IsolationLayer, PlacementAuthorityKind, ServerState};

    #[test]
    fn canonical_test_state_receives_local_authority() {
        let state = ServerState::new_for_test("placement-test", IsolationLayer::new());
        assert_eq!(state.placement_authority(), PlacementAuthorityKind::Local);
    }

    #[test]
    fn placement_composition_distinguishes_local_catalog_and_missing() {
        assert_eq!(
            placement_authority_kind(false, false),
            PlacementAuthorityKind::Local
        );
        assert_eq!(
            placement_authority_kind(false, true),
            PlacementAuthorityKind::MultiRaft
        );
        assert_eq!(
            placement_authority_kind(true, true),
            PlacementAuthorityKind::MultiRaft
        );
        assert_eq!(
            placement_authority_kind(true, false),
            PlacementAuthorityKind::Missing
        );
        assert_eq!(
            PlacementAuthorityKind::Missing.missing_error(),
            Some(super::MISSING_PLACEMENT_AUTHORITY)
        );
        assert_eq!(PlacementAuthorityKind::Local.missing_error(), None);
    }
}

impl ServerState {
    /// Compose the production server state with every feature-gated field
    /// initialized. Runtime-specific capacity, persistence, and backend values
    /// are supplied by the startup orchestrator after this baseline is built.
    ///
    /// A field built empty uses its type's `Default` (every such type's `Default`
    /// is its `new()`); only the fields with a non-default starting value are spelled
    /// out.
    /// Publish this engine's identity store to the SQL projection.
    /// Called after every write that can change the store.
    #[cfg(feature = "security")]
    pub fn publish_identity_view(&self) {
        medulla_server_request_identity::identity_view::publish(
            self.persist_dir.as_deref(),
            self.isolation.rbac().identity_store(),
        );
    }

    pub fn new(
        auth_secret: impl Into<String>,
        isolation: IsolationLayer,
        context: Arc<medulla_server_request_identity::server_context::ServerContext>,
    ) -> Self {
        medulla_semantic_index::unreadable::name_engine_tasks_by(
            medulla_observe::spawn::current_task_name,
        );
        Self {
            seams: Default::default(),
            registry: GraphRegistry::default(),
            isolation,
            channels: ChannelManager::default(),
            auth_secret: auth_secret.into(),
            context,
            local_anonymous: false,
            memory_sync: medulla_server_request_context::knob_config::memory_sync_config(),
            pinned_policy: None,
            #[cfg(feature = "owl")]
            reasoner: Arc::default(),
            write_conflict_strategy: Default::default(),
            #[cfg(feature = "query")]
            text_embedder_override: None,
            semantic_wake: SemanticWake::process(),
            persist_dir: None,
            hold: Arc::default(),
            persistence: None,
            #[cfg(feature = "redb")]
            agent_library: None,
            #[cfg(feature = "redb")]
            agent_library_open: Arc::default(),
            #[cfg(feature = "redb")]
            branch_registry: Arc::default(),
            #[cfg(feature = "redb")]
            doc_state_store: Arc::default(),
            #[cfg(feature = "redb")]
            scheduler_config_store: Arc::default(),
            #[cfg(feature = "redb")]
            graph_source_binding_store: Arc::default(),
            #[cfg(feature = "redb")]
            observe_startup_store: Arc::default(),
            worker_registry: Arc::default(),
            observer_feed: Arc::default(),
            capability_index: Arc::default(),
            #[cfg(feature = "redb")]
            cold_tracker: None,
            #[cfg(feature = "viz-static-export")]
            viz_engine: None,
            max_in_flight: Arc::new(Semaphore::new(16)),
            read_admission: Arc::new(Semaphore::new(16)),
            per_graph_inflight: Arc::default(),
            per_graph_inflight_limit: 8,
            opening_places: Arc::new(crate::opening_wait::OpeningPlaces::quarter_of(16, 8)),
            graph_opened: Arc::default(),
            #[cfg(feature = "sparql")]
            joined_views: Arc::default(),
            write_coalescer: Arc::default(),
            routed_write_coalescer: Arc::default(),
            open_txns: Arc::default(),
            txn_id_gen: Arc::new(TxnIdGen),
            #[cfg(feature = "raft")]
            consensus_fences: Arc::default(),
            txn_ttl_secs: 300,
            txn_max_per_graph: 256,
            txn_max_per_agent: 256,
            max_response_nodes: max_response_nodes_from_env(),
            lazy_open_page_size: None,
            federation_allow: federation_allow_from_env(),
            raft_node_configured: raft_node_configured_from_env(),
            sqlite_transfer_root: sqlite_transfer_root_from_env(),
            connector_pack_importers: connector_pack_importers_from_env(),
            repository_enrichment:
                crate::repository_enrichment::RepositoryEnrichmentPolicy::from_env(),
            max_response_edges: max_response_edges_from_env(),
            #[cfg(feature = "blob")]
            blob: None,
            #[cfg(feature = "blob")]
            blob_cursor_ttl_secs: 300,
            #[cfg(feature = "raft")]
            raft: None,
            #[cfg(feature = "raft")]
            multi_raft: None,
            #[cfg(feature = "tsdb")]
            tsdb_store: None,
            #[cfg(feature = "obs")]
            obs: None,
            // Keep field composition side-effect-free. Production startup
            // installs the optional Kafka sink after constructing state.
            #[cfg(feature = "streaming")]
            cdc: std::sync::OnceLock::new(),
            #[cfg(feature = "wasm-udf")]
            udf_registry: Arc::default(),
            #[cfg(feature = "compute-dist")]
            matviews: Arc::default(),
            #[cfg(feature = "federation")]
            foreign_sources: Default::default(),
            #[cfg(feature = "federation")]
            foreign_reads: Default::default(),
            #[cfg(feature = "kv")]
            kv: None,
            #[cfg(feature = "lake")]
            lake: None,
        }
    }

    /// Build the explicit empty state used by unit and integration tests that
    /// exercise dispatch without a durable backend. Keeping every field in one
    /// constructor makes a newly feature-gated field fail here at compile time
    /// instead of silently disappearing from one test target.
    ///
    /// This is public because Cargo compiles integration-test crates as
    /// dependants of the library, so their fixtures cannot use a `pub(crate)`
    /// test-only constructor.
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn new_for_test(auth_secret: impl Into<String>, isolation: IsolationLayer) -> Self {
        let state = Self::new(
            auth_secret,
            isolation,
            medulla_server_request_identity::server_context::ServerContext::shared_for_tests(),
        );
        #[cfg(feature = "raft")]
        let state = {
            let mut state = state;
            state.install_local_placement_authority();
            state
        };
        state
    }

    /// Build the standard single-system-agent isolation used by wire-level
    /// fixtures. The helper is public for integration tests, whose library
    /// dependency is compiled without `cfg(test)`.
    #[doc(hidden)]
    pub fn test_isolation(agent_id: impl Into<String>) -> IsolationLayer {
        let mut isolation = IsolationLayer::new();
        isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
            agent_id: agent_id.into(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        isolation
    }

    /// [`Self::test_isolation`] whose one agent holds the pack administration role: the
    /// isolation of a fixture that imports connector packs (MEDULLA-TYPED-PACKS-R074.1).
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_pack_admin_isolation(agent_id: &str) -> IsolationLayer {
        let mut isolation = Self::test_isolation(agent_id);
        Self::provision_test_pack_admin(&mut isolation, agent_id);
        isolation
    }

    /// Assign the pack administration role (MEDULLA-TYPED-PACKS-R074.1) to the registered
    /// `agent_id`, the way an operator provisions a role grant on an identity. A fixture that
    /// imports packs provisions its importer this way; nothing bypasses the role check.
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn provision_test_pack_admin(isolation: &mut IsolationLayer, agent_id: &str) {
        let role = medulla_catalog_types::connector_pack::ids::PACK_ADMIN_ROLE;
        let mut identity = isolation
            .get_identity(agent_id)
            .expect("the pack administrator is registered before it is provisioned");
        if !identity.roles.iter().any(|held| held == role) {
            identity.roles.push(role.to_string());
        }
        isolation
            .try_register_agent(identity)
            .expect("the pack administration role is assigned");
    }

    /// The same isolation with every one of `agent_ids` registered as a System-role agent: a
    /// fixture whose second principal must hold admin capability too (a write-back approver).
    #[doc(hidden)]
    #[cfg(any(test, feature = "test-support"))]
    pub fn test_isolation_for(agent_ids: impl IntoIterator<Item = String>) -> IsolationLayer {
        let mut isolation = IsolationLayer::new();
        for agent_id in agent_ids {
            isolation.register_agent(medulla_identity_core_types::acl::AgentIdentity {
                agent_id,
                role: medulla_identity_core_types::acl::AgentRole::System,
                teams: Vec::new(),
                roles: Vec::new(),
            });
        }
        isolation
    }
}

impl medulla_kernel::kernel::persistence::ResidentProjectionHost for ServerState {
    fn resident_graphs(&self) -> Vec<(String, Arc<medulla_graph_core::graph::GraphCore>)> {
        self.registry
            .all_entries()
            .iter()
            .map(|entry| (entry.name.clone(), entry.core.clone()))
            .collect()
    }
}

/// Acquire the process-wide `ServerState` write lock, recording the wait (D-EIMG-2).
///
/// The write lock is the named site `server_state` of the observability lock registry, so
/// `Introspect locks` shows its holder, hold time, waiters and the longest wait
/// (MEDULLA-OBSERVE-R006.4). A hold past `observe.lock_hold_warn_ms` logs at WARN.
pub async fn timed_write(
    state: &std::sync::Arc<tokio::sync::RwLock<ServerState>>,
) -> medulla_observe::registry::locks::Held<tokio::sync::RwLockWriteGuard<'_, ServerState>> {
    let started = std::time::Instant::now();
    let guard = medulla_observe::locks()
        .site("server_state")
        .acquire(state.write())
        .await;
    medulla_kernel::metrics::process()
        .observe_dispatch_lock_wait("write", started.elapsed().as_secs_f64());
    guard
}

#[cfg(test)]
mod construction_tests {
    use super::{IsolationLayer, ServerState};

    /// Pins the baseline `ServerState::new` composes: the admission limits and
    /// transaction bounds, empty registries, and a CDC hub under `streaming`.
    #[test]
    fn new_composes_documented_limits_and_empty_registries() {
        let state = ServerState::new(
            "secret",
            IsolationLayer::new(),
            std::sync::Arc::new(
                medulla_server_request_identity::server_context::ServerContext::fixture(),
            ),
        );
        assert_eq!(state.auth_secret, "secret");
        assert_eq!(state.max_in_flight.available_permits(), 16);
        assert_eq!(state.read_admission.available_permits(), 16);
        assert_eq!(state.per_graph_inflight_limit, 8);
        assert_eq!(
            (
                state.txn_ttl_secs,
                state.txn_max_per_graph,
                state.txn_max_per_agent
            ),
            (300, 256, 256)
        );
        assert!(state.per_graph_inflight.is_empty() && state.open_txns.is_empty());
        assert!(state.persist_dir.is_none() && state.persistence.is_none());
        #[cfg(feature = "blob")]
        assert_eq!(state.blob_cursor_ttl_secs, 300);
    }
}
