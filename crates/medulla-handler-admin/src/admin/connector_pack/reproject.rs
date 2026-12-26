//! Re-drive the graph projection of a connector's current committed pack head.

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_catalog_types::{connector_pack::PackEntryKind, connector_pack::PackProjectionState};
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_handler_admin_schema::admin::connector_pack::reproject::surface;
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionPlan;
#[cfg(all(feature = "blob", feature = "redb", feature = "shacl"))]
use medulla_persistence_catalog_ledgers::connector_pack::projection::PackProjectionBody;
use medulla_protocol_contracts::support_04::Response;
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_server_api::state::ServerState;
#[cfg(all(feature = "blob", feature = "redb", feature = "shacl"))]
use medulla_server_blob::blob::BlobStateExt;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use std::sync::Arc;
use tokio::sync::RwLock;

/// The closed list of projection failure codes the outbox consumer retries
/// (MEDULLA-TYPED-PACKS-R096.1): a body read from the chunk store failed, the
/// projection grant could not be written, or the commit lost a transient race.
/// Every other code is not retryable.
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
pub(crate) const RETRYABLE_PROJECTION_CODES: &[&str] = &[
    "PACK_PROJECTION_BLOB_UNAVAILABLE",
    "PACK_PROJECTION_GRANT_FAILED",
    "PACK_PROJECTION_STORE_BUSY",
];

/// Whether a projection failure carries one of [`RETRYABLE_PROJECTION_CODES`].
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
pub(crate) fn is_retryable_projection_error(error: &str) -> bool {
    let code = error.split_once(':').map_or(error, |(code, _)| code).trim();
    RETRYABLE_PROJECTION_CODES.contains(&code)
}

/// Test seam: for each named connector, the number of its next projection body
/// reads that report the chunk store unavailable. One entry per connector, so
/// tests that inject different connectors never overwrite each other.
#[cfg(all(
    any(test, feature = "test-support"),
    feature = "redb",
    feature = "blob",
    feature = "shacl"
))]
pub static INJECT_BLOB_UNAVAILABLE: std::sync::Mutex<std::collections::BTreeMap<String, u32>> =
    std::sync::Mutex::new(std::collections::BTreeMap::new());

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use crate::connector_pack_projection::failure_words::{names_places, PackTerms};
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_handler_admin_schema::graph_schema::PackProjectionDocuments;
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
use medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionExt;

pub(crate) async fn serve(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest,
) -> Response {
    #[cfg(not(all(feature = "redb", feature = "blob", feature = "shacl")))]
    {
        let _ = (state, verified, request);
        Response::err(
            req_id,
            "ConnectorPack.reproject requires redb, blob and shacl",
        )
    }
    #[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
    {
        serve_with_substrates(state, req_id, verified, request).await
    }
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn serve_with_substrates(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest,
) -> Response {
    let (store, context, plan) =
        match prepare_projection_request(state, req_id, verified, request).await {
            Ok(prepared) => prepared,
            Err(error) => return Response::err(req_id, error),
        };
    match project_head(state, req_id, verified, &store, context.clone(), &plan).await {
        Ok(receipt) => Response::ok(
            req_id,
            ResultPayload::of_ref::<
                medulla_protocol_types::result_contract::storage::ConnectorPackReproject,
            >(&receipt),
        ),
        Err(error) => Response::err(
            req_id,
            record_projection_failure(state, &store, context, &plan, error).await,
        ),
    }
}

/// Project `plan`'s head into its graph and flip the head visible. The caller
/// records a failure. Shared by the admin `Reproject` and the
/// projection worker (PB1): both always project the CURRENT head, so a stale
/// worker can never roll a newer projection back.
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
pub(crate) async fn project_head(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    plan: &ConnectorPackProjectionPlan,
) -> Result<medulla_catalog_types::connector_pack::PackImportReceipt, String> {
    // The one place the pack administration role is defined for every projection path
    // (MEDULLA-TYPED-PACKS-R074.1): the worker and `ConnectorPack.Reproject` both pass here.
    crate::connector_pack_projection::pack_admin::ensure_defined(state)
        .await
        .map_err(|error| format!("PACK_PROJECTION_GRANT_FAILED: {error}"))?;
    // Judged before the schema is read: a pack whose schema is too large still shows its
    // components, and must not show an unbound system prompt with them.
    check_prompts_bound(store, plan)?;
    let documents = materialize_current_projection(state, plan).await?;
    let facts = surface::surface_facts(plan, &documents.ontologies)?;
    let committed = commit_schema_projection(state, req_id, verified, plan, documents).await?;
    let receipt = finish_projection(store, context, plan, committed, facts)?;
    wake_projection_waiters(state, &receipt).await;
    Ok(receipt)
}

/// Wake every `AwaitWatermark` waiting on the pack graph this projection just applied
/// (MEDULLA-DURABLE-KERNEL-R878): the visibility flip lands after the graph commit that
/// already woke the graph's change feed, so the waiter is woken again once it is readable.
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn wake_projection_waiters(
    state: &Arc<RwLock<ServerState>>,
    receipt: &medulla_catalog_types::connector_pack::PackImportReceipt,
) {
    use medulla_server_cdc::cdc::CdcStateExt;
    let PackProjectionState::Applied { graph, .. } = &receipt.projection else {
        return;
    };
    if let Some(hub) = state.read().await.cdc_hub() {
        hub.notifier(graph).notify_waiters();
    }
}

/// A `system` prompt that names no class or capability serves no task: the head is refused
/// `PROMPT_UNBOUND` and its connector's prompts stay out of assembly
/// (MEDULLA-DECISION-ENGINE-R814.4). Every other prompt is unaffected.
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
fn check_prompts_bound(
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    plan: &ConnectorPackProjectionPlan,
) -> Result<(), String> {
    use medulla_agent_types::agent_component::AgentComponentKind;
    for member in plan
        .surface
        .iter()
        .filter(|member| member.kind == PackEntryKind::Prompt)
    {
        let Some(entry) = store.current_component(&plan.tenant_id, &member.component_id)? else {
            continue;
        };
        if entry.kind == AgentComponentKind::SystemPrompt
            && entry.classification.is_empty()
            && entry.declared_capabilities.is_empty()
        {
            return Err(format!(
                "PROMPT_UNBOUND: system prompt `{}` names no class or capability",
                member.component_id
            ));
        }
    }
    Ok(())
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn prepare_projection_request(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    request: medulla_catalog_types::connector_pack::ConnectorPackReprojectRequest,
) -> Result<
    (
        Arc<medulla_persistence_records::agent_library::AgentLibraryStore>,
        medulla_agent_types::agent_library::AgentLibraryMutationContext,
        ConnectorPackProjectionPlan,
    ),
    String,
> {
    if request.context.tenant_id != verified.tenant() {
        return Err(
            "ACCESS_DENIED: connector pack tenant must match verified request tenant".to_string(),
        );
    }
    let store = super::agent_library_store(state).await?;
    let plan =
        store.prepare_connector_pack_projection(&request.context.tenant_id, &request.connector)?;
    let context = medulla_persistence_records::agent_library::context::bind_agent_library_context(
        &store,
        req_id,
        verified,
        request.context,
        "connector-pack:reproject",
        true,
    )?;
    Ok((store, context, plan))
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn materialize_current_projection(
    state: &Arc<RwLock<ServerState>>,
    plan: &ConnectorPackProjectionPlan,
) -> Result<PackProjectionDocuments, String> {
    #[cfg(any(test, feature = "test-support"))]
    {
        use medulla_kernel::lock_recovery::LockRecovery;
        let mut inject = INJECT_BLOB_UNAVAILABLE.lock_or_panic("injected blob failure");
        if let Some(left) = inject.get_mut(plan.connector.as_str()) {
            *left = left.saturating_sub(1);
            if *left == 0 {
                inject.remove(plan.connector.as_str());
            }
            return Err("PACK_PROJECTION_BLOB_UNAVAILABLE: injected chunk store failure".into());
        }
    }
    let blob = state
        .read()
        .await
        .blob_cursors()
        .cloned()
        .ok_or_else(|| "BODY_MISSING: Blob substrate disabled".to_string())?;
    materialize_projection_documents(blob, plan).await
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn commit_schema_projection(
    state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    verified: &VerifiedRequestContext,
    plan: &ConnectorPackProjectionPlan,
    documents: PackProjectionDocuments,
) -> Result<medulla_catalog_schema_types::graph_schema::GraphSchemaCommitted, String> {
    medulla_handler_admin_schema::graph_schema::commit_pack_projection(
        state,
        req_id,
        verified,
        &plan.connector,
        &plan.record_id,
        documents,
        verified.idempotency_key(),
    )
    .await
    .map_err(|error| {
        if projection_error_code(&error) == "BUSY" {
            format!("PACK_PROJECTION_STORE_BUSY: {error}")
        } else {
            error
        }
    })
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
fn finish_projection(
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    plan: &ConnectorPackProjectionPlan,
    committed: medulla_catalog_schema_types::graph_schema::GraphSchemaCommitted,
    surface: Vec<medulla_catalog_types::connector_pack::PackSurfaceFacts>,
) -> Result<medulla_catalog_types::connector_pack::PackImportReceipt, String> {
    let expected_graph = committed.graph;
    let expected_graph_version = committed.graph_version;
    let receipt = store.commit_connector_pack_projection_with_surface(
        context,
        plan,
        PackProjectionState::Applied {
            graph: expected_graph.clone(),
            graph_version: expected_graph_version,
        },
        Some(surface),
    )?;
    match &receipt.projection {
        PackProjectionState::Applied {
            graph,
            graph_version,
        } if graph == &expected_graph && *graph_version == expected_graph_version => Ok(receipt),
        PackProjectionState::Failed { code, .. } => {
            Err(format!("PACK_PROJECTION_PREVIOUSLY_FAILED: {code}"))
        }
        _ => {
            Err("CORRUPT_MUTATION_LEDGER: reproject replay result differs from graph commit".into())
        }
    }
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn record_projection_failure(
    state: &Arc<RwLock<ServerState>>,
    store: &medulla_persistence_records::agent_library::AgentLibraryStore,
    context: medulla_agent_types::agent_library::AgentLibraryMutationContext,
    plan: &ConnectorPackProjectionPlan,
    error: String,
) -> String {
    let failed = crate::connector_pack_projection::worker::RetryAt::now().failed(
        &plan.connector,
        &error,
        &pack_terms(state, plan, &error).await,
    );
    match store.fail_connector_pack_projection(context, plan, failed) {
        Ok(_) => error,
        Err(persistence) => format!(
            "{error}; connector pack projection failure state was not persisted: {persistence}"
        ),
    }
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
async fn materialize_projection_documents(
    blob: Arc<medulla_server_blob::blob::BlobCursors>,
    plan: &ConnectorPackProjectionPlan,
) -> Result<PackProjectionDocuments, String> {
    let store = Arc::clone(&blob.store);
    let tenant_id = plan.tenant_id.clone();
    let bodies = plan.bodies.clone();
    let (mut documents, declaration) =
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            projection_documents_from_store(store.as_ref(), &tenant_id, &bodies)
        })
        .await
        .map_err(|error| format!("connector pack projection body task failed: {error}"))??;
    documents.seed_receipt = plan.seed.clone();
    documents.surface =
        surface::surface_triples(plan, &documents.ontologies, declaration.as_deref())?;
    Ok(documents)
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
fn projection_documents_from_store(
    store: &dyn medulla_server_blob::blob::store::ChunkStore,
    tenant_id: &str,
    bodies: &[PackProjectionBody],
) -> Result<(PackProjectionDocuments, Option<String>), String> {
    let mut declaration = None;
    let mut shapes = Vec::new();
    let mut ontologies = Vec::new();
    let mut crosswalks = Vec::new();
    let mut seed = Vec::new();
    let mut seed_length = 0usize;
    let mut external_schemas = Vec::new();
    let mut external_length = 0usize;
    let mut shapes_length = 0usize;
    let mut ontology_length = 0usize;
    let mut crosswalk_length = 0usize;
    for body in bodies {
        let bytes = medulla_server_blob::blob::engine_bodies::read_engine_body(
            store,
            tenant_id,
            &body.engine_manifest_digest,
            body.body_sha256,
            body.length,
        )
        .map_err(blob_read_failure)?;
        let text = std::str::from_utf8(&bytes)
            .map_err(|_| "BODY_MISSING: projected schema body is not UTF-8".to_string())?;
        let (target, total_length) = match body.kind {
            PackEntryKind::Ontology => (&mut ontologies, &mut ontology_length),
            PackEntryKind::Shapes => (&mut shapes, &mut shapes_length),
            PackEntryKind::Crosswalk => (&mut crosswalks, &mut crosswalk_length),
            PackEntryKind::SeedPart => (&mut seed, &mut seed_length),
            PackEntryKind::ExternalSchema => (&mut external_schemas, &mut external_length),
            PackEntryKind::Resource
                if body.uri
                    == medulla_persistence_catalog_ledgers::connector_pack::CONNECTOR_DECLARATION_URI =>
            {
                declaration = Some(text.to_string());
                continue;
            }
            _ => {
                return Err("CORRUPT_CONNECTOR_PACK: projection contains a non-schema body".into())
            }
        };
        // The seed has its own bound (MEDULLA-TYPED-PACKS-R104.2); the bound of a
        // schema document counts vocabulary only.
        let bound = if body.kind == PackEntryKind::SeedPart {
            medulla_handler_admin_schema::admin::connector_pack::seed::MAX_SEED_BYTES
        } else {
            medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES
        };
        push_schema_document(target, total_length, &body.uri, text, bound)?;
        if matches!(body.kind, PackEntryKind::Ontology | PackEntryKind::Shapes) {
            // The bound judges the author's bytes; the graph gets the document as admitted.
            let read =
                medulla_handler_admin_pack_validation::admin::connector_pack::admitted::admitted_text(text)
                    .map_err(|error| {
                        format!("ATTACH_PACK_SCHEMA_INVALID: {}: {error}", body.uri)
                    })?;
            if let Some(document) = target.last_mut() {
                document.body = Arc::from(read);
            }
        }
    }
    Ok((
        PackProjectionDocuments {
            shapes,
            ontologies,
            crosswalks,
            external_schemas,
            seed,
            seed_receipt: None,
            surface: None,
        },
        declaration,
    ))
}

/// A body read that failed without its own stable code is a chunk store
/// failure, which is retryable; a coded failure (`BODY_MISSING`, a digest
/// mismatch) keeps its code and is not.
#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
fn blob_read_failure(error: String) -> String {
    if projection_error_code(&error) == "PACK_PROJECTION_FAILED" {
        format!("PACK_PROJECTION_BLOB_UNAVAILABLE: {error}")
    } else {
        error
    }
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
fn push_schema_document(
    target: &mut Vec<medulla_handler_admin_schema::graph_schema::PackSchemaDocument>,
    total_length: &mut usize,
    uri: &str,
    document: &str,
    bound: usize,
) -> Result<(), String> {
    let length = total_length
        .checked_add(document.len())
        .ok_or_else(|| "SCHEMA_SOURCES_TOO_LARGE: pack schema length overflow".to_string())?;
    if length > bound {
        return Err(format!(
            "SCHEMA_SOURCES_TOO_LARGE: pack schema has at least {length} bytes with '{uri}'; \
             maximum is {bound}"
        ));
    }
    target.push(
        medulla_handler_admin_schema::graph_schema::PackSchemaDocument {
            uri: uri.to_string(),
            body: Arc::from(document),
        },
    );
    *total_length = length;
    Ok(())
}

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
/// The terms `plan`'s pack brought, read when the words for `error` name places in it.
pub(crate) async fn pack_terms(
    state: &Arc<RwLock<ServerState>>,
    plan: &ConnectorPackProjectionPlan,
    error: &str,
) -> PackTerms {
    let mut terms = PackTerms::default();
    if !names_places(&projection_error_code(error)) {
        return terms;
    }
    plan.bodies
        .iter()
        .for_each(|body| terms.add(body.uri.as_str()));
    plan.surface
        .iter()
        .for_each(|member| terms.add(member.component_id.as_str()));
    if let Ok(documents) = materialize_current_projection(state, plan).await {
        let turtle = [&documents.ontologies, &documents.shapes, &documents.seed];
        for document in turtle.into_iter().flatten() {
            if let Ok(triples) = medulla_rdf::mapping::parse_turtle_for_composition(&document.body)
            {
                terms.add_triples(&triples);
            }
        }
    }
    terms
}

#[cfg(all(feature = "blob", feature = "redb", feature = "shacl"))]
pub(crate) fn projection_error_code(error: &str) -> String {
    let code = error.split_once(':').map_or(error, |(code, _)| code).trim();
    if code.is_empty()
        || code.len() > 256
        || !code
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_')
    {
        "PACK_PROJECTION_FAILED".to_string()
    } else {
        code.to_string()
    }
}

#[cfg(all(test, feature = "redb", feature = "blob", feature = "shacl"))]
mod tests {
    use super::*;
    use medulla_method_contract::contract::Digest256;
    use medulla_server_blob::blob::engine_bodies::EngineBody;
    use medulla_server_blob::blob::store::ChunkStore as _;
    use sha2::{Digest as _, Sha256};

    fn body(bytes: &[u8]) -> EngineBody {
        EngineBody {
            sha256: Digest256::from_bytes(Sha256::digest(bytes).into()),
            body: bytes.to_vec(),
        }
    }

    #[test]
    fn engine_owned_schema_bodies_materialize_by_kind() {
        let store = medulla_server_blob::blob::store::RedbChunkStore::open_temp().unwrap();
        let ontology = body(b"<urn:Class> a <urn:Ontology> .");
        let shapes = body(b"<urn:Shape> a <urn:NodeShape> .");
        let stored = store
            .put_engine_bodies("tenant-a", &[ontology.clone(), shapes.clone()], 1)
            .unwrap();
        let pointers = vec![
            PackProjectionBody {
                uri: "ontology://demo/schema.ttl".into(),
                kind: PackEntryKind::Ontology,
                body_sha256: ontology.sha256,
                engine_manifest_digest: stored[0].manifest_digest.clone(),
                length: stored[0].length,
            },
            PackProjectionBody {
                uri: "shapes://demo/schema.ttl".into(),
                kind: PackEntryKind::Shapes,
                body_sha256: shapes.sha256,
                engine_manifest_digest: stored[1].manifest_digest.clone(),
                length: stored[1].length,
            },
        ];
        let (documents, declaration) =
            projection_documents_from_store(&store, "tenant-a", &pointers).unwrap();
        assert!(declaration.is_none());
        assert_eq!(documents.ontologies.len(), 1);
        assert_eq!(documents.shapes.len(), 1);
    }

    #[test]
    fn missing_engine_body_fails_closed() {
        let store = medulla_server_blob::blob::store::RedbChunkStore::open_temp().unwrap();
        let pointer = PackProjectionBody {
            uri: "ontology://demo/missing.ttl".into(),
            kind: PackEntryKind::Ontology,
            body_sha256: Digest256::from_bytes([7; 32]),
            engine_manifest_digest: "0".repeat(64),
            length: 12,
        };
        let error = projection_documents_from_store(&store, "tenant-a", &[pointer]).unwrap_err();
        assert!(error.starts_with("BODY_MISSING:"), "{error}");
    }

    #[test]
    fn documents_keep_file_local_blank_node_scopes_and_aggregate_bound() {
        let mut documents = Vec::new();
        let mut length = 0;
        let schema_bound = medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES;
        push_schema_document(
            &mut documents,
            &mut length,
            "ontology://demo/a.ttl",
            "_:b0 <urn:p> <urn:a> .",
            schema_bound,
        )
        .unwrap();
        push_schema_document(
            &mut documents,
            &mut length,
            "ontology://demo/b.ttl",
            "_:b0 <urn:p> <urn:b> .",
            schema_bound,
        )
        .unwrap();
        assert_eq!(documents.len(), 2);
        assert_ne!(documents[0].uri, documents[1].uri);
        assert!(documents.iter().all(|doc| doc.body.starts_with("_:b0")));
        let oversized =
            "x".repeat(medulla_catalog_schema_types::graph_schema::MAX_SCHEMA_DOCUMENT_BYTES + 1);
        let mut oversized_docs = Vec::new();
        let mut oversized_length = 0;
        assert!(push_schema_document(
            &mut oversized_docs,
            &mut oversized_length,
            "ontology://demo/large.ttl",
            &oversized,
            schema_bound
        )
        .is_err());
        // The same length is a valid seed: it is measured against the seed bound.
        let mut seed_length = 0;
        push_schema_document(
            &mut Vec::new(),
            &mut seed_length,
            "seed://catalog",
            &oversized,
            medulla_handler_admin_schema::admin::connector_pack::seed::MAX_SEED_BYTES,
        )
        .unwrap();
        assert_eq!(seed_length, oversized.len());
    }

    #[test]
    fn failure_codes_are_stable_and_bounded() {
        assert_eq!(
            projection_error_code("SCHEMA_SOURCE_REGRESSION: stale"),
            "SCHEMA_SOURCE_REGRESSION"
        );
        assert_eq!(
            projection_error_code("unstructured failure"),
            "PACK_PROJECTION_FAILED"
        );
    }
}

/// Doors the served tests in `medulla-handler-admin-tests` use to reach crate-private items.
#[cfg(all(
    any(test, feature = "test-support"),
    feature = "redb",
    feature = "blob",
    feature = "shacl"
))]
pub mod test_access {
    pub use super::INJECT_BLOB_UNAVAILABLE;

    /// The closed list of retryable projection failure codes.
    pub const RETRYABLE_PROJECTION_CODES: &[&str] = super::RETRYABLE_PROJECTION_CODES;

    /// Whether a projection failure carries a retryable code.
    pub fn is_retryable_projection_error(error: &str) -> bool {
        super::is_retryable_projection_error(error)
    }
}
