//! What the two enrichment consumers of a repository index do with work that did not run
//! (MEDULLA-INCREMENTAL-VIEWS-R018.8).
//!
//! Work that is refused for good is set aside at once. Work that met a passing fault is tried
//! again after a pause that grows with each failure of its graph, because the outbox allows only a
//! bounded number of attempts. The outbox stores no reason, so every place that sets work aside
//! writes one line with the graph, the batch and the reason.

use std::collections::HashMap;
use std::future::Future;
use std::sync::Arc;
use std::time::{Duration, Instant};

use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::state::ServerState;
use tokio::sync::RwLock;

/// Work of a tenant that the consumer does not serve. It is set aside like any other refusal, and
/// counted apart, because there is nothing to repair.
pub const TENANT_NOT_SERVED: &str = "REPOSITORY_ENRICHMENT_TENANT_NOT_SERVED";

const FIRST_PAUSE: Duration = Duration::from_millis(500);
const LONGEST_PAUSE: Duration = Duration::from_secs(60);
const MAX_GRAPHS_PER_SWEEP: usize = 16;

/// The pause after `failures` attempts in a row that failed.
fn pause(failures: u32) -> Duration {
    let doubled = 1_u32
        .checked_shl(failures.saturating_sub(1))
        .unwrap_or(u32::MAX);
    FIRST_PAUSE.saturating_mul(doubled).min(LONGEST_PAUSE)
}

/// The sweeps of one consumer over the graphs of the engine.
pub struct Sweeps {
    /// The code of the line that tells of a failed attempt.
    code: &'static str,
    next_graph: usize,
    /// The failures in a row of a graph, and when its next attempt is due.
    paused: HashMap<String, (u32, Instant)>,
}

impl Sweeps {
    /// A sweep that refuses with `code`.
    pub fn new(code: &'static str) -> Self {
        Self {
            code,
            next_graph: 0,
            paused: HashMap::new(),
        }
    }

    /// Visit the next graphs, a bounded number of them, and answer whether any had work.
    pub async fn sweep<F, Fut>(&mut self, state: &Arc<RwLock<ServerState>>, mut visit: F) -> bool
    where
        F: FnMut(String) -> Fut,
        Fut: Future<Output = Result<bool, String>>,
    {
        let listed = state.read().await.registry.list();
        let mut graphs: Vec<String> = listed.into_iter().map(|(name, _)| name).collect();
        graphs.sort_unstable();
        self.paused
            .retain(|graph, _| graphs.binary_search(graph).is_ok());
        if graphs.is_empty() {
            self.next_graph = 0;
            return false;
        }
        let start = self.next_graph % graphs.len();
        let count = graphs.len().min(MAX_GRAPHS_PER_SWEEP);
        self.next_graph = (start + count) % graphs.len();
        let mut progressed = false;
        for offset in 0..count {
            let graph = &graphs[(start + offset) % graphs.len()];
            progressed |= self
                .attempt(graph, Instant::now(), || visit(graph.clone()))
                .await;
        }
        progressed
    }

    /// Visit one graph unless it pauses at `now`, and answer whether it had work.
    pub(crate) async fn attempt<F, Fut>(&mut self, graph: &str, now: Instant, visit: F) -> bool
    where
        F: FnOnce() -> Fut,
        Fut: Future<Output = Result<bool, String>>,
    {
        let paused = self.paused.get(graph).copied();
        if paused.is_some_and(|(_, due)| now < due) {
            return false;
        }
        match visit().await {
            Ok(progressed) => {
                self.paused.remove(graph);
                progressed
            }
            Err(error) => {
                let failures = paused.map_or(0, |(failures, _)| failures).saturating_add(1);
                let pause = pause(failures);
                tracing::warn!(
                    code = self.code,
                    graph,
                    %error,
                    failures,
                    pause_ms = pause.as_millis() as u64,
                    "a repository enrichment failed and is tried again"
                );
                self.paused
                    .insert(graph.to_string(), (failures, now + pause));
                false
            }
        }
    }
}

/// End refused work, so that the work behind it runs. It stays among the dead letters of its
/// consumer, from where an operator can deliver it again.
pub async fn set_aside(
    persistence: &dyn PersistenceBackend,
    graph: &str,
    lease: &MutationOutboxLease,
    error: &str,
) -> Result<(), String> {
    let record = &lease.record;
    let consumer = lease.consumer.as_str();
    let batch_id = record.batch_id.as_str();
    let code = error.split(':').next().unwrap_or_default();
    let write = medulla_transaction::OutboxWrite::Reject {
        lease: Box::new(lease.clone()),
        reason: medulla_transaction::OutboxRejectReason::DomainRefused,
        now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    };
    persistence.write_mutation_outbox(graph, write).await?;
    let cause = if code == TENANT_NOT_SERVED {
        tracing::info!(
            code,
            graph,
            consumer,
            batch_id,
            error,
            "a repository enrichment is set aside"
        );
        "tenant_not_served"
    } else {
        tracing::warn!(
            code,
            graph,
            consumer,
            batch_id,
            error,
            "a repository enrichment is refused and set aside"
        );
        "domain_refused"
    };
    medulla_kernel::metrics::process().outbox_dead_lettered(
        consumer,
        &record.intent.topic,
        cause,
        1,
    );
    Ok(())
}

/// Tell of the work that the outbox itself set aside, because its attempts are used up.
pub fn exhausted(
    graph: &str,
    consumer: &str,
    topic: &str,
    positions: &[medulla_transaction::OutboxPosition],
) {
    if positions.is_empty() {
        return;
    }
    for position in positions {
        tracing::warn!(
            code = "REPOSITORY_ENRICHMENT_EXHAUSTED",
            graph,
            consumer,
            batch_id = position.batch_id.as_str(),
            "a repository enrichment used up its attempts and is set aside"
        );
    }
    medulla_kernel::metrics::process().outbox_dead_lettered(
        consumer,
        topic,
        "exhausted",
        positions.len() as u64,
    );
}
