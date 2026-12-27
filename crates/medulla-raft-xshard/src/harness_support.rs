//! Shared setup for in-process Raft harnesses.

#[cfg(all(
    any(
        test,
        feature = "harness",
        feature = "compute-dist",
        feature = "test-support"
    ),
    feature = "raft",
    feature = "streaming"
))]
use medulla_server_cdc::cdc::CdcStateExt;
use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use openraft::BasicNode;
use tokio::sync::RwLock;

use medulla_direct_state::direct_state::GroupId;
use medulla_identity_core_types::acl::AgentIdentity;
use medulla_identity_core_types::acl::AgentRole;
use medulla_identity_core_types::acl::RequestContextClaims;
use medulla_isolation::isolation::IsolationLayer;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types::protocol::Request;
use medulla_raft::raft::multi::MultiRaft;
use medulla_raft::raft::{AppCtx, NodeId};
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use medulla_server_auth::auth::compute_verified_envelope_token;
use medulla_server_auth::auth::VerifiedEnvelopeParams;

/// The request policy a harness state serves and its signed requests carry.
///
/// The request verifier reads its policy from the `ServerContext` of the state it serves, built
/// once from a lookup the way the server's composition builds it. A harness state is built from
/// the audience, tenant and policy version [`signed_request`] stamps; the process environment is
/// never read or written, so concurrent harnesses cannot disagree about the policy.
pub mod test_env {
    use medulla_server_api_knob_config::server_context::ServerContext;

    /// The audience the harness's signed requests carry.
    pub const AUDIENCE: &str = "medulla-test";
    /// The tenant the harness's signed requests carry.
    pub const TENANT: &str = "tenant-shared";
    /// The policy version the harness's signed requests carry.
    pub const POLICY_VERSION: &str = "policy-test";

    /// A context whose request policy admits [`TENANT`] under [`AUDIENCE`] and
    /// [`POLICY_VERSION`], with its replay state under `state_dir`.
    pub fn auth_test_context(state_dir: &str) -> ServerContext {
        let lookup = |name: &str| -> Option<String> {
            match name {
                "MEDULLA_AUDIENCE" => Some(AUDIENCE.to_string()),
                "MEDULLA_TENANT" => Some(TENANT.to_string()),
                "MEDULLA_POLICY_VERSION" => Some(POLICY_VERSION.to_string()),
                "MEDULLA_SECURITY_STATE_DIR" => Some(state_dir.to_string()),
                _ => None,
            }
        };
        ServerContext::build(Some(state_dir), &lookup)
    }
}

static NONCE_SEQUENCE: AtomicU64 = AtomicU64::new(1);

/// Build a harness `ServerState` over an already-open persistence backend.
///
/// The production baseline ([`ServerState::new`]) with the harness's own
/// settings: the given persistence, wider admission (64 in flight, 16 per
/// graph) and no CDC hub unless a harness asks for one
/// ([`make_state_with_cdc`]). Starting from the baseline keeps a newly added
/// server field from needing a second hand-written default here.
pub async fn make_state(
    dir: &str,
    backend: Arc<dyn PersistenceBackend>,
    isolation: IsolationLayer,
    auth_secret: &str,
) -> Arc<RwLock<ServerState>> {
    // The harness composes its state the way `main` does, over its own directory.
    // Its request policy is the one `signed_request` stamps (see `harness::test_env`).
    let context = test_env::auth_test_context(dir);
    let mut state = ServerState::new(auth_secret, isolation, Arc::new(context));
    state.persist_dir = Some(dir.to_string());
    state.persistence = Some(backend);
    state.max_in_flight = Arc::new(tokio::sync::Semaphore::new(64));
    state.read_admission = Arc::new(tokio::sync::Semaphore::new(64));
    state.per_graph_inflight_limit = 16;
    #[cfg(feature = "streaming")]
    {
        state.set_cdc_hub(None);
    }
    Arc::new(RwLock::new(state))
}

/// Build the state shape used by tests that exercise the in-memory CDC side effect.
pub async fn make_state_with_cdc(
    dir: &str,
    backend: Arc<dyn PersistenceBackend>,
    isolation: IsolationLayer,
    auth_secret: &str,
) -> Arc<RwLock<ServerState>> {
    let state = make_state(dir, backend, isolation, auth_secret).await;
    #[cfg(feature = "streaming")]
    {
        state
            .write()
            .await
            .set_cdc_hub(Some(Arc::new(medulla_server_cdc::cdc::CdcHub::new())));
    }
    state
}

/// Build the explicit System-role identity used by handler-facing harnesses.
pub fn current_isolation(agent_id: &str) -> IsolationLayer {
    let identity = AgentIdentity {
        agent_id: agent_id.to_owned(),
        role: AgentRole::System,
        teams: Vec::new(),
        roles: Vec::new(),
    };
    let mut isolation = IsolationLayer::new();
    isolation.register_agent(identity);
    isolation
}

/// The three per-harness labels a signed test request is stamped with.
///
/// Bundled because they vary together -- every harness picks one agent and
/// names its nonce and idempotency key after itself --
/// and because eight positional `&str`s at one call site is exactly the shape
/// that silently swaps two of them.
pub struct HarnessLabels<'a> {
    pub agent_id: &'a str,
    pub nonce: &'a str,
    pub idempotency: &'a str,
}

/// Mint a verified request envelope with the harness's test deployment claims.
pub fn signed_request(
    id: u64,
    graph: &str,
    method: Method,
    secret: &str,
    labels: HarnessLabels<'_>,
) -> Request {
    let HarnessLabels {
        agent_id,
        nonce: nonce_label,
        idempotency: idempotency_label,
    } = labels;
    let principal = agent_id.to_owned();
    let context = RequestContextClaims {
        principal: principal.clone(),
        tenant: test_env::TENANT.to_string(),
        audience: test_env::AUDIENCE.to_string(),
        agent_id: principal.clone(),
        scopes: vec!["*".to_string()],
        policy_version: test_env::POLICY_VERSION.to_string(),
        ..Default::default()
    };
    let mut request = Request {
        id,
        graph: graph.to_owned(),
        auth_token: String::new(),
        agent_id: Some(principal),
        method,
        trace_id: None,
    };
    let sequence = NONCE_SEQUENCE.fetch_add(1, Ordering::Relaxed);
    let issued_at = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .expect("the system clock is after the Unix epoch");
    let nonce = format!(
        "{nonce_label}-{}-{id}-{sequence}-{}",
        std::process::id(),
        issued_at.as_nanos()
    );
    let idempotency_key = format!("{idempotency_label}-{id}-{sequence}");
    let token_params = VerifiedEnvelopeParams {
        context: &context,
        timestamp: issued_at.as_secs(),
        nonce: &nonce,
        idempotency_key: &idempotency_key,
    };
    request.auth_token = compute_verified_envelope_token(secret, &request, &token_params);
    request
}

async fn wait_for_leader(multi: &Arc<MultiRaft>, gid: GroupId, node_id: NodeId) {
    let group = multi.group(gid).await.expect("group exists");
    let elected = tokio::time::timeout(Duration::from_secs(15), async {
        loop {
            if group.current_leader().await == Some(node_id) {
                return;
            }
            tokio::time::sleep(Duration::from_millis(120)).await;
        }
    })
    .await;
    if elected.is_err() {
        panic!("group {gid} must elect a leader");
    }
}

/// Start a one-node cluster, create its requested groups, and wait for each leader.
/// [`start_single_node_groups`], but RECOVERING the durable graph image into the
/// serving projection first -- the order a restarting process uses.
///
/// `MedullaStore::open`'s own doc states the contract: "the graph DATA is recovered
/// separately by the M2 `load_all` path BEFORE Raft starts, so on boot the
/// applied pointers and the on-disk graph data agree." A harness that brings the
/// groups up and only then calls `load_all` inverts that, and is not simulating
/// the restart it claims to.
pub async fn start_recovered_single_node_groups(
    dir: &str,
    backend: Arc<dyn PersistenceBackend>,
    isolation: IsolationLayer,
    auth_secret: &str,
    group_ids: &[GroupId],
) -> (Arc<MultiRaft>, Arc<RwLock<ServerState>>) {
    let state = make_state(dir, backend.clone(), isolation, auth_secret).await;
    backend
        .load_all(&state)
        .await
        .expect("recover the durable graph image before Raft starts");
    start_groups_on_state(backend, group_ids, state).await
}

pub async fn start_single_node_groups(
    dir: &str,
    backend: Arc<dyn PersistenceBackend>,
    isolation: IsolationLayer,
    auth_secret: &str,
    group_ids: &[GroupId],
) -> (Arc<MultiRaft>, Arc<RwLock<ServerState>>) {
    let state = make_state(dir, backend.clone(), isolation, auth_secret).await;
    start_groups_on_state(backend, group_ids, state).await
}

/// Bind the harness listener, start `MultiRaft` over `state`, and bring every
/// requested group to a leader. Shared by both starters above, which differ only
/// in whether the durable image is recovered into `state` first.
async fn start_groups_on_state(
    backend: Arc<dyn PersistenceBackend>,
    group_ids: &[GroupId],
    state: Arc<RwLock<ServerState>>,
) -> (Arc<MultiRaft>, Arc<RwLock<ServerState>>) {
    let ctx = AppCtx {
        state: state.clone(),
        router: None,
    };
    let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind harness listener");
    let port = listener
        .local_addr()
        .expect("read harness listener address")
        .port();
    drop(listener);
    let node_id: NodeId = 1;
    let bind_addr = format!("127.0.0.1:{port}");
    let peers: BTreeMap<NodeId, BasicNode> = [(node_id, BasicNode::new(bind_addr.clone()))].into();
    let multi = MultiRaft::start(node_id, bind_addr, backend, ctx)
        .await
        .expect("start multi");

    for &gid in group_ids {
        if gid == medulla_direct_state::direct_state::DEFAULT_GROUP {
            multi.ensure_group(gid).await.unwrap();
        } else {
            multi.create_group(gid, peers.clone(), true).await.unwrap();
        }
    }
    for &gid in group_ids {
        wait_for_leader(&multi, gid, node_id).await;
    }
    (multi, state)
}

/// The ports a cluster listens on. They stand below the range the kernel takes the ports of
/// outgoing connections from: a member that is up dials the ones that are not, and such a
/// connection could otherwise hold the port of the next member.
const LISTENER_PORTS: std::ops::Range<u16> = 20_000..32_000;

/// Pick `n` currently-free localhost ports. `Cluster::start` holds the process-wide
/// startup lock until every selected port is occupied by its real Raft listener,
/// eliminating the parallel in-process allocator race without presenting probe
/// listeners that peers could mistake for Raft endpoints. Test processes beside this one begin
/// at another place of the range.
pub fn free_ports(n: usize) -> Result<Vec<u16>, String> {
    static NEXT: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
    let own = std::process::id() as usize * 16;
    let mut ports = Vec::with_capacity(n);
    for _ in 0..LISTENER_PORTS.len() {
        if ports.len() == n {
            break;
        }
        let at = own + NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let port = LISTENER_PORTS.start + (at % LISTENER_PORTS.len()) as u16;
        if port_is_free(port) {
            ports.push(port);
        }
    }
    if ports.len() == n {
        return Ok(ports);
    }
    Err(format!("unable to find {n} free localhost Raft port(s)"))
}

/// Whether nobody listens on the localhost port.
pub fn port_is_free(port: u16) -> bool {
    std::net::TcpListener::bind(("127.0.0.1", port)).is_ok()
}
