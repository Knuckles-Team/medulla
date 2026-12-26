//! The served ontology-modelling methods: `OntologySample`, `ProposalRevise`, `CompetencyCheck`
//! (MEDULLA-INGEST-WORKER-R002.11 to R002.14) and `ExplainFact` (MEDULLA-INGEST-WORKER-R921.7).
//!
//! Each handler validates before it reads, so a malformed request refuses with its typed code and
//! writes nothing. The three writers commit one engine-lowered envelope through the same
//! change-envelope authority the document enrichment uses; an equal request lowers to an equal
//! envelope and replays. `ExplainFact` only reads, through the row-visibility check of the caller.

use super::repository_index::commit_labelled_write_set;
use super::*;
use medulla_handler_ingest_repository::repository_index::{EnvelopeLabels, IndexWriteSet};
use medulla_ingestion_types::competency_check::CompetencyCheckRequest;
use medulla_ingestion_types::extracted_fact::StagingTarget;
use medulla_ingestion_types::ontology_proposal::{OntologyProposal, ProposalRevision};
use medulla_ingestion_types::ontology_sample::OntologySampleRequest;
use medulla_method_contract::contract::{Digest256, EngineErrorCode, ServerErrorCode};
use medulla_query_types::fact_explanation::ExplainFactRequest;

const LABELS: EnvelopeLabels = EnvelopeLabels {
    version_type: "ontology-modelling-sha256",
    policy_version: "ontology-modelling",
};

fn visible(ctx: &GraphOpRouting<'_>, node_id: &str) -> bool {
    ctx.read_authority
        .as_ref()
        .is_none_or(|authority| authority.row_readable(ctx.core, node_id))
}

fn held(ctx: &GraphOpRouting<'_>, node_id: &str) -> Option<serde_json::Value> {
    if !visible(ctx, node_id) {
        return None;
    }
    medulla_graph_row_rules::unreadable::decoded(
        node_id,
        medulla_types::msgpack::decode_property_value(&ctx.core.get_node_properties(node_id)?),
    )
}

/// Whether a stored sample belongs to `tenant_scope`: a sample is keyed per tenant, and the
/// stamp it carries compares after `tenant_scope_of`, so the raw tenant id and its opaque scope
/// name one tenant (MEDULLA-FEDERATED-QUERY-R078.3, MEDULLA-INGEST-WORKER-R002.15).
pub(crate) fn sample_in_tenant(sample: &serde_json::Value, tenant_scope: &str) -> bool {
    sample
        .get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
        .and_then(serde_json::Value::as_str)
        .is_some_and(|stamp| medulla_types::tenant_identity::same_tenant(stamp, tenant_scope))
}

fn refuse(ctx: &GraphOpRouting<'_>, code: &str, detail: impl std::fmt::Display) -> Response {
    Response::err(ctx.req_id, format!("{code}: {detail}"))
}

fn encode(value: &serde_json::Value) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(value)
        .map_err(|error| format!("INTERNAL: node encoding failed: {error}"))
}

/// Commit `methods` as one engine-lowered envelope; a refusal is the error
/// (boxed Err — clippy::result_large_err under the 1.100.1 pin).
async fn commit(
    ctx: GraphOpRouting<'_>,
    domain: &[u8],
    methods: Vec<Method>,
) -> Result<(), Box<Response>> {
    let fail = |error: String| Box::new(Response::err(ctx.req_id, error));
    let write_set =
        IndexWriteSet::from_methods("ontology-modelling:", domain, methods).map_err(fail)?;
    let (placement_epoch, fencing_token) = source_ingestion_route_fence(&ctx).await?;
    let committed =
        commit_labelled_write_set(ctx, write_set, &LABELS, placement_epoch, fencing_token).await;
    match committed.refusal_text() {
        Some(refusal) => Err(Box::new(Response::err(committed.id, refusal))),
        None => Ok(()),
    }
}

/// `OntologySample`: the engine's stratified choice of text units (MEDULLA-INGEST-WORKER-R002.11).
pub async fn sample(ctx: GraphOpRouting<'_>, request: OntologySampleRequest) -> Response {
    if let Err(detail) = request.validate() {
        return refuse(&ctx, EngineErrorCode::InvalidArgument.as_str(), detail);
    }
    let documents = medulla_handler_ingest_repository::ontology_sample::collect_documents(
        ctx.core,
        &request,
        &|id: &str| visible(&ctx, id),
    );
    let sample = match medulla_handler_ingest_repository::ontology_sample::select_sample(
        &request, &documents,
    ) {
        Ok(sample) => sample,
        Err(refusal) => return Response::err(ctx.req_id, refusal.message()),
    };
    let (node_id, properties) = medulla_handler_ingest_repository::ontology_sample::sample_node(
        ctx.tenant_scope,
        &request,
        &sample,
    );
    let properties_msgpack = match encode(&properties) {
        Ok(bytes) => bytes,
        Err(error) => return Response::err(ctx.req_id, error),
    };
    if let Err(response) = commit(
        ctx,
        b"eg/ontology-sample-envelope",
        vec![Method::AddNode {
            node_id,
            properties_msgpack,
        }],
    )
    .await
    {
        return *response;
    }
    Response::ok(
        ctx.req_id,
        ResultPayload::of::<medulla_protocol_contracts::result_contract::ingestion::OntologySample>(
            sample,
        ),
    )
}

/// `ProposalRevise`: typed edits to a held proposal (MEDULLA-INGEST-WORKER-R002.12).
pub async fn revise(ctx: GraphOpRouting<'_>, request: ProposalRevision) -> Response {
    if let Err(detail) = request.validate() {
        return refuse(&ctx, EngineErrorCode::InvalidArgument.as_str(), detail);
    }
    let Some(base) = held(
        &ctx,
        &medulla_handler_ingest_documents::source_ingestion::proposals::proposal_node_id(
            &request.base_proposal_id,
        ),
    ) else {
        return refuse(
            &ctx,
            ServerErrorCode::ProposalUnknown.as_str(),
            format!("no proposal {}", request.base_proposal_id),
        );
    };
    let knobs = medulla_server_request_context::knob_config::knobs();
    let revision =
        match medulla_handler_ingest_documents::source_ingestion::proposals::revise_proposal(
            &base,
            &request,
            &medulla_ingestion_types::ontology_proposal::ProposalThresholds {
                min_coverage: knobs.ingest_proposal_min_coverage,
                max_redundancy: knobs.ingest_proposal_max_redundancy,
            },
        ) {
            Ok(revision) => revision,
            Err(error) => return Response::err(ctx.req_id, error),
        };
    // The engine judged the revision itself (MEDULLA-IDENTITY-R760.32).
    let committed = medulla_kernel::kernel::dispatch_support::with_marked_row_work(
        medulla_kernel::kernel::dispatch_support::MarkedRowWork::ReviewRecord,
        commit(ctx, b"eg/proposal-revision-envelope", revision.methods),
    )
    .await;
    if let Err(response) = committed {
        return *response;
    }
    Response::ok(
        ctx.req_id,
        ResultPayload::of::<medulla_protocol_contracts::result_contract::ingestion::ProposalRevise>(
            revision.receipt,
        ),
    )
}

/// The digest an equal competency request has: its replay key (MEDULLA-INGEST-WORKER-R002.16).
fn request_digest(request: &CompetencyCheckRequest) -> Result<String, String> {
    let canonical = serde_json::to_vec(request).map_err(|error| error.to_string())?;
    Ok(Digest256::framed(b"eg/competency-request", &[canonical.as_slice()])?.to_hex())
}

/// `CompetencyCheck`: the questions run over the sample extraction in its staging graph
/// (MEDULLA-INGEST-WORKER-R002.13).
pub async fn check(ctx: GraphOpRouting<'_>, request: CompetencyCheckRequest) -> Response {
    if let Err(detail) = request.validate() {
        return refuse(&ctx, EngineErrorCode::InvalidArgument.as_str(), detail);
    }
    let proposal_node_id =
        medulla_handler_ingest_documents::source_ingestion::proposals::proposal_node_id(
            &request.proposal_id,
        );
    let Some(node) = held(&ctx, &proposal_node_id) else {
        return refuse(
            &ctx,
            ServerErrorCode::ProposalUnknown.as_str(),
            format!("no proposal {}", request.proposal_id),
        );
    };
    let sample_known = held(
        &ctx,
        &medulla_ingestion_types::ontology_sample::sample_node_id(&request.sample_id),
    )
    .is_some_and(|sample| sample_in_tenant(&sample, ctx.tenant_scope));
    if !sample_known {
        return refuse(
            &ctx,
            ServerErrorCode::SampleUnknown.as_str(),
            format!("no sample {}", request.sample_id),
        );
    }
    let proposal: OntologyProposal =
        match serde_json::from_value(node.get("proposal").cloned().unwrap_or_default()) {
            Ok(proposal) => proposal,
            Err(error) => {
                return refuse(&ctx, ServerErrorCode::ProposalUnknown.as_str(), error);
            }
        };
    let declared =
        medulla_handler_ingest_repository::competency_check::declared_terms(&proposal.to_triples());
    let staging = StagingTarget {
        sample_id: request.sample_id.clone(),
        proposal_id: request.proposal_id.clone(),
    }
    .graph_name();
    let staged =
        match medulla_server_api::api::reentry::open_graphs(ctx.state, vec![staging.clone()]).await
        {
            Ok(open) => open.into_iter().next(),
            Err(refusal) => return Response::err(ctx.req_id, refusal),
        };
    let core = staged.map_or_else(
        || Arc::new(medulla_graph_core::graph::GraphCore::new()),
        |(_, core)| core,
    );
    let digest = match request_digest(&request) {
        Ok(digest) => digest,
        Err(error) => return Response::err(ctx.req_id, format!("INTERNAL: {error}")),
    };
    let version = core.version();
    // A re-run with an equal request over an unchanged staging graph replays its verdicts.
    let stored = node
        .pointer(&format!("/cq_results/{}", request.sample_id))
        .cloned();
    let replay = stored.as_ref().and_then(|stored| {
        (stored
            .get("request_digest")
            .and_then(serde_json::Value::as_str)
            == Some(digest.as_str())
            && stored
                .get("graph_version")
                .and_then(serde_json::Value::as_u64)
                == Some(version))
        .then(|| stored.get("verdicts").cloned())
        .flatten()
        .and_then(|verdicts| serde_json::from_value(verdicts).ok())
    });
    let results = match replay {
        Some(results) => results,
        None => {
            let view = core.analysis_snapshot();
            let results =
                match medulla_handler_ingest_repository::competency_check::check_competency(
                    &request, &declared, &core, &view,
                ) {
                    Ok(results) => results,
                    Err(refusal) => return Response::err(ctx.req_id, refusal.message()),
                };
            let mut updated = node.clone();
            let mut all = updated
                .get("cq_results")
                .and_then(serde_json::Value::as_object)
                .cloned()
                .unwrap_or_default();
            all.insert(
                request.sample_id.clone(),
                serde_json::json!({
                    "request_digest": digest,
                    "query_digests": results.iter().map(|r| r.query_digest.clone()).collect::<Vec<_>>(),
                    "verdicts": results,
                    "graph_version": version,
                }),
            );
            updated["cq_results"] = serde_json::Value::Object(all);
            let properties_msgpack = match encode(&updated) {
                Ok(bytes) => bytes,
                Err(error) => return Response::err(ctx.req_id, error),
            };
            if let Err(response) = commit(
                ctx,
                b"eg/competency-check-envelope",
                vec![Method::AddNode {
                    node_id: proposal_node_id,
                    properties_msgpack,
                }],
            )
            .await
            {
                return *response;
            }
            results
        }
    };
    Response::ok(
        ctx.req_id,
        ResultPayload::of::<medulla_protocol_contracts::result_contract::ingestion::CompetencyCheck>(
            medulla_ingestion_types::competency_check::CompetencyCheckReport {
                proposal_id: request.proposal_id,
                sample_id: request.sample_id,
                results,
            },
        ),
    )
}

/// `ExplainFact`: why one fact holds (MEDULLA-INGEST-WORKER-R921.7).
pub fn explain(ctx: &GraphOpRouting<'_>, request: &ExplainFactRequest) -> Response {
    let staged = ctx
        .core
        .get_node_properties(
            medulla_handler_ingest_source::source_ingestion::facts::STAGING_ONTOLOGY_NODE,
        )
        .and_then(|blob| medulla_types::msgpack::decode_property_value(&blob).ok());
    let tbox = match staged {
        Some(node) => medulla_handler_ingest_repository::fact_explanation::staged_tbox(&node),
        None => medulla_handler_ingest_source::source_ingestion::facts::ontology_inputs(
            ctx.core.schema_sources().as_ref(),
            None,
        )
        .map(|inputs| inputs.ontology)
        .unwrap_or_default(),
    };
    match medulla_handler_ingest_repository::fact_explanation::explain_fact(
        request,
        ctx.graph_name,
        ctx.core,
        &tbox,
        &|id: &str| visible(ctx, id),
    ) {
        Ok(explanation) => Response::ok(
            ctx.req_id,
            ResultPayload::of::<medulla_protocol_contracts::result_contract::ingestion::ExplainFact>(
                explanation,
            ),
        ),
        Err(refusal) => Response::err(ctx.req_id, refusal.message()),
    }
}

#[cfg(test)]
mod sample_tenant_tests {
    use super::sample_in_tenant;
    use serde_json::json;

    // spec: MEDULLA-INGEST-WORKER-R002.15
    #[test]
    fn a_sample_is_keyed_per_tenant_whichever_spelling_it_is_stamped_with() {
        let scope = medulla_types::tenant_identity::tenant_scope_of("tenant:a");
        for stamp in ["tenant:a", scope.as_str()] {
            assert!(
                sample_in_tenant(&json!({"tenant": stamp}), &scope),
                "{stamp}"
            );
        }
        let other = medulla_types::tenant_identity::tenant_scope_of("tenant:b");
        assert!(!sample_in_tenant(&json!({"tenant": "tenant:a"}), &other));
        assert!(!sample_in_tenant(&json!({"name": "unstamped"}), &scope));
    }
}
