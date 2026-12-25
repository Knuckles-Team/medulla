//! The enrichment behind the real door, without sign-in: a sandbox principal of a named tenant
//! indexes a repository, and the consumer works through the queue of its graph.

use super::*;
use crate::repository_enrichment_worker::sweep_graph_for_test as sweep_policy;
use crate::repository_index::enrich::{follow_on_intent, history_config, FollowOnScope};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_ingestion_types::ingestion_wire::fixtures::{file_version, live_ref};
use medulla_ingestion_types::ingestion_wire::IndexRepositoryScope;
use medulla_protocol_types_result_contract::support_04::GraphType;
use medulla_server_api::batch_compile::{compile_methods, CompileBatch};
use medulla_server_auth::auth::dispatch_test_on_heap;
use medulla_server_blob::blob::BlobStateExt;
use medulla_types_contract::contract::BoundedVec;
use sha2::{Digest, Sha256};

const SOURCE: &str = "def ping():\n    return pong()\n\ndef pong():\n    return ping()\n";

struct Served {
    state: Arc<RwLock<ServerState>>,
    persistence: Arc<dyn PersistenceBackend>,
}

impl Served {
    fn new() -> Self {
        let mut isolation = ServerState::test_isolation("anonymous");
        // Two members of one tenant.
        for member in ["sandbox:p1", "sandbox:p2"] {
            isolation
                .try_register_agent_from_request(AgentIdentity {
                    agent_id: member.into(),
                    role: AgentRole::Agent,
                    teams: Vec::new(),
                    roles: vec!["tenant:sandbox:t1".into()],
                })
                .unwrap();
        }
        let mut state = medulla_server::seams_install::new_state_for_test("", isolation);
        state.local_anonymous = true;
        let directory =
            medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-enrich-served");
        let persistence: Arc<dyn PersistenceBackend> = Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                directory.to_string_lossy().into_owned(),
                64,
            )
            .unwrap(),
        );
        state.persist_dir = Some(directory.to_string_lossy().into_owned());
        state.persistence = Some(Arc::clone(&persistence));
        let blobs = directory.join("blob");
        std::fs::create_dir_all(&blobs).unwrap();
        state.set_blob_cursors(Some(medulla_server_ops::api::ingest::cursors_for_test(
            blobs.to_str().unwrap(),
        )));
        Self {
            state: Arc::new(RwLock::new(state)),
            persistence,
        }
    }

    /// Send `method` as the sandbox principal, or as the owner of the engine.
    async fn send(&self, graph: &str, key: &str, sandbox: bool, method: Method) {
        let mut carrier = serde_json::json!({ "idempotency_key": key });
        if sandbox {
            carrier["sandbox"] =
                serde_json::json!({"principal": "sandbox:p1", "tenant": "sandbox:t1"});
        }
        let request = Request {
            id: 1,
            graph: graph.into(),
            auth_token: format!("anon1.{carrier}"),
            agent_id: None,
            method,
            trace_id: None,
        };
        let response = dispatch_test_on_heap(&self.state, request).await;
        assert_eq!(response.refusal_text(), None, "{key}");
    }

    /// A graph of the tenant of the one who indexes into it.
    async fn create(&self, graph: &str, sandbox: bool) {
        let mut state = self.state.write().await;
        let owner = if sandbox { "sandbox:t1" } else { "local" };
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
        let digest = format!("sha256:{}", hex::encode(Sha256::digest(source.as_bytes())));
        let scope = IndexRepositoryScope {
            repository_id: "repo".into(),
            refs: BoundedVec::new(vec![live_ref("refs/heads/main", 'c')]).unwrap(),
            file_versions: BoundedVec::new(vec![file_version(
                "refs/heads/main",
                "pkg/a.py",
                digest,
            )])
            .unwrap(),
            tombstones: BoundedVec::default(),
            commits: BoundedVec::default(),
            branch: None,
        };
        let files = vec![(
            "pkg/a.py".to_string(),
            serde_bytes::ByteBuf::from(source.as_bytes()),
        )];
        let method = Method::IndexRepository {
            files_msgpack: rmp_serde::to_vec(&files).unwrap(),
            scope: Some(Box::new(scope)),
        };
        self.send(graph, &format!("index-{graph}"), sandbox, method)
            .await;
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

    async fn set_aside(&self, graph: &str, consumer: &str) -> usize {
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
        page.items.as_slice().len()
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
    const POLICY: &str = "repository-enrichment-v1";
    let _env_lock = medulla_kernel::crypto::acquire_test_env_lock().await;
    let digest = "a".repeat(64);
    let policy = [
        ("POLICY_DIGEST", digest.as_str()),
        ("MODEL_DIGEST", digest.as_str()),
        ("BUDGET_UNITS", "10"),
        ("UNIT_COST", "1"),
    ];
    for (name, value) in policy {
        std::env::set_var(format!("MEDULLA_REPOSITORY_ENRICHMENT_{name}"), value);
    }
    let served = Served::new();
    for (graph, sandbox) in [("policy-owner", false), ("policy-sandbox", true)] {
        served.create(graph, sandbox).await;
        // No rung of the parser finds a fact in it, so the policy has a unit to submit.
        served.index_source(graph, sandbox, "# nothing\n").await;
        let source = served.waiting(graph).await;
        assert!(sweep_policy(&served.state, graph).await.unwrap(), "{graph}");
        let read = &served.persistence;
        let envelope = source.index_envelope_id();
        let budget = read
            .read_enrichment_budget_checkpoint(graph, &envelope)
            .await;
        assert_eq!(budget.unwrap().unwrap().next_index, 1, "{graph}");
        assert_eq!(served.set_aside(graph, POLICY).await, 0);
    }

    // Nobody is there any more to act for.
    let graph = "policy-gone";
    served.create(graph, true).await;
    served.index_source(graph, true, "# nothing\n").await;
    let mut state = served.state.write().await;
    state.isolation.unregister_agent("sandbox:p1");
    drop(state);
    let refusal = sweep_policy(&served.state, graph).await.unwrap_err();
    assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    assert_eq!(served.set_aside(graph, POLICY).await, 1);
    assert!(!sweep_policy(&served.state, graph).await.unwrap());
    for (name, _) in policy {
        std::env::remove_var(format!("MEDULLA_REPOSITORY_ENRICHMENT_{name}"));
    }
}
