//! The recovery pass of knowledge-bundle imports (MEDULLA-DURABLE-KERNEL-R877.3).
//!
//! An import writes one `BundleImport` record in the control graph in the `importing` state before
//! it creates any target graph, naming the principal that imports on the record. Each graph it
//! creates carries the import id on its durable
//! registry row, so `check_graph_access` hides it from every read, and the import sets the record
//! `ready` after the last step. A process that stopped in between leaves the record `importing`
//! and the graphs marked: they stay hidden after a restart with no help from this pass, because
//! the marker is loaded with the registry. This pass, run by the leader tick, finds such records
//! and, for one whose lease has lapsed, deletes the graphs and
//! records the import `aborted` — acting as the import's own recorded principal, the
//! originator MEDULLA-PLACEMENT-R790.3 names for this actor. A live lease is never deleted, by any node. It is idempotent: a second pass finds the record `aborted` and
//! does nothing. The clock is an input.

use std::sync::Arc;

use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::access::importing;
use medulla_types::knowledge_bundle::{ImportEvent, ImportRecord, ImportState, IMPORT_NODE_TYPE};
use serde_json::Value;
use tokio::sync::RwLock;

/// The engine's own recovery name: the session key prefix and the `_owner` stamp of the
/// `aborted` record.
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
    let anonymous = state.read().await.local_anonymous;
    if anonymous {
        return Ok(VerifiedRequestContext::anonymous_local(Some(session)));
    }
    let authority = medulla_jobs::actor_authority::actor_authority(
        &record.principal,
        &record.tenant_id,
        medulla_jobs::actor_authority::BUNDLE_IMPORT_RECOVERY_SCOPES,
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

/// The import records of the control graph that are still `importing`.
fn importing_records(core: &medulla_graph_core::graph::GraphCore) -> Vec<ImportRecord> {
    core.nodes_by_property("type", IMPORT_NODE_TYPE)
        .unwrap_or_default()
        .into_iter()
        .filter_map(|id| {
            let raw = core.get_node_properties(&id)?;
            let properties: Value = medulla_types::msgpack::decode_property_value(&raw).ok()?;
            ImportRecord::from_properties(&properties)
        })
        .filter(|record| record.state == ImportState::Importing)
        .collect()
}

/// Delete the graphs of every `importing` import whose lease has lapsed at `now_ms` and record it
/// `aborted`; return how many imports were aborted. Graphs of an `importing` import stay hidden
/// by their registry marker.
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
    for record in importing_records(&core) {
        if !record.lease_lapsed(now_ms) {
            continue;
        }
        if record.principal.is_empty() {
            // A record written before the principal field landed names no originator:
            // an originator-caused actor never runs without one (MEDULLA-PLACEMENT-R790.3),
            // so the pass leaves the record and its graphs alone.
            eprintln!(
                "BUNDLE_IMPORT_RECOVERY_NO_ORIGINATOR: import {} names no principal; left alone",
                record.import_id
            );
            continue;
        }
        let session = format!("{SERVICE}:{}", record.import_id);
        importing::within_import(record.import_id.clone(), async {
            for graph in record.graphs.iter().rev() {
                medulla_server_api::api::reentry::ensure_graph_resident(state, graph).await;
                if !state.read().await.registry.exists(graph) {
                    continue;
                }
                dispatch(
                    state,
                    &record,
                    "__commons__",
                    session.clone(),
                    Method::DeleteGraph {
                        graph_name: graph.clone(),
                    },
                )
                .await?;
            }
            Ok::<(), String>(())
        })
        .await?;
        let operation = record
            .apply(ImportEvent::Abort)
            .map_err(|refusal| refusal.to_string())?
            .node_operation(SERVICE);
        let operations_msgpack = rmp_serde::to_vec_named(&vec![operation])
            .map_err(|error| format!("import record encoding failed: {error}"))?;
        dispatch(
            state,
            &record,
            control,
            session,
            Method::BatchUpdate { operations_msgpack },
        )
        .await?;
        aborted += 1;
    }
    Ok(aborted)
}
