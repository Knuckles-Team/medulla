//! WorkItem lease.rs transitions.

use super::*;

pub struct RenewWorkItemLeaseInput<'args, 'table, 'crypto> {
    pub fence: WorkItemFenceKey<'args>,
    pub now_ms: u64,
    pub lease_ms: u64,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub transitions:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static [u8]>,
    pub crypto: DurableCrypto<'crypto>,
}

pub fn apply_renew_work_item_lease_row(
    input: RenewWorkItemLeaseInput<'_, '_, '_>,
) -> Result<Option<medulla_protocol_types_result_contract::support_04::ResultPayload>, String> {
    let RenewWorkItemLeaseInput {
        fence:
            WorkItemFenceKey {
                graph,
                tenant,
                work_item_id,
                worker_id,
                lease_epoch,
                fencing_token,
            },
        now_ms,
        lease_ms,
        nodes,
        transitions,
        crypto,
    } = input;
    let decode = |bytes: &[u8]| -> Result<serde_json::Map<String, serde_json::Value>, String> {
        decode_durable(bytes)
    };
    if worker_id.trim().is_empty() || lease_ms == 0 {
        return Err("RenewWorkItemLease requires worker_id and non-zero lease_ms".into());
    }
    let current = nodes
        .get((graph, work_item_id))?
        .map(|value| crypto.unseal(value.value()))
        .transpose()?;
    // Every WorkItem result — including one that changed no row — MUST carry
    // `changed_work_item_ids`. The commit has already advanced the authoritative
    // graph version by the time `commit_work_item` reads this field, so a shape
    // missing it strands the serving projection one version behind and makes the
    // graph permanently read-only (INCIDENT-kg-readonly-2026-07-31).
    let Some(bytes) = current else {
        return lease_renewal_refused(
            medulla_protocol_types_result_contract::result_contract::coordination::LeaseRenewalRefusal::Missing,
        )
        .map(Some);
    };
    let mut props = decode(&bytes)?;
    let valid = property_string(&props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
        == tenant
        && property_string(&props, "lease_owner") == worker_id
        && super::machine::holds_lease_row(&props)
        && property_u64(&props, "lease_epoch") == lease_epoch
        && property_u64(&props, "fencing_token") == fencing_token
        && property_f64(&props, "lease_expires_at") >= now_ms as f64 / 1000.0;
    if !valid {
        return lease_renewal_refused(
            medulla_protocol_types_result_contract::result_contract::coordination::LeaseRenewalRefusal::Fenced,
        )
        .map(Some);
    }
    let now_s = now_ms as f64 / 1000.0;
    // W03 (Leased: the first heartbeat starts the work) or W04 (Running: heartbeat),
    // under the fence validated above.
    let event = if super::machine::stored_status(&props)?
        == medulla_work_types_orchestration::work_item_machine::WorkItemStatus::Leased
    {
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Start
    } else {
        medulla_work_types_orchestration::work_item_machine::WorkItemEvent::Heartbeat
    };
    let facts = medulla_work_types_orchestration::work_item_machine::WorkItemFacts {
        fence_matches: true,
        ..super::machine::row_facts(&props, now_s, true)
    };
    super::machine::fire(&mut props, event, &facts)?;
    props.insert("heartbeat_at".into(), serde_json::Value::from(now_s));
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert(
        "lease_expires_at".into(),
        serde_json::Value::from(now_s + lease_ms as f64 / 1000.0),
    );
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    lease_renewed(
        work_item_id,
        lease_epoch,
        fencing_token,
        now_ms.saturating_add(lease_ms),
        super::cancel::cancel_requested(&props),
    )
    .map(Some)
}

/// A `RenewWorkItemLease` that extended the caller's live lease.
fn lease_renewed(
    work_item_id: &str,
    lease_epoch: u64,
    fencing_token: u64,
    lease_expires_at_ms: u64,
    cancel_requested: bool,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::coordination::RenewWorkItemLease,
    >(
        medulla_protocol_types_result_contract::result_contract::coordination::WorkItemLeaseRenewal {
            renewed: true,
            reason: None,
            work_item_id: Some(work_item_id.to_string()),
            lease_epoch: Some(lease_epoch),
            fencing_token: Some(fencing_token),
            lease_expires_at_ms: Some(lease_expires_at_ms),
            cancel_requested,
            changed_work_item_ids: vec![work_item_id.to_string()],
        },
    )
}

/// A `RenewWorkItemLease` that renewed nothing and changed no row.
fn lease_renewal_refused(
    reason: medulla_protocol_types_result_contract::result_contract::coordination::LeaseRenewalRefusal,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::coordination::RenewWorkItemLease,
    >(
        medulla_protocol_types_result_contract::result_contract::coordination::WorkItemLeaseRenewal {
            renewed: false,
            reason: Some(reason),
            work_item_id: None,
            lease_epoch: None,
            fencing_token: None,
            lease_expires_at_ms: None,
            cancel_requested: false,
            changed_work_item_ids: Vec::new(),
        },
    )
}

/// A WorkItem transition that changed no row.
pub fn unchanged_transition<Outcome>(
    outcome: Outcome,
    work_item_id: Option<&str>,
) -> medulla_protocol_types_result_contract::result_contract::coordination::WorkItemTransition<
    Outcome,
> {
    medulla_protocol_types_result_contract::result_contract::coordination::WorkItemTransition {
        outcome,
        work_item_id: work_item_id.map(str::to_string),
        lease_epoch: None,
        fencing_token: None,
        changed_work_item_ids: Vec::new(),
    }
}

pub fn commit_transition_result(
    transition: medulla_protocol_types_result_contract::result_contract::coordination::WorkItemTransition<
        medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome,
    >,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::coordination::CommitWorkItemResult,
    >(transition)
}

pub fn cancel_transition_result(
    transition: medulla_protocol_types_result_contract::result_contract::coordination::WorkItemTransition<
        medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCancelOutcome,
    >,
) -> Result<medulla_protocol_types_result_contract::support_04::ResultPayload, String> {
    medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
        medulla_protocol_types_result_contract::result_contract::coordination::CancelWorkItem,
    >(transition)
}

/// The declared status of an applied commit.
pub fn declared_commit_status(
    status: &str,
) -> Result<
    medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome,
    String,
> {
    match status {
        "succeeded" => {
            Ok(medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome::Succeeded)
        }
        "failed" => Ok(medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome::Failed),
        "cancelled" => {
            Ok(medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome::Cancelled)
        }
        "dead_letter" => {
            Ok(medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome::DeadLetter)
        }
        "retry_scheduled" => {
            Ok(medulla_protocol_types_result_contract::result_contract::coordination::WorkItemCommitOutcome::RetryScheduled)
        }
        other => Err(format!(
            "CommitWorkItemResult produced an undeclared status '{other}'"
        )),
    }
}

/// Shape validation for a `CasWorkItemMetadata` request, in the original order:
/// exactly one settable field, a non-empty expected status set, and non-blank
/// tenant/work-item identifiers.
pub fn validate_cas_work_item_metadata_request(
    request: &medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequest,
) -> Result<(), String> {
    let field_pairs_set = [
        request.set_checkpoint_id.is_some(),
        request.set_metadata_msgpack.is_some(),
        request.set_prio_bucket.is_some(),
    ]
    .into_iter()
    .filter(|set| *set)
    .count();
    if field_pairs_set != 1 {
        return Err(
            "CasWorkItemMetadata requires exactly one of set_checkpoint_id / \
             set_metadata_msgpack / set_prio_bucket"
                .to_string(),
        );
    }
    if request.expected_status.is_empty() {
        return Err("CasWorkItemMetadata requires a non-empty expected_status".into());
    }
    if request.tenant_ref.trim().is_empty() || request.work_item_id.trim().is_empty() {
        return Err("CasWorkItemMetadata requires tenant_ref and work_item_id".into());
    }
    Ok(())
}

/// The status / tenant / lease-fence preconditions of a metadata CAS.  All three
/// are evaluated (as before) and the conjunction decides; a `false` here is a
/// `Conflict` outcome, not an error.
pub fn cas_work_item_metadata_preconditions_ok(
    request: &medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequest,
    props: &serde_json::Map<String, serde_json::Value>,
    authoritative_now_ms: u64,
) -> bool {
    let tenant = &request.tenant_ref;
    let status_ok = request
        .expected_status
        .iter()
        .any(|status| status == property_string(props, "status"));
    let tenant_ok = is_tenant_work_item(props, tenant);
    let lease_ok = match &request.expected_lease {
        Some(fence) => {
            property_string(props, "lease_owner") == fence.worker_ref
                && property_u64(props, "lease_epoch") == fence.lease_epoch
                && property_u64(props, "fencing_token") == fence.fencing_token
                && property_f64(props, "lease_expires_at") > authoritative_now_ms as f64 / 1000.0
        }
        None => true,
    };
    status_ok && tenant_ok && lease_ok
}

fn is_tenant_work_item(props: &serde_json::Map<String, serde_json::Value>, tenant: &str) -> bool {
    property_string(props, "node_type") == "WorkItem"
        && property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == tenant
}

/// Apply the one settable field of a metadata CAS to `props`, after checking its
/// own expected pre-image.  Returns `Ok(false)` when that pre-image does not
/// match -- the caller turns that into a `Conflict` outcome, exactly as the
/// inline branches did.  `props` is only mutated on the matching path.
pub fn apply_cas_work_item_metadata_field(
    request: &medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequest,
    props: &mut serde_json::Map<String, serde_json::Value>,
) -> Result<bool, String> {
    if let Some(set_checkpoint_id) = &request.set_checkpoint_id {
        let current_checkpoint_id = props
            .get("checkpoint_id")
            .and_then(serde_json::Value::as_str)
            .map(str::to_string);
        if current_checkpoint_id != request.expected_checkpoint_id {
            return Ok(false);
        }
        props.insert(
            "checkpoint_id".into(),
            serde_json::Value::String(set_checkpoint_id.clone()),
        );
    } else if let Some(set_metadata_bytes) = &request.set_metadata_msgpack {
        let current_metadata = props
            .get("metadata")
            .cloned()
            .unwrap_or(serde_json::Value::Object(Default::default()));
        let expected_metadata = match &request.expected_metadata_msgpack {
            Some(bytes) => decode_durable::<serde_json::Value>(bytes)
                .map_err(|_| "invalid expected_metadata_msgpack".to_string())?,
            None => serde_json::Value::Object(Default::default()),
        };
        if current_metadata != expected_metadata {
            return Ok(false);
        }
        let set_metadata = decode_durable::<serde_json::Value>(set_metadata_bytes)
            .map_err(|_| "invalid set_metadata_msgpack".to_string())?;
        props.insert("metadata".into(), set_metadata);
    } else if let Some(set_prio_bucket) = request.set_prio_bucket {
        let expected_prio_bucket = request.expected_prio_bucket.unwrap_or(0);
        let current_prio_bucket = props
            .get("prio_bucket")
            .and_then(serde_json::Value::as_i64)
            .unwrap_or(0);
        if current_prio_bucket != expected_prio_bucket {
            return Ok(false);
        }
        props.insert(
            "prio_bucket".into(),
            serde_json::Value::from(set_prio_bucket),
        );
    }
    Ok(true)
}

pub fn apply_cas_work_item_metadata_row(
    graph: &str,
    request: &medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataRequest,
    authoritative_now_ms: u64,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_protocol_types_result_contract::support_04::ResultPayload>, String> {
    use medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataOutcome;
    use medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataResult;
    use medulla_result_types::epistemic_operations_ext::CasWorkItemMetadataResultSchemaVersion;

    let work_item_id = &request.work_item_id;
    let now_ms = request.now_ms;

    validate_cas_work_item_metadata_request(request)?;

    let respond = |outcome: CasWorkItemMetadataOutcome, changed: Vec<String>| {
        Ok(Some(medulla_protocol_types_result_contract::support_04::ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::coordination::CasWorkItemMetadata,
        >(CasWorkItemMetadataResult {
            schema_version: CasWorkItemMetadataResultSchemaVersion::V1,
            outcome,
            work_item_id: work_item_id.clone(),
            changed_work_item_ids: changed,
        })?))
    };

    let current = nodes
        .get((graph, work_item_id.as_str()))?
        .map(|value| crypto.unseal(value.value()))
        .transpose()?;
    let Some(bytes) = current else {
        return respond(CasWorkItemMetadataOutcome::NotFound, vec![]);
    };
    let mut props: serde_json::Map<String, serde_json::Value> = decode_durable(&bytes)?;

    if !cas_work_item_metadata_preconditions_ok(request, &props, authoritative_now_ms) {
        return respond(CasWorkItemMetadataOutcome::Conflict, vec![]);
    }

    if !apply_cas_work_item_metadata_field(request, &mut props)? {
        return respond(CasWorkItemMetadataOutcome::Conflict, vec![]);
    }

    let now_s = now_ms as f64 / 1000.0;
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    respond(
        CasWorkItemMetadataOutcome::Applied,
        vec![work_item_id.clone()],
    )
}

#[cfg(test)]
mod tests;
