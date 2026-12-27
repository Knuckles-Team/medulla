#![recursion_limit = "256"]
#![deny(unsafe_code)]
// CONCEPT:MEDULLA-KG.query.wire-protocol — Medulla Service Binary
//
// Entry point for the long-running Tokio service process.
// Parses CLI args, initializes the GraphRegistry, and starts
// the UDS/TCP listener.

use clap::Parser;
#[cfg(any(
    feature = "lake",
    feature = "lake-rest",
    feature = "obs",
    feature = "s3-api"
))]
use medulla_server_blob::blob::BlobStateExt;
#[cfg(any(
    all(feature = "mining", feature = "query", feature = "streaming"),
    all(feature = "owl", feature = "streaming")
))]
use medulla_server_cdc::cdc::CdcStateExt;
#[cfg(any(feature = "security", test))]
use std::net::SocketAddr;
#[cfg(feature = "security")]
use std::sync::Arc;
#[cfg(feature = "security")]
use tokio::sync::RwLock;
#[cfg(feature = "security")]
use tracing::info;

#[cfg(feature = "security")]
use medulla_server_api::state::ServerState;
#[cfg(feature = "lake")]
use medulla_types_contract::engine_hold_machine::EngineWork;
#[cfg(feature = "security")]
mod ignored_settings;
mod offline_tools;

#[cfg(feature = "security")]
mod operator_command;
#[cfg(feature = "full")]
mod performance_probe;
use medulla_server::server_startup;
#[cfg(feature = "security")]
use medulla_server::server_startup::run_fuseki_startup_health_check;

#[derive(Parser, Debug)]
#[command(name = "medulla-server")]
#[command(about = "Tokio-native epistemic graph service")]
// `--version` prints the root package version, which is the release version.
#[command(version)]
struct Args {
    /// Offline operator command, run instead of the service.
    #[cfg(feature = "security")]
    #[command(subcommand)]
    command: Option<operator_command::OperatorCommand>,

    /// Print the optional features this build has, one per line, and exit.
    #[arg(long, hide = true)]
    build_features: bool,

    /// Run one bounded, stdin-driven G-37 performance scenario and exit.
    #[arg(long, hide = true)]
    exact_performance_probe: bool,

    /// Private scratch directory created by the exact-performance certifier.
    #[arg(
        long,
        hide = true,
        requires = "exact_performance_probe",
        value_name = "DIRECTORY"
    )]
    exact_performance_probe_root: Option<std::path::PathBuf>,

    /// Engine knob `<name>=<value>` (repeatable); overrides `MEDULLA_<NAME>`
    /// and the default (MEDULLA-CONTRACT-R058).
    #[arg(long = "knob", value_name = "NAME=VALUE")]
    knob: Vec<String>,

    /// Service configuration shared with the startup steps.
    #[command(flatten)]
    server: server_startup::ServerArgs,
}

impl std::ops::Deref for Args {
    type Target = server_startup::ServerArgs;
    fn deref(&self) -> &Self::Target {
        &self.server
    }
}

impl std::ops::DerefMut for Args {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.server
    }
}

/// Resolve the default UDS path per-platform. Explicit > $GRAPH_SERVICE_SOCKET
/// (handled by clap's `env`) > per-OS runtime dir > temp dir fallback.
///
/// - **Unix:** `$XDG_RUNTIME_DIR/medulla.sock` (when the dir exists),
///   else `/tmp/medulla.sock`.
/// - **Windows:** `%LOCALAPPDATA%\medulla\engine.sock` (its parent is
///   prepared during validated startup), else `%TEMP%\medulla.sock`, else
///   `C:\Windows\Temp\medulla.sock`. NOTE: Tokio has no `UnixListener` on
///   Windows, so this path is only a stable *identifier* / lock anchor — the
///   actual default transport on Windows is TCP loopback (see the transport
///   section). Keeping the value defined preserves parity for config/logging.
///   Run one bounded, stdin-driven exact performance probe and return.
#[cfg(feature = "security")]
fn run_exact_performance_probe(
    root: Option<&std::path::Path>,
) -> Result<(), Box<dyn std::error::Error>> {
    let root = root.ok_or("exact performance probe root is required")?;
    #[cfg(feature = "full")]
    {
        performance_probe::run_stdio(root)?;
        Ok(())
    }
    #[cfg(not(feature = "full"))]
    {
        let _ = root;
        Err("exact performance probes require the full server binary".into())
    }
}

#[cfg(any(feature = "security", test))]
fn resolve_socket_path(explicit: Option<String>) -> (String, Option<std::path::PathBuf>) {
    if let Some(p) = explicit {
        return (p, None);
    }
    #[cfg(unix)]
    {
        if let Ok(xdg) = std::env::var("XDG_RUNTIME_DIR") {
            let xdg_sock = format!("{}/medulla.sock", xdg);
            // Prefer XDG if the directory exists
            if std::path::Path::new(&xdg).exists() {
                return (xdg_sock, None);
            }
        }
        ("/tmp/medulla.sock".to_string(), None)
    }
    #[cfg(windows)]
    {
        resolve_windows_socket_path(
            std::env::var_os("LOCALAPPDATA"),
            std::env::var_os("TEMP").or_else(|| std::env::var_os("TMP")),
        )
    }
    #[cfg(not(any(unix, windows)))]
    {
        (
            std::env::temp_dir()
                .join("medulla.sock")
                .to_string_lossy()
                .into_owned(),
            None,
        )
    }
}

#[cfg(any(windows, test))]
fn resolve_windows_socket_path(
    local_app_data: Option<std::ffi::OsString>,
    temp: Option<std::ffi::OsString>,
) -> (String, Option<std::path::PathBuf>) {
    if let Some(local) = local_app_data {
        let parent = std::path::PathBuf::from(local).join("medulla");
        return (
            parent.join("engine.sock").to_string_lossy().into_owned(),
            Some(parent),
        );
    }
    if let Some(temp) = temp {
        return (
            std::path::PathBuf::from(temp)
                .join("medulla.sock")
                .to_string_lossy()
                .into_owned(),
            None,
        );
    }
    (r"C:\Windows\Temp\medulla.sock".to_string(), None)
}

#[cfg(any(windows, test))]
async fn prepare_socket_directory(parent: Option<std::path::PathBuf>) -> std::io::Result<()> {
    let Some(parent) = parent else {
        return Ok(());
    };
    ::medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        std::fs::create_dir_all(&parent)
    })
    .await
    .map_err(|error| {
        std::io::Error::other(format!("socket-directory startup task failed: {error}"))
    })?
    .map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!("could not create socket directory: {error}"),
        )
    })
}

/// Resolve an optional listener bind address from a deploy-supplied value
/// (CONCEPT:MEDULLA-OS.config.configurable-listeners — deploy-configurable listeners). The auxiliary HTTP listeners
/// (Prometheus metrics, SPARQL, pgwire) are all opt-in; this lets a deploy turn one
/// on WITHOUT a full `host:port` and WITHOUT a code change:
///   * `None` / empty / `0`|`off`|`false`|`no`|`disabled` ⇒ `None` (listener off).
///   * `1`|`on`|`true`|`yes`|`enabled` ⇒ the safe localhost default `default_addr`.
///   * a bare port (`9101`) ⇒ `127.0.0.1:9101` (loopback — never `0.0.0.0`).
///   * an explicit loopback socket address / ``localhost:port`` is honored.
///   * a non-loopback address is rejected. Remote access terminates at an
///     authenticated TLS identity-binding gateway that connects to loopback.
///
/// The address an auxiliary-listener flag names (an enable token binds
/// `default_addr`, a bare port binds loopback), before any bind policy.
#[cfg(any(feature = "security", test))]
fn parse_listener_addr(value: Option<&str>, default_addr: &str) -> Option<String> {
    let v = value.map(str::trim).filter(|s| !s.is_empty())?;
    match v.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" | "disabled" => None,
        "1" | "on" | "true" | "yes" | "enabled" => Some(default_addr.to_string()),
        _ if v.chars().all(|c| c.is_ascii_digit()) => Some(format!("127.0.0.1:{v}")),
        _ => Some(v.to_string()),
    }
}

/// EH-410: the observability listener may leave loopback only when its ingest
/// is authenticated (a telemetry-writer JWT validator is configured); reads on
/// it stay denied either way. Without that, it is loopback-only like every
/// other auxiliary listener.
// The only caller sits inside the security-gated `spawn_obs_listener`, and the
// body resolves the security-gated listener-address helpers; the caller's exact
// union gates the wrapper (obs does not imply security), so an obs-without-
// security build excludes the wrapper and its callee family together.
#[cfg(all(feature = "obs", feature = "security"))]
fn resolve_obs_listener_addr(value: Option<&str>) -> Option<String> {
    if medulla_server_obs::obs::writer_auth_configured() {
        return parse_listener_addr(value, "127.0.0.1:5080");
    }
    resolve_listener_addr(value, "127.0.0.1:5080")
}

#[cfg(any(feature = "security", test))]
fn resolve_listener_addr(value: Option<&str>, default_addr: &str) -> Option<String> {
    let addr = parse_listener_addr(value, default_addr)?;
    let is_loopback = addr
        .parse::<SocketAddr>()
        .map(|socket| socket.ip().is_loopback())
        .unwrap_or_else(|_| {
            addr.rsplit_once(':')
                .map(|(host, port)| {
                    host.eq_ignore_ascii_case("localhost")
                        && !port.is_empty()
                        && port.chars().all(|c| c.is_ascii_digit())
                })
                .unwrap_or(false)
        });
    if !is_loopback {
        tracing::error!("refusing non-loopback auxiliary listener");
        return None;
    }
    Some(addr)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    medulla_observe::crash_trace::install();
    offline_tools::run_if_requested();
    #[cfg(feature = "security")]
    operator_command::exit_if_requested(Args::parse().command);
    // Explicit, hardware-sized multi-thread runtime (CONCEPT:MEDULLA-KG.storage.nonblocking-checkpoint — A4). The
    // The runtime itself is an automatic capacity consumer. Resolve through the
    // shared cgroup-aware seam before building it; a CPU-limited pod must not
    // inherit the host's affinity count or a two-thread floor that exceeds its
    // measured budget. The resolver already reserves CPU headroom and keeps a
    // one-thread progress floor.
    let cores = cores_or_exit();
    let worker_threads = cores.max(1);
    let max_blocking = cores.max(1);
    let driver = medulla_server::spawn_engine_driver(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(worker_threads)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .max_blocking_threads(max_blocking)
            .enable_all()
            .build()
            .map_err(|error| {
                eprintln!("error: could not build the engine runtime: {error}");
            })?;
        let stopped = runtime.block_on(async {
            // The driver signature carries no error payload, so this is the LAST
            // place the real cause exists. Report it before it is discarded:
            // without this the operator sees only "engine runtime driver failed"
            // for every possible startup fault. A durable-recovery failure on a
            // 9.9G production store presented exactly that way, and the actual
            // reason — a graph_meta row the current build could not decode — was
            // only recoverable by bisecting against an empty store.
            run().await.map_err(|error| {
                eprintln!("error: engine startup failed: {error}");
            })
        });
        runtime.shutdown_timeout(server_startup::RUNTIME_TEARDOWN);
        stopped
    })?;
    match medulla_server::join_engine_driver(driver)? {
        Ok(Some(stopped)) => match server_startup::finish_shutdown(stopped) {
            0 => Ok(()),
            code => std::process::exit(code),
        },
        // A performance probe started no engine, so there is no store to close.
        Ok(None) => Ok(()),
        Err(()) => Err(std::io::Error::other("engine runtime driver failed").into()),
    }
}

/// Served requests require a verified tenant context resolved through provisioned
/// durable identity/RBAC policy, so a build without `security` cannot serve at all.
/// This thin wrapper refuses that build BEFORE any of [`run_inner`]'s setup runs,
/// instead of diverging partway through it — the latter shape made every
/// subsequent statement in the (very long) real body unreachable-by-construction
/// for a `not(feature = "security"))` compile, cascading into unused-variable
/// noise across the whole function rather than one clean refusal.
async fn run() -> Result<Option<server_startup::StoppedEngine>, Box<dyn std::error::Error>> {
    #[cfg(not(feature = "security"))]
    {
        eprintln!("error: server deployment requires a build with the security feature");
        std::process::exit(1);
    }
    #[cfg(feature = "security")]
    {
        medulla_server_api::request_scope::engine_work("start and stop", run_inner()).await
    }
}

/// The cores of the engine (MEDULLA-DURABLE-KERNEL-R957). A setting that nobody can read ends the
/// start. The shared pool of the parallel iterators gets the same width.
fn cores_or_exit() -> usize {
    let choice = medulla_resource::configured_cpus().unwrap_or_else(|refusal| {
        eprintln!("error: {refusal}");
        std::process::exit(2);
    });
    let shared = rayon::ThreadPoolBuilder::new().num_threads(choice.cores);
    if let Err(error) = shared.build_global() {
        eprintln!("error: could not build the shared compute pool: {error}");
        std::process::exit(1);
    }
    medulla_types_contract::readiness_report::note_cores(choice.describe());
    choice.cores
}

/// A setting whose code is not in this build refuses the start or is named in one warning,
/// which `Health` repeats (MEDULLA-ENGINE-PARITY-R016.1).
#[cfg(feature = "security")]
fn refuse_or_name_ignored_settings() {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let found = ignored_settings::check(|name| std::env::var(name).ok(), knobs);
    if let Some(refusal) = found.refusal {
        eprintln!("error: {refusal}");
        std::process::exit(1);
    }
    if let Some(warning) = found.warning {
        tracing::warn!("{warning}");
        medulla_types_contract::readiness_report::note_ignored_settings(warning);
    }
}

#[cfg(feature = "security")]
async fn run_inner() -> Result<Option<server_startup::StoppedEngine>, Box<dyn std::error::Error>> {
    let mut args = Args::parse();
    if args.build_features {
        for feature in ignored_settings::optional_features() {
            println!("{feature}");
        }
        return Ok(None);
    }

    // MEDULLA-CONTRACT-R058: every knob is read and bounds-checked once, before
    // any listener binds; a refusal exits non-zero.
    match medulla_server_api_knob_config::knob_config::load_knobs(&args.knob, |name| {
        std::env::var(name).ok()
    }) {
        Ok(knobs) => {
            #[cfg(feature = "federation")]
            medulla_federation_engine::sqlite_foreign::set_busy_timeout_ms(
                knobs.foreign_sqlite_busy_timeout_ms,
            );
            // MEDULLA-DURABLE-KERNEL-R800.3: the served answer cache admits answers by the
            // loaded `kvcache.min_worth` and `kvcache.answer_max_bytes`, before any graph
            // builds its cache.
            #[cfg(feature = "result-cache")]
            medulla_query_cache::result_cache::install_tier_policy(medulla_kvcache::TierPolicy {
                max_bytes: knobs.kvcache_answer_max_bytes,
                min_worth: knobs.kvcache_min_worth,
            });
            medulla_server_api_knob_config::knob_config::install(knobs)
        }
        Err(refusal) => {
            eprintln!("error: {refusal}");
            std::process::exit(2);
        }
    }
    for key in medulla_server_api_knob_config::knob_config::ROOT_LIST_KEYS {
        match medulla_server_api_knob_config::knob_config::load_allowed_roots(
            key,
            &args.knob,
            |name| std::env::var(name).ok(),
        ) {
            Ok(roots) => {
                medulla_server_api_knob_config::knob_config::install_allowed_roots(key, roots)
            }
            Err(refusal) => {
                eprintln!("error: {refusal}");
                std::process::exit(2);
            }
        }
    }
    // MEDULLA-FEDERATED-QUERY-R043.3: the ports a remote engine may be reached on.
    match medulla_server_api_knob_config::knob_config::load_remote_engine_ports(
        &args.knob,
        |name| std::env::var(name).ok(),
    ) {
        Ok(ports) => {
            medulla_server_api_knob_config::knob_config::install_remote_engine_ports(ports)
        }
        Err(refusal) => {
            eprintln!("error: {refusal}");
            std::process::exit(2);
        }
    }
    // MEDULLA-FEDERATED-QUERY-R043.4: the credentials a source may use, each for one address.
    match medulla_server_api_knob_config::knob_config::load_source_credentials(&args.knob, |name| {
        std::env::var(name).ok()
    }) {
        Ok(credentials) => {
            medulla_catalog_source_types::source_credentials::allow(credentials);
        }
        Err(refusal) => {
            eprintln!("error: {refusal}");
            std::process::exit(2);
        }
    }
    // MEDULLA-ORCH-VOCAB-R820.3: the text of the usage limit; an unset one stays unset.
    for key in medulla_server_api_knob_config::knob_config::USAGE_TEXT_KEYS {
        match medulla_server_api_knob_config::knob_config::load_usage_text(
            key,
            &args.knob,
            |name| std::env::var(name).ok(),
        ) {
            Ok(Some(value)) => {
                medulla_server_api_knob_config::knob_config::install_usage_text(key, value)
            }
            Ok(None) => {}
            Err(refusal) => {
                eprintln!("error: {refusal}");
                std::process::exit(2);
            }
        }
    }
    // MEDULLA-INGEST-WORKER-R605.2: the graph an ingest uses when no routing record names one.
    match medulla_server_api_knob_config::knob_config::load_default_ingest_graph(
        &args.knob,
        |name| std::env::var(name).ok(),
    ) {
        Ok(graph) => {
            medulla_server_api_knob_config::knob_config::install_default_ingest_graph(graph)
        }
        Err(refusal) => {
            eprintln!("error: {refusal}");
            std::process::exit(2);
        }
    }
    // MEDULLA-UNIFIED-DATA-PLANE-R020.2.2: warehouse and lake sources are read by the engine
    // reader, which re-checks a DuckDB path against the resolved allowlist at read time.
    #[cfg(feature = "federation")]
    {
        medulla_plan::warehouse_reader::register();
        // MEDULLA-UNIFIED-DATA-PLANE-R017.2.2: ClickHouse tables are read over HTTP by the engine reader.
        medulla_plan::clickhouse_connection::register();
    }

    if args.exact_performance_probe {
        run_exact_performance_probe(args.exact_performance_probe_root.as_deref())?;
        return Ok(None);
    }

    // CONCEPT:MEDULLA-OS.observability.tracing-subscriber-init — install the tracing subscriber. This is the fmt-only
    // subscriber (INFO, no target) UNLESS built with `otel` AND
    // MEDULLA_OTLP_ENDPOINT is set, in which case an OTLP batch span
    // exporter is layered on top. Off/unset ⇒ byte-for-byte the prior behavior.
    medulla_kernel::otel::init_tracing()?;
    refuse_or_name_ignored_settings();

    // MEDULLA-FEDERATED-QUERY-R608.2 — reasoning knobs: an out-of-range value refuses startup.
    medulla_work_types::scheduler_config::install_reasoning_knobs(
        medulla_work_types::scheduler_config::ReasoningKnobs::from_env()?,
    );

    let (socket_path, socket_parent) = resolve_socket_path(args.socket_path.take());
    let socket_mode = server_startup::socket_mode_or_exit(&args.socket_mode);
    server_startup::bus_participant_ttl_or_exit(args.server.bus_participant_ttl_s);

    // ── Security gate: an auth secret and a durable-state directory are mandatory ──
    server_startup::validate_deployment_profile(&args)?;
    server_startup::validate_auth_mode(&args, socket_mode)?;
    server_startup::refuse_replicated_start(|name| std::env::var_os(name))?;
    let tcp_tls = server_startup::prepare_tcp_tls(&args).await?;

    // ── Hardware capacity auto-detection (CONCEPT:AU-KG.backend.b-auto-size) ─────────────────
    // Size the concurrency / buffer / per-graph node-cap DEFAULTS from
    // (effective cgroup-aware CPU, RAM) so the SAME binary is lean + OOM-safe in
    // a constrained pod and exploits a big box. Detected ONCE; positive explicit
    // values below may lower their defaults but cannot widen them. Mirrors the
    // shared cgroup-aware runtime sizing above, CoalescerConfig::auto, and
    // cost.rs's effective-memory budget.
    let host_capacity = server_startup::detect_capacity_and_log_startup(&args, tcp_tls.is_some());

    // RF-019's EG observer needs the exclusive engine lease while the process
    // is still offline. A fixed root-owned preflight helper verifies both
    // global signed receipts and each tenant claim before returning bounded
    // handoff facts. With no manifest, v2 startup continues and v3 stays closed.
    #[cfg(feature = "ann-redb")]
    let rf019_pending = medulla_server::preflight_rf019_activation(std::path::Path::new(
        args.persist_dir
            .as_deref()
            .expect("persist dir was required"),
    ))
    .map_err(std::io::Error::other)?;

    // ── Single-writer durable-store guard ──────────────────────────────────
    // Refuse to start if another engine already owns this persist dir; hold the
    // lock for the whole process lifetime so no second engine can clobber our
    // authoritative rows (the engine-level complement to the Python spawn guard). Kept in
    // `persist_lock`, which outlives the runtime; the kernel releases it on exit/crash.
    let persist_lock = server_startup::acquire_persist_lock(args.persist_dir.as_deref());
    let persist_dir = args.persist_dir.clone();
    server_startup::prepare_auth_store(
        &args.auth_mode,
        args.persist_dir.as_deref().expect("persist dir required"),
    )?;

    #[cfg(feature = "ann-redb")]
    medulla_server::install_rf019_activation(
        rf019_pending,
        std::path::Path::new(
            args.persist_dir
                .as_deref()
                .expect("persist dir was required"),
        ),
    )
    .map_err(std::io::Error::other)?;

    let limits = server_startup::admission_limits(&host_capacity);
    // OCC ACID transaction limits (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid).
    let txn_limits = medulla_server_api::state::txn_limits_from_env();
    // Every store is opened BEFORE `persist_dir` is moved into the state; each
    // open failure is fatal at boot (loud + early).
    let stores = server_startup::open_durable_stores(args.persist_dir.as_deref(), &host_capacity);
    let persistence_shutdown = stores.persistence.clone();
    // MEDULLA-SDLC-R023: the process state is built once, here, from the
    // environment, and handed to every listener through the server state.
    let server_context = Arc::new(
        medulla_server_api_knob_config::server_context::ServerContext::build(
            args.persist_dir.as_deref(),
            &|name| std::env::var(name).ok(),
        ),
    );
    let isolation = server_startup::open_isolation_layer(
        &server_context,
        &args.auth_secret,
        args.persist_dir.as_deref(),
        args.auth_mode == "none",
    );

    // Keep resolution side-effect-free: transport and complete verified-context
    // validation must succeed before startup creates the Windows LOCALAPPDATA
    // anchor directory. The sole directory effect is awaited off-reactor before
    // state construction or any listener can open.
    #[cfg(windows)]
    if !args.tcp_only {
        prepare_socket_directory(socket_parent).await?;
    }
    #[cfg(not(windows))]
    debug_assert!(socket_parent.is_none());

    let mut server_state = server_startup::compose_server_state(
        ServerState::new(
            std::mem::take(&mut args.auth_secret),
            isolation,
            Arc::clone(&server_context),
        ),
        args.persist_dir.take(),
        stores,
        &limits,
        txn_limits,
    );
    server_state.local_anonymous = args.auth_mode == "none";
    server_state.write_conflict_strategy =
        server_startup::parse_write_conflict_strategy(&args.write_conflict_strategy);
    let state = Arc::new(RwLock::new(server_state));
    // The bound-source registry of graph-sourced semantic indexes is rebuilt from its owner
    // table, after the semantic owner activation and before any listener can commit.
    #[cfg(feature = "ann-redb")]
    medulla_server::rebuild_graph_source_registry(&*state.read().await)
        .map_err(std::io::Error::other)?;
    medulla_server::seams_install::install_walkthrough_seam(&*state.read().await, &state);
    // The downtime bodies read the shared state, so they install once it is shared and inside the
    // runtime (MEDULLA-DURABLE-KERNEL-R101.7). Without them no downtime intent is registered and
    // every declared job type is refused as naming an unregistered intent.
    medulla_server::seams_install::install_downtime_bodies(&state);
    // The freshness refresh serves through the tenant's registered search source; the served
    // engine registers its federation-backed port once (MEDULLA-DECISION-ENGINE-R174.9.3.1).
    // Only the test-support `install_seams` did, so a served refresh was refused
    // SEARCH_SOURCE_UNREGISTERED.
    medulla_server::seams_install::install_freshness_search_port(&*state.read().await);

    // Compose the ordinary process as a real local-placement server before any
    // listeners are started.  A configured Raft startup replaces this authority
    // atomically with `(RaftHandle, MultiRaft)` in `raft::node::start`; a failed
    // configured startup exits rather than serving through this local route.
    #[cfg(feature = "raft")]
    state.write().await.install_local_placement_authority();

    spawn_optional_service_listeners(&state, &args).await?;

    spawn_reasoning_cascade_and_ann_sweep(
        &state,
        args.decay_interval,
        args.decay_half_life,
        args.decay_floor,
    )
    .await;

    spawn_memory_and_lifecycle_sweeps(&state, host_capacity, txn_limits.0).await;

    #[cfg(all(feature = "redb", feature = "blob"))]
    medulla_h_ingest_transcript::source_ingestion::sweep::spawn_reconcile_sweep(state.clone());

    start_raft(&state).await?;

    // ── Graceful shutdown coordination (reference-counted) ────────────────
    // ONE coordinator shared by every accept loop, the SIGTERM/SIGINT handler,
    // and the optional idle watcher. When its signal fires, the accept loop(s)
    // BREAK and the main listener returns, so we fall through to the persistence
    // flush below. An acknowledged write is already committed; shutdown only
    // drains the writer's bounded in-flight tail.
    let shutdown = medulla_server::transport::ShutdownCoordinator::new();
    server_startup::spawn_shutdown_signal_handler(shutdown.clone());
    server_startup::spawn_idle_shutdown_watcher(&shutdown, args.idle_shutdown_secs);

    // ── Transport ───────────────────────────────────────────────────────
    let transports = server_startup::Transports {
        tcp_only: args.tcp_only,
        socket_path,
        socket_mode,
        tcp_addr: args.tcp_addr.take(),
        tcp_tls,
    };
    server_startup::serve_transports(transports, &state, &shutdown).await?;

    // The accept loop has exited, but clients still hold open connections. From here they are told
    // to retry, and the requests that run are answered while every store is still open
    // (MEDULLA-DURABLE-KERNEL-R006.10).
    let requests = medulla_observe::lifecycle::requests();
    requests.stop();
    if !requests.quiesce(std::time::Duration::from_secs(10)).await {
        tracing::warn!(
            code = "REQUESTS_NOT_ENDED",
            running = requests.live(),
            "requests still run after the stop; the stores close without them"
        );
    }

    // A read is answered when its audit record is queued: write the queue before the stores close.
    if !medulla_persistence::read_audit::settle(std::time::Duration::from_secs(10)).await {
        tracing::warn!(
            code = "READ_AUDIT_NOT_SETTLED",
            "audit records of answered reads are not written; the stores close without them"
        );
    }

    // Now stop every background loop and wait for them to end before
    // the durable writer is flushed, so none enqueues work behind its shutdown or fails against
    // it (MEDULLA-DURABLE-KERNEL-R006.7).
    medulla_observe::lifecycle::stop();
    if !medulla_observe::lifecycle::quiesce(std::time::Duration::from_secs(10)).await {
        tracing::warn!(
            code = "BACKGROUND_LOOPS_NOT_STOPPED",
            "background loops still run after the stop; the durable writer flushes without them"
        );
    }

    // Stop any index build still training so shutdown does not wait for it
    // (MEDULLA-CLUSTER-R011.4).
    #[cfg(feature = "ann")]
    medulla_server_graph::semantic_activation::cancel_all_builds();

    // The job store lives in a process-wide slot that is never dropped: close it so
    // `jobs.redb` is marked clean (MEDULLA-DURABLE-KERNEL-R006.7).
    #[cfg(feature = "jobs")]
    medulla_jobs::store::close_process_job_store();

    // Close the Agent Library so it writes its clean-shutdown marker and the next
    // boot skips its O(rows) recovery scan (BUG-009).
    #[cfg(feature = "redb")]
    if !medulla_persistence_records::agent_library::close_agent_library(&state).await {
        tracing::warn!(
            "Agent Library still held at shutdown; it closes when the last holder drops it"
        );
    }

    // Graceful shutdown: commit the writer work that is not answered yet and close every store,
    // however long that takes (MEDULLA-DURABLE-KERNEL-R006.9).
    server_startup::flush_durable_state(
        &server_context,
        persistence_shutdown,
        persist_dir.as_deref(),
    );
    // From here a teardown that never ends leaves on its own (MEDULLA-DURABLE-KERNEL-R006.7).
    server_startup::spawn_shutdown_watchdog();
    Ok(Some(server_startup::StoppedEngine {
        persist_dir,
        persist_lock,
    }))
}

#[cfg(feature = "security")]
async fn spawn_optional_service_listeners(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    args: &Args,
) -> Result<(), Box<dyn std::error::Error>> {
    spawn_metrics_listener(args.metrics_addr.as_deref()).await?;
    // ── Commits the last process left half written (MEDULLA-DURABLE-KERNEL-R034.2) ─────
    // Finished before any listener opens, so no request reads one graph with a commit and another
    // without it. The catalog comes first: without it no graph is known, neither to these commits
    // nor to a request.
    recover_durable_catalog(state).await?;
    #[cfg(all(feature = "sparql-http", feature = "redb", feature = "security"))]
    medulla_server::open_receipts::finish_at_start(state).await;
    spawn_sparql_listener(state, args.sparql_addr.as_deref()).await?;
    spawn_policy_export_listener(state, args.policy_export_addr.as_deref()).await?;
    run_fuseki_startup_health_check();
    spawn_federated_listener(state, args.federated_addr.as_deref()).await?;
    spawn_graphql_listener(
        state,
        args.graphql_addr.as_deref(),
        args.graphql_max_connections,
        args.graphql_max_session_secs,
    )
    .await?;
    spawn_obs_listener(state, args.obs_addr.as_deref()).await?;
    spawn_viz_interactive_listener(state, args.viz_interactive_addr.as_deref()).await?;
    spawn_iceberg_listener(state, args.iceberg_addr.as_deref()).await?;
    spawn_lake_materialize_sweep(state).await;
    spawn_pgwire_listener(state).await?;
    spawn_sqlite_listener(state).await?;
    spawn_mysql_listener(state).await?;
    spawn_mssql_listener(state).await?;
    spawn_amqp_listener(state).await?;
    spawn_bolt_listener(state).await?;
    spawn_redis_listener(state).await?;
    spawn_mqtt_listener(state).await?;
    spawn_stomp_listener(state).await?;
    spawn_s3_listener(state).await?;
    spawn_kvcache_listener(state).await?;
    medulla_h_admin::connector_pack_projection::spawn(state.clone());
    // MEDULLA-ORCH-VOCAB-R003.6.1: Agent Library entries into the tenant graph.
    medulla_h_admin_content::agent_library_projection::spawn(state.clone());
    // The capability index feed starts in `serve_transports` once the listener
    // binds (MEDULLA-DECISION-ENGINE-R172.7.2); starting it here as well ran two
    // feed workers on one outbox.
    medulla_h_ingest_repository::repository_enrichment_worker::spawn(state.clone());
    // MEDULLA-DURABLE-KERNEL-R085.4: committed memory snapshot syncs reach their blob holders.
    medulla_server::memory_snapshot_consumer::spawn(state.clone());
    medulla_h_ingest_repository::repository_index::enrich::spawn(state.clone())?;
    #[cfg(feature = "epistemic-tms")]
    medulla_h_retrieve::reasoning_projection::spawn(state.clone());
    // Sampled authorization denials reach the identity audit trail.
    #[cfg(feature = "security")]
    medulla_server_api::denial_sample::spawn_flusher(state.clone());
    Ok(())
}

#[cfg(feature = "security")]
async fn spawn_metrics_listener(
    metrics_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    // ── Prometheus metrics endpoint (CONCEPT:MEDULLA-KG.txn.per-graph-write-isolation) ────────────────────
    // Opt-in + deploy-configurable (CONCEPT:MEDULLA-OS.config.configurable-listeners): bound only when
    // --metrics-addr / GRAPH_SERVICE_METRICS_ADDR is set. A bare enable token
    // (`1`/`on`/…) binds the safe localhost default `127.0.0.1:9101`; a bare port
    // binds loopback:port. A non-loopback address additionally requires the
    // protected-ingress two-key policy.
    let metrics_addr = resolve_listener_addr(metrics_addr_arg, "127.0.0.1:9101");
    if let Some(ref metrics_addr) = metrics_addr {
        #[cfg(feature = "metrics")]
        {
            let listener = tokio::net::TcpListener::bind(metrics_addr).await?;
            info!(
                "Metrics: serving Prometheus exposition on http://{}/metrics",
                metrics_addr
            );
            tokio::spawn(async move {
                medulla_kernel::metrics::process().serve(listener).await;
            });
        }
        #[cfg(not(feature = "metrics"))]
        tracing::warn!(
            "--metrics-addr {} ignored: binary built without the `metrics` feature",
            metrics_addr
        );
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_sparql_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    sparql_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "sparql-http")]
    let state = _state;
    // ── W3C SPARQL 1.1 HTTP endpoint (CONCEPT:MEDULLA-KG.query.named-graph-support) ────────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features
    // sparql-http` AND --sparql-addr / MEDULLA_SPARQL_ADDR is set. With the
    // feature off, or unset, this is a no-op and the engine runs exactly as before.
    // Deploy-configurable (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe
    // localhost default `127.0.0.1:7878`; a bare port binds loopback:port. A
    // non-loopback address additionally requires the protected-ingress policy.
    let sparql_addr = resolve_listener_addr(sparql_addr_arg, "127.0.0.1:7878");
    #[cfg(feature = "sparql-http")]
    if let Some(ref sparql_addr) = sparql_addr {
        let listener = tokio::net::TcpListener::bind(sparql_addr).await?;
        info!(
            "SPARQL: serving W3C SPARQL 1.1 Protocol on http://{}/sparql",
            sparql_addr
        );
        let sparql_state = state.clone();
        tokio::spawn(async move {
            medulla_server_blob::sparql_http::serve(listener, sparql_state).await;
        });
    }
    #[cfg(not(feature = "sparql-http"))]
    if sparql_addr.is_some() {
        tracing::warn!("--sparql-addr ignored: binary built without the `sparql-http` feature");
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_policy_export_listener(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    policy_export_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    // ── CA-16 (DEC-CA-04) `/policy/export` HTTP listener ────────────────────────
    // Opt-in AND feature-gated, exactly like the SPARQL/metrics listeners above:
    // starts only when built `--features policy_export` AND
    // --policy-export-addr / MEDULLA_POLICY_EXPORT_ADDR is set.
    let policy_export_addr = resolve_listener_addr(policy_export_addr_arg, "127.0.0.1:7879");
    #[cfg(feature = "policy_export")]
    if let Some(ref policy_export_addr) = policy_export_addr {
        let listener = tokio::net::TcpListener::bind(policy_export_addr).await?;
        info!(
            "policy-export: serving the CA-16/DEC-CA-04 M1 policy bundle on http://{}/policy/export",
            policy_export_addr
        );
        let state = state.clone();
        tokio::spawn(async move {
            medulla_server_lake::policy_export::serve(listener, state).await;
        });
    }
    #[cfg(not(feature = "policy_export"))]
    let _ = state;
    #[cfg(not(feature = "policy_export"))]
    if policy_export_addr.is_some() {
        tracing::warn!(
            "--policy-export-addr ignored: binary built without the `policy_export` feature"
        );
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_federated_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    federated_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "federation-search")]
    let state = _state;
    // ── Super-cluster federated search (CONCEPT:MEDULLA-KG.ontology.federation-client) ──────────────────
    // Opt-in AND feature-gated: the `/federated` listener starts ONLY when built
    // `--features federation-search` AND --federated-addr / MEDULLA_FEDERATED_ADDR
    // is set. With the feature off, or unset, this is a no-op. Fans a read query across the
    // peers in MEDULLA_FEDERATION_PEERS AND the local store, then merges the
    // partials. Deploy-configurable (MEDULLA-022): a bare enable token binds the safe localhost
    // default `127.0.0.1:7900`.
    let federated_addr = resolve_listener_addr(federated_addr_arg, "127.0.0.1:7900");
    #[cfg(feature = "federation-search")]
    if let Some(ref federated_addr) = federated_addr {
        let listener = tokio::net::TcpListener::bind(federated_addr).await?;
        info!(
            "Federated search: serving super-cluster /federated on http://{}/federated",
            federated_addr
        );
        let fed_state = state.clone();
        tokio::spawn(async move {
            medulla_h_sparql::federation::serve(listener, fed_state).await;
        });
    }
    #[cfg(not(feature = "federation-search"))]
    if federated_addr.is_some() {
        tracing::warn!(
            "--federated-addr ignored: binary built without the `federation-search` feature"
        );
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_graphql_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    graphql_addr_arg: Option<&str>,
    _graphql_max_connections: usize,
    _graphql_max_session_secs: u64,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "graphql")]
    let state = _state;
    #[cfg(feature = "graphql")]
    let graphql_max_connections = _graphql_max_connections;
    #[cfg(feature = "graphql")]
    let graphql_max_session_secs = _graphql_max_session_secs;
    // ── GraphQL subscription SSE carrier (CONCEPT:MEDULLA-KG.compute.cdc-event-emit) ────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features graphql`
    // AND --graphql-addr / MEDULLA_GRAPHQL_ADDR is set. With the feature off, or
    // unset, this is a no-op. The listener is loopback-only because its HTTP framing
    // does not terminate TLS; a same-host TLS reverse proxy is the sole remote exposure
    // path. Every accepted request carries an eg2 envelope signed over the exact graph,
    // request id, and subscription document, then passes graph ACL + RLS on every frame.
    let graphql_requested = graphql_addr_arg
        .map(str::trim)
        .filter(|value| !value.is_empty());
    let graphql_explicitly_disabled = graphql_requested.is_some_and(|value| {
        matches!(
            value.to_ascii_lowercase().as_str(),
            "0" | "off" | "false" | "no" | "disabled"
        )
    });
    let graphql_addr = resolve_listener_addr(graphql_requested, "127.0.0.1:7879");
    if graphql_requested.is_some() && !graphql_explicitly_disabled && graphql_addr.is_none() {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "GraphQL subscription address must be a valid loopback host and port",
        )
        .into());
    }
    #[cfg(feature = "graphql")]
    if let Some(ref graphql_addr) = graphql_addr {
        let graphql_config = medulla_server_lake::graphql_sub::GraphQlSubscriptionConfig::new(
            graphql_max_connections,
            graphql_max_session_secs,
        )
        .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let listener = tokio::net::TcpListener::bind(graphql_addr).await?;
        if !listener.local_addr()?.ip().is_loopback() {
            return Err(std::io::Error::new(
                std::io::ErrorKind::PermissionDenied,
                "GraphQL subscription SSE must bind to loopback; use a same-host TLS reverse proxy for remote access",
            )
            .into());
        }
        info!(
            "GraphQL: serving authenticated subscription SSE carrier on http://{}/graphql/subscribe",
            graphql_addr
        );
        let gql_state = state.clone();
        tokio::spawn(async move {
            medulla_server_lake::graphql_sub::serve(listener, gql_state, graphql_config).await;
        });
    }
    #[cfg(not(feature = "graphql"))]
    if graphql_addr.is_some() {
        tracing::warn!("--graphql-addr ignored: binary built without the `graphql` feature");
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_obs_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    obs_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "obs")]
    let state = _state;
    // ── Observability log ingestion (CONCEPT:AU-KG.ingest.self-ingest/161) ─────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features obs`
    // AND --obs-addr / MEDULLA_OBS_ADDR is set. With the feature off, or
    // unset, this is a no-op. Ingests logs (OTLP/HTTP, Elasticsearch `_bulk`/`_doc`,
    // JSON-lines) into medulla-tsdb series + medulla-text full-text indices and rolls Parquet
    // segments into the blob CAS. Self-contained (its own ObsState under the persist
    // dir). Deploy-configurable (MEDULLA-022): a bare enable token binds the safe localhost
    // default `127.0.0.1:5080` (O2's log-ingest port); a bare port binds loopback:port.
    #[cfg(feature = "obs")]
    let obs_addr = resolve_obs_listener_addr(obs_addr_arg);
    #[cfg(not(feature = "obs"))]
    let obs_addr = resolve_listener_addr(obs_addr_arg, "127.0.0.1:5080");
    #[cfg(feature = "obs")]
    if let Some(ref obs_addr) = obs_addr {
        use medulla_server_obs::{
            obs::ObsState, obs::DEFAULT_FLUSH_RECORDS, obs::OBS_FLUSH_RECORDS_ENV,
        };
        let flush = std::env::var(OBS_FLUSH_RECORDS_ENV)
            .ok()
            .and_then(|v| v.parse().ok())
            .filter(|&n| n > 0)
            .unwrap_or(DEFAULT_FLUSH_RECORDS);
        let (persist_dir, selected_blob) = {
            let server = state.read().await;
            (
                server.persist_dir.clone(),
                server.blob_cursors().map(|cursors| cursors.store.clone()),
            )
        };
        match ObsState::open_with_blob_store(persist_dir.as_deref(), flush, selected_blob).await {
            Ok(obs_state) => {
                let listener = tokio::net::TcpListener::bind(obs_addr).await?;
                info!(
                    "Observability: serving log ingestion (OTLP/ES/JSON-lines) on http://{}",
                    obs_addr
                );
                let obs_state = std::sync::Arc::new(obs_state);

                #[cfg(feature = "traces")]
                spawn_obs_trace_persist_sweep(&obs_state);
                spawn_obs_rum_retention_sweep(&obs_state);

                let obs_security_state = state.clone();
                tokio::spawn(async move {
                    medulla_server_obs::obs::serve_with_security(
                        listener,
                        obs_state,
                        obs_security_state,
                    )
                    .await;
                });
            }
            Err(error) => tracing::error!(
                %error,
                "the observability service on {obs_addr} is NOT running: its stores in obs/ of \
                 the data directory did not open. Stop the engine and run \
                 `medulla-server store-upgrade inspect <data-dir>`"
            ),
        }
    }
    #[cfg(not(feature = "obs"))]
    if obs_addr.is_some() {
        tracing::warn!("--obs-addr ignored: binary built without the `obs` feature");
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn wait_for_periodic_tick(ticker: &mut tokio::time::Interval) {
    ticker.tick().await;
}

/// EH-410: browser RUM series are kept 30 days; the sweep runs hourly whenever
/// the observability listener is on (RUM is on by default, so its retention is too).
// The only caller sits inside the security-gated `spawn_obs_listener`, so the
// exact union of the caller's features gates the sweep: an obs-without-security
// build excludes both sides together (its body calls the security-gated
// `spawn_periodic_sweep`).
#[cfg(all(feature = "obs", feature = "security"))]
fn spawn_obs_rum_retention_sweep(obs_state: &std::sync::Arc<medulla_server_obs::obs::ObsState>) {
    let rum_obs_state = obs_state.clone();
    spawn_periodic_sweep(3600, "obs_rum_retention", move || {
        let obs = rum_obs_state.clone();
        async move {
            let now_ns = i64::try_from(medulla_server_api::txn::now_ms())
                .unwrap_or(i64::MAX)
                .saturating_mul(1_000_000);
            let swept = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                obs.enforce_rum_retention(now_ns)
            })
            .await;
            if let Ok(Err(error)) = swept {
                tracing::warn!(%error, "RUM retention sweep failed");
            }
        }
    });
}

// Called only from inside the security-gated `spawn_obs_listener` (traces
// implies obs), so the caller's exact union gates the tick: a traces-without-
// security build excludes both sides together.
#[cfg(all(feature = "traces", feature = "security"))]
async fn persist_traces_tick(traces_obs_state: std::sync::Arc<medulla_server_obs::obs::ObsState>) {
    if let Err(error) = traces_obs_state.persist_traces().await {
        tracing::warn!(
            %error,
            "trace snapshot sweep: persist_traces failed, will retry next tick"
        );
    }
}

#[cfg(feature = "security")]
fn spawn_periodic_sweep<F, Fut>(interval_secs: u64, metric_name: &'static str, sweep: F)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    spawn_periodic_sweep_ms(interval_secs.saturating_mul(1000), metric_name, sweep);
}

/// [`spawn_periodic_sweep`] with the interval in milliseconds, for a registry knob that is
/// declared in milliseconds.
// Gated with the sweep family's exact union: every caller (the secs wrapper,
// the security-gated lifecycle sweeps) compiles only under `security`, and the
// body resolves `wait_for_periodic_tick`, which is gated the same.
#[cfg(feature = "security")]
fn spawn_periodic_sweep_ms<F, Fut>(interval_ms: u64, metric_name: &'static str, sweep: F)
where
    F: Fn() -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()> + Send + 'static,
{
    if interval_ms == 0 {
        return;
    }
    medulla_observe::lifecycle::spawn_until_stopped(async move {
        let mut ticker = tokio::time::interval(std::time::Duration::from_millis(interval_ms));
        wait_for_periodic_tick(&mut ticker).await; // consume the immediate first tick
        loop {
            wait_for_periodic_tick(&mut ticker).await;
            let loop_started = std::time::Instant::now();
            sweep().await;
            medulla_kernel::metrics::process()
                .loop_tick(metric_name, loop_started.elapsed().as_secs_f64());
        }
    });
}

// The only caller sits inside the security-gated `spawn_obs_listener` (traces
// implies obs), so the caller's exact union gates the sweep: a traces-without-
// security build excludes both sides together (its body calls the
// security-gated `spawn_periodic_sweep`).
#[cfg(all(feature = "traces", feature = "security"))]
fn spawn_obs_trace_persist_sweep(obs_state: &std::sync::Arc<medulla_server_obs::obs::ObsState>) {
    // ── Trace durable-tier sweep (BUG-016, CONCEPT:MEDULLA-OS.observability.trace-assembly) ─────
    // Periodically snapshot the native span store to durable storage
    // (`ObsState::persist_traces`) so a restart does not silently drop
    // every span the in-memory hot tier holds -- the in-RAM store stays
    // the search/assembly path unchanged; this is the WAL-checkpoint-
    // shaped durable cold tier BUG-016's frozen design calls for.
    // Reuses the SAME interval-task cadence shape the provenance-
    // anchoring sweep above establishes -- NO new scheduler. OFF by
    // default: arm with `MEDULLA_OBS_TRACES_PERSIST_SECS=N`.
    #[cfg(feature = "traces")]
    {
        let interval_secs = std::env::var("MEDULLA_OBS_TRACES_PERSIST_SECS")
            .ok()
            .and_then(|s| s.trim().parse::<u64>().ok())
            .unwrap_or(0);
        if interval_secs > 0 {
            let traces_obs_state = obs_state.clone();
            info!(
                "Observability: durably snapshotting native trace spans every {}s \
                 (BUG-016, CONCEPT:MEDULLA-OS.observability.trace-assembly)",
                interval_secs
            );
            spawn_periodic_sweep(interval_secs, "obs_traces_persist", move || {
                persist_traces_tick(traces_obs_state.clone())
            });
        }
    }
}
#[cfg(feature = "security")]
async fn spawn_viz_interactive_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    viz_interactive_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "viz-interactive")]
    let state = _state;
    // ── Interactive native-visualization surface (D-VZ-1 lane V3b) ─────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features
    // viz-interactive` AND --viz-interactive-addr /
    // MEDULLA_VIZ_INTERACTIVE_ADDR is set. Eagerly constructs the
    // shared `VizEngineState` (rather than leaving it to lazy-init on the
    // first `Method::Viz` RPC call, `medulla_h_compute::viz::engine_state`) and installs
    // it on `ServerState` BEFORE spawning the listener, so the RPC render path
    // and this HTTP path always share the SAME persistent ColumnStore/render
    // cache/provenance -- never two independent engines silently diverging.
    let viz_interactive_addr = resolve_listener_addr(viz_interactive_addr_arg, "127.0.0.1:5090");
    #[cfg(feature = "viz-interactive")]
    if let Some(ref viz_interactive_addr) = viz_interactive_addr {
        let viz_persist_dir = state.read().await.persist_dir.clone();
        let engine = std::sync::Arc::new(medulla_server_api::viz_engine::VizEngineState::new(
            viz_persist_dir.as_deref(),
        ));
        state.write().await.viz_engine = Some(engine.clone());
        match tokio::net::TcpListener::bind(viz_interactive_addr).await {
            Ok(listener) => {
                info!(
                    "Native visualization: serving the interactive WebGPU/WebGL2 client + \
                     viewport-tile protocol on http://{}",
                    viz_interactive_addr
                );
                let viz_state = state.clone();
                tokio::spawn(async move {
                    medulla_h_compute::viz_interactive::serve(listener, engine, Some(viz_state))
                        .await;
                });
            }
            Err(e) => tracing::error!(
                "--viz-interactive-addr {}: failed to bind listener: {}",
                viz_interactive_addr,
                e
            ),
        }
    }
    #[cfg(not(feature = "viz-interactive"))]
    if viz_interactive_addr.is_some() {
        tracing::warn!(
            "--viz-interactive-addr ignored: binary built without the `viz-interactive` feature"
        );
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_iceberg_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
    iceberg_addr_arg: Option<&str>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "lake-rest")]
    let state = _state;
    // ── Iceberg-REST catalog (CONCEPT:MEDULLA-KG.storage.lsn-as-snapshot-returns, INT-P2-3) ────────────────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features
    // lake-rest` AND --iceberg-addr / MEDULLA_ICEBERG_ADDR is set. With the
    // feature off, or unset, this is a no-op. Serves the standards Iceberg-REST
    // catalog surface (config/namespaces/tables/load-table/commit-table) over the
    // tables the `lake` materialization tier writes. Deploy-configurable (MEDULLA-022): a
    // bare enable token binds the safe localhost default `127.0.0.1:8181`.
    let iceberg_addr = resolve_listener_addr(iceberg_addr_arg, "127.0.0.1:8181");
    #[cfg(feature = "lake-rest")]
    if let Some(ref iceberg_addr) = iceberg_addr {
        // MEDULLA-UNIFIED-DATA-PLANE-R039: the tables of the sweep record no owner, so this
        // listener could show them to nobody. A refusal says so; an empty catalog would not.
        if medulla_server_lake::lake::materialize_interval_secs() > 0 {
            tracing::error!(
                "Iceberg-REST: the listener on {} does not start, because {} is set: the tables \
                 made from time series record no owner yet, so no token could read them here. \
                 Unset one of the two settings; support is planned for release 3.3.7",
                iceberg_addr,
                medulla_server_lake::lake::LAKE_MATERIALIZE_INTERVAL_ENV
            );
            return Ok(());
        }
        // `lake-rest` implies `lake` implies `blob`, so the CAS is always configured
        // (`Some`) in any build reaching this arm — `blob` is never independently off.
        let (lake_handle, blob_store) = {
            use medulla_server_lake::lake::LakeStateExt;
            let s = state.read().await;
            (s.lake(), s.blob_cursors().map(|b| b.store.clone()))
        };
        match blob_store {
            Some(store) => {
                let listener = tokio::net::TcpListener::bind(iceberg_addr).await?;
                tracing::warn!(
                    "Iceberg-REST: serving the standards catalog surface on http://{}/v1/config. \
                     In this version its catalog is empty: clients cannot create tables, and \
                     tables made from time series are not shown",
                    iceberg_addr
                );
                let lake_security_state = state.clone();
                tokio::spawn(async move {
                    medulla_server_lake::lake::rest::serve_with_security(
                        listener,
                        lake_handle,
                        store,
                        lake_security_state,
                    )
                    .await;
                });
            }
            None => tracing::error!(
                "--iceberg-addr {}: no blob CAS available (the `lake`/`blob` features need a persist dir)",
                iceberg_addr
            ),
        }
    }
    #[cfg(not(feature = "lake-rest"))]
    if iceberg_addr.is_some() {
        tracing::warn!("--iceberg-addr ignored: binary built without the `lake-rest` feature");
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_lake_materialize_sweep(_state: &Arc<tokio::sync::RwLock<ServerState>>) {
    #[cfg(feature = "lake")]
    let state = _state;
    // ── WAL/series → lakehouse materialization sweep (CONCEPT:MEDULLA-KG.storage.lsn-as-snapshot-returns, INT-P2-3) ────
    // Opt-in AND feature-gated: only runs when built `--features lake` AND a positive
    // interval is configured via MEDULLA_LAKE_MATERIALIZE_INTERVAL_SECS
    // (0/unset ⇒ disabled — the standing sweep never starts; a caller can still drive
    // `LakeManager` directly). Each tick lists every tsdb series and incrementally
    // drains any new points into its lake table (the WAL-drain engine-side seam
    // `medulla-lake`'s own docs describe as a documented follow-up this closes). Runs on
    // the blocking pool (redb + Parquet encode + the optional OpenLineage HTTP push
    // are all synchronous work).
    #[cfg(feature = "lake")]
    {
        let interval_secs = medulla_server_lake::lake::materialize_interval_secs();
        if interval_secs > 0 {
            let sweep_state = state.clone();
            spawn_periodic_sweep(interval_secs, "lake_materialize", move || {
                let sweep_state = sweep_state.clone();
                async move {
                    // `lake` implies `blob` + `tsdb`, so both are always configured
                    // (`Some`) here — neither is ever independently off in this build.
                    // A18: this is engine-internal system maintenance, not a client
                    // request — no caller identity, no signed envelope to check, the
                    // SAME precedent `medulla_server::registry_reaper`'s stale-lease reaper and
                    // the cold-offload sweep already establish for a periodic interval
                    // task that reads `ServerState` directly rather than minting a
                    // synthetic signed `Request` and re-entering `dispatch()`. The old
                    // client-carrier gate here was always the WRONG check for a task
                    // with no carrier at all, not a security boundary being relaxed.
                    let (lake_handle, tsdb, store) = {
                        use medulla_server_lake::lake::LakeStateExt;
                        let s = sweep_state.read().await;
                        // MEDULLA-DURABLE-KERNEL-R862.20: a held engine can be a copy of one that
                        // still exports.
                        if !s.hold.allows(EngineWork::LakeExport) {
                            return;
                        }
                        (
                            s.lake(),
                            s.tsdb_store.clone(),
                            s.blob_cursors().map(|b| b.store.clone()),
                        )
                    };
                    let (Some(tsdb), Some(store)) = (tsdb, store) else {
                        tracing::warn!(
                            "Lake materialize sweep: no tsdb/blob store configured, skipping tick"
                        );
                        return;
                    };
                    let outcome = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                        let mut drained = 0usize;
                        let mut errors = 0usize;
                        let mut lineage_events = Vec::new();
                        match tsdb.list_series() {
                            Ok(series) => {
                                for series_id in series {
                                    match lake_handle.drain_series(store.as_ref(), &tsdb, &series_id) {
                                        Ok(Some(report)) => {
                                            drained += 1;
                                            lineage_events.push(report.lineage_event);
                                        }
                                        Ok(None) => {}
                                        Err(e) => {
                                            errors += 1;
                                            tracing::warn!(
                                                "Lake materialize sweep: series {series_id} failed: {e}"
                                            );
                                        }
                                    }
                                }
                            }
                            Err(e) => tracing::warn!("Lake materialize sweep: list_series failed: {e}"),
                        }
                        (drained, errors, lineage_events)
                    })
                    .await;
                    if let Ok((drained, errors, lineage_events)) = outcome {
                        // MEDULLA-UNIFIED-DATA-PLANE-R702.3: the sweep's run events
                        // reach the lineage graph through `LineageIngest`.
                        if let Err(error) = medulla_server_lake::lake::lineage::submit_events(
                            &sweep_state,
                            &lineage_events,
                        )
                        .await
                        {
                            tracing::warn!(
                                "Lake materialize sweep: lineage drain refused: {error}"
                            );
                        }
                        if drained > 0 || errors > 0 {
                            tracing::info!(
                                "Lake materialize sweep: {drained} series drained, {errors} errors"
                            );
                        }
                    }
                }
            });
        }
    }
}
#[cfg(feature = "security")]
async fn spawn_pgwire_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "pgwire")]
    let state = _state;
    // ── Postgres wire-protocol shim (CONCEPT:AU-KG.query.raw-python) ───────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when the binary is built
    // `--features pgwire` AND MEDULLA_PGWIRE_ADDR is set. With the feature
    // off, or on but unset, this is a no-op and the engine runs exactly as today.
    // Deploy-configurable (CONCEPT:MEDULLA-OS.config.configurable-listeners): the addr is env-driven
    // (MEDULLA_PGWIRE_ADDR); a bare enable token binds the safe localhost
    // default `127.0.0.1:5433`; explicit non-loopback addresses are admitted only
    // when pgwire's own startup policy proves native TLS is configured. The other
    // auxiliary listeners continue using the loopback-only resolver below.
    #[cfg(feature = "pgwire")]
    if let Some(addr) = medulla_wire::pgwire::resolve_listener_addr(
        std::env::var(medulla_wire::pgwire::PGWIRE_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:5433",
    ) {
        let pg_auth_secret = state.read().await.auth_secret.clone();
        let pg_auth_mode = medulla_wire::pgwire::PgWireAuthMode::resolve(&pg_auth_secret)?;
        let prepared_pgwire =
            medulla_wire::pgwire::prepare_startup_policy(&addr, pg_auth_secret, pg_auth_mode)
                .await?;
        let pg_state = state.clone();
        info!("pgwire: enabling the configured listener (TLS policy applies)");
        tokio::spawn(async move {
            if let Err(e) = medulla_wire::pgwire::serve_prepared(pg_state, prepared_pgwire).await {
                tracing::error!("pgwire server error: {}", e);
            }
        });
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_sqlite_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "sqlite-wire")]
    let state = _state;
    // ── SQLite-compatible served surface (CONCEPT:MEDULLA-KG.query.concept-3) ────────────────
    // Opt-in AND feature-gated: the listener starts ONLY when built `--features
    // sqlite-wire` AND MEDULLA_SQLITE_ADDR is set. With the feature off, or on
    // but unset, this is a no-op. SQLite has no wire protocol, so this speaks a tiny
    // NDJSON-over-TCP request/response line protocol, translating SQLite-dialect SQL and
    // running it through the SAME shared `WireSession` the pgwire shim uses (MEDULLA-074).
    // Deploy-configurable (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost
    // default `127.0.0.1:5461`; non-loopback requires the protected-ingress policy.
    #[cfg(feature = "sqlite-wire")]
    if let Some(addr) = resolve_listener_addr(
        std::env::var(medulla_wire::sqlite_wire::SQLITE_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:5461",
    ) {
        match tokio::net::TcpListener::bind(&addr).await {
            Ok(listener) => {
                info!(
                    "sqlite-wire: serving SQLite-dialect SQL (NDJSON) on {}",
                    addr
                );
                let sq_state = state.clone();
                tokio::spawn(async move {
                    medulla_wire::sqlite_wire::serve(listener, sq_state).await;
                });
            }
            Err(e) => tracing::error!("sqlite-wire bind {} failed: {}", addr, e),
        }
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_mysql_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "mysql-wire")]
    let state = _state;
    // ── MySQL / MariaDB wire-protocol listener (CONCEPT:MEDULLA-KG.query.kg-2) ──────────
    // Opt-in AND feature-gated: the listener starts ONLY when the binary is built
    // `--features mysql-wire` AND MEDULLA_MYSQL_ADDR is set. With the feature
    // off, or on but unset, this is a no-op and the engine runs exactly as today.
    // Deploy-configurable (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost
    // default `127.0.0.1:3306`; non-loopback requires the protected-ingress policy.
    // The hand-rolled MySQL protocol reuses the SAME `WireSession` execute→classify→exec
    // core as pgwire (CONCEPT:MEDULLA-KG.compute.subsystems-reference), so a MySQL driver/ORM runs SQL over `nodes`/`edges`.
    #[cfg(feature = "mysql-wire")]
    if let Some(addr) = resolve_listener_addr(
        std::env::var(medulla_wire::mysql_wire::MYSQL_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:3306",
    ) {
        let mysql_auth_secret = state.read().await.auth_secret.clone();
        let mysql_auth_mode = medulla_wire::mysql_wire::MysqlAuthMode::resolve(&mysql_auth_secret)?;
        medulla_wire::mysql_wire::validate_startup_policy(
            &addr,
            &mysql_auth_secret,
            mysql_auth_mode,
        )?;
        let my_state = state.clone();
        info!("mysql-wire: enabling the configured loopback listener");
        tokio::spawn(async move {
            if let Err(e) =
                medulla_wire::mysql_wire::serve_with_auth(&addr, my_state, mysql_auth_mode).await
            {
                tracing::error!("mysql-wire server error: {}", e);
            }
        });
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_authenticated_wire_listener<Serve, ServeFuture>(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    addr: Option<String>,
    service_name: &'static str,
    enable_message: &'static str,
    validate: fn(&str, &str) -> std::io::Result<()>,
    serve: Serve,
) -> Result<(), Box<dyn std::error::Error>>
where
    Serve: FnOnce(String, Arc<tokio::sync::RwLock<ServerState>>) -> ServeFuture + Send + 'static,
    ServeFuture: std::future::Future<Output = std::io::Result<()>> + Send + 'static,
{
    if let Some(addr) = addr {
        let auth_secret = state.read().await.auth_secret.clone();
        validate(&addr, &auth_secret)?;
        let listener_state = state.clone();
        info!("{enable_message}");
        tokio::spawn(async move {
            if let Err(error) = serve(addr, listener_state).await {
                tracing::error!("{service_name} server error: {}", error);
            }
        });
    }
    Ok(())
}
#[cfg(feature = "security")]
macro_rules! define_authenticated_wire_listener {
    (
        $function:ident,
        $feature:literal,
        $krate:ident,
        $module:ident,
        $addr_env:ident,
        $default_addr:literal,
        $service_name:literal,
        $enable_message:literal $(,)?
    ) => {
        async fn $function(
            _state: &Arc<tokio::sync::RwLock<ServerState>>,
        ) -> Result<(), Box<dyn std::error::Error>> {
            #[cfg(feature = $feature)]
            {
                spawn_authenticated_wire_listener(
                    _state,
                    resolve_listener_addr(
                        std::env::var($krate::$module::$addr_env).ok().as_deref(),
                        $default_addr,
                    ),
                    $service_name,
                    $enable_message,
                    $krate::$module::validate_startup_policy,
                    |addr, state| async move { $krate::$module::serve(&addr, state).await },
                )
                .await?;
            }
            Ok(())
        }
    };
}

// ── MSSQL TDS wire-protocol listener (CONCEPT:MEDULLA-KG.query.hand-rolled-tds-server) ─────────────────
// Opt-in AND feature-gated, mirroring pgwire: the listener starts ONLY when the
// binary is built `--features mssql-wire` AND MEDULLA_MSSQL_ADDR is set.
// With the feature off, or on but unset, this is a no-op. Deploy-configurable
// (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
// `127.0.0.1:1433`. Direct TDS is authenticated loopback-only; remote clients
// terminate TLS/mTLS at an identity-binding gateway that forwards to loopback.
#[cfg(feature = "security")]
define_authenticated_wire_listener!(
    spawn_mssql_listener,
    "mssql-wire",
    medulla_wire,
    mssql_wire,
    MSSQL_ADDR_ENV,
    "127.0.0.1:1433",
    "mssql-wire",
    "mssql-wire: enabling the configured authenticated loopback listener",
);

// ── AMQP 0.9.1 wire-protocol listener (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges) ────────────────
// Opt-in AND feature-gated, mirroring the SQL wires: the listener starts ONLY when
// the binary is built `--features amqp-wire` AND MEDULLA_AMQP_ADDR is set.
// With the feature off, or on but unset, this is a no-op. Deploy-configurable
// (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
// `127.0.0.1:5672`. Direct AMQP is authenticated loopback-only; remote clients
// terminate TLS/mTLS at an identity-binding gateway. Maps AMQP
// exchange/queue/basic.* onto the `broker` primitives (KG-2.303 queue) via dispatch.
#[cfg(feature = "security")]
define_authenticated_wire_listener!(
    spawn_amqp_listener,
    "amqp-wire",
    medulla_wire_msg,
    amqp_wire,
    AMQP_ADDR_ENV,
    "127.0.0.1:5672",
    "amqp-wire",
    "amqp-wire: enabling the configured authenticated loopback listener",
);

// ── Neo4j Bolt wire-protocol listener (CONCEPT:MEDULLA-KG.query.bolt-wire-protocol) ─────────────────
// Opt-in AND feature-gated, mirroring the SQL wires: the listener starts ONLY when
// the binary is built `--features bolt-wire` AND MEDULLA_BOLT_ADDR is set.
// With the feature off, or on but unset, this is a no-op. Deploy-configurable
// (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
// `127.0.0.1:7687` (the Neo4j default); non-loopback requires the protected-ingress
// policy. A native hand-rolled Bolt v4.4 server (PackStream v2 + chunked framing)
// that routes RUN's Cypher straight to the medulla-query cypher engine, so a Neo4j driver
// runs Cypher over a graph directly.
#[cfg(feature = "security")]
define_authenticated_wire_listener!(
    spawn_bolt_listener,
    "bolt-wire",
    medulla_wire,
    bolt_wire,
    BOLT_ADDR_ENV,
    "127.0.0.1:7687",
    "bolt-wire",
    "bolt-wire: enabling the configured loopback listener",
);
#[cfg(feature = "security")]
async fn spawn_redis_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "redis-wire")]
    let state = _state;
    // ── Redis RESP wire-protocol listener (CONCEPT:MEDULLA-KG.ontology.resp2-resp3-codec-round) ────────────────
    // Opt-in AND feature-gated, mirroring the SQL wires: the listener starts ONLY when
    // the binary is built `--features redis-wire` AND MEDULLA_REDIS_ADDR is set.
    // With the feature off, or on but unset, this is a no-op. Deploy-configurable
    // (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
    // `127.0.0.1:6379` (the Redis default). Direct Redis is authenticated
    // loopback-only; remote clients terminate TLS/mTLS at an identity-binding
    // gateway. Each verified principal receives a pseudonymous isolated keyspace.
    #[cfg(feature = "redis-wire")]
    if let Some(addr) = resolve_listener_addr(
        std::env::var(medulla_wire_msg::redis_wire::REDIS_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:6379",
    ) {
        let auth_secret = state.read().await.auth_secret.clone();
        medulla_wire_msg::redis_wire::validate_startup_policy(&addr, &auth_secret)?;
        let redis_state = state.clone();
        info!("redis-wire: serving Redis RESP protocol on {}", addr);
        tokio::spawn(async move {
            if let Err(e) = medulla_wire_msg::redis_wire::serve(&addr, redis_state).await {
                tracing::error!("redis-wire server error: {}", e);
            }
        });
    }
    Ok(())
}
// ── MQTT 3.1.1 wire-protocol listener (CONCEPT:MEDULLA-KG.query.mqtt-packet-codec) ────────────────
// Opt-in AND feature-gated, mirroring the SQL wires: the listener starts ONLY when
// the binary is built `--features mqtt-wire` AND MEDULLA_MQTT_ADDR is set.
// With the feature off, or on but unset, this is a no-op. Deploy-configurable
// (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
// `127.0.0.1:1883` (the MQTT default). Direct MQTT is authenticated loopback-only;
// remote clients terminate TLS/mTLS at an identity-binding gateway. A native
// hand-rolled MQTT server mapping CONNECT/PUBLISH/SUBSCRIBE onto
// the `broker` topic exchange (KG-2.303 queue) via dispatch, so an MQTT client
// pub/subs directly against the engine.
#[cfg(feature = "security")]
define_authenticated_wire_listener!(
    spawn_mqtt_listener,
    "mqtt-wire",
    medulla_wire_msg,
    mqtt_wire,
    MQTT_ADDR_ENV,
    "127.0.0.1:1883",
    "mqtt-wire",
    "mqtt-wire: enabling the configured authenticated loopback listener",
);

// ── STOMP 1.2 wire-protocol listener (CONCEPT:MEDULLA-KG.ontology.stomp-frame-codec-unit) ─────────────────
// Opt-in AND feature-gated, mirroring the SQL wires: the listener starts ONLY when
// the binary is built `--features stomp-wire` AND MEDULLA_STOMP_ADDR is set.
// With the feature off, or on but unset, this is a no-op. Deploy-configurable
// (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
// `127.0.0.1:61613` (the STOMP default). Direct STOMP is authenticated
// loopback-only; remote clients terminate TLS/mTLS at an identity-binding gateway.
// A native hand-rolled STOMP text-frame server mapping SEND/SUBSCRIBE onto
// the `broker` primitives (destinations → exchange + per-subscription queues) via
// dispatch, so a STOMP client pub/subs directly against the engine.
#[cfg(feature = "security")]
define_authenticated_wire_listener!(
    spawn_stomp_listener,
    "stomp-wire",
    medulla_wire_msg,
    stomp_wire,
    STOMP_ADDR_ENV,
    "127.0.0.1:61613",
    "stomp-wire",
    "stomp-wire: enabling the configured authenticated loopback listener",
);
#[cfg(feature = "security")]
async fn spawn_s3_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "s3-api")]
    let state = _state;
    // ── S3-compatible object-storage REST surface (CONCEPT:MEDULLA-KG.ontology.object-put-get-head) ────────
    // Opt-in AND feature-gated, mirroring the obs listener: it starts ONLY when the
    // binary is built `--features s3-api` AND MEDULLA_S3_ADDR is set. With the
    // feature off, or on but unset, this is a no-op. Deploy-configurable
    // (CONCEPT:MEDULLA-OS.config.configurable-listeners): a bare enable token binds the safe localhost default
    // `127.0.0.1:9000` (the MinIO default); non-loopback requires the protected-ingress
    // policy. A hand-rolled S3 REST API over the content-addressed BLOB CAS + the
    // durable KV listing index, with mandatory SigV4 authentication. Startup fails
    // closed unless both access and secret credentials are runtime-injected.
    #[cfg(feature = "s3-api")]
    if let Some(addr) = resolve_listener_addr(
        std::env::var(medulla_wire_msg::s3::S3_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:9000",
    ) {
        medulla_wire_msg::s3::validate_startup_policy(&addr, "")?;
        let s3_state = state.clone();
        let selected_blob = {
            state
                .read()
                .await
                .blob_cursors()
                .map(|cursors| cursors.store.clone())
        };
        info!("s3-api: serving S3-compatible REST surface on {}", addr);
        tokio::spawn(async move {
            if let Err(e) =
                medulla_wire_msg::s3::serve_with_blob_store(&addr, s3_state, selected_blob).await
            {
                tracing::error!(
                    error = %e,
                    "the S3 service on {addr} is NOT running. If a store in s3-index/ or \
                     s3-blob/ of the data directory did not open, stop the engine and run \
                     `medulla-server store-upgrade inspect <data-dir>`"
                );
            }
        });
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn spawn_kvcache_listener(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "kvcache-server")]
    let state = _state;
    // ── Remote KV-cache HTTP surface (CONCEPT:MEDULLA-KG.backend.is-configured-so-co) ─────────────────────
    // Opt-in AND feature-gated, mirroring the s3 listener: it starts ONLY when the
    // binary is built `--features kvcache-server` AND MEDULLA_KVCACHE_ADDR is
    // set. With the feature off, or on but unset, this is a no-op. Exposes the
    // `medulla-kvcache` shared, content-addressed backend (MEDULLA-186) over HTTP so parallel
    // vLLM/LMCache instances SHARE KV blocks by token-hash; a bare enable token binds
    // the safe localhost default `127.0.0.1:9130`. Startup fails closed unless JWT
    // validation or a runtime-injected bearer secret is configured.
    #[cfg(feature = "kvcache-server")]
    if let Some(addr) = resolve_listener_addr(
        std::env::var(medulla_wire_msg::kvcache_http::KVCACHE_ADDR_ENV)
            .ok()
            .as_deref(),
        "127.0.0.1:9130",
    ) {
        let kvcache_state = state.clone();
        info!(
            "kvcache-server: serving shared KV-cache HTTP surface on {}",
            addr
        );
        tokio::spawn(async move {
            if let Err(e) =
                medulla_wire_msg::kvcache_http::serve_with_security(&addr, kvcache_state).await
            {
                tracing::error!("kvcache-server error: {}", e);
            }
        });
    }
    Ok(())
}
#[cfg(feature = "security")]
async fn recover_durable_catalog(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    // Recover the durable catalog first; graph material is paged in on demand.
    // This bounded current path is the only served startup mode.
    let persistence_for_load = { state.read().await.persistence.clone() };
    if let Some(p) = &persistence_for_load {
        let step = medulla_observe::startup().step("catalog_recovery", "");
        match p.load_catalog(state).await {
            Ok(n) => {
                step.ok();
                info!(
                    "durable catalog recovered: {n} graph(s); material pages load on first access"
                )
            }
            Err(error) => {
                step.failed("DURABLE_RECOVERY_FAILED");
                return Err(
                    format!("durable recovery failed; refusing availability: {error}").into(),
                );
            }
        }
        p.register_graph(
            "__commons__",
            "__commons__",
            medulla_protocol_types_result_contract::support_04::GraphType::Commons,
        )
        .await
        .map_err(|error| format!("failed to register the mandatory commons graph: {error}"))?;

        let factory = std::sync::Arc::new(
            medulla_persistence_auxiliary_stores::read_through::BackendReadThroughFactory::new(
                p.clone(),
            ),
        );
        state
            .write()
            .await
            .registry
            .set_read_through_factory(factory);
        let materializer = std::sync::Arc::new(
            medulla_persistence_auxiliary_stores::read_through::BackendGraphMaterializer::new(
                p.clone(),
            ),
        );
        state.write().await.registry.set_materializer(materializer);
        info!("durable read-through and bounded lazy materialization enabled");

        // The time-series startup reconciliation (CONCEPT:MEDULLA-KG.backend.ts-
        // startup-reconcile, L16) no longer runs here: it is crash-window
        // residual closing, not a serving precondition, so it runs as post-bind
        // background maintenance (`medulla_h_admin::boot_maintenance::
        // spawn_post_bind_maintenance`, MEDULLA-DURABLE-KERNEL-R006.4) — running it
        // pre-listener is exactly what stalled the boot for minutes on a
        // legacy store (G9).
    }
    Ok(())
}

#[cfg(feature = "security")]
async fn spawn_reasoning_cascade_and_ann_sweep(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    decay_interval: u64,
    decay_half_life: f64,
    decay_floor: f64,
) {
    // ── Reasoning auto-cascade (W3.6/E16, opt-in) ─────────────────────────────────
    // CDC-triggered, debounced OWL/RL closure re-materialization, ONE graph at a
    // time, ONLY for graphs named in `REASON_ON_WRITE` (config-contract style,
    // never default-on — materializing a closure on every write is real,
    // ontology-size-dependent CPU cost). Unset/empty ⇒ no cascade is installed on
    // the CDC hub and NO background task is spawned at all — the write path is
    // byte-for-byte what it was before this feature existed.
    #[cfg(all(feature = "owl", feature = "streaming"))]
    {
        let cascade = std::sync::Arc::new(
            medulla_server_cdc::reasoning_cascade::ReasoningCascade::from_env(),
        );
        if cascade.is_active() {
            if let Some(hub) = state.read().await.cdc_hub() {
                hub.install_reasoning_cascade(cascade.clone());
            }
            info!(
                "Reasoning cascade (REASON_ON_WRITE) armed: debounce {}ms",
                cascade.debounce_window().as_millis()
            );
            medulla_server_cdc::reasoning_cascade::spawn(state.clone(), cascade);
        }
    }
    // EH-526 standing impact watches (opt-in, `MEDULLA_IMPACT_ON_WRITE`): a
    // committed change to a watched seed recomputes its downstream impact through the
    // ordinary `MineRiskPropagation` writeback path. Unset ⇒ nothing installed/spawned.
    #[cfg(all(feature = "streaming", feature = "mining", feature = "query"))]
    {
        let hub = std::sync::Arc::new(medulla_server_cdc::impact_watch::ImpactWatchHub::from_env());
        if hub.is_active() {
            if let Some(cdc) = state.read().await.cdc_hub() {
                cdc.install_impact_watch(hub.clone());
            }
            info!("Impact watches (MEDULLA_IMPACT_ON_WRITE) armed");
            medulla_server_cdc::impact_watch::spawn(state.clone(), hub);
        }
    }
    // CONCEPT:MEDULLA-KG.storage.incremental-text / .incremental-temporal / .incremental-derived-owl —
    // install the server-layer secondary-index factory so a committed write batch
    // maintains the text / temporal / derived-OWL indexes INCREMENTALLY through the
    // per-graph IndexManager seam (the D3 remainder), instead of drop-and-rebuild. The
    // registry registers the per-graph indexes onto every recovered graph and every
    // future `create_graph`. A build without text/tsdb/owl links none of this.
    #[cfg(any(feature = "text", feature = "tsdb", feature = "owl"))]
    {
        let mut factory = medulla_h_retrieve::secondary_indexes::ServerIndexFactory::new();
        #[cfg(feature = "tsdb")]
        {
            if let Some(series) = state.read().await.tsdb_store.clone() {
                factory = factory.with_series(series);
            }
        }
        #[cfg(feature = "text")]
        {
            let text_dir = state
                .read()
                .await
                .persist_dir
                .clone()
                .map(|d| std::path::Path::new(&d).join("text"));
            factory = factory.with_text_dir(text_dir);
        }
        state
            .write()
            .await
            .registry
            .set_secondary_index_factory(factory.into_arc());
        info!(
            "incremental secondary indexes installed (CONCEPT:MEDULLA-KG.storage.incremental-text \
             / .incremental-temporal / .incremental-derived-owl) — text/temporal/derived-OWL \
             maintained per committed write batch"
        );
    }
    // CONCEPT:MEDULLA-KG.storage.semantic-index-directory — warm the semantic ANN index OFF the request path. The
    // cold-start bug: the FIRST `semantic_search` after a restart triggered a full
    // single-threaded IVF-PQ+OPQ build (SVD over a 1024² matrix + k-means over
    // ~168k vectors) INLINE while holding the per-graph lock — minutes pegged on one
    // core, never finishing within the request timeout, so the graph never self-
    // warmed. Here, after recovery, a background task builds the index for every
    // large graph (or REOPENS the live durable generation with no rebuild) so the
    // first query is served by the index, or by an exact brute-force fallback while
    // it warms — never by an inline build. The built index is activated as a new
    // durable generation so subsequent restarts reopen it in milliseconds.
    // Feature-gated: a non-`ann` build is byte-for-byte unchanged.
    //
    // This is trigger 1 of the three in `medulla_server_graph::semantic_activation`, and it runs
    // that module's `activate_one` rather than its own copy of the body: the boot
    // task, the dispatch write-path tail and the periodic sweep below must reopen,
    // build and activate identically or a graph's index depends on which trigger
    // happened to fire.
    #[cfg(feature = "ann")]
    {
        let warm_state = state.clone();
        let (warm_dir, warm_cluster) = {
            let s = warm_state.read().await;
            (
                s.persist_dir.clone(),
                medulla_server_graph::semantic_activation::cluster_config(&s),
            )
        };
        tokio::spawn(medulla_server_api::request_scope::engine_work(
            "vector index warm-up",
            async move {
                // Snapshot (name, core) under a brief read lock; the heavy build runs
                // OFF the async runtime on a blocking thread.
                let cores: Vec<(String, std::sync::Arc<medulla_graph_core::graph::GraphCore>)> = {
                    let s = warm_state.read().await;
                    s.registry
                        .all_entries()
                        .into_iter()
                        .map(|e| (e.name.clone(), e.core.clone()))
                        .collect()
                };
                let _ = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                    let mut warmed = 0usize;
                    for (name, core) in cores {
                        if medulla_server_graph::semantic_activation::activate_one(
                            &name,
                            &core,
                            warm_dir.as_deref(),
                            &warm_cluster,
                        ) {
                            warmed += 1;
                        }
                    }
                    if warmed > 0 {
                        info!("semantic ANN warm-on-start complete: {warmed} graph(s) ready");
                    }
                })
                .await;
            },
        ));
    }

    // ── Periodic ANN warm re-check sweep (W0.4 mechanism 2, CONCEPT:MEDULLA-KG.storage.semantic-index-directory) ──
    // The boot-time warm task above and the post-write trigger (the dispatch
    // write-path tail) cover graphs warmed at startup and graphs written to
    // through the live request path. Neither runs for a change this node only
    // observes via Raft-replicated apply or a redb-recovery replay (which never
    // pass through the live dispatch tail) — so this backstop re-scans every
    // resident graph on the SAME interval-task cadence as the sweeps above and
    // spawns a warm for any at/above threshold whose index is not ready. O(1)
    // per resident graph and a no-op once nothing needs it; always armed (no env
    // gate needed — unlike cold-offload, index readiness is a baseline
    // correctness/performance concern, not an opt-in memory policy).
    #[cfg(feature = "ann")]
    {
        let sweep_state = state.clone();
        medulla_observe::lifecycle::spawn_until_stopped(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(30));
            ticker.tick().await; // consume the immediate first tick
            loop {
                ticker.tick().await;
                let __loop_tick_started = std::time::Instant::now();
                let n =
                    medulla_server_graph::semantic_activation::sweep_resident_graphs(&sweep_state)
                        .await;
                if n > 0 {
                    tracing::info!(
                        "Semantic ANN warm re-check: spawned {} warm(s) for resident graph(s)",
                        n
                    );
                }
                medulla_kernel::metrics::process().loop_tick(
                    "ann_warm_sweep",
                    __loop_tick_started.elapsed().as_secs_f64(),
                );
            }
        });
    }

    // ── Maintained user-table ANN generations (RF-019) ──
    // The ONLY builder of SQL `hnsw`/`ivfflat` index generations: a query never
    // builds one (it serves the live generation, or a bounded exact scan while none
    // is live). Same interval-task cadence as the graph ANN sweep above; a restart
    // empties every generation and the first pass after a catalog reopens rebuilds it.
    #[cfg(feature = "query")]
    spawn_periodic_sweep(
        30,
        "sql_ann_generation_sweep",
        medulla_server_auth::sql_tables::sweep_ann_generations,
    );

    // Periodic Ebbinghaus decay sweep (CONCEPT:MEDULLA-KG.compute.graph-compute-engine) — opt-in. Confidence on
    // every node/edge decays toward 0 with a configurable half-life; with a
    // non-zero floor, forgotten facts are pruned. Off by default (interval 0).
    if decay_interval > 0 {
        let dk_state = state.clone();
        let interval = decay_interval;
        let half_life = decay_half_life;
        let floor = decay_floor;
        let prune = decay_floor > 0.0;
        medulla_observe::lifecycle::spawn_until_stopped(async move {
            let mut ticker = tokio::time::interval(std::time::Duration::from_secs(interval));
            ticker.tick().await; // consume the immediate first tick
            loop {
                ticker.tick().await;
                let __loop_tick_started = std::time::Instant::now();
                let stats =
                    medulla_kernel::persist::decay_all(&dk_state, half_life, floor, prune).await;
                tracing::info!(
                    "Decay sweep: {} nodes / {} edges decayed, {} nodes / {} edges pruned",
                    stats.nodes_decayed,
                    stats.edges_decayed,
                    stats.nodes_pruned,
                    stats.edges_pruned
                );
                medulla_kernel::metrics::process()
                    .loop_tick("decay_sweep", __loop_tick_started.elapsed().as_secs_f64());
            }
        });
    }
}

#[cfg(feature = "security")]
async fn spawn_memory_and_lifecycle_sweeps(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    host_capacity: medulla_resource::Capacity,
    txn_ttl_secs: u64,
) {
    spawn_memory_sweeps(state, host_capacity).await;
    spawn_lifecycle_sweeps(state, txn_ttl_secs);
}

#[cfg(feature = "security")]
async fn spawn_memory_sweeps(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    host_capacity: medulla_resource::Capacity,
) {
    // ── Per-graph memory cap (CONCEPT:MEDULLA-KG.storage.nonblocking-checkpoint) ─────────
    // The cap is the number of nodes one graph is planned to hold in memory. By default it comes
    // from the effective (cgroup-aware) RAM; an explicit override may only lower it. A graph above
    // it stays in memory whole (MEDULLA-DURABLE-KERNEL-R086.6): the sweep reports it with the metric
    // `medulla_nodes_over_cap` and one warning, and takes no row out.
    let max_nodes_per_graph = server_startup::max_nodes_per_graph(&host_capacity);
    let cap_interval = server_startup::env_or_exit(
        "MEDULLA_MEMCAP_INTERVAL",
        10,
        |value| {
            value
                .parse::<u64>()
                .ok()
                .filter(|interval| (1..=3_600).contains(interval))
        },
        "MEDULLA_MEMCAP_INTERVAL must be between 1 and 3600",
    );
    info!(
        "Memory cap: per-graph max {} nodes, checked every {}s",
        max_nodes_per_graph, cap_interval
    );
    let cap_state = state.clone();
    spawn_periodic_sweep(cap_interval, "memcap_sweep", move || {
        server_startup::memcap_tick(cap_state.clone(), max_nodes_per_graph)
    });

    // ── Per-tenant memory budget enforcer (CONCEPT:MEDULLA-KG.compute.lane-v, Lane V) ─────
    // Tracks an approximate resident-RAM estimate per TENANT (a tenant owns one or more
    // graphs) and takes a tenant's coldest graphs out of memory when it exceeds its byte
    // budget, with a global ceiling + fair per-tenant caps so one hot tenant can't starve
    // others. The default auto-sizes to 40% of the effective system/cgroup memory
    // limit and cannot be disabled. Reuses the durability-
    // gated eviction + hibernation ops, so it never loses data. Periodic — never on the
    // write hot path. Complements the per-GRAPH node cap above (this adds the per-TENANT
    // byte dimension on top).
    #[cfg(feature = "cost")]
    {
        let cost_config = medulla_persistence_auxiliary_stores::cost::CostConfig::from_env()
            .unwrap_or_else(|error| {
                eprintln!("error: {error}");
                std::process::exit(2);
            });
        info!(
            "Memory budget: global ceiling {} bytes, per-tenant {} bytes, swept every {}s \
                 (CONCEPT:MEDULLA-KG.compute.lane-v)",
            cost_config.global_ceiling_bytes,
            cost_config.per_tenant_budget_bytes,
            cost_config.interval_secs
        );
        #[cfg(feature = "sparql")]
        state
            .read()
            .await
            .joined_views
            .keep_within(cost_config.global_ceiling_bytes);
        let budget_state = state.clone();
        spawn_periodic_sweep(cost_config.interval_secs, "budget_enforcer", move || {
            server_startup::budget_tick(budget_state.clone(), cost_config)
        });
    }

    // ── Cold-tenant idle offload sweep (CONCEPT:MEDULLA-KG.backend.r6-feature, R6) ─────────────
    // Periodically hibernate every graph idle longer than a window (its access recency is
    // tracked by `cold_tracker.touch` on the dispatch read/write path), bounding RAM across
    // many tenants. Reuses the engine's existing interval-task cadence (like the budget
    // enforcer above) — NO new daemon. Durability-gated + read-through-safe (KG-2.191), so
    // an offloaded graph is never lost, only evicted; `__commons__` is never offloaded.
    // OFF by default: arm with `MEDULLA_COLD_OFFLOAD_SECS=N` (the idle window in
    // seconds); the sweep then runs every `window` seconds.
    #[cfg(feature = "redb")]
    {
        let window_secs = server_startup::optional_sweep_secs("MEDULLA_COLD_OFFLOAD_SECS");
        if window_secs > 0 {
            let cold_state = state.clone();
            let tracker = {
                use medulla_persistence_auxiliary_stores::cold_offload::ColdTrackerStateExt;
                cold_state.write().await.ensure_cold_tracker()
            };
            let window = std::time::Duration::from_secs(window_secs);
            info!(
                "Cold-tenant offload: hibernate graphs idle > {}s, swept every {}s \
                 (CONCEPT:MEDULLA-KG.backend.r6-feature)",
                window_secs, window_secs
            );
            spawn_periodic_sweep(window_secs, "cold_offload", move || {
                cold_offload_tick(cold_state.clone(), tracker.clone(), window)
            });
        }
    }
}

#[cfg(feature = "redb")]
async fn cold_offload_tick(
    state: std::sync::Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
    tracker: std::sync::Arc<medulla_persistence_auxiliary_stores::cold_offload::ColdTenantTracker>,
    window: std::time::Duration,
) {
    let n = medulla_persistence_auxiliary_stores::cold_offload::offload_cold_tenants(
        &state, &tracker, window,
    )
    .await;
    if n > 0 {
        tracing::info!("Cold-tenant offload: hibernated {} idle graph(s)", n);
    }
}

#[cfg(feature = "security")]
fn spawn_lifecycle_sweeps(state: &Arc<tokio::sync::RwLock<ServerState>>, txn_ttl_secs: u64) {
    // ── Fleet server registry stale-lease reaper (CONCEPT:MEDULLA-KG.sharding.server-registry, W2.5) ──
    // `Method::RegisterServer` writes/renews a `:Server` node with a
    // server-computed `lease_expires_at_ms`. This sweep expires (durably
    // removes, CDC-emitting) any `:Server` node whose lease has lapsed --
    // e.g. a fleet server that crashed and stopped heartbeating. Reuses the
    // engine's existing interval-task cadence (like the sweeps above) — NO
    // new daemon. Always armed (unlike cold-offload's opt-in memory policy,
    // an unreaped dead registration is a correctness/staleness concern, not
    // a resource-usage opt-in) at a short default interval so even the
    // minimum 1s `ttl_secs` lease is reaped promptly.
    let reap_interval = medulla_server::registry_reaper::reap_interval_secs();
    info!(
        "Server registry: reaping expired :Server leases every {}s (CONCEPT:MEDULLA-KG.sharding.server-registry)",
        reap_interval
    );
    let reaper_state = state.clone();
    spawn_periodic_sweep(reap_interval, "server_registry_reap", move || {
        server_startup::registry_reap_tick(reaper_state.clone())
    });

    // ── Attached SQLite watermark capture (MEDULLA-UNIFIED-DATA-PLANE-R015.2.2.2) ──
    // Every `foreign.sqlite.poll_interval_ms` the sweep polls each registered SQLite file
    // source that declares a watermark and commits the changed rows as a governed envelope.
    #[cfg(feature = "federation")]
    {
        let poll_state = state.clone();
        spawn_periodic_sweep_ms(
            medulla_server_api_knob_config::knob_config::knobs().foreign_sqlite_poll_interval_ms,
            "attached_sqlite_poll",
            move || server_startup::attached_poll_tick(poll_state.clone()),
        );
    }

    // ── Commits that nobody saw end (MEDULLA-DURABLE-KERNEL-R034.2) ─────────────────
    // A part that was refused, or a store that did not answer, leaves a commit in one graph and
    // not in another. The sweep finishes it for its caller.
    #[cfg(all(feature = "sparql-http", feature = "redb"))]
    {
        let receipt_state = state.clone();
        spawn_periodic_sweep(
            medulla_server_api_knob_config::knob_config::knobs().receipt_sweep_secs,
            "open_receipts",
            move || medulla_server::open_receipts::tick(receipt_state.clone()),
        );
    }

    // ── Sealed record expiry (EH-558) ─────────────────────────────────────────
    // Retires every sealed record past its class's configured retention through
    // the owning op, `RetireSealedRecord` -- an audited tombstone, never a generic
    // delete. Armed only when `MEDULLA_SEALED_RETENTION` names a policy.
    let sealed_policy = medulla_server::sealed_retention::configured_policy();
    if !sealed_policy.is_empty() {
        let interval = medulla_server::sealed_retention::sweep_interval_secs();
        info!(
            "Sealed records: expiring by retention policy every {}s (EH-558)",
            interval
        );
        let retention_state = state.clone();
        spawn_periodic_sweep(interval, "sealed_record_expiry", move || {
            server_startup::sealed_expiry_tick(retention_state.clone(), sealed_policy.clone())
        });
    }

    // ── Retention cleanup (MEDULLA-DURABLE-KERNEL-R700.3) ──────────────────────────
    // Armed beside the sealed-record sweep, only when `MEDULLA_RETENTION_CLEANUP`
    // holds a valid policy; one bounded step per graph every sweep.
    if medulla_server::retention_cleanup::is_configured() {
        let interval = medulla_server::retention_cleanup::sweep_interval_secs();
        info!("Retention cleanup: sweeping every {}s (R700.3)", interval);
        let cleanup_state = state.clone();
        spawn_periodic_sweep(interval, "retention_cleanup", move || {
            server_startup::retention_cleanup_tick(cleanup_state.clone())
        });
    }

    // ── Paper intake schedule (MEDULLA-REPO-INGEST-R006.6) ───────────────────────────
    // Registered once: inside the System bootstrap request, or now when the engine already
    // holds its System identity. No periodic pass writes it again.
    #[cfg(feature = "jobs")]
    server_startup::install_paper_intake_registration(state);

    // ── Schedules and jobs from before this start (MEDULLA-DURABLE-KERNEL-R862.24) ─────
    #[cfg(feature = "jobs")]
    tokio::spawn(medulla_server_api::request_scope::engine_work(
        "job recovery",
        server_startup::resume_job_workers(state.clone()),
    ));

    // ── Capacity-lease sweep (MEDULLA-PLACEMENT-R786.4) ─────────────────────────────
    // Every `capacity.sweep_secs` seconds expire the leases whose heartbeat deadline passed and
    // grant the queued leases into the slots that freed. A holder that stops renewing loses
    // its slot here instead of leaking it.
    {
        let capacity_state = state.clone();
        spawn_periodic_sweep(
            medulla_server_api_knob_config::knob_config::knobs().capacity_sweep_secs,
            "capacity_sweep",
            move || server_startup::capacity_sweep_tick(capacity_state.clone()),
        );
    }

    // ── Downtime scheduler (MEDULLA-DURABLE-KERNEL-R101.3) ─────────────────────────
    // Every `downtime.tick_secs` seconds, lease and submit the downtime job types
    // that fit the open idle or declared window.
    #[cfg(all(feature = "jobs", feature = "sparql"))]
    {
        let downtime_state = state.clone();
        spawn_periodic_sweep(
            medulla_server_api_knob_config::knob_config::knobs().downtime_tick_secs,
            "downtime_scheduler",
            move || server_startup::downtime_tick(downtime_state.clone()),
        );
    }

    // ── Provenance anchoring (CONCEPT:MEDULLA-KG.sharding.row-level-security) ───────────────────────────────
    // Periodically Merkle-anchor every resident graph's `:ToolCall`/`:RunTrace`
    // provenance-node window into the SAME tamper-evident audit chain the
    // `security` feature already maintains, so a tamper of an anchored node's
    // durable content becomes detectable via `Method::AuditProveInclusion`.
    // Reuses the engine's existing interval-task cadence (like the budget/cold-
    // offload sweeps above) — NO new daemon/thread. OFF by default: arm with
    // `MEDULLA_PROVENANCE_ANCHOR_SECS=N` (the sweep then runs every `N`
    // seconds). Overhead is bounded regardless of `N`: the window-size-dependent
    // work runs off the writer thread, and an unchanged window commits nothing
    // (see `medulla_persistence::provenance_anchor`'s module doc).
    #[cfg(feature = "security")]
    {
        let interval_secs = server_startup::optional_sweep_secs("MEDULLA_PROVENANCE_ANCHOR_SECS");
        if interval_secs > 0 {
            info!(
                "Provenance anchoring: Merkle-anchoring :ToolCall/:RunTrace windows every {}s \
                 (CONCEPT:MEDULLA-KG.sharding.row-level-security)",
                interval_secs
            );
            let anchor_state = state.clone();
            spawn_periodic_sweep(interval_secs, "provenance_anchor", move || {
                server_startup::provenance_anchor_tick(anchor_state.clone())
            });
        }
    }

    // ── Background node-payload scrub (EH-384, CONCEPT:MEDULLA-KG.storage.node-payload-scrub) ──
    // ON by default: one bounded, resumable, read-only pass per shard per tick,
    // so an unreadable node is named between restarts rather than on first read.
    // `MEDULLA_STORAGE_SCRUB_SECS=0` turns it off.
    #[cfg(feature = "redb")]
    {
        let scrub_state = state.clone();
        spawn_periodic_sweep(
            medulla_persistence_ops::storage_scrub::interval_secs(),
            "storage_scrub",
            move || server_startup::storage_scrub_tick(scrub_state.clone()),
        );
    }

    // ── OCC transaction TTL sweep (CONCEPT:MEDULLA-KG.txn.multi-op-occ-acid safety rail) ─────────
    // Auto-roll-back transactions idle past the TTL so an abandoned client never
    // leaks a staged transaction forever. An abandoned txn never committed, so it
    // applied nothing — reclaiming it just frees memory and never touches a graph
    // lock. Sweeps at most every 30s (or sooner for a short TTL).
    let sweep_state = state.clone();
    spawn_periodic_sweep(txn_ttl_secs.clamp(5, 30), "txn_ttl_sweep", move || {
        server_startup::txn_ttl_tick(sweep_state.clone(), txn_ttl_secs)
    });
}

/// Start the in-engine Raft cluster node, when built + configured — the
/// one remaining PRE-listener boot obligation: a configured node MUST be up
/// before serving (writes route through consensus). The materialized-view
/// reload that used to sit in this function (hence the old name) is RAM
/// re-hydration, not a serving precondition, and moved to post-bind
/// background maintenance (`medulla_h_admin::boot_maintenance::
/// spawn_post_bind_maintenance`, MEDULLA-DURABLE-KERNEL-R006.4) — running it here
/// stalled the pre-listener path behind the projection drain for minutes on
/// a large store (G9).
#[cfg(feature = "security")]
async fn start_raft(
    _state: &Arc<tokio::sync::RwLock<ServerState>>,
) -> Result<(), Box<dyn std::error::Error>> {
    #[cfg(feature = "raft")]
    let state = _state;
    // ── In-engine Raft replication (CONCEPT:AU-KG.ingest.source-sync-canonical) — cluster tier ──────
    // Only when built `--features raft` AND configured (MEDULLA_RAFT_NODE_ID
    // + MEDULLA_RAFT_PEERS). When the feature is off, OR on but unconfigured,
    // this block is absent / no-ops and the engine runs single-node exactly as
    // before. Raft replicates the AUTHORITATIVE state, so it requires a persist dir
    // (the redb store) — refuse to start a half-configured cluster loudly.
    #[cfg(feature = "raft")]
    {
        match medulla_raft::raft::config::RaftClusterConfig::from_env() {
            Ok(Some(cluster_cfg)) => {
                let persist_dir = match state.read().await.persist_dir.clone() {
                    Some(d) => d,
                    None => {
                        eprintln!(
                            "error: Raft is configured (MEDULLA_RAFT_NODE_ID) but no \
                             persist dir is set — Raft replicates the authoritative redb store, so \
                             GRAPH_SERVICE_PERSIST_DIR is required."
                        );
                        std::process::exit(2);
                    }
                };
                info!(
                    "Raft cluster mode: node {} of {} peers (CONCEPT:AU-KG.ingest.source-sync-canonical)",
                    cluster_cfg.node_id,
                    cluster_cfg.peers.len()
                );
                // persist_dir is validated above (Raft requires the redb store); the
                // MultiRaft opens its durable log over the SAME backend in ServerState.
                let _ = &persist_dir;
                match medulla_raft::raft::node::start(cluster_cfg, state.clone()).await {
                    Ok(started) => {
                        // `raft::node::start` atomically installed the routing handle
                        // and durable MultiRaft placement authority into ServerState.
                        // Keep the manager alive through the state-owned Arc while the
                        // recovery checks below complete before listeners serve traffic.
                        // Cross-shard 2PC recovery (CONCEPT:MEDULLA-KG.storage.lane-n-increment): resolve any
                        // in-doubt cross-shard txns from the durable prepare/decision
                        // records BEFORE serving — a COMMIT decision re-applies, an
                        // undecided/ABORT clears (presumed-abort). Deterministic from
                        // disk, so this is safe to run unconditionally on every boot.
                        {
                            let backend = state.read().await.persistence.clone();
                            if let Some(backend) = backend {
                                let coord =
                                    medulla_raft_xshard::cross_shard_txn::CrossShardCoordinator::new(
                                        started.multi.clone(),
                                        backend,
                                    );
                                match coord.recover_in_doubt().await {
                                    Ok(0) => {}
                                    Ok(n) => info!(
                                        "Cross-shard 2PC recovery: resolved {n} in-doubt txn(s) (CONCEPT:MEDULLA-KG.storage.lane-n-increment)"
                                    ),
                                    Err(e) => {
                                        eprintln!("error: cross-shard 2PC recovery failed: {e}");
                                        std::process::exit(1);
                                    }
                                }
                            }
                        }
                        info!("Raft node started; writes now route through consensus");
                    }
                    Err(e) => {
                        eprintln!("error: failed to start Raft node: {e}");
                        std::process::exit(1);
                    }
                }
            }
            Ok(None) => {
                info!("Raft feature built but not configured — running single-node");
            }
            Err(e) => {
                eprintln!("error: invalid Raft configuration: {e}");
                std::process::exit(2);
            }
        }
    }

    Ok(())
}

#[cfg(test)]
mod listener_policy_tests {
    use super::{
        prepare_socket_directory, resolve_listener_addr, resolve_socket_path,
        resolve_windows_socket_path,
    };

    #[test]
    fn explicit_socket_resolution_is_pure_on_every_platform() {
        assert_eq!(
            resolve_socket_path(Some("operator-selected.sock".to_string())),
            ("operator-selected.sock".to_string(), None)
        );
    }

    #[test]
    fn windows_default_requests_only_the_local_appdata_parent() {
        let local = std::path::PathBuf::from("operator-local-data");
        let resolved = resolve_windows_socket_path(
            Some(local.clone().into_os_string()),
            Some(std::ffi::OsString::from("operator-temp")),
        );
        let expected_parent = local.join("medulla");
        assert_eq!(
            resolved,
            (
                expected_parent
                    .join("engine.sock")
                    .to_string_lossy()
                    .into_owned(),
                Some(expected_parent),
            )
        );

        let temp =
            resolve_windows_socket_path(None, Some(std::ffi::OsString::from("operator-temp")));
        assert_eq!(temp.1, None);
        assert!(temp.0.ends_with("medulla.sock"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn socket_directory_preparation_is_awaited_and_propagates_io_errors() {
        let root = tempfile::tempdir().expect("create socket-directory fixture root");
        let parent = root.path().join("nested").join("medulla");
        prepare_socket_directory(Some(parent.clone()))
            .await
            .expect("prepare socket directory");
        assert!(parent.is_dir());

        let blocker = root.path().join("not-a-directory");
        std::fs::write(&blocker, b"file").expect("write socket-directory blocker");
        let error = prepare_socket_directory(Some(blocker.join("child")))
            .await
            .expect_err("a file cannot contain the socket directory");
        assert!(error
            .to_string()
            .starts_with("could not create socket directory"));
    }

    #[test]
    fn listener_resolution_stays_loopback_by_default() {
        assert_eq!(
            resolve_listener_addr(Some("on"), "127.0.0.1:9101"),
            Some("127.0.0.1:9101".to_string())
        );
        assert_eq!(
            resolve_listener_addr(Some("5433"), "127.0.0.1:9101"),
            Some("127.0.0.1:5433".to_string())
        );
        assert_eq!(
            resolve_listener_addr(Some("0.0.0.0:9101"), "127.0.0.1:9101"),
            None
        );
    }
}
