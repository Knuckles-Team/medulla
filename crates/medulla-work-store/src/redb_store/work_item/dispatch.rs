//! WorkItem dispatch.rs transitions.

use super::*;

pub struct WorkItemApplyRequest<'args, 'table, 'crypto> {
    pub graph: &'args str,
    pub batch_id: &'args str,
    pub method: &'args Method,
    /// The verified caller of the batch, who holds the lease of a claim; `None` for a batch of
    /// the engine itself.
    pub caller: Option<&'args str>,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    /// The WorkItem transition ledger (MEDULLA-DURABLE-KERNEL-R028.2.1).
    pub transitions:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static [u8]>,
    pub holds: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub work_item_index:
        &'args ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static str>,
    pub counters:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub pressure_index: &'args mut ScopedOwnerTableMut<
        'table,
        (
            &'static str,
            &'static str,
            &'static str,
            &'static str,
            u64,
            &'static str,
        ),
        u8,
    >,
    pub policies: &'args ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub native_work_items:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    /// Edge and command-sequence rows, and the batch's authoritative time:
    /// what a `GapUpsert` needs to admit its WorkItem (EH-348).
    pub edges: &'args mut NativeEdgeRows<'table>,
    pub command_sequences: &'args mut NativeSequenceRows<'table>,
    pub committed_at_ms: u64,
    pub crypto: DurableCrypto<'crypto>,
    /// The MEDULLA-DURABLE-KERNEL-R820.1 effect tables, keyed `(graph, work_item_id, attempt)`.
    pub effect_receipts: &'args mut super::effect::EffectTable<'table>,
    pub admitted_requests: &'args mut super::effect::EffectTable<'table>,
}

pub fn apply_work_item_rows(
    request: WorkItemApplyRequest<'_, '_, '_>,
) -> Result<Option<medulla_protocol_types_result_contract::support_04::ResultPayload>, String> {
    let WorkItemApplyRequest {
        graph,
        batch_id,
        method,
        caller,
        nodes,
        transitions,
        holds,
        work_item_index,
        counters,
        pressure_index,
        policies,
        native_work_items,
        edges,
        command_sequences,
        committed_at_ms,
        crypto,
        effect_receipts,
        admitted_requests,
    } = request;
    match method {
        Method::MarkWorkItemEffectStarted { request } => {
            effect_result::<
                medulla_protocol_types_result_contract::result_contract::coordination::MarkWorkItemEffectStarted,
            >(super::effect::apply_mark_effect_started_row(
                graph,
                request,
                nodes,
                transitions,
                committed_at_ms,
                crypto,
            ))
        }
        Method::RecordEffectReceipt { request } => {
            effect_result::<
                medulla_protocol_types_result_contract::result_contract::coordination::RecordEffectReceipt,
            >(super::effect::apply_record_effect_receipt_row(
                graph,
                request,
                nodes,
                super::effect::EffectReceiptTables {
                    transitions,
                    receipts: effect_receipts,
                    admitted: admitted_requests,
                },
                committed_at_ms,
                crypto,
            ))
        }
        Method::SubmitAdmittedRequest { request } => {
            effect_result::<
                medulla_protocol_types_result_contract::result_contract::coordination::SubmitAdmittedRequest,
            >(super::effect::apply_submit_admitted_request_row(
                graph,
                request,
                nodes,
                admitted_requests,
                crypto,
            ))
        }
        Method::ClaimWorkItem { request } => apply_claim_work_item_row(
            graph,
            (request, caller),
            nodes,
            transitions,
            native_work_items,
            crypto,
        ),
        Method::RenewWorkItemLease {
            tenant,
            work_item_id,
            worker_id,
            lease_epoch,
            fencing_token,
            now_ms,
            lease_ms,
        } => apply_renew_work_item_lease_row(RenewWorkItemLeaseInput {
            fence: WorkItemFenceKey {
                graph,
                tenant,
                work_item_id,
                worker_id,
                lease_epoch: *lease_epoch,
                fencing_token: *fencing_token,
            },
            now_ms: *now_ms,
            lease_ms: *lease_ms,
            nodes: &mut *nodes,
            transitions: &mut *transitions,
            crypto,
        }),
        Method::CasWorkItemMetadata { request } => apply_cas_work_item_metadata_row(
            graph,
            request,
            committed_at_ms,
            nodes,
            transitions,
            crypto,
        ),
        Method::CommitWorkItemResult {
            tenant,
            work_item_id,
            worker_id,
            lease_epoch,
            fencing_token,
            outcome,
            result_ref,
            error_ref,
            retryable,
            now_ms,
            outcome_extension,
            run_completion,
            idempotency_key: _,
        } => apply_commit_work_item_result_row(CommitWorkItemResultInput {
            graph,
            tenant,
            work_item_id,
            worker_id,
            lease_epoch: *lease_epoch,
            fencing_token: *fencing_token,
            outcome,
            result_ref,
            error_ref,
            retryable: *retryable,
            // Ordinary completion binds both the live fence and terminal timestamp to
            // the engine commit clock, never the caller's backdated wire value.
            // Legacy and delegated commits retain their existing clock semantics.
            now_ms: if run_completion.is_some() {
                committed_at_ms
            } else {
                *now_ms
            },
            outcome_extension: outcome_extension.as_deref(),
            run_completion: run_completion.as_deref(),
            batch_id,
            nodes: &mut *nodes,
            transitions: &mut *transitions,
            edges: &mut *edges,
            holds: &mut *holds,
            work_item_index,
            counters: &mut *counters,
            pressure_index: &mut *pressure_index,
            policies,
            crypto,
        }),
        Method::CancelWorkItem {
            tenant,
            work_item_id,
            reason_ref,
            canceller,
            now_ms,
            ..
        } => apply_cancel_work_item_row(CancelWorkItemInput {
            graph,
            tenant,
            work_item_id,
            reason_ref,
            canceller: canceller.as_deref(),
            now_ms: *now_ms,
            nodes: &mut *nodes,
            transitions: &mut *transitions,
            holds: &mut *holds,
            work_item_index,
            counters: &mut *counters,
            pressure_index: &mut *pressure_index,
            policies,
            crypto,
        }),
        Method::RecoverWorkItemLease {
            tenant,
            work_item_id,
            recoverer,
            ..
        } => super::lease_holder::apply_recover_lease_row(
            (graph, tenant, work_item_id),
            recoverer.as_deref(),
            committed_at_ms,
            nodes,
            transitions,
            crypto,
        ),
        Method::DeferWorkItem {
            tenant,
            work_item_id,
            worker_id,
            lease_epoch,
            fencing_token,
            next_retry_at_ms,
            reason_ref,
            now_ms,
            ..
        } => apply_defer_work_item_row(DeferWorkItemInput {
            fence: WorkItemFenceKey {
                graph,
                tenant,
                work_item_id,
                worker_id,
                lease_epoch: *lease_epoch,
                fencing_token: *fencing_token,
            },
            next_retry_at_ms: *next_retry_at_ms,
            reason_ref,
            now_ms: *now_ms,
            nodes: &mut *nodes,
            transitions: &mut *transitions,
            crypto,
        }),
        // EH-558 sealed-record retirement shares this kernel.
        Method::RetireSealedRecord { request } => {
            apply_retire_sealed_record_row(graph, request, nodes, crypto)
        }
        // graph-os MEDULLA-2 control-lease and EH-348 work-market writes share this
        // kernel; EH-346 policy-evolution records are its other row writer;
        // anything else is not a WorkItem-family row transition and answers `None`.
        other => match apply_policy_record_rows(graph, other, nodes, transitions, crypto)? {
            Some(result) => Ok(Some(result)),
            None => apply_native_record_rows(NativeRecordRequest {
                graph,
                batch_id,
                method: other,
                nodes,
                transitions,
                native_work_items,
                edges,
                command_sequences,
                committed_at_ms,
                crypto,
            }),
        },
    }
}

/// Wrap one effect write in its typed result payload.
fn effect_result<C>(
    written: Result<medulla_work_types_orchestration::work_item_read::EffectWriteResult, String>,
) -> Result<Option<medulla_protocol_types_result_contract::support_04::ResultPayload>, String>
where
    C: medulla_protocol_types_result_contract::result_contract::MethodResult<
        Body = medulla_work_types_orchestration::work_item_read::EffectWriteResult,
    >,
{
    medulla_protocol_types_result_contract::support_04::ResultPayload::of::<C>(written?).map(Some)
}
