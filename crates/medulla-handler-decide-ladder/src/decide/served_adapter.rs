//! The query-side adapter on the served read paths (EH-396).
//!
//! One owner answers "which adapter applies to this query": the tenant's
//! adapter state for the graph's embedding space, read from the Agent Library
//! control owner on every vector-ranked read (so an activation or rollback is
//! seen by the next query, on every replica that shares the owner), with the
//! immutable, content-addressed body cached by digest.
//!
//! The adapter only ever changes the QUERY vector, and only where the probe is
//! already confined to what the caller may see: `SemanticSearch`/`Discover`
//! run over the caller's row-projected core, and a unified plan's `Rank` ranks
//! inside its RLS-filtered candidate allowlist. It therefore re-orders visible
//! rows and can never admit one. A space with no active adapter -- or an
//! adapter state that cannot be read -- serves the base query unchanged.

#[cfg(feature = "redb")]
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use std::collections::BTreeMap;
use std::sync::{Arc, OnceLock};

use medulla_decision_run_types::decision::statistical::retrieval_adapter::AdapterFitted;
use medulla_graph_core::graph::GraphCore;

use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::decision_jobs::decode_artifact;
use medulla_server_api::state::ServerState;
use medulla_server_ops::api::admin::served_adapter::ServedAdapter;

/// Bodies kept decoded; the cache is cleared when it would grow past this.
const MAX_CACHED_BODIES: usize = 32;

/// Key of a fitted adapter (body + receipt).
pub fn adapter_key(adapter_digest: &str) -> String {
    format!("adapter:{adapter_digest}")
}

/// A fitted adapter stored under `tenant`.
pub fn read_fitted(
    store: &AgentLibraryStore,
    tenant: &str,
    adapter_digest: &str,
) -> Result<Option<AdapterFitted>, String> {
    store
        .decision_artifact(tenant, &adapter_key(adapter_digest))?
        .map(|bytes| decode_artifact(&bytes, "query adapter"))
        .transpose()
}

fn body_cache() -> &'static parking_lot::Mutex<BTreeMap<String, Arc<ServedAdapter>>> {
    static CACHE: OnceLock<parking_lot::Mutex<BTreeMap<String, Arc<ServedAdapter>>>> =
        OnceLock::new();
    CACHE.get_or_init(|| parking_lot::Mutex::new(BTreeMap::new()))
}

fn cached_or_decode(
    store: &AgentLibraryStore,
    tenant: &str,
    digest: &str,
) -> Result<Option<Arc<ServedAdapter>>, String> {
    if let Some(hit) = body_cache().lock().get(digest) {
        return Ok(Some(Arc::clone(hit)));
    }
    let Some(fitted) = read_fitted(store, tenant, digest)? else {
        return Ok(None);
    };
    let served = Arc::new(ServedAdapter::for_body(digest, &fitted.body)?);
    let mut cache = body_cache().lock();
    if cache.len() >= MAX_CACHED_BODIES {
        cache.clear();
    }
    cache.insert(digest.to_string(), Arc::clone(&served));
    Ok(Some(served))
}

fn load(
    store: &AgentLibraryStore,
    tenant: &str,
    pointer_key: &str,
) -> Result<Option<(Arc<ServedAdapter>, u64)>, String> {
    let (_, pointer) =
        medulla_persistence_records::decision_jobs::read_pointer(store, tenant, pointer_key)?;
    let revision = pointer.active.as_ref().map_or(0, |event| event.at_ms);
    match pointer.target() {
        Some(digest) => {
            Ok(cached_or_decode(store, tenant, digest)?.map(|served| (served, revision)))
        }
        None => Ok(None),
    }
}

/// The adapter active for `graph` under the verified carrier tenant
/// `tenant`: the scope of `capability` when that scope has an active adapter
/// (MEDULLA-DECISION-ENGINE-R174.7.6), else the graph scope. `None` when there is no carrier, the Agent Library was never
/// opened, the store declares a space other than the adapter's, or the
/// state cannot be read (logged; the base query is served).
pub async fn served_for(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    tenant: Option<&str>,
    graph: &str,
    core: &GraphCore,
    capability: Option<&str>,
) -> Option<Arc<ServedAdapter>> {
    use medulla_decision_run_types::decision::statistical::retrieval_adapter::AdapterScope;
    let tenant = tenant?;
    let mut scopes = Vec::new();
    if let Some(capability) = capability {
        scopes.push(AdapterScope::Capability {
            capability_iri: capability.to_string(),
        });
    }
    scopes.push(AdapterScope::Graph);
    for scope in scopes {
        let key = super::stat_adapter_lo::scoped_adapter_pointer(graph, &scope);
        if let Some((adapter, _)) = served_at(state, tenant, &key, core).await {
            return Some(adapter);
        }
    }
    None
}

/// The adapter active at `pointer_key` under `tenant` and the revision of
/// the move that activated it (the pointer's active event time), served only
/// in the space `core` declares. A scoped pointer is read the same way as the
/// graph's (MEDULLA-DECISION-ENGINE-R172.13).
pub(crate) async fn served_at(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    tenant: &str,
    pointer_key: &str,
    core: &GraphCore,
) -> Option<(Arc<ServedAdapter>, u64)> {
    let (tenant, key) = (tenant.to_string(), pointer_key.to_string());
    let store = state.read().await.agent_library()?;
    let loaded = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        load(&store, &tenant, &key)
    })
    .await;
    let declared = core.semantic_store.read().space().map(|s| s.digest.clone());
    let in_space =
        |a: &(Arc<ServedAdapter>, u64)| declared.as_ref().is_none_or(|d| d == a.0.space_digest());
    match loaded {
        Ok(Ok(adapter)) => adapter.filter(in_space),
        Ok(Err(error)) => {
            tracing::warn!(%error, "query adapter state unreadable; serving the base query");
            None
        }
        Err(error) => {
            tracing::warn!(%error, "query adapter load task failed; serving the base query");
            None
        }
    }
}
