use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::api::persistence::{PersistenceBackend, StagedStateCommit};

use super::{
    commit_finalize, commit_mutation_body_replay_response, compile_batch_and_encode_result,
    compile_batch_context, durable_receipt_method, CommitFinalizeOptions, CommitPrep,
    DurableBatchAttempt, DurableBatchTarget, MutationCtx, MutationPlan,
};

/// Preserve a classified refusal when a staged durable commit fails.
pub(super) fn staged_commit_error(req_id: u64, error: &str) -> Response {
    Response::err(
        req_id,
        medulla_protocol_types_result_contract::error_registry::classify_refusal(
            "INTERNAL",
            "staged MutationBatch durable commit failed: ",
            error,
        ),
    )
}

/// Diff `staged_snapshot` against `base_snapshot_for_delta` into a row delta,
/// serialize it, and enforce the configured size limit. Shared by
/// [`super::commit_paths::commit_mutation_body_stage_and_diff`] and
/// [`super::conditional::commit_conditional_stage_and_diff`].
pub(super) fn diff_and_serialize_staged_mutation(
    ctx: &MutationCtx<'_>,
    method: &Method,
    base_snapshot_for_delta: &medulla_graph_core::graph::GraphSnapshot,
    staged_snapshot: &medulla_graph_core::graph::GraphSnapshot,
) -> Result<(medulla_kernel::graph_delta::GraphRowDelta, Vec<u8>), Box<Response>> {
    let row_delta = match medulla_kernel::graph_delta::GraphRowDelta::between(
        base_snapshot_for_delta,
        staged_snapshot,
    ) {
        Ok(delta) => delta,
        Err(error) => {
            return Err(Box::new(Response::err(
                ctx.req_id,
                format!("staged graph delta failed: {error}"),
            )));
        }
    };
    // MEDULLA-IDENTITY-R760.8: the one place every staged write (query, RDF, ingest, import,
    // handler-applied) is a set of row operations, judged against the base image.
    if let Err(refused) = super::row_write_guard::refuse_staged_governance_writes(
        ctx,
        base_snapshot_for_delta,
        row_delta.operations(),
    ) {
        return Err(Box::new(Response::err(ctx.req_id, refused)));
    }
    if let Err(refused) =
        super::row_write_guard::refuse_staged_row_writes(ctx, method, row_delta.operations())
    {
        return Err(Box::new(Response::err(ctx.req_id, refused)));
    }
    let state_msgpack = match row_delta.to_msgpack() {
        Ok(bytes) => bytes,
        Err(error) => {
            return Err(Box::new(Response::err(
                ctx.req_id,
                format!("staged graph delta serialization failed: {error}"),
            )));
        }
    };
    let max_bytes = mutation_snapshot_max_bytes();
    if max_bytes > 0 && state_msgpack.len() > max_bytes {
        return Err(Box::new(Response::err(
            ctx.req_id,
            format!(
                "staged mutation delta is {} bytes, above the configured {} byte limit",
                state_msgpack.len(),
                max_bytes
            ),
        )));
    }
    Ok((row_delta, state_msgpack))
}

/// The prepared-but-not-yet-committed output of
/// [`super::commit_paths::commit_mutation_body_stage_and_diff`], handed to
/// [`commit_mutation_body_commit_staged`].
pub(super) struct StagedMutation {
    pub(super) payload: ResultPayload,
    pub(super) row_delta: medulla_kernel::graph_delta::GraphRowDelta,
    pub(super) state_msgpack: Vec<u8>,
    pub(super) source_version: u64,
}

/// The durable-commit + publish half of [`commit_mutation_body_staged_path`]:
/// compile the durable receipt method with the staged delta's
/// [`crate::mutation_batch::MutationStateDescriptor`], commit it, then either
/// reconcile from a replay or publish the row delta to the live projection.
pub(super) async fn commit_mutation_body_commit_staged(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    attempt: DurableBatchAttempt<'_>,
    prep: CommitPrep,
    staged: StagedMutation,
) -> Response {
    commit_staged_with_receipt(
        ctx,
        plan,
        method,
        attempt,
        prep,
        staged,
        StagedReceipt {
            surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
            methods: vec![durable_receipt_method(method)],
        },
    )
    .await
}

pub(super) struct StagedReceipt {
    pub(super) surface: medulla_mutation_types::mutation_scope::MutationSurface,
    pub(super) methods: Vec<Method>,
}

/// The common durable commit and projection publish path for graph, query, and RDF gateways.
pub(super) async fn commit_staged_with_receipt(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    attempt: DurableBatchAttempt<'_>,
    prep: CommitPrep,
    staged: StagedMutation,
    receipt: StagedReceipt,
) -> Response {
    let DurableBatchAttempt {
        target:
            DurableBatchTarget {
                persistence,
                fname,
                batch_id,
            },
        created_at_ms,
    } = attempt;
    let StagedMutation {
        payload,
        row_delta,
        state_msgpack,
        source_version,
    } = staged;
    let descriptor = match staged_mutation_descriptor(ctx, source_version, &state_msgpack) {
        Ok(descriptor) => descriptor,
        Err(response) => return *response,
    };
    let (batch, result) = match compile_batch_and_encode_result(
        ctx,
        compile_batch_context(
            ctx,
            batch_id,
            source_version,
            created_at_ms,
            receipt.surface,
            Some(descriptor),
        ),
        receipt.methods,
        &payload,
        medulla_server_api::batch_compile::SourceDirtyBasis::RowDelta {
            operations: row_delta.operations(),
            replaces_existing_node: row_delta.replaces_existing_node(),
        },
    ) {
        Ok(pair) => pair,
        Err(response) => return *response,
    };
    let committed = match persistence
        .commit_mutation_batch_state(StagedStateCommit {
            graph_fname: fname,
            batch: &batch,
            authoritative_state_msgpack: state_msgpack,
            result_msgpack: Some(&result),
            committed_at_ms: created_at_ms,
            // The ORIGINAL method's policy-audited answer, captured before
            // `compile_methods` erased its identity into an opaque state receipt
            // (see `redb_store::commit_mutation_batch_inner`'s doc comment).
            // `TouchNodes` is the standing durable-but-unaudited example.
            audited: plan.audited,
            // The ORIGINAL method's identity for the same reason: the staged delta
            // re-expresses its graph writes as row operations, and the durable row
            // applier judges the same-as guard against this origin, so the approval's
            // own `owl:sameAs` edge commits (MEDULLA-UNIFIED-DATA-PLANE-R030.4).
            origin_method: medulla_kernel::same_as_guard::approval_origin(method),
        })
        .await
    {
        Ok(committed) => committed,
        Err(error) => return staged_commit_error(ctx.req_id, &error),
    };
    if committed.replayed {
        return commit_mutation_body_replay_response(
            ctx,
            persistence,
            fname,
            committed.record,
            &prep,
        )
        .await;
    } else if let Err(error) =
        publish_committed_row_delta(persistence, fname, ctx.core, &row_delta, source_version).await
    {
        return Response::err(
            ctx.req_id,
            format!("durable mutation projection publish failed: {error}"),
        );
    }
    if row_delta.operations().iter().any(writes_vectors) {
        name_vector_declaration(ctx.core, &batch);
    }
    commit_finalize(
        ctx,
        plan,
        method,
        Response::ok(ctx.req_id, payload),
        prep,
        CommitFinalizeOptions {
            preserve_node_indexes: row_delta.preserves_node_derived_indexes(),
            committed_version: source_version.checked_add(1),
        },
    )
}

/// Build the [`crate::mutation_batch::MutationStateDescriptor`] for a staged
/// row-delta commit: the target version (source + 1, checked) and the delta's
/// content digest. Shared by [`commit_mutation_body_commit_staged`] and
/// [`super::conditional::commit_conditional_commit_staged`].
pub(super) fn staged_mutation_descriptor(
    ctx: &MutationCtx<'_>,
    source_version: u64,
    state_msgpack: &[u8],
) -> Result<medulla_protocol_types::mutation_batch::MutationStateDescriptor, Box<Response>> {
    use sha2::{Digest, Sha256};
    let target_graph_version = match source_version.checked_add(1) {
        Some(version) => version,
        None => {
            return Err(Box::new(Response::err(
                ctx.req_id,
                "authoritative graph version overflow",
            )));
        }
    };
    Ok(
        medulla_protocol_types::mutation_batch::MutationStateDescriptor {
            algorithm: medulla_kernel::graph_delta::ROW_DELTA_ALGORITHM.to_string(),
            digest: hex::encode(Sha256::digest(state_msgpack)),
            source_graph_version: source_version,
            target_graph_version,
        },
    )
}

pub(super) fn preserves_node_derived_indexes(method: &Method) -> bool {
    matches!(
        method,
        Method::AddEdge { .. }
            | Method::RemoveEdge { .. }
            | Method::AddEmbedding { .. }
            | Method::DeclareEmbeddingSpace { .. }
            | Method::InvalidateEdge { .. }
    )
}

/// Whether `method` writes or declares vectors.
pub(super) fn writes_vectors(method: &Method) -> bool {
    matches!(
        method,
        Method::AddEmbedding { .. } | Method::DeclareEmbeddingSpace { .. }
    )
}

/// Name the committed `batch` in the declaration of the vectors in memory that it made, as the
/// store names it (MEDULLA-FEDERATED-QUERY-R039.1.8).
pub(crate) fn name_vector_declaration(
    core: &GraphCore,
    batch: &medulla_protocol_types::mutation_batch::MutationBatch,
) {
    use medulla_protocol_types::mutation_batch::MUTATION_ACTOR_HEADER;
    let writer = batch
        .outbox
        .iter()
        .find_map(|intent| intent.headers.get(MUTATION_ACTOR_HEADER));
    if let Some(by) = writer {
        core.name_vector_declaration(by, batch.created_at_ms);
    }
}

pub(crate) async fn publish_committed_row_delta(
    persistence: &Arc<dyn PersistenceBackend>,
    graph_fname: &str,
    core: &Arc<GraphCore>,
    delta: &medulla_kernel::graph_delta::GraphRowDelta,
    source_version: u64,
) -> Result<(), String> {
    let published = source_version.saturating_add(1);
    if core.version() == source_version && delta.publish_to(core, published).is_ok() {
        return Ok(());
    }
    // A bypass writer or an unexpected projection error cannot undo the already
    // committed authority. Repair from redb only on that exceptional path; the
    // normal path installs `D` affected rows and performs no full-image read.
    let expected_target = source_version
        .checked_add(1)
        .ok_or_else(|| "committed graph version overflow".to_string())?;
    loop {
        let since = core.writes_seen();
        let (snapshot, version) = persistence
            .read_authoritative_graph_snapshot(graph_fname)
            .await?
            .ok_or_else(|| "committed graph projection is missing".to_string())?;
        if version != expected_target {
            return Err("committed graph projection has an unexpected version".to_string());
        }
        // The caller still owns the normal finalize/mark-dirty step. Install at the
        // source version so that step advances exactly once and emits one change.
        if core.prepare_snapshot_publish(snapshot, source_version, &since)? {
            return Ok(());
        }
    }
}

pub(super) fn mutation_snapshot_max_bytes() -> usize {
    static MAX: std::sync::OnceLock<usize> = std::sync::OnceLock::new();
    *MAX.get_or_init(|| {
        let automatic = medulla_resource::detect_capacity().mutation_snapshot_bytes();
        if let Ok(value) = std::env::var("MEDULLA_MUTATION_SNAPSHOT_MAX_BYTES") {
            if let Ok(parsed) = value.trim().parse::<usize>() {
                return medulla_resource::bound_explicit(parsed, automatic);
            }
        }
        automatic
    })
}

/// Return the exact success payload for operations whose row effect can be
/// validated without publishing it.  This is the safe live rollout set for
/// durable-before-RAM; no optimistic guess is made for complex/runtime-derived
/// mutations.
pub(super) fn prepublish_success(core: &GraphCore, method: &Method) -> Option<ResultPayload> {
    match method {
        Method::AddNode { .. }
        | Method::RemoveNode { .. }
        | Method::RemoveEdge { .. }
        | Method::ClearGraph
        // `ClearLedger` mutates `GraphCore::ledger` (an in-memory `Mutex<Vec<String>>`
        // that is NOT part of the node/edge row data `GraphRowDelta` diffs) -- omitting
        // it here previously routed it into the "runtime-result" branch below, which
        // runs `apply` against an ISOLATED staged clone (`GraphCore::from_snapshot`)
        // built for diffing row mutations, then computes+publishes only the ROW delta
        // between base and staged snapshots. Since clearing the ledger produces no row
        // delta at all (it isn't a node/edge field), the staged clone's ledger got
        // cleared and then silently discarded with the rest of that throwaway clone --
        // the LIVE core's ledger was never touched, so `ClearLedger` durably recorded
        // and ACKED success while doing nothing observable. Same fix as `ClearGraph`
        // (already listed here for the identical reason): route it through the
        // row-local fast path, so `apply` runs directly against the live `ctx.core`.
        | Method::ClearLedger
        | Method::AddEmbedding { .. } => Some(ResultPayload::String("ok".to_string())),
        // MEDULLA-FEDERATED-QUERY-R039.1.7: the live store checks the declaration first, so a
        // refusal never reaches the durable commit; the result is the declared space digest.
        Method::DeclareEmbeddingSpace {
            space,
            replace_vectors,
        } => core
            .semantic_store
            .read()
            .check_declaration(space, *replace_vectors)
            .ok()
            .map(|()| ResultPayload::String(space.digest.clone())),
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } if core.has_node(source_id) && core.has_node(target_id) => {
            Some(ResultPayload::String("ok".to_string()))
        }
        Method::BatchUpdate { operations_msgpack } => {
            // Falling through to `None` here is not a no-op: it routes this write
            // into the runtime-result branch, which reads the ENTIRE authoritative
            // graph snapshot back out of redb, clones it, and rebuilds a whole
            // `GraphCore` from it before applying. On a 56k-node graph that is
            // seconds per write instead of milliseconds. Swallowing the reason with
            // `.ok()?` made that cliff invisible — the write still succeeded, just
            // via the expensive path, so nothing surfaced and no metric moved.
            let result = match medulla_graph_algos::algorithms::batch_update_preview(core, operations_msgpack) {
                Ok(result) => result,
                Err(error) => {
                    tracing::warn!(
                        target: "medulla::mutation",
                        %error,
                        "BatchUpdate preview failed; falling back to the \
                         full-snapshot runtime-result commit path"
                    );
                    return None;
                }
            };
            match medulla_protocol_types_result_contract::result_contract::transactions::BatchUpdateReport::decode(&result)
                .and_then(
                    ResultPayload::of::<medulla_protocol_types_result_contract::result_contract::transactions::BatchUpdate>,
                ) {
                Ok(payload) => Some(payload),
                Err(error) => {
                    tracing::warn!(
                        target: "medulla::mutation",
                        %error,
                        "BatchUpdate preview summary failed to decode; falling back \
                         to the full-snapshot runtime-result commit path"
                    );
                    None
                }
            }
        }
        _ => None,
    }
}
