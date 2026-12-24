//! Atomic lowering for the optional terminal WorkItem outcome extension.
//!
//! A terminal receipt stays one native `CommitWorkItemResult` operation. Its
//! bound RunTrace/ToolCall/OutcomeEvaluation rows are applied by the native
//! WorkItem authority only after that operation's lease CAS succeeds, and its
//! RunEvent becomes one conditional mutation outbox intent.

use std::collections::BTreeMap;

use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_protocol_types::protocol::Method;

/// Lower the optional GOC-20/RF-020 terminal extension into the existing native
/// terminal shape. The first operation remains `CommitWorkItemResult`; receipt
/// rows stay inside its extension so the native applier can gate them on the
/// actual WorkItem transition, and exactly one conditional run-event intent is
/// supplied to `finish_batch` before the envelope is minted.
///
/// `batch_id` is the mutation kernel's native outbox identity. Requiring the
/// bundle to carry it closes the gap between a caller-supplied receipt label and
/// the durable row that the transaction actually publishes.
// MEDULLA-CONTRACT-R076.3 (row-19 upward-ref resolution): widened for
// cross-crate use from medulla-server-api's batch_compile::compile.
pub fn lower_terminal_outcome_extensions(
    batch_id: &str,
    mut methods: Vec<Method>,
) -> Result<(Vec<Method>, Vec<MutationOutboxIntent>), String> {
    let ordinary = methods
        .iter()
        .map(|method| medulla_protocol_types::protocol::run_completion_payload(method, batch_id))
        .collect::<Result<Vec<_>, _>>()?;
    if let Some(payload) = ordinary.into_iter().flatten().next() {
        if methods.len() != 1 {
            return Err("ordinary completion must be the only operation".into());
        }
        let intent = MutationOutboxIntent {
            topic: medulla_work_types_orchestration::run_completion::RUN_COMPLETION_TOPIC.into(),
            key: batch_id.into(),
            payload: rmp_serde::to_vec_named(&payload).map_err(|e| e.to_string())?,
            headers: BTreeMap::new(),
        };
        return Ok((methods, vec![intent]));
    }
    methods
        .iter_mut()
        .for_each(|method| bind_engine_fields(batch_id, method));
    let Some(extension) = terminal_extension(&methods)? else {
        return Ok((methods, Vec::new()));
    };
    validate_terminal_extension(batch_id, &methods, extension)?;
    let terminal_intent = run_event_intent(batch_id, extension)?;
    Ok((methods, vec![terminal_intent]))
}

/// graph-os MEDULLA-4: the outbox id and receipt digests are engine-derived; a
/// caller leaves them empty and the engine fills them here, before validation.
fn bind_engine_fields(batch_id: &str, method: &mut Method) {
    if let Method::CommitWorkItemResult {
        outcome_extension: Some(extension),
        ..
    } = method
    {
        extension.bind_engine_fields(batch_id);
    }
}

fn terminal_extension(
    methods: &[Method],
) -> Result<Option<&medulla_result_types::outcome_bundle::TerminalOutcomeExtension>, String> {
    if let Some(Method::CommitWorkItemResult {
        outcome_extension: Some(extension),
        ..
    }) = methods.first()
    {
        return Ok(Some(extension));
    }
    if methods.iter().any(|method| {
        matches!(
            method,
            Method::CommitWorkItemResult {
                outcome_extension: Some(_),
                ..
            }
        )
    }) {
        return Err(
            "terminal outcome extension must be the first operation in its mutation batch"
                .to_string(),
        );
    }
    Ok(None)
}

fn validate_terminal_extension(
    batch_id: &str,
    methods: &[Method],
    extension: &medulla_result_types::outcome_bundle::TerminalOutcomeExtension,
) -> Result<(), String> {
    validate_terminal_binding(batch_id, methods, extension)
}

fn validate_terminal_binding(
    batch_id: &str,
    methods: &[Method],
    extension: &medulla_result_types::outcome_bundle::TerminalOutcomeExtension,
) -> Result<(), String> {
    let (terminal_work_item_id, terminal_fence_token, terminal_result_ref, terminal_outcome) =
        match methods.first() {
            Some(Method::CommitWorkItemResult {
                work_item_id,
                fencing_token,
                result_ref,
                outcome,
                ..
            }) => (
                work_item_id.as_str(),
                *fencing_token,
                result_ref,
                outcome.as_str(),
            ),
            _ => unreachable!("the extension guard selected a terminal operation"),
        };
    extension.validate()?;
    let bundle = &extension.outcome_bundle;
    if bundle.outcome != terminal_outcome {
        return Err(
            "terminal outcome bundle outcome does not match the terminal method".to_string(),
        );
    }
    if bundle.work_item_id != terminal_work_item_id {
        return Err(
            "terminal outcome bundle WorkItem id does not match the CAS target".to_string(),
        );
    }
    if bundle.fence_token != terminal_fence_token {
        return Err("terminal outcome bundle fence does not match the CAS target".to_string());
    }
    if &bundle.result_ref != terminal_result_ref {
        return Err(
            "terminal outcome bundle result_ref does not match the terminal result".to_string(),
        );
    }
    if bundle.outbox_id != batch_id {
        return Err(
            "terminal outcome bundle outbox_id must equal the native mutation batch id".to_string(),
        );
    }
    if methods.len() != 1 {
        return Err(
            "terminal outcome extension owns its receipt rows and must be the only operation"
                .to_string(),
        );
    }
    Ok(())
}

fn run_event_intent(
    batch_id: &str,
    extension: &medulla_result_types::outcome_bundle::TerminalOutcomeExtension,
) -> Result<MutationOutboxIntent, String> {
    let bundle = &extension.outcome_bundle;
    let payload = rmp_serde::to_vec_named(&extension.run_event)
        .map_err(|error| format!("run event encoding failed: {error}"))?;
    let completeness = serde_json::to_value(bundle.completeness)
        .map_err(|error| format!("outcome completeness encoding failed: {error}"))?
        .as_str()
        .ok_or_else(|| "outcome completeness encoding was not a string".to_string())?
        .to_string();
    let missing_refs = serde_json::to_string(&bundle.missing_refs)
        .map_err(|error| format!("outcome missing_refs encoding failed: {error}"))?;
    let mut headers = BTreeMap::from([
        ("batch_id".to_string(), batch_id.to_string()),
        ("delegation_id".to_string(), bundle.delegation_id.clone()),
        ("delegator_id".to_string(), bundle.delegator_id.clone()),
        (
            "selected_agent_id".to_string(),
            bundle.selected_agent_id.clone(),
        ),
        (
            "executor_lease_actor".to_string(),
            bundle.executor_lease_actor.clone(),
        ),
        ("outcome".to_string(), bundle.outcome.clone()),
        ("work_item_id".to_string(), bundle.work_item_id.clone()),
        ("run_id".to_string(), bundle.run_id.clone()),
        ("fence_token".to_string(), bundle.fence_token.to_string()),
        (
            "capability_digest".to_string(),
            bundle.capability_digest.clone(),
        ),
        ("catalog_digest".to_string(), bundle.catalog_digest.clone()),
        ("policy_digest".to_string(), bundle.policy_digest.clone()),
        ("model_digest".to_string(), bundle.model_digest.clone()),
        ("completeness".to_string(), completeness),
        ("missing_refs".to_string(), missing_refs),
    ]);
    if let Some(result_ref) = &bundle.result_ref {
        headers.insert("result_ref".to_string(), result_ref.clone());
    }
    Ok(MutationOutboxIntent {
        topic: medulla_result_types::outcome_bundle::RUN_EVENT_OUTBOX_TOPIC.to_string(),
        key: batch_id.to_string(),
        payload,
        headers,
    })
}
