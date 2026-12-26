//! Standing impact watches (EH-526): event-driven probabilistic impact propagation.
//!
//! **Opt-in, never default-on.** Only graphs named in
//! [`IMPACT_ON_WRITE_ENV`] are watched; with it unset nothing is installed on the
//! CDC hub and no task is spawned, so the write path is unchanged.
//!
//! 1. **Declare** — a watch is an `:ImpactWatch` node in the graph it watches
//!    ([`plan::ImpactWatchSpec`]): the seed labels (an incident, a conformance
//!    violation, a CVE finding, an outage …), the dependency relationship impact
//!    flows along, the model and the hop bound. No wire method registers it.
//! 2. **Notice** — [`medulla_server::cdc::CdcHub::emit`] calls [`ImpactWatchHub::note`]
//!    for every committed change: one hashset lookup for an unwatched graph; for a
//!    watched one it records the changed node when its label is a seed label (or a
//!    watch declaration).
//! 3. **Recompute** — a debounced sweep plans each affected watch over the graph's
//!    current snapshot ([`plan::plan_watch`]: only the changed seeds' downstream
//!    cone) and submits the resulting `MineRiskPropagation` writeback through the
//!    ordinary dispatch path as the writer of the watch node, its `_owner_id`
//!    (MEDULLA-PLACEMENT-R790.3, the Impact-watch row), with `service:impact-watch`
//!    riding as the acting host — the same authorization, durability, WAL replay and
//!    audit as any caller's write, never a bypass. Its assessments are
//!    `:ImpactAssessment` nodes scoped by the watch id and stamped with the as-of
//!    time and the run's provenance digest.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use dashmap::DashMap;
use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;
use medulla_server_request_identity::authority_context::VerifiedRequestContext;

pub mod plan;

pub use plan::{load_watches, plan_watch, ImpactWatchSpec, WATCH_LABEL};

/// Opt-in graph allowlist (comma-separated exact names). Unset ⇒ disabled.
pub const IMPACT_ON_WRITE_ENV: &str = "MEDULLA_IMPACT_ON_WRITE";
/// Debounce override, milliseconds.
pub const IMPACT_DEBOUNCE_ENV: &str = "MEDULLA_IMPACT_ON_WRITE_DEBOUNCE_MS";
/// The service the watch's sessions name (MEDULLA-IDENTITY-R762: the writeback
/// acts as the watch node's writer, not as a service principal).
pub(crate) const WATCH_SERVICE: &str = "impact-watch";
/// The acting host one watch run's writeback rides as (MEDULLA-IDENTITY-R762:
/// the writeback itself acts as the watch node's writer, its `_owner_id`, under
/// the originator's captured authority; the runner only names the delegation
/// link, never an identity the engine provisions).
#[cfg(feature = "jobs")]
pub(crate) const WATCH_ACTOR: &str = "service:impact-watch";

const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(500);
const SWEEP_TICK: Duration = Duration::from_millis(50);

/// What changed on one watched graph since its last sweep.
#[derive(Default)]
struct Pending {
    changed: BTreeSet<String>,
    watches_changed: bool,
    last_note: Option<Instant>,
}

/// The installed watch hub: config plus per-graph pending changes.
pub struct ImpactWatchHub {
    watched: HashSet<String>,
    debounce: Duration,
    pending: DashMap<String, Pending>,
    /// Seed labels of each graph's watches, loaded at its first sweep; until
    /// then every labelled change is recorded.
    pub seed_labels: DashMap<String, BTreeSet<String>>,
}

impl ImpactWatchHub {
    /// A hub over `watched` graphs.
    pub fn new(watched: HashSet<String>, debounce: Duration) -> Self {
        Self {
            watched,
            debounce,
            pending: DashMap::new(),
            seed_labels: DashMap::new(),
        }
    }

    /// Read the allowlist and debounce once, at startup.
    pub fn from_env() -> Self {
        let raw = std::env::var(IMPACT_ON_WRITE_ENV).unwrap_or_default();
        let watched = raw
            .split(',')
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_string)
            .collect();
        let debounce = std::env::var(IMPACT_DEBOUNCE_ENV)
            .ok()
            .and_then(|v| v.trim().parse::<u64>().ok())
            .filter(|ms| *ms > 0)
            .map_or(DEFAULT_DEBOUNCE, Duration::from_millis);
        Self::new(watched, debounce)
    }

    /// Whether any graph is watched.
    pub fn is_active(&self) -> bool {
        !self.watched.is_empty()
    }

    /// Whether `graph` is watched.
    pub fn watches(&self, graph: &str) -> bool {
        self.watched.contains(graph)
    }

    /// The CDC hook. THE COST GATE: one hashset lookup for an unwatched graph.
    pub fn note(&self, graph: &str, label: &str, node_id: &str) {
        if !self.watched.contains(graph) || label.is_empty() {
            return;
        }
        let is_watch = label == WATCH_LABEL;
        let relevant = is_watch
            || self
                .seed_labels
                .get(graph)
                .is_none_or(|labels| labels.contains(label));
        if !relevant {
            return;
        }
        let mut entry = self.pending.entry(graph.to_string()).or_default();
        entry.last_note = Some(Instant::now());
        if is_watch {
            entry.watches_changed = true;
        } else {
            entry.changed.insert(node_id.to_string());
        }
    }

    /// Whether `graph` has nothing pending (a structural cost-gate proof for tests).
    pub fn has_no_state(&self, graph: &str) -> bool {
        !self.pending.contains_key(graph)
    }

    /// Take every graph whose changes have been quiet for the debounce window.
    fn take_due(&self, now: Instant) -> Vec<(String, Pending)> {
        let due: Vec<String> = self
            .pending
            .iter()
            .filter(|kv| {
                kv.last_note
                    .is_some_and(|t| now.duration_since(t) >= self.debounce)
            })
            .map(|kv| kv.key().clone())
            .collect();
        due.into_iter()
            .filter_map(|graph| self.pending.remove(&graph))
            .collect()
    }

    /// Recompute every due graph's watches. Returns the watch runs submitted.
    pub async fn sweep_due(&self, state: &Arc<RwLock<ServerState>>) -> SweepReport {
        let mut report = SweepReport::default();
        for (graph, pending) in self.take_due(Instant::now()) {
            self.run_graph(state, &graph, &pending, &mut report).await;
        }
        report
    }

    /// Plan and submit each watch of `graph` that the pending changes touch.
    async fn run_graph(
        &self,
        state: &Arc<RwLock<ServerState>>,
        graph: &str,
        pending: &Pending,
        report: &mut SweepReport,
    ) {
        let core = {
            let guard = state.read().await;
            match guard.registry.get(graph) {
                Some(entry) => entry.core.clone(),
                None => return report.refused(graph, "-", "graph is not loaded".to_string()),
            }
        };
        let view = core.analysis_snapshot();
        let watches = load_watches(&view);
        let labels: BTreeSet<String> = watches
            .iter()
            .flat_map(|w| w.seed_labels.iter().cloned())
            .collect();
        self.seed_labels.insert(graph.to_string(), labels);
        let as_of_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        for watch in &watches {
            let changed = watch_changes(&view, watch, pending);
            let outcome = match plan_watch(&view, watch, &changed, as_of_ms) {
                Ok(Some(method)) => submit(state, graph, watch, method, as_of_ms).await,
                Ok(None) => continue,
                Err(error) => Err(format!("plan failed: {error}")),
            };
            match outcome {
                Ok(()) => report.runs += 1,
                Err(error) => report.refused(graph, &watch.id, error),
            }
        }
    }
}

/// The changed seeds of `watch`: every seed candidate when a declaration changed
/// (a new or edited watch recomputes in full), else the changed seed-labelled nodes.
fn watch_changes(
    view: &medulla_graph_core::graph::GraphView,
    watch: &ImpactWatchSpec,
    pending: &Pending,
) -> Vec<String> {
    if pending.watches_changed {
        return plan::seed_candidates(view, watch);
    }
    pending
        .changed
        .iter()
        .filter(|id| {
            watch.watches_label(plan::label_of(&medulla_exec_incremental::exec::node_props(
                view, id,
            )))
        })
        .cloned()
        .collect()
}

/// What one sweep did: the watch runs that committed and, per refused run, why.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct SweepReport {
    pub runs: usize,
    pub refusals: Vec<String>,
}

impl SweepReport {
    fn refused(&mut self, graph: &str, watch: &str, error: String) {
        tracing::warn!(graph, watch, %error, "impact watch run refused");
        self.refusals.push(format!("{graph}/{watch}: {error}"));
    }
}

const NO_ORIGINATOR: &str =
    "IMPACT_WATCH_NO_ORIGINATOR: the watch node names no writer; its writeback is refused";

/// Submit one planned writeback as the watch's writer, its `_owner_id`.
async fn submit(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    watch: &ImpactWatchSpec,
    method: medulla_protocol_types::protocol::Method,
    as_of_ms: u64,
) -> Result<(), String> {
    let without_sign_in = {
        let state = state.read().await;
        state
            .local_anonymous
            .then(|| state.isolation.registered_agent_ids())
    };
    let context = if let Some(registered) = without_sign_in {
        let (Some(sender), Some(tenant)) = (&watch.owner_id, &watch.tenant) else {
            return Err(NO_ORIGINATOR.to_string());
        };
        VerifiedRequestContext::without_sign_in(
            sender,
            &registered,
            tenant,
            vec!["mining:write".to_string()],
            format!("{WATCH_SERVICE}:{}:{as_of_ms}", watch.id),
        )?
    } else {
        let server = state.read().await.context.clone();
        originator_context(&server, watch)
            .map_err(|error| format!("writeback authority unavailable: {error}"))?
    };
    let request = medulla_protocol_types::protocol::Request {
        id: 0,
        graph: graph.to_string(),
        auth_token: String::new(),
        agent_id: Some(context.agent_id().to_string()),
        method,
        trace_id: None,
    };
    let response =
        medulla_server_api::api::reentry::dispatch_verified_request(state, request, context).await;
    match response.refusal_text() {
        None => Ok(()),
        Some(refusal) => Err(format!("writeback refused: {refusal}")),
    }
}

/// The context one watch run's writeback commits under (MEDULLA-PLACEMENT-
/// R790.3, the Impact-watch row): the run acts as the writer of the watch node,
/// its `_owner_id`, holding exactly the row's scope set — minted the way the job
/// runner mints a job's context. A watch stamped by no writer names no
/// originator and its runs are refused with a typed code, never run as a
/// service actor. Each dispatch gets a fresh nonce and idempotency key; the
/// writeback recomputes the impact region from the changed seeds, so a
/// re-delivered run converges on the same values instead of writing twice.
#[cfg(feature = "jobs")]
pub(crate) fn originator_context(
    server: &medulla_server_request_identity::server_context::ServerContext,
    watch: &ImpactWatchSpec,
) -> Result<VerifiedRequestContext, String> {
    let originator = watch.owner_id.as_deref().unwrap_or_default();
    if originator.trim().is_empty() {
        return Err(NO_ORIGINATOR.to_string());
    }
    let tenant = server.request_policy()?.expected_tenant.clone();
    let authority = medulla_jobs::actor_authority::actor_authority(
        originator,
        &tenant,
        medulla_jobs::actor_authority::IMPACT_WATCH_SCOPES,
    )
    .map_err(|error| format!("the impact watch authority was not captured: {error:?}"))?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        WATCH_ACTOR,
    ))
}

/// The fail-closed answer of a build that carries no job authority: without
/// the `jobs` feature there is no captured originator record to mint from, and
/// a watch writeback never falls back to a service actor (MEDULLA-PLACEMENT-
/// R790.3), so every run is refused with a typed code.
#[cfg(not(feature = "jobs"))]
pub(crate) fn originator_context(
    _server: &medulla_server_request_identity::server_context::ServerContext,
    _watch: &ImpactWatchSpec,
) -> Result<VerifiedRequestContext, String> {
    Err(
        "IMPACT_WATCH_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the writeback is refused"
            .to_string(),
    )
}

/// Start the periodic sweep (only when the hub is active).
pub fn spawn(state: Arc<RwLock<ServerState>>, hub: Arc<ImpactWatchHub>) {
    tokio::spawn(medulla_server_api::request_scope::engine_work(
        "impact watch",
        async move {
            let mut tick = tokio::time::interval(SWEEP_TICK);
            loop {
                tick.tick().await;
                hub.sweep_due(&state).await;
            }
        },
    ));
}

#[cfg(all(test, feature = "jobs"))]
mod tests {
    use super::*;
    use medulla_jobs::actor_authority::{actor_authority, IMPACT_WATCH_SCOPES};

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_watch_writeback_runs_as_its_writer_with_the_rows_scope_set() {
        // The registry set is the classification table's Impact-watch row.
        assert_eq!(IMPACT_WATCH_SCOPES, &["mining:write"]);

        // The originator record is the watch node's `_owner_id`, the writer the
        // gateway stamped when the operator declared the watch.
        let watch: ImpactWatchSpec = serde_json::from_value(serde_json::json!({
            "_owner_id": "agent:watch-writer",
            "seed_labels": ["Machine"],
        }))
        .expect("a stamped watch node decodes");
        assert_eq!(watch.owner_id.as_deref(), Some("agent:watch-writer"));

        let authority = actor_authority("agent:watch-writer", "tenant-watch", IMPACT_WATCH_SCOPES)
            .expect("the writer's record captures");
        assert_eq!(authority.originator, "agent:watch-writer");
        assert_eq!(authority.tenant, "tenant-watch");
        let mut row_scopes: Vec<String> = IMPACT_WATCH_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        row_scopes.sort();
        assert_eq!(
            authority.scopes, row_scopes,
            "the record holds the row's set"
        );

        // The runner's mint gives the writer its own context: principal and
        // agent id the writer, the record's tenant and scopes, the watch
        // service as acting host and first delegation link.
        let context = VerifiedRequestContext::acting_for_job(&authority, WATCH_ACTOR);
        assert_eq!(context.agent_id(), context.principal());
        assert_eq!(context.agent_id(), "agent:watch-writer");
        assert_eq!(context.tenant(), "tenant-watch");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![WATCH_ACTOR.to_string(), "agent:watch-writer".to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(WATCH_ACTOR)
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_watch_with_no_writer_names_no_originator_and_never_captures_one() {
        // An unstamped watch node decodes with no owner; the record refuses an
        // empty originator rather than fabricating a writer, and the typed
        // refusal the mint answers is the fail-closed path the run reports.
        let watch: ImpactWatchSpec =
            serde_json::from_value(serde_json::json!({"seed_labels": ["Machine"]}))
                .expect("an unstamped watch node decodes");
        assert_eq!(watch.owner_id, None);
        assert!(
            actor_authority("", "tenant-watch", IMPACT_WATCH_SCOPES).is_err(),
            "an empty originator never captures"
        );
    }
}
