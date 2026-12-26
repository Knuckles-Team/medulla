//! Policy-driven expiry of sealed records (EH-558).
//!
//! A sealed record is removed only by its owning op, `RetireSealedRecord`. Expiry is
//! that same op, issued by the engine: this sweep finds every sealed record whose
//! class has a configured retention and whose `sealed_at_property` is older than it,
//! and commits a `RetireSealedRecord` for it through the native WorkItem kernel. The
//! tombstone is audited like any other retirement; it names the originator and the
//! retention as the reason.
//!
//! The sweep no longer mints a service actor (MEDULLA-PLACEMENT-R790.3, the
//! Sealed-record-expiry row): the originator is the operator that installed the
//! sealed retention policy, named at install by `MEDULLA_SEALED_RETENTION_INSTALLER`.
//! The anonymous local engine runs the sweep under its own local identity; a secured
//! engine runs it under the installing operator's principal, and the retirement is
//! stamped with that operator's fingerprint. A secured engine whose install names no
//! operator refuses the sweep with `SEALED_RETENTION_NO_ORIGINATOR`, never falling
//! back to a standing identity.
//!
//! Every field of the request is derived from the record and the policy — the
//! retirement instant is the record's expiry instant, not the sweep's clock — so a
//! sweep that fails half way and runs again replays the same request under the same
//! idempotency key.
//!
//! The policy is `MEDULLA_SEALED_RETENTION`, a comma-separated list of
//! `Class=milliseconds` (for example `AnalysisSnapshot=2592000000` for 30 days). It is
//! empty by default: no sealed record expires unless a retention is configured. The
//! sweep runs every `MEDULLA_SEALED_RETENTION_SECS` seconds (default 3600)
//! when a policy is configured.

use std::sync::Arc;

use medulla_mutation_types::{
    sealed_record::expires_at_ms, sealed_record::sealed_class, sealed_record::sealed_record_class,
    sealed_record::RetireSealedRecordRequest, sealed_record::SealedClass,
    sealed_record::SEALED_TOMBSTONE_TYPE,
};
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;

/// The principal of the engine's own local identity, which the anonymous engine's
/// sweep runs under — the same principal [`medulla_server_request_identity::authority_context::
/// VerifiedRequestContext::anonymous_local`] mints.
const ANONYMOUS_LOCAL_PRINCIPAL: &str = "anonymous";
/// Default sweep interval, seconds.
const DEFAULT_SWEEP_SECS: u64 = 3_600;

/// One class's configured retention.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Retention {
    pub class: &'static SealedClass,
    pub retention_ms: u64,
}

/// Parse a retention policy. An unknown class, a tombstone class or a malformed
/// entry is an error naming the entry: a mistyped policy must not silently retain
/// forever.
pub fn parse_policy(spec: &str) -> Result<Vec<Retention>, String> {
    spec.split(',')
        .map(str::trim)
        .filter(|entry| !entry.is_empty())
        .map(parse_entry)
        .collect()
}

fn parse_entry(entry: &str) -> Result<Retention, String> {
    let malformed = || format!("sealed retention entry '{entry}' is not Class=milliseconds");
    let (class, retention) = entry.split_once('=').ok_or_else(malformed)?;
    let retention_ms: u64 = retention.trim().parse().map_err(|_| malformed())?;
    let class = sealed_class(class.trim())
        .filter(|class| class.name != SEALED_TOMBSTONE_TYPE)
        .ok_or_else(|| format!("sealed retention entry '{entry}' names no retirable class"))?;
    if retention_ms == 0 {
        return Err(malformed());
    }
    Ok(Retention {
        class,
        retention_ms,
    })
}

/// The configured policy; an invalid policy is logged and treated as empty.
pub fn configured_policy() -> Vec<Retention> {
    let spec = std::env::var("MEDULLA_SEALED_RETENTION").unwrap_or_default();
    parse_policy(&spec).unwrap_or_else(|error| {
        tracing::error!(%error, "sealed record retention policy ignored");
        Vec::new()
    })
}

/// The configured positive sweep interval.
pub fn sweep_interval_secs() -> u64 {
    medulla_server_api::state::positive_runtime_limit_from_env(
        "MEDULLA_SEALED_RETENTION_SECS",
        DEFAULT_SWEEP_SECS,
    )
}

/// The operator that installed the sealed retention policy, named at install by
/// `MEDULLA_SEALED_RETENTION_INSTALLER`. An install that names no operator names
/// no originator.
fn installer() -> Option<String> {
    std::env::var("MEDULLA_SEALED_RETENTION_INSTALLER")
        .ok()
        .map(|installer| installer.trim().to_string())
        .filter(|installer| !installer.is_empty())
}

/// The principal the sweep runs as (MEDULLA-PLACEMENT-R790.3, the
/// Sealed-record-expiry row): the anonymous local engine runs under its own
/// local identity; a secured engine runs under the operator that installed the
/// policy, named at install. A secured engine whose install names no operator
/// answers the typed refusal, never a standing service identity.
fn sweep_originator(anonymous: bool, installer: Option<&str>) -> Result<String, String> {
    if anonymous {
        return Ok(ANONYMOUS_LOCAL_PRINCIPAL.to_string());
    }
    let originator = installer.unwrap_or_default();
    if originator.trim().is_empty() {
        return Err(
            "SEALED_RETENTION_NO_ORIGINATOR: the secured engine's sealed retention install names no installing operator; the sweep is refused"
                .to_string(),
        );
    }
    Ok(originator.to_string())
}

/// The retirement a policy owes one stored row at `now_ms`, if any. `retired_by`
/// is the originator's fingerprint the sweep stamps once per sweep, the way the
/// dispatch path stamps the verified caller.
pub fn due_retirement(
    tenant: &str,
    graph: &str,
    node_id: &str,
    row: &serde_json::Map<String, serde_json::Value>,
    policy: &[Retention],
    now_ms: u64,
    retired_by: &str,
) -> Option<RetireSealedRecordRequest> {
    let class = sealed_record_class(row)?;
    let retention = policy.iter().find(|entry| entry.class.name == class.name)?;
    let expires = expires_at_ms(row, retention.retention_ms).filter(|at| *at <= now_ms)?;
    let digest = row.get(class.digest_property)?.as_str()?.to_string();
    Some(RetireSealedRecordRequest {
        tenant: tenant.to_string(),
        node_id: node_id.to_string(),
        idempotency_key: format!("sealed-retention:{graph}:{node_id}:{digest}"),
        digest,
        reason: format!(
            "expired: {} retention of {} ms",
            class.name, retention.retention_ms
        ),
        retired_at_ms: expires.max(1),
        retired_by: retired_by.to_string(),
    })
}

/// Every retirement a policy owes one graph at `now_ms`, stamped for `retired_by`.
pub fn due_in_graph(
    tenant: &str,
    graph: &str,
    core: &GraphCore,
    policy: &[Retention],
    now_ms: u64,
    retired_by: &str,
) -> Vec<RetireSealedRecordRequest> {
    core.get_nodes()
        .into_iter()
        .filter_map(|(node_id, blob)| {
            let row = medulla_types::msgpack::decode_property_object(&blob).ok()?;
            due_retirement(tenant, graph, &node_id, &row, policy, now_ms, retired_by)
        })
        .collect()
}

/// Retire every expired sealed record in every resident graph, through the owning
/// op, as the originator the sweep runs under (MEDULLA-PLACEMENT-R790.3, the
/// Sealed-record-expiry row): the installing operator of a secured engine, its
/// own local identity on the anonymous engine. Returns how many were retired; a
/// failed retirement is logged and retried on the next sweep.
pub async fn expire_sealed_records(
    state: &Arc<RwLock<ServerState>>,
    policy: &[Retention],
    now_ms: u64,
) -> u64 {
    expire_sealed_records_with_installer(state, policy, now_ms, installer().as_deref()).await
}

/// The sweep with the installing operator injected, the way the production
/// entry point reads it from `MEDULLA_SEALED_RETENTION_INSTALLER`. A secured
/// engine whose install names no operator retires nothing and refuses the
/// sweep; the anonymous engine runs under its own local identity.
pub async fn expire_sealed_records_with_installer(
    state: &Arc<RwLock<ServerState>>,
    policy: &[Retention],
    now_ms: u64,
    installer: Option<&str>,
) -> u64 {
    if policy.is_empty() {
        return 0;
    }
    let (graphs, persistence, anonymous) = {
        let state = state.read().await;
        let graphs: Vec<(String, Arc<GraphCore>)> = state
            .registry
            .all_entries()
            .iter()
            .map(|entry| (entry.name.clone(), entry.core.clone()))
            .collect();
        (graphs, state.persistence.clone(), state.local_anonymous)
    };
    let originator = match sweep_originator(anonymous, installer) {
        Ok(originator) => originator,
        Err(error) => {
            tracing::warn!(%error, "sealed record expiry refused for this sweep");
            return 0;
        }
    };
    let retired_by =
        match medulla_server_batch_compile::batch_compile::digest::principal_fingerprint(
            &originator,
        ) {
            Ok(retired_by) => retired_by,
            Err(error) => {
                tracing::warn!(%error, "sealed record expiry has no retired-by stamp; the sweep is refused");
                return 0;
            }
        };
    let tenant = std::env::var("MEDULLA_TENANT").ok();
    let mut retired = 0;
    for (graph, core) in graphs {
        let tenant = tenant.as_deref().unwrap_or(&graph);
        for request in due_in_graph(tenant, &graph, &core, policy, now_ms, &retired_by) {
            retired +=
                u64::from(retire(persistence.as_ref(), &core, &graph, &originator, request).await);
        }
    }
    retired
}

/// Commit one policy retirement through the native WorkItem kernel, as `originator`:
/// the commit's caller is the originator, so the batch's audit rows and the
/// retirement's `retired_by` stamp name the originator, never a service actor.
async fn retire(
    persistence: Option<&Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    core: &Arc<GraphCore>,
    graph: &str,
    originator: &str,
    request: RetireSealedRecordRequest,
) -> bool {
    let key = request.idempotency_key.clone();
    let node_id = request.node_id.clone();
    let commit = medulla_server_mutation::mutation_batch::commit_work_item(
        medulla_server_mutation::mutation_batch::WorkItemCommitRequest::new(
            persistence,
            core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: 0,
                principal: Some(originator),
            },
            Some(&key),
            graph,
            0,
            Method::RetireSealedRecord { request },
        ),
    )
    .await;
    match commit {
        Ok(_) => true,
        Err(error) => {
            tracing::warn!(%graph, %node_id, %error, "sealed record expiry failed; retrying next sweep");
            false
        }
    }
}

#[cfg(test)]
mod tests;
