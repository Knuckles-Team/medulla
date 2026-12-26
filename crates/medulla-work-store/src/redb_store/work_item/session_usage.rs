//! Caller-context aggregation from the existing ordinary completion ledger.
use super::*;
use medulla_work_types::{
    run_usage::aggregate_session_usage, run_usage::SessionUsage, run_usage::SessionUsageRecord,
    run_usage::MAX_SESSION_USAGE_RUNS,
};
use medulla_work_types_orchestration::native_control::SubmitWorkItemRequest;

/// The stored bytes of the runs one answer covers.
const MAX_SESSION_USAGE_BYTES: usize = 32 * 1024 * 1024;

/// One graph snapshot supplies inventory, immutable admission, ledger and outbox.
/// The bounds hold for the finished runs of `principal` in this session, so no other row of the
/// graph takes their place. Where a bound is reached, `inventory_complete` is false.
pub fn read_session_usage(
    shard: &Shard,
    graph: &str,
    tenant: &str,
    context_id: &str,
    principal: &str,
    crypto: DurableCrypto<'_>,
) -> Result<SessionUsage, String> {
    medulla_work_types_orchestration::work_item_read::validate_work_item_get(tenant, context_id)?;
    if principal.is_empty() {
        return Err("ACCESS_DENIED: usage owner required".into());
    }
    let handle = shard.graph(graph)?;
    let snapshot = shard.read(&handle)?;
    let nodes = snapshot.scoped_owner_table(NODES)?;
    let mut expected = Vec::new();
    let mut records = Vec::new();
    let mut timings = Vec::new();
    let mut complete = true;
    let mut bytes = 0usize;
    for item in nodes.scope_rows_from((
        graph,
        medulla_work_item_records::redb_store::work_item::run_owner::RUN_ID_PREFIX,
    ))? {
        let (key, value) = item?;
        let id = key.value().1;
        if !id
            .starts_with(medulla_work_item_records::redb_store::work_item::run_owner::RUN_ID_PREFIX)
        {
            break;
        }
        let plain = crypto.unseal(value.value())?;
        // The binding of an own run holds the name of its owner as it is, so the row of
        // somebody else is passed over without decoding it.
        if !names(&plain, principal) {
            continue;
        }
        let row: serde_json::Map<String, serde_json::Value> = decode_durable(&plain)?;
        let run = match session_membership(&row, graph, tenant, principal, id, context_id)? {
            SessionMembership::Other => continue,
            SessionMembership::Unavailable => {
                complete = false;
                continue;
            }
            SessionMembership::Owned(run) => run,
        };
        bytes = bytes.saturating_add(plain.len());
        if expected.len() >= MAX_SESSION_USAGE_RUNS || bytes > MAX_SESSION_USAGE_BYTES {
            complete = false;
            break;
        }
        expected.push(run.clone());
        let Some(completion) =
            medulla_work_item_records::redb_store::work_item::run_owner::completion_from_snapshot(
                &snapshot, &row, tenant, &run, id,
            )?
        else {
            continue;
        };
        timings.push((
            completion.commit_sequence,
            run.clone(),
            completion.payload.completion.timings.clone(),
        ));
        let Some(usage) = completion.payload.completion.usage else {
            continue;
        };
        let counts = usage_counts(usage);
        if !counts.is_empty() {
            records.push(SessionUsageRecord {
                run_id: run,
                context_id: context_id.into(),
                tenant: tenant.into(),
                principal: principal.into(),
                counts,
            });
        }
    }
    let mut result =
        aggregate_session_usage(tenant, principal, context_id, &expected, &records, &timings)?;
    result.inventory_complete = complete;
    Ok(result)
}

/// Whether the stored row `blob` holds the text `name`.
fn names(blob: &[u8], name: &str) -> bool {
    blob.windows(name.len()).any(|part| part == name.as_bytes())
}

enum SessionMembership {
    Other,
    Unavailable,
    Owned(String),
}

fn session_membership(
    row: &serde_json::Map<String, serde_json::Value>,
    graph: &str,
    tenant: &str,
    principal: &str,
    id: &str,
    context_id: &str,
) -> Result<SessionMembership, String> {
    let Some(run) = row
        .get("run_owner_binding")
        .and_then(|v| v.get("run_id"))
        .and_then(serde_json::Value::as_str)
    else {
        return Ok(SessionMembership::Other);
    };
    if !medulla_work_item_records::redb_store::work_item::run_owner::owned(
        row, graph, tenant, run, id, principal,
    ) || !medulla_work_item_records::redb_store::work_item::machine::is_terminal_row(row)
    {
        return Ok(SessionMembership::Other);
    }
    // Missing original admission cannot be repaired with mutable metadata.
    let Some(original) =
        row.get(medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST)
    else {
        return Ok(SessionMembership::Unavailable);
    };
    let admission: SubmitWorkItemRequest = serde_json::from_value(original.clone())
        .map_err(|_| "invalid immutable session admission")?;
    validate_session_admission(&admission, graph, tenant, run, id)?;
    if admission
        .metadata
        .get("a2a_context_id")
        .and_then(serde_json::Value::as_str)
        != Some(context_id)
    {
        return Ok(SessionMembership::Other);
    }
    Ok(SessionMembership::Owned(run.to_owned()))
}

fn validate_session_admission(
    admission: &SubmitWorkItemRequest,
    graph: &str,
    tenant: &str,
    run: &str,
    id: &str,
) -> Result<(), String> {
    if admission.run_id.as_deref() != Some(run)
        || admission.context.tenant_id != tenant
        || sanitize(&admission.context.graph) != graph
        || admission.work_item_id.is_some()
        || medulla_work_item_records::redb_store::work_item::run_owner::work_item_id(
            graph, tenant, run,
        )? != id
    {
        return Err("session usage admission binding mismatch".into());
    }
    Ok(())
}

fn usage_counts(
    usage: medulla_work_types_orchestration::run_completion::RunUsage,
) -> std::collections::BTreeMap<String, u64> {
    [
        ("requests", usage.requests),
        ("tool_calls", usage.tool_calls),
        ("input_tokens", usage.input_tokens),
        ("output_tokens", usage.output_tokens),
        ("total_tokens", usage.total_tokens),
    ]
    .into_iter()
    .filter_map(|(name, value)| value.map(|count| (name.to_string(), count)))
    .collect()
}
