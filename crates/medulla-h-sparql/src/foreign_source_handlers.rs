//! Query-federation handlers (CONCEPT:MEDULLA-KG.query.query-federation, Lane P).
//!
//! `RegisterForeignSource` records a named EXTERNAL source (a remote medulla
//! engine or an HTTP/JSON API — [`medulla_query_types::wire::ForeignSourceSpec`]) in the
//! owner-scoped [`medulla_server_api::api::query_txn::foreign_catalog::ForeignSourceCatalog`] on
//! `ServerState`, under the caller's VERIFIED owner — tenant+principal (EH-373). The actual
//! cross-engine / HTTP fetch is driven by the unified-query handlers: an inline-spec
//! `Op::ForeignScan` resolves itself, and a `Named` `Op::ForeignScan` / an `Op::Foreign`
//! (the UQL `FOREIGN "<name>"` marker) resolves through the registry
//! `ForeignSourceCatalog::registry_for` builds from the caller's own entries only
//! (CONCEPT:MEDULLA-KG.query.closure-backed-source). One principal can therefore neither use
//! nor overwrite another principal's registration, even under the same name (one engine
//! is bound to one tenant; the tenant stays inside the owner key). Rows a foreign
//! source returns are not RLS-filtered. A lightweight, non-blocking insert — no
//! off-reactor work needed.

use medulla_catalog_source_types::source_refusals::{refusal_of_read, with_source};
use medulla_catalog_types::foreign_read::{
    ForeignReadAbortRequest, ForeignReadChunkRequest, ForeignReadCompleteRequest,
    ForeignReadOpenRequest, ForeignReadSubmission, ForeignReadSubmissionEvidence,
    FOREIGN_READ_SCHEMA_VERSION,
};
#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_result_types::source_query::{
    SourceQueryApprovalCheck, SourceQueryApprovalValidity, SourceQueryError, SourceQueryStep,
};
use medulla_server_api::source_query_authority::source_query_authority;
use medulla_server_auth::access::OwnerScopedCall;
use medulla_server_ops::api::query_txn::ForeignStateExt;
use medulla_work_types_orchestration::control_lease::ControlLeaseStatus;
use medulla_work_types_orchestration::source_query_approval::{
    source_query_refusal, SourceQueryApprovalGrant, SOURCE_QUERY_APPROVAL_GRANT_KEY,
    SOURCE_QUERY_APPROVAL_KIND,
};

/// Where a registration writes its `MetadataContract` (MEDULLA-UNIFIED-DATA-PLANE-R038.2.1): the
/// request's graph, through the same durable mutation path as every other graph write.
pub struct ContractWriteTarget<'a> {
    pub core: &'a std::sync::Arc<medulla_graph_core::graph::GraphCore>,
    pub persistence:
        Option<&'a std::sync::Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    pub graph: &'a str,
    pub principal: Option<&'a str>,
    pub tenant_scope: &'a str,
    /// The verified request context: its tenant keys the approval lease a source-query
    /// verification reads, and its authority is recomputed against the stored grant
    /// (MEDULLA-FEDERATED-QUERY-R085.3).
    pub verified_context:
        &'a medulla_server_api_knob_config::authority_context::VerifiedRequestContext,
    /// The engine clock a lease's liveness is judged on (MEDULLA-FEDERATED-QUERY-R085.3); a
    /// proof hands a manual clock, production hands the engine clock.
    pub clock: &'a dyn medulla_types::clock::Clock,
}

/// The `vg:MetadataContract` class every registered source's discovery writes.
const METADATA_CONTRACT_CLASS: &str =
    "https://knuckles-team.github.io/ontology/virtual-graph#MetadataContract";

/// The graph node id of `owner_scope`'s contract for source `name`: a digest, so no name or
/// scope text can shape the id.
pub fn contract_node_id(owner_scope: &str, name: &str) -> String {
    use sha2::{Digest, Sha256};
    let mut digest = Sha256::new();
    digest.update((owner_scope.len() as u64).to_be_bytes());
    digest.update(owner_scope.as_bytes());
    digest.update(name.as_bytes());
    format!("vg-contract:{}", hex::encode(digest.finalize()))
}

/// The contract stored for `node_id`, if the graph holds one.
fn stored_contract(
    core: &medulla_graph_core::graph::GraphCore,
    node_id: &str,
) -> Option<medulla_catalog_source_types::metadata_acceleration::MetadataContract> {
    let blob = core.get_node_properties(node_id)?;
    let value: serde_json::Value = rmp_serde::from_slice(&blob).ok()?;
    Some(
        medulla_catalog_source_types::metadata_acceleration::MetadataContract {
            source_kind: value.get("source_kind")?.as_str()?.to_string(),
            source_name: value.get("source_name")?.as_str()?.to_string(),
            schema_version: u32::try_from(value.get("schema_version")?.as_u64()?).ok()?,
            content_hash: value.get("content_hash")?.as_str()?.to_string(),
        },
    )
}

/// Write `contract` as one `AddNode` MutationBatch. A contract unchanged since the stored one is
/// not rewritten.
async fn write_contract(
    target: &ContractWriteTarget<'_>,
    req_id: u64,
    owner: &medulla_server_api_knob_config::carrier::CarrierAuthority,
    node_id: String,
    contract: &medulla_catalog_source_types::metadata_acceleration::MetadataContract,
    stored: Option<&medulla_catalog_source_types::metadata_acceleration::MetadataContract>,
) -> Result<(), String> {
    if stored == Some(contract) {
        return Ok(());
    }
    let failed = |detail: String| {
        format!(
            "{}: {detail}",
            medulla_types_contract::contract::ServerErrorCode::DiscoveryContractWriteFailed
        )
    };
    let properties = serde_json::json!({
        "type": "MetadataContract",
        "rdf_type": METADATA_CONTRACT_CLASS,
        "source_kind": contract.source_kind,
        "source_name": contract.source_name,
        "schema_version": contract.schema_version,
        "content_hash": contract.content_hash,
        "_owner": owner.agent_id(),
        "_visibility": "private",
    });
    let properties_msgpack = rmp_serde::to_vec_named(&properties)
        .map_err(|error| failed(format!("contract encoding failed: {error}")))?;
    let method = Method::AddNode {
        node_id,
        properties_msgpack,
    };
    let batch_id = medulla_server_api::batch_compile::opaque_request_key(
        "foreign-contract",
        target.graph,
        req_id,
        &method,
    );
    medulla_server_mutation::mutation_batch::commit_internal_graph_methods_with_nonce(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            target.persistence,
            target.core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: req_id,
                principal: target.principal,
            },
            medulla_server_mutation::mutation_batch::CommitScope {
                tenant: target.tenant_scope,
                graph: target.graph,
            },
            &batch_id,
            vec![method],
            &ResultPayload::Bool(true),
        ),
    )
    .await
    .map(|_| ())
    .map_err(failed)
}

/// `SOURCE_NOT_FOUND` for a source the caller cannot see (MEDULLA-UNIFIED-DATA-PLANE-R765):
/// unregistered and unshared look alike, so a refusal reveals nothing.
fn source_not_found(req_id: u64, name: &str) -> Response {
    Response::err(
        req_id,
        format!(
            "{}: no source {name} is visible to the caller",
            medulla_source_types::foreign_source_catalog::SOURCE_NOT_FOUND
        ),
    )
}

/// Who changes the shares of a source, for the audit entry.
fn share_actor<'a>(
    owner: &'a medulla_server_api_knob_config::carrier::CarrierAuthority,
    target: &ContractWriteTarget<'_>,
) -> medulla_server_ops::api::query_txn::foreign_share::ShareActor<'a> {
    medulla_server_ops::api::query_txn::foreign_share::ShareActor {
        principal: owner.agent_id(),
        now_ms: target.clock.now_ms(),
        tenant: Some(target.verified_context.tenant().to_string()),
    }
}

/// The checks a share or unshare passes before it changes anything: the source is visible to
/// the caller (`SOURCE_NOT_FOUND`), the caller owns it (`SOURCE_OWNER_REQUIRED`) and the
/// grantee list is within bounds.
fn check_share_request(
    catalog: &medulla_server_ops::api::query_txn::foreign_catalog::ForeignSourceCatalog,
    isolation: &medulla_isolation::isolation::IsolationLayer,
    owner: &medulla_server_api_knob_config::carrier::CarrierAuthority,
    name: &str,
    grantees: &[String],
) -> Result<String, String> {
    use {
        medulla_source_types::foreign_source_catalog::MAX_SHARE_GRANTEES,
        medulla_source_types::foreign_source_catalog::SOURCE_NOT_FOUND,
        medulla_source_types::foreign_source_catalog::SOURCE_OWNER_REQUIRED,
    };
    if let Some(registered_by) = catalog.registered_by(owner, name) {
        if grantees.is_empty() || grantees.len() > MAX_SHARE_GRANTEES {
            return Err(format!(
                "INVALID_ARGUMENT: a share names 1 to {MAX_SHARE_GRANTEES} principals"
            ));
        }
        return Ok(registered_by);
    }
    // A source the caller can address only through a share is visible, not owned.
    Err(
        if catalog.visible_source(owner, isolation, name).is_some() {
            format!("{SOURCE_OWNER_REQUIRED}: only the owner of {name} may change its sharing")
        } else {
            format!("{SOURCE_NOT_FOUND}: no source {name} is visible to the caller")
        },
    )
}

/// Try to handle a federation method. `Ok(resp)` = handled; `Err(method)` = not mine.
// Err(Method) is the router's by-value fall-through; boxing allocates per unclaimed request (precedent: medulla-h-compute's router modules).
#[allow(clippy::result_large_err)]
pub async fn try_handle(
    call: OwnerScopedCall<'_>,
    method: Method,
    target: &ContractWriteTarget<'_>,
) -> Result<Response, Method> {
    let req_id = call.req_id;
    match method {
        Method::RegisterForeignSource {
            name,
            source,
            quota,
            acceleration,
        } => {
            let owner = match call.owner("RegisterForeignSource") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            if let Err(error) =
                medulla_federation_engine::federation::validate_column_mapping(&source)
            {
                return Ok(Response::err(req_id, error));
            }
            // MEDULLA-UNIFIED-DATA-PLANE-R038.2.2: the policy is validated before anything is
            // written; a predicate on a source without copy refuses COPY_CAPABILITY_MISSING.
            if let Some(policy) = &acceleration {
                if let Err(refusal) =
                    medulla_catalog_source_types::metadata_acceleration::validate_policy(policy)
                {
                    return Ok(Response::err(req_id, refusal.0));
                }
            }
            // MEDULLA-UNIFIED-DATA-PLANE-R038.2.1: discovery reads catalog metadata only and runs
            // before anything is registered, so an unreachable source leaves no catalog entry.
            let node_id = contract_node_id(owner.owner_scope(), &name);
            let stored = stored_contract(target.core, &node_id);
            let discovery_allow =
                medulla_federation_engine::federation_ssrf::OutboundAllow::from_entries(
                    call.state.read().await.federation_allow.iter().cloned(),
                );
            let contract =
                match medulla_server_ops::api::query_txn::foreign_discovery::discover_source(
                    &name,
                    &source,
                    stored.as_ref(),
                    &discovery_allow,
                )
                .await
                {
                    Ok(contract) => contract,
                    Err(refusal) => return Ok(Response::err(req_id, refusal.to_string())),
                };
            // EH-378: provision the source's share role (assigned to nobody) under the
            // same write lock as the registration, so a registered source always has one.
            let mut s = call.state.write().await;
            // Another agent of the same principal takes the name over: the earlier agent's source
            // is gone, so its shares end here as in a detach.
            if let Some(earlier) = s
                .foreign_sources()
                .registered_by(&owner, &name)
                .filter(|earlier| earlier != owner.agent_id())
            {
                if let Err(error) = medulla_server_ops::api::query_txn::foreign_share::end_shares(
                    &mut s.isolation,
                    &earlier,
                    &name,
                    share_actor(&owner, target),
                ) {
                    return Ok(Response::err(req_id, error));
                }
            }
            if let Err(error) =
                medulla_server_ops::api::query_txn::foreign_share::provision_share_role(
                    &mut s.isolation,
                    owner.agent_id(),
                    &name,
                )
            {
                return Ok(Response::err(req_id, error));
            }
            // MEDULLA-UNIFIED-DATA-PLANE-R031.2: a registration without a quota takes the
            // resolved `foreign.default_quota.*` knobs.
            let knobs = medulla_server_api_knob_config::knob_config::knobs();
            let quota = quota.unwrap_or(
                medulla_catalog_source_types::consolidation_isolation::SourceQuota {
                    max_concurrent: u32::try_from(knobs.foreign_default_quota_max_concurrent)
                        .unwrap_or(u32::MAX),
                    max_rows: knobs.foreign_default_quota_max_rows,
                    max_wall_ms: knobs.foreign_default_quota_max_wall_ms,
                },
            );
            let catalog = s.foreign_sources();
            let prior = catalog.prior_registration(&owner, &name);
            if let Err(error) = catalog.register(&owner, name.clone(), source, quota, acceleration)
            {
                return Ok(Response::err(req_id, error));
            }
            drop(s);
            // The contract is written in the same call as the catalog insert; when the durable
            // write fails the insert is undone and the registration is refused.
            if let Err(error) =
                write_contract(target, req_id, &owner, node_id, &contract, stored.as_ref()).await
            {
                catalog.restore_registration(&owner, &name, prior);
                return Ok(Response::err(req_id, error));
            }
            // MEDULLA-UNIFIED-DATA-PLANE-R014.2.3: registration is the synchronous record
            // write above. A MySQL or MariaDB source is probed by a separate job, whose
            // outcome is the source's probe state, so nothing here waits for it.
            #[cfg(feature = "federation-sql")]
            if catalog.needs_catalog_probe(&owner, &name) {
                let owner_scope = owner.owner_scope().to_string();
                let probed = name.clone();
                tokio::spawn(async move {
                    let _ = catalog.run_catalog_probe(&owner_scope, &probed).await;
                });
            }
            Ok(Response::ok(
                req_id,
                ResultPayload::scalar::<
                    medulla_protocol_types_result_contract::result_contract::cluster::RegisterForeignSource,
                >(name),
            ))
        }
        Method::ListForeignSources {} => {
            let owner = match call.owner("ListForeignSources") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let s = call.state.read().await;
            let views = s.foreign_sources().visible_sources(&owner, &s.isolation);
            Ok(Response::ok(
                req_id,
                ResultPayload::of::<
                    medulla_protocol_types_result_contract::result_contract::cluster::ListForeignSources,
                >(views),
            ))
        }
        Method::GetForeignSource { name } => {
            let owner = match call.owner("GetForeignSource") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let s = call.state.read().await;
            match s
                .foreign_sources()
                .visible_source(&owner, &s.isolation, &name)
            {
                Some(view) => Ok(Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_types_result_contract::result_contract::cluster::GetForeignSource,
                    >(view),
                )),
                None => Ok(source_not_found(req_id, &name)),
            }
        }
        // Visibility is re-checked on every probe: a revoked grantee gets `SOURCE_NOT_FOUND`
        // on its next call, never a stale state.
        Method::ProbeForeignSource { name } => {
            let owner = match call.owner("ProbeForeignSource") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let s = call.state.read().await;
            match s
                .foreign_sources()
                .visible_source(&owner, &s.isolation, &name)
            {
                Some(view) => Ok(Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_types_result_contract::result_contract::cluster::ProbeForeignSource,
                    >(
                        medulla_source_types::foreign_source_catalog::ForeignSourceProbe {
                            name: view.name,
                            probe_state: view.probe_state,
                        },
                    ),
                )),
                None => Ok(source_not_found(req_id, &name)),
            }
        }
        Method::ShareForeignSource { name, grantees } => {
            let owner = match call.owner("ShareForeignSource") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let mut s = call.state.write().await;
            let registered_by = match check_share_request(
                &s.foreign_sources(),
                &s.isolation,
                &owner,
                &name,
                &grantees,
            ) {
                Ok(registered_by) => registered_by,
                Err(error) => return Ok(Response::err(req_id, error)),
            };
            if let Err(error) = medulla_server_ops::api::query_txn::foreign_share::share_source(
                &mut s.isolation,
                &registered_by,
                &name,
                &grantees,
                share_actor(&owner, target),
            ) {
                return Ok(Response::err(req_id, error));
            }
            Ok(Response::ok(
                req_id,
                ResultPayload::scalar::<
                    medulla_protocol_types_result_contract::result_contract::cluster::ShareForeignSource,
                >(name),
            ))
        }
        Method::UnshareForeignSource { name, grantees } => {
            let owner = match call.owner("UnshareForeignSource") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let mut s = call.state.write().await;
            let registered_by = match check_share_request(
                &s.foreign_sources(),
                &s.isolation,
                &owner,
                &name,
                &grantees,
            ) {
                Ok(registered_by) => registered_by,
                Err(error) => return Ok(Response::err(req_id, error)),
            };
            if let Err(error) = medulla_server_ops::api::query_txn::foreign_share::unshare_source(
                &mut s.isolation,
                &registered_by,
                &name,
                &grantees,
                share_actor(&owner, target),
            ) {
                return Ok(Response::err(req_id, error));
            }
            Ok(Response::ok(
                req_id,
                ResultPayload::scalar::<
                    medulla_protocol_types_result_contract::result_contract::cluster::UnshareForeignSource,
                >(name),
            ))
        }
        // MEDULLA-UNIFIED-DATA-PLANE-R769: the owner's own registration goes; every other
        // answer (not owned, shared to the caller, never registered) is the same success.
        Method::ForeignSourceDetach { name } => {
            let owner = match call.owner("ForeignSourceDetach") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let mut s = call.state.write().await;
            // MEDULLA-UNIFIED-DATA-PLANE-R769: the shares end first, durably and under the lock
            // of the removal, so no source of this name is ever seen by an earlier grantee. The
            // catalog is empty after a restart; the shares under the caller's own name end then.
            let catalog = s.foreign_sources();
            let registered_by = catalog
                .registered_by(&owner, &name)
                .unwrap_or_else(|| owner.agent_id().to_string());
            if let Err(error) = medulla_server_ops::api::query_txn::foreign_share::end_shares(
                &mut s.isolation,
                &registered_by,
                &name,
                share_actor(&owner, target),
            ) {
                return Ok(Response::err(req_id, error));
            }
            catalog.detach(&owner, &name);
            drop(s);
            Ok(Response::ok(
                req_id,
                ResultPayload::scalar::<
                    medulla_protocol_types_result_contract::result_contract::cluster::ForeignSourceDetach,
                >(name),
            ))
        }
        // MEDULLA-UNIFIED-DATA-PLANE-R770: counts and a sampled-key digest over the caller's
        // own registry (own sources and exact shares only). The full fetch blocks on the
        // source, so it runs off the reactor with no state lock held.
        Method::ForeignSourceParity {
            name,
            tables,
            sample,
        } => {
            let owner = match call.owner("ForeignSourceParity") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            if let Err(error) = medulla_server_ops::api::query_txn::foreign_parity::validate_request(
                &tables, sample,
            ) {
                return Ok(Response::err(req_id, error));
            }
            let registry = {
                let s = call.state.read().await;
                s.foreign_sources()
                    .registry_for(&owner, &s.isolation)
                    .into_registry()
            };
            let source = name.clone();
            let answer = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
                medulla_server_ops::api::query_txn::foreign_parity::parity(
                    &registry, &source, &tables, sample,
                )
            })
            .await;
            match answer {
                Ok(Ok(answer)) => Ok(Response::ok(
                    req_id,
                    ResultPayload::of::<
                        medulla_protocol_types_result_contract::result_contract::cluster::ForeignSourceParity,
                    >(answer),
                )),
                Ok(Err(error)) => Ok(Response::err(req_id, error)),
                Err(error) => Ok(Response::err(
                    req_id,
                    format!("INTERNAL: the parity read of {name} did not finish: {error}"),
                )),
            }
        }
        Method::RegisterGraphView {
            name,
            view,
            mapping,
            tables,
            sources,
        } => {
            let owner = match call.owner("RegisterGraphView") {
                Ok(owner) => owner,
                Err(refusal) => return Ok(*refusal),
            };
            let s = call.state.read().await;
            let registered = s.foreign_sources().views().register(
                &owner,
                name.clone(),
                medulla_server_ops::api::query_txn::foreign_catalog::RegisteredGraphView {
                    view,
                    mapping,
                    tables,
                    sources,
                },
            );
            drop(s);
            match registered {
                Ok(()) => Ok(Response::ok(
                    req_id,
                    ResultPayload::scalar::<
                        medulla_protocol_types_result_contract::result_contract::cluster::RegisterGraphView,
                    >(name),
                )),
                Err(error) => Ok(Response::err(req_id, error)),
            }
        }
        Method::QueryForeignColumns {
            name,
            columns,
            predicates,
        } => Ok(query_columns(call, name, columns, predicates).await),
        Method::VerifySourceQueryApproval {
            request,
            source_approval,
        } => Ok(verify_source_query_approval(call, request, source_approval, target).await),
        Method::ForeignReadOpen { request } => Ok(open_foreign_read(call, *request).await),
        Method::ForeignReadChunk { request } => Ok(chunk_foreign_read(call, request).await),
        Method::ForeignReadComplete { request } => Ok(complete_foreign_read(call, request).await),
        Method::ForeignReadAbort { request } => Ok(abort_foreign_read(call, request).await),
        other => Err(other),
    }
}

/// MEDULLA-FEDERATED-QUERY-R053.701: validate a job-form submission against the
/// admitted approval and derive its fence evidence. The one preset a source
/// offers is its approved operation, the one snapshot it knows is the pack
/// digest the approval pins (both server-derived, never host-chosen), and the
/// submission id is `SubmissionId::derive`, the only id function.
fn submission_evidence(
    approval: &medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult,
    submission: &ForeignReadSubmission,
) -> Result<ForeignReadSubmissionEvidence, String> {
    use medulla_federation::federation_spark::{
        check_snapshot, derive_submission, SubmissionFence,
    };
    let registration = &approval.registration;
    let digests: Vec<&str> = submission
        .input_digests
        .iter()
        .map(String::as_str)
        .collect();
    let id = derive_submission(
        &[registration.operation.as_str()],
        &submission.preset_id,
        &digests,
        &submission.parameters,
    )
    .map_err(|refusal| {
        format!(
            "{}: preset is not offered by the approved source",
            refusal.code().as_str()
        )
    })?;
    let fence = SubmissionFence {
        source_id: Some(registration.source_id.clone()),
        snapshot_id: Some(submission.snapshot_id.clone()),
        submission_id: Some(id.as_str().to_string()),
        generation: Some(approval.head.binding_revision),
        producer_revision: Some(submission.producer_revision.clone()),
    };
    fence.check().map_err(|refusal| {
        let medulla_federation::federation_spark::SubmissionRefusal::FenceFieldMissing(field) =
            &refusal
        else {
            return format!("{}: fence check failed", refusal.code().as_str());
        };
        format!("{}: {field} is missing", refusal.code().as_str())
    })?;
    let pinned = approval.head.pack_digest.to_hex();
    check_snapshot(&[pinned.as_str()], &submission.snapshot_id).map_err(|code| {
        format!(
            "{}: snapshot is not one the approved source registered",
            code.as_str()
        )
    })?;
    Ok(ForeignReadSubmissionEvidence {
        source_id: registration.source_id.clone(),
        snapshot_id: submission.snapshot_id.clone(),
        submission_id: id.as_str().to_string(),
        generation: approval.head.binding_revision,
        producer_revision: submission.producer_revision.clone(),
    })
}

/// MEDULLA-FEDERATED-QUERY-R085.3: verify one source-query approval. A read: it writes
/// nothing, grants no SQL effect and mints no credential. The durable control lease and the
/// durable Agent Library record are the authority; the presented approval and receipt are
/// candidates. Every refusal replies in the `SourceQueryFailure` shape, failed step
/// `verification`.
async fn verify_source_query_approval(
    call: OwnerScopedCall<'_>,
    request: Box<SourceQueryApprovalCheck>,
    source_approval: Box<medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult>,
    target: &ContractWriteTarget<'_>,
) -> Response {
    use medulla_persistence::AsRedb;
    let req_id = call.req_id;
    // (1) The verified owner reads.
    let owner = match call.owner("VerifySourceQueryApproval") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(
            req_id,
            "ACCESS_DENIED: VerifySourceQueryApproval requires kg:read",
        );
    }
    let check = *request;
    let approved = &check.approved_query;
    let refuse = |kind: SourceQueryError, identity: &str| {
        Response::err(
            req_id,
            source_query_refusal(kind, identity, SourceQueryStep::Verification),
        )
    };
    // (2) The approval is well formed; its identity is the recomputed operation digest.
    let operation_digest = approved.request.operation_digest();
    if approved.validate().is_err() {
        return refuse(
            SourceQueryError::InvalidQuery,
            operation_digest.as_deref().unwrap_or_default(),
        );
    }
    // (3) The digests and the query id are recomputed from the presented request.
    let recomputed = (
        approved.request.parameter_digest(),
        operation_digest,
        approved.compute_query_digest(),
    );
    let (Ok(parameter_digest), Ok(operation_digest), Ok(query_digest)) = recomputed else {
        return refuse(SourceQueryError::InvalidQuery, &approved.query_digest);
    };
    if approved.parameter_digest != parameter_digest
        || approved.operation_digest != operation_digest
        || approved.query_id != operation_digest
        || approved.query_digest != query_digest
    {
        return refuse(SourceQueryError::Unauthorized, &approved.query_digest);
    }
    let identity = approved.query_digest.as_str();
    // (4) The lease: the stored row, keyed by the sanitized request graph, the verified
    // tenant and the approval id.
    let Some(backend) = target.persistence.and_then(|backend| backend.as_redb()) else {
        return refuse(SourceQueryError::VerificationUnavailable, identity);
    };
    let lease = match backend
        .read_control_lease(
            &medulla_kernel::persist::sanitize(target.graph),
            target.verified_context.tenant(),
            &approved.approval_id,
        )
        .await
    {
        Ok(lease) => lease,
        Err(_) => return refuse(SourceQueryError::VerificationUnavailable, identity),
    };
    let Some(lease) = lease else {
        return refuse(SourceQueryError::Unauthorized, identity);
    };
    let stored: Option<SourceQueryApprovalGrant> = lease
        .grant
        .get(SOURCE_QUERY_APPROVAL_GRANT_KEY)
        .and_then(|grant| serde_json::from_value(grant.clone()).ok());
    let Some(stored) = stored.filter(|stored| {
        lease.kind == SOURCE_QUERY_APPROVAL_KIND
            && *stored == SourceQueryApprovalGrant::of(approved)
    }) else {
        return refuse(SourceQueryError::Unauthorized, identity);
    };
    // (5) The lease is live.
    let now = target.clock.now_ms();
    if matches!(
        lease.status,
        ControlLeaseStatus::Revoked | ControlLeaseStatus::Consumed
    ) {
        return refuse(SourceQueryError::ApprovalRevoked, identity);
    }
    if lease.status == ControlLeaseStatus::Expired
        || now >= lease.expires_at_ms
        || now >= lease.hard_expires_at_ms
    {
        return refuse(SourceQueryError::ApprovalExpired, identity);
    }
    // (6) The caller authority, recomputed from this request, equals the stored grant.
    let Ok(authority) = source_query_authority(target.verified_context, target.graph) else {
        return refuse(SourceQueryError::Unauthorized, identity);
    };
    if authority.tenant_ref != stored.tenant_ref
        || authority.owner_ref != stored.owner_ref
        || authority.actor_ref != stored.actor_ref
        || authority.authority_digest != stored.authority_digest
        || authority.policy_digest != stored.policy_digest
        || authority.identity_digest != stored.identity_digest
    {
        return refuse(SourceQueryError::Unauthorized, identity);
    }
    // (7) The source is registered and its durable approval still holds.
    {
        let state = call.state.read().await;
        let store = state.agent_library();
        let Some(store) = store.as_deref() else {
            return refuse(SourceQueryError::VerificationUnavailable, identity);
        };
        if state
            .foreign_sources()
            .verify_registered_for(
                &owner,
                store,
                &source_approval,
                &approved.request.source_ref,
            )
            .is_err()
        {
            return refuse(SourceQueryError::Unauthorized, identity);
        }
    }
    // (8) The request is still pinned to the approved contract, revision and snapshot, and
    // the observed source identities equal the approved ones.
    let pinned = approved.request.is_pinned_to(
        &source_approval.contract_digest.to_hex(),
        source_approval.committed_version,
        &source_approval.head.pack_digest.to_hex(),
    );
    let observed = check.observed_source_revision == approved.request.source_revision
        && check.observed_schema_digest == approved.request.schema_digest
        && check.observed_snapshot_ref == approved.request.snapshot_ref;
    if !(pinned && observed) {
        return refuse(SourceQueryError::StaleSource, identity);
    }
    Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types::result_contract::query::VerifySourceQueryApproval,
        >(SourceQueryApprovalValidity {
            approval_id: approved.approval_id.clone(),
            query_id: approved.query_id.clone(),
            query_digest: approved.query_digest.clone(),
            lease_revision: lease.revision,
            checked_at_ms: now,
            valid_until_ms: lease.expires_at_ms.min(lease.hard_expires_at_ms),
        }),
    )
}

async fn open_foreign_read(call: OwnerScopedCall<'_>, request: ForeignReadOpenRequest) -> Response {
    let req_id = call.req_id;
    let owner = match call.owner("ForeignReadOpen") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(req_id, "ACCESS_DENIED: ForeignReadOpen requires kg:read");
    }
    if request.schema_version != FOREIGN_READ_SCHEMA_VERSION {
        return Response::err(
            req_id,
            "FOREIGN_READ_SCHEMA_MISMATCH: unsupported schema version",
        );
    }
    if let Err(error) = request.limits.validate() {
        return Response::err(req_id, error);
    }
    let store = {
        let state = call.state.read().await;
        state.agent_library()
    };
    let Some(store) = store else {
        return Response::err(
            req_id,
            "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library",
        );
    };
    let ForeignReadOpenRequest {
        source_name,
        approval,
        plan_digest,
        query_digest,
        limits,
        submission,
        ..
    } = request;
    let evidence = match submission.as_ref() {
        Some(submission) => match submission_evidence(&approval, submission) {
            Ok(evidence) => Some(evidence),
            Err(error) => return Response::err(req_id, error),
        },
        None => None,
    };
    let opened = {
        let state = call.state.read().await;
        match state.foreign_reads().open_submission(
            &owner,
            source_name.clone(),
            approval.clone(),
            plan_digest,
            query_digest,
            limits,
            evidence.as_ref().map(|e| e.submission_id.clone()),
        ) {
            Ok(opened) => opened,
            Err(error) => return Response::err(req_id, error),
        }
    };
    let (execution, expires_at_ms, source_identity) = (
        opened.execution,
        opened.expires_at_ms,
        opened.source_identity,
    );
    if opened.resumed {
        // The identical submission already runs: name that run, never bind or
        // start a second one.
        let result = medulla_catalog_types::foreign_read::ForeignReadOpenResult {
            schema_version: FOREIGN_READ_SCHEMA_VERSION,
            execution,
            expires_at_ms,
            next_sequence: opened.next_sequence,
            source_identity,
            submission: evidence,
        };
        return Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::ForeignReadOpen>(
                result,
            ),
        );
    }
    let binding = {
        let state = call.state.read().await;
        let page_source = match state.foreign_reads().page_source(execution.execution_id) {
            Ok(source) => source,
            Err(error) => {
                state.foreign_reads().remove(execution.execution_id);
                return Response::err(req_id, error);
            }
        };
        state.foreign_sources().bind_registered_for(
            &owner,
            store.as_ref(),
            &state.isolation,
            &approval,
            &source_name,
            page_source,
        )
    };
    if let Err(error) = binding {
        let state = call.state.read().await;
        state.foreign_reads().remove(execution.execution_id);
        return Response::err(req_id, error);
    }
    let result = medulla_catalog_types::foreign_read::ForeignReadOpenResult {
        schema_version: FOREIGN_READ_SCHEMA_VERSION,
        execution,
        expires_at_ms,
        next_sequence: 0,
        source_identity,
        submission: evidence,
    };
    Response::ok(
        req_id,
        ResultPayload::of::<medulla_protocol_types::result_contract::query::ForeignReadOpen>(
            result,
        ),
    )
}

async fn chunk_foreign_read(
    call: OwnerScopedCall<'_>,
    request: ForeignReadChunkRequest,
) -> Response {
    let req_id = call.req_id;
    let owner = match call.owner("ForeignReadChunk") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(req_id, "ACCESS_DENIED: ForeignReadChunk requires kg:read");
    }
    let result = {
        let state = call.state.read().await;
        let store = state.agent_library();
        let Some(store) = store.as_deref() else {
            return Response::err(
                req_id,
                "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library",
            );
        };
        state
            .foreign_reads()
            .append(&owner, store, &state.foreign_sources(), request)
    };
    match result {
        Ok(result) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::ForeignReadChunk>(
                result,
            ),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

async fn complete_foreign_read(
    call: OwnerScopedCall<'_>,
    request: ForeignReadCompleteRequest,
) -> Response {
    let req_id = call.req_id;
    let owner = match call.owner("ForeignReadComplete") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(
            req_id,
            "ACCESS_DENIED: ForeignReadComplete requires kg:read",
        );
    }
    let result = {
        let state = call.state.read().await;
        let store = state.agent_library();
        let Some(store) = store.as_deref() else {
            return Response::err(
                req_id,
                "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library",
            );
        };
        state
            .foreign_reads()
            .complete(&owner, store, &state.foreign_sources(), request)
    };
    match result {
        Ok(result) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::ForeignReadComplete>(
                result,
            ),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

async fn abort_foreign_read(
    call: OwnerScopedCall<'_>,
    request: ForeignReadAbortRequest,
) -> Response {
    let req_id = call.req_id;
    let owner = match call.owner("ForeignReadAbort") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(req_id, "ACCESS_DENIED: ForeignReadAbort requires kg:read");
    }
    let result = {
        let state = call.state.read().await;
        let store = state.agent_library();
        let Some(store) = store.as_deref() else {
            return Response::err(
                req_id,
                "SOURCE_APPROVAL_STORE_UNAVAILABLE: foreign read requires the Agent Library",
            );
        };
        state
            .foreign_reads()
            .abort(&owner, store, &state.foreign_sources(), request)
    };
    match result {
        Ok(result) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::ForeignReadAbort>(
                result,
            ),
        ),
        Err(error) => Response::err(req_id, error),
    }
}

/// Build the caller's registry while the catalog is locked, then release the
/// lock before the blocking SQL fetch. Only the verified carrier chooses scope.
async fn query_columns(
    call: OwnerScopedCall<'_>,
    name: String,
    columns: Vec<String>,
    predicates: Vec<medulla_query_types::wire::ForeignColumnPredicate>,
) -> Response {
    let req_id = call.req_id;
    let owner = match call.owner("QueryForeignColumns") {
        Ok(owner) => owner,
        Err(refusal) => return *refusal,
    };
    if !owner.can_read() {
        medulla_kernel::metrics::process().access_denied();
        return Response::err(
            req_id,
            "ACCESS_DENIED: QueryForeignColumns requires kg:read",
        );
    }
    if columns.len() > 128 || predicates.len() > 128 {
        return Response::err(
            req_id,
            "INVALID_ARGUMENT: foreign column request exceeds 128 fields or predicates",
        );
    }
    let registry = {
        let state = call.state.read().await;
        state
            .foreign_sources()
            .registry_for(&owner, &state.isolation)
    };
    let source = name.clone();
    let result = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        use medulla_federation_engine::federation_opt::{
            session::FederationSession, ColumnPredicate, Comparison,
        };
        use medulla_query_types::wire::ForeignColumnComparison as WireComparison;

        let predicates = predicates
            .into_iter()
            .map(|predicate| ColumnPredicate {
                column: predicate.column,
                comparison: match predicate.comparison {
                    WireComparison::Eq => Comparison::Eq,
                    WireComparison::Ne => Comparison::Ne,
                    WireComparison::Lt => Comparison::Lt,
                    WireComparison::Le => Comparison::Le,
                    WireComparison::Gt => Comparison::Gt,
                    WireComparison::Ge => Comparison::Ge,
                },
                value: predicate.value,
            })
            .collect::<Vec<_>>();
        let session = FederationSession::from_env();
        registry
            .registry()
            .query_columns(&name, &columns, &predicates, &session)
            .map(|rows| {
                rows.rows()
                    .iter()
                    .map(|row| medulla_query_types::wire::ForeignColumnRow {
                        id: row.id.clone(),
                        score: row.score,
                        columns: row.columns.clone(),
                    })
                    .collect::<Vec<_>>()
            })
    })
    .await;
    match result {
        Ok(Ok(rows)) => Response::ok(
            req_id,
            ResultPayload::of::<medulla_protocol_types::result_contract::query::QueryForeignColumns>(
                rows,
            ),
        ),
        Ok(Err(error)) => Response::err(req_id, with_source(&source, column_query_error(&error))),
        Err(_) => Response::err(req_id, "INTERNAL: foreign column worker failed"),
    }
}

/// The typed refusals of a warehouse or attached-file source read and the fixed text each carries.
const WAREHOUSE_REFUSALS: [(&str, &str); 5] = [
    (
        medulla_federation_engine::warehouse_foreign::CAPABILITY_UNSUPPORTED,
        "foreign source kind or transport is not served by the engine",
    ),
    (
        medulla_federation_engine::warehouse_foreign::SOURCE_UNAVAILABLE,
        "foreign source could not be read",
    ),
    (
        medulla_federation_engine::warehouse_foreign::SCHEMA_DRIFT,
        "foreign source schema no longer matches the registered columns",
    ),
    (
        "DUCKDB_FILE_DENIED",
        "duckdb file is outside foreign.duckdb.allowed_roots",
    ),
    (
        medulla_federation_engine::sqlite_foreign::SQLITE_FILE_DENIED,
        "sqlite file or its -wal file is outside foreign.sqlite.allowed_roots",
    ),
];

/// Map connector and planner prose to the codes declared for this read method.
/// Do not promote a source-supplied prefix into an arbitrary wire code.
fn column_query_error(error: &str) -> String {
    if error.starts_with(medulla_federation_engine::federation_opt::BUDGET_EXCEEDED) {
        if error.contains(":wall_ms:") {
            return "ENGINE_DEADLINE_EXCEEDED: foreign column read exceeded time budget".into();
        }
        return "ENGINE_RESOURCE_EXHAUSTED: foreign column read exceeded resource budget".into();
    }
    if error.starts_with(medulla_federation_engine::federation_opt::RESULT_INCOMPLETE) {
        return "ENGINE_RESOURCE_EXHAUSTED: foreign column result incomplete".into();
    }
    if error.contains("HTTP column projection exceeds limit") {
        return "ENGINE_RESOURCE_EXHAUSTED: foreign column projection exceeded size limit".into();
    }
    // MEDULLA-UNIFIED-DATA-PLANE-R020.2.2: the warehouse reader's typed refusals are ours and
    // closed; the source's own text never reaches the wire.
    if error == medulla_federation_engine::warehouse_foreign::ICEBERG_SOURCE_UNSUPPORTED {
        return error.into();
    }
    if let Some(refusal) = refusal_of_read(error) {
        return refusal.into();
    }
    for (code, message) in WAREHOUSE_REFUSALS {
        if error.starts_with(code) {
            return format!("{code}: {message}");
        }
    }
    if [
        "not exposed",
        "warehouse config invalid",
        "column mapping",
        "column query requires a registered source",
        "SQL query is not read-only",
        "SQL column predicates require string values",
        "unsupported SQL connection scheme",
    ]
    .iter()
    .any(|message| error.contains(message))
        || error.starts_with(medulla_federation_engine::federation_opt::REQUIRES_KEYS)
    {
        return "INVALID_ARGUMENT: foreign column request is invalid".into();
    }
    "ENGINE_UNAVAILABLE: foreign column source unavailable".into()
}

#[cfg(test)]
mod tests {
    use super::column_query_error;

    #[test]
    fn foreign_column_argument_errors_preserve_matching_and_priority() {
        for message in [
            "not exposed",
            "column mapping",
            "column query requires a registered source",
            "SQL query is not read-only",
            "SQL column predicates require string values",
            "unsupported SQL connection scheme",
        ] {
            assert_eq!(
                column_query_error(&format!("federation: {message}: detail")),
                "INVALID_ARGUMENT: foreign column request is invalid"
            );
            assert_eq!(
                column_query_error(&format!("FEDERATION_BUDGET_EXCEEDED:rows: {message}")),
                "ENGINE_RESOURCE_EXHAUSTED: foreign column read exceeded resource budget"
            );
        }
        assert_eq!(
            column_query_error("FEDERATION_SOURCE_REQUIRES_KEYS: detail"),
            "INVALID_ARGUMENT: foreign column request is invalid"
        );
        assert_eq!(
            column_query_error("backend: FEDERATION_SOURCE_REQUIRES_KEYS: detail"),
            "ENGINE_UNAVAILABLE: foreign column source unavailable"
        );
    }

    #[test]
    fn foreign_column_refusals_use_declared_read_codes() {
        assert!(column_query_error("FEDERATION_BUDGET_EXCEEDED:rows: limit")
            .starts_with("ENGINE_RESOURCE_EXHAUSTED:"));
        assert!(
            column_query_error("FEDERATION_BUDGET_EXCEEDED:wall_ms: limit")
                .starts_with("ENGINE_DEADLINE_EXCEEDED:")
        );
        assert!(
            column_query_error("federation: this source has no column mapping")
                .starts_with("INVALID_ARGUMENT:")
        );
        assert!(
            column_query_error("federation: HTTP column projection exceeds limit")
                .starts_with("ENGINE_RESOURCE_EXHAUSTED:")
        );
        for code in [
            "CAPABILITY_UNSUPPORTED",
            "SOURCE_UNAVAILABLE",
            "SCHEMA_DRIFT",
            "DUCKDB_FILE_DENIED",
            "SQLITE_FILE_DENIED",
        ] {
            let mapped = column_query_error(&format!("{code}: backend detail"));
            assert!(mapped.starts_with(&format!("{code}: ")), "{mapped}");
            assert!(!mapped.contains("backend detail"));
        }
        let tls = column_query_error("SOURCE_TLS_REQUIRED: backend detail");
        assert!(tls.starts_with("SOURCE_TLS_REQUIRED: ") && tls.contains("sslmode"));
        assert!(!tls.contains("backend detail"));
        let unexpected = column_query_error("UNDECLARED_CODE: secret backend detail");
        assert!(unexpected.starts_with("ENGINE_UNAVAILABLE:"));
        assert!(!unexpected.contains("secret backend detail"));
    }
}
