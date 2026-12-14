//! Work that runs once, inside the request that bootstraps the engine's System identity
//! (MEDULLA-REPO-INGEST-R006.6).
//!
//! Some standing records can only be written once the System identity exists (the engine
//! refuses their service grants before that). The router runs every installed hook after the
//! bootstrap registration has committed and before it replies, so the records exist when the
//! first client regains control and nothing re-creates them later.

use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, RwLock};

use crate::state::ServerState;

/// The shared server state a hook receives.
pub type SharedState = Arc<tokio::sync::RwLock<ServerState>>;

/// One hook: an async step over the shared state.
pub type BootstrapHook =
    Arc<dyn Fn(SharedState) -> Pin<Box<dyn Future<Output = ()> + Send>> + Send + Sync>;

static HOOKS: RwLock<BTreeMap<&'static str, BootstrapHook>> = RwLock::new(BTreeMap::new());

/// Install the hook `name`; a second install under the same name replaces the first.
pub fn install_after_system_bootstrap(name: &'static str, hook: BootstrapHook) {
    if let Ok(mut hooks) = HOOKS.write() {
        hooks.insert(name, hook);
    }
}

/// Run every installed hook, in name order, to completion. The caller holds no state lock.
pub async fn run_after_system_bootstrap(state: &SharedState) {
    let hooks: Vec<BootstrapHook> = HOOKS
        .read()
        .map(|hooks| hooks.values().cloned().collect())
        .unwrap_or_default();
    for hook in hooks {
        hook(Arc::clone(state)).await;
    }
}
