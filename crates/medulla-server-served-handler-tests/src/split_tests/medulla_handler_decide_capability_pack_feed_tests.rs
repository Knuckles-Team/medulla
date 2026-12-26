//! MEDULLA-DECISION-ENGINE-R172.12.3: an applied connector-pack projection
//! upserts the pack's surface records into the resident capability index.
//!
//! The proof needs the pack import and projection of `medulla-handler-admin` and the
//! capability feed of `medulla-handler-decide`, which are sibling handler crates, so
//! it is hosted here where both are linked. Every pack request goes through the
//! real signed dispatch; the projection worker and the feed are swept exactly
//! as their spawned loops sweep them.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

use medulla_catalog_types::connector_pack::{
    ConnectorPackBindRequest, ConnectorPackImportRequest, ConnectorPackIndex, ConnectorPackOp,
    McpCatalogSnapshotBinding, PackAnnotations, PackArchiveRef, PackEntry, PackEntryKind,
    PackHeadRef, PackImportReceipt, PackImportResult, PackProducer, PackSection,
    CONNECTOR_PACK_SCHEMA_VERSION,
};
use medulla_handler_decide::decide::capability_feed::sweep;
use medulla_handler_decide_ladder::decide::stat_designation::shared_capability_index;
use medulla_handler_decide_policy::decide::stat_generation_cycle::Reembedder;
use medulla_method_contract::contract::{BoundedVec, Digest256, OpaqueId, ResourceId, TenantId};
use medulla_protocol_contracts::support_04::{GraphType, Response, ResultPayload};
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_server_authentication::auth::{
    dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller,
};
use medulla_server_blob::blob::BlobStateExt;
use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

const SECRET: &str = "pack-feed-served-fixture-secret"; // sanitizer:ignore
/// The fixed tenant the served test auth policy expects.
pub(super) const TENANT: &str = "tenant-shared";
/// A tenant that imported nothing.
const OTHER_TENANT: &str = "tenant-other";
/// The System-role agent the harness isolation registers.
const ADMIN: &str = "pack-feed-served-admin";
pub(super) const COMMONS: &str = "__commons__";
pub(super) const CONNECTOR: &str = "r172-12-3";
const ORDER: &str = "https://example.org/Order";
const SHIP: &str = "https://example.org/Ship";
const DIM: usize = 3;

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// `alpha` texts on the first axis, everything else on the second.
struct AxisEmbedder;

impl Reembedder for AxisEmbedder {
    fn embed(&self, texts: &[String]) -> Result<Vec<Vec<f32>>, String> {
        Ok(texts
            .iter()
            .map(|text| {
                if text.contains("alpha") {
                    vec![1.0, 0.0, 0.0]
                } else {
                    vec![0.0, 1.0, 0.0]
                }
            })
            .collect())
    }
}

pub(super) struct Served {
    pub(super) _dir: tempfile::TempDir,
    pub(super) state: Arc<RwLock<ServerState>>,
}

impl Served {
    pub(super) fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut state = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_pack_admin_isolation(ADMIN),
        );
        state.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let blob_dir = dir.path().join("blob");
        std::fs::create_dir_all(&blob_dir).unwrap();
        state.set_blob_cursors(Some(medulla_server_ops::api::ingest::cursors_for_test(
            blob_dir.to_str().unwrap(),
        )));
        let graphs = dir.path().join("graphs");
        std::fs::create_dir_all(&graphs).unwrap();
        state.persistence = Some(Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                graphs.to_string_lossy().into_owned(),
                64,
            )
            .expect("open the served graph backend"),
        ));
        Self {
            _dir: dir,
            state: Arc::new(RwLock::new(state)),
        }
    }

    /// Declare the commons graph's active embedding generation, the space the
    /// feed embeds under.
    pub(super) async fn declare_generation(&self) -> String {
        let mut guard = self.state.write().await;
        if guard.registry.get(COMMONS).is_none() {
            guard
                .registry
                .create_graph(COMMONS, GraphType::Team, None)
                .unwrap();
        }
        let space = medulla_index_types::embedding::EmbeddingSpaceRef::pinned(
            "m", "1", "sha256:w", "sha256:p", DIM, false,
        )
        .unwrap();
        let digest = space.digest.clone();
        guard
            .registry
            .get(COMMONS)
            .unwrap()
            .core
            .semantic_store
            .write()
            .declare_space(space)
            .unwrap();
        digest
    }

    async fn call(&self, key: &str, method: Method) -> Response {
        let id = next_id();
        let request = scoped_test_request_on(
            SECRET,
            id,
            COMMONS,
            method,
            ScopedTestCaller {
                principal: ADMIN,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("pack-feed-nonce-{id}"),
                idempotency_key: key,
            },
        );
        dispatch_test_on_heap(&self.state, request).await
    }

    async fn pack(&self, key: &str, op: ConnectorPackOp) -> Response {
        self.call(key, Method::ConnectorPack { op: Box::new(op) })
            .await
    }

    async fn upload(&self, archive: &[u8]) -> String {
        let tag = format!("{}:{}", hex::encode(Sha256::digest(archive)), next_id());
        let cursor: u64 = ok(
            "BlobBegin",
            self.call(
                &format!("upload:{tag}:begin"),
                Method::BlobBegin {
                    chunk_size: 1 << 20,
                },
            )
            .await,
        );
        let chunk: serde_json::Value = ok(
            "BlobChunkPut",
            self.call(
                &format!("upload:{tag}:chunk"),
                Method::BlobChunkPut {
                    cursor,
                    data: archive.to_vec(),
                },
            )
            .await,
        );
        drop(chunk);
        ok(
            "BlobCommit",
            self.call(
                &format!("upload:{tag}:commit"),
                Method::BlobCommit { cursor },
            )
            .await,
        )
    }

    pub(super) async fn bind(&self) {
        let key = format!("bind:{CONNECTOR}");
        let _: serde_json::Value = ok(
            "Bind",
            self.pack(
                &key,
                ConnectorPackOp::Bind {
                    request: ConnectorPackBindRequest {
                        context: context(&key),
                        connector: ResourceId::new(CONNECTOR).unwrap(),
                        importer: ADMIN.to_string(),
                    },
                },
            )
            .await,
        );
    }

    /// Upload and import `pack` as the first head of the connector.
    pub(super) async fn import(&self, pack: (ConnectorPackIndex, Vec<u8>)) -> PackImportReceipt {
        self.import_over(pack, None).await
    }

    /// Upload and import `pack` over `expected_head`, the head the caller last saw.
    pub(super) async fn import_over(
        &self,
        pack: (ConnectorPackIndex, Vec<u8>),
        expected_head: Option<PackHeadRef>,
    ) -> PackImportReceipt {
        let (mut index, archive) = pack;
        index.archive.blob_digest = self.upload(&archive).await;
        let key = format!(
            "connector-pack:{CONNECTOR}:import:{digest}:{head}",
            digest = index.pack_digest,
            head = expected_head
                .as_ref()
                .map_or(0, |head| head.binding_revision)
        );
        let response = self
            .pack(
                &key,
                ConnectorPackOp::Import {
                    request: Box::new(ConnectorPackImportRequest {
                        context: context(&key),
                        index,
                        expected_head,
                        allow_mass_withdrawal: true,
                    }),
                },
            )
            .await;
        match ok("Import", response) {
            PackImportResult::Imported { receipt } => *receipt,
            other => panic!("import did not land: {other:?}"),
        }
    }

    /// Run the projection worker until its outbox is drained.
    async fn project(&self) {
        let subscribed = AtomicBool::new(false);
        while medulla_handler_admin::connector_pack_projection::worker::sweep(
            &self.state,
            &subscribed,
        )
        .await
        .unwrap()
        {}
    }

    /// Run the capability feed over `tenant`'s outbox until it is drained.
    async fn feed(&self, tenant: &str) {
        let embedder: Arc<dyn Reembedder> = Arc::new(AxisEmbedder);
        let subscribed = AtomicBool::new(false);
        while sweep(&self.state, tenant, &embedder, &subscribed)
            .await
            .unwrap()
        {}
    }
}

fn ok<T: DeserializeOwned>(label: &str, response: Response) -> T {
    assert!(
        response.error.is_none(),
        "{label} was refused: {response:?}"
    );
    let value = match response.result {
        Some(ResultPayload::Raw(bytes)) => {
            return rmp_serde::from_slice(&bytes)
                .unwrap_or_else(|error| panic!("{label} result does not decode: {error}"));
        }
        Some(ResultPayload::Count(count)) => serde_json::json!(count),
        Some(ResultPayload::String(text)) => serde_json::json!(text),
        Some(ResultPayload::Bool(flag)) => serde_json::json!(flag),
        Some(ResultPayload::Json(value)) => value,
        other => panic!("{label} answered an unexpected payload shape: {other:?}"),
    };
    serde_json::from_value(value)
        .unwrap_or_else(|error| panic!("{label} result does not decode: {error}"))
}

/// A request-body context shell; the engine re-binds every field of it.
fn context(key: &str) -> medulla_agent_types::agent_library::AgentLibraryMutationContext {
    medulla_agent_types::agent_library::AgentLibraryMutationContext {
        request_id: 1,
        principal: "bound-by-engine".to_string(),
        caller_principal: "bound-by-engine".to_string(),
        attempt_nonce: medulla_method_contract::contract::Nonce::from_bytes([0; 32]),
        tenant_id: TENANT.to_string(),
        actor_scope: "bound-by-engine".to_string(),
        purpose_id: "bound-by-engine".to_string(),
        policy_revision: "bound-by-engine".to_string(),
        policy_digest: format!("sha256:{}", "0".repeat(64)),
        policy_decision_id: "bound-by-engine".to_string(),
        idempotency_key: key.to_string(),
        expected_revision: None,
        trace_id: None,
        created_at_ms: 1,
    }
}

fn section(archive: &mut Vec<u8>, bytes: &[u8]) -> PackSection {
    let section = PackSection {
        offset: archive.len() as u64,
        length: bytes.len() as u64,
        sha256: Digest256::from_bytes(Sha256::digest(bytes).into()),
        chunks: Vec::new(),
    };
    archive.extend_from_slice(bytes);
    section
}

fn entry(
    archive: &mut Vec<u8>,
    kind: PackEntryKind,
    uri: String,
    name: &str,
    media_type: &str,
    body: &[u8],
    schema: Option<&[u8]>,
) -> PackEntry {
    PackEntry {
        kind,
        uri,
        name: name.to_string(),
        media_type: media_type.to_string(),
        body: section(archive, body),
        input_schema: schema.map(|schema| section(archive, schema)),
        output_schema: None,
        annotations: PackAnnotations {
            read_only_hint: (kind == PackEntryKind::Tool).then_some(true),
            ..PackAnnotations::default()
        },
        references: BoundedVec::new(Vec::new()).unwrap(),
    }
}

/// A pack of two tools and the ontology that declares what they act on: `a`
/// operates on `Order`, `b` executes a method of class `Ship`.
fn build_pack() -> (ConnectorPackIndex, Vec<u8>) {
    build_pack_with(&[("a", None), ("b", None)])
}

/// The same pack with the tools `(name, schema_tokens)`; the ontology links
/// only the tools `a` and `b` that are present.
pub(super) fn build_pack_with(tools: &[(&str, Option<u32>)]) -> (ConnectorPackIndex, Vec<u8>) {
    let mut archive = Vec::new();
    let server_body =
        format!(r#"{{"contract_version":"1","instructions":"Test.","name":"{CONNECTOR}"}}"#);
    let server = entry(
        &mut archive,
        PackEntryKind::McpServer,
        format!("mcp-server://{CONNECTOR}"),
        CONNECTOR,
        "application/json",
        server_body.as_bytes(),
        None,
    );
    let schema = br#"{"properties":{"q":{"type":"string"}},"type":"object"}"#;
    // A surface link names a component of the pack, so a withdrawn tool takes its link with it.
    let surface = |name: &str, link: String| -> String {
        if tools.iter().any(|(tool, _)| *tool == name) {
            link
        } else {
            String::new()
        }
    };
    let surface_a = surface(
        "a",
        format!("<tool://{CONNECTOR}/a> cp:operatesOn <{ORDER}> .\n"),
    );
    let surface_b = surface(
        "b",
        format!("<tool://{CONNECTOR}/b> cp:executes <{SHIP}> .\n"),
    );
    let ontology = format!(
        "@prefix cp: <https://knuckles-team.github.io/ontology/connector-pack#> .\n\
         @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
         @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
         <{ORDER}> a owl:Class ;\n\
         rdfs:subClassOf <https://knuckles-team.github.io/ontology/core#Agreement> .\n\
         <{SHIP}> a owl:Class ;\n\
         rdfs:subClassOf <https://knuckles-team.github.io/ontology/core#Agreement> .\n\
         {surface_a}{surface_b}"
    );
    let mut entries = vec![entry(
        &mut archive,
        PackEntryKind::Ontology,
        format!("ontology://{CONNECTOR}/surface.ttl"),
        "surface.ttl",
        "text/turtle",
        ontology.as_bytes(),
        None,
    )];
    for (name, tokens) in tools {
        let description = match *name {
            "a" => "alpha lookup".to_string(),
            "b" => "dispatch shipment".to_string(),
            other => format!("{other} tool"),
        };
        let body = format!(r#"{{"description":"{description}","name":"{name}"}}"#);
        let mut tool = entry(
            &mut archive,
            PackEntryKind::Tool,
            format!("tool://{CONNECTOR}/{name}"),
            name,
            "application/json",
            body.as_bytes(),
            Some(schema),
        );
        tool.annotations.schema_tokens = *tokens;
        entries.push(tool);
    }
    entries.sort_by(|left, right| left.uri.cmp(&right.uri));
    let mut index = ConnectorPackIndex {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        connector: ResourceId::new(CONNECTOR).unwrap(),
        server,
        server_package_version: "1.0.0".to_string(),
        archive: PackArchiveRef {
            blob_digest: String::new(),
            length: archive.len() as u64,
            sha256: Digest256::from_bytes(Sha256::digest(&archive).into()),
        },
        pages: medulla_catalog_types::connector_pack::paginate(entries).unwrap(),
        producer: PackProducer {
            name: "pack-feed-served-tests".to_string(),
            version: "1".to_string(),
        },
        target_vocabulary: Vec::new(),
        catalog: McpCatalogSnapshotBinding {
            configuration_revision: 1,
            catalog_generation: 1,
            snapshot_digest: Digest256::from_bytes([1; 32]),
            child_connection_generation: 1,
            authorization_scope_digest: Digest256::from_bytes([2; 32]),
        },
        pack_digest: Digest256::from_bytes([0; 32]),
    };
    index.pack_digest = medulla_catalog_types::connector_pack::digest::pack_digest(&index).unwrap();
    (index, archive)
}

fn tool_id(name: &str) -> OpaqueId {
    OpaqueId::new(format!("mcp:{CONNECTOR}/tool/{name}")).unwrap()
}

// proves R172.12.3: Pack projection upserts index records
// spec: MEDULLA-DECISION-ENGINE-R172.12.3
#[tokio::test]
async fn projection_commit_upserts_pack_records() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    let version = served.declare_generation().await;
    served.bind().await;
    let receipt = served.import(build_pack()).await;
    let tenant = TenantId::new(TENANT).unwrap();
    let index = shared_capability_index(&*served.state.read().await);

    // The import alone makes the tools designatable by component, without any
    // declared class: the pack facts arrive with the projection commit.
    served.feed(TENANT).await;
    {
        let held = index.shard(Some(&tenant)).unwrap().snapshot();
        let record = held.record(&tool_id("a")).unwrap();
        assert!(record.applies_to.is_empty() && record.executes.is_empty());
        assert!(record.pack.is_none());
    }

    // The projection commit leaves its surface row; the feed upserts it.
    served.project().await;
    served.feed(TENANT).await;
    let held = index.shard(Some(&tenant)).unwrap().snapshot();
    let a = held.record(&tool_id("a")).unwrap();
    assert_eq!(
        a.applies_to.iter().map(String::as_str).collect::<Vec<_>>(),
        [ORDER]
    );
    assert!(a.executes.is_empty());
    let origin = a.pack.as_ref().expect("the record names its pack");
    assert_eq!(origin.connector, CONNECTOR);
    assert_eq!(origin.binding_revision, receipt.binding_revision);
    assert_eq!(origin.pack_digest, receipt.pack_digest.to_hex());
    let b = held.record(&tool_id("b")).unwrap();
    assert_eq!(
        b.executes.iter().map(String::as_str).collect::<Vec<_>>(),
        [SHIP]
    );
    assert!(b.applies_to.is_empty());
    assert_eq!(b.pack.as_ref().unwrap().connector, CONNECTOR);
    // Embedded under the active generation, and queryable by vector: the
    // alpha tool is the nearest to the alpha axis.
    assert_eq!((a.embedding_version.as_str(), a.dim), (version.as_str(), 3));
    let pool = held.filtered_pool(
        &Default::default(),
        &Default::default(),
        &Default::default(),
    );
    let best = held.search(&[1.0, 0.0, 0.0], &pool, 1, 64);
    assert_eq!(
        held.record_at(best[0].0).unwrap().entity_id,
        tool_id("a"),
        "the imported tool is queryable"
    );

    // Cross-tenant negative: another tenant's feed finds nothing of the pack.
    served.feed(OTHER_TENANT).await;
    let other = TenantId::new(OTHER_TENANT).unwrap();
    let live = index
        .shard(Some(&other))
        .map(|shard| shard.snapshot().live_count())
        .unwrap_or(0);
    assert_eq!(live, 0, "another tenant sees none of the pack's records");
}

// spec: MEDULLA-DECISION-ENGINE-R073.1
/// The feed reads the revision an event names, not the newest one: a tool withdrawn before the
/// feed ran is gone after it, and a revision that is not there holds none of its event back.
#[tokio::test]
async fn an_event_is_fed_by_the_revisions_it_names() {
    use medulla_agent_types::agent_component::{
        AgentComponentKind, AgentComponentMutationKind, AgentComponentRevisionRef,
    };
    use medulla_persistence_records::agent_library::AgentLibraryStateExt;
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    served.declare_generation().await;
    served.bind().await;
    let first = served.import(build_pack()).await;
    let head = PackHeadRef {
        binding_revision: first.binding_revision,
        pack_digest: first.pack_digest,
    };
    served
        .import_over(build_pack_with(&[("b", None)]), Some(head))
        .await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let b = store
        .current_component(TENANT, tool_id("b").as_str())
        .unwrap()
        .unwrap();
    let named = |id: &str| AgentComponentRevisionRef {
        change: AgentComponentMutationKind::Publish,
        component_id: id.to_string(),
        kind: AgentComponentKind::Tool,
        entry_revision: b.entry_revision,
        definition_digest: b.definition_digest.clone(),
    };
    let event = vec![named("tool:gone"), named(&b.component_id)];
    store.emit_component_event_for_test(TENANT, &b.actor_scope, 79, event);

    served.feed(TENANT).await;
    let index = shared_capability_index(&*served.state.read().await);
    let tenant = TenantId::new(TENANT).unwrap();
    let held = index.shard(Some(&tenant)).unwrap().snapshot();
    assert!(held.record(&tool_id("b")).is_some());
    assert!(held.record(&tool_id("a")).is_none());
    assert_eq!(held.live_count(), 1);
}

/// The next attempt nonce a `tool_ranking` harness starts from.
static HARNESS_NONCE: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(1);

/// The ranked tool ids, the index revision and the catalog digest a served
/// `ToolRelevance` answer carries.
async fn tool_ranking(served: &Served, task: &str) -> (Vec<String>, u64, String) {
    use medulla_agent_types::agent_component::DecisionPolicyRef;
    use medulla_decision_types::decision::tool_relevance::ToolAssignmentRequest;
    use medulla_handler_decide::decide::stat_test_support::{
        publish_route_schema_in, request, Harness,
    };
    use medulla_persistence_records::agent_library::AgentLibraryStateExt;
    use medulla_protocol_types::protocol::Request;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;
    use {
        medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
        medulla_decision_types::decision::statistical::DecideRequest,
        medulla_decision_types::decision::statistical::DecisionBatch,
        medulla_decision_types::decision::statistical::QuestionSafety,
        medulla_decision_types::decision::statistical::StatisticalOutcome,
        medulla_decision_types::decision::statistical::TypedParam,
        medulla_decision_types::decision::statistical::TypedValue,
    };

    let store = served.state.write().await.ensure_agent_library().unwrap();
    let h = Harness {
        _dir: tempfile::tempdir().unwrap(),
        state: served.state.clone(),
        store,
        // Each call publishes the route schema into the same library: a nonce is consumed once.
        nonce: std::cell::Cell::new(HARNESS_NONCE.fetch_add(2, Ordering::Relaxed)),
    };
    let schema = publish_route_schema_in(&h, TENANT);
    let mut asked: DecideRequest = request(
        &schema,
        None,
        DecisionPolicyRef::Default,
        QuestionSafety::Ordinary,
    );
    asked.question.kind = QuestionKind::ToolRelevance;
    asked.params = BoundedVec::new(vec![TypedParam {
        name: "tool_assignment".to_string(),
        value: TypedValue::ToolAssignment(Box::new(ToolAssignmentRequest {
            schema_version: 1,
            task_text: task.to_string(),
            task_embedding: None,
            agent_role_iri: String::new(),
            top_k: 10,
            context_budget_tokens: 1000,
            required_capabilities: BoundedVec::default(),
            servers: None,
            tools: None,
        })),
    }])
    .unwrap();
    let method = Method::Decide {
        request: Box::new(asked),
    };
    let method = rmp_serde::from_slice(&rmp_serde::to_vec_named(&method).unwrap()).unwrap();
    let response = Box::pin(
        medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
            &served.state,
            Request {
                id: next_id(),
                graph: COMMONS.into(),
                auth_token: String::new(),
                agent_id: Some(ADMIN.into()),
                method,
                trace_id: None,
            },
            VerifiedRequestContext::verified_for_test_with_scopes(
                ADMIN,
                TENANT,
                &["kg:read", "agent:decision-write"],
            ),
        ),
    )
    .await;
    let batch: DecisionBatch = medulla_handler_decide::decide::stat_test_support::decode(response)
        .expect("a served decision");
    let record = batch.records.as_slice()[0].clone();
    let StatisticalOutcome::Advisory { scores, .. } = &record.outcome else {
        panic!("a tool ranking was expected, got {:?}", record.outcome);
    };
    let ids: Vec<String> = scores.iter().map(|s| s.option_id.clone()).collect();
    let revision = record
        .premises
        .iter()
        .find_map(|premise| premise.fact.split("index_revision=").nth(1))
        .and_then(|text| text.parse::<u64>().ok())
        .expect("a ranked tool carries its index revision");
    let digest = record
        .premises
        .iter()
        .find_map(|premise| premise.fact.strip_prefix("catalog_digest="))
        .expect("the answer carries the catalog digest")
        .to_string();
    (ids, revision, digest)
}

// spec: MEDULLA-DECISION-ENGINE-R134.110.7
#[tokio::test]
async fn withdrawn_pack_tool_leaves_the_tool_index() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    served.declare_generation().await;
    served.bind().await;
    let first = served
        .import(build_pack_with(&[
            ("a", Some(100)),
            ("b", Some(100)),
            ("c", Some(100)),
        ]))
        .await;
    let task = "alpha lookup dispatch shipment";
    served.project().await;
    let (before, revision, digest) = tool_ranking(&served, task).await;
    assert!(
        before.contains(&format!("mcp:{CONNECTOR}/tool/a")),
        "{before:?}"
    );
    assert!(
        before.contains(&format!("mcp:{CONNECTOR}/tool/b")),
        "{before:?}"
    );

    // Re-import the pack without tool `a`: the member is withdrawn.
    served
        .import_over(
            build_pack_with(&[("b", Some(100)), ("c", Some(100))]),
            Some(PackHeadRef {
                binding_revision: first.binding_revision,
                pack_digest: first.pack_digest,
            }),
        )
        .await;
    served.project().await;
    let (after, next_revision, next_digest) = tool_ranking(&served, task).await;
    assert!(
        !after.contains(&format!("mcp:{CONNECTOR}/tool/a")),
        "{after:?}"
    );
    assert!(
        after.contains(&format!("mcp:{CONNECTOR}/tool/b")),
        "{after:?}"
    );
    assert_ne!(
        digest, next_digest,
        "the catalog digest left the withdrawn tool"
    );
    assert!(next_revision > revision, "{next_revision} > {revision}");
}

/// The number of tools has no bound: the last one of a connector of 25,000 is found.
// spec: MEDULLA-TYPED-PACKS-R106.16
// spec: MEDULLA-DECISION-ENGINE-R134.110
#[tokio::test]
async fn a_question_ranks_every_tool_of_a_connector_of_25_000() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    served.declare_generation().await;
    served.bind().await;
    let names: Vec<String> = (0..25_000).map(|at| format!("operation_{at:05}")).collect();
    let tools: Vec<_> = names.iter().map(|name| (name.as_str(), Some(20))).collect();
    served.import(build_pack_with(&tools)).await;
    served.project().await;
    for last in ["24999", "00000", "12345"] {
        let (found, _, _) = tool_ranking(&served, &format!("operation {last}")).await;
        assert_eq!(found[0], format!("mcp:{CONNECTOR}/tool/operation_{last}"));
    }
}

// proves R172.7.2: a new active generation re-seats a pinned tenant index
// spec: MEDULLA-DECISION-ENGINE-R172.7.2
#[tokio::test]
async fn an_active_generation_re_seats_a_pinned_index() {
    use medulla_decision_policy_types::decision::capability_designation::{
        CapabilityRecord, EntityKind,
    };
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let served = Served::new();
    let version = served.declare_generation().await;
    served.bind().await;
    served.import(build_pack()).await;
    let tenant = TenantId::new(TENANT).unwrap();
    let index = shared_capability_index(&*served.state.read().await);

    // The tenant's index is pinned to the space of the generation before this one.
    let stale = OpaqueId::new("stale-tool".to_string()).unwrap();
    index
        .upsert(
            CapabilityRecord {
                tenant_id: Some(tenant.clone()),
                entity_id: stale.clone(),
                entity_kind: EntityKind::Tool,
                capabilities: Default::default(),
                ontology_type: None,
                policy_tags: Default::default(),
                swappable_with: Default::default(),
                embedding_version: "previous-generation".to_string(),
                dim: 3,
                record_revision: 1,
                applies_to: Default::default(),
                executes: Default::default(),
                pack: None,
            },
            vec![1.0, 0.0, 0.0],
        )
        .unwrap();
    assert_eq!(
        index
            .shard(Some(&tenant))
            .unwrap()
            .snapshot()
            .pin()
            .unwrap()
            .embedding_version,
        "previous-generation"
    );

    // The feed proceeds: the shard is re-seated on the active generation, so no row
    // defers on the old pin, and what the library holds is indexed in the new space.
    served.feed(TENANT).await;
    let held = index.shard(Some(&tenant)).unwrap().snapshot();
    assert_eq!(held.pin().unwrap().embedding_version, version);
    assert!(
        held.record(&tool_id("a")).is_some(),
        "the pack tool is indexed"
    );
    assert!(
        held.record(&stale).is_none(),
        "a record of the previous space is not carried into the new one"
    );
}
