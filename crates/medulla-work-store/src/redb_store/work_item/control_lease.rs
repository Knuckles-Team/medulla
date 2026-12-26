//! Native control-lease rows (graph-os MEDULLA-2). Issue and transition run inside
//! the SAME durable WorkItem MutationBatch transaction as the WorkItem
//! transitions (replicated, audited, idempotent under the caller's key), and
//! write through the same row writer, so the revision the reads project is the
//! one [`write_work_item_props`] maintains.
//!
//! The lifecycle rules and the row shape are owned by
//! [`medulla_work_types_orchestration::control_lease`]; this module only reads and writes rows.

use medulla_protocol_contracts::result_contract::coordination::IssueControlLease;
use medulla_protocol_contracts::result_contract::coordination::TransitionControlLease;
use medulla_work_types_orchestration::{
    control_lease::is_tenant_control_lease, control_lease::validate_control_lease_get,
    control_lease::ControlLeaseIssueOutcome, control_lease::ControlLeaseIssued,
    control_lease::ControlLeasePage, control_lease::ControlLeaseTarget,
    control_lease::ControlLeaseTransition, control_lease::ControlLeaseTransitionOutcome,
    control_lease::ControlLeaseView, control_lease::IssueControlLeaseRequest,
    control_lease::ListControlLeasesRequest, control_lease::TransitionControlLeaseRequest,
};

use super::*;

pub mod host_start;
mod pending_call;
mod plan_pair;
pub mod source_query;

type NodeRow = serde_json::Map<String, serde_json::Value>;

pub fn load_row(
    nodes: &ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    graph: &str,
    lease_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<NodeRow>, String> {
    nodes
        .get((graph, lease_id))?
        .map(|value| crypto.unseal(value.value()))
        .transpose()?
        .map(|bytes| decode_durable(&bytes))
        .transpose()
}

/// The control-lease arm of the WorkItem-family applier: `None` for any
/// method that is not a control-lease write.
pub fn apply_control_lease_rows(
    graph: &str,
    method: &Method,
    nodes: &mut NativeNodeRows<'_>,
    transitions: &mut NativeTransitionRows<'_>,
    native_work_items: &NativeNodeRows<'_>,
    committed_at_ms: u64,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    pending_call::require_claim(graph, method, native_work_items, crypto)?;
    match method {
        Method::IssueControlLease { request } => apply_issue_control_lease_row(
            graph,
            request,
            nodes,
            transitions,
            committed_at_ms,
            crypto,
        ),
        Method::TransitionControlLease { request } => apply_transition_control_lease_row(
            graph,
            request,
            nodes,
            transitions,
            committed_at_ms,
            crypto,
        ),
        _ => Ok(None),
    }
}

/// Issue one active lease; a row already holding the id is a `collision`,
/// whatever it is, and is left untouched.
pub fn apply_issue_control_lease_row(
    graph: &str,
    request: &IssueControlLeaseRequest,
    nodes: &mut NativeNodeRows<'_>,
    transitions: &mut NativeTransitionRows<'_>,
    committed_at_ms: u64,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    request.validate()?;
    if load_row(nodes, graph, &request.lease_id, crypto)?.is_some() {
        return medulla_protocol_contracts::support_04::ResultPayload::of::<IssueControlLease>(
            ControlLeaseIssued {
                outcome: ControlLeaseIssueOutcome::Collision,
                lease: None,
                changed_work_item_ids: Vec::new(),
            },
        )
        .map(Some);
    }
    let mut row = request.row();
    let pair =
        pending_call::registration(graph, request, &mut row, nodes, committed_at_ms, crypto)?;
    plan_pair::register(graph, request, &mut row, nodes, committed_at_ms, crypto)?;
    row.insert("updated_at_ms".into(), committed_at_ms.into());
    write_work_item_props(
        nodes,
        transitions,
        graph,
        &request.lease_id,
        &mut row,
        crypto,
    )?;
    let mut changed = pending_call::write_pair(graph, pair, nodes, transitions, crypto)?;
    changed.push(request.lease_id.clone());
    medulla_protocol_contracts::support_04::ResultPayload::of::<IssueControlLease>(
        ControlLeaseIssued {
            outcome: ControlLeaseIssueOutcome::Issued,
            lease: Some(ControlLeaseView::from_row(&request.lease_id, &row)?),
            changed_work_item_ids: changed,
        },
    )
    .map(Some)
}

/// Consume or end one lease along a legal edge, compare-and-set on the
/// revision the caller read.
pub fn apply_transition_control_lease_row(
    graph: &str,
    request: &TransitionControlLeaseRequest,
    nodes: &mut NativeNodeRows<'_>,
    transitions: &mut NativeTransitionRows<'_>,
    committed_at_ms: u64,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    request.validate()?;
    let row = load_row(nodes, graph, &request.lease_id, crypto)?
        .filter(|row| is_tenant_control_lease(row, &request.tenant));
    let Some(mut row) = row else {
        return transition_result(ControlLeaseTransitionOutcome::NotFound, None, false);
    };
    let current = ControlLeaseView::from_row(&request.lease_id, &row)?;
    if current.kind == medulla_work_types_orchestration::host_start::HOST_START_KIND
        && request.to == ControlLeaseTarget::Consumed
    {
        return Err(
            "ACCESS_DENIED: host-start consumption requires a qualified launch reservation".into(),
        );
    }
    // Use the mutation's authoritative timestamp, including on replicated replay.
    // Refuse expiry against the engine-stamped mutation time, not caller time.
    let expired = request.to == ControlLeaseTarget::Consumed
        && (committed_at_ms >= current.expires_at_ms
            || committed_at_ms >= current.hard_expires_at_ms);
    // MEDULLA-PLACEMENT-R782.3: the machine decides the edge. A refused edge (illegal,
    // terminal, stale revision or elapsed expiry) keeps the served `Conflict` outcome
    // until the served error mapper carries `TransitionRefused` (MEDULLA-ORCH-VOCAB-R811.5).
    let guards_hold = current.revision == request.expected_revision && !expired;
    let Ok(next) = current.status.apply(request.to.event(), |_| guards_hold) else {
        return transition_result(
            ControlLeaseTransitionOutcome::Conflict,
            Some(current),
            false,
        );
    };
    // Two-person approval is proven from the record: an approval is consumed only with the
    // verified decider the engine stamped, and the lease keeps it for every consumer.
    if request.to == ControlLeaseTarget::Consumed
        && current.kind
            == medulla_work_types_orchestration::control_lease::ACTION_APPROVAL_LEASE_KIND
        && request.decided_by.is_empty()
    {
        return Err("ACCESS_DENIED: deciding an approval requires a verified decider".into());
    }
    if !request.decided_by.is_empty() {
        row.insert("decided_by".into(), request.decided_by.clone().into());
    }
    let pair = pending_call::transition(graph, request, &row, nodes, committed_at_ms, crypto)?;
    let plan = plan_pair::consume(graph, request, &row, nodes, committed_at_ms, crypto)?;
    row.insert("status".into(), next.as_stored().into());
    row.insert("updated_at_ms".into(), committed_at_ms.into());
    write_work_item_props(
        nodes,
        transitions,
        graph,
        &request.lease_id,
        &mut row,
        crypto,
    )?;
    let ended = ControlLeaseView::from_row(&request.lease_id, &row)?;
    let mut changed = pending_call::write_pair(graph, pair, nodes, transitions, crypto)?;
    changed.extend(pending_call::write_pair(
        graph,
        plan,
        nodes,
        transitions,
        crypto,
    )?);
    changed.push(request.lease_id.clone());
    medulla_protocol_contracts::support_04::ResultPayload::of::<TransitionControlLease>(
        ControlLeaseTransition {
            outcome: ControlLeaseTransitionOutcome::Applied,
            lease: Some(ended),
            changed_work_item_ids: changed,
        },
    )
    .map(Some)
}

fn transition_result(
    outcome: ControlLeaseTransitionOutcome,
    lease: Option<ControlLeaseView>,
    changed: bool,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    let changed_work_item_ids = lease
        .as_ref()
        .filter(|_| changed)
        .map(|lease| vec![lease.lease_id.clone()])
        .unwrap_or_default();
    medulla_protocol_contracts::support_04::ResultPayload::of::<TransitionControlLease>(
        ControlLeaseTransition {
            outcome,
            lease,
            changed_work_item_ids,
        },
    )
    .map(Some)
}

/// `GetControlLease`: the caller's view of one lease, `None` when no control
/// lease with this id belongs to `tenant`. An MVCC snapshot read.
pub fn read_control_lease(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    lease_id: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<ControlLeaseView>, String> {
    validate_control_lease_get(tenant, lease_id)?;
    let (_, row) = medulla_work_item_records::redb_store::work_item::read::snapshot_row(
        shard, graph, lease_id, crypto,
    )?;
    row.filter(|row| is_tenant_control_lease(row, tenant))
        .map(|row| ControlLeaseView::from_row(lease_id, &row))
        .transpose()
}

/// `ListControlLeases`: one bounded page of `request.tenant`'s control leases.
pub fn list_control_leases(
    shard: &Shard,
    graph: &str,
    request: &ListControlLeasesRequest,
    crypto: DurableCrypto<'_>,
) -> Result<ControlLeasePage, String> {
    request.validate()?;
    let resume_after = request.resume_after()?;
    let page = medulla_work_item_records::redb_store::work_item::read::scan_keyset_page(
        shard,
        graph,
        request,
        resume_after.as_deref(),
        crypto,
    )?;
    Ok(ControlLeasePage {
        leases: page.items,
        next_cursor: page.next_cursor,
    })
}

#[cfg(test)]
mod tests;
