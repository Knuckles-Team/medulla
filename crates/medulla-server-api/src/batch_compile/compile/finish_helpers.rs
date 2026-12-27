//! Scope and outbox construction for the canonical compiled batch.

use std::collections::BTreeMap;

use medulla_mutation_types::mutation_scope::IncarnationId;
use medulla_mutation_types::mutation_scope::LogicalName;
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_mutation_types::mutation_scope::ScopeTenantId;
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::mutation_batch::VersionExpectation;

use super::{CompileBatch, CompiledOutbox};
use medulla_mutation_types::mutation_scope::COMPILED_BATCH_INCARNATION;
use sha2::{Digest, Sha256};

/// Derive the durable scope only after the caller and reserved-name checks.
pub(super) fn compiled_scope_identity(
    ctx: &CompileBatch<'_>,
    operations: &[MutationOperation],
    graph_scope: bool,
    scope_override: Option<MutationScopeIdentity>,
) -> Result<(MutationScopeIdentity, VersionExpectation), String> {
    let tenant_id = ScopeTenantId::new(ctx.tenant.to_string())?;
    let resource_name = LogicalName::new(ctx.graph.to_string())?;
    let incarnation_id = IncarnationId::new(COMPILED_BATCH_INCARNATION)
        .expect("COMPILED_BATCH_INCARNATION is a valid static incarnation id");
    let expected_version = ctx.expected_graph_version.ok_or_else(|| {
        "mutation batch requires its actual observed version under v1: VersionExpectation has \
         no unversioned arm available to an ordinary tenant (see validate_version_expectation); \
         pass the real current version instead of None"
            .to_string()
    })?;
    let (identity, version_expectation) = match scope_override {
        Some(identity) => {
            let expectation = if graph_scope {
                VersionExpectation::Graph(expected_version)
            } else {
                VersionExpectation::Native(expected_version)
            };
            (identity, expectation)
        }
        None if graph_scope => (
            MutationScopeIdentity::graph(tenant_id, resource_name, incarnation_id),
            VersionExpectation::Graph(expected_version),
        ),
        None => {
            let domain = operations
                .first()
                .map(|operation| operation.domain)
                .ok_or_else(|| {
                    "mutation batch has no operations to derive its native domain from".to_string()
                })?;
            (
                MutationScopeIdentity::native(tenant_id, domain, resource_name, incarnation_id)?,
                VersionExpectation::Native(expected_version),
            )
        }
    };
    Ok((identity, version_expectation))
}

/// The `finance.events.v1` outbox intent of one finance alert
/// (MEDULLA-FINANCE-PRIMITIVES-R011.2.1). The topic is the finance event topic,
/// the key is the envelope `event_id` (the idempotency identity, so a `finance.flip`
/// event keeps its existing id), the payload is the canonical msgpack of the
/// envelope and the one header `schema` holds the kind's schema name:
/// [`compiled_outbox`] adds the scope and actor headers itself.
pub(super) fn finance_alert_intent(
    envelope: &medulla_finance_types::finance_event_envelope::FinanceAlertEnvelope,
) -> Result<MutationOutboxIntent, String> {
    envelope
        .validate()
        .map_err(|error| format!("ALERT_ENVELOPE_INVALID: {error}"))?;
    Ok(MutationOutboxIntent {
        topic: medulla_finance_types::finance_event_envelope::FINANCE_EVENTS_TOPIC.to_string(),
        key: envelope.event_id.clone(),
        payload: envelope.canonical_msgpack()?,
        headers: BTreeMap::from([(
            "schema".to_string(),
            envelope.outbox_event_schema().to_string(),
        )]),
    })
}

/// The finance alert intents of every `FinanceAlertRaise` in `methods`, in order.
/// An invalid envelope refuses and compiles nothing.
pub(super) fn finance_alert_intents(
    methods: &[medulla_protocol_types::protocol::Method],
) -> Result<Vec<MutationOutboxIntent>, String> {
    methods
        .iter()
        .filter_map(|method| match method {
            medulla_protocol_types::protocol::Method::FinanceAlertRaise { envelope } => {
                Some(finance_alert_intent(envelope))
            }
            _ => None,
        })
        .collect()
}

/// Whether the bytes of a batch can write a row of `label`. A label stands in them as its text,
/// so a batch of other rows is not decoded.
fn names_label(operations_msgpack: &[u8], label: &str) -> bool {
    operations_msgpack
        .windows(label.len())
        .any(|bytes| bytes == label.as_bytes())
}

/// The `catalog.trust_flag` intent of every warning or deprecation trust flag a `BatchUpdate`
/// writes (MEDULLA-TYPED-PACKS-R802.7). The flag is a `cat:TrustFlag` node upsert; the intent is
/// built here, from the very method that commits the node, so the flag and its event share one
/// batch. The key is the flag node id, so a replay announces the same flag once.
pub(super) fn trust_flag_intents(
    methods: &[medulla_protocol_types::protocol::Method],
) -> Result<Vec<MutationOutboxIntent>, String> {
    use {
        medulla_catalog_source_types::stewardship::trust_flag_is_announced,
        medulla_catalog_source_types::stewardship::TRUST_FLAG_LABEL,
        medulla_catalog_source_types::stewardship::TRUST_FLAG_TOPIC,
    };
    let mut intents = Vec::new();
    for method in methods {
        let medulla_protocol_types::protocol::Method::BatchUpdate { operations_msgpack } = method
        else {
            continue;
        };
        if !names_label(operations_msgpack, TRUST_FLAG_LABEL) {
            continue;
        }
        let Ok(operations) = rmp_serde::from_slice::<Vec<serde_json::Value>>(operations_msgpack)
        else {
            continue;
        };
        for operation in operations {
            let properties = &operation["properties"];
            let flag = properties["flag"].as_str().unwrap_or_default();
            if operation["op"] != "upsert_node"
                || properties["type"] != TRUST_FLAG_LABEL
                || !trust_flag_is_announced(flag)
            {
                continue;
            }
            let id = operation["id"].as_str().unwrap_or_default();
            let payload = rmp_serde::to_vec_named(&serde_json::json!({
                "asset": properties["asset"],
                "flag": flag,
                "reason": properties["reason"],
                "principal": properties["principal"],
            }))
            .map_err(|error| format!("trust flag intent encoding failed: {error}"))?;
            intents.push(MutationOutboxIntent {
                topic: TRUST_FLAG_TOPIC.to_string(),
                key: id.to_string(),
                payload,
                headers: BTreeMap::from([("flag".to_string(), flag.to_string())]),
            });
        }
    }
    Ok(intents)
}

/// The memory-event intent of every `MemoryEvent` node a `BatchUpdate` writes
/// (MEDULLA-DECISION-ENGINE-R073.6). The node is the event's own write; the intent is built here,
/// from the very method that commits it, so the event row and the change it announces share one
/// batch. The key is the subject id, the payload the msgpack of the event struct, and the headers
/// carry the `tenant` and the `event_kind`. A node naming a topic outside the three is refused.
pub(super) fn memory_event_intents(
    methods: &[medulla_protocol_types::protocol::Method],
) -> Result<Vec<MutationOutboxIntent>, String> {
    use {
        medulla_decision_statistical_types::memory_events::MEMORY_EVENT_LABEL,
        medulla_decision_statistical_types::memory_events::MEMORY_EVENT_TOPICS,
    };
    let mut intents = Vec::new();
    for method in methods {
        let medulla_protocol_types::protocol::Method::BatchUpdate { operations_msgpack } = method
        else {
            continue;
        };
        if !names_label(operations_msgpack, MEMORY_EVENT_LABEL) {
            continue;
        }
        let Ok(operations) = rmp_serde::from_slice::<Vec<serde_json::Value>>(operations_msgpack)
        else {
            continue;
        };
        for operation in operations {
            let properties = &operation["properties"];
            if operation["op"] != "upsert_node" || properties["type"] != MEMORY_EVENT_LABEL {
                continue;
            }
            let topic = properties["topic"].as_str().unwrap_or_default();
            if !MEMORY_EVENT_TOPICS.contains(&topic) {
                return Err(format!(
                    "MEMORY_EVENT_TOPIC_UNKNOWN: {topic:?} is not a memory event topic"
                ));
            }
            let payload: serde_json::Value =
                serde_json::from_str(properties["json"].as_str().unwrap_or_default())
                    .map_err(|error| format!("memory event payload is unreadable: {error}"))?;
            intents.push(MutationOutboxIntent {
                topic: topic.to_string(),
                key: properties["key"].as_str().unwrap_or_default().to_string(),
                payload: rmp_serde::to_vec_named(&payload)
                    .map_err(|error| format!("memory event intent encoding failed: {error}"))?,
                headers: BTreeMap::from([
                    (
                        "tenant".to_string(),
                        properties["tenant_scope"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    ),
                    (
                        "event_kind".to_string(),
                        properties["event_kind"]
                            .as_str()
                            .unwrap_or_default()
                            .to_string(),
                    ),
                ]),
            });
        }
    }
    Ok(intents)
}

/// The `memory_snapshot_synced` intent of every `SyncMemorySnapshotStore` in
/// `methods` that writes a row (MEDULLA-DURABLE-KERNEL-R085.4). It is built here,
/// from the very method that commits the head and revision rows, so the rows and
/// the intent share one batch. The payload is the request; the consumer reads the
/// committed head, never the payload, for the content it holds.
pub(super) fn memory_snapshot_intents(
    methods: &[medulla_protocol_types::protocol::Method],
) -> Result<Vec<MutationOutboxIntent>, String> {
    methods
        .iter()
        .filter_map(|method| match method {
            medulla_protocol_types::protocol::Method::SyncMemorySnapshotStore { request, plan }
                if !plan.writes.is_empty() =>
            {
                Some(
                    rmp_serde::to_vec_named(request.as_ref())
                        .map_err(|error| format!("memory snapshot intent encoding failed: {error}"))
                        .map(|payload| MutationOutboxIntent {
                            topic: medulla_protocol_types::mutation_batch::MEMORY_SNAPSHOT_TOPIC
                                .to_string(),
                            key: request.doc_id.as_str().to_string(),
                            payload,
                            headers: BTreeMap::from([(
                                "request_id".to_string(),
                                request.request_id.as_str().to_string(),
                            )]),
                        }),
                )
            }
            _ => None,
        })
        .collect()
}

pub(super) use medulla_protocol_types::mutation_batch::PROJECTION_TOPIC;

/// The digest of the tenant and the graph an event names itself by.
pub(super) fn scope_digest(tenant: &str, graph: &str) -> String {
    let mut digest = Sha256::new();
    digest.update(tenant.as_bytes());
    digest.update([0]);
    digest.update(graph.as_bytes());
    hex::encode(digest.finalize())
}

/// The wake-up of the projections for batch `batch_id`.
pub(super) fn projection_intent(
    batch_id: &str,
    payload: Vec<u8>,
    scope_digest: &str,
    actor: &str,
) -> MutationOutboxIntent {
    MutationOutboxIntent {
        topic: PROJECTION_TOPIC.to_string(),
        key: batch_id.to_string(),
        payload,
        // `actor` is the verified caller's fingerprint on EVERY batch this
        // module compiles, whichever ledger commits it. It is the single
        // source of caller attribution, so an owner-store batch — whose
        // `context.principal` must be the store's serving principal — loses
        // none, and a graph batch gains no second, divergent copy.
        headers: BTreeMap::from([
            ("scope_sha256".to_string(), scope_digest.to_string()),
            ("actor".to_string(), actor.to_string()),
        ]),
    }
}

/// `intent` with the graph it is of and the verified caller of its batch, whatever the sender wrote
/// there (MEDULLA-INCREMENTAL-VIEWS-R018.8). The two events whose readers take no header name
/// neither: the wake-up of the same batch does.
pub(super) fn signed(
    mut intent: MutationOutboxIntent,
    scope_digest: &str,
    actor: &str,
) -> MutationOutboxIntent {
    if intent.topic != medulla_protocol_types::mutation_batch::REPOSITORY_ENRICHMENT_PENDING_TOPIC {
        intent
            .headers
            .insert("scope_sha256".to_string(), scope_digest.to_string());
        intent
            .headers
            .insert("actor".to_string(), actor.to_string());
    }
    intent
}

/// The events that tell of what `methods` write, in the order of the batch.
pub(super) fn events_of_writes(
    methods: &[medulla_protocol_types::protocol::Method],
) -> Result<Vec<MutationOutboxIntent>, String> {
    let mut events = finance_alert_intents(methods)?;
    events.extend(memory_snapshot_intents(methods)?);
    events.extend(trust_flag_intents(methods)?);
    events.extend(memory_event_intents(methods)?);
    Ok(events)
}

/// Construct every intent before minting the envelope that covers their bytes.
pub(super) fn compiled_outbox(
    outbox_plan: CompiledOutbox,
    identity: &MutationScopeIdentity,
    summary: Vec<u8>,
    scope_digest: &str,
    actor: &str,
    batch_id: &str,
) -> Result<Vec<MutationOutboxIntent>, String> {
    // These events are no part of the identity of the request, so a caller cannot send them.
    if let Some(intent) = outbox_plan
        .extra
        .iter()
        .find(|intent| medulla_protocol_types::mutation_batch::is_engine_event(&intent.topic))
    {
        return Err(format!(
            "INVALID_ARGUMENT: only the engine adds an event of topic '{}'",
            intent.topic
        ));
    }
    // Every batch wakes the projection, also the one that ends a run: its rows change like those
    // of any other, and the RunEvent tells a run's subscribers, not the projection
    // (MEDULLA-INCREMENTAL-VIEWS-R018). For a fenced or repeated end the wake-up says nothing: the
    // committed result names no changed row.
    let mut outbox = vec![projection_intent(batch_id, summary, scope_digest, actor)];
    outbox.extend(
        outbox_plan
            .extra
            .into_iter()
            .map(|intent| signed(intent, scope_digest, actor)),
    );
    if let Some(input_digest) = outbox_plan.semantic_source_dirty_input {
        outbox.push(source_dirty_intent(identity, input_digest, batch_id)?);
    }
    Ok(outbox)
}

/// The typed source-dirty wakeup of batch `batch_id` in the scope of `identity`.
pub(super) fn source_dirty_intent(
    identity: &MutationScopeIdentity,
    input_digest: medulla_index_types::semantic_index::SemanticDigest,
    batch_id: &str,
) -> Result<MutationOutboxIntent, String> {
    let source_scope_digest = medulla_index_types::semantic_index::SemanticDigest::from_bytes(
        *identity.binding_digest().as_bytes(),
    );
    let intent = medulla_index_types::semantic_index::SemanticSourceDirtyIntent::new(
        source_scope_digest,
        input_digest,
    );
    Ok(MutationOutboxIntent {
        topic: medulla_index_types::semantic_index::SEMANTIC_SOURCE_DIRTY_TOPIC.to_string(),
        key: batch_id.to_string(),
        payload: intent.to_canonical_cbor().map_err(|error| {
            format!("semantic source-dirty intent encoding rejected: {error:?}")
        })?,
        headers: BTreeMap::new(),
    })
}

#[cfg(test)]
mod memory_event_tests {
    use super::*;
    use medulla_protocol_types::protocol::Method;
    use medulla_work_types::participant::ParticipantId;
    use {
        medulla_decision_statistical_types::claims::ClaimState,
        medulla_decision_statistical_types::claims::ObserverRef,
    };
    use {
        medulla_decision_statistical_types::memory_events::ClaimChanged,
        medulla_decision_statistical_types::memory_events::MemoryEvent,
    };

    fn batch_of(operations: Vec<serde_json::Value>) -> Method {
        Method::BatchUpdate {
            operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R073.6
    #[test]
    fn each_memory_change_emits_one_atomic_event() {
        let event = MemoryEvent::ClaimChanged(ClaimChanged {
            claim_id: "c1".into(),
            from: ClaimState::Proposed,
            to: ClaimState::Supported,
            subject: ParticipantId::new("ada").unwrap(),
            observer: ObserverRef::System,
        });
        let node = event.node_operation("t1", 7).unwrap();
        let other =
            serde_json::json!({"op": "upsert_node", "id": "n", "properties": {"type": "Other"}});
        // One memory event node, one intent, in the batch that writes the node.
        let intents = memory_event_intents(&[batch_of(vec![other.clone(), node.clone()])]).unwrap();
        assert_eq!(intents.len(), 1);
        assert_eq!(intents[0].topic, "memory.claim.changed");
        assert_eq!(intents[0].key, "ada");
        assert_eq!(intents[0].headers["tenant"], "t1");
        assert_eq!(intents[0].headers["event_kind"], "claim_changed");
        assert_eq!(intents[0], event.outbox_intent("t1").unwrap());
        // A batch without the node emits none.
        assert!(memory_event_intents(&[batch_of(vec![other])])
            .unwrap()
            .is_empty());
        // A node naming another topic refuses the whole batch.
        let mut foreign = node;
        foreign["properties"]["topic"] = serde_json::json!("memory.other");
        assert!(memory_event_intents(&[batch_of(vec![foreign])]).is_err());
    }
}
