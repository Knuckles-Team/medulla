//! The events of the engine in a batch somebody else finished (MEDULLA-INCREMENTAL-VIEWS-R018.3).

use super::finish_helpers::{
    events_of_writes, projection_intent, scope_digest, signed, source_dirty_intent,
};
use super::graph_source_dirty::{graph_source_dirty_input, SourceDirtyBasis};
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_protocol_types::mutation_batch::{
    identity_normalized_operations, is_engine_topic, is_listed_engine_topic, MutationBatch,
};

/// The events the engine adds to a graph batch of these operations. The caller they name is the
/// one the batch names, which the envelope is held to against the verified request.
fn engine_events(batch: &MutationBatch) -> Result<Vec<MutationOutboxIntent>, String> {
    let graph = batch
        .identity
        .scope()
        .graph_name()
        .ok_or_else(|| "INVALID_ARGUMENT: a change envelope names no graph".to_string())?
        .as_str();
    let tenant = batch.identity.tenant().as_str();
    let actor = crate::batch_compile::batch_actor(batch).unwrap_or_default();
    let payload = medulla_kernel::projection_wakeup::projection_payload_for_operations(
        &identity_normalized_operations(&batch.operations)?,
    )?;
    let digest = scope_digest(tenant, graph);
    let mut events = vec![projection_intent(&batch.batch_id, payload, &digest, actor)];
    let methods: Vec<_> = batch
        .operations
        .iter()
        .map(|operation| operation.method.clone())
        .collect();
    events.extend(
        events_of_writes(&methods)?
            .into_iter()
            .map(|event| signed(event, &digest, actor)),
    );
    if let Some(input) =
        graph_source_dirty_input(tenant, graph, &methods, &SourceDirtyBasis::Methods)
    {
        events.push(source_dirty_intent(
            &batch.identity,
            input,
            &batch.batch_id,
        )?);
    }
    Ok(events)
}

/// Refuse a finished batch whose events of the engine are not exactly those its operations give:
/// each of them once, whole and in order, and no other event under a topic of the engine. An event
/// of the caller names the caller and the graph, as the engine writes it on one it compiles.
pub fn require_engine_events(batch: &MutationBatch) -> Result<(), String> {
    let actor = crate::batch_compile::batch_actor(batch).unwrap_or_default();
    let graph = batch.identity.scope().graph_name();
    let digest = scope_digest(
        batch.identity.tenant().as_str(),
        graph.map_or("", |graph| graph.as_str()),
    );
    let named = |event: &&MutationOutboxIntent| {
        let header = |name: &str| event.headers.get(name).map(String::as_str);
        header("actor") == Some(actor) && header("scope_sha256") == Some(digest.as_str())
    };
    if !batch
        .outbox
        .iter()
        .filter(|event| !is_engine_topic(&event.topic))
        .all(|event| named(&event))
    {
        return Err(
            "INVALID_ARGUMENT: an event of the envelope does not name its sender and its graph"
                .to_string(),
        );
    }
    let expected = engine_events(batch)?;
    let mut sent = batch
        .outbox
        .iter()
        .filter(|event| is_engine_topic(&event.topic));
    for event in &expected {
        if sent.next() != Some(event) {
            return Err(refusal(&event.topic));
        }
    }
    sent.next()
        .map_or(Ok(()), |event| Err(refusal(&event.topic)))
}

fn refusal(topic: &str) -> String {
    // A topic the caller made up is not repeated.
    let topic = if is_listed_engine_topic(topic) {
        topic
    } else {
        "engine."
    };
    format!(
        "INVALID_ARGUMENT: the engine event '{topic}' of the envelope is not the one its \
         operations give"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::batch_compile::{compile_methods_with_outbox, CompileBatch};
    use medulla_protocol_types::protocol::Method;

    fn batch() -> MutationBatch {
        let own = MutationOutboxIntent {
            topic: "a-topic-of-the-caller".into(),
            key: "k".into(),
            payload: vec![1],
            headers: [("actor".to_string(), "somebody-else".to_string())].into(),
        };
        let write = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({"type": "Doc"}))
                .unwrap(),
        };
        compile_methods_with_outbox(
            CompileBatch {
                status_writer: medulla_types::edit_machine::StatusWriter::Caller,
                batch_id: "finished",
                request_id: 1,
                attempt_nonce: None,
                principal: Some("agent:finished"),
                tenant: "tenant-a",
                graph: "graph-a",
                placement_epoch: 0,
                idempotency_key: "finished",
                expected_graph_version: Some(0),
                fencing_token: None,
                created_at_ms: 1,
                default_surface: medulla_mutation_types::mutation_scope::MutationSurface::Graph,
                authoritative_state: None,
            },
            vec![write("doc:1"), write("doc:2")],
            vec![own],
        )
        .unwrap()
    }

    // spec: MEDULLA-INCREMENTAL-VIEWS-R018.3
    #[test]
    fn a_finished_batch_carries_the_engine_events_of_its_operations_and_no_other() {
        assert_eq!(require_engine_events(&batch()), Ok(()));
        type Forge = fn(&mut MutationBatch);
        let forged: [(&str, Forge); 12] = [
            ("a made-up name of the engine", |b| {
                b.outbox[1].topic = "medulla.doc:9".into();
            }),
            ("a made-up name of the engine's own", |b| {
                b.outbox[1].topic = "engine.doc:9".into();
            }),
            ("the follow-on work of another's index", |b| {
                b.outbox[1].topic = "repository.enrich.code".into();
            }),
            ("a flag nobody set", |b| {
                b.outbox[1].topic = "catalog.trust_flag".into();
            }),
            ("left out", |b| drop(b.outbox.remove(0))),
            ("sent twice", |b| {
                let first = b.outbox[0].clone();
                b.outbox.push(first);
            }),
            ("another payload", |b| b.outbox[0].payload.push(0)),
            ("another key", |b| b.outbox[0].key.push('x')),
            ("another graph", |b| {
                let digest = scope_digest("tenant-a", "graph-b");
                b.outbox[0].headers.insert("scope_sha256".into(), digest);
            }),
            ("one header more", |b| {
                let said = ("lowered_from".to_string(), "0".to_string());
                b.outbox[0].headers.extend([said]);
            }),
            ("the event of other rows, as many of them", |b| {
                b.operations.swap(0, 1);
            }),
            ("another topic of the engine", |b| {
                b.outbox[1].topic = "engine.run-event.v1".into();
            }),
        ];
        for (what, forge) in forged {
            let mut sent = batch();
            forge(&mut sent);
            let refused = require_engine_events(&sent).expect_err(what);
            assert!(refused.starts_with("INVALID_ARGUMENT: the engine event"));
            assert!(!refused.contains("doc:"), "{what}: {refused}");
        }
    }

    /// The caller's own event names the verified caller, whatever the draft said, and a finished
    /// batch that names somebody else is refused.
    // spec: MEDULLA-INCREMENTAL-VIEWS-R018.8
    #[test]
    fn an_event_of_the_caller_names_the_caller() {
        let compiled = batch();
        let actor = crate::batch_compile::batch_actor(&compiled).unwrap();
        assert_eq!(compiled.outbox[1].topic, "a-topic-of-the-caller");
        assert_eq!(compiled.outbox[1].headers["actor"], actor);
        for header in ["actor", "scope_sha256"] {
            let mut sent = batch();
            let own = &mut sent.outbox[1].headers;
            own.insert(header.into(), "somebody-else".into());
            assert!(require_engine_events(&sent).is_err(), "{header}");
            sent.outbox[1].headers.remove(header);
            assert!(require_engine_events(&sent).is_err(), "no {header}");
        }
    }
}
