use std::sync::Arc;

use medulla_ann_codes::semantic_ann_codes::OperationAttribution;
use medulla_ann_codes::semantic_index_service::SemanticIndexService;
use medulla_index_types::{
    semantic_index::SemanticBinding, semantic_index::SemanticIndexOp,
    semantic_index::SemanticSqlSourceManifest,
};
use medulla_protocol_types_result_contract::result_contract::ingestion as ingestion_results;
use medulla_types_contract::contract::Nonce;

use crate::semantic_index_runtime::SemanticIndexServerAdapter;
use medulla_protocol_types_result_contract::support_04::Response;

use super::{blocking, contracts, reply, stamp_draft_identity, SemanticIndexContext};

pub(super) fn invalid_semantic_input(req_id: u64, subject: &'static str) -> Response {
    Response::err(req_id, format!("INVALID_ARGUMENT: {subject} rejected"))
}

/// Every operation-bound binding mutation consumes the same verified
/// attempt nonce before crossing the service's durable mutation boundary.
fn verified_attempt_nonce(ctx: &SemanticIndexContext<'_>) -> Result<Nonce, Box<Response>> {
    ctx.authority.attempt_nonce().ok_or_else(|| {
        Box::new(Response::err(
            ctx.req_id,
            "ACCESS_DENIED: semantic mutation requires a verified attempt nonce",
        ))
    })
}

/// Capture one verified operation identity and service handle before an
/// operation crosses into the blocking native mutation path.
fn binding_operation_inputs(
    ctx: &SemanticIndexContext<'_>,
) -> Result<(Arc<SemanticIndexService>, u64, String, Nonce), Box<Response>> {
    let nonce = verified_attempt_nonce(ctx)?;
    Ok((
        Arc::clone(&ctx.service),
        ctx.now_ms,
        ctx.authority.agent_id().to_string(),
        nonce,
    ))
}

/// Validate a replacement against its stamped caller identity and worker
/// authorization before either mutation path can touch durable state.
pub(super) fn checked_replacement(
    ctx: &SemanticIndexContext<'_>,
    mut draft: Box<medulla_index_types::semantic_index::SemanticBindingDraft>,
    source_manifest: medulla_index_types::semantic_index::SemanticSqlSourceManifestDraft,
) -> Result<(SemanticBinding, SemanticSqlSourceManifest), Box<Response>> {
    stamp_draft_identity(&mut draft, ctx.authority);
    let replacement = SemanticBinding::create(*draft)
        .map_err(|_| Box::new(invalid_semantic_input(ctx.req_id, "semantic binding")))?;
    let manifest = SemanticSqlSourceManifest::create(source_manifest).map_err(|_| {
        Box::new(invalid_semantic_input(
            ctx.req_id,
            "semantic source manifest",
        ))
    })?;
    let adapter = SemanticIndexServerAdapter::new(Arc::clone(&ctx.service));
    adapter
        .authorize_binding_worker(&replacement, ctx.authority)
        .map_err(|error| Box::new(Response::err(ctx.req_id, error)))?;
    Ok((replacement, manifest))
}

pub(super) async fn handle(ctx: &SemanticIndexContext<'_>, op: SemanticIndexOp) -> Response {
    match op {
        SemanticIndexOp::AdmitBinding {
            draft,
            idempotency_key,
            ..
        } => admit_binding(ctx, draft, idempotency_key).await,
        SemanticIndexOp::RefreshBinding {
            expected_generation,
            draft,
            source_manifest,
            idempotency_key,
            ..
        } => {
            refresh_binding(
                ctx,
                expected_generation,
                draft,
                *source_manifest,
                idempotency_key,
            )
            .await
        }
        SemanticIndexOp::TransitionBinding {
            expected_generation,
            next_state,
            idempotency_key,
            ..
        } => {
            binding_lifecycle(
                ctx,
                expected_generation,
                BindingLifecycle::Transition(next_state),
                idempotency_key,
            )
            .await
        }
        SemanticIndexOp::DropBinding {
            expected_generation,
            idempotency_key,
            ..
        } => {
            binding_lifecycle(
                ctx,
                expected_generation,
                BindingLifecycle::Drop,
                idempotency_key,
            )
            .await
        }
        SemanticIndexOp::InstallModelConfig { config, .. } => {
            install_model_config(ctx, *config).await
        }
        _ => unreachable!("binding handler received a non-binding operation"),
    }
}

/// A checked binding with the service handle, clock, actor and attempt nonce its mutation needs.
type AdmissionInputs = (
    SemanticBinding,
    Arc<SemanticIndexService>,
    u64,
    String,
    Nonce,
);

fn checked_admission_inputs(
    ctx: &SemanticIndexContext<'_>,
    mut draft: Box<medulla_index_types::semantic_index::SemanticBindingDraft>,
) -> Result<AdmissionInputs, Box<Response>> {
    stamp_draft_identity(&mut draft, ctx.authority);
    let binding = SemanticBinding::create(*draft)
        .map_err(|_| Box::new(invalid_semantic_input(ctx.req_id, "semantic binding")))?;
    check_sql_column_source(ctx, &binding)?;
    let (service, now_ms, actor, nonce) = binding_operation_inputs(ctx)?;
    Ok((binding, service, now_ms, actor, nonce))
}

/// Admit a SQL column source only when the caller may `SELECT` its table and the
/// column exists with an embeddable type (MEDULLA-FEDERATED-QUERY-R077.2). It
/// runs only for a `SqlColumnRef` selector and reads the schema through the
/// caller's `AuthorizedTable`, so a table the caller may not read refuses
/// `ACCESS_DENIED` without revealing whether it exists.
#[cfg(feature = "query")]
fn check_sql_column_source(
    ctx: &SemanticIndexContext<'_>,
    binding: &SemanticBinding,
) -> Result<(), Box<Response>> {
    use medulla_index_types::semantic_index::SemanticSourceSelector;
    use medulla_server_auth::sql_catalog_acl::{
        open_authorized_table, SqlPrivilege, ACCESS_DENIED,
    };

    let SemanticSourceSelector::SqlColumnRef(selector) = &binding.source_selector else {
        return Ok(());
    };
    // MEDULLA-FEDERATED-QUERY-R077.5: a column has at most one binding, under one canonical id.
    if binding.binding_id != selector.binding_id() {
        return Err(Box::new(invalid_semantic_input(
            ctx.req_id,
            "semantic SQL column binding id",
        )));
    }
    let denied = || Box::new(Response::err(ctx.req_id, ACCESS_DENIED));
    let table = open_authorized_table(
        ctx.authority,
        ctx.persist_dir,
        &selector.table_id,
        SqlPrivilege::Select,
    )
    .map_err(|_| denied())?;
    let schema = table.schema().map_err(|_| denied())?;
    let Some(column) = schema.column(&selector.column_id) else {
        return Err(Box::new(Response::err(
            ctx.req_id,
            "COLUMN_UNKNOWN: the source column is not in the table schema",
        )));
    };
    if !medulla_table_store::tables::is_embeddable(column.ty) {
        return Err(Box::new(Response::err(
            ctx.req_id,
            "COLUMN_TYPE_UNSUPPORTED: only text and json columns can be embedded",
        )));
    }
    Ok(())
}

#[cfg(not(feature = "query"))]
fn check_sql_column_source(
    ctx: &SemanticIndexContext<'_>,
    binding: &SemanticBinding,
) -> Result<(), Box<Response>> {
    use medulla_index_types::semantic_index::SemanticSourceSelector;
    match &binding.source_selector {
        SemanticSourceSelector::SqlColumnRef(_) => Err(Box::new(invalid_semantic_input(
            ctx.req_id,
            "semantic SQL column source",
        ))),
        _ => Ok(()),
    }
}

async fn admit_binding(
    ctx: &SemanticIndexContext<'_>,
    draft: Box<medulla_index_types::semantic_index::SemanticBindingDraft>,
    idempotency_key: String,
) -> Response {
    let (binding, service, now_ms, actor, nonce) = match checked_admission_inputs(ctx, draft) {
        Ok(inputs) => inputs,
        Err(response) => return *response,
    };
    reply::<ingestion_results::SemanticIndexAdmitBinding, _>(
        ctx.req_id,
        blocking(ctx.req_id, move || {
            service.admit_binding_operation(&binding, now_ms, &actor, &idempotency_key, nonce)
        })
        .await
        .map(contracts::receipt),
    )
}

/// Install the model configuration the S6 promotion gate reads
/// (MEDULLA-UNIFIED-DATA-PLANE-R040.6). A config that fails its own validation
/// refuses with `PROMOTION_BLOCKED`.
async fn install_model_config(
    ctx: &SemanticIndexContext<'_>,
    config: medulla_catalog_source_types::embedding_promotion::SemanticModelConfig,
) -> Response {
    let service = Arc::clone(&ctx.service);
    reply::<ingestion_results::SemanticIndexInstallModelConfig, _>(
        ctx.req_id,
        blocking(ctx.req_id, move || {
            service
                .install_model_config(config)
                .map(|()| super::consumer_ack())
        })
        .await,
    )
}

async fn refresh_binding(
    ctx: &SemanticIndexContext<'_>,
    expected_generation: u64,
    draft: Box<medulla_index_types::semantic_index::SemanticBindingDraft>,
    source_manifest: medulla_index_types::semantic_index::SemanticSqlSourceManifestDraft,
    idempotency_key: String,
) -> Response {
    let (replacement, manifest) = match checked_replacement(ctx, draft, source_manifest) {
        Ok(validated) => validated,
        Err(response) => return *response,
    };
    let (service, now_ms, actor, nonce) = match binding_operation_inputs(ctx) {
        Ok(inputs) => inputs,
        Err(response) => return *response,
    };
    reply::<ingestion_results::SemanticIndexRefreshBinding, _>(
        ctx.req_id,
        blocking(ctx.req_id, move || {
            service.refresh_binding_operation(
                expected_generation,
                &replacement,
                &manifest,
                now_ms,
                OperationAttribution {
                    actor: &actor,
                    idempotency_key: &idempotency_key,
                    nonce,
                },
            )
        })
        .await
        .map(contracts::receipt),
    )
}

enum BindingLifecycle {
    Transition(medulla_index_types::semantic_index::SemanticBindingState),
    Drop,
}

async fn binding_lifecycle(
    ctx: &SemanticIndexContext<'_>,
    expected_generation: u64,
    command: BindingLifecycle,
    idempotency_key: String,
) -> Response {
    let (service, now_ms, actor, nonce) = match binding_operation_inputs(ctx) {
        Ok(inputs) => inputs,
        Err(response) => return *response,
    };
    match command {
        BindingLifecycle::Transition(next_state) => {
            reply::<ingestion_results::SemanticIndexTransitionBinding, _>(
                ctx.req_id,
                blocking(ctx.req_id, move || {
                    service.transition_binding_operation(
                        expected_generation,
                        next_state,
                        now_ms,
                        &actor,
                        &idempotency_key,
                        nonce,
                    )
                })
                .await
                .map(contracts::receipt),
            )
        }
        BindingLifecycle::Drop => reply::<ingestion_results::SemanticIndexDropBinding, _>(
            ctx.req_id,
            blocking(ctx.req_id, move || {
                service.drop_binding_operation(
                    expected_generation,
                    now_ms,
                    &actor,
                    &idempotency_key,
                    nonce,
                )
            })
            .await
            .map(contracts::receipt),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::invalid_semantic_input;

    #[test]
    fn malformed_semantic_input_has_a_declared_stable_code_and_safe_detail() {
        assert!(medulla_capabilities::error_routing::method_allows_error(
            "SemanticIndex",
            "INVALID_ARGUMENT"
        ));
        for (subject, detail) in [
            ("semantic binding", "semantic binding rejected"),
            (
                "semantic source manifest",
                "semantic source manifest rejected",
            ),
        ] {
            let response = invalid_semantic_input(19, subject);
            assert_eq!(response.id, 19);
            assert_eq!(response.error.as_deref(), Some("INVALID_ARGUMENT"));
            assert_eq!(response.error_detail.as_deref(), Some(detail));
        }
    }
}
