//! Evidence of a committed uncertain-effect write (MEDULLA-DURABLE-KERNEL-R820.5).
//!
//! After the commit, never inside the store crate: one operation-audit row and
//! the uncertain-effect metrics. A replayed write changes nothing, so it adds
//! no evidence.

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
use medulla_work_types_orchestration::work_item_read::EffectWriteResult;

use medulla_persistence::AsRedb;

use super::HandleContext;

/// The audited operation name of a start mark or a receipt; `None` for every
/// other method.
pub(super) fn audited_effect_op(method: &Method) -> Option<&'static str> {
    match method {
        Method::MarkWorkItemEffectStarted { .. } => Some("MarkWorkItemEffectStarted"),
        Method::RecordEffectReceipt { .. } => Some("RecordEffectReceipt"),
        _ => None,
    }
}

/// How far a write moves the open-uncertain gauge: a mark opens one, a
/// receipt closes one.
fn open_delta(op: &str) -> i64 {
    if op == "MarkWorkItemEffectStarted" {
        1
    } else {
        -1
    }
}

/// Count and audit one committed write. The audit refusal of the writer is
/// returned as it is.
pub(super) async fn record(
    ctx: &HandleContext<'_>,
    op: &'static str,
    payload: &ResultPayload,
) -> Result<(), String> {
    let result: EffectWriteResult =
        crate::delegation::validation::decode_native_result(payload.clone())?;
    if result.replayed {
        return Ok(());
    }
    audit(ctx, op, &result).await?;
    medulla_kernel::metrics::process().work_item_uncertain_effect(result.outcome_label());
    medulla_kernel::metrics::process().work_item_uncertain_open_add(open_delta(op));
    Ok(())
}

async fn audit(
    ctx: &HandleContext<'_>,
    op: &'static str,
    result: &EffectWriteResult,
) -> Result<(), String> {
    let Some(redb) = ctx.persistence.as_ref().and_then(|p| p.as_redb()) else {
        return Ok(());
    };
    in_the_chain(ctx, |graph, tenant, principal| async move {
        redb.audit_effect_write(
            &graph,
            medulla_persistence::redb_backend::EffectAudit {
                tenant: &tenant,
                principal: &principal,
                op,
                result,
                now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
            },
        )
        .await
    })
    .await
}

/// Append audit rows of a committed work-item write to the chain of its graph. `append` gets the
/// graph, and the tenant and the principal of the verified caller.
pub(super) async fn in_the_chain<F: std::future::Future<Output = Result<(), String>>>(
    ctx: &HandleContext<'_>,
    append: impl FnOnce(String, String, String) -> F,
) -> Result<(), String> {
    // The append commits a batch in the graph's scope: it runs with its publication under
    // the graph lock, which the work-item commit that precedes it has released.
    let _held =
        medulla_server_api_knob_config::routed_write_coalescer::lock_graph(ctx.graph_name).await;
    // The same carrier scopes `AuditAppend` writes and `AuditReadEvent` reads
    // under, so the pair is readable by the tenant that made it.
    let authority = medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(
        ctx.verified_context,
    )?;
    append(
        medulla_kernel::persist::sanitize(ctx.graph_name),
        authority.tenant_scope().to_string(),
        authority.actor_scope().to_string(),
    )
    .await?;
    // Every appended audit entry is one admitted maintenance batch: the scope version is
    // read and published under the graph lock, at exactly that version.
    match ctx.persistence.as_ref() {
        Some(persistence) => match persistence
            .read_mutation_graph_version(&medulla_kernel::persist::sanitize(ctx.graph_name))
            .await
        {
            Ok(Some(version)) => {
                ctx.core.mark_dirty_at(version);
            }
            _ => ctx.core.mark_dirty(),
        },
        None => ctx.core.mark_dirty(),
    }
    Ok(())
}
