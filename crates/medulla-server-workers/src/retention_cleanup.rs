//! The retention cleanup tick (MEDULLA-DURABLE-KERNEL-R700.3).
//!
//! `server_startup::retention_cleanup_tick` calls [`run_tick`] every
//! `MEDULLA_RETENTION_CLEANUP_SECS` seconds. With no `MEDULLA_RETENTION_CLEANUP`
//! policy the tick does nothing. Otherwise it runs one bounded step per resident
//! graph by re-entering the served `RetentionCleanupRun` as the operator that
//! installed the policy (MEDULLA-PLACEMENT-R790.3, the Retention-cleanup row):
//! the policy names its installer, the step runs under that principal's
//! captured record holding the row's scope set, and `engine:retention-cleanup`
//! rides as the acting host — so the sweep and the served method are the one
//! code path: the same `cleanup_graph`, the same one-`BatchUpdate` commit and
//! the same report. A policy that names no installer refuses every step with a
//! typed code, never running as a service actor. Each graph resumes after the
//! cursor its last step returned.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

use medulla_handler_graph_gateway::graph_ops::retention_cleanup::configured_policy;
#[cfg(feature = "jobs")]
use medulla_handler_graph_gateway::graph_ops::retention_cleanup::RETENTION_ACTOR;
use medulla_mutation_types::retention_cleanup::{
    RetentionCleanupReport, RetentionCleanupRunRequest,
};
use medulla_protocol_contracts::support_04::ResultPayload;
use medulla_protocol_types::protocol::{Method, Request};
use medulla_server_api::state::ServerState;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;
use tokio::sync::RwLock;

/// Whether a valid `MEDULLA_RETENTION_CLEANUP` policy is configured.
pub fn is_configured() -> bool {
    configured_policy().is_some()
}

/// The sweep interval in seconds, within [60, 86400].
pub fn sweep_interval_secs() -> u64 {
    medulla_handler_graph_gateway::graph_ops::retention_cleanup::sweep_interval_secs()
}

/// The cursor each graph's next step resumes after.
static CURSORS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

fn cursor_of(graph: &str) -> Option<String> {
    CURSORS.lock().ok().and_then(|map| map.get(graph).cloned())
}

fn remember(graph: &str, next: Option<String>) {
    if let Ok(mut map) = CURSORS.lock() {
        match next {
            Some(cursor) => {
                map.insert(graph.to_string(), cursor);
            }
            None => {
                map.remove(graph);
            }
        }
    }
}

/// The context one step runs under (MEDULLA-PLACEMENT-R790.3, the
/// Retention-cleanup row): the anonymous local owner runs it under its own
/// identity; a secured engine runs it as the operator that installed the
/// policy, the principal named on it, holding exactly the row's scope set —
/// minted the way the job runner mints a job's context, with
/// [`RETENTION_ACTOR`] as the acting host. Each dispatch gets a fresh nonce and
/// idempotency key; removal is idempotent and the per-graph cursor resumes
/// after the last step, so a re-delivered sweep converges on the same graph
/// instead of removing twice.
fn service_context(
    anonymous: bool,
    server: &medulla_server_request_identity::server_context::ServerContext,
    key: String,
) -> Result<VerifiedRequestContext, String> {
    if anonymous {
        return Ok(VerifiedRequestContext::anonymous_local(Some(key)));
    }
    originator_context(server)
}

#[cfg(feature = "jobs")]
fn originator_context(
    server: &medulla_server_request_identity::server_context::ServerContext,
) -> Result<VerifiedRequestContext, String> {
    let policy = configured_policy().ok_or_else(|| {
        "RETENTION_CLEANUP_NOT_CONFIGURED: no policy is installed; the step is refused".to_string()
    })?;
    let originator = policy.principal().unwrap_or_default();
    if originator.trim().is_empty() {
        return Err(
            "RETENTION_CLEANUP_NO_ORIGINATOR: the installed policy names no installing operator; the step is refused"
                .to_string(),
        );
    }
    let tenant = server.request_policy()?.expected_tenant.clone();
    let authority = medulla_jobs::actor_authority::actor_authority(
        originator,
        &tenant,
        medulla_jobs::actor_authority::RETENTION_CLEANUP_SCOPES,
    )
    .map_err(|error| format!("the retention cleanup authority was not captured: {error:?}"))?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        RETENTION_ACTOR,
    ))
}

/// The fail-closed answer of a build that carries no job authority: without
/// the `jobs` feature there is no captured originator record to mint from, and
/// a cleanup step never falls back to a service actor (MEDULLA-PLACEMENT-
/// R790.3), so every step is refused with a typed code.
#[cfg(not(feature = "jobs"))]
fn originator_context(
    _server: &medulla_server_request_identity::server_context::ServerContext,
) -> Result<VerifiedRequestContext, String> {
    Err(
        "RETENTION_CLEANUP_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the step is refused"
            .to_string(),
    )
}

/// Run one step over `graph`; answers how many nodes it removed.
async fn step(
    state: &Arc<RwLock<ServerState>>,
    anonymous: bool,
    server: &medulla_server_request_identity::server_context::ServerContext,
    graph: &str,
    now_ms: u64,
) -> Result<u64, String> {
    let context = service_context(
        anonymous,
        server,
        format!("retention-cleanup:{graph}:{now_ms}"),
    )?;
    let request = Request {
        id: 0,
        graph: graph.to_string(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method: Method::RetentionCleanupRun {
            request: RetentionCleanupRunRequest {
                graph: graph.to_string(),
                dry_run: false,
                cursor: cursor_of(graph),
            },
        },
        trace_id: None,
    };
    let response =
        medulla_server_api::api::reentry::dispatch_verified_request(state, request, context).await;
    if let Some(refusal) = response.refusal_text() {
        return Err(refusal);
    }
    let Some(ResultPayload::Raw(bytes)) = response.result else {
        return Err("the cleanup step answered an unexpected payload".to_string());
    };
    let report: RetentionCleanupReport = rmp_serde::from_slice(&bytes)
        .map_err(|error| format!("the cleanup report is unreadable: {error}"))?;
    remember(graph, report.next_cursor.clone());
    if report.scanned == 0 {
        // The scans reached their end: start over on the next sweep.
        remember(graph, None);
    }
    Ok(report.removed)
}

/// Run one cleanup sweep: one step per resident graph. Answers the nodes removed.
pub async fn run_tick(state: &Arc<RwLock<ServerState>>, now_ms: u64) -> u64 {
    if configured_policy().is_none() {
        return 0;
    }
    let (graphs, anonymous, server) = {
        let current = state.read().await;
        let graphs: Vec<String> = current
            .registry
            .all_entries()
            .iter()
            .map(|entry| entry.name.clone())
            .collect();
        (graphs, current.local_anonymous, current.context.clone())
    };
    let mut removed = 0;
    for graph in graphs {
        match step(state, anonymous, &server, &graph, now_ms).await {
            Ok(count) => removed += count,
            Err(error) => {
                tracing::warn!(%graph, %error, "retention cleanup step failed; retrying next sweep");
            }
        }
    }
    removed
}

#[cfg(all(test, feature = "jobs"))]
mod tests {
    use super::*;
    use medulla_jobs::actor_authority::{actor_authority, RETENTION_CLEANUP_SCOPES};
    use medulla_mutation_types::retention_policy::RetentionPolicy;

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_step_runs_as_the_installing_operator_with_the_rows_scope_set() {
        // The registry set is the classification table's Retention-cleanup
        // row, and the runner is the cleanup's own actor.
        assert_eq!(RETENTION_CLEANUP_SCOPES, &["retention:run"]);
        assert_eq!(RETENTION_ACTOR, "engine:retention-cleanup");

        // The originator source is the policy's `principal`: the operator
        // that installed the policy, named on the install JSON.
        let policy: RetentionPolicy = serde_json::from_str(
            r#"{"age_ms":1,"batch":1,"holds":["legal_hold"],"principal":"operator:install"}"#,
        )
        .expect("the install JSON decodes");
        let originator = policy.principal().expect("the policy names its installer");

        let authority = actor_authority(originator, "tenant-retention", RETENTION_CLEANUP_SCOPES)
            .expect("the installer's record captures");
        assert_eq!(authority.originator, "operator:install");
        assert_eq!(authority.tenant, "tenant-retention");
        let mut row_scopes: Vec<String> = RETENTION_CLEANUP_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        row_scopes.sort();
        assert_eq!(
            authority.scopes, row_scopes,
            "the record holds the row's set"
        );

        // The runner's mint gives the installer its own context: principal and
        // agent id the installer, the record's tenant and scopes, the cleanup
        // actor as acting host and first delegation link.
        let context = VerifiedRequestContext::acting_for_job(&authority, RETENTION_ACTOR);
        assert_eq!(context.agent_id(), context.principal());
        assert_eq!(context.agent_id(), "operator:install");
        assert_eq!(context.tenant(), "tenant-retention");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![RETENTION_ACTOR.to_string(), "operator:install".to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(RETENTION_ACTOR)
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_policy_with_no_installer_names_no_originator() {
        // A legacy install carries no principal: it decodes as None, and the
        // record refuses an empty originator rather than fabricating one —
        // the step answers the typed refusal instead of running.
        let legacy: RetentionPolicy =
            serde_json::from_str(r#"{"age_ms":1,"batch":1,"holds":["legal_hold"]}"#)
                .expect("a legacy policy decodes");
        assert_eq!(legacy.principal(), None);
        assert!(
            actor_authority(
                legacy.principal().unwrap_or_default(),
                "tenant-retention",
                RETENTION_CLEANUP_SCOPES
            )
            .is_err(),
            "no installer never captures"
        );
    }
}
