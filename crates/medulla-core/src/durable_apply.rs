//! Canonical durable mutation classification and application — the medulla-core-level
//! half of the hoist described in `docs/architecture/unified-inprocess-engine.md`
//! §11 item 1 (`plans/pyengine/MEDULLA-PYENGINE-PLAN.md` §4.2).
//!
//! This used to live entirely at the facade (`src/mutation_apply.rs`), which sits
//! ABOVE `medulla-core` in the workspace DAG, so `crates/medulla-pyengine` (which depends on
//! `medulla-core` directly, one layer below where the facade's `EmbeddedEngine` sits, to
//! avoid a cycle) could never call it. The pieces that only touch `GraphCore` and
//! `medulla-core`'s own `broker` module move HERE, unchanged, so the facade
//! (`src/embedded.rs`'s `EmbeddedEngine`), WAL replay, the Raft state machine, AND
//! `medulla-pyengine` all share ONE implementation instead of drifting copies.
//!
//! **What did NOT move, and why (a real DAG constraint, not a style choice):** four
//! `Method` families' *application* genuinely requires a crate that sits ABOVE
//! `medulla-core` — `BatchUpdate` calls `medulla_graph_algos::algorithms::batch_update`
//! (`medulla-compute` depends on `medulla-core`, not the reverse: pulling it in here would
//! cycle the workspace DAG); `AddTriples`/`RemoveTriples`/`DropNamedGraph` call
//! `medulla_rdf::mapping`/`medulla_rdf::update` (same direction: `medulla-rdf` depends on
//! `medulla-core`); the mining/graphlearn write-back replay arms call
//! `crate::server::handlers::{mining,graphlearn}::replay` — `src/server` IS the
//! facade, the top of the DAG. Their four matching `is_durable_mutation` classifier
//! blocks (`modality-serving`/`rdf`/`mining`×4/`graphlearn`) stay in
//! `src/mutation_apply.rs` too, for a second, narrower reason: this crate's own
//! Cargo features would need `rdf`/`mining`/`graphlearn`/`modality-serving` entries
//! that forward from the ROOT `Cargo.toml` facade features (the way `broker` already
//! does — see `broker = ["medulla-core/broker", "medulla-types/broker"]` there) for the cfg
//! gates below to compile in lockstep with the facade's; that forwarding line lives
//! in a file this hoist does not own. `src/mutation_apply.rs` remains the thin,
//! facade-specific wrapper for exactly these DAG-forced arms — everything else
//! (the base graph-mutation set, plus `broker`, which medulla-core already re-exports as
//! `crate::broker`) is canonical HERE.
//!
//! Socket, embedded, and Raft execution all still share ONE deterministic
//! implementation for the set of methods classified here: a committed `Method`
//! produces the same graph state on every path.

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::{Method, MethodWriteFamily};

const MAX_DURABLE_PAYLOAD_BYTES: usize = 64 * 1024 * 1024;
const MAX_DURABLE_PAYLOAD_ITEMS: usize = 1_000_000;

fn decode_durable_payload<T: serde::de::DeserializeOwned>(bytes: &[u8]) -> Option<T> {
    medulla_types::msgpack::decode_bounded(
        bytes,
        medulla_types::msgpack::MsgpackLimits::new(
            MAX_DURABLE_PAYLOAD_BYTES,
            MAX_DURABLE_PAYLOAD_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .ok()
}

/// True for the methods (in the set this crate can classify without a crate above
/// it in the DAG) whose effect must survive a crash in the authoritative store.
///
/// `src/mutation_apply.rs::is_durable_mutation` calls this for the base+`broker`
/// set and adds its own DAG-forced `modality-serving`/`rdf`/`mining`/`graphlearn`
/// checks on top — see this module's doc comment for exactly why those four stay
/// there.
pub fn is_durable_mutation(m: &Method) -> bool {
    // Message-broker admin + publish (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges),
    // broker policy extensions (CONCEPT:MEDULLA-KG.compute.dead-letter-queues..280),
    // streams (CONCEPT:MEDULLA-KG.compute.replayable-append-log), publisher-confirm /
    // consumer-ack (CONCEPT:MEDULLA-KG.compute.publisher-confirms-consumer-qos) and the
    // idempotent producer (CONCEPT:MEDULLA-KG.ingest.broker-reject-publish) each mutate
    // control-graph nodes deterministically from explicit args (caller `now_ms` +
    // durable counters), so `apply` below re-runs the SAME broker fn over the same
    // pre-image. Pure stream reads are not members of the family and are not logged.
    // Embedding write (CONCEPT:MEDULLA-KG.compute.semantic-search): mutates the
    // per-graph `semantic_store` (HNSW index) — classified a write by
    // `access::requires_write` but previously missing here (MEDULLA-P0-3), so an
    // acknowledged embedding write was lost on crash. `apply` below re-runs the
    // SAME deterministic upsert over the same pre-image.
    //
    // Agent-memory / scene-graph / trajectory mutations
    // (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller): each writes durable nodes/edges
    // via an medulla-core primitive whose generated ids derive deterministically from
    // sorted inputs / node-count / step ordinals and whose only clock is the
    // EXPLICIT caller `now_ms`, so `apply` re-runs the SAME primitive over the same
    // pre-image and reproduces byte-identical state (mirrors the MEDULLA-276..284 broker
    // precedent). The paired READ variants are recomputable ⇒ not logged.
    matches!(
        m.write_family(),
        Some(
            MethodWriteFamily::GraphElement
                | MethodWriteFamily::WorkItemLease
                | MethodWriteFamily::MemoryScene
                | MethodWriteFamily::Broker
        )
    ) || matches!(
        m,
        Method::ClaimNext { .. }
            | Method::ClearGraph
            | Method::AddEmbedding { .. }
            | Method::DeclareEmbeddingSpace { .. }
    )
}

/// Apply one durable mutation (from the base+`broker` set — see this module's doc
/// comment) to a graph core. Falls through with no effect for anything outside that
/// set (`BatchUpdate`/`rdf`/`mining`/`graphlearn`) — `src/mutation_apply.rs::apply`
/// handles those DAG-forced arms itself and delegates everything else here.
///
/// This is HALF of the single canonical "durable Method → GraphCore mutation" path
/// (the DAG-reachable half): durable log replay and the Raft state machine both
/// reach it (via the facade wrapper), so a committed Raft log entry applies
/// BYTE-IDENTICALLY to how a replayed durable mutation does. Deterministic
/// (replaying the same Method over the same pre-image yields the same state), which
/// is the Raft state-machine contract.
///
/// A committed `Batch` re-runs the same operations in order over the same pre-image (the one
/// shared `batch_apply`). A read fault on replay means the replaying store cannot reproduce
/// the committed history, so it is returned as a [`ReplayDivergence`] for the caller to
/// surface; it is never dropped.
pub fn apply(core: &GraphCore, m: &Method) -> Result<(), ReplayDivergence> {
    if let Method::Batch { operations } = m {
        return crate::batch_apply::apply_batch_operations(core, operations)
            .map(|_| ())
            .map_err(|error| ReplayDivergence {
                method: "Batch",
                detail: error.message(),
            });
    }
    if apply_base_graph(core, m) {
        return Ok(());
    }
    if apply_argument_map(core, m) {
        return Ok(());
    }
    if apply_retrieval_feedback(core, m) {
        return Ok(());
    }
    if apply_broker_exchange(core, m) {
        return Ok(());
    }
    if apply_broker_streams(core, m) {
        return Ok(());
    }
    if apply_agent_bus(core, m) {
        return Ok(());
    }
    if apply_memory_snapshot(core, m) {
        return Ok(());
    }
    let _ = apply_memory(core, m);
    Ok(())
}

/// A committed mutation faulted when replay re-ran it (registered code `REPLAY_DIVERGED`).
/// The replaying store refuses to continue: its state would silently differ from the
/// committed history.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReplayDivergence {
    /// The served method whose replay faulted.
    pub method: &'static str,
    /// What faulted, with the operation index.
    pub detail: String,
}

impl ReplayDivergence {
    /// The registered wire code, then the detail.
    pub fn message(&self) -> String {
        format!(
            "REPLAY_DIVERGED: replaying committed {} faulted: {}",
            self.method, self.detail
        )
    }
}

impl std::fmt::Display for ReplayDivergence {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message())
    }
}

impl std::error::Error for ReplayDivergence {}

/// Memory snapshot rows (MEDULLA-DURABLE-KERNEL-R085.4): the logged method
/// carries the plan the router built from the graph handler's decision, so
/// replay writes the same rows verbatim and decides nothing.
fn apply_memory_snapshot(core: &GraphCore, m: &Method) -> bool {
    let Method::SyncMemorySnapshotStore { plan, .. } = m else {
        return false;
    };
    crate::memory_snapshot::apply_plan(core, plan);
    true
}

/// Agent bus roster rows (MEDULLA-DURABLE-KERNEL-R095.1001): the logged method
/// carries the engine-stamped tenant, principal and request clock, so replay
/// rebuilds the same participant node byte for byte.
fn apply_agent_bus(core: &GraphCore, m: &Method) -> bool {
    use medulla_work_types::agent_bus::{participant_node_id, BusParticipant};
    match m {
        Method::BusRegister {
            participant,
            principal,
        } => {
            core.add_node(
                participant_node_id(&participant.session_ref),
                participant.to_node_props(principal),
            );
            true
        }
        Method::BusHeartbeat {
            session_ref,
            now_ms,
            ..
        } => {
            let id = participant_node_id(session_ref);
            if let Some(props) = core
                .get_node_properties(&id)
                .and_then(|bytes| BusParticipant::heartbeat_props(&bytes, *now_ms))
            {
                core.add_node(id, props);
            }
            true
        }
        _ => false,
    }
}

fn apply_base_graph(core: &GraphCore, m: &Method) -> bool {
    apply_base_nodes(core, m) || apply_base_edges(core, m) || apply_base_embedding(core, m)
}

fn apply_base_nodes(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => core.add_node(node_id.clone(), properties_msgpack.clone()),
        Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => {
            let _ = core.create_node_if_absent(node_id.clone(), properties_msgpack.clone());
        }
        Method::RemoveNode { node_id } => core.remove_node(node_id.clone()),
        Method::CompareAndSetNodeFields {
            node_id,
            conditions_msgpack,
            updates_msgpack,
        } => {
            // Deterministic replay: decode the blobs and re-run the CAS. Replaying
            // over the same pre-image yields the same outcome; the bool is ignored.
            if let (Some(conditions), Some(updates)) = (
                decode_durable_payload::<serde_json::Map<String, serde_json::Value>>(
                    conditions_msgpack,
                ),
                decode_durable_payload::<serde_json::Map<String, serde_json::Value>>(
                    updates_msgpack,
                ),
            ) {
                let _ = core.compare_and_set_fields(node_id, &conditions, &updates);
            }
        }
        Method::ClaimNext {
            label,
            updates_msgpack,
        } => {
            // Deterministic replay (CONCEPT:MEDULLA-KG.compute.atomically-claim-oldest-pending): re-run the same oldest-pending
            // pick + CAS over identical state. `updates` carries no clock, so the
            // claimed node + merged marker are reproduced byte-identically; the
            // returned node id is ignored on replay.
            if let Some(updates) = decode_durable_payload::<
                serde_json::Map<String, serde_json::Value>,
            >(updates_msgpack)
            {
                let _ = core.claim_next_fields(label, &updates);
            }
        }
        _ => handled = false,
    }
    handled
}

fn apply_base_edges(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => {
            let _ = core.add_edge(
                source_id.clone(),
                target_id.clone(),
                properties_msgpack.clone(),
            );
        }
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => core.remove_edge_scoped(
            source_id.clone(),
            target_id.clone(),
            relationship.as_deref(),
        ),
        // Deterministic replay (KG-2.251): re-close the same window / re-supersede.
        // Idempotent — replaying over the already-closed pre-image is a no-op.
        Method::InvalidateEdge {
            source_id,
            target_id,
            relationship,
            invalid_at,
            tx_now,
        } => {
            let _ = core.invalidate_edge(source_id, target_id, relationship, *invalid_at, *tx_now);
        }
        Method::SupersedeEdge {
            source_id,
            target_id,
            properties_msgpack,
            prior_source,
            prior_target,
            prior_relationship,
            valid_at,
            tx_now,
        } => {
            let _ = core.supersede_edge(
                source_id.clone(),
                target_id.clone(),
                properties_msgpack.clone(),
                prior_source,
                prior_target,
                prior_relationship,
                *valid_at,
                *tx_now,
            );
        }
        Method::ClearGraph => core.clear(),
        _ => handled = false,
    }
    handled
}

fn apply_base_embedding(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        // Deterministic replay: the embedding upsert has no clock/randomness, so
        // re-running it over the same pre-image reproduces the identical vector.
        // `apply` is void-returning (a best-effort replay applier, matching the
        // `BatchUpdate` arm's own convention in `src/mutation_apply.rs`) so a
        // rejection can't propagate — but unlike that pre-existing `let _ =`, this is
        // logged: a mismatch here means a pre-validated durable write is being
        // replayed with the WRONG dimension, which should never happen and is worth
        // surfacing (CONCEPT:MEDULLA-KG.compute.rank-dim-mismatch-guard, BUG-007) rather
        // than silently discarding it.
        Method::AddEmbedding { node_id, embedding } => {
            if let Err(error) = core
                .semantic_store
                .write()
                .add_embedding(node_id.clone(), embedding.clone())
            {
                tracing::warn!(
                    node_id = node_id.as_str(),
                    %error,
                    "AddEmbedding replay rejected — the durable pre-image had an unexpected dimension"
                );
            }
        }
        // MEDULLA-FEDERATED-QUERY-R039.1.7: replaying the declaration is the same pure
        // `declare_space` the live apply ran, so it reproduces the same semantic store row.
        Method::DeclareEmbeddingSpace {
            space,
            replace_vectors,
        } => {
            if let Err(error) = core.semantic_store.write().declare(space, *replace_vectors) {
                tracing::warn!(
                    digest = space.digest.as_str(),
                    %error,
                    "DeclareEmbeddingSpace replay rejected"
                );
            }
        }
        _ => handled = false,
    }
    handled
}

/// Argument-map upsert (MEDULLA-FEDERATED-QUERY-R700.3): deterministic replay
/// of the one atomic batch the staged gateway committed. The logged method
/// already carries a validated map — `ArgumentMap::checked` is pure
/// validation, and a refused map commits nothing — so replay is a plain
/// re-run over the same pre-image: drop the prior projection, then write the
/// `ArgumentMap` node, its `AifNode` projections and `AIF_EDGE`
/// relationships in logged order (same ids/property shapes as the
/// serving-side handler in `medulla-h-graph` `graph_ops::argument_map`).
fn apply_argument_map(core: &GraphCore, m: &Method) -> bool {
    let Method::ArgumentMapPut { map_id, map } = m else {
        return false;
    };
    let map_node = format!("argument_map:{map_id}");
    let aif_node = |aif_id: &str| format!("aif_node:{map_id}:{aif_id}");
    // The map stays whose it is: each row built anew keeps the access keys of the stored one.
    let access = core.get_node_properties(&map_node);
    let row = |mut props: serde_json::Value| {
        if let Some(props) = props.as_object_mut() {
            medulla_graph_core::rls::carry_access(access.as_deref(), props);
        }
        rmp_serde::to_vec_named(&props).unwrap_or_default()
    };
    if let Some(blob) = access.as_deref() {
        if let Ok(props) = medulla_types::msgpack::decode_property_object(blob) {
            if let Some(json_text) = props
                .get("json")
                .and_then(|value| value.as_str())
                .map(str::to_owned)
            {
                if let Ok(previous) = serde_json::from_str::<
                    medulla_result_types::argument_map::ArgumentMap,
                >(&json_text)
                {
                    for node in &previous.nodes {
                        core.remove_node(aif_node(&node.node_id));
                    }
                }
            }
        }
    }
    core.remove_node(map_node.clone());
    let json = match serde_json::to_string(map) {
        Ok(json) => json,
        Err(error) => {
            tracing::warn!(
                map_id = map_id.as_str(),
                %error,
                "ArgumentMapPut replay: map encoding failed"
            );
            return true;
        }
    };
    let map_props = serde_json::json!({
        "type": "ArgumentMap",
        "map_id": map_id,
        "json": json,
    });
    core.add_node(map_node.clone(), row(map_props));
    for node in &map.nodes {
        let props = serde_json::json!({
            "type": "AifNode",
            "aif_id": node.node_id,
            "kind": node.kind,
            "text": node.text,
        });
        core.add_node(aif_node(&node.node_id), row(props));
    }
    for edge in &map.edges {
        let props = serde_json::json!({
            "relationship": "AIF_EDGE",
            "edge_id": edge.edge_id,
        });
        let _ = core.add_edge(
            aif_node(&edge.from_id),
            aif_node(&edge.to_id),
            rmp_serde::to_vec_named(&props).unwrap_or_default(),
        );
    }
    true
}

/// Retrieval feedback record (MEDULLA-FEDERATED-QUERY-R705.3): replay rebuilds the one
/// `RetrievalFeedback` node from the logged, stamped method, with the id and properties
/// the serving handler wrote (`RetrievalFeedback::node_id`, `node_properties`). An
/// unstamped method was never committed, so it applies nothing.
fn apply_retrieval_feedback(core: &GraphCore, m: &Method) -> bool {
    let Method::RetrievalFeedbackRecord {
        document_ref,
        kind,
        weight,
        stamp,
    } = m
    else {
        return false;
    };
    let Some(stamp) = stamp else {
        return true;
    };
    let event = medulla_result_types::feedback_event::RetrievalFeedback::from_record(
        document_ref,
        *kind,
        *weight,
        stamp,
    );
    match event.node_id() {
        Ok(id) => {
            core.remove_node(id.clone());
            core.add_node(
                id,
                rmp_serde::to_vec_named(&event.node_properties()).unwrap_or_default(),
            );
        }
        Err(error) => {
            tracing::warn!(%error, "RetrievalFeedbackRecord replay: node id failed");
        }
    }
    true
}

#[cfg(feature = "broker")]
fn apply_broker_exchange(core: &GraphCore, m: &Method) -> bool {
    apply_broker_admin(core, m) || apply_broker_queue(core, m)
}

#[cfg(not(feature = "broker"))]
fn apply_broker_exchange(_core: &GraphCore, _m: &Method) -> bool {
    false
}

#[cfg(feature = "broker")]
fn apply_broker_admin(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        // Message-broker replay (CONCEPT:MEDULLA-KG.compute.message-broker-exchanges): re-run the SAME broker fn. Routing
        // reads the (already-replayed) bindings and the seq comes from the durable
        // counter node, so message nodes are reproduced byte-identically; results are
        // ignored on replay.
        #[cfg(feature = "broker")]
        Method::DeclareExchange { exchange, kind } => {
            if let Some(k) = crate::broker::ExchangeKind::parse(kind) {
                let _ = crate::broker::declare_exchange(core, exchange, k);
            }
        }
        #[cfg(feature = "broker")]
        Method::DeleteExchange { exchange } => {
            let _ = crate::broker::delete_exchange(core, exchange);
        }
        #[cfg(feature = "broker")]
        Method::BindQueue {
            exchange,
            queue,
            routing_key,
        } => crate::broker::bind_queue(core, exchange, queue, routing_key),
        #[cfg(feature = "broker")]
        Method::UnbindQueue {
            exchange,
            queue,
            routing_key,
        } => {
            let _ = crate::broker::unbind_queue(core, exchange, queue, routing_key);
        }
        #[cfg(feature = "broker")]
        Method::Publish {
            exchange,
            routing_key,
            payload,
        } => {
            let _ = crate::broker::publish(core, exchange, routing_key, payload);
        }
        _ => handled = false,
    }
    handled
}

#[cfg(feature = "broker")]
fn apply_broker_queue(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        // Broker policy extensions (CONCEPT:MEDULLA-KG.compute.dead-letter-queues..280): re-run the SAME broker fn
        // with the SAME explicit args. Routing reads (already-replayed) bindings, seq
        // comes from the durable counter, and `now_ms` is logged — so the message /
        // dead-letter / claim state is reproduced byte-identically. Results ignored.
        #[cfg(feature = "broker")]
        Method::DeclareQueue {
            queue,
            dl_exchange,
            dl_routing_key,
            max_delivery_count,
            message_ttl_ms,
            queue_expiry_ms,
            max_priority,
        } => {
            let policy = crate::broker::QueuePolicy {
                dl_exchange: dl_exchange.clone(),
                dl_routing_key: dl_routing_key.clone(),
                max_delivery_count: *max_delivery_count,
                message_ttl_ms: *message_ttl_ms,
                queue_expiry_ms: *queue_expiry_ms,
                max_priority: *max_priority,
            };
            crate::broker::declare_queue(core, queue, &policy);
        }
        #[cfg(feature = "broker")]
        Method::PublishEx {
            exchange,
            routing_key,
            payload,
            priority,
            delay_ms,
            ttl_ms,
            now_ms,
        } => {
            let _ = crate::broker::publish_ex(
                core,
                exchange,
                routing_key,
                payload,
                *priority,
                *delay_ms,
                *ttl_ms,
                *now_ms,
            );
        }
        #[cfg(feature = "broker")]
        Method::BrokerConsume {
            queue,
            group,
            consumer,
            now_ms,
            lease_ms,
            prefetch,
        } => {
            let _ = crate::broker::broker_consume(
                core, queue, group, consumer, *now_ms, *lease_ms, *prefetch,
            );
        }
        #[cfg(feature = "broker")]
        Method::BrokerAck {
            queue,
            node_id,
            consumer,
            now_ms,
        } => {
            // A log of a release whose acks named no consumer: the ack was accepted then, so it
            // is applied for the recorded claimant.
            if consumer.is_empty() {
                crate::broker::replay_unnamed_ack(core, queue, node_id);
            } else {
                let _ =
                    crate::broker::broker_ack(core, queue, node_id, consumer, now_ms.unwrap_or(0));
            }
        }
        #[cfg(feature = "broker")]
        Method::BrokerReject {
            queue,
            node_id,
            requeue,
            now_ms,
        } => {
            let _ = crate::broker::broker_reject(core, queue, node_id, *requeue, *now_ms);
        }
        #[cfg(feature = "broker")]
        Method::SweepExpired { now_ms } => {
            let _ = crate::broker::sweep_expired(core, *now_ms);
        }
        _ => handled = false,
    }
    handled
}

#[cfg(feature = "broker")]
fn apply_broker_streams(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        // Streams (CONCEPT:MEDULLA-KG.compute.replayable-append-log) + confirms/acks (CONCEPT:MEDULLA-KG.compute.publisher-confirms-consumer-qos): re-run the SAME
        // broker fn with the SAME explicit args. Offsets/tags come from durable counter
        // nodes and `now_ms` is logged, so message / commit / tag state is reproduced
        // byte-identically. Results are ignored on replay.
        #[cfg(feature = "broker")]
        Method::StreamDeclare {
            stream,
            max_messages,
            max_age_ms,
        } => {
            let retention = crate::broker::StreamRetention {
                max_messages: *max_messages,
                max_age_ms: *max_age_ms,
            };
            crate::broker::declare_stream(core, stream, &retention);
        }
        #[cfg(feature = "broker")]
        Method::StreamPublish {
            stream,
            payload,
            now_ms,
        } => {
            let _ = crate::broker::stream_publish(core, stream, payload, *now_ms);
        }
        #[cfg(feature = "broker")]
        Method::StreamTrim { stream, now_ms } => {
            let _ = crate::broker::stream_trim(core, stream, *now_ms);
        }
        #[cfg(feature = "broker")]
        Method::StreamCommitOffset {
            stream,
            group,
            offset,
        } => {
            crate::broker::commit_offset(core, stream, group, *offset);
        }
        #[cfg(feature = "broker")]
        Method::PublishConfirmed {
            exchange,
            routing_key,
            payload,
            priority,
            delay_ms,
            ttl_ms,
            now_ms,
        } => {
            let _ = crate::broker::publish_confirmed(
                core,
                exchange,
                routing_key,
                payload,
                *priority,
                *delay_ms,
                *ttl_ms,
                *now_ms,
            );
        }
        // Idempotent producer (CONCEPT:MEDULLA-KG.ingest.broker-reject-publish): re-run the SAME publish with the SAME
        // producer_id/seq over the same pre-image — a first apply records the mark +
        // enqueues; a replay of an already-recorded seq is a no-op duplicate. Result
        // ignored.
        #[cfg(feature = "broker")]
        Method::PublishIdempotent {
            exchange,
            routing_key,
            payload,
            producer_id,
            seq,
            priority,
            delay_ms,
            ttl_ms,
            now_ms,
        } => {
            let _ = crate::broker::publish_idempotent(crate::broker::IdempotentPublishRequest {
                core,
                exchange,
                routing_key,
                payload,
                producer_id: producer_id.as_deref(),
                seq: *seq,
                priority: *priority,
                delay_ms: *delay_ms,
                ttl_ms: *ttl_ms,
                now_ms: *now_ms,
            });
        }
        #[cfg(feature = "broker")]
        Method::BrokerAckTag {
            delivery_tag,
            consumer,
            now_ms,
        } => {
            let _ =
                crate::broker::broker_ack_tag(core, *delivery_tag, consumer, now_ms.unwrap_or(0));
        }
        #[cfg(feature = "broker")]
        Method::BrokerNackTag {
            delivery_tag,
            consumer,
            requeue,
            now_ms,
        } => {
            let _ =
                crate::broker::broker_nack_tag(core, *delivery_tag, consumer, *requeue, *now_ms);
        }
        #[cfg(feature = "broker")]
        Method::BrokerRenewTag {
            delivery_tag,
            consumer,
            now_ms,
            lease_ms,
        } => {
            let _ =
                crate::broker::broker_renew_tag(core, *delivery_tag, consumer, *now_ms, *lease_ms);
        }
        _ => handled = false,
    }
    handled
}

#[cfg(not(feature = "broker"))]
fn apply_broker_streams(_core: &GraphCore, _m: &Method) -> bool {
    false
}

fn apply_memory(core: &GraphCore, m: &Method) -> bool {
    apply_memory_episodic(core, m)
        || apply_memory_maintenance(core, m)
        || apply_memory_scene(core, m)
        || apply_memory_trajectory(core, m)
}

fn apply_memory_episodic(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        // Agent-memory / scene-graph / trajectory replay (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller): re-run the
        // SAME medulla-core primitive with the SAME explicit args over the same pre-image.
        // Every generated id derives deterministically (sorted inputs / monotonic
        // node-count / step ordinal) and the only clock is the logged `now_ms`, so the
        // node/edge state is reproduced byte-identically. Results are ignored on replay.
        Method::CreateSummaryNode {
            level,
            child_ids,
            props_msgpack,
        } => {
            if let Some(props) = durable_json_object(props_msgpack) {
                let _ = core.create_summary_node(*level, child_ids, props);
            }
        }
        Method::Consolidate {
            episodic_ids,
            semantic_props_msgpack,
            ..
        } => {
            if let Some(props) = durable_json_object(semantic_props_msgpack) {
                let _ = core.consolidate(episodic_ids, props);
            }
        }
        Method::Reinforce {
            node_id,
            now_ms,
            weight,
        } => {
            let _ = core.reinforce(node_id, *now_ms, *weight);
        }
        Method::DecayNode {
            node_id,
            now_ms,
            half_life_ms,
        } => {
            let _ = core.decay_node(node_id, *now_ms, *half_life_ms);
        }
        Method::DecayMemories {
            now_ms,
            half_life_ms,
            ids,
        } => {
            let _ = core.decay_memories(*now_ms, *half_life_ms, ids);
        }
        _ => handled = false,
    }
    handled
}

fn apply_memory_maintenance(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        Method::EvictBelow {
            ids,
            threshold,
            delete,
        } => {
            let _ = core.evict_below(ids, *threshold, *delete);
        }
        Method::Maintain {
            ids,
            now_ms,
            half_life_ms,
            evict_threshold,
            delete,
        } => {
            let _ = core.maintain(ids, *now_ms, *half_life_ms, *evict_threshold, *delete);
        }
        _ => handled = false,
    }
    handled
}

fn apply_memory_scene(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        Method::AddSceneObject {
            pose_msgpack,
            parent,
        } => {
            if let Some(pose) = durable_pose(pose_msgpack) {
                let _ = core.add_scene_object(&pose, parent.as_deref());
            }
        }
        Method::SetPose {
            node_id,
            pose_msgpack,
        } => {
            if let Some(pose) = durable_pose(pose_msgpack) {
                let _ = core.set_pose(node_id, &pose);
            }
        }
        Method::Reparent {
            node_id,
            new_parent,
        } => {
            let _ = core.reparent(node_id, new_parent.as_deref());
        }
        _ => handled = false,
    }
    handled
}

fn apply_memory_trajectory(core: &GraphCore, m: &Method) -> bool {
    let mut handled = true;
    match m {
        Method::StartTrajectory { props_msgpack } => {
            if let Some(props) = durable_json_object(props_msgpack) {
                let _ = core.start_trajectory(props);
            }
        }
        Method::AppendStep {
            traj_id,
            action_msgpack,
            reward,
            state_ref,
            next_state_ref,
            t,
        } => {
            if let Some(action) = decode_durable_payload::<serde_json::Value>(action_msgpack) {
                let _ = core.append_step(
                    traj_id,
                    action,
                    *reward,
                    state_ref.as_deref(),
                    next_state_ref.as_deref(),
                    *t,
                );
            }
        }
        _ => handled = false,
    }
    handled
}

/// Decode a MessagePack-encoded JSON object blob for canonical replay (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller). A
/// malformed or non-object bytes fail closed so corrupted durable state cannot be
/// replayed as a different mutation with silently-empty properties.
fn durable_json_object(blob: &[u8]) -> Option<serde_json::Map<String, serde_json::Value>> {
    match decode_durable_payload::<serde_json::Value>(blob) {
        Some(serde_json::Value::Object(object)) => Some(object),
        _ => None,
    }
}

/// Decode a MessagePack-encoded pose blob for canonical replay (CONCEPT:MEDULLA-KG.memory.medulla-batch-decay-caller/MEDULLA-087).
/// `None` only if the blob is not a decodable JSON object — matching the dispatch
/// handler's `decode_pose` so replay reconstructs the identical scene node.
fn durable_pose(blob: &[u8]) -> Option<medulla_graph_core::scene::Pose> {
    let val = decode_durable_payload::<serde_json::Value>(blob)?;
    medulla_graph_core::scene::Pose::from_json(&val)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Representative spread proving the hoisted classifier gives the SAME answers
    // the pre-hoist `src/mutation_apply.rs::is_durable_mutation` gave for these
    // variants (they are byte-for-byte the same match arms, just relocated) —
    // §4.2's "identical answers" test requirement for the base+broker set this
    // module now owns.
    #[test]
    fn base_graph_mutations_are_durable() {
        assert!(is_durable_mutation(&Method::AddNode {
            node_id: "n1".into(),
            properties_msgpack: vec![],
        }));
        assert!(is_durable_mutation(&Method::RemoveNode {
            node_id: "n1".into(),
        }));
        assert!(is_durable_mutation(&Method::AddEdge {
            source_id: "a".into(),
            target_id: "b".into(),
            properties_msgpack: vec![],
        }));
        assert!(is_durable_mutation(&Method::ClearGraph));
        assert!(is_durable_mutation(&Method::BatchUpdate {
            operations_msgpack: vec![],
        }));
        assert!(is_durable_mutation(&Method::AddEmbedding {
            node_id: "n1".into(),
            embedding: vec![0.0, 1.0],
        }));
    }

    #[test]
    fn reads_are_never_durable() {
        assert!(!is_durable_mutation(&Method::HasNode {
            node_id: "n1".into(),
        }));
        assert!(!is_durable_mutation(&Method::GetNodeProperties {
            node_id: "n1".into(),
        }));
        assert!(!is_durable_mutation(&Method::NodeCount));
    }

    #[cfg(feature = "broker")]
    #[test]
    fn broker_mutations_are_durable() {
        assert!(is_durable_mutation(&Method::DeclareExchange {
            exchange: "ex".into(),
            kind: "direct".into(),
        }));
        assert!(is_durable_mutation(&Method::Publish {
            exchange: "ex".into(),
            routing_key: "rk".into(),
            payload: vec![],
        }));
    }

    // `apply` proof: AddNode actually mutates the core (in-memory half only — this
    // crate has no redb wiring; the facade's `EmbeddedEngine` close/reopen test
    // covers the durable-to-disk half end-to-end, see
    // `tests/durable_apply_hoist_roundtrip.rs`).
    #[test]
    fn apply_add_node_then_remove_node_round_trips_in_memory() {
        let core = GraphCore::new();
        apply(
            &core,
            &Method::AddNode {
                node_id: "n1".into(),
                properties_msgpack: rmp_serde::to_vec(&serde_json::json!({})).unwrap(),
            },
        )
        .unwrap();
        assert!(core.has_node("n1"));
        apply(
            &core,
            &Method::RemoveNode {
                node_id: "n1".into(),
            },
        )
        .unwrap();
        assert!(!core.has_node("n1"));
    }

    // `apply`'s unhandled-here arms (BatchUpdate needs `medulla-compute`) must stay a
    // silent no-op, exactly like the pre-hoist code's final `_ => {}` — proving
    // `src/mutation_apply.rs::apply`'s delegate-by-default design is safe: calling
    // this function on a Method it doesn't own never panics and never partially
    // mutates the core.
    #[test]
    fn apply_is_a_no_op_for_methods_it_does_not_own() {
        let core = GraphCore::new();
        apply(
            &core,
            &Method::BatchUpdate {
                operations_msgpack: vec![],
            },
        )
        .unwrap();
        assert_eq!(core.node_count(), 0);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R700.3
    #[test]
    fn a_map_put_again_stays_whose_it_is() {
        use medulla_result_types::argument_map::{AifNode, ArgumentMap};
        let core = GraphCore::new();
        let put = |text: &str| Method::ArgumentMapPut {
            map_id: "m".into(),
            map: ArgumentMap {
                nodes: vec![AifNode {
                    node_id: "a".into(),
                    text: text.into(),
                    kind: "I".into(),
                }],
                edges: vec![],
            },
        };
        let row = |id: &str| {
            let stored = core.get_node_properties(id).unwrap();
            medulla_types::msgpack::decode_property_object(&stored).unwrap()
        };
        apply(&core, &put("first")).unwrap();
        assert!(!row("argument_map:m").contains_key("_owner_id"));

        let mut owned = row("argument_map:m");
        owned.insert("_owner_id".into(), "usr:alice".into());
        owned.insert("_shared_scope".into(), "org".into());
        core.add_node(
            "argument_map:m".into(),
            rmp_serde::to_vec_named(&owned).unwrap(),
        );
        apply(&core, &put("second")).unwrap();
        for id in ["argument_map:m", "aif_node:m:a"] {
            assert_eq!(row(id)["_owner_id"], "usr:alice", "{id}");
            assert_eq!(row(id)["_shared_scope"], "org", "{id}");
        }
        assert_eq!(row("aif_node:m:a")["text"], "second");
    }
}
