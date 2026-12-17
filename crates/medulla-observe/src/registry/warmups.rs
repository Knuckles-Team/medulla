//! The registry of background warm-ups (MEDULLA-OBSERVE-R007.5).
//!
//! A warm-up is one-time work a component starts at boot so that no request pays for it. The
//! component registers a provider that reads its own live state; the readiness report calls
//! every provider when it is built, so the report always shows the state now, with no lock of
//! the server state held.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, PoisonError};

use medulla_types_contract::readiness_report::Warmup;

/// A component's live view of its warm-up.
pub type WarmupProvider = Arc<dyn Fn() -> Warmup + Send + Sync>;

/// The warm-ups of one process, by name.
#[derive(Default)]
pub struct WarmupRegistry {
    providers: Mutex<BTreeMap<String, WarmupProvider>>,
}

impl WarmupRegistry {
    /// An empty registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register `provider` under `name`, replacing an earlier one of that name.
    pub fn register(&self, name: &str, provider: WarmupProvider) {
        self.providers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(name.to_string(), provider);
    }

    /// Every warm-up as it is now, ascending by name.
    pub fn snapshot(&self) -> Vec<Warmup> {
        // The providers are cloned out so none runs under this registry's lock.
        let providers: Vec<WarmupProvider> = self
            .providers
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        providers.iter().map(|provider| provider()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn warmup(name: &str, state: &str) -> Warmup {
        Warmup {
            name: name.to_string(),
            state_text: state.to_string(),
            since_unix_ms: 0,
            took_ms: None,
            waiting: 0,
            waited_calls: 0,
            waited_ms: 0,
            gave_up: 0,
            reason: None,
        }
    }

    #[test]
    fn a_snapshot_reads_each_provider_live_in_name_order() {
        let registry = WarmupRegistry::new();
        let state = Arc::new(Mutex::new("filling".to_string()));
        let live = Arc::clone(&state);
        registry.register(
            "b",
            Arc::new(move || warmup("b", &live.lock().expect("state"))),
        );
        registry.register("a", Arc::new(|| warmup("a", "ready")));
        let first = registry.snapshot();
        assert_eq!(
            first.iter().map(|w| w.name.as_str()).collect::<Vec<_>>(),
            ["a", "b"]
        );
        assert_eq!(first[1].state_text, "filling");
        *state.lock().expect("state") = "ready".to_string();
        assert_eq!(registry.snapshot()[1].state_text, "ready");
    }

    #[test]
    fn registering_a_name_again_replaces_it() {
        let registry = WarmupRegistry::new();
        registry.register("a", Arc::new(|| warmup("a", "filling")));
        registry.register("a", Arc::new(|| warmup("a", "ready")));
        assert_eq!(registry.snapshot().len(), 1);
        assert_eq!(registry.snapshot()[0].state_text, "ready");
    }
}
