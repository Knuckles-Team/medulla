//! WorkItem cancel.rs transitions.

use super::*;

pub struct CancelWorkItemInput<'args, 'table, 'crypto> {
    pub graph: &'args str,
    pub tenant: &'args String,
    pub work_item_id: &'args str,
    pub reason_ref: &'args Option<String>,
    /// Who cancels; `None` only for an entry logged before the engine recorded it.
    pub canceller: Option<&'args medulla_result_types::epistemic_operations::WorkItemActor>,
    pub now_ms: u64,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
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
    pub crypto: DurableCrypto<'crypto>,
}

fn cancel_status_refusal(
    props: &serde_json::Map<String, serde_json::Value>,
    now_s: f64,
) -> Option<medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome> {
    if medulla_work_item_records::redb_store::work_item::machine::is_terminal_row(props) {
        return Some(
            medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::Noop,
        );
    }
    if medulla_work_item_records::redb_store::work_item::machine::holds_lease_row(props)
        && property_f64(props, "lease_expires_at") >= now_s
    {
        return Some(
            medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::InFlight,
        );
    }
    // Every known live state is cancellable; only an unknown stored text is not.
    if medulla_work_item_records::redb_store::work_item::machine::stored_status(props).is_err() {
        return Some(
            medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::NotCancellable,
        );
    }
    None
}

/// The row property an in-flight cancel stamps (MEDULLA-DURABLE-KERNEL-R750.751).
pub const CANCEL_REQUESTED_AT_MS: &str = "cancel_requested_at_ms";

/// Whether a cancel reached this item while its lease was live.
pub fn cancel_requested(props: &serde_json::Map<String, serde_json::Value>) -> bool {
    props
        .get(CANCEL_REQUESTED_AT_MS)
        .is_some_and(|value| !value.is_null())
}

/// Stamp the cancel request on a live-leased item; the first stamp wins.
/// Returns whether the row changed.
fn stamp_cancel_request(
    props: &mut serde_json::Map<String, serde_json::Value>,
    now_ms: u64,
) -> Result<bool, String> {
    if cancel_requested(props) {
        return Ok(false);
    }
    // W19/W20: RequestCancel keeps the live lease and its state; it stamps only.
    let facts = medulla_work_item_records::redb_store::work_item::machine::row_facts(
        props,
        now_ms as f64 / 1000.0,
        true,
    );
    medulla_work_item_records::redb_store::work_item::machine::fire(
        props,
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::RequestCancel,
        &facts,
    )?;
    props.insert(
        CANCEL_REQUESTED_AT_MS.into(),
        serde_json::Value::from(now_ms),
    );
    props.insert(
        "updated_at".into(),
        serde_json::Value::from(now_ms as f64 / 1000.0),
    );
    Ok(true)
}

/// Retire an expired lease whose cancel was requested: `cancelled`, never
/// back to `ready`. The cancel grace was the remaining lease time.
pub fn retire_cancel_requested_lease(
    props: &mut serde_json::Map<String, serde_json::Value>,
    reason_ref: &Option<String>,
    now_s: f64,
) -> Result<(), String> {
    apply_cancelled_work_item_props(props, reason_ref, now_s).map(|_| ())
}

fn release_work_item_lease(
    props: &mut serde_json::Map<String, serde_json::Value>,
    next_epoch: u64,
    next_fencing_token: u64,
) {
    props.insert("lease_owner".into(), serde_json::Value::Null);
    props.insert("lease_expires_at".into(), serde_json::Value::Null);
    props.insert("lease_epoch".into(), serde_json::Value::from(next_epoch));
    props.insert(
        "fencing_token".into(),
        serde_json::Value::from(next_fencing_token),
    );
}

fn apply_cancelled_work_item_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    reason_ref: &Option<String>,
    now_s: f64,
) -> Result<(u64, u64), String> {
    let lease_owner = property_string(props, "lease_owner");
    let last_lease_owner = if lease_owner.is_empty() {
        property_string(props, "last_lease_owner")
    } else {
        lease_owner
    }
    .to_string();
    let next_epoch = property_u64(props, "lease_epoch")
        .checked_add(1)
        .ok_or_else(|| "CancelWorkItem lease epoch overflow".to_string())?;
    let next_fencing_token = property_u64(props, "fencing_token")
        .checked_add(1)
        .ok_or_else(|| "CancelWorkItem fencing token overflow".to_string())?;
    // W15/W16, or W17/W18: every caller has established that no lease is live.
    let facts =
        medulla_work_item_records::redb_store::work_item::machine::row_facts(props, now_s, false);
    medulla_work_item_records::redb_store::work_item::machine::fire(
        props,
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Cancel,
        &facts,
    )?;
    props.insert("completed_at".into(), serde_json::Value::from(now_s));
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert(
        "last_lease_owner".into(),
        serde_json::Value::String(last_lease_owner),
    );
    release_work_item_lease(props, next_epoch, next_fencing_token);
    props.insert(
        "cancel_reason_ref".into(),
        reason_ref
            .clone()
            .map(serde_json::Value::String)
            .unwrap_or(serde_json::Value::Null),
    );
    Ok((next_epoch, next_fencing_token))
}

pub fn apply_cancel_work_item_row(
    input: CancelWorkItemInput<'_, '_, '_>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    let CancelWorkItemInput {
        graph,
        tenant,
        work_item_id,
        reason_ref,
        canceller,
        now_ms,
        nodes,
        transitions,
        holds,
        work_item_index,
        counters,
        pressure_index,
        policies,
        crypto,
    } = input;
    let Some(mut props) = super::control_lease::load_row(nodes, graph, work_item_id, crypto)?
    else {
        return cancel_transition_result(unchanged_transition(
            medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::Missing,
            None,
        ))
        .map(Some);
    };
    let pre_props = props.clone();
    // MEDULLA-IDENTITY-R763.5: an item the caller may not cancel answers as an absent one.
    let submitter = medulla_work_types_orchestration::work_item_read::submitter_of_row(&props);
    if property_string(&props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) != tenant
        || canceller.is_some_and(|actor| !actor.may_act_on(submitter.as_ref()))
    {
        return cancel_transition_result(unchanged_transition(
            medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::Missing,
            None,
        ))
        .map(Some);
    }
    let now_s = now_ms as f64 / 1000.0;
    if let Some(status) = cancel_status_refusal(&props, now_s) {
        if status
            == medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::InFlight
            && stamp_cancel_request(&mut props, now_ms)?
        {
            write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
            return cancel_transition_result(
                medulla_protocol_contracts::result_contract::coordination::WorkItemTransition {
                    outcome: status,
                    work_item_id: Some(work_item_id.to_string()),
                    lease_epoch: None,
                    fencing_token: None,
                    changed_work_item_ids: vec![work_item_id.to_string()],
                },
            )
            .map(Some);
        }
        return cancel_transition_result(unchanged_transition(status, Some(work_item_id)))
            .map(Some);
    }
    let (next_epoch, next_fencing_token) =
        apply_cancelled_work_item_props(&mut props, reason_ref, now_s)?;
    development_lane::transition_work_item_terminal_hold(
        graph,
        &pre_props,
        work_item_id,
        "cancelled",
        true,
        property_u64(&props, "attempt"),
        property_u64(&props, "lease_epoch"),
        property_u64(&props, "fencing_token"),
        property_string(&props, "work_item_fence"),
        holds,
        work_item_index,
        counters,
        pressure_index,
        policies,
        crypto,
    )?;
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    cancel_transition_result(
        medulla_protocol_contracts::result_contract::coordination::WorkItemTransition {
            outcome: medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::Cancelled,
            work_item_id: Some(work_item_id.to_string()),
            lease_epoch: Some(next_epoch),
            fencing_token: Some(next_fencing_token),
            changed_work_item_ids: vec![work_item_id.to_string()],
        },
    )
    .map(Some)
}

pub struct DeferWorkItemInput<'args, 'table, 'crypto> {
    pub fence: WorkItemFenceKey<'args>,
    pub next_retry_at_ms: u64,
    pub reason_ref: &'args Option<String>,
    pub now_ms: u64,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub transitions:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static [u8]>,
    pub crypto: DurableCrypto<'crypto>,
}

fn defer_lease_is_valid(
    props: &serde_json::Map<String, serde_json::Value>,
    tenant: &String,
    worker_id: &String,
    lease_epoch: u64,
    fencing_token: u64,
    now_s: f64,
) -> bool {
    property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == tenant
        && property_string(props, "lease_owner") == worker_id
        && medulla_work_item_records::redb_store::work_item::machine::holds_lease_row(props)
        && property_u64(props, "lease_epoch") == lease_epoch
        && property_u64(props, "fencing_token") == fencing_token
        && property_f64(props, "lease_expires_at") >= now_s
}

fn apply_deferred_work_item_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    reason_ref: &Option<String>,
    next_retry_at_ms: u64,
    now_s: f64,
) -> Result<(u64, u64, u64, u64), String> {
    // Advance both fences independently and refuse exhaustion before changing
    // any property. Saturation could let a stale lease reuse its old fence.
    let next_epoch = property_u64(props, "lease_epoch")
        .checked_add(1)
        .ok_or_else(|| "DeferWorkItem lease epoch overflow".to_string())?;
    let next_fencing_token = property_u64(props, "fencing_token")
        .checked_add(1)
        .ok_or_else(|| "DeferWorkItem fencing token overflow".to_string())?;
    let attempts = property_u64(props, "attempt").saturating_sub(1);
    let defer_count = property_u64(props, "defer_count").saturating_add(1);
    // W21/W22 under the fence and live lease the caller validated.
    let facts = medulla_work_types_orchestration::work_item_machine::WorkItemFacts {
        fence_matches: true,
        ..medulla_work_item_records::redb_store::work_item::machine::row_facts(props, now_s, true)
    };
    medulla_work_item_records::redb_store::work_item::machine::fire(
        props,
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Defer,
        &facts,
    )?;
    props.insert(
        "next_retry_at".into(),
        serde_json::Value::from(next_retry_at_ms as f64 / 1000.0),
    );
    props.insert("attempt".into(), serde_json::Value::from(attempts));
    props.insert("defer_count".into(), serde_json::Value::from(defer_count));
    release_work_item_lease(props, next_epoch, next_fencing_token);
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert(
        "defer_reason_ref".into(),
        reason_ref
            .clone()
            .map(serde_json::Value::String)
            .unwrap_or(serde_json::Value::Null),
    );
    Ok((next_epoch, next_fencing_token, attempts, defer_count))
}

pub fn apply_defer_work_item_row(
    input: DeferWorkItemInput<'_, '_, '_>,
) -> Result<Option<medulla_protocol_contracts::support_04::ResultPayload>, String> {
    let DeferWorkItemInput {
        fence:
            WorkItemFenceKey {
                graph,
                tenant,
                work_item_id,
                worker_id,
                lease_epoch,
                fencing_token,
            },
        next_retry_at_ms,
        reason_ref,
        now_ms,
        nodes,
        transitions,
        crypto,
    } = input;
    if next_retry_at_ms < now_ms {
        return Err("DeferWorkItem next_retry_at_ms must not precede now_ms".into());
    }
    let Some(mut props) = super::control_lease::load_row(nodes, graph, work_item_id, crypto)?
    else {
        return deferral_result(deferral_refused(
            medulla_protocol_contracts::result_contract::coordination::WorkItemDeferStatus::Missing,
            None,
        ))
        .map(Some);
    };
    let now_s = now_ms as f64 / 1000.0;
    if !defer_lease_is_valid(&props, tenant, worker_id, lease_epoch, fencing_token, now_s) {
        return deferral_result(deferral_refused(
            medulla_protocol_contracts::result_contract::coordination::WorkItemDeferStatus::Fenced,
            Some(work_item_id),
        ))
        .map(Some);
    }
    let (next_epoch, next_fencing_token, attempts, defer_count) =
        apply_deferred_work_item_props(&mut props, reason_ref, next_retry_at_ms, now_s)?;
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    deferral_result(
        medulla_protocol_contracts::result_contract::coordination::WorkItemDeferral {
            status: medulla_protocol_contracts::result_contract::coordination::WorkItemDeferStatus::Deferred,
            work_item_id: Some(work_item_id.to_string()),
            lease_epoch: Some(next_epoch),
            fencing_token: Some(next_fencing_token),
            next_retry_at_ms: Some(next_retry_at_ms),
            attempt: Some(attempts),
            defer_count: Some(defer_count),
            changed_work_item_ids: vec![work_item_id.to_string()],
        },
    )
    .map(Some)
}

/// A `DeferWorkItem` that changed no row.
fn deferral_refused(
    status: medulla_protocol_contracts::result_contract::coordination::WorkItemDeferStatus,
    work_item_id: Option<&str>,
) -> medulla_protocol_contracts::result_contract::coordination::WorkItemDeferral {
    medulla_protocol_contracts::result_contract::coordination::WorkItemDeferral {
        status,
        work_item_id: work_item_id.map(str::to_string),
        lease_epoch: None,
        fencing_token: None,
        next_retry_at_ms: None,
        attempt: None,
        defer_count: None,
        changed_work_item_ids: Vec::new(),
    }
}

fn deferral_result(
    deferral: medulla_protocol_contracts::result_contract::coordination::WorkItemDeferral,
) -> Result<medulla_protocol_contracts::support_04::ResultPayload, String> {
    medulla_protocol_contracts::support_04::ResultPayload::of::<
        medulla_protocol_contracts::result_contract::coordination::DeferWorkItem,
    >(deferral)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn leased_props(epoch: u64, fence: u64) -> serde_json::Map<String, serde_json::Value> {
        serde_json::json!({
            "status": "leased", "lease_epoch": epoch, "fencing_token": fence,
            "lease_owner": "worker", "lease_expires_at": 20.0,
            "attempt": 2, "defer_count": 3
        })
        .as_object()
        .unwrap()
        .clone()
    }

    #[test]
    fn deferral_advances_distinct_fences_without_consuming_an_attempt() {
        let mut props = leased_props(7, 11);
        let result = apply_deferred_work_item_props(&mut props, &None, 30_000, 10.0).unwrap();
        assert_eq!(result, (8, 12, 1, 4));
        assert_eq!(props["lease_epoch"], 8);
        assert_eq!(props["fencing_token"], 12);
        assert_eq!(props["status"], "ready");
        assert_eq!(props["next_retry_at"], 30.0);
        assert_eq!(props["attempt"], 1);
        assert!(props["lease_owner"].is_null());
        assert!(props["lease_expires_at"].is_null());
    }

    fn assert_deferral_refuses_exhaustion(epoch: u64, fence: u64, expected_error: &str) {
        let mut props = leased_props(epoch, fence);
        let before = props.clone();
        let error = apply_deferred_work_item_props(&mut props, &None, 30_000, 10.0).unwrap_err();
        assert_eq!(error, expected_error);
        assert_eq!(props, before);
    }

    #[test]
    fn deferral_refuses_exhausted_epoch_without_mutating_properties() {
        assert_deferral_refuses_exhaustion(u64::MAX, 11, "DeferWorkItem lease epoch overflow");
    }

    #[test]
    fn deferral_refuses_exhausted_fencing_token_without_mutating_properties() {
        assert_deferral_refuses_exhaustion(7, u64::MAX, "DeferWorkItem fencing token overflow");
    }

    #[test]
    fn cancellation_releases_lease_and_preserves_distinct_fences_and_owner() {
        let mut props = leased_props(7, 11);
        let result = apply_cancelled_work_item_props(&mut props, &None, 10.0).unwrap();
        assert_eq!(result, (8, 12));
        assert_eq!(props["lease_epoch"], 8);
        assert_eq!(props["fencing_token"], 12);
        assert_eq!(props["last_lease_owner"], "worker");
        assert_eq!(props["status"], "cancelled");
        assert!(props["lease_owner"].is_null());
        assert!(props["lease_expires_at"].is_null());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R750.751
    #[test]
    fn in_flight_cancel_stamps_request_and_renew_reports_it() {
        let mut props = leased_props(2, 2);
        props.insert("status".into(), "running".into());
        props.insert("lease_expires_at".into(), 100.0.into());
        assert_eq!(
            cancel_status_refusal(&props, 50.0),
            Some(medulla_protocol_contracts::result_contract::coordination::WorkItemCancelOutcome::InFlight)
        );
        assert!(!cancel_requested(&props));
        assert!(stamp_cancel_request(&mut props, 50_000).unwrap());
        assert!(cancel_requested(&props));
        assert_eq!(property_u64(&props, CANCEL_REQUESTED_AT_MS), 50_000);
        assert!(
            !stamp_cancel_request(&mut props, 60_000).unwrap(),
            "first stamp wins"
        );
        assert_eq!(property_u64(&props, CANCEL_REQUESTED_AT_MS), 50_000);

        // Lease expires before the worker commits: retired cancelled, never ready.
        let retired =
            claim_reclaim_expired_lease(&mut props, "wi", "running", 200.0).expect("retires");
        assert!(retired);
        assert_eq!(property_string(&props, "status"), "cancelled");
    }
}
