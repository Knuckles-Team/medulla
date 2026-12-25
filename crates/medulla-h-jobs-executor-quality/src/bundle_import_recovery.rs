//! The recovery pass of knowledge-bundle imports (MEDULLA-DURABLE-KERNEL-R877.3).
//!
//! An import writes one `BundleImport` record in the control graph in the `importing` state before
//! it creates any target graph, naming the agent that imports. Each graph it creates carries the
//! marker of the import on its durable registry row, so `check_graph_access` hides it from every
//! read. When everything is written the record says `written`, the markers go, and the record
//! becomes `ready`. A process that stopped in between leaves the record open and the marked graphs
//! hidden, also after a restart, because the marker is loaded with the registry.
//!
//! This pass, run by the leader tick, ends the open records whose lease has lapsed, as the agent
//! each names, the originator MEDULLA-PLACEMENT-R790.3 gives this actor, and with the rights that
//! agent has now. It judges each graph by itself: only one that carries the marker of this import
//! is deleted or made readable. The marker is written right after the graph, so a crash between
//! the two leaves an empty graph without it; that one stays and is named on the record. The clock
//! is an input.

use std::sync::Arc;

use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::importing;
use medulla_types::knowledge_bundle::{
    ImportEvent, ImportRecord, ImportState, LeftGraph, IMPORT_NODE_TYPE,
};
use serde_json::Value;
use tokio::sync::RwLock;

/// The engine's own recovery name: the session key prefix.
const SERVICE: &str = "bundle-recovery";

/// The acting host the recovery's captured contexts record (MEDULLA-PLACEMENT-R790.3):
/// the engine's own recovery actor, beside the import's originator as the principal.
const RECOVERY_RUNNER: &str = "engine:bundle-recovery";

/// A verified context for the recovery pass: the import's own recorded principal — the
/// originator the Bundle-import-recovery row names — under the authority record captured
/// for it, minted the way the job runner mints a job's context. No fixed service actor is
/// minted and no standing grant is provisioned: the recovery acts as the importer whose
/// import never finished, holding exactly the scopes the row gives it.
async fn originator_context(
    state: &Arc<RwLock<ServerState>>,
    record: &ImportRecord,
    session: String,
) -> Result<VerifiedRequestContext, String> {
    let scopes = medulla_jobs::actor_authority::BUNDLE_IMPORT_RECOVERY_SCOPES;
    let without_sign_in = {
        let state = state.read().await;
        state
            .local_anonymous
            .then(|| state.isolation.registered_agent_ids())
    };
    if let Some(registered) = without_sign_in {
        return VerifiedRequestContext::without_sign_in(
            &record.principal,
            &registered,
            &record.tenant_id,
            scopes.iter().map(|scope| (*scope).to_string()).collect(),
            session,
        );
    }
    let authority = medulla_jobs::actor_authority::actor_authority(
        &record.principal,
        &record.tenant_id,
        scopes,
    )
    .map_err(|error| format!("the bundle recovery authority was not captured: {error:?}"))?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        RECOVERY_RUNNER,
    ))
}

async fn dispatch(
    state: &Arc<RwLock<ServerState>>,
    record: &ImportRecord,
    request_graph: &str,
    session: String,
    method: Method,
) -> Result<(), String> {
    let context = originator_context(state, record, session).await?;
    let response = medulla_server_api::api::reentry::dispatch_verified_request(
        state,
        Request {
            id: 0,
            graph: request_graph.to_string(),
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        },
        context,
    )
    .await;
    response.refusal_text().map_or(Ok(()), Err)
}

/// The import records of the control graph that have not come to their end.
fn open_records(core: &medulla_graph_core::graph::GraphCore) -> Vec<ImportRecord> {
    core.nodes_by_property("type", IMPORT_NODE_TYPE)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| {
            let raw = core.get_node_properties(&id)?;
            let properties: Value = medulla_types::msgpack::decode_property_value(&raw).ok()?;
            let record = ImportRecord::from_properties(&properties)?;
            // Everybody who may write the graph can write such a node, and the write gate lets
            // nobody but `System` name another owner: a record counts for its own writer only.
            let owner = properties.get("_owner").and_then(Value::as_str);
            let sent = owner == Some(record.principal.as_str());
            if record.is_open() && !(sent && id == record.node_id()) {
                eprintln!(
                    "BUNDLE_IMPORT_RECOVERY_NO_ORIGINATOR: {id} does not name its writer as the \
                     one who imports; left alone"
                );
                return None;
            }
            Some(record)
        })
        .filter(ImportRecord::is_open)
        .collect()
}

/// End every import whose lease has lapsed at `now_ms`; return how many were aborted. One that was
/// `importing` loses the graphs it marked and becomes `aborted`; one that was `written` is whole,
/// its graphs become readable and it becomes `ready`. A graph without the marker of the import is
/// never touched. What was left alone, and why, is on the record.
pub async fn recover_bundle_imports(
    state: &Arc<RwLock<ServerState>>,
    now_ms: u64,
) -> Result<usize, String> {
    let control = medulla_server_api_knob_config::knob_config::default_ingest_graph();
    let core = {
        let server = state.read().await;
        server.registry.get(control).map(|entry| entry.core.clone())
    };
    let Some(core) = core else {
        return Ok(0);
    };
    let mut aborted = 0;
    for record in open_records(&core) {
        if !record.lease_lapsed(now_ms) {
            continue;
        }
        match recover(state, &record, control).await {
            Ok(ended) => aborted += usize::from(ended == ImportState::Aborted),
            // A record its importer may not end does not keep the others from their recovery.
            Err(refusal) => eprintln!(
                "BUNDLE_IMPORT_RECOVERY_REFUSED: import {}: {refusal}",
                record.import_id
            ),
        }
    }
    Ok(aborted)
}

/// Take one import whose lease has lapsed as far to its end as the one who began it may; where it
/// stands then.
async fn recover(
    state: &Arc<RwLock<ServerState>>,
    record: &ImportRecord,
    control: &str,
) -> Result<ImportState, String> {
    // Each step is a request of its own, never an answer to an earlier pass.
    let session = || {
        let nonce = medulla_types_contract::contract::Nonce::minted().to_hex();
        format!("{SERVICE}:{}:{nonce}", record.import_id)
    };
    let marker = record.marker();
    let written = record.state == ImportState::Written;
    let mut left = Vec::new();
    // Whether a graph of this import still waits, for its deletion or for its readers.
    let mut waits = false;
    let mut leave = |graph: &String, reason: String| {
        left.push(LeftGraph {
            graph: graph.clone(),
            reason,
        });
    };
    if written {
        let state = state.read().await;
        for graph in &record.graphs {
            if !state.registry.exists(graph) {
                leave(graph, "the graph is not there any more".to_string());
                waits = true;
            }
        }
    }
    let whole = !waits;
    for graph in record.graphs.iter().rev() {
        let entry = state.read().await.registry.catalog_record(graph);
        let Some(entry) = entry else { continue };
        if entry.importing.as_deref() != Some(marker.as_str()) {
            // A written import has cleared this one already.
            if !written {
                leave(graph, "the graph is not marked by this import".to_string());
            }
            continue;
        }
        if !whole {
            continue;
        }
        let ended = importing::within_import(marker.clone(), async {
            // The right is asked now: the one who imports may have lost it since.
            medulla_server_auth::access::open_named_graph(
                state,
                Some(&record.principal),
                graph,
                medulla_isolation::isolation::AccessLevel::Write,
            )
            .await?;
            if written {
                return medulla_persistence::import_marker::clear(state, graph).await;
            }
            let graph_name = graph.clone();
            let delete = Method::DeleteGraph { graph_name };
            dispatch(state, record, "__commons__", session(), delete).await
        })
        .await;
        if let Err(refusal) = ended {
            leave(graph, refusal);
            waits = true;
        }
    }
    let mut next = match (waits, written) {
        (true, _) => record.clone(),
        (false, true) => record
            .apply(ImportEvent::Commit)
            .map_err(|refusal| refusal.to_string())?,
        (false, false) => record
            .apply(ImportEvent::Abort)
            .map_err(|refusal| refusal.to_string())?,
    };
    next.left = left;
    if next == *record {
        return Ok(next.state);
    }
    for left in &next.left {
        eprintln!(
            "BUNDLE_IMPORT_GRAPH_LEFT: import {} left graph '{}' as it is: {}",
            record.import_id, left.graph, left.reason
        );
    }
    let operations_msgpack = rmp_serde::to_vec_named(&vec![next.node_operation(&record.principal)])
        .map_err(|error| format!("import record encoding failed: {error}"))?;
    let write = Method::BatchUpdate { operations_msgpack };
    dispatch(state, record, control, session(), write).await?;
    Ok(next.state)
}
