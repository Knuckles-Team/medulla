//! WorkItem submit.rs transitions.

use super::*;

/// The kind must be in the closed `WorkItemKind` registry; any other kind
/// refuses with `WORK_ITEM_KIND_UNKNOWN` before any row is written
/// (MEDULLA-UNIFIED-DATA-PLANE-R766).
pub fn check_work_item_kind(
    kind: &str,
) -> Result<medulla_work_types::work_item_kind::WorkItemKind, String> {
    medulla_work_types::work_item_kind::WorkItemKind::from_wire(kind).ok_or_else(|| {
        format!(
            "{}: work item kind '{}' is not in the registry",
            medulla_types_contract::contract::ServerErrorCode::WorkItemKindUnknown,
            kind.chars().take(64).collect::<String>()
        )
    })
}

pub fn validate_submit_work_item_identity(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    use medulla_work_types_orchestration::{
        native_control::NativeControlSchemaVersion, native_control::MAX_SUBMIT_REF_BYTES,
    };
    if request.schema_version != NativeControlSchemaVersion::V1 {
        return Err("INVALID_ARGUMENT: SubmitWorkItem schema_version must be 1".to_string());
    }
    let context_tenant = request.context.tenant_id.as_str();
    let context_graph = request.context.graph.as_str();
    if context_tenant.trim().is_empty() || sanitize(context_graph) != graph {
        return Err("INVALID_ARGUMENT: SubmitWorkItem context graph/tenant is invalid".to_string());
    }
    for (field, value) in [
        ("idempotency_key", request.idempotency_key.as_str()),
        ("command_digest", request.command_digest.as_str()),
        ("kind", request.kind.as_str()),
        ("policy_digest", request.policy_digest.as_str()),
        ("catalog_digest", request.catalog_digest.as_str()),
        ("model_digest", request.model_digest.as_str()),
    ] {
        if value.trim().is_empty() || value.len() > MAX_SUBMIT_REF_BYTES {
            return Err(format!(
                "INVALID_ARGUMENT: SubmitWorkItem {field} is outside native bounds"
            ));
        }
    }
    check_work_item_kind(request.kind.as_str())?;
    Ok(())
}

pub fn validate_submit_work_item_refs(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    use medulla_work_types_orchestration::{
        native_control::MAX_SUBMIT_DEPENDENCIES, native_control::MAX_SUBMIT_REF_BYTES,
    };
    if request.command_digest.len() != 64
        || !request
            .command_digest
            .bytes()
            .all(|byte| byte.is_ascii_hexdigit())
    {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem command_digest must be a SHA-256 hex value"
                .to_string(),
        );
    }
    if request.input_ref.len() > MAX_SUBMIT_REF_BYTES {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem input_ref exceeds native payload bound".to_string(),
        );
    }
    if request.depends_on.len() > MAX_SUBMIT_DEPENDENCIES {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem dependency count exceeds native bound".to_string(),
        );
    }
    Ok(())
}

pub fn validate_submit_work_item_identity_and_refs(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    validate_submit_work_item_identity(graph, request)?;
    validate_submit_work_item_refs(request)?;
    Ok(())
}

pub fn resolve_submit_work_item_max_inflight(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<u64, String> {
    let max_inflight = if request.max_tenant_in_flight == 0 {
        4096
    } else {
        request.max_tenant_in_flight
    };
    if !(1..=4096).contains(&max_inflight)
        || request.max_attempts == 0
        || request.max_attempts > 4096
        || !(-1024..=1024).contains(&request.priority)
    {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem admission/max_attempts/priority is outside native bounds".to_string(),
        );
    }
    if request
        .deadline_unix
        .is_some_and(|deadline| !deadline.is_finite() || deadline < 0.0)
    {
        return Err("INVALID_ARGUMENT: SubmitWorkItem deadline_unix is invalid".to_string());
    }
    Ok(max_inflight)
}

pub fn validate_submit_work_item_provenance_and_metadata(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    use medulla_work_types_orchestration::{
        native_control::MAX_SUBMIT_METADATA_BYTES, native_control::MAX_SUBMIT_PROVENANCE_REFS,
        native_control::MAX_SUBMIT_REF_BYTES,
    };
    if request.provenance_refs.len() > MAX_SUBMIT_PROVENANCE_REFS
        || request
            .provenance_refs
            .iter()
            .any(|reference| reference.trim().is_empty() || reference.len() > MAX_SUBMIT_REF_BYTES)
    {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem provenance_refs exceed native bounds".to_string(),
        );
    }
    let metadata_bytes = rmp_serde::to_vec_named(&request.metadata).map_err(|e| e.to_string())?;
    if metadata_bytes.len() > MAX_SUBMIT_METADATA_BYTES {
        return Err("INVALID_ARGUMENT: SubmitWorkItem metadata exceeds native bound".to_string());
    }
    Ok(())
}

pub fn resolve_submit_work_item_admission_limits(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<u64, String> {
    let max_inflight = resolve_submit_work_item_max_inflight(request)?;
    validate_submit_work_item_provenance_and_metadata(request)?;
    Ok(max_inflight)
}

pub fn check_submit_work_item_dependencies_unique(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<Vec<String>, String> {
    let mut dependencies = request.depends_on.clone();
    dependencies.sort();
    dependencies.dedup();
    if dependencies.len() != request.depends_on.len() {
        return Err("INVALID_ARGUMENT: SubmitWorkItem dependencies must be unique".to_string());
    }
    Ok(dependencies)
}

// Resolve the dependency state in this same write snapshot.  A successful
// parent is already satisfied; every other existing WorkItem remains a
// counted dependency and receives a downstream index entry below.  The
// index is what the existing terminal WorkItem transition uses for atomic
// push-release, so native submit must populate it rather than relying on a
// later graph scan.
pub fn resolve_submit_work_item_dependency_row(
    graph: &str,
    dependency: &str,
    context_tenant: &str,
    actor: Option<&medulla_result_types::epistemic_operations::WorkItemActor>,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<bool, String> {
    if dependency.trim().is_empty() || dependency.len() > 512 {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem dependency id is outside native bounds".to_string(),
        );
    }
    let absent =
        || format!("INVALID_ARGUMENT: SubmitWorkItem dependency '{dependency}' was not found");
    let value = nodes.get((graph, dependency))?.ok_or_else(absent)?;
    let props: serde_json::Map<String, serde_json::Value> =
        decode_durable(&crypto.unseal(value.value())?)?;
    // MEDULLA-IDENTITY-R763.5: somebody else's item answers as an absent one, so its state is
    // not readable through a dependency.
    let submitter = medulla_work_types_orchestration::work_item_read::submitter_of_row(&props);
    if actor.is_some_and(|actor| !actor.may_act_on(submitter.as_ref())) {
        return Err(absent());
    }
    if property_string(&props, "node_type") != "WorkItem" {
        return Err(format!(
            "INVALID_ARGUMENT: SubmitWorkItem dependency '{dependency}' is not a WorkItem"
        ));
    }
    if property_string(&props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
        != context_tenant
    {
        return Err("ACCESS_DENIED: WorkItem dependency tenant mismatch".to_string());
    }
    Ok(property_string(&props, "status") != "succeeded")
}

pub fn resolve_submit_work_item_dependency_rows(
    graph: &str,
    dependencies: &[String],
    context_tenant: &str,
    actor: Option<&medulla_result_types::epistemic_operations::WorkItemActor>,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<Vec<(String, bool)>, String> {
    let mut dependency_rows = Vec::with_capacity(dependencies.len());
    for dependency in dependencies {
        let pending = resolve_submit_work_item_dependency_row(
            graph,
            dependency,
            context_tenant,
            actor,
            nodes,
            crypto,
        )?;
        dependency_rows.push((dependency.clone(), pending));
    }
    Ok(dependency_rows)
}

/// A submit request's resolved admission inputs, in order: the max-inflight
/// bound, the declared dependency ids, and each dependency's `(id, satisfied)` row.
pub type SubmitWorkItemDependencies = (u64, Vec<String>, Vec<(String, bool)>);

pub fn validate_and_resolve_submit_work_item_dependencies(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<SubmitWorkItemDependencies, String> {
    validate_submit_work_item_identity_and_refs(graph, request)?;
    let max_inflight = resolve_submit_work_item_admission_limits(request)?;
    let dependencies = check_submit_work_item_dependencies_unique(request)?;
    let dependency_rows = resolve_submit_work_item_dependency_rows(
        graph,
        &dependencies,
        request.context.tenant_id.as_str(),
        request.submitter.as_deref(),
        nodes,
        crypto,
    )?;
    Ok((max_inflight, dependencies, dependency_rows))
}

/// Whether a row is one of the tenant's in-flight WorkItems. A row whose stored status
/// names no state (such as the retired `completed`) is a typed decode error.
pub fn is_submit_work_item_inflight_row(
    props: &serde_json::Map<String, serde_json::Value>,
    context_tenant: &str,
) -> Result<bool, String> {
    if property_string(props, "node_type") != "WorkItem"
        || property_string(props, medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
            != context_tenant
    {
        return Ok(false);
    }
    Ok(!super::machine::stored_status(props)?.is_terminal())
}

pub fn count_submit_work_item_tenant_inflight(
    graph: &str,
    context_tenant: &str,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<u64, String> {
    permit_scoped_scan(nodes.scope_key(), graph)?;
    let mut inflight = 0u64;
    let mut scanned = 0usize;
    for row in nodes.scope_rows()? {
        let (key, value) = row?;
        scanned += 1;
        if scanned > 50_000 {
            return Err(
                "ADMISSION_BACKPRESSURE: WorkItem quota scan exceeds native bound".to_string(),
            );
        }
        if super::is_media_row(key.value().1) {
            continue;
        }
        let props: serde_json::Map<String, serde_json::Value> =
            decode_durable(&crypto.unseal(value.value())?)?;
        if is_submit_work_item_inflight_row(&props, context_tenant)? {
            inflight = inflight.saturating_add(1);
        }
    }
    Ok(inflight)
}

pub fn resolve_submit_work_item_id(
    graph: &str,
    context_tenant: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
) -> Result<String, String> {
    use sha2::{Digest, Sha256};
    let run_work_item_id = request
        .run_id
        .as_deref()
        .map(|run| super::run_owner::work_item_id(graph, context_tenant, run))
        .transpose()?;
    let work_item_id = run_work_item_id
        .or_else(|| request.work_item_id.clone())
        .unwrap_or_else(|| {
            let mut digest = Sha256::new();
            digest.update(graph.as_bytes());
            digest.update([0]);
            digest.update(context_tenant.as_bytes());
            digest.update([0]);
            digest.update(request.idempotency_key.as_bytes());
            format!("work-item:{}", hex::encode(digest.finalize()))
        });
    if work_item_id.trim().is_empty() || work_item_id.len() > 512 {
        return Err(
            "INVALID_ARGUMENT: SubmitWorkItem work_item_id is outside native bounds".to_string(),
        );
    }
    if nodes.get((graph, work_item_id.as_str()))?.is_some() {
        return Err("IDEMPOTENCY_CONFLICT: work_item_id is already present".to_string());
    }
    Ok(work_item_id)
}

pub fn resolve_submit_work_item_command_sequence(
    graph: &str,
    command_sequences: &mut ScopedOwnerTableMut<'_, &str, u64>,
) -> Result<u64, String> {
    let found_command_sequence = command_sequences.get(graph)?;
    let command_sequence = found_command_sequence
        .map(|v| v.value())
        .unwrap_or(0)
        .checked_add(1)
        .ok_or_else(|| "WorkItem command sequence exhausted".to_string())?;
    command_sequences.insert(graph, command_sequence)?;
    Ok(command_sequence)
}

struct SubmitWorkItemAdmission<'args, 'table, 'crypto> {
    pub graph: &'args str,
    pub context_tenant: &'args str,
    pub request: &'args medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub command_sequences: &'args mut ScopedOwnerTableMut<'table, &'static str, u64>,
    pub max_inflight: u64,
    pub crypto: DurableCrypto<'crypto>,
}

fn admit_and_identify_submit_work_item(
    input: SubmitWorkItemAdmission<'_, '_, '_>,
) -> Result<(u64, String, u64), String> {
    let SubmitWorkItemAdmission {
        graph,
        context_tenant,
        request,
        nodes,
        command_sequences,
        max_inflight,
        crypto,
    } = input;
    let inflight = count_submit_work_item_tenant_inflight(graph, context_tenant, nodes, crypto)?;
    // spec: MEDULLA-DURABLE-KERNEL-R750.752 -- refuse before any row is written.
    if inflight >= max_inflight {
        return Err(format!(
            "WORK_QUEUE_FULL: tenant has {inflight} in-flight WorkItems (limit {max_inflight})"
        ));
    }
    let work_item_id = resolve_submit_work_item_id(graph, context_tenant, request, nodes)?;
    let command_sequence = resolve_submit_work_item_command_sequence(graph, command_sequences)?;
    Ok((inflight, work_item_id, command_sequence))
}

/// The admitted state: the machine's initial state, with W01 fired at once when no
/// dependency is open.
pub fn submit_work_item_status(
    pending_dependencies: usize,
) -> medulla_work_types_orchestration::work_item_machine::WorkItemStatus {
    medulla_work_types_orchestration::work_item_machine::WorkItemStatus::initial(
        pending_dependencies as u64,
    )
}

fn insert_submit_work_item_identity_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    context_tenant: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    status: medulla_work_types_orchestration::work_item_machine::WorkItemStatus,
) {
    props.insert(
        "node_type".into(),
        serde_json::Value::String("WorkItem".into()),
    );
    props.insert(
        "name".into(),
        serde_json::Value::String(format!("WorkItem: {}", request.kind)),
    );
    props.insert(
        medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
        serde_json::Value::String(context_tenant.to_string()),
    );
    props.insert(
        "kind".into(),
        serde_json::Value::String(request.kind.clone()),
    );
    props.insert(
        "queue".into(),
        serde_json::Value::String(request.kind.clone()),
    );
    props.insert(
        "status".into(),
        serde_json::Value::String(status.as_stored().into()),
    );
    props.insert("priority".into(), serde_json::Value::from(request.priority));
    props.insert(
        "prio_bucket".into(),
        serde_json::Value::from(request.priority),
    );
}

fn insert_submit_work_item_queue_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    dependencies: &[String],
    pending_dependencies: usize,
) {
    props.insert(
        "depends_on".into(),
        serde_json::Value::Array(
            dependencies
                .iter()
                .cloned()
                .map(serde_json::Value::String)
                .collect(),
        ),
    );
    props.insert(
        "dep_count".into(),
        serde_json::Value::from(pending_dependencies as u64),
    );
    props.insert(
        "downstream_ids".into(),
        serde_json::Value::Array(Vec::new()),
    );
    props.insert("next_retry_at".into(), serde_json::Value::from(0.0));
    props.insert("backoff_base_s".into(), serde_json::Value::from(1.0));
    props.insert(
        "resource_class".into(),
        serde_json::Value::String(String::new()),
    );
    props.insert(
        "fairness_group".into(),
        serde_json::Value::String(String::new()),
    );
}

fn insert_submit_work_item_lease_props(props: &mut serde_json::Map<String, serde_json::Value>) {
    props.insert("lease_owner".into(), serde_json::Value::Null);
    props.insert("last_lease_owner".into(), serde_json::Value::Null);
    props.insert("lease_epoch".into(), serde_json::Value::from(0u64));
    props.insert("fencing_token".into(), serde_json::Value::from(0u64));
    props.insert("lease_expires_at".into(), serde_json::Value::Null);
    props.insert(
        "work_item_fence".into(),
        serde_json::Value::String(String::new()),
    );
    props.insert("defer_count".into(), serde_json::Value::from(0u64));
}

fn insert_submit_work_item_artifact_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) {
    props.insert(
        "input_artifact_refs".into(),
        serde_json::json!([request.input_ref]),
    );
    props.insert(
        "output_artifact_refs".into(),
        serde_json::Value::Array(Vec::new()),
    );
    props.insert(
        "payload_ref".into(),
        serde_json::Value::String(request.input_ref.clone()),
    );
    props.insert("attempt".into(), serde_json::Value::from(0u64));
    props.insert(
        "max_attempts".into(),
        serde_json::Value::from(request.max_attempts),
    );
}

fn insert_submit_work_item_identity_metadata_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    now_s: f64,
) {
    props.insert("created_at".into(), serde_json::Value::from(now_s));
    props.insert("updated_at".into(), serde_json::Value::from(now_s));
    props.insert(
        "idempotency_key".into(),
        serde_json::Value::String(request.idempotency_key.clone()),
    );
    props.insert(
        "command_digest".into(),
        serde_json::Value::String(request.command_digest.to_ascii_lowercase()),
    );
    props.insert(
        "policy_digest".into(),
        serde_json::Value::String(request.policy_digest.clone()),
    );
    props.insert(
        "catalog_digest".into(),
        serde_json::Value::String(request.catalog_digest.clone()),
    );
    props.insert(
        "model_digest".into(),
        serde_json::Value::String(request.model_digest.clone()),
    );
    // MEDULLA-TYPED-PACKS-R108.6: the registered workflow the item runs is a property of the
    // row from its submit; the terminal commit stamps it on the run trace it writes.
    if let Some(workflow) = &request.workflow {
        if let Ok(value) = serde_json::to_value(workflow) {
            props.insert(
                medulla_work_types_orchestration::work_item_read::WORK_ITEM_ROW_WORKFLOW.into(),
                value,
            );
        }
    }
}

fn insert_submit_work_item_provenance_props(
    props: &mut serde_json::Map<String, serde_json::Value>,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    command_sequence: u64,
) -> Result<(), String> {
    props.insert(
        "metadata".into(),
        serde_json::Value::Object(request.metadata.clone().into_iter().collect()),
    );
    props.insert(
        "provenance_refs".into(),
        serde_json::Value::Array(
            request
                .provenance_refs
                .iter()
                .cloned()
                .map(serde_json::Value::String)
                .collect(),
        ),
    );
    props.insert(
        "context".into(),
        serde_json::to_value(&request.context).map_err(|e| e.to_string())?,
    );
    props.insert(
        "command_sequence".into(),
        serde_json::Value::from(command_sequence),
    );
    if let Some(deadline) = request.deadline_unix {
        props.insert("deadline_unix".into(), serde_json::Value::from(deadline));
    }
    Ok(())
}

pub fn build_submit_work_item_props(
    context_tenant: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    dependencies: &[String],
    pending_dependencies: usize,
    command_sequence: u64,
    now_s: f64,
    status: medulla_work_types_orchestration::work_item_machine::WorkItemStatus,
) -> Result<serde_json::Map<String, serde_json::Value>, String> {
    let mut props = serde_json::Map::new();
    insert_submit_work_item_identity_props(&mut props, context_tenant, request, status);
    insert_submit_work_item_queue_props(&mut props, dependencies, pending_dependencies);
    insert_submit_work_item_lease_props(&mut props);
    insert_submit_work_item_artifact_props(&mut props, request);
    insert_submit_work_item_identity_metadata_props(&mut props, request, now_s);
    insert_submit_work_item_provenance_props(&mut props, request, command_sequence)?;
    Ok(props)
}

pub fn write_submit_work_item_dependency_edges(
    graph: &str,
    work_item_id: &str,
    context_tenant: &str,
    dependencies: &[String],
    edges: &mut ScopedOwnerTableMut<'_, (&str, &str, &str, u32), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    for dependency in dependencies {
        let edge_props = rmp_serde::to_vec_named(&serde_json::json!({
            "relationship": "DEPENDS_ON",
            medulla_types::tenant_identity::NODE_TENANT_PROPERTY: context_tenant,
        }))
        .map_err(|e| e.to_string())?;
        let sealed = crypto.seal(&edge_props);
        let ordinal = next_edge_ordinal(edges, graph, work_item_id, dependency)?;
        edges.insert(
            (graph, work_item_id, String::as_str(dependency), ordinal),
            sealed.as_ref(),
        )?;
    }
    Ok(())
}

pub fn insert_submit_work_item_downstream_id(
    parent: &mut serde_json::Map<String, serde_json::Value>,
    dependency: &str,
    work_item_id: &str,
) -> Result<bool, String> {
    let downstream = parent
        .entry("downstream_ids".to_string())
        .or_insert_with(|| serde_json::Value::Array(Vec::new()));
    let ids = downstream.as_array_mut().ok_or_else(|| {
        format!("SubmitWorkItem dependency '{dependency}' has invalid downstream index")
    })?;
    if ids.iter().any(|id| id.as_str() == Some(work_item_id)) {
        Ok(false)
    } else {
        ids.push(serde_json::Value::String(work_item_id.to_string()));
        Ok(true)
    }
}

pub fn update_submit_work_item_downstream_row(
    graph: &str,
    work_item_id: &str,
    dependency: &str,
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let mut parent: serde_json::Map<String, serde_json::Value> = {
        let value = nodes
            .get((graph, dependency))?
            .ok_or_else(|| format!("SubmitWorkItem dependency '{dependency}' disappeared"))?;
        decode_durable(&crypto.unseal(value.value())?)?
    };
    let insert_downstream =
        insert_submit_work_item_downstream_id(&mut parent, dependency, work_item_id)?;
    if insert_downstream {
        write_work_item_props(nodes, transitions, graph, dependency, &mut parent, crypto)?;
    }
    Ok(())
}

pub fn update_submit_work_item_downstream_index(
    graph: &str,
    work_item_id: &str,
    dependency_rows: &[(String, bool)],
    nodes: &mut ScopedOwnerTableMut<'_, (&str, &str), &[u8]>,
    transitions: &mut ScopedOwnerTableMut<'_, (&str, &str, u64), &[u8]>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    for (dependency, pending) in dependency_rows {
        if !pending {
            continue;
        }
        update_submit_work_item_downstream_row(
            graph,
            work_item_id,
            dependency,
            nodes,
            transitions,
            crypto,
        )?;
    }
    Ok(())
}

pub struct SubmitWorkItemWrite<'args, 'table, 'crypto> {
    pub graph: &'args str,
    pub work_item_id: &'args str,
    pub context_tenant: &'args str,
    pub request: &'args medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    pub dependencies: &'args [String],
    pub dependency_rows: &'args [(String, bool)],
    pub command_sequence: u64,
    pub now_s: f64,
    pub pending_dependencies: usize,
    pub owner: Option<serde_json::Value>,
    pub nodes: &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str), &'static [u8]>,
    pub transitions:
        &'args mut ScopedOwnerTableMut<'table, (&'static str, &'static str, u64), &'static [u8]>,
    pub edges: &'args mut ScopedOwnerTableMut<
        'table,
        (&'static str, &'static str, &'static str, u32),
        &'static [u8],
    >,
    pub crypto: DurableCrypto<'crypto>,
}

pub fn write_submit_work_item_node_and_edges(
    input: SubmitWorkItemWrite<'_, '_, '_>,
) -> Result<(), String> {
    let SubmitWorkItemWrite {
        graph,
        work_item_id,
        context_tenant,
        request,
        dependencies,
        dependency_rows,
        command_sequence,
        now_s,
        pending_dependencies,
        owner,
        nodes,
        transitions,
        edges,
        crypto,
    } = input;
    let status = submit_work_item_status(pending_dependencies);
    let mut props = build_submit_work_item_props(
        context_tenant,
        request,
        dependencies,
        pending_dependencies,
        command_sequence,
        now_s,
        status,
    )?;
    if let Some(submitter) = request.submitter.as_deref() {
        props.insert(
            medulla_work_types_orchestration::work_item_read::WORK_ITEM_SUBMITTER.into(),
            serde_json::to_value(submitter.submitter()).map_err(|error| error.to_string())?,
        );
    }
    if let Some(owner) = owner {
        props.insert("run_owner_binding".into(), owner);
        // The admission is read back as the caller sent it, so without the engine's stamp.
        let admission = medulla_work_types_orchestration::native_control::SubmitWorkItemRequest {
            submitter: None,
            ..request.clone()
        };
        props.insert(
            medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST.into(),
            serde_json::to_value(admission).map_err(|error| error.to_string())?,
        );
    }
    write_work_item_props(nodes, transitions, graph, work_item_id, &mut props, crypto)?;
    write_submit_work_item_dependency_edges(
        graph,
        work_item_id,
        context_tenant,
        dependencies,
        edges,
        crypto,
    )?;
    update_submit_work_item_downstream_index(
        graph,
        work_item_id,
        dependency_rows,
        nodes,
        transitions,
        crypto,
    )?;
    Ok(())
}

pub struct SubmitWorkItemResultInput<'a> {
    pub work_item_id: String,
    pub command_sequence: u64,
    pub request: &'a medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    pub dependencies: &'a [String],
    pub dependency_rows: &'a [(String, bool)],
    pub inflight: u64,
    pub max_inflight: u64,
    pub outbox_id: &'a str,
}

pub fn build_submit_work_item_result(
    input: SubmitWorkItemResultInput<'_>,
) -> medulla_work_types_orchestration::native_control::SubmitWorkItemResult {
    let SubmitWorkItemResultInput {
        work_item_id,
        command_sequence,
        request,
        dependencies,
        dependency_rows,
        inflight,
        max_inflight,
        outbox_id,
    } = input;
    let pending_dependencies = dependency_rows
        .iter()
        .filter(|(_, pending)| *pending)
        .count();
    let mut changed_work_item_ids = Vec::with_capacity(1 + dependency_rows.len());
    changed_work_item_ids.push(work_item_id.clone());
    changed_work_item_ids.extend(
        dependency_rows
            .iter()
            .filter(|(_, pending)| *pending)
            .map(|(dependency, _)| dependency.clone()),
    );
    medulla_work_types_orchestration::native_control::SubmitWorkItemResult {
        schema_version:
            medulla_work_types_orchestration::native_control::NativeControlSchemaVersion::V1,
        work_item_id,
        status: submit_work_item_status(pending_dependencies),
        created: true,
        replayed: false,
        command_sequence,
        idempotency_key: request.idempotency_key.clone(),
        dependency_count: dependencies.len() as u32,
        admitted_count: inflight.saturating_add(1),
        max_tenant_in_flight: max_inflight,
        outbox_id: outbox_id.to_string(),
        command_digest: request.command_digest.to_ascii_lowercase(),
        provenance_refs: request.provenance_refs.clone(),
        changed_work_item_ids,
    }
}

pub fn apply_submit_work_item_rows<'txn, 'crypto>(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
    nodes: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str), &'static [u8]>,
    transitions: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str, u64), &'static [u8]>,
    edges: &mut ScopedOwnerTableMut<
        'txn,
        (&'static str, &'static str, &'static str, u32),
        &'static [u8],
    >,
    command_sequences: &mut ScopedOwnerTableMut<'txn, &'static str, u64>,
    scope: WorkItemCommitScope<'crypto, '_>,
) -> Result<medulla_work_types_orchestration::native_control::SubmitWorkItemResult, String> {
    let WorkItemCommitScope {
        crypto,
        authoritative_now_ms,
        outbox_id,
        admitted_actor,
    } = scope;
    let context_tenant = request.context.tenant_id.as_str();
    let owner = super::run_owner::admit_owner(graph, request, admitted_actor)?;
    validate_dispatch_carrier(request)?;
    if request
        .submitter
        .as_deref()
        .is_some_and(|submitter| submitter.tenant != context_tenant)
    {
        return Err("ACCESS_DENIED: WorkItem submitter tenant mismatch".to_string());
    }

    let (max_inflight, dependencies, dependency_rows) =
        validate_and_resolve_submit_work_item_dependencies(graph, request, nodes, crypto)?;

    let (inflight, work_item_id, command_sequence) =
        admit_and_identify_submit_work_item(SubmitWorkItemAdmission {
            graph,
            context_tenant,
            request,
            nodes: &mut *nodes,
            command_sequences: &mut *command_sequences,
            max_inflight,
            crypto,
        })?;

    let conversation_head =
        super::conversation::reserve(graph, request, admitted_actor, nodes, crypto)?;
    let child_input =
        super::conversation::reserve_child_input(graph, request, admitted_actor, nodes, crypto)?;

    let now_s = authoritative_now_ms as f64 / 1000.0;
    let pending_dependencies = dependency_rows
        .iter()
        .filter(|(_, pending)| *pending)
        .count();
    write_submit_work_item_node_and_edges(SubmitWorkItemWrite {
        graph,
        work_item_id: &work_item_id,
        context_tenant,
        request,
        dependencies: &dependencies,
        dependency_rows: &dependency_rows,
        command_sequence,
        now_s,
        pending_dependencies,
        owner,
        nodes: &mut *nodes,
        transitions: &mut *transitions,
        edges: &mut *edges,
        crypto,
    })?;

    let mut result = build_submit_work_item_result(SubmitWorkItemResultInput {
        work_item_id,
        command_sequence,
        request,
        dependencies: &dependencies,
        dependency_rows: &dependency_rows,
        inflight,
        max_inflight,
        outbox_id,
    });
    result.changed_work_item_ids.extend(conversation_head);
    result.changed_work_item_ids.extend(child_input);
    Ok(result)
}

pub fn apply_submit_work_items_rows<'txn, 'crypto>(
    graph: &str,
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemsRequest,
    nodes: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str), &'static [u8]>,
    transitions: &mut ScopedOwnerTableMut<'txn, (&'static str, &'static str, u64), &'static [u8]>,
    edges: &mut ScopedOwnerTableMut<
        'txn,
        (&'static str, &'static str, &'static str, u32),
        &'static [u8],
    >,
    command_sequences: &mut ScopedOwnerTableMut<'txn, &'static str, u64>,
    scope: WorkItemCommitScope<'crypto, '_>,
) -> Result<medulla_work_types_orchestration::native_control::SubmitWorkItemsResult, String> {
    let WorkItemCommitScope {
        crypto,
        authoritative_now_ms,
        outbox_id,
        admitted_actor,
    } = scope;
    use medulla_work_types_orchestration::{
        native_control::NativeControlSchemaVersion, native_control::MAX_SUBMIT_BATCH,
        native_control::MAX_SUBMIT_BATCH_CHANGED_IDS,
    };
    if request.schema_version != NativeControlSchemaVersion::V1
        || request.requests.is_empty()
        || request.requests.len() > MAX_SUBMIT_BATCH
    {
        return Err("INVALID_ARGUMENT: SubmitWorkItems batch is outside native bounds".to_string());
    }
    if request.idempotency_key.trim().is_empty() || sanitize(&request.context.graph) != graph {
        return Err("INVALID_ARGUMENT: SubmitWorkItems context/idempotency is invalid".to_string());
    }
    let changed_bound = request
        .requests
        .iter()
        .try_fold(0usize, |total, child| {
            total
                .checked_add(child.depends_on.len().saturating_add(1))
                .ok_or(())
        })
        .map_err(|_| "SubmitWorkItems result cardinality overflow".to_string())?;
    if changed_bound > MAX_SUBMIT_BATCH_CHANGED_IDS {
        return Err("SubmitWorkItems changed-row result exceeds native bound".to_string());
    }
    let mut results = Vec::with_capacity(request.requests.len());
    let mut changed = Vec::with_capacity(request.requests.len());
    for child in &request.requests {
        validate_batch_child(graph, &request.context.tenant_id, child)?;
        let result = apply_submit_work_item_rows(
            graph,
            child,
            nodes,
            transitions,
            edges,
            command_sequences,
            WorkItemCommitScope {
                admitted_actor,
                crypto,
                authoritative_now_ms,
                outbox_id,
            },
        )?;
        changed.extend(result.changed_work_item_ids.clone());
        results.push(result);
    }
    Ok(
        medulla_work_types_orchestration::native_control::SubmitWorkItemsResult {
            schema_version: NativeControlSchemaVersion::V1,
            results,
            replayed: false,
            outbox_id: outbox_id.to_string(),
            changed_work_item_ids: changed,
        },
    )
}

fn validate_batch_child(
    graph: &str,
    tenant: &str,
    child: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    if child.run_id.is_some() {
        return Err("run admission requires a single SubmitWorkItem".into());
    }
    if child.context.tenant_id != tenant || sanitize(&child.context.graph) != graph {
        return Err("INVALID_ARGUMENT: SubmitWorkItems child context scope mismatch".to_string());
    }
    Ok(())
}

/// MEDULLA-DURABLE-KERNEL-R750.750.1: an `agent_turn` that carries a dispatch
/// carrier is shape-checked at enqueue (presence and bounds of the admitted
/// subset, decision reference and harness digest). The signature is verified
/// by the worker before it claims the turn.
fn validate_dispatch_carrier(
    request: &medulla_work_types_orchestration::native_control::SubmitWorkItemRequest,
) -> Result<(), String> {
    use medulla_work_types::agent_turn::{DispatchCarrier, DISPATCH_CARRIER_METADATA_KEY};
    if request.kind != medulla_work_types::work_item_kind::WorkItemKind::AgentTurn.as_str() {
        return Ok(());
    }
    let Some(raw) = request.metadata.get(DISPATCH_CARRIER_METADATA_KEY) else {
        return Ok(());
    };
    let carrier: DispatchCarrier = serde_json::from_value(raw.clone())
        .map_err(|_| "INVALID_ARGUMENT: dispatch carrier is malformed".to_string())?;
    carrier.envelope.validate().map_err(|e| e.to_string())?;
    if request.run_id.as_deref() != Some(carrier.envelope.run_id.as_str()) {
        return Err("INVALID_ARGUMENT: dispatch carrier run does not match the turn".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::redb_store::work_item::test_shard::{
        apply, open, run_request, submit_run_rows, with_write, GRAPH,
    };
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::support_04::ResultPayload;
    use medulla_result_types::epistemic_operations::{
        ClaimWorkItemRequest, ClaimWorkItemRequestSchemaVersion, ClaimWorkItemResult,
    };
    use medulla_work_types::work_item_kind::WorkItemKind;
    use medulla_work_types_orchestration::native_control::SubmitWorkItemResult;

    fn request_of(
        kind: &str,
        key: &str,
    ) -> medulla_work_types_orchestration::native_control::SubmitWorkItemRequest {
        let mut request = run_request();
        request.kind = kind.to_string();
        request.idempotency_key = key.to_string();
        request.run_id = None;
        request
    }

    /// Submit one work item through the production submit rows. `SubmitWorkItem`
    /// itself is applied by the store-apply layer, so this drives the submit
    /// row kernel the way the other row tests do.
    fn submit(shard: &Shard, kind: &str, key: &str) -> Result<SubmitWorkItemResult, String> {
        let request = request_of(kind, key);
        with_write(shard, &format!("submit/{key}"), 1_000, |admitted| {
            submit_run_rows(admitted, &request, "owner")
        })
    }

    /// MEDULLA-UNIFIED-DATA-PLANE-R766: the closed kind registry submits every
    /// kind including `research_web`, and an unknown kind is refused.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R766
    #[test]
    fn research_web_kind_submits_and_unknown_kind_refuses() {
        let temp = open("research-web-kind");
        // Every kind of the registry still submits, and its wire string is unchanged.
        for (index, kind) in WorkItemKind::REGISTRY.into_iter().enumerate() {
            let submitted = submit(&temp.shard, kind.as_str(), &format!("registry-{index}"))
                .unwrap_or_else(|error| panic!("{} must submit: {error}", kind.as_str()));
            assert!(submitted.created, "{} created a work item", kind.as_str());
        }
        assert_eq!(WorkItemKind::HostStart.as_str(), "host.start");
        assert_eq!(WorkItemKind::ResearchWeb.as_str(), "research_web");

        // One research_web item is readable until it is committed, and after.
        let item = submit(&temp.shard, "research_web", "research-1").unwrap();
        let view = read_work_item(
            &temp.shard,
            GRAPH,
            "tenant",
            &item.work_item_id,
            DurableCrypto::none(),
        )
        .unwrap()
        .expect("the submitted item is readable");
        assert_eq!(view.kind, "research_web");
        let claim = Method::ClaimWorkItem {
            request: ClaimWorkItemRequest {
                schema_version: ClaimWorkItemRequestSchemaVersion::V1,
                tenant_ref: "tenant".into(),
                work_item_id: Some(item.work_item_id.clone()),
                queue_ref: None,
                resource_class: None,
                fairness_group: None,
                worker_ref: "worker-1".into(),
                now_ms: 2_000,
                lease_ms: 60_000,
                expected_submitter: None,
                max_tenant_in_flight: 64,
            },
        };
        let hold: ClaimWorkItemResult = match apply(&temp.shard, "claim", claim, 2_000).unwrap() {
            ResultPayload::Raw(bytes) => decode_durable(&bytes).unwrap(),
            other => panic!("ClaimWorkItem answers a bin-encoded result, got {other:?}"),
        };
        let commit = Method::CommitWorkItemResult {
            tenant: "tenant".into(),
            work_item_id: item.work_item_id.clone(),
            worker_id: "worker-1".into(),
            lease_epoch: hold.lease_epoch.unwrap(),
            fencing_token: hold.fencing_token.unwrap(),
            idempotency_key: "commit-research".into(),
            outcome: "succeeded".into(),
            result_ref: Some("cas:result:research".into()),
            error_ref: None,
            retryable: false,
            now_ms: 3_000,
            outcome_extension: None,
            run_completion: None,
        };
        apply(&temp.shard, "commit", commit, 3_000).unwrap();
        let committed = read_work_item(
            &temp.shard,
            GRAPH,
            "tenant",
            &item.work_item_id,
            DurableCrypto::none(),
        )
        .unwrap()
        .expect("the committed item is still readable");
        assert_eq!(
            serde_json::to_value(committed.status).unwrap(),
            serde_json::json!("succeeded")
        );

        // An unknown kind fails closed with the registered code and writes nothing.
        let refused = submit(&temp.shard, "not-a-kind", "unknown-1").unwrap_err();
        assert!(
            refused.starts_with("WORK_ITEM_KIND_UNKNOWN"),
            "unknown kind refuses with the typed code: {refused}"
        );
        assert!(check_work_item_kind("research_web").is_ok());
        assert!(check_work_item_kind("").is_err());
    }

    /// MEDULLA-UNIFIED-DATA-PLANE-R766: one test per kind that arbora, a lane or the indexer submits. Each
    /// names its wire string literally, so a rename or a dropped kind fails here
    /// and not only in a derived loop.
    macro_rules! admitted_kind_test {
        ($name:ident, $wire:literal) => {
            // spec: MEDULLA-UNIFIED-DATA-PLANE-R766
            #[test]
            fn $name() {
                let temp = open(concat!("admitted-", stringify!($name)));
                let submitted = submit(&temp.shard, $wire, "admitted-1")
                    .unwrap_or_else(|error| panic!("{} must submit: {error}", $wire));
                assert!(submitted.created);
                assert_eq!(
                    WorkItemKind::from_wire($wire).map(WorkItemKind::as_str),
                    Some($wire)
                );
            }
        };
    }

    admitted_kind_test!(arbora_effect, "arbora.effect");
    admitted_kind_test!(orchestrator_task, "orchestrator_task");
    admitted_kind_test!(child_input, "child_input");
    admitted_kind_test!(tool_task, "tool_task");
    admitted_kind_test!(a2a_push, "a2a_push");
    admitted_kind_test!(workflow_run, "workflow.run");
    admitted_kind_test!(scale_intent, "scale_intent");
    admitted_kind_test!(scale_intent_revision, "scale_intent_revision");
    admitted_kind_test!(browser_control_call, "browser.control.call");
    admitted_kind_test!(webui_contact_delivery, "webui.contact.delivery");
    admitted_kind_test!(ingest_source_sync, "arbora.ingest.source_sync");
    admitted_kind_test!(ingest_submission, "arbora.ingest.submission");
    admitted_kind_test!(lane_lifecycle, "lane.lifecycle");
    admitted_kind_test!(lane_cleanup, "lane.cleanup");
    admitted_kind_test!(enrichment_classical, "enrichment.classical");
    admitted_kind_test!(enrichment_embed, "enrichment.embed");
    admitted_kind_test!(enrichment_llm, "enrichment.llm");

    /// MEDULLA-UNIFIED-DATA-PLANE-R766: a near miss of an admitted kind is still
    /// refused, and the registry has no duplicate wire string.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R766
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R766.1
    #[test]
    fn near_miss_kinds_still_refuse_and_the_registry_has_no_duplicates() {
        let temp = open("near-miss-kind");
        for (index, kind) in [
            "browser.control.calls",
            "arbora",
            "Arbora.Effect",
            "workflow",
            "tool-task",
        ]
        .into_iter()
        .enumerate()
        {
            let refused = submit(&temp.shard, kind, &format!("near-{index}")).unwrap_err();
            assert!(
                refused.starts_with("WORK_ITEM_KIND_UNKNOWN"),
                "{kind}: {refused}"
            );
        }
        let mut wires: Vec<&str> = WorkItemKind::REGISTRY.iter().map(|k| k.as_str()).collect();
        wires.sort_unstable();
        wires.dedup();
        assert_eq!(wires.len(), WorkItemKind::REGISTRY.len());
    }
}
