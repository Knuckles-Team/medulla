// Each integration-test crate compiles this shared fixture module independently
// and intentionally uses only the helpers needed by that target.
#![allow(dead_code)]

use std::sync::Arc;

use medulla_core::registry::GraphRegistry;
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

#[cfg(feature = "redb")]
use medulla_persistence::redb_backend::RedbBackend;

/// The `medulla-server` binary of this build. `cargo test` names it at compile time;
/// `cargo check` and `clippy` may not, so the fallback is the layout cargo produces.
pub fn server_bin() -> std::path::PathBuf {
    if let Some(path) = option_env!("CARGO_BIN_EXE_medulla-server") {
        return path.into();
    }
    let exe = std::env::current_exe().unwrap_or_default();
    exe.parent()
        .and_then(std::path::Path::parent)
        .unwrap_or_else(|| std::path::Path::new("."))
        .join("medulla-server")
}

/// A command for [`server_bin`] that inherits no setting of the test process. The two paths
/// it keeps are infrastructure, not configuration: a server linked against a prebuilt shared
/// library finds it through the loader path cargo hands this test.
pub fn isolated_server_command() -> std::process::Command {
    let mut command = std::process::Command::new(server_bin());
    command.env_clear();
    for name in ["PATH", "LD_LIBRARY_PATH"] {
        command.envs(std::env::var_os(name).map(|path| (name, path)));
    }
    command
}

pub type SharedPersistence = Arc<dyn PersistenceBackend>;
pub type SharedState = Arc<RwLock<ServerState>>;

/// Open the standard redb-backed integration-test persistence tier.
///
/// Keeping the policy and queue capacity here makes durable fixtures use one
/// contract while preserving the backend's original error for callers that
/// need to retry an in-process reopen after shutdown.
#[cfg(feature = "redb")]
pub fn open_redb_backend(dir: String) -> Result<SharedPersistence, String> {
    Ok(Arc::new(RedbBackend::open_with_crypto(
        dir,
        8192,
        &medulla_kernel::crypto::test_at_rest_config(),
    )?))
}

/// [`open_redb_backend`] with an explicit shard count: the test passes the count it wants
/// instead of setting a shard-count variable in the process environment.
#[cfg(feature = "redb")]
pub fn open_redb_backend_sharded(dir: String, shards: usize) -> Result<SharedPersistence, String> {
    Ok(Arc::new(RedbBackend::open_with_shards_and_crypto(
        dir,
        8192,
        shards,
        &medulla_kernel::crypto::test_at_rest_config(),
    )?))
}

/// Reopen a durable redb directory IN-PROCESS after proving this process holds
/// no other reference to the handle being replaced.
///
/// `previous` is the handle being replaced. It is shut down, then this waits —
/// bounded — until it is the LAST reference and drops it. `shutdown()` stops the
/// writer thread but does NOT close the underlying redb `Database`: that happens
/// only when the last owning value drops, and redb keeps its advisory per-file
/// lock until then. So a clone still held anywhere — most often a
/// `ServerState::persistence` the caller has not cleared — keeps the lock and the
/// reopen fails with "Database already open. Cannot acquire lock."
///
/// Callers must therefore clear `state.persistence` (and any other clone they
/// own) BEFORE calling this, and hand the last one over here.
///
/// This is deliberately NOT [`reopen_with_bounded_retry`]: retrying the OPEN can
/// only mask a release that was going to happen anyway. Against a genuinely
/// leaked handle it turns a lifetime bug into a storage error 2s later, which is
/// exactly how `commit_retry_after_ack_loss_reconciles_across_resident_graphs`
/// and `native_lifecycle_reopen_refuses_stale_begin_and_stage_success` failed:
/// both reopened while `state.persistence` still held the old backend. Waiting on
/// the REFERENCE COUNT, and naming the count when it never reaches one, reports
/// the leak instead of the symptom — the same discipline
/// `src/raft/harness/fixture.rs::release_sole_reference` already applies to the
/// Raft harness backends.
#[cfg(feature = "redb")]
pub async fn reopen_after_sole_reference<T, F, E>(
    previous: SharedPersistence,
    mut open: F,
    panic_label: &str,
) -> T
where
    F: FnMut() -> Result<T, E>,
    E: std::fmt::Debug,
{
    previous.shutdown();
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while Arc::strong_count(&previous) > 1 {
        if std::time::Instant::now() >= deadline {
            panic!(
                "{panic_label}: {} other reference(s) to the durable backend were still \
                 alive after 10s, so its redb file lock is still held -- clear every \
                 clone (ServerState::persistence included) before reopening",
                Arc::strong_count(&previous) - 1
            );
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    drop(previous);
    match open() {
        Ok(value) => value,
        Err(error) => panic!("{panic_label}: {error:?}"),
    }
}

/// Repeatedly invoke an in-process redb reopen until its prior file lock clears.
///
/// The opener remains caller-owned so each fixture keeps its exact policy,
/// capacity, and return type. There are at most 100 retries after the initial
/// attempt, with one 20ms wait between attempts; the caller supplies the panic
/// label so the existing failure message remains fixture-specific.
#[cfg(feature = "redb")]
pub async fn reopen_with_bounded_retry<T, F, E>(mut open: F, panic_label: &str) -> T
where
    F: FnMut() -> Result<T, E>,
    E: std::fmt::Debug,
{
    for remaining_attempts in (0..=100).rev() {
        match open() {
            Ok(value) => return value,
            Err(error) if remaining_attempts > 0 => {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                let _ = error;
            }
            Err(error) => panic!("{panic_label}: {error:?}"),
        }
    }
    unreachable!("bounded retry loop must return or panic")
}

/// Installs the process-wide rustls crypto provider the `reqwest` test client needs (the
/// workspace builds it with `rustls-no-provider`, so no provider is bundled). Another installer
/// winning the race is fine: any installed provider serves.
#[allow(dead_code)]
pub fn install_tls_provider_once() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// A tempdir-backed durable store keyed through `medulla_kernel::crypto::test_at_rest_config()`
/// (the transaction-recovery seal fails closed without a key). `label` names the fixture; the
/// key is injected into the store, never placed in the process environment.
pub fn durable_persistence(label: &str) -> Option<SharedPersistence> {
    let _ = label;
    super::common::tempdir_persistence().1
}

pub async fn ephemeral_listener_addr() -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap().to_string();
    drop(listener);
    addr
}

/// Poll a freshly spawned wire listener until it accepts a connection, retaining
/// the bounded retry used by the individual protocol round-trip tests without
/// duplicating their listener-readiness loop.
pub async fn wait_for_listener_ready(addr: &str) {
    for _ in 0..50 {
        match tokio::net::TcpStream::connect(addr).await {
            Ok(_) => break,
            Err(_) => tokio::time::sleep(std::time::Duration::from_millis(20)).await,
        }
    }
}

/// The workers a served listener runs on, with the stack the engine gives its own.
#[cfg(feature = "pgwire")]
pub fn engine_runtime() -> &'static tokio::runtime::Runtime {
    static ENGINE: std::sync::OnceLock<tokio::runtime::Runtime> = std::sync::OnceLock::new();
    ENGINE.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(4)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .enable_all()
            .build()
            .expect("the engine workers start")
    })
}

#[cfg(feature = "pgwire")]
pub async fn spawn_pgwire_listener(
    state: SharedState,
    mode: medulla_wire::pgwire::PgWireAuthMode,
) -> String {
    let addr_s = ephemeral_listener_addr().await;
    let serve_addr = addr_s.clone();
    engine_runtime().spawn(async move {
        let _ = medulla_wire::pgwire::serve_with_auth(&serve_addr, state, mode).await;
    });
    wait_for_listener_ready(&addr_s).await;
    addr_s
}

#[cfg(feature = "pgwire")]
pub async fn connect_pgwire(
    addr: &str,
    secret: &str,
    user: &str,
    dbname: &str,
) -> Result<tokio_postgres::Client, tokio_postgres::Error> {
    let password = medulla_wire::pgwire::derive_pg_password(secret, user);
    connect_pgwire_with_password(addr, &password, user, dbname).await
}

#[cfg(feature = "pgwire")]
pub async fn connect_pgwire_with_password(
    addr: &str,
    password: &str,
    user: &str,
    dbname: &str,
) -> Result<tokio_postgres::Client, tokio_postgres::Error> {
    let port = addr.rsplit(':').next().unwrap();
    let conn_str =
        format!("host=127.0.0.1 port={port} user={user} password={password} dbname={dbname}");
    let (client, connection) = tokio_postgres::connect(&conn_str, tokio_postgres::NoTls).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok(client)
}

/// Connect as a projection session: the startup `options` carry `-c medulla.mapping=<id@revision>`
/// (MEDULLA-UNIFIED-DATA-PLANE-R026.4.1).
#[cfg(feature = "pgwire")]
pub async fn connect_pgwire_with_mapping(
    addr: &str,
    password: &str,
    user: &str,
    dbname: &str,
    mapping: &str,
) -> Result<tokio_postgres::Client, tokio_postgres::Error> {
    let port = addr.rsplit(':').next().unwrap();
    let conn_str = format!(
        "host=127.0.0.1 port={port} user={user} password={password} dbname={dbname} \
         options='-c medulla.mapping={mapping}'"
    );
    let (client, connection) = tokio_postgres::connect(&conn_str, tokio_postgres::NoTls).await?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    Ok(client)
}

#[cfg(feature = "pgwire")]
pub fn simple_ids(msgs: Vec<tokio_postgres::SimpleQueryMessage>) -> Vec<String> {
    msgs.into_iter()
        .filter_map(|m| match m {
            tokio_postgres::SimpleQueryMessage::Row(r) => Some(r.get(0).unwrap().to_string()),
            _ => None,
        })
        .collect()
}

/// Provision the request-context policy for every server state this module builds,
/// through the single shared once-only configuration in `common::configure_authority`
/// (one tenant for every thread; the signed claims use the same values).
///
/// EH-376: it used to be set only as a side effect of `sql_test_persist_dir`, so a test
/// that built its state from its own directory (pgwire's two durability tests) passed
/// only when a sibling had called that helper first in the same process, and failed
/// alone (nextest, or a filtered `cargo test`) with "secure request context requires
/// MEDULLA_AUDIENCE". The state constructors now provision it, so no test
/// depends on another having run.
pub fn provision_request_context_policy() {
    super::common::configure_authority();
}

fn make_state(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> ServerState {
    provision_request_context_policy();
    let mut state =
        medulla_server::seams_install::new_state_for_test(auth_secret.to_owned(), isolation);
    state.persist_dir = persist_dir;
    state.persistence = persistence;
    state
}

pub fn state_with_registry(
    auth_secret: &str,
    isolation: IsolationLayer,
    registry: GraphRegistry,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    provision_request_context_policy();
    let mut state =
        medulla_server::seams_install::new_state_for_test(auth_secret.to_owned(), isolation);
    state.registry = registry;
    state.persist_dir = persist_dir;
    state.persistence = persistence;
    Arc::new(RwLock::new(state))
}

pub fn state_with(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    state_with_registry(
        auth_secret,
        isolation,
        GraphRegistry::new(),
        persist_dir,
        persistence,
    )
}

/// A fresh redb backend at `persist_dir` and a server state serving from it:
/// the opening move of every durable restart test.
#[cfg(feature = "redb")]
pub fn redb_state_at(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: &str,
) -> (SharedPersistence, SharedState) {
    let backend = open_redb_backend(persist_dir.to_string()).unwrap();
    let state = state_with(
        auth_secret,
        isolation,
        Some(persist_dir.to_string()),
        Some(backend.clone()),
    );
    (backend, state)
}

/// [`redb_state_at`] over a store of exactly `shards` shards.
#[cfg(feature = "redb")]
pub fn redb_state_at_sharded(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: &str,
    shards: usize,
) -> (SharedPersistence, SharedState) {
    let backend = open_redb_backend_sharded(persist_dir.to_string(), shards).unwrap();
    let state = state_with(
        auth_secret,
        isolation,
        Some(persist_dir.to_string()),
        Some(backend.clone()),
    );
    (backend, state)
}

pub fn durable_state(auth_secret: &str, isolation: IsolationLayer) -> SharedState {
    let (persist_dir, persistence) = super::common::tempdir_persistence();
    state_with(auth_secret, isolation, persist_dir, persistence)
}

/// A durable state over a store opened WITHOUT an encryption key — the posture the
/// fail-closed transaction seal pins: a backend that carries no key has no
/// transaction-recovery cipher, so the durable commit refuses. [`durable_state`]
/// is keyed through `test_at_rest_config()` (R076.1: the key is injected, never
/// placed in the environment), so its store always carries the cipher; a test that
/// pins the keyless refusal builds its state here instead. The store is created
/// empty and never reopened under a key, so no encryption canary is crossed.
#[cfg(feature = "redb")]
pub fn unkeyed_durable_state(auth_secret: &str, isolation: IsolationLayer) -> SharedState {
    let dir = fresh_dir("medulla-unkeyed-durable");
    let dir_s = dir.to_string_lossy().into_owned();
    let backend: SharedPersistence = std::sync::Arc::new(
        medulla_persistence::redb_backend::RedbBackend::open(dir_s.clone(), 4096)
            .expect("open unkeyed redb backend"),
    );
    state_with(auth_secret, isolation, Some(dir_s), Some(backend))
}

/// The `redb`-off fallback: no durable gateway exists, so the state carries no
/// persistence at all — the same keyless posture [`durable_state`] yields there.
#[cfg(not(feature = "redb"))]
pub fn unkeyed_durable_state(auth_secret: &str, isolation: IsolationLayer) -> SharedState {
    state_with(auth_secret, isolation, None, None)
}

/// A restarted engine on `persist_dir` in read-through mode
/// (MEDULLA-DURABLE-KERNEL-R086.8): the catalog is recovered and the durable
/// read-through attached the way `src/main.rs` does at boot, and nothing is
/// loaded into RAM, so an evicted node is served only by its durable lookup.
/// Differs from [`durable_state`], which offers `load_all` recovery only.
#[cfg(feature = "redb")]
pub async fn durable_state_read_through(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: &str,
) -> SharedState {
    let backend = open_redb_backend(persist_dir.to_string()).expect("open durable backend");
    let state = state_with(
        auth_secret,
        isolation,
        Some(persist_dir.to_string()),
        Some(backend.clone()),
    );
    backend
        .load_catalog(&state)
        .await
        .expect("recover the durable catalog");
    install_read_through(&state, backend).await;
    state
}

/// A read-through-only restart (MEDULLA-DURABLE-KERNEL-R086.8): the durable catalog is recovered and
/// every miss reads through `backend`, but no materializer pages a graph's rows into RAM, so a
/// reopened graph holds only what a read asked for.
#[cfg(feature = "redb")]
pub async fn durable_state_read_through_only(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: &str,
) -> SharedState {
    let backend = open_redb_backend(persist_dir.to_string()).expect("open durable backend");
    let state = state_with(
        auth_secret,
        isolation,
        Some(persist_dir.to_string()),
        Some(backend.clone()),
    );
    backend
        .load_catalog(&state)
        .await
        .expect("recover the durable catalog");
    let factory = Arc::new(
        medulla_persistence_auxiliary_stores::read_through::BackendReadThroughFactory::new(
            backend.clone(),
        ),
    );
    state
        .write()
        .await
        .registry
        .set_read_through_factory(factory);
    state
}

/// Lazy startup for a reopened `state`: the registry reads a cold graph's durable material back
/// through `backend`, as the engine installs it when lazy startup is on. Without the materializer
/// a reopened graph is resident but empty of label-indexed rows.
#[cfg(feature = "redb")]
pub async fn install_read_through(state: &SharedState, backend: SharedPersistence) {
    let factory = Arc::new(
        medulla_persistence_auxiliary_stores::read_through::BackendReadThroughFactory::new(
            backend.clone(),
        ),
    );
    let mut guard = state.write().await;
    guard.registry.set_materializer(Arc::new(
        medulla_persistence_auxiliary_stores::read_through::BackendGraphMaterializer::new(backend),
    ));
    guard.registry.set_read_through_factory(factory);
}

#[cfg(feature = "tsdb")]
pub fn state_with_tsdb(
    auth_secret: &str,
    isolation: IsolationLayer,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
    tsdb_store: Option<Arc<medulla_tsdb::store::SeriesStore>>,
) -> SharedState {
    let mut state = make_state(auth_secret, isolation, persist_dir, persistence);
    state.tsdb_store = tsdb_store;
    Arc::new(RwLock::new(state))
}

#[cfg(feature = "tsdb")]
pub fn temporary_series(label: &str) -> Arc<medulla_tsdb::store::SeriesStore> {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);
    let path = std::env::temp_dir().join(format!(
        "medulla-{label}-series-{}-{}.redb",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    Arc::new(
        medulla_tsdb::store::SeriesStore::open(
            &path,
            medulla_kernel::store_authority::process_verifier(),
            medulla_kernel::store_authority::process_authority().principal(),
            &medulla_kernel::store_authority::process_authority().proof(),
        )
        .expect("open temporary series store"),
    )
}

pub fn request(auth_secret: &str, id: u64, graph: &str, method: Method) -> Request {
    super::common::signed_request(auth_secret, id, graph, method)
}

pub fn commons_request(auth_secret: &str, id: u64, method: Method) -> Request {
    request(auth_secret, id, "__commons__", method)
}

pub fn fresh_dir(prefix: &str) -> std::path::PathBuf {
    // Two tests of one binary can start in the same clock tick; the sequence keeps each
    // test's redb startup directory (and its lock) its own.
    static SEQ: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = SEQ.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!(
        "{prefix}-{}-{seq}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

pub fn sql_test_persist_dir(label: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(1);
    provision_request_context_policy();
    std::env::temp_dir()
        .join(format!(
            "medulla-{label}-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ))
        .to_string_lossy()
        .into_owned()
}

#[cfg(feature = "security")]
pub fn wire_isolation(users: &[&str]) -> IsolationLayer {
    wire_isolation_with_role(users, medulla_identity_core_types::acl::AgentRole::Agent)
}

/// The wire fixture's isolation with every user registered under `role`. A `System`
/// caller is not subject to row-level security, which the unscoped plan views require.
#[cfg(feature = "security")]
pub fn wire_isolation_with_role(
    users: &[&str],
    role: medulla_identity_core_types::acl::AgentRole,
) -> IsolationLayer {
    use medulla_identity_core_types::acl::AgentIdentity;
    use {
        medulla_identity_core_types::acl::Grant, medulla_identity_core_types::acl::GrantEffect,
        medulla_identity_core_types::acl::RbacAction,
        medulla_identity_core_types::acl::ResourceSelector, medulla_identity_core_types::acl::Role,
    };

    let mut isolation = IsolationLayer::new();
    isolation.add_role(Role::new("commons-user"));
    for action in [RbacAction::Read, RbacAction::Write] {
        isolation.add_grant(Grant {
            role: "commons-user".to_string(),
            resource: ResourceSelector::Graph("__commons__".to_string()),
            action,
            effect: GrantEffect::Allow,
        });
    }
    for user in users {
        isolation.register_agent(AgentIdentity {
            agent_id: (*user).to_string(),
            role: role.clone(),
            teams: Vec::new(),
            roles: vec!["commons-user".to_string()],
        });
    }
    isolation
}

#[cfg(not(feature = "security"))]
pub fn wire_isolation(_users: &[&str]) -> IsolationLayer {
    IsolationLayer::new()
}

pub fn seeded_wire_state(
    auth_secret: &str,
    user: &str,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    let state = make_state(
        auth_secret,
        wire_isolation(&[user]),
        persist_dir,
        persistence,
    );
    seed_wire_nodes(&state.registry, user);
    #[cfg(feature = "tsdb")]
    let state = {
        let mut state = state;
        state.tsdb_store = Some(temporary_series("wire"));
        state
    };
    Arc::new(RwLock::new(state))
}

/// Like [`seeded_wire_state`], with a second login, `admin`, registered as a `System` caller.
/// `user` stays an ordinary agent, so a test can show a statement refused to `user` and served
/// to `admin`.
#[cfg(feature = "security")]
pub fn seeded_wire_state_with_admin(
    auth_secret: &str,
    user: &str,
    admin: &str,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let mut isolation = wire_isolation(&[user]);
    isolation.register_agent(AgentIdentity {
        agent_id: admin.to_string(),
        role: AgentRole::System,
        teams: Vec::new(),
        roles: vec!["commons-user".to_string()],
    });
    let state = make_state(auth_secret, isolation, persist_dir, persistence);
    seed_wire_nodes(&state.registry, user);
    #[cfg(feature = "tsdb")]
    let state = {
        let mut state = state;
        state.tsdb_store = Some(temporary_series("wire"));
        state
    };
    Arc::new(RwLock::new(state))
}

/// Like [`seeded_wire_state`], with `user` registered as a `System` caller.
#[cfg(feature = "security")]
pub fn seeded_system_wire_state(
    auth_secret: &str,
    user: &str,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    let mut state = make_state(
        auth_secret,
        wire_isolation_with_role(&[user], medulla_identity_core_types::acl::AgentRole::System),
        persist_dir,
        persistence,
    );
    seed_wire_nodes(&state.registry, user);
    #[cfg(feature = "tsdb")]
    {
        state.tsdb_store = Some(temporary_series("wire"));
    }
    Arc::new(RwLock::new(state))
}

#[cfg(not(feature = "security"))]
pub fn seeded_system_wire_state(
    auth_secret: &str,
    user: &str,
    persist_dir: Option<String>,
    persistence: Option<SharedPersistence>,
) -> SharedState {
    seeded_wire_state(auth_secret, user, persist_dir, persistence)
}

fn wire_nodes(user: &str) -> Vec<(String, Vec<u8>)> {
    [("n1", "Agent", 1i64), ("n2", "Agent", 2), ("n3", "Tool", 3)]
        .into_iter()
        .map(|(id, ty, rank)| {
            let properties = serde_json::json!({
                "type": ty,
                "rank": rank,
                "_visibility": "public",
                "_owner": user,
            });
            let blob = rmp_serde::to_vec_named(&properties).expect("encode seeded node");
            (id.to_string(), blob)
        })
        .collect()
}

pub fn seed_wire_nodes(registry: &GraphRegistry, user: &str) {
    let core = registry.get("__commons__").unwrap().core.clone();
    for (id, blob) in wire_nodes(user) {
        core.add_node(id, blob);
    }
}

/// Store the rows of [`seed_wire_nodes`], which are in memory only, as `user` stores them: a
/// vector is committed for a node of the durable store only.
pub async fn store_wire_nodes(state: &SharedState, auth_secret: &str, user: &str) {
    for (request, (node_id, properties_msgpack)) in (9_000..).zip(wire_nodes(user)) {
        let add = Method::AddNode {
            node_id,
            properties_msgpack,
        };
        let request =
            super::common::signed_request_as(auth_secret, request, "__commons__", user, add);
        let stored = dispatch(state, request).await;
        assert!(stored.error.is_none(), "{:?}", stored.refusal_text());
    }
}

/// Store the row `node_id` of `graph` as it is given, past every rule for a caller: a row that an
/// earlier version of the engine wrote.
#[cfg(feature = "redb")]
pub async fn store_row(state: &SharedState, graph: &str, node_id: &str, blob: Vec<u8>) {
    use medulla_server_mutation::mutation_batch::{
        commit_internal_graph_methods_with_nonce, CommitOrigin, CommitScope,
        InternalGraphCommitRequest,
    };
    static ROW: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let request_id = ROW.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let (core, persistence) = {
        let state = state.read().await;
        let core = state.registry.get(graph).expect("graph").core.clone();
        (core, state.persistence.clone())
    };
    commit_internal_graph_methods_with_nonce(InternalGraphCommitRequest::new(
        persistence.as_ref(),
        &core,
        CommitOrigin {
            request_id,
            principal: Some("an-earlier-version"),
        },
        CommitScope {
            tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
            graph,
        },
        &format!("test-row:{node_id}:{request_id}"),
        vec![Method::AddNode {
            node_id: node_id.to_string(),
            properties_msgpack: blob,
        }],
        &ResultPayload::Bool(true),
    ))
    .await
    .expect("the row commits durably");
}

/// The submission of the work item `id`, which the caller of [`super::common::signed_request`]
/// sends to `graph`: only the operations on work items write one.
pub fn submit_work_item(graph: &str, id: &str, max_attempts: u64) -> Method {
    use medulla_result_types::epistemic_operations::{
        RequestContext, RequestContextAuthenticationMethod, RequestContextSchemaVersion,
    };
    use medulla_work_types_orchestration::native_control::{
        NativeControlSchemaVersion, SubmitWorkItemRequest,
    };
    let context = RequestContext {
        schema_version: RequestContextSchemaVersion::V2,
        request_id: format!("submit-{id}"),
        subject_id: super::common::TEST_AGENT.to_string(),
        tenant_id: super::common::TEST_TENANT.to_string(),
        agent_id: super::common::TEST_AGENT.to_string(),
        scopes: vec!["*".to_string()],
        audience: "medulla-integration-tests".to_string(),
        authentication_method: RequestContextAuthenticationMethod::WorkloadIdentity,
        policy_version: "integration-test-policy-v1".to_string(),
        graph: graph.to_string(),
        placement_epoch: Some(0),
        trace_id: format!("submit-{id}"),
        issued_at_ms: 1_000,
        expires_at_ms: 61_000,
    };
    Method::SubmitWorkItem {
        request: Box::new(SubmitWorkItemRequest {
            conversation: None,
            run_id: None,
            child_input: None,
            workflow: None,
            submitter: None,
            schema_version: NativeControlSchemaVersion::V1,
            context,
            work_item_id: Some(id.to_string()),
            idempotency_key: format!("submit-{id}"),
            command_digest: "a".repeat(64),
            kind: "authenticated-replay-test".to_string(),
            priority: 0,
            depends_on: Vec::new(),
            input_ref: format!("input:{id}"),
            policy_digest: "b".repeat(64),
            catalog_digest: "c".repeat(64),
            model_digest: "d".repeat(64),
            max_attempts,
            deadline_unix: None,
            metadata: Default::default(),
            provenance_refs: Vec::new(),
            max_tenant_in_flight: 64,
        }),
    }
}

pub async fn dispatch(
    state: &SharedState,
    request: Request,
) -> medulla_protocol_types_result_contract::support_04::Response {
    Box::pin(medulla_server_router::dispatch::request_boundary::dispatch(
        state, request,
    ))
    .await
}

pub async fn begin_txn(
    state: &SharedState,
    auth_secret: &str,
    id: u64,
    isolation: Option<String>,
) -> String {
    let response = dispatch(
        state,
        commons_request(
            auth_secret,
            id,
            Method::BeginTxn {
                graph: None,
                isolation,
            },
        ),
    )
    .await;
    match response.result {
        Some(ResultPayload::String(txn_id)) => txn_id,
        other => panic!("BeginTxn failed: {:?} / {other:?}", response.error),
    }
}

pub async fn assert_ok(state: &SharedState, auth_secret: &str, id: u64, method: Method) {
    let response = dispatch(state, commons_request(auth_secret, id, method)).await;
    assert!(
        response.error.is_none(),
        "op {id} failed: {:?}",
        response.error
    );
}

pub fn unified_ids(response: &Response) -> Vec<String> {
    medulla_server::decode_unified_ids(response)
}

/// The row ids of a `Method::Uql` response (EH-434).
#[cfg(feature = "query")]
pub fn uql_ids(response: &Response) -> Vec<String> {
    medulla_server::decode_uql_ids(response)
}

/// A parameterless UQL statement.
#[cfg(feature = "query")]
pub fn uql(text: &str) -> Method {
    Method::Uql {
        text: text.into(),
        params: Default::default(),
        prepare: false,
        foreign_executions: Default::default(),
        budget: None,
    }
}

#[cfg(feature = "query")]
pub async fn unified_query(
    state: &SharedState,
    auth_secret: &str,
    id: u64,
    plan: medulla_query_types::wire::Plan,
) -> medulla_protocol_types_result_contract::support_04::Response {
    dispatch(
        state,
        commons_request(
            auth_secret,
            id,
            medulla_protocol_types::protocol::Method::UnifiedQuery {
                plan,
                foreign_execution: None,

                foreign_executions: Default::default(),
                code_map: None,
                retrieval: None,
                latency_class: Default::default(),
                spec_report: None,
            },
        ),
    )
    .await
}

/// Add nodes whose single indexed property has a caller-selected key, retaining the
/// served write path and request sequencing used by differential index tests.
pub async fn add_nodes_with_property(
    state: &SharedState,
    auth_secret: &str,
    nodes: &[(&str, &str)],
    node_type: &str,
    property_value: &str,
) -> Vec<(String, Response)> {
    let mut responses = Vec::with_capacity(nodes.len());
    for (index, (id, key)) in nodes.iter().enumerate() {
        let response = dispatch(
            state,
            commons_request(
                auth_secret,
                index as u64 + 1,
                Method::AddNode {
                    node_id: (*id).to_string(),
                    properties_msgpack: json_bytes(serde_json::json!({
                        "type": node_type,
                        (*key): property_value,
                    })),
                },
            ),
        )
        .await;
        responses.push(((*id).to_string(), response));
    }
    responses
}

pub fn edge_rows(response: &Response) -> Vec<(String, String, Vec<u8>)> {
    assert!(response.error.is_none(), "GetEdges: {:?}", response.error);
    match &response.result {
        Some(ResultPayload::EdgeList(rows)) => rows.clone(),
        other => panic!("expected EdgeList, got {other:?}"),
    }
}

pub fn edge_page_rows(response: &Response) -> Vec<(String, String, u32, Vec<u8>)> {
    assert!(
        response.error.is_none(),
        "GetEdgesPage: {:?}",
        response.error
    );
    match &response.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
        other => panic!("expected Raw, got {other:?}"),
    }
}

pub fn json_bytes(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).expect("encode JSON test value")
}

pub fn raw_rows(
    response: &medulla_protocol_types_result_contract::support_04::Response,
) -> Vec<(String, Option<f32>)> {
    assert!(
        response.error.is_none(),
        "dispatch error: {:?}",
        response.error
    );
    match &response.result {
        // A row is `[id, score]`, or `[id, score, {texts, values}]` when its source attached
        // field values: decode the row type and keep the id and score.
        Some(medulla_protocol_types_result_contract::support_04::ResultPayload::Raw(bytes)) => {
            rmp_serde::from_slice::<Vec<medulla_types::unified_row::UnifiedRow>>(bytes)
                .expect("row decode")
                .into_iter()
                .map(|row| (row.id, row.score))
                .collect()
        }
        other => panic!("expected Raw result, got {other:?}"),
    }
}

pub fn edge_properties(tag: &str) -> Vec<u8> {
    json_bytes(serde_json::json!({"tag": tag}))
}

/// Run `test` on the engine's runtime shape (driver thread and Tokio workers
/// at `ENGINE_WORKER_STACK_BYTES`), exactly as production serves a request,
/// and propagate its failure.
pub fn on_engine<F: std::future::Future<Output = ()> + 'static>(test: fn() -> F) {
    let driver = medulla_server::spawn_engine_driver(move || {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .enable_all()
            .build()
            .expect("build engine runtime")
            .block_on(test());
    })
    .expect("spawn engine driver");
    medulla_server::join_engine_driver(driver).expect("engine test body failed");
}

/// Dispatch `method` against `graph` and require that it succeeds.
pub async fn call_ok(
    state: &SharedState,
    auth_secret: &str,
    id: u64,
    graph: &str,
    method: Method,
) -> Response {
    let response = dispatch(state, request(auth_secret, id, graph, method)).await;
    assert!(
        response.error.is_none(),
        "request {id} failed: {:?}",
        response.error
    );
    response
}

/// A fresh durable engine directory with `graph` created in it.
#[cfg(feature = "redb")]
pub async fn durable_graph_state(
    auth_secret: &str,
    encryption_key: &str,
    prefix: &str,
    isolation: IsolationLayer,
    graph: &str,
) -> (std::path::PathBuf, SharedPersistence, SharedState) {
    let _ = encryption_key;
    let dir = fresh_dir(prefix);
    let dir_s = dir.to_string_lossy().to_string();
    let (backend, state) = redb_state_at(auth_secret, isolation, &dir_s);
    call_ok(
        &state,
        auth_secret,
        1,
        graph,
        Method::CreateGraph {
            graph_name: graph.to_string(),
            graph_type: medulla_protocol_types_result_contract::support_04::GraphType::Global,
        },
    )
    .await;
    (dir, backend, state)
}
