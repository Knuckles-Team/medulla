// The served connector-pack harness of the `SourceIngest` journeys: one state with a graph
// backend and a blob store, a connector pack whose streams map to ontology classes, and the
// signed and verified dispatches a journey needs. A journey names its streams and reads back
// through `GetNodeProperties` and UQL as a `kg:read` reader.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_catalog_types::connector_pack::{
    ConnectorPackBindRequest, ConnectorPackImportRequest, ConnectorPackIndex, ConnectorPackOp,
    McpCatalogSnapshotBinding, PackAnnotations, PackArchiveRef, PackEntry, PackEntryKind,
    PackImportResult, PackProducer, PackSection, CONNECTOR_PACK_SCHEMA_VERSION,
};
use medulla_index_types::semantic_index::SEMANTIC_SOURCE_DIRTY_TOPIC;
use medulla_mutation_types::mutation_scope::MutationOutboxRecord;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_query_types::wire::UqlResult;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::{ServerState, TextEmbedderOverride};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::auth::{dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller};
use medulla_server_blob::blob::BlobStateExt;
use medulla_source_types_machine::source_document::SourceIngestionOutcome;
use medulla_source_types_machine::source_ingestion::{
    SourceIngestionReceipt, SourceIngestionRequest,
};
use medulla_types_contract::contract::{BoundedVec, Digest256, Nonce, ResourceId};
use serde::de::DeserializeOwned;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

const SECRET: &str = "connector-pack-served-fixture-secret"; // sanitizer:ignore
/// The fixed tenant the served test auth policy admits at the door.
pub const TENANT: &str = "tenant-shared";
/// A second tenant of the same store.
pub const OTHER_TENANT: &str = "tenant-other";
/// The System-role agent the harness isolation registers.
const ADMIN: &str = "connector-pack-admin";
const COMMONS: &str = "__commons__";
/// The consumer the harness claims the ingest graph's source-dirty wakeups as.
const DIRTY_CONSUMER: &str = "connector-pack-source-dirty";
/// The graph the connector-pack journeys ingest into by default.
pub const GRAPH: &str = "connector-pack-ingest";

pub fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The decoded result of a successful response.
pub fn ok<T: DeserializeOwned>(label: &str, response: Response) -> T {
    assert!(
        response.error.is_none(),
        "{label} was refused: {response:?}"
    );
    let value = match response.result {
        Some(ResultPayload::Raw(bytes)) => {
            return rmp_serde::from_slice(&bytes)
                .unwrap_or_else(|error| panic!("{label} result does not decode: {error}"));
        }
        Some(ResultPayload::Count(count)) => json!(count),
        Some(ResultPayload::String(text)) => json!(text),
        Some(ResultPayload::Bool(flag)) => json!(flag),
        Some(ResultPayload::Json(value)) => value,
        other => panic!("{label} answered an unexpected payload shape: {other:?}"),
    };
    serde_json::from_value(value)
        .unwrap_or_else(|error| panic!("{label} result does not decode: {error}"))
}

fn context(key: &str) -> medulla_agent_types::agent_library::AgentLibraryMutationContext {
    medulla_agent_types::agent_library::AgentLibraryMutationContext {
        request_id: 1,
        principal: "bound-by-engine".to_string(),
        caller_principal: "bound-by-engine".to_string(),
        attempt_nonce: Nonce::from_bytes([0; 32]),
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

/// A digest-honest pack of `connector` whose `streams` (name, ontology class) map to their class.
/// A record's `body` is its document text: a record of a document class carries one,
/// because the complete-document rule quarantines a document with no text.
///
/// `extra_fields` names, per stream, the payload fields the stream's mapping carries onto the
/// class under the same name, beside `id`, `title` and `body`: a typed class whose record
/// properties a read matches on maps them, as a real connector pack does.
fn pack(
    connector: &str,
    streams: &[(&str, &str)],
    extra_fields: &[(&str, &[&str])],
) -> (ConnectorPackIndex, Vec<u8>) {
    let mut archive = Vec::new();
    let entry = |kind, uri: String, name: &str, body: PackSection| PackEntry {
        kind,
        uri,
        name: name.to_string(),
        media_type: "application/json".to_string(),
        body,
        input_schema: None,
        output_schema: None,
        annotations: PackAnnotations::default(),
        references: BoundedVec::new(Vec::new()).unwrap(),
    };
    let server_body =
        format!(r#"{{"contract_version":"1","instructions":"Test.","name":"{connector}"}}"#);
    let server = entry(
        PackEntryKind::McpServer,
        format!("mcp-server://{connector}"),
        connector,
        section(&mut archive, server_body.as_bytes()),
    );
    let mappings: serde_json::Map<String, Value> = streams
        .iter()
        .map(|(stream, class)| {
            let mut fields = serde_json::Map::new();
            fields.insert("id".into(), "identifier".into());
            fields.insert("title".into(), "label".into());
            fields.insert("body".into(), "body".into());
            for (named, carried) in extra_fields {
                if named == stream {
                    for field in *carried {
                        fields.insert((*field).into(), (*field).into());
                    }
                }
            }
            (
                (*stream).to_string(),
                json!({"fields": fields, "ontology_class": class}),
            )
        })
        .collect();
    let mapping = json!({
        "connector": connector,
        "schema_mappings": mappings,
        "sources": [],
    })
    .to_string();
    let mut resource = entry(
        PackEntryKind::Resource,
        "connector://resources".to_string(),
        "connector-resources",
        section(&mut archive, mapping.as_bytes()),
    );
    // A resource entry pins its content schema (the declaration is a JSON object).
    resource.output_schema = Some(section(&mut archive, br#"{"type":"object"}"#));
    let mut index = ConnectorPackIndex {
        schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
        connector: ResourceId::new(connector).unwrap(),
        server,
        server_package_version: "1.0.0".to_string(),
        archive: PackArchiveRef {
            blob_digest: String::new(),
            length: archive.len() as u64,
            sha256: Digest256::from_bytes(Sha256::digest(&archive).into()),
        },
        pages: medulla_catalog_types::connector_pack::paginate(vec![resource]).unwrap(),
        producer: PackProducer {
            name: "connector-pack-served-tests".to_string(),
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

/// One served state holding an ingest graph and an imported connector pack.
pub struct Served {
    _dir: tempfile::TempDir,
    state: Arc<RwLock<ServerState>>,
    connector: String,
    /// The graph the pack's records are ingested into.
    graph: String,
    /// The last accepted checkpoint of each stream: the next envelope of the stream chains from it.
    checkpoints: std::sync::Mutex<std::collections::BTreeMap<String, Value>>,
}

/// How one `SourceIngest` envelope differs from the plain delta of a journey.
#[derive(Default)]
pub struct IngestOptions {
    /// Refuse a record that carries a field its mapping does not name.
    pub strict_schema: bool,
    /// The envelope's derived features, as the wire carries them.
    pub features: Vec<Value>,
}

impl Served {
    /// A fresh state, the ingest graph `graph`, and the pack of `connector` with its `streams`,
    /// imported on the commons graph.
    pub async fn provisioned(graph: &str, connector: &str, streams: &[(&str, &str)]) -> Self {
        Self::provisioned_activating(graph, connector, streams, COMMONS, None).await
    }

    /// As [`Self::provisioned`], where each stream in `mapped_fields` also maps the named payload
    /// fields onto the class's properties of the same name.
    pub async fn provisioned_with_fields(
        graph: &str,
        connector: &str,
        streams: &[(&str, &str)],
        mapped_fields: &[(&str, &[&str])],
    ) -> Self {
        Self::provisioned_with(graph, connector, streams, mapped_fields, COMMONS, None).await
    }

    /// As [`Self::provisioned`], with the pack imported on `activation_graph`: the graph a pack
    /// activation reads as its own, which a semantic index authored by the import is built from.
    /// `text_embedder` is injected into the state before the import, so the import's authored
    /// index is embedded in its space.
    pub async fn provisioned_activating(
        graph: &str,
        connector: &str,
        streams: &[(&str, &str)],
        activation_graph: &str,
        text_embedder: Option<TextEmbedderOverride>,
    ) -> Self {
        Self::provisioned_with(
            graph,
            connector,
            streams,
            &[],
            activation_graph,
            text_embedder,
        )
        .await
    }

    async fn provisioned_with(
        graph: &str,
        connector: &str,
        streams: &[(&str, &str)],
        mapped_fields: &[(&str, &[&str])],
        activation_graph: &str,
        text_embedder: Option<TextEmbedderOverride>,
    ) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut state = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_pack_admin_isolation(ADMIN),
        );
        // The text embedder is this state's own: the import authors the bookmark binding from
        // it, and no process environment variable is set.
        state.text_embedder_override = text_embedder;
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
        if state.registry.get(COMMONS).is_none() {
            state
                .registry
                .create_graph(COMMONS, GraphType::Team, None)
                .unwrap();
        }
        let served = Self {
            _dir: dir,
            state: Arc::new(RwLock::new(state)),
            connector: connector.to_string(),
            graph: graph.to_string(),
            checkpoints: std::sync::Mutex::new(std::collections::BTreeMap::new()),
        };
        served
            .provision(streams, mapped_fields, activation_graph)
            .await;
        served
    }

    /// Durably subscribe the harness to the source-dirty wakeups of the ingest graph, so
    /// [`Self::source_dirty_records`] reads the ones its commits write.
    pub async fn subscribe_source_dirty(&self) {
        let persistence = self.persistence().await;
        persistence
            .subscribe_mutation_outbox(
                &medulla_kernel::persist::sanitize(&self.graph),
                DIRTY_CONSUMER,
                SEMANTIC_SOURCE_DIRTY_TOPIC,
            )
            .await
            .expect("subscribe to the source-dirty topic");
    }

    /// The source-dirty wakeups the ingest graph's commits wrote, oldest first.
    pub async fn source_dirty_records(&self) -> Vec<MutationOutboxRecord> {
        let persistence = self.persistence().await;
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let mut budget = medulla_transaction::OutboxClaimBudget::new(64, 60_000, now_ms)
            .expect("an outbox claim budget");
        let outcome = persistence
            .claim_mutation_outbox(
                &medulla_kernel::persist::sanitize(&self.graph),
                DIRTY_CONSUMER,
                &mut budget,
            )
            .await
            .expect("claim the source-dirty wakeups");
        outcome
            .claims
            .into_iter()
            .map(|lease| lease.record)
            .filter(|record| record.intent.topic == SEMANTIC_SOURCE_DIRTY_TOPIC)
            .collect()
    }

    async fn persistence(&self) -> Arc<dyn PersistenceBackend> {
        self.state
            .read()
            .await
            .persistence
            .clone()
            .expect("the served state has a graph backend")
    }

    /// The served state the harness dispatches against.
    pub fn state(&self) -> &Arc<RwLock<ServerState>> {
        &self.state
    }

    /// The graph the pack's records are ingested into.
    pub fn graph(&self) -> &str {
        &self.graph
    }

    /// One request as `ADMIN` of the door tenant, on `graph`, through the signed dispatch.
    pub async fn call_on(&self, graph: &str, key: &str, method: Method) -> Response {
        self.call_as(ADMIN, graph, key, method).await
    }

    /// As [`Self::call_on`], for `principal`.
    async fn call_as(&self, principal: &str, graph: &str, key: &str, method: Method) -> Response {
        let id = next_id();
        let request = scoped_test_request_on(
            SECRET,
            id,
            graph,
            method,
            ScopedTestCaller {
                principal,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("connector-pack-nonce-{id}"),
                idempotency_key: key,
            },
        );
        dispatch_test_on_heap(&self.state, request).await
    }

    /// One request as `tenant`'s verified context with `scopes`, through the chokepoint, as the
    /// harness administrator (a System identity: no row rule narrows its reads).
    pub async fn verified(&self, tenant: &str, scopes: &[&str], method: Method) -> Response {
        self.verified_as(ADMIN, tenant, scopes, method).await
    }

    /// As [`Self::verified`], for `principal`, whose reads the row rules narrow when it is a
    /// registered non-System identity (see [`Self::register_reader`]).
    pub async fn verified_as(
        &self,
        principal: &str,
        tenant: &str,
        scopes: &[&str],
        method: Method,
    ) -> Response {
        let id = next_id();
        let request = Request {
            id,
            graph: self.graph.clone(),
            auth_token: String::new(),
            agent_id: Some(principal.to_string()),
            method,
            trace_id: None,
        };
        // One key per request, as a real client's signed envelope binds: a shared key makes
        // the second same-tag request a conflicting replay of the first.
        let context = VerifiedRequestContext::verified_for_test_with_scopes_and_idempotency_key(
            principal,
            tenant,
            scopes,
            &format!("test:{principal}:{id}"),
        );
        Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                context,
            ),
        )
        .await
    }

    /// One request as the ordinary, non-System reader of `tenant` (it holds only the read
    /// grant of the ingest graph), through the chokepoint. The harness administrator is the
    /// engine's own System principal and reads every tenant by design, so a check that one
    /// tenant cannot read another's rows reads as this principal.
    pub async fn verified_as_tenant_reader(
        &self,
        tenant: &str,
        scopes: &[&str],
        method: Method,
    ) -> Response {
        let reader =
            crate::register_tenant_reader(&mut *self.state.write().await, &self.graph, tenant);
        self.verified_as(&reader, tenant, scopes, method).await
    }

    /// `method` as the harness's own tenant ([`TENANT`], through the administrator) or, for any
    /// other tenant, as that tenant's ordinary reader.
    pub async fn verified_for_tenant(
        &self,
        tenant: &str,
        scopes: &[&str],
        method: Method,
    ) -> Response {
        if tenant == TENANT {
            self.verified(tenant, scopes, method).await
        } else {
            self.verified_as_tenant_reader(tenant, scopes, method).await
        }
    }

    /// Register `agent_id` as a regular (non-System) identity with no team and no role, as the
    /// request boundary registers a principal it has not seen (`admit_sandbox_agent`): it holds
    /// no grant, so the row rules and the graph check decide what its reads return. A test that
    /// needs the identity to read the ingest graph grants it explicitly with
    /// [`Self::grant_graph_read`].
    pub async fn register_reader(&self, agent_id: &str) {
        self.state.write().await.isolation.register_agent(
            medulla_identity_core_types::acl::AgentIdentity {
                agent_id: agent_id.to_string(),
                role: medulla_identity_core_types::acl::AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            },
        );
    }

    /// Grant the registered `agent_id` a role holding the ingest graph's `Read` grant, the way an
    /// operator provisions access: an explicit role and grant, then the role on the identity.
    pub async fn grant_graph_read(&self, agent_id: &str) {
        use medulla_identity_core_types::acl::{
            Grant, GrantEffect, RbacAction, ResourceSelector, Role,
        };
        let role = format!("graph-reader-{agent_id}");
        let mut state = self.state.write().await;
        let mut identity = state
            .isolation
            .get_identity(agent_id)
            .expect("the reader is registered before it is granted");
        state.isolation.add_role(Role::new(&role));
        state.isolation.add_grant(Grant {
            role: role.clone(),
            resource: ResourceSelector::Graph(self.graph.clone()),
            action: RbacAction::Read,
            effect: GrantEffect::Allow,
        });
        identity.roles.push(role);
        state.isolation.register_agent(identity);
    }

    /// Register `agent_id` as a regular (non-System) identity holding the ingest graph's
    /// read and write grants, for a caller of a write-classified method (`StoredQueryCall`
    /// can rewrite a materialized result) whose row reads the row rules still narrow.
    pub async fn register_graph_writer(&self, agent_id: &str) {
        use medulla_identity_core_types::acl::{
            AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
        };
        let role = format!("graph-writer-{agent_id}");
        let mut state = self.state.write().await;
        state.isolation.add_role(Role::new(&role));
        for action in [RbacAction::Read, RbacAction::Write] {
            state.isolation.add_grant(Grant {
                role: role.clone(),
                resource: ResourceSelector::Graph(self.graph.clone()),
                action,
                effect: GrantEffect::Allow,
            });
        }
        state.isolation.register_agent(AgentIdentity {
            agent_id: agent_id.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: vec![role],
        });
    }

    /// Share the row `node_id` of the ingest graph with every member of its tenant, through the
    /// served share operation. An ingested row has no owner, so without a visibility only a
    /// `System` identity reads it.
    pub async fn share_row(&self, node_id: &str) {
        let grant = serde_json::from_value(json!({
            "node_id": node_id, "scope": "tenant", "grantees": [],
        }))
        .expect("a tenant share");
        let response = self
            .call_on(
                &self.graph,
                &format!("share-row:{node_id}:{}", next_id()),
                Method::RbacAdmin {
                    op: medulla_identity_core_types::acl::RbacAdminOp::ShareGrant(grant),
                },
            )
            .await;
        assert!(response.error.is_none(), "share {node_id}: {response:?}");
    }

    /// Make the row `node_id` of the ingest graph private to `owner`: no other non-System
    /// identity may read it, whatever the graph and tenant checks allow. The administrator
    /// commits it like any write, because a write-classified call (`StoredQueryCall`) reads
    /// the durable image, not the serving one. Every other property of the row is kept, so
    /// only its access keys can hide it.
    pub async fn deny_row(&self, node_id: &str, owner: &str) {
        let mut properties = self.properties(node_id).await.expect("the row exists");
        properties.insert("_owner_id".to_string(), json!(owner));
        properties.insert("_shared_scope".to_string(), json!("private"));
        let response = self
            .call_on(
                &self.graph,
                &format!("deny-row:{node_id}:{}", next_id()),
                Method::AddNode {
                    node_id: node_id.to_string(),
                    properties_msgpack: rmp_serde::to_vec_named(&properties)
                        .expect("encode the row policy"),
                },
            )
            .await;
        assert!(response.error.is_none(), "deny {node_id}: {response:?}");
    }

    /// Upload `bytes` through the blob CAS, hold them under the caller's owner scope and return
    /// the content digest.
    pub async fn upload(&self, bytes: &[u8]) -> String {
        self.upload_as(ADMIN, bytes).await
    }

    async fn upload_as(&self, principal: &str, bytes: &[u8]) -> String {
        let tag = format!(
            "upload:{}:{}",
            hex::encode(Sha256::digest(bytes)),
            next_id()
        );
        let cursor: u64 = ok(
            "BlobBegin",
            self.call_as(
                principal,
                COMMONS,
                &format!("{tag}:begin"),
                Method::BlobBegin {
                    chunk_size: 1 << 20,
                },
            )
            .await,
        );
        let _: Value = ok(
            "BlobChunkPut",
            self.call_as(
                principal,
                COMMONS,
                &format!("{tag}:chunk"),
                Method::BlobChunkPut {
                    cursor,
                    data: bytes.to_vec(),
                },
            )
            .await,
        );
        let digest: String = ok(
            "BlobCommit",
            self.call_as(
                principal,
                COMMONS,
                &format!("{tag}:commit"),
                Method::BlobCommit { cursor },
            )
            .await,
        );
        let _: Value = ok(
            "BlobRef",
            self.call_as(
                principal,
                COMMONS,
                &format!("{tag}:ref"),
                Method::BlobRef {
                    digest: digest.clone(),
                },
            )
            .await,
        );
        digest
    }

    /// Bind `connector` to `principal`, upload its pack as `principal` and import it so on
    /// `graph`.
    pub async fn import_as(
        &self,
        principal: &str,
        graph: &str,
        connector: &str,
        streams: &[(&str, &str)],
        mapped_fields: &[(&str, &[&str])],
    ) -> Response {
        let key = format!("bind:{connector}");
        let _: Value = ok(
            "Bind",
            self.call_on(
                COMMONS,
                &key,
                Method::ConnectorPack {
                    op: Box::new(ConnectorPackOp::Bind {
                        request: ConnectorPackBindRequest {
                            context: context(&key),
                            connector: ResourceId::new(connector).unwrap(),
                            importer: principal.to_string(),
                        },
                    }),
                },
            )
            .await,
        );
        let (mut index, archive) = pack(connector, streams, mapped_fields);
        index.archive.blob_digest = self.upload_as(principal, &archive).await;
        let key = format!("connector-pack:{connector}:import:{}:0", index.pack_digest);
        self.call_as(
            principal,
            graph,
            &key,
            Method::ConnectorPack {
                op: Box::new(ConnectorPackOp::Import {
                    request: Box::new(ConnectorPackImportRequest {
                        context: context(&key),
                        index,
                        expected_head: None,
                        allow_mass_withdrawal: false,
                    }),
                }),
            },
        )
        .await
    }

    async fn provision(
        &self,
        streams: &[(&str, &str)],
        mapped_fields: &[(&str, &[&str])],
        activation_graph: &str,
    ) {
        let created = self
            .call_on(
                &self.graph,
                "create",
                Method::CreateGraph {
                    graph_name: self.graph.clone(),
                    graph_type: GraphType::Global,
                },
            )
            .await;
        assert!(created.error.is_none(), "CreateGraph: {created:?}");
        let response = self
            .import_as(
                ADMIN,
                activation_graph,
                &self.connector,
                streams,
                mapped_fields,
            )
            .await;
        match ok::<PackImportResult>("Import", response) {
            PackImportResult::Imported { .. } => {}
            other => panic!("the pack did not import: {other:?}"),
        }
    }

    /// Ingest `records` of `stream`, `(record_id, payload)` each, in one plain delta envelope and
    /// return the accepted receipt.
    pub async fn ingest(&self, stream: &str, records: &[(&str, Value)]) -> SourceIngestionReceipt {
        let response = self
            .ingest_with(stream, records, &IngestOptions::default())
            .await;
        ok::<SourceIngestionOutcome>("SourceIngest", response)
            .into_accepted()
            .unwrap_or_else(|quarantine| panic!("the batch was quarantined: {quarantine:?}"))
    }

    /// Ingest `records` of `stream` in one envelope shaped by `options`, and return the raw
    /// response, so a journey can assert a refusal.
    pub async fn ingest_with(
        &self,
        stream: &str,
        records: &[(&str, Value)],
        options: &IngestOptions,
    ) -> Response {
        static PAGE: AtomicU64 = AtomicU64::new(1);
        let connector = self.connector.as_str();
        let records: Vec<Value> = records
            .iter()
            .map(|(record_id, payload)| {
                json!({
                    "stream": stream, "record_id": record_id,
                    "mapping_reference": format!("connector:{connector}#mappings/{stream}"),
                    "payload": payload,
                    "updated_at": "2026-11-13T00:00:00Z",
                    "provenance": {"connector": connector, "adapter_kind": "mcp", "server": "source",
                                   "tool": stream, "tool_schema_sha256": "07".repeat(32),
                                   "source_uri": format!("source://{record_id}")},
                })
            })
            .collect();
        let checkpoint = json!({"stream": stream, "position": {"page": PAGE.fetch_add(1, Ordering::Relaxed)},
                                "watermark": "2026-11-13T00:00:00Z"});
        // A stream's envelopes chain: each names the checkpoint the last accepted one committed.
        let previous = self
            .checkpoints
            .lock()
            .unwrap()
            .get(stream)
            .cloned()
            .unwrap_or(Value::Null);
        let mut value = json!({
            "connector": connector, "kind": "records", "mode": "delta",
            "strict_schema": options.strict_schema,
            "records": records,
            "relationships": [], "withdrawals": [],
            "provider_checkpoint": checkpoint,
            "expected_previous_checkpoint": previous,
        });
        if !options.features.is_empty() {
            value["features"] = Value::Array(options.features.clone());
        }
        let request: SourceIngestionRequest =
            serde_json::from_value(value).expect("a valid source ingestion request");
        let response = self
            .call_on(
                &self.graph,
                &format!("ingest:{stream}:{}", next_id()),
                Method::SourceIngest {
                    request: Box::new(request),
                    full: true,
                },
            )
            .await;
        if response.error.is_none()
            && matches!(
                ok::<SourceIngestionOutcome>("SourceIngest", response.clone()),
                SourceIngestionOutcome::Accepted(_)
            )
        {
            self.checkpoints
                .lock()
                .unwrap()
                .insert(stream.to_string(), checkpoint);
        }
        response
    }

    /// The ids a UQL statement answers as a reader of `TENANT` holding only `kg:read`.
    pub async fn uql_ids(&self, text: &str) -> Vec<String> {
        let response = self
            .verified(
                TENANT,
                &["kg:read"],
                Method::Uql {
                    text: text.to_string(),
                    params: Default::default(),
                    prepare: false,
                    foreign_executions: Default::default(),
                    budget: None,
                },
            )
            .await;
        assert!(response.error.is_none(), "{text}: {response:?}");
        let UqlResult::Rows { rows, .. } = ok::<UqlResult>("Uql", response) else {
            panic!("the statement answers rows");
        };
        let mut ids: Vec<String> = rows.into_iter().map(|row| row.id).collect();
        ids.sort();
        ids
    }

    /// The stored properties of a node, read as a `kg:read` reader of `TENANT`.
    pub async fn properties(&self, id: &str) -> Option<serde_json::Map<String, Value>> {
        let response = self
            .verified(
                TENANT,
                &["kg:read"],
                Method::GetNodeProperties {
                    node_id: id.to_string(),
                },
            )
            .await;
        if response.error.is_some() {
            return None;
        }
        let value: Value = ok("GetNodeProperties", response);
        value.as_object().cloned()
    }
}
