//! Startup steps of the `medulla-server` binary.
//!
//! Each function owns one boot concern `run_inner` used to spell out inline:
//! startup refusals, admission sizing, opening one durable store, the shutdown
//! signal, the transports, and the periodic memory/lifecycle sweep ticks. Every
//! refusal keeps its exact message and exit status; a store-open failure stays
//! fatal at boot (loud + early).

#[cfg(feature = "blob")]
use medulla_server_blob::blob::BlobStateExt;
#[cfg(feature = "kv")]
use medulla_server_blob::kv::KvStateExt;
#[cfg(all(feature = "cdc-kafka", feature = "streaming"))]
use medulla_server_cdc::cdc::CdcStateExt;
use std::net::SocketAddr;
use std::sync::Arc;

use tracing::info;

use medulla_direct_state::hold::EngineHold;
use medulla_server_api::state::ServerState;
#[cfg(any(
    all(feature = "redb", feature = "object-store"),
    all(feature = "streaming", feature = "cdc-kafka")
))]
use medulla_types_contract::engine_hold_machine::EngineWork;

/// Service configuration read by the startup steps (the binary flattens this into its CLI).
#[derive(clap::Args, Debug)]
pub struct ServerArgs {
    /// Unix Domain Socket path.
    /// Falls back to $GRAPH_SERVICE_SOCKET, then $XDG_RUNTIME_DIR/medulla.sock,
    /// then /tmp/medulla.sock.
    #[arg(long, env = "GRAPH_SERVICE_SOCKET")]
    pub socket_path: Option<String>,

    /// Octal file-mode applied to the UDS socket right after bind (e.g. `0600`,
    /// `0660`). **Default `0600`** (owner-only) — byte-for-byte today's
    /// hardcoded behavior; set this instead of relying on an external `chmod`
    /// watcher when a non-root client container needs group access (e.g. a
    /// `fsGroup`-owned socket directory under `readOnlyRootFilesystem`).
    /// Validated at startup and REFUSED if it would be world-writable or
    /// world-readable — this can loosen who may `connect()`, never who may
    /// read the graph over that connection (`eg2.` auth still applies), but a
    /// world-open UDS is refused outright rather than accepted and footgunned.
    #[arg(long, default_value = "0600", env = "GRAPH_SERVICE_SOCKET_MODE")]
    pub socket_mode: String,

    /// Serve only native TCP instead of also binding a Unix socket.
    #[arg(long, env = "GRAPH_SERVICE_TCP_ONLY", requires = "tcp_addr")]
    pub tcp_only: bool,

    /// Optional TCP address (e.g., 0.0.0.0:9100). If set, TCP listener is started.
    #[arg(long, env = "GRAPH_SERVICE_TCP_ADDR")]
    pub tcp_addr: Option<String>,

    /// PEM certificate chain for native TCP TLS.
    #[arg(long, env = "GRAPH_SERVICE_TLS_CERT")]
    pub tcp_tls_cert: Option<String>,

    /// PEM private key for native TCP TLS.
    #[arg(long, env = "GRAPH_SERVICE_TLS_KEY", hide_env_values = true)]
    pub tcp_tls_key: Option<String>,

    /// Optional PEM CA bundle for required client-certificate authentication.
    #[arg(long, env = "GRAPH_SERVICE_TLS_CLIENT_CA")]
    pub tcp_tls_client_ca: Option<String>,

    /// Explicit isolated local anonymous mode. Defaults to authenticated.
    #[arg(long, env = "GRAPH_SERVICE_AUTH_MODE", default_value = "authenticated", value_parser = ["authenticated", "none"])]
    pub auth_mode: String,

    /// HMAC-SHA256 shared secret for authentication.
    #[arg(
        long,
        env = "GRAPH_SERVICE_AUTH_SECRET",
        default_value = "",
        hide_env_values = true
    )]
    pub auth_secret: String,

    /// Directory for the authoritative durable store.
    #[arg(long, env = "GRAPH_SERVICE_PERSIST_DIR")]
    pub persist_dir: Option<String>,

    /// Policy for a stale change-envelope version expectation
    /// (MEDULLA-DURABLE-KERNEL-R084.3): refuse, prefer_newer or field_union.
    #[arg(long, env = "MEDULLA_WRITE_CONFLICT_STRATEGY", default_value = "refuse", value_parser = ["refuse", "prefer_newer", "field_union"])]
    pub write_conflict_strategy: String,

    /// `deployment.profile` (MEDULLA-DURABLE-KERNEL-R038.100): `served` (default) or
    /// `embedded`. It changes transport and startup only; a namespace keeps its
    /// declared durability class and redb stays the acknowledgment authority. Any
    /// other value is refused `DEPLOYMENT_PROFILE_UNKNOWN`.
    #[arg(
        long = "deployment-profile",
        env = "MEDULLA_DEPLOYMENT_PROFILE",
        default_value = "served"
    )]
    pub deployment_profile: String,
    /// Ebbinghaus decay sweep interval in seconds (0 = disabled).
    #[arg(long, default_value = "0", env = "GRAPH_SERVICE_DECAY_INTERVAL")]
    pub decay_interval: u64,

    /// Half-life (seconds) for the periodic decay sweep. Default: 7 days.
    #[arg(long, default_value = "604800", env = "GRAPH_SERVICE_DECAY_HALF_LIFE")]
    pub decay_half_life: f64,

    /// Prune nodes/edges whose decayed confidence falls below this floor
    /// (0 = decay only, never prune).
    #[arg(long, default_value = "0.0", env = "GRAPH_SERVICE_DECAY_FLOOR")]
    pub decay_floor: f64,

    /// Prometheus /metrics HTTP listener address (e.g. 127.0.0.1:9101).
    /// Disabled when unset. Separate from the MessagePack RPC transports.
    #[arg(long, env = "GRAPH_SERVICE_METRICS_ADDR")]
    pub metrics_addr: Option<String>,

    /// W3C SPARQL 1.1 Protocol HTTP listener address (e.g. 127.0.0.1:7878), feature
    /// `sparql-http`. Disabled when unset. Lets existing Stardog/Jena/rdflib SPARQL
    /// clients query + update the engine unchanged. Separate from the RPC transports.
    #[arg(long, env = "MEDULLA_SPARQL_ADDR")]
    pub sparql_addr: Option<String>,

    /// CA-16 (DEC-CA-04) `/policy/export` HTTP listener address (e.g.
    /// 127.0.0.1:7879), feature `policy_export`. Disabled when unset. Serves the
    /// M1 row-visibility policy bundle as JSON; admin-gated by an OIDC bearer
    /// token (`kg:admin`/`policy:export`) via the SAME primary-protocol OIDC
    /// validator as the `eg2.` RPC surface (`oidc::JwtValidator::from_env_primary`)
    /// -- no separate credential shape. Separate from the RPC transports.
    #[arg(long, env = "MEDULLA_POLICY_EXPORT_ADDR")]
    pub policy_export_addr: Option<String>,

    /// Loopback address for the authenticated GraphQL subscription SSE carrier
    /// (e.g. 127.0.0.1:7879), feature `graphql`. Non-loopback binds are refused;
    /// remote access must use a same-host TLS reverse proxy. Every subscription
    /// requires a current eg2 envelope, graph ACL, and RLS projection.
    #[arg(long, env = "MEDULLA_GRAPHQL_ADDR")]
    pub graphql_addr: Option<String>,

    /// Maximum concurrent GraphQL SSE handshakes and sessions.
    #[arg(long, env = "MEDULLA_GRAPHQL_MAX_CONNECTIONS", default_value_t = 128)]
    pub graphql_max_connections: usize,

    /// Maximum GraphQL SSE session lifetime before a fresh eg2 envelope is required.
    #[arg(long, env = "MEDULLA_GRAPHQL_MAX_SESSION_SECS", default_value_t = 300)]
    pub graphql_max_session_secs: u64,

    /// Observability log-ingestion HTTP listener address (e.g. 127.0.0.1:5080),
    /// feature `obs` (CONCEPT:AU-KG.ingest.self-ingest/161). Disabled when unset. Accepts OTLP/HTTP
    /// (`/v1/logs`), Elasticsearch `_bulk`/`_doc`, and JSON-lines log records, landing
    /// them in medulla-tsdb series + medulla-text full-text indices and rolling Parquet segments
    /// into the blob CAS. Separate from the RPC transports.
    #[arg(long, env = "MEDULLA_OBS_ADDR")]
    pub obs_addr: Option<String>,

    /// Interactive native-visualization HTTP listener address (e.g.
    /// 127.0.0.1:5090), feature `viz-interactive` (D-VZ-1 lane V3b). Disabled
    /// when unset. Serves the reference WebGPU/WebGL2 client (`GET /`) and the
    /// binary viewport-tile protocol (`GET /tile`) a browser cannot reach over
    /// the length-prefixed MessagePack RPC transports — separate from those and
    /// from every other auxiliary HTTP surface. Loopback-only, like every
    /// auxiliary listener; a remote client goes through a same-host reverse
    /// proxy (this fleet's `edge-ingress`), never a direct non-loopback bind.
    #[arg(long, env = "MEDULLA_VIZ_INTERACTIVE_ADDR")]
    pub viz_interactive_addr: Option<String>,

    /// Iceberg-REST catalog HTTP listener address (e.g. 127.0.0.1:8181), feature
    /// `lake-rest` (INT-P2-3, `iceberg.apache.org/rest-catalog-spec`). Disabled when
    /// unset. Serves list/load (+ a compaction-bridged commit) over the tables the
    /// `lake` materialization tier writes, so a standard Iceberg REST client (PyIceberg/
    /// Spark/Trino) can list + load them. Separate from the RPC transports and the
    /// `/sparql`/`/obs` surfaces.
    #[arg(long, env = "MEDULLA_ICEBERG_ADDR")]
    pub iceberg_addr: Option<String>,

    /// Super-cluster federated-search HTTP listener address (e.g. 127.0.0.1:7900),
    /// feature `federation-search` (CONCEPT:MEDULLA-KG.ontology.federation-client). Disabled when unset. Serves a
    /// `/federated` POST (`{query, lang}`) that fans the read query across the peers in
    /// `MEDULLA_FEDERATION_PEERS` AND the local store, then unions/de-dups +
    /// RRF-re-ranks the partials (a slow/dead peer degrades to `partial: true`). Separate
    /// from the RPC transports and the `/sparql` surface.
    #[arg(long, env = "MEDULLA_FEDERATED_ADDR")]
    pub federated_addr: Option<String>,

    /// Self-terminate after N seconds with ZERO active connections (reference-
    /// counted idle shutdown). 0 or absent ⇒ NEVER self-terminate on idle: the
    /// engine is long-living/persistent and runs forever like a normal server.
    /// N>0 ⇒ a shared tiny daemon shuts itself down (checkpointing cleanly) N
    /// seconds after its last client disconnects; a new connection during the
    /// grace period cancels the timer. SIGTERM/SIGINT graceful shutdown works in
    /// BOTH modes. agent-utilities' EngineResolver passes this to its autostarted
    /// tiny daemon.
    #[arg(long, default_value = "0", env = "MEDULLA_IDLE_SHUTDOWN_SECS")]
    pub idle_shutdown_secs: u64,

    /// `bus.participant_ttl_s`: a bus participant is live while its last
    /// heartbeat is at most this many seconds old (MEDULLA-DURABLE-KERNEL-R095.1001).
    /// Bounds [10, 3600].
    #[arg(long, default_value = "90", env = "MEDULLA_BUS_PARTICIPANT_TTL_S")]
    pub bus_participant_ttl_s: u64,

    /// Knob `identity.ownership_writer_share` (MEDULLA-IDENTITY-R700.2): the
    /// fraction of a graph's writes that earns a non-owner writer the
    /// `Writer` disposition. Range [0.01, 0.5]; out of range refuses startup.
    #[arg(
        long,
        env = "MEDULLA_IDENTITY_OWNERSHIP_WRITER_SHARE",
        default_value_t = medulla_isolation::isolation::ownership::DEFAULT_OWNERSHIP_WRITER_SHARE,
        value_parser = parse_ownership_writer_share
    )]
    pub identity_ownership_writer_share: f64,
}

fn parse_ownership_writer_share(raw: &str) -> Result<f64, String> {
    let value: f64 = raw
        .parse()
        .map_err(|error| format!("identity.ownership_writer_share: {error}"))?;
    medulla_isolation::isolation::ownership::OwnershipWriterShare::new(value)
        .map(|share| share.get())
}

pub fn native_tcp_addr_is_loopback(addr: &str) -> bool {
    addr.parse::<SocketAddr>()
        .map(|value| value.ip().is_loopback())
        .unwrap_or_else(|_| {
            addr.rsplit_once(':')
                .map(|(host, port)| {
                    host.trim_matches(|character| character == '[' || character == ']')
                        .eq_ignore_ascii_case("localhost")
                        && !port.is_empty()
                        && port.chars().all(|character| character.is_ascii_digit())
                })
                .unwrap_or(false)
        })
}

type SharedState = Arc<tokio::sync::RwLock<ServerState>>;
type BoxError = Box<dyn std::error::Error>;

fn exit_with(message: impl std::fmt::Display, code: i32) -> ! {
    eprintln!("error: {message}");
    std::process::exit(code);
}

pub fn socket_mode_or_exit(raw: &str) -> u32 {
    crate::transport::parse_unix_socket_mode(raw).unwrap_or_else(|reason| {
        exit_with(
            format_args!("invalid --socket-mode/GRAPH_SERVICE_SOCKET_MODE {raw:?}: {reason}"),
            2,
        )
    })
}

/// Apply `--bus-participant-ttl-s`; an out-of-bounds value exits before any listener binds.
#[cfg(any(
    feature = "server",
    feature = "query",
    feature = "security",
    feature = "redb"
))]
pub fn bus_participant_ttl_or_exit(ttl_s: u64) {
    if let Err(reason) = medulla_h_graph_gateway::graph_ops::bus::set_participant_ttl_s(ttl_s) {
        exit_with(format_args!("invalid --bus-participant-ttl-s: {reason}"), 2);
    }
}

/// Security gate: an auth secret and a durable-state directory are mandatory.
pub fn require_secret_and_persist_dir(auth_secret: &str, persist_dir: Option<&str>) {
    if auth_secret.is_empty() {
        exit_with(
            "no auth secret configured — refusing to start.\n\
             Set GRAPH_SERVICE_AUTH_SECRET (or pass --auth-secret) to enable \
             HMAC-SHA256 authentication.",
            2,
        );
    }
    if persist_dir.is_none() {
        exit_with(
            "the served engine requires an externally configured durable-state directory",
            2,
        );
    }
}

/// Validate the TCP TLS configuration (both halves or neither; TLS for any
/// non-loopback address) and prepare it.
pub async fn prepare_tcp_tls(
    args: &ServerArgs,
) -> Result<Option<crate::transport::PreparedTcpTls>, BoxError> {
    let config = match (&args.tcp_tls_cert, &args.tcp_tls_key) {
        (Some(cert_path), Some(key_path)) => Some(crate::transport::TcpTlsConfig {
            cert_path: cert_path.clone(),
            key_path: key_path.clone(),
            client_ca_path: args.tcp_tls_client_ca.clone(),
        }),
        (None, None) if args.tcp_tls_client_ca.is_none() => None,
        _ => exit_with(
            "native TCP TLS requires both certificate and private-key material",
            2,
        ),
    };
    let insecure_remote = |addr: &str| !native_tcp_addr_is_loopback(addr) && config.is_none();
    if args.tcp_addr.as_deref().is_some_and(insecure_remote) {
        exit_with("non-loopback native TCP requires TLS", 2);
    }
    Ok(match config {
        Some(tls) => Some(crate::transport::prepare_tcp_tls(tls).await?),
        None => None,
    })
}

/// Detect the host capacity and log the startup banner, including the native
/// TCP listener's TLS posture when one is configured.
pub fn detect_capacity_and_log_startup(
    args: &ServerArgs,
    tcp_tls: bool,
) -> medulla_resource::Capacity {
    info!("Starting medulla-server");
    if medulla_types_contract::readiness_report::certification_posture_set() {
        tracing::warn!(
            posture = medulla_types_contract::readiness_report::CERTIFICATION_POSTURE_ENV,
            "CERTIFICATION POSTURE ACTIVE: this is a test engine whose certification fault may be armed; a production deploy must never carry it"
        );
    }
    if args.tcp_only {
        info!("  Native TCP-only transport configured");
    } else {
        info!("  UDS: private local socket configured");
    }
    let capacity = medulla_resource::detect_capacity();
    info!(
        "  Capacity: {}, {} MiB RAM, tier {:?} (auto-sizing inflight/writer/node-cap defaults)",
        medulla_resource::configured_cpus()
            .map_or_else(|refusal| refusal, |choice| choice.describe()),
        capacity.total_ram_bytes / (1024 * 1024),
        capacity.tier
    );
    if capacity.total_ram_bytes == 0 {
        tracing::warn!(
            "  RAM undetectable (non-Linux or a restricted /proc) — defaulting the \
             per-graph node cap to a conservative {} (the same cap a real 1 GiB Pi \
             gets); override with MEDULLA_MAX_NODES_PER_GRAPH",
            capacity.node_cap()
        );
    }
    if args.tcp_addr.is_some() {
        info!(
            "  TCP: configured (tls={}, mtls={})",
            tcp_tls,
            args.tcp_tls_client_ca.is_some()
        );
    }
    info!("  Auth: enabled");
    capacity
}

/// The exit code of a stop that left a store unclosed, was cut off by a second signal, or did not
/// end by itself (MEDULLA-DURABLE-KERNEL-R006.9). No answered write is lost in any of these cases.
pub const EXIT_UNCLEAN_STOP: i32 = 75;

/// How often a stop that waits for a store says so in the log.
#[cfg(feature = "redb")]
const CLOSE_PROGRESS: std::time::Duration = std::time::Duration::from_secs(10);

/// Commit the writer work that is not answered yet and close every store, once the accept loop has
/// exited. It waits as long as the stores need.
pub fn flush_durable_state(
    server: &medulla_server_api_knob_config::server_context::ServerContext,
    persistence: Persistence,
    persist_dir: Option<&str>,
) {
    info!("Accept loop stopped — flushing durable state");
    match server.seal_replay_ledger() {
        Ok(handed_off) => info!("Request replay window handed off ({handed_off} nonces)"),
        Err(error) => tracing::warn!(
            "Request replay handoff failed; the next start refuses the last accepted second: {error}"
        ),
    }
    // Every store makes its closing commit at once, on its own thread, and only then scans its rows
    // for the clean marker. A stop that the platform cuts off during a scan leaves closed files.
    #[cfg(feature = "redb")]
    let closing = persist_dir.map(|dir| begin_store_closes(std::path::Path::new(dir)));
    if let Some(p) = &persistence {
        p.shutdown();
    }
    #[cfg(feature = "redb")]
    closing.into_iter().flatten().for_each(finish_store_close);
    #[cfg(not(feature = "redb"))]
    let _ = persist_dir;
}

/// One store that closes on its own thread, with its name.
#[cfg(feature = "redb")]
type ClosingStore = (String, std::thread::JoinHandle<()>);

/// Start to close every open store except the graph shards, which the persistence backend stops.
/// Some of these stores sit in process-wide slots that nothing drops.
#[cfg(feature = "redb")]
fn begin_store_closes(persist_dir: &std::path::Path) -> Vec<ClosingStore> {
    medulla_storage::open_stores(persist_dir)
        .into_iter()
        .filter(|store| !store.is_graph_shard())
        .filter_map(|store| {
            let name = store.path().display().to_string();
            let thread = std::thread::Builder::new()
                .name("store-close".to_string())
                .spawn(move || store.close());
            match thread {
                Ok(thread) => Some((name, thread)),
                Err(error) => {
                    tracing::error!(store = %name, "a store can not be closed: {error}");
                    None
                }
            }
        })
        .collect()
}

#[cfg(feature = "redb")]
fn finish_store_close((name, thread): ClosingStore) {
    let waited = medulla_kernel::bounded_join::join_reporting(
        thread,
        "closing the store",
        CLOSE_PROGRESS,
        |elapsed| {
            info!(
                store = %name,
                waited_s = elapsed.as_secs(),
                "still closing a store: its rows are read once before it is marked clean"
            );
        },
    );
    if let Err(error) = waited {
        tracing::error!(store = %name, "a store did not close cleanly: {error}");
    }
}

/// What a finished engine hands to the end of the process: the lock on its data directory, so
/// that no other engine opens a store before [`finish_shutdown`] has looked at it.
pub struct StoppedEngine {
    pub persist_dir: Option<String>,
    pub persist_lock: Option<medulla_core_lifecycle::persist_lock::PersistDirLock>,
}

/// The end of a stop, after the runtime and every task are gone. `Shutdown complete` and exit code
/// 0 stand for: every store this process opened is closed. Otherwise the log names the stores and
/// the code is [`EXIT_UNCLEAN_STOP`].
pub fn finish_shutdown(stopped: StoppedEngine) -> i32 {
    let code = shutdown_result(stopped.persist_dir.as_deref());
    drop(stopped.persist_lock);
    code
}

fn shutdown_result(persist_dir: Option<&str>) -> i32 {
    #[cfg(feature = "redb")]
    if let Some(dir) = persist_dir {
        let unclosed = medulla_storage::unclosed_stores(std::path::Path::new(dir));
        if !unclosed.is_empty() {
            for (store, reason) in &unclosed {
                tracing::error!(
                    code = "STORE_NOT_CLOSED",
                    store = %store.display(),
                    "a store is not closed: {reason}"
                );
            }
            tracing::error!(
                "Shutdown incomplete: {} store(s) are not closed. Every answered write is on disk; the next start repairs and reads these stores",
                unclosed.len()
            );
            return EXIT_UNCLEAN_STOP;
        }
    }
    #[cfg(not(feature = "redb"))]
    let _ = persist_dir;
    info!("Shutdown complete");
    0
}

/// How long the end of the runtime may take after the stores are closed. A task that is still in a
/// long computation is left behind: nothing it does can reach a closed store.
pub const RUNTIME_TEARDOWN: std::time::Duration = std::time::Duration::from_secs(30);

/// The shutdown watchdog's ceiling in seconds, counted from the closed stores. It is longer than
/// [`RUNTIME_TEARDOWN`], so it fires only when even that bounded end hangs.
const SHUTDOWN_WATCHDOG_SECS: u64 = 60;

/// Spawn the shutdown watchdog. Call it right after [`flush_durable_state`]: closing the stores
/// takes as long as it takes, and the watchdog must not cut it off. From there a holder or a task
/// in a long sync section could still keep the process alive forever. The watchdog is a plain OS
/// thread (it must survive whatever the runtime waits on, so it can never be a task): it reports
/// every thread it can see and ends the process with [`EXIT_UNCLEAN_STOP`], never with success.
pub fn spawn_shutdown_watchdog() {
    let _ = std::thread::Builder::new()
        .name("shutdown-watchdog".to_string())
        .spawn(|| {
            std::thread::sleep(std::time::Duration::from_secs(SHUTDOWN_WATCHDOG_SECS));
            tracing::error!(
                code = "SHUTDOWN_WATCHDOG_FIRED",
                "the process outlived the durable flush; the runtime teardown is waiting on a holder or a task that never ends"
            );
            #[cfg(target_os = "linux")]
            watchdog_thread_snapshot();
            std::process::exit(EXIT_UNCLEAN_STOP);
        });
}

/// The watchdog's mechanical thread evidence on Linux: every OS thread's id,
/// name, state and wait channel. A task stuck in a long sync section pins its
/// worker thread, which shows here by name and state. Tokio task stacks are
/// not OS stacks, and reading another thread's stack needs external tooling
/// the shutdown path must not invoke.
#[cfg(target_os = "linux")]
fn watchdog_thread_snapshot() {
    let Ok(tasks) = std::fs::read_dir("/proc/self/task") else {
        return;
    };
    for entry in tasks.flatten() {
        let tid = entry.file_name().to_string_lossy().into_owned();
        let read = |file: &str| {
            std::fs::read_to_string(entry.path().join(file))
                .unwrap_or_default()
                .trim()
                .to_string()
        };
        // `stat` carries the state as the first field after the comm parens.
        let state = read("stat")
            .rsplit_once(')')
            .and_then(|(_, rest)| rest.trim().chars().next())
            .unwrap_or('?');
        tracing::error!(
            tid = %tid,
            thread = %read("comm"),
            state = %state,
            wchan = %read("wchan"),
            "shutdown watchdog: one thread of the hung process"
        );
    }
}

/// Refuse to start if another engine already owns this persist dir; the lock is
/// held for the whole process lifetime by the caller.
pub fn acquire_persist_lock(
    persist_dir: Option<&str>,
) -> Option<medulla_core_lifecycle::persist_lock::PersistDirLock> {
    let dir = persist_dir?;
    let lock =
        medulla_core_lifecycle::persist_lock::acquire(dir).unwrap_or_else(|e| exit_with(e, 1));
    info!("Acquired the configured single-writer persistence lock");
    // A store that is refused stays as it is, so nothing is made beside it before.
    migrate_stores_on_open(dir, &lock);
    let left = medulla_direct_state::ephemeral::serve_from(std::path::Path::new(dir))
        .unwrap_or_else(|error| {
            exit_with(format!("the directory for ephemeral files: {error}"), 1)
        });
    if left > 0 {
        info!("Removed {left} ephemeral files of an earlier process");
    }
    Some(lock)
}

/// Migrate an older but supported store before anything opens it, under the
/// lock just taken (MEDULLA-DURABLE-KERNEL-R070.1). With the switch off, nothing is
/// migrated and `open_persistence` refuses such a store and names the command.
#[cfg(feature = "redb")]
fn migrate_stores_on_open(dir: &str, lock: &medulla_core_lifecycle::persist_lock::PersistDirLock) {
    use medulla_persistence_ops::store_upgrade as upgrade;

    upgrade::admit_engine(std::path::Path::new(dir), lock)
        .unwrap_or_else(|error| exit_with(error, 1));
    let step = medulla_observe::startup().step("store_migration", "");
    let enabled = upgrade::auto_migrate_enabled().unwrap_or_else(|error| exit_with(error, 2));
    if !enabled {
        step.skipped("automatic store migration is off");
        info!(
            "Automatic store migration is off ({}=false)",
            upgrade::AUTO_MIGRATE_ENV
        );
        medulla_kernel::metrics::process().store_migration_step("run", "disabled");
        return;
    }
    let migration = match upgrade::migrate_on_open(std::path::Path::new(dir), lock) {
        Ok(migration) => migration,
        Err(error) => {
            step.failed("STORE_MIGRATION_FAILED");
            exit_with(error, 1)
        }
    };
    if let Some(refusal) = migration.startup_refusal() {
        step.refused("STORE_MIGRATION_REFUSED");
        exit_with(format!("{refusal}\n{}", migration.unchanged_note()), 1);
    }
    step.ok();
}

#[cfg(not(feature = "redb"))]
fn migrate_stores_on_open(
    _dir: &str,
    _lock: &medulla_core_lifecycle::persist_lock::PersistDirLock,
) {
}

/// A positive `variable` override, bounded by `bound`. Absent, unparsable and
/// zero values yield `None`.
fn bounded_env_override(variable: &str, bound: usize) -> Option<usize> {
    std::env::var(variable)
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .map(|value| medulla_resource::bound_explicit(value, bound))
}

/// Bound an explicit `requested` value by `automatic`, warning when it clamps.
fn clamp_to_automatic(variable: &str, requested: usize, automatic: usize) -> usize {
    let bounded = medulla_resource::bound_explicit(requested, automatic);
    if bounded != requested {
        tracing::warn!(
            requested,
            bounded,
            automatic,
            "{variable} exceeds cgroup-aware automatic capacity; clamping"
        );
    }
    bounded
}

/// In-flight admission sizing (CONCEPT:AU-KG.backend.b-auto-size).
pub struct AdmissionLimits {
    pub max_in_flight: usize,
    pub per_graph_inflight_limit: usize,
    pub read_reserved: usize,
}

/// Size the admission pools from effective CPU capacity. A positive env
/// override can only lower each cgroup-aware default.
pub fn admission_limits(capacity: &medulla_resource::Capacity) -> AdmissionLimits {
    let automatic_max_in_flight = capacity.max_inflight();
    let max_in_flight = std::env::var("MEDULLA_MAX_INFLIGHT")
        .ok()
        .and_then(|v| v.parse::<usize>().ok())
        .filter(|&n| n > 0)
        .map(|value| clamp_to_automatic("MEDULLA_MAX_INFLIGHT", value, automatic_max_in_flight))
        .unwrap_or(automatic_max_in_flight);
    // Per-graph fairness cap (Phase C-D): default to a quarter of the global pool
    // so any one hot graph holds at most 25% of capacity and ~4 graphs can saturate
    // the server, instead of a single tenant monopolizing all in-flight slots.
    let per_graph_inflight_limit =
        bounded_env_override("MEDULLA_MAX_INFLIGHT_PER_GRAPH", max_in_flight)
            .unwrap_or_else(|| (max_in_flight / 4).max(1));
    // Reserved READ-admission lane (CONCEPT:MEDULLA-KG.coordination.reserved-read-lane): a
    // dedicated pool of in-flight slots that ONLY reads/queries may use, so a write
    // firehose that saturates the global pool + per-graph cap can never shed an
    // interactive MCP read to BUSY (an eighth of the admission cap, floored).
    let automatic_read_reserved = capacity.read_reserved().min(max_in_flight).max(1);
    let read_reserved = bounded_env_override("MEDULLA_READ_RESERVED", automatic_read_reserved)
        .unwrap_or(automatic_read_reserved);
    info!(
        "Backpressure: max in-flight = {} (per-graph cap = {}, reserved read lane = {})",
        max_in_flight, per_graph_inflight_limit, read_reserved
    );
    // The in-flight request registry is bounded by the same admission cap (MEDULLA-OBSERVE-R006.2).
    medulla_observe::requests().set_capacity(max_in_flight);
    // Per-graph write coalescer (CONCEPT:MEDULLA-KG.sharding.per-graph-write-coalescer): batch
    // size auto-sized from cpu count and always enabled with bounded queues.
    let coalescer = medulla_kernel::write_coalescer::CoalescerConfig::auto();
    info!(
        "Write coalescer: batch up to {} ops/lock (queue {}, linger {:?})",
        coalescer.max_batch, coalescer.queue_capacity, coalescer.max_linger
    );
    AdmissionLimits {
        max_in_flight,
        per_graph_inflight_limit,
        read_reserved,
    }
}

type Persistence = Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>;

/// The durable store of the engine with the hold of its data directory.
type HeldPersistence = (Persistence, Arc<EngineHold>);

/// The served engine has one durability implementation: authoritative redb.
/// Every acknowledged mutation crosses the commit barrier, and bounded writer
/// queues apply backpressure rather than dropping work.
#[cfg(feature = "redb")]
pub fn open_persistence(
    persist_dir: Option<&str>,
    capacity: &medulla_resource::Capacity,
) -> HeldPersistence {
    let Some(dir) = persist_dir else {
        return (None, Arc::default());
    };
    let automatic_writer_queue = capacity.writer_queue();
    let queue = bounded_env_override("MEDULLA_REDB_WRITER_QUEUE", automatic_writer_queue)
        .unwrap_or(automatic_writer_queue);
    refuse_upgradable_stores(dir);
    #[cfg(not(feature = "object-store"))]
    open_configured_object_store();
    info!("Persistence: authoritative redb (queue {})", queue);
    let cache_bytes = usize::try_from(
        medulla_server_api_knob_config::knob_config::knobs().store_redb_cache_bytes,
    )
    .unwrap_or(usize::MAX);
    let store_options = medulla_storage::StoreOpenOptions::default()
        .with_cache_bytes(cache_bytes)
        .unwrap_or_else(|error| exit_with(format_args!("store.redb_cache_bytes: {error}"), 1));
    // The at-rest key is resolved ONCE here, by the composition, and handed to the store.
    let crypto = medulla_kernel::crypto::AtRestConfig::from_env()
        .unwrap_or_else(|error| exit_with(format_args!("at-rest encryption config: {error}"), 1));
    let backend = medulla_persistence::redb_backend::RedbBackend::open_with_store_options(
        dir.to_string(),
        queue,
        store_options,
        &crypto,
    )
    .unwrap_or_else(|error| {
        exit_with(
            format_args!("failed to open durable graph store: {error}"),
            1,
        )
    });
    // The open wrote the engine record, and the object root asks the hold.
    let hold = EngineHold::open(std::path::Path::new(dir));
    #[cfg(feature = "object-store")]
    let backend = {
        let mut backend = backend;
        attach_configured_object_store(&mut backend, &hold);
        backend
    };
    (Some(Arc::new(backend)), hold)
}

/// Read `MEDULLA_STORAGE_BACKEND` at startup, open an `object_store` spec
/// through the backend factory (MEDULLA-OBJECT-STORAGE-BACKEND-R002.1), restore
/// the graphs the root holds into the local store, and make the local store
/// publish every commit to the root before its ack (R002, R003). A spec that
/// does not parse, admit or open, or a root that does not restore, refuses
/// startup with its wire code. A held engine opens the root and leaves it as it is.
#[cfg(all(feature = "redb", feature = "object-store"))]
fn attach_configured_object_store(
    backend: &mut medulla_persistence::redb_backend::RedbBackend,
    hold: &Arc<EngineHold>,
) {
    match medulla_persistence::object_store_backend::attach_from_env(backend, Arc::clone(hold)) {
        Ok(None) => {}
        Ok(Some(_)) if !hold.allows(EngineWork::ObjectRoot) => tracing::warn!(
            "HELD: the object root is not read and not written, and a write to a graph is refused, \
             until an administrator releases the engine"
        ),
        Ok(Some(restored)) => info!(
            "Persistence: object-store backend attached, {restored} batches restored from the root"
        ),
        Err(error) => exit_with(format_args!("invalid storage backend: {error}"), 1),
    }
}

/// Without the `object-store` feature an `object_store` spec refuses startup
/// rather than silently serving from redb.
#[cfg(all(feature = "redb", not(feature = "object-store")))]
fn open_configured_object_store() {
    let setting = std::env::var("MEDULLA_STORAGE_BACKEND").ok();
    match medulla_storage_backend_spec::StorageBackendSpec::from_setting(setting.as_deref()) {
        Ok(medulla_storage_backend_spec::StorageBackendSpec::Local) => {}
        Ok(_) => exit_with(
            "invalid storage backend: the object_store backend needs the `object-store` feature",
            1,
        ),
        Err(error) => exit_with(
            format_args!("invalid storage backend: STORAGE_BACKEND_UNKNOWN: {error:?}"),
            1,
        ),
    }
}

/// Log whether the configured SPARQL federation endpoint is reachable.
///
/// Best-effort and logged, never enforced: startup continues either way. It
/// runs the same guarded service client the live `SERVICE <endpoint> {…}`
/// dispatch uses, so a reachable line is evidence the federation path works.
/// A no-op unless both `MEDULLA_FUSEKI_HEALTH_CHECK_ENDPOINT` (the
/// endpoint to probe) and `MEDULLA_SPARQL_SERVICE_ALLOW` (the
/// fail-closed allowlist) are set.
pub fn run_fuseki_startup_health_check() {
    #[cfg(feature = "sparql-fuseki")]
    {
        let outcome = medulla_h_sparql::sparql_service::startup_health_check();
        match outcome {
            medulla_h_sparql::sparql_service::HealthCheckOutcome::Reachable { .. } => {
                info!("{}", outcome.summary());
            }
            medulla_h_sparql::sparql_service::HealthCheckOutcome::NotConfigured => {
                tracing::debug!("{}", outcome.summary());
            }
            _ => tracing::warn!("{}", outcome.summary()),
        }
    }
}

/// A data directory still holding a store that a registered offline upgrade
/// applies to is refused before any store is opened, with that store's named
/// error and the exact operator command. Automatic migration at lock time
/// leaves no such store, so this refuses only with the switch off.
#[cfg(feature = "redb")]
fn refuse_upgradable_stores(dir: &str) {
    let checked =
        medulla_persistence_ops::store_upgrade::refuse_upgradable_stores(std::path::Path::new(dir));
    if let Err(refusal) = checked {
        exit_with(refusal, 1);
    }
}

/// `RedbBackend` is gated behind the `redb` feature, so a build without it fails
/// loudly at boot on an attempted `--persist-dir` rather than silently
/// downgrading to in-memory.
#[cfg(not(feature = "redb"))]
pub fn open_persistence(
    persist_dir: Option<&str>,
    _capacity: &medulla_resource::Capacity,
) -> HeldPersistence {
    if persist_dir.is_some() {
        exit_with(
            "--persist-dir requires a redb-enabled build (the `redb` feature is not compiled in)",
            2,
        );
    }
    (None, Arc::default())
}

/// Native time-series store (feature `tsdb`): a durable `series.redb` beside the
/// graph shards when a persist dir is set, else a process-temp file.
#[cfg(feature = "tsdb")]
pub fn open_tsdb_store(persist_dir: Option<&str>) -> Option<Arc<medulla_tsdb::store::SeriesStore>> {
    let path = match persist_dir {
        Some(dir) => std::path::Path::new(dir).join("series.redb"),
        None => std::env::temp_dir().join(format!("medulla-tsdb-{}.redb", std::process::id())),
    };
    let authority = medulla_kernel::store_authority::process_authority();
    let verifier = medulla_kernel::store_authority::process_verifier();
    match medulla_tsdb::store::SeriesStore::open(
        &path,
        verifier,
        authority.principal(),
        &authority.proof(),
    ) {
        Ok(store) => {
            info!("Time-series store (tsdb): durable store ready");
            Some(Arc::new(store))
        }
        Err(e) => {
            tracing::error!("failed to open durable time-series store: {e}");
            std::process::exit(1);
        }
    }
}

#[cfg(feature = "blob")]
type BlobSubstrate = (Option<Arc<medulla_server_blob::blob::BlobCursors>>, u64);

/// Streamed content-addressed BLOB substrate (CONCEPT:MEDULLA-KG.storage.blob-namespace).
/// With no persist dir there is no durable place for the bytes, so the substrate
/// is disabled and the Blob* methods report "not available".
#[cfg(feature = "blob")]
pub fn open_blob_substrate(persist_dir: Option<&str>) -> BlobSubstrate {
    let ttl = std::env::var("MEDULLA_BLOB_CURSOR_TTL_SECS")
        .ok()
        .and_then(|v| v.parse().ok())
        .filter(|&n| n > 0)
        .unwrap_or(300u64);
    let Some(dir) = persist_dir else {
        tracing::warn!("Blob substrate disabled: no persist dir (blob bytes need durable storage)");
        return (None, ttl);
    };
    let store = open_blob_chunk_store(dir);
    info!("Blob substrate: durable content-addressed CAS ready");
    (
        Some(Arc::new(medulla_server_blob::blob::BlobCursors::new(store))),
        ttl,
    )
}

#[cfg(all(feature = "blob", feature = "blob-s3"))]
fn open_blob_chunk_store(dir: &str) -> Arc<dyn medulla_server_blob::blob::ChunkStore> {
    match medulla_server_blob::blob::s3::S3ChunkStore::open(dir) {
        Ok(store) => Arc::new(store),
        Err(e) => exit_with(format_args!("failed to open durable blob-s3 CAS: {e}"), 1),
    }
}

#[cfg(all(feature = "blob", not(feature = "blob-s3")))]
fn open_blob_chunk_store(dir: &str) -> Arc<dyn medulla_server_blob::blob::ChunkStore> {
    match medulla_server_blob::blob::RedbChunkStore::open(dir) {
        Ok(store) => Arc::new(store),
        Err(e) => exit_with(format_args!("failed to open durable blob CAS: {e}"), 1),
    }
}

/// Generic Key→Value store (feature `kv`): a durable `{persist_dir}/kv.redb` when
/// a persist dir is set, else an in-memory scratch map.
#[cfg(feature = "kv")]
pub fn open_kv_store(persist_dir: Option<&str>) -> Option<Arc<medulla_server_blob::kv::KvStore>> {
    let store = medulla_server_blob::kv::KvStore::open(persist_dir)
        .unwrap_or_else(|e| exit_with(format_args!("failed to open kv store: {e}"), 1));
    if store.is_durable() {
        info!(
            "Key→Value store (kv): durable kv.redb (CONCEPT:MEDULLA-OS.config.configurable-listeners)"
        );
    } else {
        info!("Key→Value store (kv): in-memory scratch — no persist dir");
    }
    Some(Arc::new(store))
}

/// Every durable store the served state owns, opened at boot.
pub struct DurableStores {
    pub persistence: Persistence,
    /// The hold of the data directory (MEDULLA-DURABLE-KERNEL-R862.20).
    hold: Arc<EngineHold>,
    #[cfg(feature = "tsdb")]
    tsdb_store: Option<Arc<medulla_tsdb::store::SeriesStore>>,
    #[cfg(feature = "blob")]
    blob: BlobSubstrate,
    #[cfg(feature = "kv")]
    kv: Option<Arc<medulla_server_blob::kv::KvStore>>,
}

/// Open the persistence backend and the feature-gated tsdb/blob/kv stores, in
/// that order.
pub fn open_durable_stores(
    persist_dir: Option<&str>,
    capacity: &medulla_resource::Capacity,
) -> DurableStores {
    let (persistence, hold) = open_persistence(persist_dir, capacity);
    DurableStores {
        persistence,
        hold,
        #[cfg(feature = "tsdb")]
        tsdb_store: open_tsdb_store(persist_dir),
        #[cfg(feature = "blob")]
        blob: open_blob_substrate(persist_dir),
        #[cfg(feature = "kv")]
        kv: open_kv_store(persist_dir),
    }
}

/// Map the `--write-conflict-strategy` value to the typed policy
/// (MEDULLA-DURABLE-KERNEL-R084.3). Clap already restricts the value set.
pub fn parse_write_conflict_strategy(
    value: &str,
) -> medulla_mutation_types::write_conflict::MergeStrategy {
    use medulla_mutation_types::write_conflict::MergeStrategy;
    match value {
        "prefer_newer" => MergeStrategy::PreferNewer,
        "field_union" => MergeStrategy::FieldUnion,
        _ => MergeStrategy::Refuse,
    }
}

/// Install the values sized or opened at boot into the canonical state.
///
/// The complete feature-gated field composition stays in `ServerState::new`;
/// startup overrides only these values, so the orchestration path cannot drift
/// from other state users.
pub fn compose_server_state(
    mut state: ServerState,
    persist_dir: Option<String>,
    stores: DurableStores,
    limits: &AdmissionLimits,
    (txn_ttl_secs, txn_max_per_graph, txn_max_per_agent): (u64, usize, usize),
) -> ServerState {
    crate::seams_install::install_state_seams(&state);
    #[cfg(feature = "plan-modalities")]
    crate::plan_modalities::register_plan_modalities()
        .expect("plan modality registration and store authority are consistent");
    #[cfg(feature = "query")]
    crate::query_encoders::register_query_encoders()
        .expect("the bound query encoders register into the modality encoder registry");
    #[cfg(all(feature = "streaming", feature = "cdc-kafka"))]
    if let Some(hub) = state.cdc_hub() {
        // CA-11 (DEC-CA-03): install the optional Kafka sink exactly once,
        // after pure state composition and before any listener can serve.
        crate::cdc_sink::install_from_env(hub);
    }
    #[cfg(feature = "redb")]
    {
        // Upper-crate service handles are type-erased on `ServerState`; the
        // composition root installs the always-present ones (R056.8).
        use medulla_persistence_auxiliary_stores::cold_offload::ColdTrackerStateExt;
        let _ = state.ensure_cold_tracker();
    }
    #[cfg(feature = "lake")]
    {
        use medulla_server_lake::lake::LakeStateExt;
        state.set_lake(Arc::default());
    }
    state.hold = stores.hold;
    if persist_dir.is_some() {
        #[cfg(all(feature = "streaming", feature = "cdc-kafka"))]
        if let Some(hub) = state
            .cdc_hub()
            .filter(|_| !state.hold.allows(EngineWork::ChangeStream))
        {
            hub.hold_sink();
        }
        if let Some(record) = state.hold.held() {
            tracing::warn!(
                "HELD: this engine fires no schedule, delivers no outbox row and hands out no \
                 work until an administrator releases it with {}: {}",
                medulla_direct_state::hold::RELEASE_OPERATION,
                record.reason()
            );
        }
    }
    state.persist_dir = persist_dir;
    state.persistence = stores.persistence;
    state.max_in_flight = Arc::new(tokio::sync::Semaphore::new(limits.max_in_flight));
    state.read_admission = Arc::new(tokio::sync::Semaphore::new(limits.read_reserved));
    state.per_graph_inflight_limit = limits.per_graph_inflight_limit;
    state.opening_places = Arc::new(medulla_server_api::opening_wait::OpeningPlaces::quarter_of(
        limits.max_in_flight,
        limits.per_graph_inflight_limit,
    ));
    state.txn_ttl_secs = txn_ttl_secs;
    state.txn_max_per_graph = txn_max_per_graph;
    state.txn_max_per_agent = txn_max_per_agent;
    #[cfg(feature = "blob")]
    {
        let (blob, ttl) = stores.blob;
        state.set_blob_cursors(blob);
        state.blob_cursor_ttl_secs = ttl;
    }
    #[cfg(feature = "tsdb")]
    {
        state.tsdb_store = stores.tsdb_store;
    }
    #[cfg(feature = "kv")]
    {
        state.set_kv_store(stores.kv);
    }
    state
}

/// Name every stored approval request that nobody can decide (MEDULLA-SRC-AUTH-R003.7). The start
/// goes on: the other authorization records are not affected.
#[cfg(feature = "security")]
fn report_undecided_governed_changes(isolation: &medulla_isolation::isolation::IsolationLayer) {
    let rbac = isolation.rbac();
    let ledger = rbac.governed();
    let undecidable: Vec<&str> = ledger
        .undecidable_ids(isolation.governed_now_ms())
        .collect();
    if !undecidable.is_empty() {
        tracing::warn!(
            count = undecidable.len(),
            change_ids = ?undecidable,
            "governed changes without a recorded tenant cannot be approved or used: withdraw them and propose them again"
        );
    }
    let unreadable: Vec<&str> = ledger.unreadable_ids().collect();
    if !unreadable.is_empty() {
        tracing::error!(
            count = unreadable.len(),
            change_ids = ?unreadable,
            "stored governed changes cannot be read: they stay in the store and every use of them is refused"
        );
    }
}

/// RLS is unconditionally default-deny: every served request carries a verified
/// tenant context and resolves through provisioned durable identity/RBAC policy
/// before any row is exposed.
#[cfg(feature = "security")]
pub fn open_isolation_layer(
    server: &medulla_server_api_knob_config::server_context::ServerContext,
    auth_secret: &str,
    persist_dir: Option<&str>,
    anonymous: bool,
) -> medulla_isolation::isolation::IsolationLayer {
    info!("RLS default-deny ACTIVE: rows require explicit public visibility or an owner grant");
    let Some(dir) = persist_dir else {
        exit_with(
            "secure request context requires --persist-dir / GRAPH_SERVICE_PERSIST_DIR for durable identity policy and replay state",
            1,
        );
    };
    let authority = medulla_kernel::store_authority::process_authority();
    let mut isolation = medulla_isolation::isolation::IsolationLayer::with_persist_dir(
        dir,
        authority.as_ref(),
        authority.principal(),
        &authority.proof(),
    )
    .unwrap_or_else(|error| {
        exit_with(
            format_args!("could not open durable identity/RBAC policy: {error}"),
            1,
        )
    })
    .with_governed_clock(std::sync::Arc::new(
        medulla_kernel::kernel::dispatch_support::EngineClock,
    ));
    report_undecided_governed_changes(&isolation);
    // MEDULLA-IDENTITY-R760.3: housekeeping runs as the one engine maintenance principal,
    // registered at boot and never System. The first-run identity bootstrap owns the first
    // identity of an empty store, so the registration waits for it to close; the row rule
    // and the write refusal match the principal by name either way.
    if let Err(error) = isolation.register_maintenance_identity() {
        exit_with(error, 1);
    }
    if anonymous {
        isolation
            .try_register_agent(medulla_identity_core_types::acl::AgentIdentity {
                agent_id: ANONYMOUS_AGENT_ID.into(),
                role: medulla_identity_core_types::acl::AgentRole::System,
                teams: Vec::new(),
                roles: Vec::new(),
            })
            .unwrap_or_else(|error| exit_with(error, 1));
        info!(
            "Explicit anonymous local-owner authority ACTIVE; no authentication credentials accepted"
        );
        return isolation;
    }
    if let Err(error) = crate::validate_verified_request_context_startup(server, auth_secret) {
        exit_with(
            format_args!("invalid verified request-context configuration: {error}"),
            1,
        );
    }
    if isolation.identity_bootstrap_pending() {
        info!(
            "Identity policy is empty: only a signer-backed current-envelope System identity bootstrap is admitted"
        );
    }
    isolation
}

/// The task-registry entry of a long-lived server task that reports no progress: an idle
/// signal handler or watcher is healthy, and a task that never reports is never marked stalled
/// (MEDULLA-OBSERVE-R003.6).
fn server_task(name: &str) -> medulla_observe::registry::tasks::TaskSpec {
    medulla_observe::registry::tasks::TaskSpec {
        name: name.to_string(),
        owner: "server".to_string(),
        kind: medulla_observe::registry::tasks::TaskKind::Listener,
    }
}

/// SIGTERM (a supervisor / `kill` / agent-utilities stopping the daemon) and
/// SIGINT (Ctrl-C) both fire the same graceful signal. On non-unix only Ctrl-C
/// is available.
pub fn spawn_shutdown_signal_handler(coordinator: Arc<crate::transport::ShutdownCoordinator>) {
    medulla_observe::spawn::spawn(server_task("shutdown-signal-handler"), async move {
        if crate::stop_signal::wait_for_shutdown_signal().await {
            coordinator.trigger();
            crate::stop_signal::watch_for_second_signal();
        }
    });
}

/// Optional reference-counted idle shutdown (CONCEPT:MEDULLA-KG.backend.tiny-shared).
/// `0` means no watcher: the engine is long-living and never self-terminates.
pub fn spawn_idle_shutdown_watcher(
    coordinator: &Arc<crate::transport::ShutdownCoordinator>,
    secs: u64,
) {
    if secs == 0 {
        info!("Idle shutdown disabled (persistent mode): engine stays up while idle");
        return;
    }
    info!(
        "Idle shutdown ARMED: will self-terminate after {}s with zero active connections",
        secs
    );
    let idle_coord = coordinator.clone();
    medulla_observe::spawn::spawn(server_task("idle-shutdown-watcher"), async move {
        crate::transport::run_idle_watcher(idle_coord, secs).await;
    });
}

/// Where and how the engine listens.
pub struct Transports {
    pub tcp_only: bool,
    pub socket_path: String,
    pub socket_mode: u32,
    pub tcp_addr: Option<String>,
    pub tcp_tls: Option<crate::transport::PreparedTcpTls>,
}

/// Start the background workers that run once the primary listener is bound:
/// boot maintenance and, where the decision plane and durable store are built,
/// the capability index feed that follows committed Agent Library changes
/// (MEDULLA-DECISION-ENGINE-R172.7.2).
async fn spawn_post_bind_workers(state: SharedState) {
    // MEDULLA-OBSERVE-R009.2: one INFO line says which build serves, the same fields
    // `Introspect build` returns.
    #[cfg(any(
        feature = "server",
        feature = "query",
        feature = "security",
        feature = "redb"
    ))]
    medulla_h_admin_content::admin::introspect::log_build_identity();
    // MEDULLA-OBSERVE-R005.2: the stall watchdog is a registered task of the process.
    medulla_observe::watchdog::spawn_watchdog();
    #[cfg(any(
        feature = "server",
        feature = "query",
        feature = "security",
        feature = "redb"
    ))]
    medulla_h_admin::boot_maintenance::spawn_post_bind_maintenance(state.clone()).await;
    // MEDULLA-SDLC-R019.13: an assignment that lost its lease while the engine was down is
    // recovered once, now, and not only when a feedback event reaches its delivery.
    crate::delivery_recovery::spawn(state.clone());
    #[cfg(all(feature = "redb", feature = "object-store"))]
    spawn_archiver(state.clone());
    // MEDULLA-IDENTITY-R023.16: the drain of the observer feed into the tenant observer log.
    #[cfg(feature = "redb")]
    crate::observer_drain::spawn(state.clone());
    #[cfg(feature = "owl")]
    spawn_owl_core_fill(&state).await;
    #[cfg(all(feature = "decide", feature = "redb"))]
    medulla_h_decide::decide::capability_feed::spawn(state);
    #[cfg(not(all(feature = "decide", feature = "redb")))]
    let _ = state;
}

/// The warm-up name `Health` and `/readyz` list the core fill under.
#[cfg(feature = "owl")]
const OWL_CORE_WARMUP: &str = "owl_core";

/// The readiness report's view of the core fill (MEDULLA-OBSERVE-R007.5).
#[cfg(feature = "owl")]
fn owl_core_warmup(
    status: medulla_reasoner::owl::CoreFillStatus,
) -> medulla_types_contract::readiness_report::Warmup {
    use medulla_reasoner::owl::CoreFillState;
    let (state, since_unix_ms, took_ms, reason) = match status.state {
        CoreFillState::Idle => ("idle", 0, None, None),
        CoreFillState::Filling { since_unix_ms } => ("filling", since_unix_ms, None, None),
        CoreFillState::Ready { took_ms } => ("ready", 0, Some(took_ms), None),
        CoreFillState::Failed { reason } => ("failed", 0, None, Some(reason)),
    };
    medulla_types_contract::readiness_report::Warmup {
        name: OWL_CORE_WARMUP.to_string(),
        state_text: state.to_string(),
        since_unix_ms,
        took_ms,
        waiting: status.waiting,
        waited_calls: status.waited_calls,
        waited_ms: status.waited_ms,
        gave_up: status.gave_up,
        reason,
    }
}

/// Fill the shipped core ontology's one-time reasoning cost in the background, so the first
/// `OwlReason` of the process does not spend a client's RPC budget on it (MEDULLA-FEDERATED-
/// QUERY-R010.2). A call that arrives while the fill runs waits for that one fill.
#[cfg(feature = "owl")]
async fn spawn_owl_core_fill(state: &SharedState) {
    let reasoner = state.read().await.reasoner.clone();
    let live = reasoner.clone();
    medulla_observe::warmups().register(
        OWL_CORE_WARMUP,
        std::sync::Arc::new(move || owl_core_warmup(live.core_fill_status())),
    );
    medulla_observe::lifecycle::spawn_until_stopped(async move {
        if let Err(error) =
            medulla_kernel::kernel::dispatch_support::spawn_blocking(move || reasoner.fill_core())
                .await
        {
            tracing::warn!(%error, "owl core fill task ended abnormally");
        }
    });
}

/// The tenant name archive segments are filed under in the archive manifest.
#[cfg(all(feature = "redb", feature = "object-store"))]
const ARCHIVE_TENANT: &str = "engine";

/// Start the archiver (MEDULLA-ENGINE-PARITY-R016.1): one `archive_pass` every
/// `archive.interval_s` seconds over the redb backend, copying committed batch
/// records into archive segments in the object-store archive named by
/// `MEDULLA_ARCHIVE_BACKEND`. With the variable unset no task is spawned; a spec
/// that does not resolve refuses startup with its open refusal. A failed pass is
/// logged with its code and retried at the next interval.
#[cfg(all(feature = "redb", feature = "object-store"))]
fn spawn_archiver(state: SharedState) {
    let archive = match medulla_persistence::object_store_backend::archive_from_env() {
        Ok(None) => return,
        Ok(Some(archive)) => archive,
        Err(error) => exit_with(format_args!("invalid archive backend: {error}"), 1),
    };
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let policy = medulla_storage_recovery::object::archive::ArchivePolicy {
        segment_bytes: knobs.archive_segment_bytes,
        retain_s: knobs.archive_retain_s,
        interval_s: knobs.archive_interval_s,
    };
    info!(
        "archiver started: one pass every {}s, segments of at most {} bytes",
        policy.interval_s, policy.segment_bytes
    );
    // A registered task (MEDULLA-OBSERVE-R003.6). A pass is every `archive.interval_s`, which can
    // exceed the stall threshold, so the wait sends heartbeats and an idle archiver is not marked stalled.
    medulla_observe::spawn::spawn(
        medulla_observe::registry::tasks::TaskSpec {
            name: "archiver".to_string(),
            owner: "server".to_string(),
            kind: medulla_observe::registry::tasks::TaskKind::Maintenance,
        },
        archive_loop(state, archive, policy),
    );
}

/// One archive pass and one retention pass per interval, for the life of the process. A named
/// function, not an async block, so the task's output type is declared as `()` rather than
/// inferred from a loop that never ends.
#[cfg(all(feature = "redb", feature = "object-store"))]
async fn archive_loop(
    state: SharedState,
    archive: medulla_storage_recovery::object::archive::ObjectArchive,
    policy: medulla_storage_recovery::object::archive::ArchivePolicy,
) {
    use medulla_persistence::AsRedb;
    loop {
        // A held engine can be a copy of one that still archives into the same place.
        let persistence = {
            let current = state.read().await;
            current
                .persistence
                .clone()
                .filter(|_| current.hold.allows(EngineWork::Archive))
        };
        if let Some(redb) = persistence.as_ref().and_then(|backend| backend.as_redb()) {
            match redb.archive_pass(&archive, ARCHIVE_TENANT, &policy).await {
                Ok(report) => tracing::debug!(
                    "archive pass wrote {} segments holding {} records",
                    report.segments_written,
                    report.records_archived
                ),
                Err(error) => tracing::error!("archive pass failed: {error}"),
            }
            expire_archive(&archive, &policy).await;
        }
        medulla_observe::spawn::idle(std::time::Duration::from_secs(policy.interval_s)).await;
    }
}

/// Segment retention (MEDULLA-ENGINE-PARITY-R016.4): after each pass, expire from every scope
/// the archive holds the segments committed before now minus `archive.retain_s`; the entry with
/// the largest `last` of a scope is always kept. A failure is logged and retried at the next
/// interval.
#[cfg(all(feature = "redb", feature = "object-store"))]
async fn expire_archive(
    archive: &medulla_storage_recovery::object::archive::ObjectArchive,
    policy: &medulla_storage_recovery::object::archive::ArchivePolicy,
) {
    let now_ms = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_millis() as u64)
        .unwrap_or(0);
    let older_than_ms = now_ms.saturating_sub(policy.retain_s.saturating_mul(1000));
    let scopes = match archive.list_scopes(ARCHIVE_TENANT).await {
        Ok(scopes) => scopes,
        Err(refusal) => {
            tracing::error!("archive retention failed: {}", refusal.wire_code());
            return;
        }
    };
    for scope in scopes {
        match archive
            .expire_segments(ARCHIVE_TENANT, &scope, older_than_ms)
            .await
        {
            Ok(0) => {}
            Ok(expired) => {
                tracing::debug!("archive retention expired {expired} segments of {scope}")
            }
            Err(refusal) => {
                tracing::error!("archive retention failed: {}", refusal.wire_code());
            }
        }
    }
}

/// UDS is the primary transport on unix, with an optional secondary TCP
/// listener. Returns when the shutdown signal fires.
///
/// The bind is split from the accept loop precisely so the post-bind
/// maintenance (matview reload, time-series startup reconciliation —
/// MEDULLA-DURABLE-KERNEL-R006.4) starts only once the listener is up: it must
/// run in the background AFTER serving begins, never before it.
#[cfg(unix)]
pub async fn serve_transports(
    transports: Transports,
    state: &SharedState,
    shutdown: &Arc<crate::transport::ShutdownCoordinator>,
) -> Result<(), BoxError> {
    if transports.tcp_only {
        let addr = transports
            .tcp_addr
            .ok_or("TCP-only mode requires --tcp-addr")?;
        let listener = crate::transport::bind_tcp(&addr, &transports.tcp_tls).await?;
        spawn_post_bind_workers(state.clone()).await;
        crate::transport::serve_tcp_listener(
            listener,
            state.clone(),
            shutdown.clone(),
            transports.tcp_tls,
        )
        .await?;
        return Ok(());
    }
    if let Some(addr) = transports.tcp_addr {
        let tcp_state = state.clone();
        let tcp_shutdown = shutdown.clone();
        let tls = transports.tcp_tls;
        // The secondary TCP accept loop is a registered task (MEDULLA-OBSERVE-R003.6). It
        // reports no progress: an idle listener is healthy, and a task that never reports is
        // never marked stalled.
        medulla_observe::spawn::spawn(
            medulla_observe::registry::tasks::TaskSpec {
                name: "listener-tcp".to_string(),
                owner: "server".to_string(),
                kind: medulla_observe::registry::tasks::TaskKind::Listener,
            },
            async move {
                if let Err(e) =
                    crate::transport::serve_tcp(&addr, tcp_state, tcp_shutdown, tls).await
                {
                    tracing::error!("TCP server error ({:?})", e.kind());
                }
            },
        );
    }
    let listener =
        crate::transport::bind_uds(&transports.socket_path, transports.socket_mode).await?;
    spawn_post_bind_workers(state.clone()).await;
    crate::transport::serve_uds_listener(listener, state.clone(), shutdown.clone()).await?;
    Ok(())
}

/// Non-unix (Windows): Tokio has no UnixListener, so TCP loopback is the
/// per-platform DEFAULT transport — an explicit --tcp-addr wins. The socket
/// path/mode are still resolved+validated for config/lock parity & logging.
#[cfg(not(unix))]
pub async fn serve_transports(
    transports: Transports,
    state: &SharedState,
    shutdown: &Arc<crate::transport::ShutdownCoordinator>,
) -> Result<(), BoxError> {
    let _ = (
        &transports.socket_path,
        transports.socket_mode,
        transports.tcp_only,
    );
    let addr = transports
        .tcp_addr
        .unwrap_or_else(|| "127.0.0.1:8765".to_string());
    info!("AF_UNIX unavailable; using the configured native TCP transport");
    let listener = crate::transport::bind_tcp(&addr, &transports.tcp_tls).await?;
    spawn_post_bind_workers(state.clone()).await;
    crate::transport::serve_tcp_listener(
        listener,
        state.clone(),
        shutdown.clone(),
        transports.tcp_tls,
    )
    .await?;
    Ok(())
}

/// Read `variable`: absent means `default`; a present value must satisfy
/// `parse` (after trimming) or startup exits with `invalid`.
pub fn env_or_exit<T>(
    variable: &str,
    default: T,
    parse: impl FnOnce(&str) -> Option<T>,
    invalid: &str,
) -> T {
    match std::env::var(variable) {
        Ok(value) => parse(value.trim()).unwrap_or_else(|| exit_with(invalid, 2)),
        Err(std::env::VarError::NotPresent) => default,
        Err(std::env::VarError::NotUnicode(_)) => {
            exit_with(format_args!("{variable} is not valid Unicode"), 2)
        }
    }
}

/// The per-graph resident node cap: auto-sized from effective RAM; an explicit
/// override must be positive and may only lower it.
pub fn max_nodes_per_graph(capacity: &medulla_resource::Capacity) -> usize {
    const VARIABLE: &str = "MEDULLA_MAX_NODES_PER_GRAPH";
    let automatic = capacity.node_cap();
    env_or_exit(
        VARIABLE,
        automatic,
        |value| {
            value
                .parse::<usize>()
                .ok()
                .filter(|&limit| limit > 0)
                .map(|limit| clamp_to_automatic(VARIABLE, limit, automatic))
        },
        "MEDULLA_MAX_NODES_PER_GRAPH must be positive",
    )
}

/// Seconds from `variable`, when set to a positive integer; otherwise off (`0`).
pub fn optional_sweep_secs(variable: &str) -> u64 {
    std::env::var(variable)
        .ok()
        .and_then(|s| s.trim().parse::<u64>().ok())
        .unwrap_or(0)
}

pub async fn memcap_tick(state: SharedState, max_nodes_per_graph: usize) {
    let over = medulla_kernel::persist::nodes_over_cap(&state, max_nodes_per_graph).await;
    if medulla_kernel::metrics::process().set_nodes_over_cap(over as u64) {
        tracing::warn!(
            nodes_over_cap = over,
            max_nodes_per_graph,
            "a graph holds more nodes than MEDULLA_MAX_NODES_PER_GRAPH; it stays in memory whole. \
             Give the engine more memory or split the graph"
        );
    }
    // A step that panicked is reported by the runtime; the next sweep tries again.
    let _ = medulla_server_api::api::dispatch_support::give_back_freed_memory().await;
}

#[cfg(feature = "cost")]
pub async fn budget_tick(
    state: SharedState,
    config: medulla_persistence_auxiliary_stores::cost::CostConfig,
) {
    let (evicted, hibernated) =
        medulla_persistence_auxiliary_stores::cost::enforce_memory_budgets(&state, config).await;
    if evicted > 0 || hibernated > 0 {
        tracing::info!(
            "Memory budget: evicted {} node(s), hibernated {} graph(s) to keep \
                 tenants under budget",
            evicted,
            hibernated
        );
    }
}

pub async fn sealed_expiry_tick(
    state: SharedState,
    policy: Vec<crate::sealed_retention::Retention>,
) {
    let now_ms = medulla_server_api::txn::now_ms();
    let n = crate::sealed_retention::expire_sealed_records(&state, &policy, now_ms).await;
    if n > 0 {
        tracing::info!("Sealed records: retired {} expired record(s) (EH-558)", n);
    }
}

/// One watermark capture sweep over every attached SQLite file source
/// (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.2). A refused source is logged by name and
/// skipped; the next tick retries it.
#[cfg(feature = "federation")]
pub async fn attached_poll_tick(state: SharedState) {
    for report in crate::attached_poll::run(&state).await {
        match report {
            Ok(report) if report.captured > 0 => tracing::info!(
                source = %report.source,
                captured = report.captured,
                "Attached SQLite capture: committed changed rows"
            ),
            Ok(_) => {}
            Err((source, error)) => tracing::warn!(
                %source,
                %error,
                "Attached SQLite capture: poll refused; will retry next tick"
            ),
        }
    }
}

/// One retention cleanup sweep (MEDULLA-DURABLE-KERNEL-R700.3): one bounded step
/// per resident graph under the configured policy; a no-op when none is set.
#[cfg(any(
    feature = "server",
    feature = "query",
    feature = "security",
    feature = "redb"
))]
pub async fn retention_cleanup_tick(state: SharedState) {
    let removed =
        crate::retention_cleanup::run_tick(&state, medulla_server_api::txn::now_ms()).await;
    if removed > 0 {
        tracing::info!(removed, "Retention cleanup: removed aged node(s) (R700.3)");
    }
}

/// Start the job workers and the schedule tick of an engine that has work from before: its job
/// store exists, or its store was restored. Other engines start them with the first job request
/// (MEDULLA-DURABLE-KERNEL-R862.24).
#[cfg(feature = "jobs")]
pub async fn resume_job_workers(state: SharedState) {
    let has_earlier_work = {
        let current = state.read().await;
        current.hold.was_duplicated()
            || current.persist_dir.as_deref().is_some_and(|dir| {
                std::path::Path::new(dir)
                    .join(medulla_jobs::store::JOB_STORE_FILE)
                    .exists()
            })
    };
    if !has_earlier_work {
        return;
    }
    if let Err(error) = medulla_h_jobs::jobs::ensure_colocated_workers(&state).await {
        tracing::error!(%error, "Schedules and job workers did not start");
    }
}

/// Register the paper intake schedule in the commons graph (MEDULLA-REPO-INGEST-R006.6). Writes
/// only when the schedule is absent or its interval changed.
#[cfg(feature = "jobs")]
pub async fn paper_intake_register_tick(state: SharedState) {
    match crate::paper_intake_schedule::register(&state).await {
        Ok(true) => tracing::info!("Paper intake: schedule registered (R006.6)"),
        Ok(false) => {}
        Err(error) => tracing::error!(%error, "Paper intake: registration refused"),
    }
}

/// Arrange the one registration of the paper intake schedule (MEDULLA-REPO-INGEST-R006.6): an
/// engine whose System identity is not yet bootstrapped registers inside the bootstrap request,
/// before it replies; any other engine registers once now. No periodic pass re-registers it.
#[cfg(feature = "jobs")]
pub fn install_paper_intake_registration(state: &SharedState) {
    install_registration_step(
        state,
        std::sync::Arc::new(|state| Box::pin(paper_intake_register_tick(state))),
    );
}

/// [`install_paper_intake_registration`] over an injected registration step.
#[cfg(feature = "jobs")]
fn install_registration_step(
    state: &SharedState,
    step: medulla_server_api::system_bootstrap::BootstrapHook,
) {
    // The hook is in place before this returns, so no bootstrap request can precede it.
    medulla_server_api::system_bootstrap::install_after_system_bootstrap(
        "paper_intake",
        step.clone(),
    );
    let state = state.clone();
    // A one-shot step: its row finishes with the registration (MEDULLA-OBSERVE-R003.6).
    let spec = medulla_observe::registry::tasks::TaskSpec {
        name: "paper-intake-registration".to_string(),
        owner: "server".to_string(),
        kind: medulla_observe::registry::tasks::TaskKind::Maintenance,
    };
    medulla_observe::spawn::spawn(spec, async move {
        let (pending, anonymous) = {
            let current = state.read().await;
            (
                current.isolation.identity_bootstrap_pending(),
                current.local_anonymous,
            )
        };
        if anonymous || !pending {
            step(state).await;
        }
    });
}

#[cfg(all(test, feature = "jobs"))]
mod paper_intake_registration_tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    // spec: MEDULLA-REPO-INGEST-R006.6
    #[tokio::test(start_paused = true)]
    async fn a_cleaned_graph_stays_clean_across_the_schedule_interval() {
        let state: SharedState = Arc::new(tokio::sync::RwLock::new(ServerState::new_for_test(
            "secret",
            ServerState::test_isolation("root"),
        )));
        let writes = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&writes);
        install_registration_step(
            &state,
            Arc::new(move |_| {
                counter.fetch_add(1, Ordering::SeqCst);
                Box::pin(async {})
            }),
        );
        tokio::task::yield_now().await;
        // The bootstrap request runs the step; an engine that already holds its System
        // identity also ran it once at install.
        medulla_server_api::system_bootstrap::run_after_system_bootstrap(&state).await;
        let after_bootstrap = writes.load(Ordering::SeqCst);
        assert!(after_bootstrap >= 1, "the bootstrap request registers");
        // Two full schedule intervals pass on the test clock; nothing registers again.
        let interval = medulla_server_api_knob_config::knob_config::knobs().paper_intake_interval;
        tokio::time::advance(std::time::Duration::from_secs(interval.saturating_mul(2))).await;
        tokio::task::yield_now().await;
        assert_eq!(writes.load(Ordering::SeqCst), after_bootstrap);
    }
}

/// One downtime scheduler tick (MEDULLA-DURABLE-KERNEL-R101.3): lease and submit the
/// downtime job types that fit the open window.
#[cfg(all(feature = "jobs", feature = "sparql"))]
pub async fn downtime_tick(state: SharedState) {
    let now_ms = medulla_server_api::txn::now_ms() as i64;
    let submitted = crate::downtime::run_tick(&state, now_ms).await;
    if submitted > 0 {
        tracing::info!(
            submitted,
            "Downtime scheduler: submitted leased job(s) (R101.3)"
        );
    }
}

/// One capacity-lease sweep (MEDULLA-PLACEMENT-R786.4): in every resident graph, expire the
/// leases whose deadline passed and grant the queued leases into the slots that freed, in
/// one admitted group per graph. The method runs through the same persistence backend as a
/// served `ReclaimExpiredCapacity`; its tenant is the engine's own all-tenants marker.
pub async fn capacity_sweep_tick(state: SharedState) {
    use medulla_kernel::kernel::persistence::ResidentProjectionHost;
    use medulla_work_types_orchestration::native_control::{
        CapacityReclaimRequest, NativeControlSchemaVersion, CAPACITY_SWEEP_ALL_TENANTS,
        MAX_CAPACITY_RECLAIM_BATCH,
    };
    let (backend, graphs) = {
        let guard = state.read().await;
        (guard.persistence.clone(), guard.resident_graphs())
    };
    let Some(backend) = backend else {
        return;
    };
    if !backend.supports_native_capacity_leases() {
        return;
    }
    let now_ms = medulla_server_api::txn::now_ms();
    for (graph, core) in graphs {
        let request = CapacityReclaimRequest {
            schema_version: NativeControlSchemaVersion::V1,
            tenant_ref: CAPACITY_SWEEP_ALL_TENANTS.to_string(),
            cell_id: None,
            max_count: MAX_CAPACITY_RECLAIM_BATCH as u32,
            now_ms,
            cursor: None,
        };
        let fname = medulla_kernel::persist::sanitize(&graph);
        let method = medulla_protocol_types::protocol::Method::ReclaimExpiredCapacity { request };
        // spec: MEDULLA-DURABLE-KERNEL-R031.4 — the writer admits ONE maintenance
        // batch for this graph per tick, which advances the scope's authoritative
        // version by one. Outside the lane that commit could land between a
        // concurrent stamped write's authoritative version read and the kernel's
        // version check, refusing that write `STALE_VERSION`. The graph lane is
        // held across the commit so no stamped write's window overlaps a
        // maintenance batch.
        let _lane =
            medulla_server_api_knob_config::routed_write_coalescer::lock_graph(&graph).await;
        // Bounded: a hung writer must not stall the sweep of the other graphs.
        match tokio::time::timeout(
            std::time::Duration::from_secs(10),
            backend.commit_capacity_lease(&fname, method),
        )
        .await
        {
            Ok(Ok(_)) => {
                // Account the admitted maintenance batch in the serving
                // projection, exactly like the served AuditAppend (R031.1):
                // after the commit the serving write version equals the
                // authoritative scope version. The version says whether the
                // sweep committed; its answer does not, because a sweep that
                // expires nothing may still store its own state. An idle sweep
                // (R031.5) leaves both equal. An unread version stays for the
                // next authoritative read to reconcile (R031.2).
                if let Ok(Some(version)) = backend.read_mutation_graph_version(&fname).await {
                    if version != core.version() {
                        core.mark_dirty_at(version);
                    }
                }
            }
            Ok(Err(error)) => {
                tracing::warn!(%graph, %error, "capacity sweep: commit failed; will retry next tick")
            }
            Err(_) => tracing::warn!(%graph, "capacity sweep: commit timed out"),
        }
    }
}

pub async fn registry_reap_tick(state: SharedState) {
    let now_ms = medulla_server_api::txn::now_ms();
    let n = crate::registry_reaper::reap_expired_servers(&state, now_ms).await;
    if n > 0 {
        tracing::info!("Server registry: reaped {} expired :Server lease(s)", n);
    }
}

#[cfg(feature = "security")]
pub async fn provenance_anchor_tick(state: SharedState) {
    let anchored = medulla_persistence::provenance_anchor::sweep(&state).await;
    if anchored > 0 {
        tracing::info!(
            "Provenance anchoring: anchored {} graph(s) this tick",
            anchored
        );
    }
}

#[cfg(feature = "redb")]
pub async fn storage_scrub_tick(state: SharedState) {
    let Some(persistence) = state.read().await.persistence.clone() else {
        return;
    };
    match medulla_persistence_ops::storage_scrub::run_step(persistence.as_ref()).await {
        Ok(0) => {}
        Ok(found) => tracing::error!(
            "Storage scrub: {} unreadable node row(s) found this pass (named above)",
            found
        ),
        Err(error) => tracing::warn!(%error, "storage scrub: pass failed; will retry next tick"),
    }
}

pub async fn txn_ttl_tick(state: SharedState, ttl: u64) {
    let now = medulla_server_api::txn::now_ms();
    let reclaimed = medulla_server_api::txn::sweep_expired_txns(&state, ttl, now);
    if reclaimed > 0 {
        tracing::info!(
            "Txn TTL sweep: rolled back {} idle transaction(s)",
            reclaimed
        );
    }
}

/// The configured deployment profile, or the registered `DEPLOYMENT_PROFILE_UNKNOWN`
/// refusal (MEDULLA-DURABLE-KERNEL-R038.100). The server binary serves the `served`
/// profile; `embedded` is the in-process library and is refused here with the same
/// registered code rather than silently served.
pub fn validate_deployment_profile(args: &ServerArgs) -> Result<(), BoxError> {
    use medulla_types::deployment_profile::DeploymentProfile;
    match DeploymentProfile::parse_declared(&args.deployment_profile)? {
        DeploymentProfile::Served => Ok(()),
        DeploymentProfile::Embedded => Err(format!(
            "{}: the server binary serves the served profile; the embedded profile is the in-process library",
            medulla_types_contract::contract::ServerErrorCode::DeploymentProfileUnknown.as_str()
        )
        .into()),
    }
}

/// The settings that ask for a replicated deployment. A single server reads none of them.
pub const REPLICATION_SETTINGS: [&str; 10] = [
    "MEDULLA_RAFT_NODE_ID",
    "MEDULLA_RAFT_PEERS",
    "MEDULLA_RAFT_BIND_ADDR",
    "MEDULLA_RAFT_GROUPS",
    "MEDULLA_RAFT_CLUSTER_ID",
    "MEDULLA_RAFT_FAILURE_DOMAINS",
    "MEDULLA_RAFT_AUTH_SECRET",
    "MEDULLA_RAFT_AUTH_SECRET_FILE",
    REPLICA_PRIMARY_ENV,
    REPLICATE_ENV,
];

/// The setting that makes this server a read replica of another one.
const REPLICA_PRIMARY_ENV: &str = "MEDULLA_REPLICA_PRIMARY";
/// The switch that makes this server ship its changes to read replicas.
const REPLICATE_ENV: &str = "MEDULLA_REPLICATE";

/// Whether the value of a replication setting asks for replication. A switch that is off does not.
fn asks_for_replication(name: &str, value: &std::ffi::OsStr) -> bool {
    let value = value.to_string_lossy().trim().to_ascii_lowercase();
    if name == REPLICATE_ENV {
        return !matches!(value.as_str(), "" | "0" | "false" | "off" | "no");
    }
    !value.is_empty()
}

/// Refuse to start with a setting of a replicated deployment (MEDULLA-DURABLE-KERNEL-R897).
/// The message names the settings and never their values.
pub fn refuse_replicated_start(
    setting: impl Fn(&str) -> Option<std::ffi::OsString>,
) -> Result<(), BoxError> {
    let present: Vec<&str> = REPLICATION_SETTINGS
        .into_iter()
        .filter(|name| setting(name).is_some_and(|value| asks_for_replication(name, &value)))
        .collect();
    if present.is_empty() {
        return Ok(());
    }
    Err(format!(
        "this version runs as one server and has no replication; remove {}",
        present.join(", ")
    )
    .into())
}

/// Narrow opt-in consumed from Arbora's local admission mode (MEDULLA-IDENTITY-R003.1).
/// Never infer anonymous authority from an absent secret.
pub fn validate_auth_mode(args: &ServerArgs, socket_mode: u32) -> Result<(), BoxError> {
    if args.auth_mode != "none" {
        require_secret_and_persist_dir(&args.auth_secret, args.persist_dir.as_deref());
        return Ok(());
    }
    if !args.auth_secret.is_empty() || args.persist_dir.is_none() {
        return Err(
            "anonymous mode requires a durable directory and forbids an auth secret".into(),
        );
    }
    if socket_mode != 0o600
        || args.tcp_addr.as_deref().is_some_and(|addr| {
            !addr
                .parse::<std::net::SocketAddr>()
                .is_ok_and(|address| address.ip().is_loopback())
        })
    {
        return Err("anonymous mode requires owner-only UDS and literal loopback TCP".into());
    }
    if [
        args.metrics_addr.as_ref(),
        args.sparql_addr.as_ref(),
        args.policy_export_addr.as_ref(),
        args.graphql_addr.as_ref(),
        args.obs_addr.as_ref(),
        args.viz_interactive_addr.as_ref(),
        args.iceberg_addr.as_ref(),
        args.federated_addr.as_ref(),
        args.tcp_tls_cert.as_ref(),
        args.tcp_tls_key.as_ref(),
        args.tcp_tls_client_ca.as_ref(),
    ]
    .into_iter()
    .any(|value| value.is_some())
    {
        return Err(
            "anonymous mode forbids auxiliary listeners and TLS identity configuration".into(),
        );
    }
    for (name, value) in std::env::vars() {
        if anonymous_env_conflicts(&name, &value) {
            return Err(format!("anonymous mode conflicts with {name}").into());
        }
    }
    Ok(())
}

fn anonymous_env_conflicts(name: &str, value: &str) -> bool {
    !value.is_empty()
        && ((name.starts_with("MEDULLA_")
            && (name.ends_with("_ADDR")
                || name.contains("RAFT_")
                || name.contains("FEDERATION_")
                || name.contains("OIDC_")
                || name.contains("SIGNER")))
            || name.starts_with("OIDC_"))
}

/// Called while holding the existing engine.lock and before opening any stores.
/// The file that marks a store as anonymous (MEDULLA-IDENTITY-R003.7).
pub const ANONYMOUS_MARKER_FILE: &str = "anonymous-store-v1";
/// The exact bytes of the anonymous marker file.
pub const ANONYMOUS_MARKER_BYTES: &[u8] = b"epistemic-graph anonymous local store v1\n";
/// The System agent an anonymous store registers.
pub const ANONYMOUS_AGENT_ID: &str = "anonymous";

/// A mode marker is not an authentication credential. It prevents accidental
/// reuse of protected data under anonymous authority. No implicit conversions.
pub fn prepare_auth_store(mode: &str, dir: &str) -> Result<(), BoxError> {
    use std::io::Write;
    let root = std::path::Path::new(dir);
    let marker = root.join(ANONYMOUS_MARKER_FILE);
    match std::fs::symlink_metadata(&marker) {
        Ok(meta) => {
            if mode != "none"
                || !meta.file_type().is_file()
                || std::fs::read(&marker)? != ANONYMOUS_MARKER_BYTES
            {
                return Err(
                    "store authentication mode conflict or invalid anonymous marker".into(),
                );
            }
            return Ok(());
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    if mode != "none" {
        return Ok(());
    }
    // A first start takes the lock and writes its record before the first store. The record of a
    // held, copied, restored or retired store is another one.
    let first = medulla_direct_state::hold::FoundRecord::read(root).is_first();
    let temporary = format!(".{ANONYMOUS_MARKER_FILE}.tmp");
    let record_temporary = medulla_direct_state::hold::temporary_record_file();
    for entry in std::fs::read_dir(root)? {
        let name = entry?.file_name();
        let record = name == medulla_direct_state::hold::ENGINE_RECORD_FILE;
        // The parts of a first start that was cut off before it gave them their names.
        let cut_off = name == temporary.as_str() || name == record_temporary.as_str();
        // The start has emptied the directory of the files that end with the process.
        let start = name == "engine.lock" || name == medulla_direct_state::ephemeral::EPHEMERAL_DIR;
        if !start && !cut_off && !(record && first) {
            return Err(
                "anonymous mode refuses an existing unmarked store; select a fresh directory"
                    .into(),
            );
        }
    }
    // The marker has its name only when it is whole: a part of one would refuse every start.
    let mut file = std::fs::File::create(root.join(&temporary))?;
    file.write_all(ANONYMOUS_MARKER_BYTES)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(root.join(&temporary), &marker)?;
    medulla_direct_state::durable_directory::sync_directory(root)?;
    Ok(())
}

#[cfg(test)]
mod replication_settings_tests {
    use super::{refuse_replicated_start, REPLICATION_SETTINGS};
    use std::collections::BTreeSet;

    // spec: MEDULLA-DURABLE-KERNEL-R897
    #[test]
    fn every_setting_the_replication_reads_is_in_the_list() {
        let sources = [
            include_str!("../../medulla-raft/src/raft/config.rs"),
            include_str!("replica.rs"),
        ];
        // These tune a read replica and ask for none.
        let tuning = [
            "RING",
            "POLL_SECS",
            "TIMEOUT_SECS",
            "FAIL_THRESHOLD",
            "COOLDOWN_SECS",
        ];
        let read: BTreeSet<&str> = sources
            .into_iter()
            .flat_map(|source| {
                source.split(|c: char| !(c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_'))
            })
            .filter(|word| word.starts_with("MEDULLA_RAFT_") || word.starts_with("MEDULLA_REPLICA"))
            .filter(|word| !tuning.iter().any(|suffix| word.ends_with(suffix)))
            .collect();
        assert_eq!(read, REPLICATION_SETTINGS.into_iter().collect());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R897
    #[test]
    fn a_blank_or_disabled_replication_setting_counts_as_absent() {
        refuse_replicated_start(|_| None).expect("no setting");
        refuse_replicated_start(|_| Some(" ".into())).expect("blank settings");
        let off =
            |name: &str| (name == "MEDULLA_REPLICATE").then(|| std::ffi::OsString::from("off"));
        refuse_replicated_start(off).expect("a switch that is off");
    }
}

#[cfg(test)]
mod anonymous_store_tests {
    use super::{anonymous_env_conflicts, prepare_auth_store, validate_auth_mode, ServerArgs};
    use clap::Parser;

    #[test]
    fn anonymous_environment_conflicts_preserve_exact_prefix_and_value_rules() {
        for (name, conflicts) in [
            ("MEDULLA_PGWIRE_ADDR", true),
            ("MEDULLA_RAFT_NODE_ID", true),
            ("MEDULLA_FEDERATION_TOKEN", true),
            ("MEDULLA_OIDC_ISSUER", true),
            ("MEDULLA_SIGNER_KEY", true),
            ("OIDC_ISSUER", true),
            ("MEDULLA_OTHER", false),
            ("OTHER_RAFT_NODE_ID", false),
            ("OTHER_ADDR", false),
            ("GRAPH_SERVICE_AUTH_SECRET", false),
        ] {
            assert_eq!(anonymous_env_conflicts(name, "value"), conflicts, "{name}");
            assert_eq!(anonymous_env_conflicts(name, " "), conflicts, "{name}");
            assert!(!anonymous_env_conflicts(name, ""), "{name}");
        }
    }

    /// `--help` must never print the value of a secret-bearing environment variable.
    #[test]
    fn help_never_shows_secret_environment_values() {
        use clap::CommandFactory;
        #[derive(clap::Parser)]
        struct HelpCli {
            #[command(flatten)]
            args: ServerArgs,
        }
        let command = HelpCli::command();
        for id in ["auth_secret", "tcp_tls_key"] {
            let arg = command
                .get_arguments()
                .find(|arg| arg.get_id() == id)
                .unwrap_or_else(|| panic!("server argument {id} exists"));
            assert!(
                arg.is_hide_env_values_set(),
                "{id} must hide its environment value in --help"
            );
        }
    }

    // spec: MEDULLA-IDENTITY-R003.1
    #[test]
    fn anonymous_startup_requires_literal_loopback_and_refuses_auxiliary_or_cluster_config() {
        // Test-local parser so the real CLI/env wiring (defaults, flags) is exercised.
        #[derive(clap::Parser)]
        struct StartupCli {
            #[command(flatten)]
            args: ServerArgs,
        }

        fn parsed(cli: &[&str]) -> ServerArgs {
            let mut arguments: Vec<&str> = vec!["medulla-server"];
            arguments.extend_from_slice(cli);
            StartupCli::try_parse_from(arguments).unwrap().args
        }

        // Literal loopback native TCP qualifies with a durable directory and no secret.
        let loopback = parsed(&[
            "--auth-mode",
            "none",
            "--persist-dir",
            "/tmp/anonymous-store",
            "--tcp-addr",
            "127.0.0.1:9100",
        ]);
        validate_auth_mode(&loopback, 0o600).unwrap();

        let refusals: &[(&str, &[&str])] = &[
            (
                "remote listener",
                &[
                    "--auth-mode",
                    "none",
                    "--persist-dir",
                    "/tmp/anonymous-store",
                    "--tcp-addr",
                    "0.0.0.0:9100",
                ],
            ),
            (
                "auxiliary listener",
                &[
                    "--auth-mode",
                    "none",
                    "--persist-dir",
                    "/tmp/anonymous-store",
                    "--tcp-addr",
                    "127.0.0.1:9100",
                    "--metrics-addr",
                    "127.0.0.1:9101",
                ],
            ),
            (
                "cluster configuration",
                &[
                    "--auth-mode",
                    "none",
                    "--persist-dir",
                    "/tmp/anonymous-store",
                    "--tcp-addr",
                    "127.0.0.1:9100",
                    "--federated-addr",
                    "127.0.0.1:9102",
                ],
            ),
            (
                "auth secret",
                &[
                    "--auth-mode",
                    "none",
                    "--persist-dir",
                    "/tmp/anonymous-store",
                    "--tcp-addr",
                    "127.0.0.1:9100",
                    "--auth-secret",
                    "secret",
                ],
            ),
            (
                "missing durable directory",
                &["--auth-mode", "none", "--tcp-addr", "127.0.0.1:9100"],
            ),
        ];
        for (name, cli) in refusals {
            assert!(validate_auth_mode(&parsed(cli), 0o600).is_err(), "{name}");
        }

        // Default authenticated startup is unchanged: with a secret and a durable
        // directory it admits, and no loopback constraint applies to it.
        let authenticated = parsed(&[
            "--auth-mode",
            "authenticated",
            "--auth-secret",
            "secret",
            "--persist-dir",
            "/tmp/protected-store",
            "--tcp-addr",
            "0.0.0.0:9100",
        ]);
        validate_auth_mode(&authenticated, 0o600).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R003.1
    #[test]
    fn anonymous_store_mode_is_explicit_and_restart_stable() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        // The start takes the lock and writes the engine's record first.
        std::fs::write(dir.path().join("engine.lock"), b"").unwrap();
        medulla_direct_state::ephemeral::serve_from(dir.path()).unwrap();
        medulla_direct_state::hold::write_first_record(dir.path(), 1, None).unwrap();
        prepare_auth_store("none", root).unwrap();
        std::fs::write(dir.path().join("real-engine-state"), b"data").unwrap();
        prepare_auth_store("none", root).unwrap();
        assert!(prepare_auth_store("authenticated", root).is_err());
    }

    // spec: MEDULLA-IDENTITY-R003.1
    #[test]
    fn anonymous_refuses_preexisting_unmarked_state() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("protected-data"), b"private").unwrap();
        assert!(prepare_auth_store("none", dir.path().to_str().unwrap()).is_err());
        assert!(!dir.path().join("anonymous-store-v1").exists());
        prepare_auth_store("authenticated", dir.path().to_str().unwrap()).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R003.1
    #[test]
    fn anonymous_accepts_what_a_first_start_left_when_it_was_cut_off() {
        use super::{ANONYMOUS_MARKER_BYTES, ANONYMOUS_MARKER_FILE};
        use medulla_direct_state::hold::{temporary_record_file, write_first_record};
        let cuts: [&[String]; 3] = [
            &[temporary_record_file()],
            &[format!(".{ANONYMOUS_MARKER_FILE}.tmp")],
            &[
                temporary_record_file(),
                format!(".{ANONYMOUS_MARKER_FILE}.tmp"),
            ],
        ];
        for cut in cuts {
            let dir = tempfile::tempdir().unwrap();
            let root = dir.path().to_str().unwrap();
            write_first_record(dir.path(), 1, None).unwrap();
            for left in cut {
                std::fs::write(dir.path().join(left), b"").unwrap();
            }
            prepare_auth_store("none", root).unwrap();
            let marker = std::fs::read(dir.path().join(ANONYMOUS_MARKER_FILE)).unwrap();
            assert_eq!(marker, ANONYMOUS_MARKER_BYTES);
            prepare_auth_store("none", root).unwrap();
        }
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(temporary_record_file()), b"").unwrap();
        std::fs::write(dir.path().join("graph.redb"), b"rows").unwrap();
        assert!(prepare_auth_store("none", dir.path().to_str().unwrap()).is_err());
    }

    // spec: MEDULLA-IDENTITY-R003.1
    #[test]
    fn anonymous_refuses_a_store_whose_record_is_not_the_first_one() {
        use medulla_direct_state::hold::{write_first_record, ENGINE_RECORD_FILE};
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_str().unwrap();
        write_first_record(dir.path(), 1, Some("a copy".into())).unwrap();
        assert!(prepare_auth_store("none", root).is_err());
        std::fs::write(dir.path().join(ENGINE_RECORD_FILE), b"{}").unwrap();
        assert!(prepare_auth_store("none", root).is_err());
        assert!(!dir.path().join("anonymous-store-v1").exists());
    }

    #[test]
    fn anonymous_refuses_invalid_marker() {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join("anonymous-store-v1"), b"wrong").unwrap();
        assert!(prepare_auth_store("none", dir.path().to_str().unwrap()).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn anonymous_refuses_symlink_marker() {
        let dir = tempfile::tempdir().unwrap();
        let target = dir.path().join("target");
        std::fs::write(&target, b"epistemic-graph anonymous local store v1\n").unwrap();
        std::os::unix::fs::symlink(&target, dir.path().join("anonymous-store-v1")).unwrap();
        assert!(prepare_auth_store("none", dir.path().to_str().unwrap()).is_err());
    }
}

#[cfg(all(test, feature = "redb"))]
mod sweep_lane_tests {
    use super::capacity_sweep_tick;
    use medulla_protocol_types::protocol::Method;
    use medulla_server_api::api::persistence::PersistenceBackend;
    use medulla_server_api::state::ServerState;
    use std::sync::Arc;

    const GRAPH: &str = "sweep-lane-graph";

    /// Declare one capacity cell and acquire a one-second lease on it at
    /// `now_ms = 1`, so the lease's deadline is long past for the sweep.
    async fn seed_expired_lease(backend: &dyn PersistenceBackend) {
        use medulla_mutation_types::capacity_lease::{
            CapacityCell, CapacityResourceClass, LeasePriority,
        };
        use medulla_work_types_orchestration::native_control::{
            CapacityAcquireRequest, CapacityCellUpdateRequest, CapacityDemand,
            NativeControlSchemaVersion,
        };
        let fname = medulla_kernel::persist::sanitize(GRAPH);
        let v1 = NativeControlSchemaVersion::V1;
        let cell = CapacityCell {
            cell_id: "sweep-cell".to_string(),
            parent_id: None,
            resource_class: CapacityResourceClass::Cpu,
            capacity: 1,
            reserved_floor: 0,
            epoch: 1,
            policy_digest: "d".repeat(64),
            updated_at_ms: 0,
            throttle: None,
        };
        backend
            .commit_capacity_lease(
                &fname,
                Method::UpdateCapacityCell {
                    request: CapacityCellUpdateRequest {
                        schema_version: v1,
                        cell,
                        expected_epoch: None,
                        now_ms: 1,
                    },
                },
            )
            .await
            .expect("declare the cell");
        backend
            .commit_capacity_lease(
                &fname,
                Method::AcquireCapacity {
                    request: CapacityAcquireRequest {
                        schema_version: v1,
                        tenant_ref: "tenant-a".to_string(),
                        work_item_id: "wi-sweep".to_string(),
                        owner_digest: "owner".to_string(),
                        idempotency_key: "sweep-key".to_string(),
                        priority: LeasePriority::Interactive,
                        demands: vec![CapacityDemand {
                            cell_id: "sweep-cell".to_string(),
                            resource_class: CapacityResourceClass::Cpu,
                            amount: 1,
                        }],
                        lease_id: Some("lease-sweep".to_string()),
                        ttl_ms: 1_000,
                        now_ms: 1,
                        cost_budget_micros: None,
                        token_budget: None,
                        queue_ttl_ms: Some(5_000),
                    },
                },
            )
            .await
            .expect("acquire the lease");
    }

    /// spec: MEDULLA-DURABLE-KERNEL-R031.5
    ///
    /// A sweep tick on a graph with no expired lease admits no maintenance
    /// batch: the scope's authoritative version and the serving version are
    /// unchanged by any number of idle ticks.
    #[tokio::test(flavor = "multi_thread")]
    async fn an_idle_sweep_leaves_the_graph_version_unchanged() {
        let dir = tempfile::tempdir().expect("temp dir");
        let backend = medulla_persistence::redb_backend::RedbBackend::open_with_shards(
            dir.path().to_string_lossy().into_owned(),
            64,
            1,
        )
        .expect("open redb backend");
        let seed = Method::AddNode {
            node_id: "seed".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({}))
                .expect("encode properties"),
        };
        backend
            .record_durable(GRAPH, &seed)
            .await
            .expect("seed the durable shard");
        let backend: Arc<dyn PersistenceBackend> = Arc::new(backend);
        let mut state = crate::seams_install::new_state_for_test(
            "sweep-idle",
            ServerState::test_isolation("sweep-idle-agent"),
        );
        state
            .registry
            .create_graph(
                GRAPH,
                medulla_protocol_types_result_contract::support_04::GraphType::Team,
                None,
            )
            .expect("create the resident graph");
        state.persistence = Some(Arc::clone(&backend));
        let shared = Arc::new(tokio::sync::RwLock::new(state));
        let core = shared
            .read()
            .await
            .registry
            .get(GRAPH)
            .expect("the graph is resident")
            .core
            .clone();
        let fname = medulla_kernel::persist::sanitize(GRAPH);
        let before =
            medulla_server_api::batch_compile::authoritative_graph_version(&backend, &fname, &core)
                .await
                .expect("the authoritative read");
        for _ in 0..3 {
            capacity_sweep_tick(Arc::clone(&shared)).await;
        }
        let after =
            medulla_server_api::batch_compile::authoritative_graph_version(&backend, &fname, &core)
                .await
                .expect("the authoritative read");
        assert_eq!(after, before, "an idle sweep advanced the scope");
        assert_eq!(core.version(), after);

        // A commit nobody published does not stay ahead of the serving version.
        seed_expired_lease(backend.as_ref()).await;
        let stored = backend.read_mutation_graph_version(&fname).await;
        assert!(stored.unwrap().unwrap() > core.version());
        capacity_sweep_tick(Arc::clone(&shared)).await;
        let stored = backend.read_mutation_graph_version(&fname).await;
        assert_eq!(stored.unwrap(), Some(core.version()));
    }

    /// spec: MEDULLA-DURABLE-KERNEL-R031.4
    ///
    /// The capacity-lease sweep admits one maintenance batch per resident
    /// graph per tick outside the request path. Unserialized, that commit can
    /// land between a concurrent stamped write's authoritative version read
    /// and the kernel's version check (the empirically reproduced `expected
    /// N but authoritative N+1` at `capacity.sweep_secs` cadence). The sweep
    /// holds the graph's lane across the commit — a holder of the lane blocks
    /// it — and accounts the admitted batch in the serving projection, so
    /// after the commit the serving write version equals the authoritative
    /// scope version.
    #[tokio::test(flavor = "multi_thread")]
    async fn the_sweep_holds_the_graph_lane_and_accounts_its_maintenance_commit() {
        let dir = tempfile::tempdir().expect("temp dir");
        let backend = medulla_persistence::redb_backend::RedbBackend::open_with_shards(
            dir.path().to_string_lossy().into_owned(),
            64,
            1,
        )
        .expect("open redb backend");
        // One ordinary audited write creates the graph's durable shard, the
        // way the persistence crate's own `seeded` helper does.
        let seed = Method::AddNode {
            node_id: "seed".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({}))
                .expect("encode properties"),
        };
        backend
            .record_durable(GRAPH, &seed)
            .await
            .expect("seed the durable shard");
        // An expired lease gives the sweep something to reclaim: an idle sweep
        // admits no batch (R031.5), so the lane/accounting proof needs a real
        // maintenance commit.
        seed_expired_lease(&backend).await;
        let backend: Arc<dyn PersistenceBackend> = Arc::new(backend);

        let mut state = crate::seams_install::new_state_for_test(
            "sweep-lane",
            ServerState::test_isolation("sweep-lane-agent"),
        );
        state
            .registry
            .create_graph(
                GRAPH,
                medulla_protocol_types_result_contract::support_04::GraphType::Team,
                None,
            )
            .expect("create the resident graph");
        state.persistence = Some(Arc::clone(&backend));
        let shared = Arc::new(tokio::sync::RwLock::new(state));

        let core = shared
            .read()
            .await
            .registry
            .get(GRAPH)
            .expect("the graph is resident")
            .core
            .clone();
        // Reconcile the projection to the seeded durable version first: the
        // serving and the authoritative version start equal (R031.2).
        let version_zero = medulla_server_api::batch_compile::authoritative_graph_version(
            &backend,
            &medulla_kernel::persist::sanitize(GRAPH),
            &core,
        )
        .await
        .expect("reconcile the seeded version");

        // A writer holds the graph's lane. The sweep must wait for it: a
        // maintenance batch may not land inside another writer's window.
        let (held_tx, held_rx) = tokio::sync::oneshot::channel::<()>();
        let holder = tokio::spawn(async move {
            let _lane =
                medulla_server_api_knob_config::routed_write_coalescer::lock_graph(GRAPH).await;
            let _ = held_tx.send(());
            tokio::time::sleep(std::time::Duration::from_millis(600)).await;
        });
        held_rx.await.expect("the holder took the lane");

        let sweeper = {
            let shared = Arc::clone(&shared);
            // The name the ticker of the engine starts it under.
            tokio::spawn(medulla_server_api::request_scope::engine_work(
                "capacity sweep",
                async move { capacity_sweep_tick(shared).await },
            ))
        };

        // While the lane is held the sweep is blocked: no maintenance commit
        // has landed and the projection has not been accounted.
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
        assert_eq!(
            core.version(),
            version_zero,
            "the sweep committed a maintenance batch while the graph lane was held"
        );

        holder.await.expect("the holder finished");
        sweeper.await.expect("the sweep finished");

        // The sweep's maintenance batch advanced the scope by exactly one and
        // the serving projection accounted it: after the commit the serving
        // write version equals the authoritative scope version.
        assert_eq!(core.version(), version_zero + 1);
        let authoritative = medulla_server_api::batch_compile::authoritative_graph_version(
            &backend,
            &medulla_kernel::persist::sanitize(GRAPH),
            &core,
        )
        .await
        .expect("the authoritative read");
        assert_eq!(core.version(), authoritative);
    }
}

#[cfg(all(test, feature = "redb"))]
mod stop_result_tests {
    use super::*;
    use medulla_server_api::api::persistence::PersistenceBackend;

    /// A stop is a success only when every store is closed.
    // spec: MEDULLA-DURABLE-KERNEL-R006.9
    #[test]
    fn a_store_that_is_not_closed_ends_the_stop_with_its_own_code() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().to_string_lossy().to_string();
        let backend =
            medulla_persistence::redb_backend::RedbBackend::open_with_shards(root.clone(), 64, 2)
                .unwrap();
        assert_eq!(shutdown_result(Some(&root)), EXIT_UNCLEAN_STOP);

        let closing = begin_store_closes(dir.path());
        assert!(!closing.is_empty(), "the side stores are open");
        backend.shutdown();
        closing.into_iter().for_each(finish_store_close);
        assert_eq!(shutdown_result(Some(&root)), 0);
    }
}
