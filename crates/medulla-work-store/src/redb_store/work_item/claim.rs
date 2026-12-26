//! WorkItem claim.rs transitions.

use super::*;

/// One selectable row of a claim scan: `(prio_bucket, deadline, created_at_ms,
/// node_id, props)`.  The first four components are the sort key.
pub type ClaimCandidateRow = (
    u64,
    u64,
    u64,
    String,
    serde_json::Map<String, serde_json::Value>,
);

/// What the claim scan decided about one scanned node.
pub enum ClaimRowOutcome {
    /// Not a claimable row for this request; the scan moves on.
    Skip,
    /// A live lease held by someone else — counts against the tenant quota.
    InFlight,
    /// An expired lease past its attempt ceiling, retired to `dead_letter`.
    Exhausted(serde_json::Map<String, serde_json::Value>),
    /// A selectable candidate.
    Candidate(ClaimCandidateRow),
}

/// Everything one pass over the graph's nodes produced for a claim.
pub struct ClaimWorkItemScan {
    pub inflight: u32,
    pub candidates: Vec<ClaimCandidateRow>,
    // The redb range cursor immutably borrows the table, so expired
    // exhausted rows are collected here and written only after the
    // scan. They still commit in this same MutationBatch transaction.
    pub exhausted: Vec<(String, serde_json::Map<String, serde_json::Value>)>,
    pub changed_work_item_ids: Vec<String>,
}

/// Choose a fence newer than either persisted authority counter. Refuse
/// exhaustion before modifying the row rather than reusing a saturated fence.
fn next_claim_epoch(props: &serde_json::Map<String, serde_json::Value>) -> Result<u64, String> {
    property_u64(props, "lease_epoch")
        .max(property_u64(props, "fencing_token"))
        .checked_add(1)
        .ok_or_else(|| "ClaimWorkItem lease fence overflow".to_string())
}

/// The row bookkeeping of a LeaseExpire edge into `dead_letter` (W25/W26).
fn retire_exhausted_lease(
    props: &mut serde_json::Map<String, serde_json::Value>,
    now_s: f64,
    next_epoch: u64,
) {
    props.insert("lease_epoch".into(), serde_json::Value::from(next_epoch));
    props.insert("fencing_token".into(), serde_json::Value::from(next_epoch));
    props.insert("lease_owner".into(), serde_json::Value::Null);
    props.insert("lease_expires_at".into(), serde_json::Value::Null);
    props.insert("completed_at".into(), serde_json::Value::from(now_s));
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert(
        "error_ref".into(),
        serde_json::Value::String("lease_exhausted".into()),
    );
}

/// The row bookkeeping of a LeaseExpire edge back to `ready` (W23/W24): a fresh fence.
fn reclaim_expired_lease(props: &mut serde_json::Map<String, serde_json::Value>, next_epoch: u64) {
    props.insert("lease_epoch".into(), serde_json::Value::from(next_epoch));
    props.insert("fencing_token".into(), serde_json::Value::from(next_epoch));
    props.insert("lease_owner".into(), serde_json::Value::Null);
    props.insert("lease_expires_at".into(), serde_json::Value::Null);
}

/// Fence out an expired lease owner before the item participates in selection.
/// Returns `true` when the item went terminal (`cancelled` for a requested cancel, else
/// `dead_letter` once its attempts are spent); `false` when it was reclaimed back to
/// `ready`. The machine's LeaseExpire guards decide: an item whose effect may have
/// happened keeps its attempt and is never dead-lettered (MEDULLA-DURABLE-KERNEL-R820.2).
/// Either way the update is still private to the held transaction.
pub fn claim_reclaim_expired_lease(
    props: &mut serde_json::Map<String, serde_json::Value>,
    node_id: &str,
    status: &str,
    now_s: f64,
) -> Result<bool, String> {
    let _ = (node_id, status);
    let next_epoch = next_claim_epoch(props)?;
    if super::cancel::cancel_requested(props) {
        super::cancel::retire_cancel_requested_lease(props, &None, now_s)?;
        return Ok(true);
    }
    let facts =
        medulla_work_item_records::redb_store::work_item::machine::row_facts(props, now_s, false);
    let next = medulla_work_item_records::redb_store::work_item::machine::fire(
        props,
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::LeaseExpire,
        &facts,
    )?;
    if next.is_terminal() {
        retire_exhausted_lease(props, now_s, next_epoch);
        Ok(true)
    } else {
        reclaim_expired_lease(props, next_epoch);
        Ok(false)
    }
}

/// The selection filter, in its original order: the item must be `ready`, match
/// every supplied queue/class/fairness selector, be past its retry backoff, and
/// not have blown its deadline.
pub fn claim_candidate_is_excluded(
    props: &serde_json::Map<String, serde_json::Value>,
    request: &medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    now_s: f64,
) -> bool {
    medulla_work_item_records::redb_store::work_item::machine::stored_status(props).ok()
        != Some(medulla_work_types_orchestration::work_item_machine::WorkItemStatus::Ready)
        || request
            .queue_ref
            .as_deref()
            .is_some_and(|queue| property_string(props, "queue") != queue)
        || request
            .resource_class
            .as_deref()
            .is_some_and(|resource_class| {
                property_string(props, "resource_class") != resource_class
            })
        || request
            .fairness_group
            .as_deref()
            .is_some_and(|fairness_group| {
                property_string(props, "fairness_group") != fairness_group
            })
        || property_f64(props, "next_retry_at") > now_s
        || medulla_work_types_orchestration::work_item_machine::WorkItemStatus::Ready
            .apply(
                medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Claim,
                &medulla_work_item_records::redb_store::work_item::machine::row_facts(
                    props, now_s, false,
                ),
            )
            .is_err()
        || props
            .get("deadline_unix")
            .and_then(serde_json::Value::as_f64)
            .is_some_and(|deadline| deadline < now_s)
}

/// The sort-key deadline of a selectable candidate: an absent (or already
/// filtered-out) deadline sorts last.
pub fn claim_candidate_deadline(
    props: &serde_json::Map<String, serde_json::Value>,
    now_s: f64,
) -> u64 {
    props
        .get("deadline_unix")
        .and_then(serde_json::Value::as_f64)
        .filter(|deadline| *deadline >= now_s)
        .map(|deadline| (deadline * 1000.0) as u64)
        .unwrap_or(u64::MAX)
}

/// Classify one scanned node for a claim request.  The checks run in the
/// original order, which matters: admission is tenant-wide even for an exact-id
/// delivery, so live leases contribute to the quota before the exact-id filter,
/// and that filter runs before an expired unrelated row could be reclaimed.
pub fn classify_claim_row(
    request: &medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    node_id: &str,
    mut props: serde_json::Map<String, serde_json::Value>,
    now_s: f64,
) -> Result<ClaimRowOutcome, String> {
    if property_string(&props, "node_type") != "WorkItem" {
        return Ok(ClaimRowOutcome::Skip);
    }
    if property_string(&props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
        != request.tenant_ref.as_str()
    {
        return Ok(ClaimRowOutcome::Skip);
    }
    let status = property_string(&props, "status").to_string();
    let holds_lease =
        medulla_work_item_records::redb_store::work_item::machine::holds_lease_row(&props);
    if holds_lease && property_f64(&props, "lease_expires_at") > now_s {
        return Ok(ClaimRowOutcome::InFlight);
    }
    if request
        .work_item_id
        .as_deref()
        .is_some_and(|selected| selected != node_id)
    {
        return Ok(ClaimRowOutcome::Skip);
    }
    if holds_lease && claim_reclaim_expired_lease(&mut props, node_id, &status, now_s)? {
        return Ok(ClaimRowOutcome::Exhausted(props));
    }
    if claim_candidate_is_excluded(&props, request, now_s) {
        return Ok(ClaimRowOutcome::Skip);
    }
    let deadline = claim_candidate_deadline(&props, now_s);
    Ok(ClaimRowOutcome::Candidate((
        property_u64(&props, "prio_bucket"),
        deadline,
        (property_f64(&props, "created_at") * 1000.0) as u64,
        node_id.to_string(),
        props,
    )))
}

/// One pass over the open WorkItems of this graph, tallying the tenant's in-flight
/// leases, the expired rows to retire, and the claimable candidates.
pub fn scan_claim_work_item_candidates(
    graph: &str,
    request: &medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    now_s: f64,
    nodes: &ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
    transitions: &ScopedOwnerTableMut<'_, (&'static str, &'static str, u64), &'static [u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<ClaimWorkItemScan, String> {
    let open = open_items::open_items(transitions, graph, nodes, None, crypto)?;
    let mut scan = ClaimWorkItemScan {
        inflight: 0,
        candidates: Vec::new(),
        exhausted: Vec::new(),
        changed_work_item_ids: Vec::new(),
    };
    for node_id in open {
        let node_id = node_id.as_str();
        let Some(value) = nodes.get((graph, node_id))? else {
            continue;
        };
        let row = open_items::read_row(transitions, graph, node_id, value.value(), crypto)?;
        let open_items::StoredRow::Readable(props) = row else {
            continue;
        };
        match classify_claim_row(request, node_id, props, now_s)? {
            ClaimRowOutcome::Skip => {}
            ClaimRowOutcome::InFlight => scan.inflight = scan.inflight.saturating_add(1),
            ClaimRowOutcome::Exhausted(props) => {
                let node_id = node_id.to_string();
                scan.changed_work_item_ids.push(node_id.clone());
                scan.exhausted.push((node_id, props));
            }
            ClaimRowOutcome::Candidate(candidate) => scan.candidates.push(candidate),
        }
    }
    Ok(scan)
}

/// The `claimed: false` result shape, shared by the tenant-quota and empty-queue
/// refusals.
pub fn claim_not_claimed_payload(
    reason: ClaimWorkItemResultReason,
    inflight: u32,
    changed_work_item_ids: Vec<String>,
) -> Result<medulla_protocol_contracts::support_04::ResultPayload, String> {
    medulla_protocol_contracts::support_04::ResultPayload::of::<
        medulla_protocol_contracts::result_contract::coordination::ClaimWorkItem,
    >(ClaimWorkItemResult {
        schema_version: ClaimWorkItemResultSchemaVersion::V1,
        claimed: false,
        reason,
        work_item_id: None,
        kind: None,
        payload_ref: None,
        lease_holder_ref: None,
        lease_epoch: None,
        fencing_token: None,
        lease_expires_at_ms: None,
        attempt: None,
        max_attempts: None,
        tenant_in_flight: Some(u64::from(inflight)),
        changed_work_item_ids,
        capability_digest: None,
        catalog_digest: None,
        model_digest: None,
        policy_digest: None,
        delegator_id: None,
        selected_agent_id: None,
        delegation_id: None,
        submitter: None,
    })
}

/// A non-empty string at `key` of a JSON object, or `None`.
fn identity_text(
    object: Option<&serde_json::Map<String, serde_json::Value>>,
    key: &str,
) -> Option<String> {
    object
        .and_then(|map| map.get(key))
        .and_then(serde_json::Value::as_str)
        .filter(|text| !text.is_empty())
        .map(str::to_string)
}

/// Stamp the granted lease onto the selected candidate and report its
/// `(lease_epoch, attempt)`.
///
/// The native claim authority owns the per-attempt WorkItem fence.  Ready
/// submissions cannot supply one through generic graph writes; deriving it from
/// the authoritative lease epoch keeps the Raft transition deterministic while
/// ensuring every capability-bound live lease has a non-empty fence that changes
/// on reclaim.
pub fn claim_grant_lease(
    props: &mut serde_json::Map<String, serde_json::Value>,
    worker_id: &str,
    now_s: f64,
    lease_until_s: f64,
) -> Result<(u64, u64), String> {
    let epoch = next_claim_epoch(props)?;
    // W02: Ready to Leased on Claim; the selection filter already proved the guard.
    let facts =
        medulla_work_item_records::redb_store::work_item::machine::row_facts(props, now_s, false);
    medulla_work_item_records::redb_store::work_item::machine::fire(
        props,
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Claim,
        &facts,
    )?;
    // A claim of a `Started` item continues the same attempt.
    let attempt = if medulla_work_item_records::redb_store::work_item::effect::effect_started(props)
    {
        property_u64(props, "attempt")
    } else {
        property_u64(props, "attempt").saturating_add(1)
    };
    props.insert(
        "lease_owner".into(),
        serde_json::Value::String(worker_id.to_string()),
    );
    props.insert(
        "last_lease_owner".into(),
        serde_json::Value::String(worker_id.to_string()),
    );
    props.insert("lease_epoch".into(), serde_json::Value::from(epoch));
    props.insert("fencing_token".into(), serde_json::Value::from(epoch));
    props.insert(
        "lease_expires_at".into(),
        serde_json::Value::from(lease_until_s),
    );
    props.insert(
        "work_item_fence".into(),
        serde_json::Value::String(format!("lease-fence-v1:{epoch}")),
    );
    props.insert("heartbeat_at".into(), serde_json::Value::from(now_s));
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert("attempt".into(), serde_json::Value::from(attempt));
    Ok((epoch, attempt))
}

struct ClaimWorkItemApply<'args, 'table, 'crypto> {
    pub graph: &'args str,
    pub request: &'args medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    pub now_ms: u64,
    pub lease_ms: u64,
    pub now_s: f64,
    pub lease_until_s: f64,
    pub inflight: u32,
    pub node_id: String,
    pub props: serde_json::Map<String, serde_json::Value>,
    pub changed_work_item_ids: Vec<String>,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub transitions:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static [u8]>,
    pub native_work_items:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub crypto: DurableCrypto<'crypto>,
}

fn write_exhausted_claim_rows(
    graph: &str,
    exhausted: Vec<(String, serde_json::Map<String, serde_json::Value>)>,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    for (node_id, mut props) in exhausted {
        write_work_item_props(nodes, transitions, graph, &node_id, &mut props, crypto)?;
    }
    Ok(())
}

fn select_claim_candidate(mut candidates: Vec<ClaimCandidateRow>) -> Option<ClaimCandidateRow> {
    candidates.sort_by(|left, right| {
        (&left.0, &left.1, &left.2, &left.3).cmp(&(&right.0, &right.1, &right.2, &right.3))
    });
    candidates.into_iter().next()
}

fn apply_claimed_work_item(
    input: ClaimWorkItemApply<'_, '_, '_>,
) -> Result<medulla_protocol_contracts::support_04::ResultPayload, String> {
    let ClaimWorkItemApply {
        graph,
        request,
        now_ms,
        lease_ms,
        now_s,
        lease_until_s,
        inflight,
        node_id,
        mut props,
        mut changed_work_item_ids,
        nodes,
        transitions,
        native_work_items,
        crypto,
    } = input;
    let worker_id = &request.worker_ref;
    let (epoch, attempt) = claim_grant_lease(&mut props, worker_id, now_s, lease_until_s)?;
    let kind = property_string(&props, "kind").to_string();
    let payload_ref = property_string(&props, "payload_ref").to_string();
    let max_attempts = property_u64(&props, "max_attempts").max(1);
    // The identity the item was submitted with, exactly the bindings
    // `CommitWorkItemResult` later requires of a terminal outcome bundle.
    let metadata = props.get("metadata").and_then(serde_json::Value::as_object);
    let context = props.get("context").and_then(serde_json::Value::as_object);
    let capability_digest = identity_text(metadata, "capability_digest");
    let delegation_id = identity_text(metadata, "delegation_id");
    let selected_agent_id = identity_text(metadata, "agent_id");
    let delegator_id = identity_text(context, "agent_id");
    let catalog_digest = identity_text(Some(&props), "catalog_digest");
    let model_digest = identity_text(Some(&props), "model_digest");
    let policy_digest = identity_text(Some(&props), "policy_digest");
    let submitter = request
        .expected_submitter
        .as_ref()
        .and_then(|_| medulla_work_types_orchestration::work_item_read::submitter_of_row(&props));
    write_work_item_props(nodes, transitions, graph, &node_id, &mut props, crypto)?;
    medulla_work_item_records::redb_store::work_item_capability::record_native_claim_in_wtx(
        native_work_items,
        graph,
        &node_id,
        &props,
        now_ms,
        crypto,
    )?;
    changed_work_item_ids.push(node_id.clone());
    medulla_protocol_contracts::support_04::ResultPayload::of::<
        medulla_protocol_contracts::result_contract::coordination::ClaimWorkItem,
    >(ClaimWorkItemResult {
        schema_version: ClaimWorkItemResultSchemaVersion::V1,
        claimed: true,
        reason: ClaimWorkItemResultReason::Claimed,
        work_item_id: Some(node_id),
        kind: (!kind.is_empty()).then_some(kind),
        payload_ref: (!payload_ref.is_empty()).then_some(payload_ref),
        lease_holder_ref: Some(worker_id.clone()),
        lease_epoch: Some(epoch),
        fencing_token: Some(epoch),
        lease_expires_at_ms: Some(now_ms.saturating_add(lease_ms)),
        attempt: Some(attempt),
        max_attempts: Some(max_attempts),
        tenant_in_flight: Some(u64::from(inflight.saturating_add(1))),
        changed_work_item_ids,
        capability_digest,
        catalog_digest,
        model_digest,
        policy_digest,
        delegator_id,
        selected_agent_id,
        delegation_id,
        submitter,
    })
}

/// Refuse a claim whose `expected_submitter` did not submit the named item
/// (MEDULLA-IDENTITY-R763.3). It runs before the scan, so a refused claim writes nothing. An
/// absent item, an item of another tenant and an item with no recorded submitter answer alike.
fn require_expected_submitter(
    graph: &str,
    request: &medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    nodes: &ScopedOwnerTableMut<'_, (&'static str, &'static str), &'static [u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let Some(expected) = request.expected_submitter.as_deref() else {
        return Ok(());
    };
    let Some(work_item_id) = request.work_item_id.as_deref() else {
        return Err("INVALID_ARGUMENT: expected_submitter needs work_item_id".to_string());
    };
    let row: Option<serde_json::Map<String, serde_json::Value>> = nodes
        .get((graph, work_item_id))?
        .map(|value| {
            crypto
                .unseal(value.value())
                .and_then(|bytes| decode_durable(&bytes))
        })
        .transpose()?;
    let matches = row
        .filter(|row| {
            property_string(row, "node_type") == "WorkItem"
                && property_string(row, medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
                    == request.tenant_ref
        })
        .and_then(|row| medulla_work_types_orchestration::work_item_read::submitter_of_row(&row))
        .is_some_and(|submitter| {
            submitter.principal == expected && submitter.tenant == request.tenant_ref
        });
    if matches {
        return Ok(());
    }
    Err(format!(
        "{}: no WorkItem with this id was submitted by the expected submitter",
        medulla_method_contract::contract::ServerErrorCode::WorkItemSubmitterMismatch
    ))
}

pub fn apply_claim_work_item_row<'txn, 'crypto>(
    graph: &str,
    request: &medulla_result_types::epistemic_operations::ClaimWorkItemRequest,
    nodes: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str), &'static [u8]>,
    transitions: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str, u64), &'static [u8]>,
    native_work_items: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str), &'static [u8]>,
    crypto: DurableCrypto<'crypto>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    let tenant = &request.tenant_ref;
    let worker_id = &request.worker_ref;
    let now_ms = request.now_ms;
    let lease_ms = request.lease_ms;
    let max_tenant_in_flight = request.max_tenant_in_flight;
    if tenant.trim().is_empty()
        || worker_id.trim().is_empty()
        || lease_ms == 0
        || !(1..=4096).contains(&max_tenant_in_flight)
    {
        return Err("ClaimWorkItem request violates the current protocol contract".into());
    }
    require_expected_submitter(graph, request, nodes, crypto)?;
    let now_s = now_ms as f64 / 1000.0;
    let lease_until_s = now_s + (lease_ms as f64 / 1000.0);
    let tenant_in_flight_limit = max_tenant_in_flight as u32;
    let ClaimWorkItemScan {
        inflight,
        candidates,
        exhausted,
        changed_work_item_ids,
    } = scan_claim_work_item_candidates(graph, request, now_s, nodes, transitions, crypto)?;
    write_exhausted_claim_rows(graph, exhausted, nodes, transitions, crypto)?;
    if inflight >= tenant_in_flight_limit {
        return Ok(Some(claim_not_claimed_payload(
            ClaimWorkItemResultReason::TenantQuota,
            inflight,
            changed_work_item_ids,
        )?));
    }
    let Some((_, _, _, node_id, props)) = select_claim_candidate(candidates) else {
        return Ok(Some(claim_not_claimed_payload(
            ClaimWorkItemResultReason::Empty,
            inflight,
            changed_work_item_ids,
        )?));
    };
    Ok(Some(apply_claimed_work_item(ClaimWorkItemApply {
        graph,
        request,
        now_ms,
        lease_ms,
        now_s,
        lease_until_s,
        inflight,
        node_id,
        props,
        changed_work_item_ids,
        nodes: &mut *nodes,
        transitions: &mut *transitions,
        native_work_items: &mut *native_work_items,
        crypto,
    })?))
}

#[cfg(test)]
#[path = "submitter_tests.rs"]
mod submitter_tests;

#[cfg(test)]
mod tests {
    use super::*;

    fn lease_props(epoch: u64, token: u64) -> serde_json::Map<String, serde_json::Value> {
        serde_json::json!({
            "status": "running", "lease_epoch": epoch, "fencing_token": token,
            "lease_owner": "old-worker", "lease_expires_at": 1.0,
            "work_item_fence": format!("lease-fence-v1:{epoch}"),
            "attempt": 1, "max_attempts": 3
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn grant_refuses_either_exhausted_fence_without_mutation() {
        for (epoch, token) in [(u64::MAX, 7), (7, u64::MAX), (u64::MAX, u64::MAX)] {
            let mut props = lease_props(epoch, token);
            let before = props.clone();
            assert_eq!(
                claim_grant_lease(&mut props, "new-worker", 2.0, 3.0),
                Err("ClaimWorkItem lease fence overflow".into())
            );
            assert_eq!(props, before);
        }
    }

    #[test]
    fn reclaim_refuses_exhausted_fences_before_requeue_or_retirement() {
        for (epoch, token) in [(u64::MAX, 7), (7, u64::MAX), (u64::MAX, u64::MAX)] {
            for attempts in [1, 3] {
                let mut props = lease_props(epoch, token);
                props.insert("attempt".into(), attempts.into());
                let before = props.clone();
                assert_eq!(
                    claim_reclaim_expired_lease(&mut props, "work-1", "running", 2.0),
                    Err("ClaimWorkItem lease fence overflow".into())
                );
                assert_eq!(props, before);
            }
        }
    }

    // MEDULLA-ORCH-VOCAB-R812.1: there is no Claim edge from Running. A running item whose
    // lease expired is reclaimed first (W24, guard: lease expired, attempts left) and the
    // Ready row is then granted (W02) under a fresh epoch and fencing token.
    #[test]
    fn grant_advances_beyond_both_authority_counters() {
        for (epoch, token) in [(4, 9), (9, 4), (u64::MAX - 3, u64::MAX - 3)] {
            let mut props = lease_props(epoch, token);
            assert_eq!(
                claim_reclaim_expired_lease(&mut props, "work-1", "running", 2.0),
                Ok(false)
            );
            let counter = |key: &str| props[key].as_u64().unwrap_or(0);
            let next = counter("lease_epoch").max(counter("fencing_token")) + 1;
            assert!(
                next > epoch.max(token) + 1,
                "the grant moves past the reclaim fence"
            );
            assert_eq!(
                claim_grant_lease(&mut props, "new-worker", 1.0e9, 1.0e9 + 1.0),
                Ok((next, 2))
            );
            assert_eq!(props["lease_epoch"], next);
            assert_eq!(props["fencing_token"], next);
            assert_eq!(props["work_item_fence"], format!("lease-fence-v1:{next}"));
            assert_eq!(props["lease_owner"], "new-worker");
        }
    }

    #[test]
    fn reclaim_then_grant_cannot_reuse_last_available_fence() {
        let mut props = lease_props(u64::MAX - 1, u64::MAX - 1);
        assert_eq!(
            claim_reclaim_expired_lease(&mut props, "work-1", "running", 2.0),
            Ok(false)
        );
        let reclaimed = props.clone();
        assert!(claim_grant_lease(&mut props, "new-worker", 2.0, 3.0).is_err());
        assert_eq!(props, reclaimed);
    }

    fn claim_request(
        selected: Option<&str>,
    ) -> medulla_result_types::epistemic_operations::ClaimWorkItemRequest {
        medulla_result_types::epistemic_operations::ClaimWorkItemRequest {
            schema_version:
                medulla_result_types::epistemic_operations::ClaimWorkItemRequestSchemaVersion::V1,
            tenant_ref: "tenant-a".into(),
            work_item_id: selected.map(str::to_string),
            queue_ref: None,
            resource_class: None,
            fairness_group: None,
            worker_ref: "new-worker".into(),
            now_ms: 2000,
            lease_ms: 1000,
            expected_submitter: None,
            max_tenant_in_flight: 10,
        }
    }

    /// The payload of a media row is sealed by the media runtime, so in a store without a data key
    /// nothing opens it. The reads and scans for WorkItems pass over it, and it can be replaced.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R798.1
    #[cfg(feature = "security")]
    #[test]
    fn a_media_row_ends_no_scan_for_work_items() {
        use super::super::test_shard::{check_guard, open, with_node_rows, GRAPH};
        let media = format!(
            "{}document_a",
            medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX
        );
        let mut sealed = vec![0xE6];
        sealed.extend_from_slice(&[0u8; 40]);
        let mut item = lease_props(4, 9);
        item.insert("node_type".into(), "WorkItem".into());
        item.insert("tenant".into(), "tenant-a".into());
        let item = rmp_serde::to_vec_named(&item).unwrap();
        let temp = open("media-row");
        let scanned = with_node_rows(&temp.shard, "scan", |nodes, transitions| {
            nodes.insert((GRAPH, media.as_str()), sealed.as_slice())?;
            nodes.insert((GRAPH, "work-1"), item.as_slice())?;
            for (id, row) in [(media.as_str(), &sealed), ("work-1", &item)] {
                medulla_store::redb_store::open_items::note_encoded(transitions, GRAPH, id, row)?;
            }
            let crypto = DurableCrypto::none();
            let request = claim_request(None);
            let scan =
                scan_claim_work_item_candidates(GRAPH, &request, 2.0, nodes, transitions, crypto)?;
            let running = super::super::submit::count_submit_work_item_tenant_inflight(
                GRAPH,
                "tenant-a",
                nodes,
                transitions,
                crypto,
            )?;
            Ok((running, scan.exhausted.len(), scan.candidates.len()))
        });
        let (inflight, exhausted, candidates) = scanned;
        assert_eq!((inflight, exhausted + candidates), (1, 1));
        let replace = Method::AddNode {
            node_id: media,
            properties_msgpack: sealed,
        };
        assert_eq!(check_guard(&temp.shard, "replace", replace), Ok(()));
    }

    #[test]
    fn claim_classification_propagates_exhaustion_after_exact_id_filter() {
        let mut props = lease_props(u64::MAX, u64::MAX);
        props.insert("node_type".into(), "WorkItem".into());
        props.insert("tenant".into(), "tenant-a".into());
        assert!(matches!(
            classify_claim_row(
                &claim_request(Some("another-item")),
                "work-1",
                props.clone(),
                2.0
            ),
            Ok(ClaimRowOutcome::Skip)
        ));
        assert!(matches!(
            classify_claim_row(&claim_request(Some("work-1")), "work-1", props, 2.0),
            Err(error) if error == "ClaimWorkItem lease fence overflow"
        ));
    }

    #[test]
    fn expired_reclaim_and_retirement_advance_the_fence() {
        for attempts in [1, 3] {
            let mut props = lease_props(4, 9);
            props.insert("attempt".into(), attempts.into());
            assert_eq!(
                claim_reclaim_expired_lease(&mut props, "work-1", "running", 2.0),
                Ok(attempts == 3)
            );
            assert_eq!(props["lease_epoch"], 10);
            assert_eq!(props["fencing_token"], 10);
            assert_eq!(
                props["status"],
                if attempts == 3 {
                    "dead_letter"
                } else {
                    "ready"
                }
            );
            assert!(props["lease_owner"].is_null());
        }
    }
}
