//! The enrichment behind the real door, without sign-in: a sandbox principal of a named tenant
//! indexes a repository, and the consumer works through the queue of its graph.

use super::*;
use crate::repository_enrichment_worker::sweep_graph_for_test as sweep_policy;
use crate::repository_index::enrich::{follow_on_intent, history_config, FollowOnScope};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_ingestion_types::ingestion_wire::fixtures::{file_version, live_ref};
use medulla_ingestion_types::ingestion_wire::IndexRepositoryScope;
use medulla_method_contract::contract::BoundedVec;
use medulla_mutation_types::mutation_outbox::{
    MutationOutboxOp, OutboxDeadLetterView, OutboxTarget, RewindTarget,
};
use medulla_protocol_contracts::support_04::GraphType;
use medulla_server_api::repository_enrichment::RepositoryEnrichmentPolicy;
use medulla_server_authentication::auth::{build_shared_test_request, dispatch_test_on_heap};
use medulla_server_batch_compile::batch_compile::compile::{compile_methods, CompileBatch};
use medulla_server_blob::blob::BlobStateExt;
use sha2::{Digest, Sha256};

const SOURCE: &str = "def ping():\n    return pong()\n\ndef pong():\n    return ping()\n";

/// The secret of the signed requests.
const SECRET: &str = "enrich-served";

/// No rung of the parser finds a fact in it, so a policy has a unit to submit.
const NO_FACT: &str = "# nothing\n";
/// The consumer of the enrichment under a policy.
const POLICY: &str = "repository-enrichment-v1";

fn index_of(source: &str) -> Method {
    let digest = format!("sha256:{}", hex::encode(Sha256::digest(source.as_bytes())));
    let scope = IndexRepositoryScope {
        repository_id: "repo".into(),
        refs: BoundedVec::new(vec![live_ref("refs/heads/main", 'c')]).unwrap(),
        file_versions: BoundedVec::new(vec![file_version("refs/heads/main", "pkg/a.py", digest)])
            .unwrap(),
        tombstones: BoundedVec::default(),
        commits: BoundedVec::default(),
        branch: None,
    };
    let files = vec![(
        "pkg/a.py".to_string(),
        serde_bytes::ByteBuf::from(source.as_bytes()),
    )];
    Method::IndexRepository {
        files_msgpack: rmp_serde::to_vec(&files).unwrap(),
        scope: Some(Box::new(scope)),
    }
}

/// What this thread writes to the log.
#[derive(Clone, Default)]
struct Log(Arc<std::sync::Mutex<Vec<u8>>>);

impl std::io::Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

impl Log {
    fn listen(&self) -> tracing::subscriber::DefaultGuard {
        // Another test may reach the same line first, on a thread without a subscriber, and the
        // line would then stay off. A second live subscriber makes every line ask all of them.
        static ANCHOR: std::sync::LazyLock<tracing::Dispatch> = std::sync::LazyLock::new(|| {
            tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
        });
        std::sync::LazyLock::force(&ANCHOR);
        let writer = self.clone();
        let subscriber = tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::INFO)
            .with_writer(move || writer.clone())
            .finish();
        let guard = tracing::subscriber::set_default(subscriber);
        tracing::callsite::rebuild_interest_cache();
        guard
    }

    /// The one line that holds `code`.
    fn line_with(&self, code: &str) -> String {
        let text = String::from_utf8(self.0.lock().unwrap().clone()).unwrap();
        let mut lines = text.lines().filter(|line| line.contains(code));
        let line = lines.next().unwrap_or_default().to_string();
        assert!(!line.is_empty() && lines.next().is_none(), "{code}: {text}");
        line
    }
}

struct Served {
    /// The tenant of the sandbox principals.
    tenant: &'static str,
    state: Arc<RwLock<ServerState>>,
    persistence: Arc<dyn PersistenceBackend>,
}

fn opened(directory: &str) -> Arc<dyn PersistenceBackend> {
    let backend = medulla_persistence::redb_backend::RedbBackend::open(directory.into(), 64);
    Arc::new(backend.unwrap())
}

impl Served {
    /// Close the store and open it again, as a restart of the engine does.
    async fn reopen(&mut self) {
        let mut state = self.state.write().await;
        self.persistence.shutdown();
        state.persistence = None;
        self.persistence = opened(state.persist_dir.as_ref().unwrap());
        state.persistence = Some(Arc::clone(&self.persistence));
    }

    fn new() -> Self {
        Self::in_tenant("sandbox:t1")
    }

    fn in_tenant(tenant: &'static str) -> Self {
        let mut isolation =
            ServerState::test_isolation_for(["anonymous", "worker", "operator"].map(Into::into));
        // Two members of one tenant.
        for member in ["sandbox:p1", "sandbox:p2"] {
            isolation
                .try_register_agent_from_request(AgentIdentity {
                    agent_id: member.into(),
                    role: AgentRole::Agent,
                    teams: Vec::new(),
                    roles: vec![format!("tenant:{tenant}")],
                })
                .unwrap();
        }
        let mut state = medulla_server::seams_install::new_state_for_test(SECRET, isolation);
        state.local_anonymous = true;
        let directory =
            medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-enrich-served");
        let path = directory.to_string_lossy().into_owned();
        let persistence = opened(&path);
        state.persist_dir = Some(path);
        state.persistence = Some(Arc::clone(&persistence));
        let blobs = directory.join("blob");
        std::fs::create_dir_all(&blobs).unwrap();
        state.set_blob_cursors(Some(medulla_server_ops::api::ingest::cursors_for_test(
            blobs.to_str().unwrap(),
        )));
        Self {
            tenant,
            state: Arc::new(RwLock::new(state)),
            persistence,
        }
    }

    async fn set_policy(&self) {
        let policy = RepositoryEnrichmentPolicy {
            digest: "a".repeat(64),
            model_digest: "a".repeat(64),
            budget_units: 10,
            max_total_units: 10,
            unit_cost: 1,
        };
        self.state.write().await.repository_enrichment = Ok(Some(policy));
    }

    /// Send `method` as the sandbox principal, or as the owner of the engine.
    async fn send(&self, graph: &str, key: &str, sandbox: bool, method: Method) {
        let mut carrier = serde_json::json!({ "idempotency_key": key });
        if sandbox {
            carrier["sandbox"] =
                serde_json::json!({"principal": "sandbox:p1", "tenant": self.tenant});
        }
        let request = Request {
            id: 1,
            graph: graph.into(),
            auth_token: format!("anon1.{carrier}"),
            agent_id: None,
            method,
            trace_id: None,
        };
        self.answered(request).await;
    }

    async fn answered(&self, request: Request) {
        let response = dispatch_test_on_heap(&self.state, request).await;
        assert_eq!(response.refusal_text(), None);
    }

    /// A graph of the tenant of the one who indexes into it.
    async fn create(&self, graph: &str, sandbox: bool) {
        let mut state = self.state.write().await;
        let owner = if sandbox { self.tenant } else { "local" };
        let kind = GraphType::Tenant;
        state
            .registry
            .create_graph(graph, kind, Some(owner.into()))
            .unwrap();
    }

    async fn index(&self, graph: &str, sandbox: bool) {
        self.index_source(graph, sandbox, SOURCE).await;
    }

    async fn index_source(&self, graph: &str, sandbox: bool, source: &str) {
        let key = format!("index-{graph}");
        self.send(graph, &key, sandbox, index_of(source)).await;
    }

    /// Send a signed request of the engine's own tenant.
    async fn signed(&self, agent: &str, graph: &str, id: u64, method: Method) {
        let request = build_shared_test_request(SECRET, id, graph, agent, method);
        self.answered(request).await;
    }

    /// An operator delivers the first item that was set aside once more.
    async fn rewind(&self, graph: &str, id: u64) {
        let refused = self.dead_letters(graph, CONSUMER).await;
        let op = MutationOutboxOp::Rewind {
            target: OutboxTarget::Graph {
                graph: graph.into(),
            },
            consumer: CONSUMER.into(),
            to: RewindTarget::At {
                position: refused[0].position.clone(),
            },
        };
        let method = Method::MutationOutbox { op };
        self.signed("operator", graph, id, method).await;
    }

    /// Ask for sign-in from now on.
    async fn sign_in(&self) {
        self.state.write().await.local_anonymous = false;
    }

    async fn unregister(&self, agent: &str) {
        self.state.write().await.isolation.unregister_agent(agent);
    }

    /// The first waiting item of `graph`, which stays waiting.
    async fn waiting(&self, graph: &str) -> FollowOn {
        let fname = medulla_kernel::persist::sanitize(graph);
        self.persistence
            .subscribe_mutation_outbox(&fname, CONSUMER, TOPIC)
            .await
            .unwrap();
        let now = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let mut budget = medulla_transaction::OutboxClaimBudget::new(1, LEASE_MS, now).unwrap();
        let claimed = self
            .persistence
            .claim_mutation_outbox(&fname, CONSUMER, &mut budget)
            .await
            .unwrap();
        let lease = &claimed.claims[0];
        let item = decode_follow_on(&lease.record.intent).unwrap();
        self.persistence
            .release_mutation_outbox(&fname, lease)
            .await
            .unwrap();
        item
    }

    /// Run the consumer on `graph` until it finds nothing more.
    async fn drain(&self, graph: &str) {
        let history = history_config(|_| None).unwrap();
        for _ in 0..8 {
            if !sweep_graph(&self.state, graph, 30_000, history)
                .await
                .unwrap()
            {
                return;
            }
        }
        panic!("the queue of {graph} does not end");
    }

    async fn enriched(&self, graph: &str, item: &FollowOn) -> bool {
        let state = self.state.read().await;
        state
            .registry
            .get(graph)
            .unwrap()
            .core
            .has_node(&item.run_id())
    }

    /// The units of the indexed source that the policy submitted.
    async fn submitted(&self, graph: &str) -> u32 {
        let source = self.waiting(graph).await.index_envelope_id();
        let read = &self.persistence;
        let budget = read.read_enrichment_budget_checkpoint(graph, &source).await;
        budget.unwrap().unwrap().next_index
    }

    async fn set_aside(&self, graph: &str, consumer: &str) -> usize {
        self.dead_letters(graph, consumer).await.len()
    }

    async fn dead_letters(&self, graph: &str, consumer: &str) -> Vec<OutboxDeadLetterView> {
        let view = medulla_transaction::OutboxView::DeadLetters {
            consumer: consumer.into(),
            after: None,
            limit: 16,
        };
        let fname = medulla_kernel::persist::sanitize(graph);
        let answer = self
            .persistence
            .read_mutation_outbox_view(&fname, view)
            .await
            .unwrap();
        let medulla_transaction::OutboxViewAnswer::DeadLetters(page) = answer else {
            panic!("dead letters were asked")
        };
        page.items.as_slice().to_vec()
    }

    /// Store a work item that came with a commit of its own, past the door that refuses one.
    async fn plant(&self, graph: &str, item: &FollowOn, originator: &str) {
        let scope = FollowOnScope {
            graph: graph.into(),
            ..item.scope.clone()
        };
        let mut intent = follow_on_intent(&item.index_envelope_id(), scope, originator).unwrap();
        let fname = medulla_kernel::persist::sanitize(graph);
        let read = self.persistence.read_mutation_graph_version(&fname).await;
        let version = read.unwrap().unwrap_or(0);
        let mut batch = compile_methods(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: "planted",
                request_id: 1,
                attempt_nonce: None,
                principal: Some("sandbox:p2"),
                tenant: "sandbox:t1",
                graph,
                placement_epoch: 0,
                idempotency_key: "planted",
                expected_graph_version: Some(version),
                fencing_token: None,
                created_at_ms: 1,
                default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                authoritative_state: None,
            },
            vec![Method::RemoveNode {
                node_id: "none".into(),
            }],
        )
        .unwrap();
        intent.headers = batch.outbox[0].headers.clone();
        batch.outbox.push(intent);
        let schema = batch.envelope.operation().unwrap().method_schema_digest;
        batch.reseal_envelope(schema).unwrap();
        self.persistence
            .commit_mutation_batch(&fname, &batch, None, 1)
            .await
            .unwrap();
    }
}

/// An index is enriched as the principal who committed it: the owner of the engine, or a sandbox
/// principal in its named tenant.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn without_sign_in_an_index_is_enriched_as_the_one_who_committed_it() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    for (graph, sandbox, principal) in [
        ("code-owner", false, "anonymous"),
        ("code-sandbox", true, "sandbox:p1"),
    ] {
        served.create(graph, sandbox).await;
        served.index(graph, sandbox).await;
        let item = served.waiting(graph).await;
        assert_eq!(item.originator, principal);
        assert!(!served.enriched(graph, &item).await);
        served.drain(graph).await;
        assert!(served.enriched(graph, &item).await, "{graph}");
        assert_eq!(served.set_aside(graph, CONSUMER).await, 0);
    }
}

/// A work item that did not come with the index it names is set aside, whoever it names, and the
/// item behind it runs.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn a_foreign_work_item_is_set_aside_and_the_next_one_runs() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    // The same content in another graph names the same index.
    served.create("code-first", true).await;
    served.index("code-first", true).await;
    let item = served.waiting("code-first").await;
    for originator in ["anonymous", "sandbox:p1", "sandbox:p2"] {
        let graph = format!("code-{}", originator.replace(':', "-"));
        served.create(&graph, true).await;
        served.plant(&graph, &item, originator).await;
        // Its index is not there: nothing brings it later.
        served.drain(&graph).await;
        assert_eq!(served.set_aside(&graph, CONSUMER).await, 1, "{originator}");
        assert!(!served.enriched(&graph, &item).await);
    }

    served.create("code-second", true).await;
    served.plant("code-second", &item, "sandbox:p2").await;
    served.index("code-second", true).await;
    served.drain("code-second").await;
    assert_eq!(served.set_aside("code-second", CONSUMER).await, 1);
    assert!(served.enriched("code-second", &item).await);
}

/// The enrichment under a policy is submitted for the principal who committed the index too, and
/// a source of a principal who is gone is set aside.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn without_sign_in_a_policy_enriches_for_the_one_who_committed_the_index() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    served.set_policy().await;
    for (graph, sandbox) in [("policy-owner", false), ("policy-sandbox", true)] {
        served.create(graph, sandbox).await;
        served.index_source(graph, sandbox, NO_FACT).await;
        assert!(sweep_policy(&served.state, graph).await.unwrap(), "{graph}");
        assert_eq!(served.submitted(graph).await, 1, "{graph}");
        assert_eq!(served.set_aside(graph, POLICY).await, 0);
    }

    // Nobody is there any more to act for.
    let graph = "policy-gone";
    served.create(graph, true).await;
    served.index_source(graph, true, NO_FACT).await;
    served.unregister("sandbox:p1").await;
    assert!(sweep_policy(&served.state, graph).await.unwrap());
    assert_eq!(served.submitted(graph).await, 0);
    assert_eq!(served.set_aside(graph, POLICY).await, 1);
    // The other consumer refuses it as well, and nobody brings the person back.
    served.drain(graph).await;
    assert_eq!(served.set_aside(graph, CONSUMER).await, 1);
    let state = served.state.read().await;
    let registered = state.isolation.registered_agent_ids();
    assert!(!registered.contains(&"sandbox:p1".to_string()));
    drop(state);
    assert!(!sweep_policy(&served.state, graph).await.unwrap());
}

/// With sign-in the service submits for the tenant of the engine alone, and an index whose person
/// has lost the right to its graph is set aside.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn with_sign_in_only_the_tenant_of_the_engine_is_enriched() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    // The tenant of the engine is "tenant-shared"; this one differs in its case only.
    let served = Served::in_tenant("Tenant-Shared");
    served.set_policy().await;
    served.create("other-tenant", true).await;
    served.index_source("other-tenant", true, NO_FACT).await;
    served.sign_in().await;
    let log = Log::default();
    let listening = log.listen();
    assert!(sweep_policy(&served.state, "other-tenant").await.unwrap());
    drop(listening);
    let line = log.line_with("REPOSITORY_ENRICHMENT_TENANT_NOT_SERVED");
    assert!(
        line.contains("INFO") && line.contains("other-tenant"),
        "{line}"
    );
    assert_eq!(served.submitted("other-tenant").await, 0);
    assert_eq!(served.set_aside("other-tenant", POLICY).await, 1);

    served.create("own-tenant", false).await;
    served
        .signed("worker", "own-tenant", 1, index_of(NO_FACT))
        .await;
    let item = served.waiting("own-tenant").await;
    assert_eq!(item.originator, "worker");
    assert!(sweep_policy(&served.state, "own-tenant").await.unwrap());
    assert_eq!(served.submitted("own-tenant").await, 1);
    served.drain("own-tenant").await;
    assert!(served.enriched("own-tenant", &item).await);
    assert_eq!(served.set_aside("own-tenant", POLICY).await, 0);
    assert_eq!(served.set_aside("own-tenant", CONSUMER).await, 0);

    served.create("right-lost", false).await;
    served
        .signed("worker", "right-lost", 2, index_of(NO_FACT))
        .await;
    let item = served.waiting("right-lost").await;
    served.unregister("worker").await;
    served.drain("right-lost").await;
    assert!(!served.enriched("right-lost", &item).await);
    assert_eq!(served.set_aside("right-lost", CONSUMER).await, 1);

    // Delivered again without the right, it is set aside again.
    served.rewind("right-lost", 3).await;
    assert_eq!(served.set_aside("right-lost", CONSUMER).await, 0);
    served.drain("right-lost").await;
    assert!(!served.enriched("right-lost", &item).await);
    assert_eq!(served.set_aside("right-lost", CONSUMER).await, 1);

    // The person has the right again.
    let mut state = served.state.write().await;
    state.isolation.register_agent(AgentIdentity {
        agent_id: "worker".into(),
        role: AgentRole::System,
        teams: Vec::new(),
        roles: Vec::new(),
    });
    drop(state);
    served.rewind("right-lost", 4).await;
    served.drain("right-lost").await;
    assert!(served.enriched("right-lost", &item).await);
    assert_eq!(served.set_aside("right-lost", CONSUMER).await, 0);
}

/// Every attempt on `graph` fails while its registry is away.
async fn without_graphs(served: &Served) -> medulla_core::registry::GraphRegistry {
    let empty = medulla_core::registry::GraphRegistry::new();
    std::mem::replace(&mut served.state.write().await.registry, empty)
}

/// A fault that passes costs no enrichment: the pauses grow, so that a minute of failures uses
/// only some of the attempts. A restart in the middle begins with short pauses again and loses
/// nothing.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn a_fault_of_a_minute_costs_no_enrichment() {
    let mut served = Served::new();
    let graph = "passing";
    served.create(graph, true).await;
    served.index(graph, true).await;
    let item = served.waiting(graph).await;
    let history = history_config(|_| None).unwrap();
    let mut sweeps = Sweeps::new("REPOSITORY_ENRICH_SWEEP_FAILED");
    let begin = std::time::Instant::now();
    let registry = without_graphs(&served).await;
    let mut attempts = [0; 2];
    // The worker looks at the graph every half second.
    for tick in 0..=120 {
        let restarted = tick >= 60;
        if tick == 60 {
            served.reopen().await;
            sweeps = Sweeps::new("REPOSITORY_ENRICH_SWEEP_FAILED");
        }
        let visit = || {
            attempts[usize::from(restarted)] += 1;
            sweep_graph(&served.state, graph, 30_000, history)
        };
        let now = begin + IDLE * tick;
        assert!(!sweeps.attempt(graph, now, visit).await);
    }
    // At 0, 0.5, 1.5, 3.5, 7.5 and 15.5 seconds, and so again after the restart.
    assert_eq!(attempts, [6, 6]);
    assert_eq!(served.set_aside(graph, CONSUMER).await, 0);

    served.state.write().await.registry = registry;
    let later = begin + Duration::from_secs(121);
    let visit = || sweep_graph(&served.state, graph, 30_000, history);
    assert!(sweeps.attempt(graph, later, visit).await);
    assert!(served.enriched(graph, &item).await);
}

/// An item whose attempts are used up is counted and named in the log.
// spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
#[tokio::test(flavor = "multi_thread")]
async fn an_item_without_attempts_left_is_counted_and_named() {
    let served = Served::new();
    let graph = "exhausted";
    served.create(graph, true).await;
    served.index(graph, true).await;
    served
        .persistence
        .subscribe_mutation_outbox(graph, CONSUMER, TOPIC)
        .await
        .unwrap();
    let history = history_config(|_| None).unwrap();
    let registry = without_graphs(&served).await;
    let log = Log::default();
    let listening = log.listen();
    for attempt in 0..16 {
        let refusal = sweep_graph(&served.state, graph, 30_000, history).await;
        assert!(refusal.is_err(), "{attempt}");
        assert_eq!(served.set_aside(graph, CONSUMER).await, 0, "{attempt}");
    }
    let swept = sweep_graph(&served.state, graph, 30_000, history).await;
    assert!(swept.unwrap());
    drop(listening);
    let refused = served.dead_letters(graph, CONSUMER).await;
    assert_eq!(refused.len(), 1);
    let line = log.line_with("REPOSITORY_ENRICHMENT_EXHAUSTED");
    assert!(line.contains(graph) && line.contains(&refused[0].position.batch_id));
    let metrics = medulla_kernel::metrics::process().render();
    let counted = metrics
        .lines()
        .find(|line| line.contains("dead_lettered_total") && line.contains("exhausted"));
    assert!(
        counted.is_some_and(|line| line.contains(CONSUMER)),
        "{metrics}"
    );
    served.state.write().await.registry = registry;
}

/// Rows of an index that are removed before the enrichment ran do not hold up the queue.
// spec: MEDULLA-REPO-INGEST-R600.3
#[tokio::test(flavor = "multi_thread")]
async fn an_index_that_lost_rows_is_enriched_from_what_is_left() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    for (graph, left) in [("code-one-gone", 1), ("code-all-gone", 0)] {
        served.create(graph, true).await;
        served.index(graph, true).await;
        let item = served.waiting(graph).await;
        let core = {
            let state = served.state.read().await;
            Arc::clone(&state.registry.get(graph).unwrap().core)
        };
        let symbols = core.get_nodes_by_label("SYMBOL", 100);
        assert!(symbols.len() >= 2, "{graph}: {}", symbols.len());
        for (at, (node_id, _)) in symbols.into_iter().skip(left).enumerate() {
            let key = format!("remove-{graph}-{at}");
            let remove = Method::RemoveNode { node_id };
            served.send(graph, &key, true, remove).await;
        }
        served.drain(graph).await;
        assert!(served.enriched(graph, &item).await, "{graph}");
        assert_eq!(served.set_aside(graph, CONSUMER).await, 0, "{graph}");
        assert!(core.get_nodes_by_label("CodeFeature", 10).is_empty());
    }
}
