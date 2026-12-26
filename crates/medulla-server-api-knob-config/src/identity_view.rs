//! The published snapshot of each engine's identity store.
//!
//! The engine publishes its store, keyed by its persistence directory, after
//! every write that changes it. Two readers consume the snapshot where they
//! cannot reach the server state: the SQL projection (the identity
//! relations) and request verification (a trusted issuer restricted to one
//! principal kind proves the kind against the store). No snapshot -- an
//! in-memory engine -- means no store: a kind-restricted issuer then fails
//! closed.
#![cfg(feature = "security")]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock, RwLock};

use {
    medulla_identity_core_types::identity::IdentityActor,
    medulla_identity_core_types_store::store::IdentityStore,
};

use super::authority_context::VerifiedRequestContext;

/// The identity actor of a verified request: its principal, whether it is
/// delegated, and its EXACT `identity:*` scopes (wildcards and aggregates
/// excluded). Every identity authority check -- the op families and the SQL
/// relations -- starts from this one value.
pub fn identity_actor(context: &VerifiedRequestContext) -> IdentityActor {
    let claims = context.claims();
    IdentityActor {
        principal_id: claims.principal.clone(),
        // A run records no delegation of its own: it could name another agent or more rights.
        delegated: !claims.delegation.is_empty()
            || context.acting_host().is_some_and(|host| host.run.is_some()),
        scopes: claims
            .scopes
            .iter()
            .filter(|scope| scope.starts_with("identity:") && !scope.ends_with(":*"))
            .cloned()
            .collect(),
    }
}

type Views = RwLock<HashMap<PathBuf, (u64, Arc<IdentityStore>)>>;

fn views() -> &'static Views {
    static VIEWS: OnceLock<Views> = OnceLock::new();
    VIEWS.get_or_init(|| RwLock::new(HashMap::new()))
}

/// Publish `store` as the identity view of the engine at `persist_dir`.
pub fn publish(persist_dir: Option<&str>, store: &IdentityStore) {
    let Some(dir) = persist_dir else {
        return;
    };
    if let Ok(mut views) = views().write() {
        // The generation moves with every publish, which follows every identity write.
        let generation = GENERATION.fetch_add(1, std::sync::atomic::Ordering::Relaxed) + 1;
        views.insert(PathBuf::from(dir), (generation, Arc::new(store.clone())));
    }
}

/// Source of the identity-store generations: one process-wide counter, so a generation
/// is never reused for another store or after a republish.
static GENERATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// The generation of the identity store last published for `persist_dir`: it advances on
/// every write of that store, and is 0 while none is published. A cached read projection
/// is keyed on it, so an identity write invalidates the identity relations it holds.
pub fn published_generation(persist_dir: &Path) -> u64 {
    views()
        .read()
        .ok()
        .and_then(|views| views.get(persist_dir).map(|(generation, _)| *generation))
        .unwrap_or(0)
}

/// The last published store of the engine at `persist_dir`.
pub fn published(persist_dir: &Path) -> Option<Arc<IdentityStore>> {
    views()
        .read()
        .ok()?
        .get(persist_dir)
        .map(|(_, store)| Arc::clone(store))
}

/// True when any published engine identity store manages `principal_id`.
pub fn any_manages(principal_id: &str) -> bool {
    views()
        .read()
        .map(|views| views.values().any(|(_, store)| store.manages(principal_id)))
        .unwrap_or(false)
}
