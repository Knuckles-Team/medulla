use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_server_api::api::persistence::PersistenceBackend;

use super::{
    commit_finalize, commit_mutation_body_commit_staged, commit_mutation_body_replay_response,
    commit_row_replay_probe, commit_staged_replay_probe, compile_batch_and_encode_result,
    compile_batch_context, diff_and_serialize_staged_mutation, durable_receipt_method,
    preserves_node_derived_indexes, CommitFinalizeOptions, CommitPrep, DurableBatchAttempt,
    DurableBatchTarget, MutationCtx, MutationPlan, StagedMutation,
};

/// The row-local fast path of [`commit_mutation_body`]: [`prepublish_success`]
/// already knows the deterministic result, so the compact `Method` itself commits
/// directly (no staged diff) before `apply` runs against the live projection.
pub(super) async fn commit_mutation_body_prepublish_fast_path<F>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    attempt: DurableBatchAttempt<'_>,
    predicted: ResultPayload,
    prep: CommitPrep,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    let DurableBatchAttempt {
        target:
            DurableBatchTarget {
                persistence,
                fname,
                batch_id,
            },
        created_at_ms,
    } = attempt;
    if let Some(response) =
        commit_row_replay_probe(ctx, method, persistence, fname, batch_id, &prep).await
    {
        return response;
    }
    let committed = match commit_prepublish_durable_batch(
        ctx,
        method,
        persistence,
        fname,
        batch_id,
        created_at_ms,
        &predicted,
    )
    .await
    {
        Ok(committed) => committed,
        Err(response) => return response,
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
    }
    // The coalescing decision (batch this RAM publish with concurrent
    // siblings vs apply it here inline) is made by the CALLER now —
    // `commit_coalescable_mutation` for the five coalescable structural
    // writes, before this function is ever invoked — never here. By the
    // time `commit_mutation_body` runs, `apply` is simply run directly:
    // for the ordinary single-call path that's the only thing that ever
    // happened; for a queued coalescable op the worker already decided to
    // run this op's own `apply` (never re-enqueuing), so this is still
    // the only mutation of `core` for this op either way.
    let response = match apply(ctx.core) {
        Ok(payload) => Response::ok(ctx.req_id, payload),
        Err(error) => Response::err(ctx.req_id, error),
    };
    let indexes_maintained = preserves_node_derived_indexes(method);
    commit_finalize(
        ctx,
        plan,
        method,
        response,
        prep,
        CommitFinalizeOptions {
            preserve_node_indexes: indexes_maintained,
            // The receipt of this commit names the version it made authoritative.
            committed_version: match committed.record.committed_version {
                medulla_mutation_types::mutation_scope::CommittedVersion::Graph {
                    target, ..
                } => Some(target),
                _ => None,
            },
        },
    )
}

// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
async fn commit_prepublish_durable_batch(
    ctx: &MutationCtx<'_>,
    method: &Method,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
    batch_id: &str,
    created_at_ms: u64,
    predicted: &ResultPayload,
) -> Result<medulla_protocol_types::mutation_batch::MutationBatchCommit, Response> {
    let source_version = medulla_server_api::batch_compile::authoritative_graph_version(
        persistence,
        fname,
        ctx.core,
    )
    .await
    .map_err(|error| {
        Response::err(
            ctx.req_id,
            format!("authoritative version read failed: {error}"),
        )
    })?;
    let (batch, result) = compile_batch_and_encode_result(
        ctx,
        compile_batch_context(
            ctx,
            batch_id,
            source_version,
            created_at_ms,
            medulla_mutation_types::mutation_scope::MutationSurface::Graph,
            None,
        ),
        vec![method.clone()],
        predicted,
        medulla_server_api::batch_compile::SourceDirtyBasis::Methods,
    )
    .map_err(|response| *response)?;
    persistence
        .commit_mutation_batch(fname, &batch, Some(&result), created_at_ms)
        .await
        .map_err(|error| {
            Response::err(
                ctx.req_id,
                medulla_protocol_types_result_contract::error_registry::classify_refusal(
                    "INTERNAL",
                    "MutationBatch durable commit failed: ",
                    &error,
                ),
            )
        })
}

/// The runtime-result path of [`commit_mutation_body`]: stage `apply` against an
/// isolated authoritative image (never the live projection), diff it into a row
/// delta, and durably commit that delta + terminal result + version/fence + outbox
/// in one redb commit point before publishing to the live projection.
pub(super) async fn commit_mutation_body_staged_path<F>(
    ctx: &MutationCtx<'_>,
    plan: &MutationPlan,
    method: &Method,
    attempt: DurableBatchAttempt<'_>,
    prep: CommitPrep,
    apply: F,
) -> Response
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    let DurableBatchAttempt {
        target:
            DurableBatchTarget {
                persistence,
                fname,
                batch_id,
            },
        created_at_ms,
    } = attempt;
    if let Some(response) = commit_staged_replay_probe(
        ctx,
        plan,
        vec![durable_receipt_method(method)],
        medulla_mutation_types::mutation_scope::MutationSurface::Graph,
        DurableBatchTarget {
            persistence,
            fname,
            batch_id,
        },
        &prep,
    )
    .await
    {
        return response;
    }
    let staged =
        match commit_mutation_body_stage_and_diff(ctx, method, persistence, fname, apply).await {
            Ok(staged) => staged,
            Err(response) => return response,
        };
    commit_mutation_body_commit_staged(
        ctx,
        plan,
        method,
        DurableBatchAttempt {
            target: DurableBatchTarget {
                persistence,
                fname,
                batch_id,
            },
            created_at_ms,
        },
        prep,
        staged,
    )
    .await
}

/// The staged apply + diff half of [`commit_mutation_body_staged_path`]: resolve
/// the authoritative base image, apply the mutation against an isolated staged
/// core, enforce the native-write integrity policy, and diff staged-vs-base into a
/// row delta + its serialized/size-checked state blob.
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn commit_mutation_body_stage_and_diff<F>(
    ctx: &MutationCtx<'_>,
    method: &Method,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
    apply: F,
) -> Result<StagedMutation, Response>
where
    F: FnOnce(&GraphCore) -> Result<ResultPayload, String>,
{
    let touched = super::touched_image::touched_base(ctx, method, persistence, fname)
        .await
        .map_err(|error| {
            Response::err(
                ctx.req_id,
                format!("authoritative version read failed: {error}"),
            )
        })?;
    let (base_snapshot, source_version) = match touched {
        Some(base) => base,
        None => resolve_authoritative_base_snapshot(ctx, persistence, fname).await?,
    };
    let base_snapshot_for_delta = base_snapshot.clone();
    let staged = match GraphCore::from_snapshot(base_snapshot, source_version) {
        Ok(staged) => Arc::new(staged),
        Err(error) => {
            return Err(Response::err(
                ctx.req_id,
                format!("graph staging failed: {error}"),
            ));
        }
    };
    let rows = super::row_write_guard::statement_rows(ctx, method, staged)
        .map_err(|error| Response::err(ctx.req_id, error))?;
    let payload = match apply(rows.core()) {
        Ok(payload) => payload,
        Err(error) => return Err(Response::err(ctx.req_id, error)),
    };
    medulla_graph_core::unreadable::refuse_commit()
        .map_err(|refusal| Response::err(ctx.req_id, refusal))?;
    // X5-enforce, native writes (W4.13, CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): the same
    // registered per-graph integrity policy the RDF write path enforces, extended
    // (opt-in, `MEDULLA_ICV_NATIVE_WRITES`) to this gateway's staged/
    // diffable native-write path (`CompareAndSetNodeFields`, `ApplyMutation`, and
    // any other write NOT on the `prepublish_success` row-local fast path — see
    // `conditional::commit_conditional_mutation_async_inner` for the sibling `CypherQuery`
    // path). A rejection here discards the staged image before it is ever
    // diffed, snapshotted, or durably committed.
    // The statement's own rows are checked, so a refusal names nothing it could not read.
    #[cfg(feature = "shacl")]
    if medulla_server_api::icv_guard::native_write_gate_enabled() {
        let before = rows
            .before(ctx.core)
            .map_err(|error| Response::err(ctx.req_id, error))?;
        if let Err(rejection) =
            medulla_server_api::icv_guard::check_native_write(ctx.graph_name, &before, rows.core())
        {
            return Err(Response::err(
                ctx.req_id,
                format!("mutation rejected by integrity policy: {rejection}"),
            ));
        }
        rows.keep_log(&before);
    }
    let staged = rows
        .settle()
        .map_err(|error| Response::err(ctx.req_id, error))?;
    // MEDULLA-IDENTITY-R760.6, staged residual: the writes that land here without a
    // compilable create method (the native staged writes and any handler-applied node)
    // are stamped before the image is diffed, with the same writer the compile
    // chokepoint attributes the batch to. The created set is `staged − base`: a base
    // node is never retro-stamped, and a create naming a foreign owner or tenant is
    // refused here, where the method guards never meet it.
    let base_ids: std::collections::HashSet<String> = base_snapshot_for_delta
        .nodes
        .iter()
        .map(|(node_id, _)| node_id.clone())
        .collect();
    medulla_server_api_knob_config::mutation_batch::node_stamp::stamp_staged_nodes_keeping(
        &staged,
        &base_ids,
        &medulla_server_api_knob_config::mutation_batch::node_stamp::NodeWriter {
            principal: ctx.caller,
            tenant: ctx.tenant_scope,
            owner: super::row_write_guard::staged_owner(ctx, method),
        },
        super::row_write_guard::results_of(ctx, method).as_deref(),
        super::row_write_guard::keeps_named_owners(ctx, method),
    )
    .map_err(|error| Response::err(ctx.req_id, error))?;
    let staged_snapshot = staged.snapshot();
    let (row_delta, state_msgpack) =
        diff_and_serialize_staged_mutation(ctx, method, &base_snapshot_for_delta, &staged_snapshot)
            .map_err(|response| *response)?;
    Ok(StagedMutation {
        payload,
        row_delta,
        state_msgpack,
        source_version,
    })
}

/// Resolve the base authoritative image to stage a mutation against: the
/// graph in memory when it is certainly the stored one, else the
/// persistence backend's own staged snapshot when it has one, else the live
/// projection's snapshot at its authoritative version. Shared by
/// [`commit_mutation_body_stage_and_diff`] and
/// [`super::conditional::commit_conditional_stage_and_diff`].
// Err carries the protocol Response verbatim; boxing ripples through callers (precedent: medulla-h-compute).
#[allow(clippy::result_large_err)]
pub(super) async fn resolve_authoritative_base_snapshot(
    ctx: &MutationCtx<'_>,
    persistence: &Arc<dyn PersistenceBackend>,
    fname: &str,
) -> Result<(medulla_graph_core::graph::GraphSnapshot, u64), Response> {
    match super::touched_image::resident_base(ctx, persistence, fname).await {
        Ok(Some(base)) => return Ok(base),
        Ok(None) => {}
        Err(error) => {
            return Err(Response::err(
                ctx.req_id,
                format!("authoritative version read failed: {error}"),
            ))
        }
    }
    match persistence.read_authoritative_graph_snapshot(fname).await {
        // The durable image carries the rows; the mutation ledger is the live
        // projection's. Row-local fast-path commits append to the live ledger
        // without staging a durable image, so the stored ledger lags it. Staging
        // on the stored ledger made every later staged delta fail its ledger
        // pre-image and republish the stored image, discarding the logged
        // methods replay depends on (MEDULLA-DURABLE-KERNEL-R078).
        Ok(Some((mut snapshot, version))) => {
            ctx.core.note_whole_copy();
            snapshot.ledger = ctx.core.get_ledger();
            Ok((snapshot, version))
        }
        Ok(None) => {
            match medulla_server_api::batch_compile::authoritative_graph_version(
                persistence,
                fname,
                ctx.core,
            )
            .await
            {
                Ok(version) => Ok((ctx.core.snapshot(), version)),
                Err(error) => Err(Response::err(
                    ctx.req_id,
                    format!("authoritative version read failed: {error}"),
                )),
            }
        }
        Err(error) => Err(Response::err(
            ctx.req_id,
            format!("authoritative graph staging read failed: {error}"),
        )),
    }
}
