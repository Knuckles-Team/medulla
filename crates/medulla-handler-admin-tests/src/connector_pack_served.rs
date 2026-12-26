//! PA6 served acceptance tests for `Method::ConnectorPack` (pack design §10).
//!
//! Every request goes through the real signed dispatch: envelope verification,
//! per-op policy, the RBAC admin gate, the handler, the Blob CAS and the Agent
//! Library. The harness owns one temporary persist directory per test, so no
//! test can observe another's committed state.

#[cfg(feature = "redb")]
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_server_blob::blob::BlobStateExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use serde::de::DeserializeOwned;
use sha2::{Digest, Sha256};
use tokio::sync::RwLock;

use medulla_catalog_types::{
    connector_pack::ConnectorPackIndex, connector_pack::ConnectorPackOp,
    connector_pack::McpCatalogSnapshotBinding, connector_pack::PackAnnotations,
    connector_pack::PackArchiveRef, connector_pack::PackEntry, connector_pack::PackEntryKind,
    connector_pack::PackProducer, connector_pack::PackRef, connector_pack::PackSection,
    connector_pack::CONNECTOR_PACK_SCHEMA_VERSION,
};
use medulla_method_contract::contract::{BoundedVec, Digest256, ResourceId};

use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackCommitExt;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_protocol_contracts::support_04::Response;
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;
use medulla_server_auth::auth::dispatch_test_on_heap;

mod admin;
#[cfg(all(feature = "jobs", feature = "security", feature = "shacl"))]
mod agent_library_projection;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "shacl",
    feature = "sparql"
))]
mod catalog;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "query",
    feature = "shacl",
    feature = "sparql"
))]
mod catalog_readers;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "query",
    feature = "shacl",
    feature = "sparql"
))]
mod catalog_sql;
mod check_before_lock;
mod concept_lineage;
mod content_model;
mod contract;
mod embedding_set;
mod external_schema;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "shacl",
    feature = "sparql"
))]
mod fleet_pages;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "shacl",
    feature = "sparql"
))]
mod large_pack;
mod model_input_capabilities;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod ontology;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod open_metadata_sync;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod orphan_policy;
#[cfg(feature = "shacl")]
mod outbox;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "shacl",
    feature = "sparql"
))]
mod overview;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod pack_source;
mod previous_release;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod process_sync;
mod scale;
mod schema_in_body;
mod self_served_catalog;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod skill_package_render;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod source_approval;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod source_sync;
mod sql_columns;
mod storage_acceptance;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod surface_tests;
#[cfg(all(feature = "owl", feature = "shacl"))]
mod sync_harness;
#[cfg(all(
    feature = "jobs",
    feature = "owl",
    feature = "shacl",
    feature = "sparql"
))]
mod templates;
#[cfg(all(feature = "jobs", feature = "security", feature = "shacl"))]
mod transaction_rows;
mod undecodable;
mod withdrawal;

const SECRET: &str = "connector-pack-served-fixture-secret"; // sanitizer:ignore
/// The fixed tenant `auth::request_context_policy` expects under `cfg(test)`.
pub(crate) const TENANT: &str = "tenant-shared";
/// The tenant of an instance without sign-in.
const LOCAL: &str = "local";
/// The registered identity of the owner of an instance without sign-in.
pub(crate) const OWNER: &str = "anonymous";
/// The System-role agent the harness isolation registers.
pub(crate) const ADMIN: &str = "pack-served-admin";
/// The second System-role agent the harness isolation registers: it approves what ADMIN queued.
pub(crate) const SECOND_APPROVER: &str = "pack-served-second-approver";

/// A third registered agent of the same tenant: a principal other than the one an approval
/// was issued to, which the verification must refuse by its stored grant.
pub(crate) const OTHER_PRINCIPAL: &str = "pack-served-other";

/// One served engine over a private persist directory.
pub(crate) struct Served {
    dir: tempfile::TempDir,
    pub(crate) state: Arc<RwLock<ServerState>>,
}

/// Request ids and envelope nonces, unique across the whole test process: the
/// transport replay ledger that guards non-mutating reads is process-wide, so
/// two engines counting from one would collide on `nonce already used`.
fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

impl Served {
    pub(crate) fn new() -> Self {
        Self::on(tempfile::tempdir().unwrap())
    }

    /// Another engine on the stores of this one, which is gone.
    pub(crate) fn restarted(self) -> Self {
        let Self { dir, state } = self;
        assert!(Arc::into_inner(state).is_some(), "nothing holds the engine");
        Self::on(dir)
    }

    fn on(dir: tempfile::TempDir) -> Self {
        // The second write-back approver (MEDULLA-DECISION-ENGINE-R615.3) holds admin capability
        // like the admin: the approve op is gated on `admin:decision-head`.
        let isolation = ServerState::test_isolation_for([
            ADMIN.to_string(),
            SECOND_APPROVER.to_string(),
            OTHER_PRINCIPAL.to_string(),
        ]);
        // The three principals are registered System identities: a System identity is a pack
        // administrator with an empty role list (MEDULLA-TYPED-PACKS-R074.1), and the
        // importer binding alone decides which of them imports for a connector.
        let mut state = medulla_server::seams_install::new_state_for_test(SECRET, isolation);
        state.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let blob_dir = dir.path().join("blob");
        std::fs::create_dir_all(&blob_dir).unwrap();
        state.set_blob_cursors(Some(medulla_server_ops::api::ingest::cursors_for_test(
            blob_dir.to_str().unwrap(),
        )));
        Self {
            dir,
            state: Arc::new(RwLock::new(state)),
        }
    }

    /// Give the engine a durable graph backend, as production has: a pack
    /// with schema projects into a `pack__` graph, and graph creation
    /// requires durable persistence. The returned guard holds the ambient
    /// encryption environment still while the backend is open.
    pub(crate) async fn with_graph_persistence(&self) -> medulla_kernel::crypto::TestEnvReadGuard {
        let guard = medulla_kernel::crypto::acquire_test_env_read_lock().await;
        let crypto = medulla_kernel::crypto::AtRestConfig::from_env().expect("the ambient keys");
        self.open_graph_persistence(&crypto).await;
        guard
    }

    /// [`Self::with_graph_persistence`] with a key, which a keyed transaction needs to commit.
    pub(crate) async fn with_sealed_graph_persistence(&self) {
        self.open_graph_persistence(&medulla_kernel::crypto::test_at_rest_config())
            .await;
    }

    async fn open_graph_persistence(&self, crypto: &medulla_kernel::crypto::AtRestConfig) {
        let root = self.dir.path().join("graphs");
        std::fs::create_dir_all(&root).unwrap();
        let backend = medulla_persistence::redb_backend::RedbBackend::open_with_crypto(
            root.to_string_lossy().into_owned(),
            64,
            crypto,
        )
        .expect("open the served graph backend");
        self.state.write().await.persistence = Some(Arc::new(backend));
    }

    /// Send `method` signed as `principal` with `scopes`, under `key`.
    pub(crate) async fn call_as(
        &self,
        principal: &str,
        scopes: &[&str],
        key: &str,
        method: Method,
    ) -> Response {
        self.call_as_on("__commons__", principal, scopes, key, method)
            .await
    }

    /// [`Self::call_as`] against the named request `graph`.
    async fn call_as_on(
        &self,
        graph: &str,
        principal: &str,
        scopes: &[&str],
        key: &str,
        method: Method,
    ) -> Response {
        self.call_as_tenant_on(graph, TENANT, principal, scopes, key, method)
            .await
    }

    /// Send `method` as `tenant`'s already-verified context through the dispatch chokepoint,
    /// skipping the door's expected-tenant check (the fixed test policy admits one tenant), so
    /// a foreign tenant's call reaches the handlers.
    pub(crate) async fn call_verified_as_tenant(
        &self,
        tenant: &str,
        scopes: &[&str],
        method: Method,
    ) -> Response {
        let request = medulla_protocol_types::protocol::Request {
            id: next_id(),
            graph: "__commons__".to_string(),
            auth_token: String::new(),
            agent_id: Some(ADMIN.to_string()),
            method,
            trace_id: None,
        };
        let verified = medulla_server_request_context::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
            ADMIN, tenant, scopes,
        );
        Box::pin(medulla_server_api::api::reentry::dispatch_verified_request(
            &self.state,
            request,
            verified,
        ))
        .await
    }

    pub(crate) async fn call_as_tenant_on(
        &self,
        graph: &str,
        tenant: &str,
        principal: &str,
        scopes: &[&str],
        key: &str,
        method: Method,
    ) -> Response {
        let id = next_id();
        if self.state.read().await.local_anonymous {
            return self
                .call_without_sign_in(graph, principal, key, method)
                .await;
        }
        let request = medulla_server_auth::auth::scoped_test_request_on(
            SECRET,
            id,
            graph,
            method,
            medulla_server_auth::auth::ScopedTestCaller {
                principal,
                tenant,
                scopes,
                nonce: &format!("pack-served-nonce-{id}"),
                idempotency_key: key,
            },
        );
        dispatch_test_on_heap(&self.state, request).await
    }

    /// Send `method` on an instance without sign-in, in the only tenant whose packs it works on: as
    /// its owner, who has no name of their own, for [`ADMIN`], and as the program `principal` else.
    async fn call_without_sign_in(
        &self,
        graph: &str,
        principal: &str,
        key: &str,
        method: Method,
    ) -> Response {
        fn as_local(value: &mut serde_json::Value) {
            match value {
                serde_json::Value::String(text) if text == TENANT => *text = LOCAL.to_string(),
                serde_json::Value::String(text) if text == ADMIN => *text = OWNER.to_string(),
                serde_json::Value::String(text) if *text == persistence_id(ADMIN) => {
                    *text = persistence_id(OWNER);
                }
                serde_json::Value::Array(items) => items.iter_mut().for_each(as_local),
                serde_json::Value::Object(map) => map.values_mut().for_each(as_local),
                _ => {}
            }
        }
        let mut method = serde_json::to_value(method).expect("encode the method");
        as_local(&mut method);
        let request = medulla_protocol_types::protocol::Request {
            id: next_id(),
            graph: graph.to_string(),
            auth_token: String::new(),
            agent_id: (principal != ADMIN).then(|| principal.to_string()),
            method: serde_json::from_value(method).expect("decode the method"),
            trace_id: None,
        };
        use medulla_server_request_context::authority_context::VerifiedRequestContext;
        let sender = if principal == ADMIN {
            VerifiedRequestContext::anonymous_local(Some(key.to_string()))
        } else {
            let scopes = vec!["*".to_string()];
            VerifiedRequestContext::sandbox_tenant(principal, LOCAL, scopes, key.to_string())
        };
        Box::pin(medulla_server_api::api::reentry::dispatch_verified_request(
            &self.state,
            request,
            sender,
        ))
        .await
    }

    /// Send `method` as the admin against the named request `graph`.
    pub(crate) async fn call_on(&self, graph: &str, key: &str, method: Method) -> Response {
        self.call_as_on(graph, ADMIN, &["*"], key, method).await
    }

    /// Send `method` as the System-role admin with every scope.
    pub(crate) async fn call(&self, key: &str, method: Method) -> Response {
        self.call_as(ADMIN, &["*"], key, method).await
    }

    pub(crate) async fn pack(&self, key: &str, op: ConnectorPackOp) -> Response {
        self.call(key, Method::ConnectorPack { op: Box::new(op) })
            .await
    }

    /// [`Self::pack`] as `principal`, a registered identity other than the admin.
    pub(crate) async fn pack_as(
        &self,
        principal: &str,
        key: &str,
        op: ConnectorPackOp,
    ) -> Response {
        self.call_as(
            principal,
            &["*"],
            key,
            Method::ConnectorPack { op: Box::new(op) },
        )
        .await
    }

    /// Upload `archive` through the Blob CAS as the admin and return its blob digest.
    pub(crate) async fn upload(&self, archive: &[u8]) -> String {
        self.upload_as(ADMIN, archive).await
    }

    /// [`Self::upload`] as `principal`: a blob is readable by its uploader alone.
    pub(crate) async fn upload_as(&self, principal: &str, archive: &[u8]) -> String {
        // One identity per upload: re-uploading the same bytes is a new cursor.
        let tag = format!("{}:{}", hex::encode(Sha256::digest(archive)), next_id());
        let cursor: u64 = ok(
            "BlobBegin",
            self.call_as(
                principal,
                &["*"],
                &format!("upload:{tag}:begin"),
                Method::BlobBegin {
                    chunk_size: 1 << 20,
                },
            )
            .await,
        );
        let chunk: serde_json::Value = ok(
            "BlobChunkPut",
            self.call_as(
                principal,
                &["*"],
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
            self.call_as(
                principal,
                &["*"],
                &format!("upload:{tag}:commit"),
                Method::BlobCommit { cursor },
            )
            .await,
        )
    }
}

/// The principal persistence id a verified `principal` is compared under.
pub(crate) fn persistence_id(principal: &str) -> String {
    format!(
        "principal:sha256:{}",
        hex::encode(Sha256::digest(principal.as_bytes()))
    )
}

/// Decode a successful typed result.
pub(crate) fn ok<T: DeserializeOwned>(label: &str, response: Response) -> T {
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

/// The refusal a request must produce.
pub(crate) fn refused(label: &str, response: Response) -> String {
    response
        .error
        .unwrap_or_else(|| panic!("{label} was accepted but must be refused"))
}

/// A request-body context shell; the engine re-binds every field of it.
pub(crate) fn context(
    key: &str,
) -> medulla_agent_types::agent_library::AgentLibraryMutationContext {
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

/// One entry's content, before archive layout.
#[derive(Clone)]
pub(crate) struct Content {
    pub(crate) kind: PackEntryKind,
    pub(crate) uri: String,
    pub(crate) name: String,
    pub(crate) media_type: &'static str,
    pub(crate) body: Vec<u8>,
    pub(crate) input_schema: Option<Vec<u8>>,
    pub(crate) annotations: PackAnnotations,
    pub(crate) references: Vec<PackRef>,
}

/// A well-formed tool whose descriptor says `description`.
pub(crate) fn tool(connector: &str, name: &str, description: &str) -> Content {
    Content {
        kind: PackEntryKind::Tool,
        uri: format!("tool://{connector}/{name}"),
        name: name.to_string(),
        media_type: "application/json",
        body: format!(r#"{{"description":"{description}","name":"{name}"}}"#).into_bytes(),
        input_schema: Some(br#"{"properties":{"q":{"type":"string"}},"type":"object"}"#.to_vec()),
        annotations: PackAnnotations {
            read_only_hint: Some(true),
            ..PackAnnotations::default()
        },
        references: Vec::new(),
    }
}

/// A well-formed skill using `tools`.
pub(crate) fn skill(connector: &str, name: &str, tools: &[&Content]) -> Content {
    let _ = connector;
    Content {
        kind: PackEntryKind::Skill,
        uri: format!("skill://{name}/SKILL.md"),
        name: name.to_string(),
        media_type: "text/markdown",
        body: format!("---\nname: {name}\ndescription: A test skill.\n---\n# {name}\n")
            .into_bytes(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: tools
            .iter()
            .map(|tool| PackRef {
                uri: tool.uri.clone(),
                kind: PackEntryKind::Tool,
            })
            .collect(),
    }
}

pub(crate) fn server(connector: &str) -> Content {
    Content {
        kind: PackEntryKind::McpServer,
        uri: format!("mcp-server://{connector}"),
        name: connector.to_string(),
        media_type: "application/json",
        body: format!(r#"{{"contract_version":"1","instructions":"Test.","name":"{connector}"}}"#)
            .into_bytes(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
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

fn lay_out(archive: &mut Vec<u8>, content: &Content) -> PackEntry {
    let body = section(archive, &content.body);
    let input_schema = content
        .input_schema
        .as_ref()
        .map(|schema| section(archive, schema));
    PackEntry {
        kind: content.kind,
        uri: content.uri.clone(),
        name: content.name.clone(),
        media_type: content.media_type.to_string(),
        body,
        input_schema,
        // A resource entry pins its content schema (the declaration is a JSON object).
        output_schema: (content.kind == PackEntryKind::Resource)
            .then(|| section(archive, br#"{"type":"object"}"#)),
        annotations: content.annotations.clone(),
        references: BoundedVec::new(content.references.clone()).unwrap(),
    }
}

/// A complete, digest-honest pack: its index (archive blob digest still to be
/// filled by the upload) and its archive bytes.
pub(crate) fn build_pack(connector: &str, entries: &[Content]) -> (ConnectorPackIndex, Vec<u8>) {
    build_pack_with_server(connector, &server(connector), entries)
}

/// Use the same archive and digest layout for a changed server contract.
pub(crate) fn build_pack_with_server(
    connector: &str,
    server_content: &Content,
    entries: &[Content],
) -> (ConnectorPackIndex, Vec<u8>) {
    let mut ordered = entries.to_vec();
    ordered.sort_by(|left, right| left.uri.cmp(&right.uri));
    let mut archive = Vec::new();
    let server = lay_out(&mut archive, server_content);
    let entries: Vec<PackEntry> = ordered
        .iter()
        .map(|content| lay_out(&mut archive, content))
        .collect();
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
        pages: medulla_catalog_types::connector_pack::paginate(entries).unwrap(),
        producer: PackProducer {
            name: "pack-served-tests".to_string(),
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

/// Bind `connector` to `principal`'s persistence id.
pub(crate) async fn bind(served: &Served, connector: &str, principal: &str) {
    let key = format!("bind:{connector}:{principal}");
    let _: serde_json::Value = ok(
        "Bind",
        served
            .pack(
                &key,
                ConnectorPackOp::Bind {
                    request: medulla_catalog_types::connector_pack::ConnectorPackBindRequest {
                        context: context(&key),
                        connector: ResourceId::new(connector).unwrap(),
                        importer: principal.to_string(),
                    },
                },
            )
            .await,
    );
}

/// Upload and import one pack as the admin, over `expected_head`.
pub(crate) async fn import(
    served: &Served,
    pack: &(ConnectorPackIndex, Vec<u8>),
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
) -> Response {
    let (mut index, archive) = pack.clone();
    index.archive.blob_digest = served.upload(&archive).await;
    import_uploaded(served, index, expected_head).await
}

/// Approve one held source declaration through the served ConnectorPack op.
#[cfg(all(feature = "owl", feature = "shacl"))]
pub(crate) async fn approve_source(
    served: &Served,
    connector: &str,
    contract_iri: &str,
    resource_uri: &str,
    expected_head: medulla_catalog_types::connector_pack::PackHeadRef,
    contract_digest: Digest256,
) -> Response {
    let key = format!(
        "connector-pack:{connector}:approve-source:{}:{}:{}",
        expected_head.binding_revision, contract_iri, resource_uri
    );
    served
        .pack(
            &key,
            ConnectorPackOp::ApproveSource {
                request:
                    medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalRequest {
                        context: context(&key),
                        connector: ResourceId::new(connector).unwrap(),
                        contract_iri: contract_iri.to_string(),
                        resource_uri: resource_uri.to_string(),
                        expected_head,
                        contract_digest,
                    },
            },
        )
        .await
}

/// Import an already uploaded pack as the admin, over `expected_head`.
pub(crate) async fn import_uploaded(
    served: &Served,
    index: ConnectorPackIndex,
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
) -> Response {
    import_uploaded_with(served, index, expected_head, false).await
}

/// Upload and import one pack as `principal`, over `expected_head`.
pub(crate) async fn import_as(
    served: &Served,
    principal: &str,
    pack: &(ConnectorPackIndex, Vec<u8>),
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
) -> Response {
    let (mut index, archive) = pack.clone();
    index.archive.blob_digest = served.upload_as(principal, &archive).await;
    import_uploaded_by(served, Some(principal), index, expected_head, false).await
}

/// Import an already uploaded pack as the admin, with the mass-withdrawal
/// approval set as given.
pub(crate) async fn import_uploaded_with(
    served: &Served,
    index: ConnectorPackIndex,
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
    allow_mass_withdrawal: bool,
) -> Response {
    import_uploaded_by(served, None, index, expected_head, allow_mass_withdrawal).await
}

/// Import an already uploaded pack as `principal` (the admin when `None`).
async fn import_uploaded_by(
    served: &Served,
    principal: Option<&str>,
    index: ConnectorPackIndex,
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
    allow_mass_withdrawal: bool,
) -> Response {
    let key = format!(
        "connector-pack:{}:import:{}:{}",
        index.connector.as_str(),
        index.pack_digest,
        expected_head
            .as_ref()
            .map_or(0, |head| head.binding_revision)
    );
    let op = ConnectorPackOp::Import {
        request: Box::new(
            medulla_catalog_types::connector_pack::ConnectorPackImportRequest {
                context: context(&key),
                index,
                expected_head,
                allow_mass_withdrawal,
            },
        ),
    };
    match principal {
        Some(principal) => served.pack_as(principal, &key, op).await,
        None => served.pack(&key, op).await,
    }
}

/// Import and require a landed receipt.
pub(crate) async fn imported(
    served: &Served,
    pack: &(ConnectorPackIndex, Vec<u8>),
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
) -> medulla_catalog_types::connector_pack::PackImportReceipt {
    match ok("Import", import(served, pack, expected_head).await) {
        medulla_catalog_types::connector_pack::PackImportResult::Imported { receipt } => *receipt,
        other => panic!("import did not land: {other:?}"),
    }
}

/// [`imported`] as `principal`.
pub(crate) async fn imported_as(
    served: &Served,
    principal: &str,
    pack: &(ConnectorPackIndex, Vec<u8>),
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
) -> medulla_catalog_types::connector_pack::PackImportReceipt {
    match ok(
        "Import",
        import_as(served, principal, pack, expected_head).await,
    ) {
        medulla_catalog_types::connector_pack::PackImportResult::Imported { receipt } => *receipt,
        other => panic!("import did not land: {other:?}"),
    }
}

/// The head a receipt names, for the next compare-and-set import.
pub(crate) fn head_of(
    receipt: &medulla_catalog_types::connector_pack::PackImportReceipt,
) -> medulla_catalog_types::connector_pack::PackHeadRef {
    medulla_catalog_types::connector_pack::PackHeadRef {
        binding_revision: receipt.binding_revision,
        pack_digest: receipt.pack_digest,
    }
}

/// EH-536: a request queued on a busy tenant pack lock gives up when its
/// request is cancelled instead of waiting out the holder.
#[tokio::test]
async fn a_cancelled_waiter_leaves_the_pack_lock_queue() {
    use medulla_server_api::request_scope::scope;
    use medulla_server_api::request_scope::RequestCancel;
    use medulla_server_api::request_scope::CANCELLED;

    use medulla_handler_admin::admin::connector_pack::test_access::tenant_pack_lock;

    let held = tenant_pack_lock("eh536-busy-tenant")
        .await
        .expect("an uncancelled caller takes the free lock");
    let cancel = RequestCancel::new();
    cancel.cancel();
    let waited = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        scope(cancel, tenant_pack_lock("eh536-busy-tenant")),
    )
    .await
    .expect("a cancelled waiter must not wait for the holder");
    let refused = waited.expect_err("the lock is held");
    assert!(refused.starts_with(CANCELLED), "{refused}");
    drop(held);
}

/// The refusal names the running imports of the own tenant with their age, and of no other.
// spec: MEDULLA-TYPED-PACKS-R106.25
#[tokio::test]
async fn a_write_that_is_given_up_names_the_import_it_waited_for() {
    use medulla_handler_admin::admin::connector_pack::test_access::{
        import_lock, tenant_pack_lock,
    };
    use medulla_server_api::request_scope::{scope, RequestCancel};

    let tenant = "a-tenant-with-a-long-import";
    let _other = import_lock("another-busy-tenant", ["elsewhere", "elsewhere"]).await;
    let held = import_lock(tenant, ["slow-api", "slow-server"]).await;
    let cancel = RequestCancel::new();
    let waits = scope(cancel.clone(), tenant_pack_lock(tenant));
    let (waited, ()) = tokio::join!(waits, async {
        tokio::task::yield_now().await;
        cancel.cancel();
    });
    let refused = waited.expect_err("an import runs");
    assert!(refused.contains("connector 'slow-api' for "), "{refused}");
    assert!(!refused.contains("elsewhere"), "{refused}");
    drop(held);
    assert!(tenant_pack_lock(tenant).await.is_ok());
}

/// Reproduce the old planner's server-only commit, leaving published dependent
/// rows and their pins untouched. A fresh served import supplies the canonical
/// server draft; the existing owner commit writes its revision, body holder,
/// membership and receipt atomically. No raw tables or hash stand-ins are used.
pub(crate) async fn seed_server_only_import(
    served: &Served,
    pack: &(ConnectorPackIndex, Vec<u8>),
    previous: &medulla_catalog_types::connector_pack::PackImportReceipt,
) -> medulla_catalog_types::connector_pack::PackImportReceipt {
    use medulla_agent_types::agent_component::{
        AgentComponentEntry, AgentComponentMutationKind, ComponentDependency,
    };
    use medulla_catalog_types::{
        connector_pack::PackArchiveFacts, connector_pack::PackDisposition,
        connector_pack::PackEntryRecord, connector_pack::PackImportRecord,
        connector_pack::PackImportResult, connector_pack::PackProjectionState,
        connector_pack::PackServerRecord, connector_pack::PACK_IMPORT_RECORD_SCHEMA_VERSION,
    };
    use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackCommitPlan;
    use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackComponentCommit;
    use medulla_persistence_records::connector_pack_rows::ConnectorPackBodyHolderRow;
    use medulla_persistence_records::connector_pack_rows::ConnectorPackHolderCommit;

    let index = &pack.0;
    let donor = Served::new();
    bind(&donor, index.connector.as_str(), ADMIN).await;
    imported(&donor, pack, None).await;
    let id = medulla_catalog_types::connector_pack::pack_component_id(
        index.connector.as_str(),
        PackEntryKind::McpServer,
        &index.server.name,
    );
    let donor_store = donor.state.write().await.ensure_agent_library().unwrap();
    let canonical = donor_store.current_component(TENANT, &id).unwrap().unwrap();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let old = store.current_component(TENANT, &id).unwrap().unwrap();
    let mut context = medulla_persistence_records::agent_fixtures::mutation_context(
        &store,
        TENANT,
        "seed-legacy-server-only",
        200,
        0,
        "connector-pack:import",
    );
    context.created_at_ms = old.updated_at_ms + 1;
    let server = AgentComponentEntry::create(
        canonical.as_draft(),
        old.entry_revision + 1,
        AgentLibraryLifecycle::Published,
        old.created_at_ms,
        context.created_at_ms,
    )
    .unwrap();
    let section = &index.server.body;
    let body = medulla_server_blob::blob::engine_bodies::EngineBody {
        sha256: section.sha256,
        body: pack.1[section.offset as usize..(section.offset + section.length) as usize].to_vec(),
    };
    let stored = served
        .state
        .read()
        .await
        .blob_cursors()
        .unwrap()
        .store
        .put_engine_bodies(TENANT, &[body], context.created_at_ms)
        .unwrap()
        .remove(0);
    let holder = ConnectorPackBodyHolderRow {
        engine_manifest_digest: stored.manifest_digest.clone(),
        length: stored.length,
    };
    let record_id = "seed-legacy-server-only-record".to_string();
    let mut members = store
        .connector_pack_members(TENANT, &index.connector)
        .unwrap();
    for member in &mut members {
        member.last_record_id = record_id.clone();
        if member.uri == index.server.uri {
            member.entry_digest =
                medulla_catalog_types::connector_pack::digest::entry_digest(&index.server).unwrap();
            member.entry_revision = server.entry_revision;
            member.definition_digest = server.definition_digest.clone();
            member.body_sha256 = stored.sha256;
            member.engine_manifest_digest = stored.manifest_digest.clone();
            member.body_length = stored.length;
        } else {
            let entry = index
                .all_entries()
                .find(|entry| entry.uri == member.uri)
                .unwrap();
            assert_eq!(
                medulla_catalog_types::connector_pack::digest::entry_digest(entry).unwrap(),
                member.entry_digest,
                "the legacy fixture changes only server content"
            );
        }
    }
    let entries = members
        .iter()
        .map(|member| PackEntryRecord {
            uri: member.uri.clone(),
            kind: member.kind,
            entry_digest: member.entry_digest,
            disposition: if member.uri == index.server.uri {
                PackDisposition::Revised
            } else {
                PackDisposition::Unchanged
            },
            component_id: member.component_id.clone(),
            entry_revision: member.entry_revision,
            definition_digest: member.definition_digest.clone(),
        })
        .collect();
    let record = PackImportRecord {
        schema_version: PACK_IMPORT_RECORD_SCHEMA_VERSION,
        tenant_id: TENANT.to_string(),
        connector: index.connector.clone(),
        binding_revision: previous.binding_revision + 1,
        record_id,
        pack_digest: index.pack_digest,
        content_digest: medulla_catalog_types::connector_pack::digest::pack_content_digest(index)
            .unwrap(),
        catalog: index.catalog.clone(),
        previous_pack_digest: Some(previous.pack_digest),
        server: PackServerRecord {
            name: index.server.name.clone(),
            contract_version: index.server.annotations.contract_version.clone(),
            package_version: index.server_package_version.clone(),
            component: ComponentDependency {
                component_id: id.clone(),
                kind: server.kind,
                definition_digest: server.definition_digest.clone(),
            },
        },
        producer: index.producer.clone(),
        archive: PackArchiveFacts {
            length: index.archive.length,
            sha256: index.archive.sha256,
        },
        importer: context.caller_principal.clone(),
        committed_at_ms: context.created_at_ms,
        pages: medulla_catalog_types::connector_pack::paginate(entries).unwrap(),
        warnings: BoundedVec::new(Vec::new()).unwrap(),
        object_model_shape_digest: None,
        seed: None,
        projection: PackProjectionState::None,
    };
    let plan = ConnectorPackCommitPlan {
        context,
        expected_head: Some(head_of(previous)),
        record,
        members,
        holders: vec![ConnectorPackHolderCommit {
            body_sha256: stored.sha256,
            component_id: id,
            entry_revision: server.entry_revision,
            row: holder,
        }],
        templates: Vec::new(),
        components: vec![ConnectorPackComponentCommit {
            expected_revision: old.entry_revision,
            kind: AgentComponentMutationKind::Publish,
            entry: server,
        }],
        evidence_ttl_ms: 3_600_000,
        release: None,
        release_evidence: None,
        conformance: None,
        proof_justifications: Vec::new(),
    };
    match store.commit_connector_pack(plan).unwrap() {
        PackImportResult::Imported { receipt } => *receipt,
        other => panic!("legacy fixture import did not land: {other:?}"),
    }
}

/// BUG-009: ConnectorPack status answers while another task holds the
/// process-wide `ServerState` lock. Every ConnectorPack call used to take
/// `state.write()` just to clone the open store handle, so a status read queued
/// behind any long state holder; at boot that held the gateway's semantic-content
/// check past its RPC deadline.
#[tokio::test]
async fn status_answers_while_the_server_state_lock_is_held() {
    let served = Served::new();
    bind(&served, "bug009-status", ADMIN).await;
    let held = served.state.read().await;
    let response = tokio::time::timeout(
        std::time::Duration::from_secs(10),
        served.pack(
            "bug009-status-read",
            ConnectorPackOp::Status {
                request: medulla_catalog_types::connector_pack::ConnectorPackStatusRequest {
                    tenant_id: TENANT.to_string(),
                    connector: ResourceId::new("bug009-status").unwrap(),
                    full: true,
                },
            },
        ),
    )
    .await
    .expect("status must not queue on the ServerState write lock");
    drop(held);
    let status: medulla_catalog_types::connector_pack::ConnectorPackStatus = ok("Status", response);
    assert!(status.head.is_none());
}
