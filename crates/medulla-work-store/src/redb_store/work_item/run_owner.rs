//! Immutable run ownership is admitted with the new WorkItem row.

use super::*;

use medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST as ADMISSION_REQUEST;

/// The start of the id of every WorkItem that was admitted as a run.
pub const RUN_ID_PREFIX: &str = medulla_store::redb_store::open_items::ITEM_ID_PREFIX;

pub fn work_item_id(graph: &str, tenant: &str, run_id: &str) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    if run_id.trim().is_empty() || run_id.len() > 512 {
        return Err("run admission requires a bounded nonempty run_id".into());
    }
    let mut digest = Sha256::new();
    for field in ["run-admission", graph, tenant, run_id] {
        digest.update((field.len() as u64).to_be_bytes());
        digest.update(field.as_bytes());
    }
    Ok(format!("{RUN_ID_PREFIX}{}", hex::encode(digest.finalize())))
}

pub fn admit_owner(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    actor: Option<&str>,
) -> Result<Option<serde_json::Value>, String> {
    let Some(run_id) = request.run_id.as_deref() else {
        return Ok(None);
    };
    if request.work_item_id.is_some() {
        return Err("run admission cannot attach a caller-selected WorkItem".into());
    }
    let work_item_id = work_item_id(graph, &request.context.tenant_id, run_id)?;
    let actor = actor
        .filter(|actor| !actor.is_empty())
        .ok_or("ACCESS_DENIED: run admission requires verified caller attribution")?;
    Ok(Some(
        serde_json::json!({"graph": graph, medulla_types::tenant_identity::NODE_TENANT_PROPERTY: request.context.tenant_id,
        "run_id": run_id, "work_item_id": work_item_id, "principal": actor}),
    ))
}

pub fn binding_matches(
    row: &serde_json::Map<String, serde_json::Value>,
    graph: &str,
    tenant: &str,
    run_id: &str,
    id: &str,
    actor: &str,
) -> bool {
    row.get("run_owner_binding")
        == Some(&serde_json::json!({
            "graph": graph, medulla_types::tenant_identity::NODE_TENANT_PROPERTY: tenant, "run_id": run_id, "work_item_id": id, "principal": actor
        }))
        && property_string(row, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) == tenant
        && !actor.is_empty()
}

pub fn owned(
    row: &serde_json::Map<String, serde_json::Value>,
    graph: &str,
    tenant: &str,
    run_id: &str,
    id: &str,
    actor: &str,
) -> bool {
    binding_matches(row, graph, tenant, run_id, id, actor)
        && property_string(row, "node_type") == "WorkItem"
}

/// Who writes the state of a run: its plan and its checkpoints (MEDULLA-IDENTITY-R760.41).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunPublisher {
    /// The submitter of the run itself.
    Submitter,
    /// The process that claimed the run for its submitter.
    For {
        submitter: String,
        /// The delegation the run was admitted under.
        delegation_id: Option<String>,
    },
}

/// The caller of a publication: the principal, and the persistence id a claim keeps.
#[derive(Clone)]
pub struct PublishingCaller {
    pub principal: String,
    pub claimant: String,
}

/// The submitter whose run `actor` writes for: itself, or the one its claim named. The lease is
/// judged apart from this.
pub(super) fn owner_written_for(
    row: &serde_json::Map<String, serde_json::Value>,
    actor: &str,
) -> Option<String> {
    let owner = row.get("run_owner_binding")?.get("principal")?.as_str()?;
    (owner == actor || lease_holder::works_for_submitter(row, actor)).then(|| owner.to_owned())
}

/// What `caller` is to the run of `row`, `None` when it writes nothing of it.
pub(super) fn publisher(
    row: &serde_json::Map<String, serde_json::Value>,
    (graph, tenant, run_id, id): (&str, &str, &str, &str),
    caller: &PublishingCaller,
) -> Option<RunPublisher> {
    let owned_by = |owner: &str| binding_matches(row, graph, tenant, run_id, id, owner);
    if owned_by(&caller.principal) {
        return Some(RunPublisher::Submitter);
    }
    let owner = owner_written_for(row, &caller.claimant).filter(|owner| owned_by(owner))?;
    if owner == caller.claimant {
        return Some(RunPublisher::Submitter);
    }
    let submitter = medulla_work_types_orchestration::work_item_read::submitter_of_row(row)?;
    let delegation_id = row
        .get(ADMISSION_REQUEST)
        .and_then(|admission| admission.pointer("/metadata/delegation_id"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Some(RunPublisher::For {
        submitter: submitter.principal,
        delegation_id,
    })
}

/// Historical owner-bound evidence, independent of current execution authority.
pub fn read_admission(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    run_id: &str,
    actor: &str,
    crypto: DurableCrypto<'_>,
) -> Result<Option<medulla_work_types_orchestration::work_item_read::RunWorkItemView>, String> {
    use medulla_work_types_orchestration::native_control::SubmitWorkItemRequest;
    use medulla_work_types_orchestration::{
        work_item_read::validate_work_item_get, work_item_read::RunWorkItemView,
        work_item_read::WorkItemView,
    };
    validate_work_item_get(tenant, run_id)?;
    let id = work_item_id(graph, tenant, run_id)?;
    let handle = shard.graph(graph)?;
    let snapshot = shard.read(&handle)?;
    let nodes = snapshot.scoped_owner_table(NODES)?;
    let row = nodes
        .get((graph, id.as_str()))?
        .map(|value| {
            crypto.unseal(value.value()).and_then(|bytes| {
                decode_durable::<serde_json::Map<String, serde_json::Value>>(&bytes)
            })
        })
        .transpose()?;
    let Some(row) = row.filter(|row| owned(row, graph, tenant, run_id, &id, actor)) else {
        return Ok(None);
    };
    let unavailable = format!(
        "{}: immutable original submission is unavailable",
        medulla_types_contract::contract::ServerErrorCode::RunAdmissionUnavailable
    );
    let unavailable = unavailable.as_str();
    let admission: SubmitWorkItemRequest =
        serde_json::from_value(row.get(ADMISSION_REQUEST).cloned().ok_or(unavailable)?)
            .map_err(|_| unavailable)?;
    if admission.run_id.as_deref() != Some(run_id)
        || admission.context.tenant_id != tenant
        || sanitize(&admission.context.graph) != graph
        || admission.work_item_id.is_some()
    {
        return Err(unavailable.into());
    }
    let work_item = WorkItemView::from_tenant_row(&id, &row, tenant)?
        .ok_or(unavailable)?
        .disclosed(Default::default());
    let run_completion = completion_from_snapshot(&snapshot, &row, tenant, run_id, &id)?;
    Ok(Some(RunWorkItemView {
        run_completion,
        work_item,
        admission,
    }))
}

/// A completion may only bind the original native admitted run.
pub fn validate_completion_owner(
    row: &serde_json::Map<String, serde_json::Value>,
    graph: &str,
    tenant: &str,
    run: &str,
    id: &str,
) -> Result<(), String> {
    let actor = row
        .get("run_owner_binding")
        .and_then(|v| v.get("principal"))
        .and_then(|v| v.as_str())
        .ok_or("missing immutable run owner")?;
    if !owned(row, graph, tenant, run, id, actor) || work_item_id(graph, tenant, run)? != id {
        return Err("run completion owner mismatch".into());
    }
    let admission: medulla_work_types_orchestration::native_control::SubmitWorkItemRequest =
        serde_json::from_value(
            row.get(ADMISSION_REQUEST)
                .cloned()
                .ok_or("missing run admission")?,
        )
        .map_err(|_| "invalid run admission")?;
    if admission.run_id.as_deref() != Some(run)
        || admission.context.tenant_id != tenant
        || sanitize(&admission.context.graph) != graph
        || admission.work_item_id.is_some()
    {
        return Err("run completion admission mismatch".into());
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub fn project_completion(
    scope: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    tenant: &str,
    run: &str,
    id: &str,
    status: &str,
    batch: &str,
    digest: &str,
    receipt: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
    records: &[medulla_mutation_types::mutation_scope::MutationOutboxRecord],
) -> Result<medulla_work_types_orchestration::run_completion::CommittedRunCompletion, String> {
    use medulla_work_types_orchestration::run_completion::*;
    let mut matching = records
        .iter()
        .filter(|r| r.intent.topic == RUN_COMPLETION_TOPIC);
    let event = matching.next().ok_or("missing committed run completion")?;
    if matching.next().is_some() {
        return Err("run completion ledger/outbox binding mismatch".into());
    }
    validate_completion_event(scope, batch, digest, receipt, event)?;
    let payload: RunCompletionPayload = rmp_serde::from_slice(&event.intent.payload)
        .map_err(|_| "malformed run completion payload")?;
    payload.completion.validate()?;
    validate_completion_payload(&payload, tenant, run, id, status, batch)?;
    let sequence = event
        .commit_sequence
        .filter(|n| *n > 0)
        .ok_or("run completion sequence unavailable")?;
    if event
        .committed_version
        .target()
        .is_some_and(|n| n != sequence)
    {
        return Err("run completion sequence mismatch".into());
    }
    Ok(CommittedRunCompletion {
        payload,
        scope: scope.clone(),
        commit_sequence: sequence,
        ordinal: event.ordinal,
        payload_digest: digest.into(),
    })
}

fn validate_completion_payload(
    payload: &medulla_work_types_orchestration::run_completion::RunCompletionPayload,
    tenant: &str,
    run: &str,
    id: &str,
    status: &str,
    batch: &str,
) -> Result<(), String> {
    if payload.tenant != tenant
        || payload.completion.run_id != run
        || payload.work_item_id != id
        || payload.batch_id != batch
        || payload.outcome != status
        || !matches!(status, "succeeded" | "failed" | "cancelled")
        || (status != "succeeded" && payload.result_ref.is_some())
    {
        return Err("run completion task/status mismatch".into());
    }
    Ok(())
}

fn validate_completion_event(
    scope: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    batch: &str,
    digest: &str,
    receipt: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
    event: &medulla_mutation_types::mutation_scope::MutationOutboxRecord,
) -> Result<(), String> {
    use sha2::{Digest, Sha256};
    if event.schema_version != medulla_mutation_types::mutation_scope::MUTATION_BATCH_VERSION
        || &event.identity != scope
        || event.batch_id != batch
        || event.intent.key != batch
        || hex::encode(Sha256::digest(&event.intent.payload)) != digest
    {
        return Err("run completion ledger/outbox binding mismatch".into());
    }
    validate_completion_ledger(scope, batch, receipt, event)
}

fn validate_completion_ledger(
    scope: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    batch: &str,
    receipt: &medulla_protocol_types::mutation_batch::MutationBatchRecord,
    event: &medulla_mutation_types::mutation_scope::MutationOutboxRecord,
) -> Result<(), String> {
    if receipt.status != medulla_protocol_types::mutation_batch::MutationBatchStatus::Committed
        || &receipt.identity != scope
        || receipt.batch.batch_id != batch
        || receipt.batch.outbox.get(event.ordinal as usize) != Some(&event.intent)
        || receipt.committed_version != event.committed_version
    {
        return Err("run completion ledger/outbox binding mismatch".into());
    }
    Ok(())
}

/// Project a row binding through the same immutable ledger and outbox snapshot.
pub fn completion_from_snapshot(
    snapshot: &medulla_storage::ScopedRead<'_, medulla_storage::GraphShardOwner>,
    row: &serde_json::Map<String, serde_json::Value>,
    tenant: &str,
    run_id: &str,
    id: &str,
) -> Result<Option<medulla_work_types_orchestration::run_completion::CommittedRunCompletion>, String>
{
    Ok(
        match (
            row.get(medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH),
            row.get(medulla_work_types_orchestration::run_completion::RUN_COMPLETION_DIGEST),
        ) {
            (None, None) => None,
            (Some(batch), Some(digest)) => {
                let batch = batch.as_str().ok_or("invalid run completion batch")?;
                let digest = digest.as_str().ok_or("invalid run completion digest")?;
                let receipt = medulla_transaction::read_ledger(snapshot, batch)?
                    .ok_or("missing run completion receipt")?;
                let records = medulla_transaction::read_outbox(snapshot, batch)?;
                Some(project_completion(
                    snapshot.scope(),
                    tenant,
                    run_id,
                    id,
                    property_string(row, "status"),
                    batch,
                    digest,
                    &receipt,
                    &records,
                )?)
            }
            _ => return Err("incomplete run completion binding".into()),
        },
    )
}
