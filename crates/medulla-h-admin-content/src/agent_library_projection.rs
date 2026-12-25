//! The Agent Library projection worker (MEDULLA-ORCH-VOCAB-R003.6.1).
//!
//! Every Agent Library publish or retire commits one
//! `medulla.agent-library.entry.v1` row on its tenant's Agent Library outbox.
//! This worker claims those rows in order under its durable [`worker::CONSUMER`]
//! lease and projects each entry into its tenant graph through
//! [`map::project_entry`].
//!
//! The Agent Library outbox and the tenant graph are two durability domains,
//! and one admitted batch commits one domain. The worker therefore commits
//! the projection and its consumer offset together in the GRAPH domain: one
//! governed change envelope (`ApplyChangeEnvelopeDraft`, the same dispatch,
//! authorization, durability and audit as any caller's write) whose graph
//! operations remove the triples of the revision the offset names and add the
//! triples of the new revision, and whose change cursor -- source
//! [`CURSOR_SOURCE`], partition the agent, position the entry revision,
//! `expected_previous` the stored offset -- is the consumer offset itself,
//! written in the same commit. The Agent Library lease is acknowledged only
//! after that commit, on the Agent Library's own handle.
//!
//! * A replayed row, or one whose revision is not newer than the stored
//!   offset, writes nothing: the projection commits as the row's performing
//!   actor under a fresh dispatch nonce (MEDULLA-PLACEMENT-R790.3), and the
//!   envelope's offset cursor -- `expected_previous` the stored offset -- is
//!   the replay guard, so a retried commit converges on the same revision and
//!   a row behind the offset is acknowledged without a commit.
//! * A newer revision replaces the older revision's triples in one commit.
//! * A retired entry removes its triples.
//! * The rows of one page that share their originator are committed together: one commit of the
//!   graph, all of them or none. When it is refused, each row commits alone.
//! * A crash between the commit and the acknowledgement redelivers the row,
//!   which the offset then skips.
//! * Rows settle in claim order. A row the originator may not project (it holds no role in the
//!   tenant), or whose commit is refused for good, is rejected once with its reason. A failure
//!   that may pass later ends the sweep: the leases of the row and of all rows behind it are given
//!   back, the row is redelivered after a pause under the outbox's bounded attempts, and no later
//!   row is tried before it.
//! * The worker reads only the deployment tenant's outbox, and a row whose
//!   entry names another tenant is rejected unread as an invalid event.
//!
//! One sweep claims `SchedulerConfig.orchestration_limits.projection_batch`
//! rows.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

#[cfg(feature = "rdf")]
pub mod map;
#[cfg(feature = "rdf")]
pub mod topology;

/// Start the singleton projection worker. A build without the Agent Library
/// or the RDF triple operations has nothing to project.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    #[cfg(all(feature = "redb", feature = "rdf"))]
    {
        // Both streams are registered tasks (MEDULLA-OBSERVE-R003.6); each reports one progress
        // call per turn of its loop.
        medulla_observe::spawn::spawn(
            medulla_observe::registry::tasks::TaskSpec {
                name: "agent-library-projection".to_string(),
                owner: "h-admin".to_string(),
                kind: medulla_observe::registry::tasks::TaskKind::Projection,
            },
            worker::run(Arc::clone(&state)),
        );
        medulla_observe::spawn::spawn(
            medulla_observe::registry::tasks::TaskSpec {
                name: "agent-library-components".to_string(),
                owner: "h-admin".to_string(),
                kind: medulla_observe::registry::tasks::TaskKind::Projection,
            },
            worker::run_components(state),
        );
    }
    #[cfg(not(all(feature = "redb", feature = "rdf")))]
    drop(state);
}

/// The change-cursor source the consumer offset is stored under.
pub const CURSOR_SOURCE: &str = "agent-library-projection";

/// The change-cursor source the component stream's consumer offset is stored under
/// (MEDULLA-ORCH-VOCAB-R003.6).
pub const COMPONENT_CURSOR_SOURCE: &str = "agent-component-projection";

/// What one claimed row commits.
#[cfg(feature = "rdf")]
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProjectionStep {
    /// Nothing to write: the revision is not newer than the stored offset,
    /// or neither revision projects a triple.
    Skip,
    /// Replace the stored revision's triples by the new revision's.
    Commit {
        /// The entry revision the offset moves to.
        revision: u64,
        /// The offset the commit expects to find.
        previous: Option<u64>,
        /// N-Triples of the stored revision, removed first.
        remove: String,
        /// N-Triples of the new revision, added after.
        add: String,
    },
}

/// Decide one row: `entry` at its revision under `kind`, against the stored
/// offset `stored` and the entry revision it names, `previous_entry`.
#[cfg(feature = "rdf")]
pub fn plan_step(
    kind: medulla_agent_types::agent_library::AgentLibraryMutationKind,
    entry: &medulla_agent_types::agent_library::AgentLibraryEntry,
    stored: Option<u64>,
    previous_entry: Option<&medulla_agent_types::agent_library::AgentLibraryEntry>,
) -> ProjectionStep {
    use medulla_agent_types::agent_library::AgentLibraryMutationKind;
    if stored.is_some_and(|stored| stored >= entry.entry_revision) {
        return ProjectionStep::Skip;
    }
    let remove = previous_entry
        .map(|previous| map::ntriples(&map::project_entry(previous)))
        .unwrap_or_default();
    let add = match kind {
        AgentLibraryMutationKind::Publish => map::ntriples(&map::project_entry(entry)),
        AgentLibraryMutationKind::Retire => String::new(),
    };
    if remove.is_empty() && add.is_empty() {
        return ProjectionStep::Skip;
    }
    ProjectionStep::Commit {
        revision: entry.entry_revision,
        previous: stored,
        remove,
        add,
    }
}

/// Decide one component row: the published `entry` at its revision against the stored offset
/// `stored` and the component revision it names, `previous_entry`. The rules of [`plan_step`]
/// with [`map::project_component`]: a revision not newer than `stored` skips, the stored
/// revision's triples are removed and the new revision's added, and a retired or withdrawn
/// revision adds none.
#[cfg(feature = "rdf")]
pub fn plan_component_step(
    entry: &medulla_agent_types::agent_component::AgentComponentEntry,
    stored: Option<u64>,
    previous_entry: Option<&medulla_agent_types::agent_component::AgentComponentEntry>,
) -> ProjectionStep {
    if stored.is_some_and(|stored| stored >= entry.entry_revision) {
        return ProjectionStep::Skip;
    }
    let remove = previous_entry
        .map(|previous| map::ntriples(&map::project_component(previous)))
        .unwrap_or_default();
    let add = map::ntriples(&map::project_component(entry));
    if remove.is_empty() && add.is_empty() {
        return ProjectionStep::Skip;
    }
    ProjectionStep::Commit {
        revision: entry.entry_revision,
        previous: stored,
        remove,
        add,
    }
}

/// The cursor partition of one agent: the hex SHA-256 of its id, so any id
/// is a safe partition key.
pub fn cursor_partition(agent_id: &str) -> String {
    use sha2::{Digest, Sha256};
    hex::encode(Sha256::digest(agent_id.as_bytes()))
}

/// The content-version object one agent's projection is stored under.
pub fn content_object_id(source: &str, agent_id: &str) -> String {
    format!("{source}:{}", cursor_partition(agent_id))
}

/// The governed draft that commits one [`ProjectionStep::Commit`] for
/// `agent_id` of `tenant`: the removal, then the addition, and the consumer
/// offset as the envelope's change cursor. `previous_digest` is the digest of the content
/// version the graph holds, which the new version must chain from. `None` for a skip.
#[cfg(feature = "rdf")]
pub fn draft_for_step(
    source: &str,
    tenant: &str,
    agent_id: &str,
    step: &ProjectionStep,
    previous_digest: Option<String>,
) -> Result<Option<medulla_protocol_types::change_envelope::ChangeEnvelopeDraft>, String> {
    use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
    use medulla_protocol_types::change_envelope::{
        ChangeEnvelopeDraft, ChangeMutationDraft, MaterialClass, CHANGE_ENVELOPE_VERSION,
    };
    use medulla_protocol_types::mutation_batch::MutationOperation;
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::change_envelope::{
        ChangeCursor, ContentVersion, ContentVersionPosition, CursorPosition, MaterialOperation,
        PolicyRecord, PrivacyAttestation,
    };
    use sha2::{Digest, Sha256};

    let ProjectionStep::Commit {
        revision,
        previous,
        remove,
        add,
    } = step
    else {
        return Ok(None);
    };
    let mut methods = Vec::with_capacity(2);
    if !remove.is_empty() {
        methods.push(Method::RemoveTriples {
            turtle: String::new(),
            ntriples: remove.clone(),
        });
    }
    if !add.is_empty() {
        methods.push(Method::AddTriples {
            turtle: String::new(),
            ntriples: add.clone(),
            nquads: String::new(),
            trig: String::new(),
            replace_named: false,
        });
    }
    let operations = methods
        .into_iter()
        .enumerate()
        .map(|(ordinal, method)| MutationOperation {
            ordinal: ordinal as u32,
            surface: MutationSurface::Graph,
            domain: DurabilityDomain::RdfDataset,
            method,
        })
        .collect();
    let partition = cursor_partition(agent_id);
    let envelope_id = format!("{source}:{partition}:{revision}");
    let mut digest = Sha256::new();
    digest.update(remove.as_bytes());
    digest.update([0]);
    digest.update(add.as_bytes());
    let payload_digest = hex::encode(digest.finalize());
    let object_id = content_object_id(source, agent_id);
    Ok(Some(ChangeEnvelopeDraft {
        schema_version: CHANGE_ENVELOPE_VERSION,
        envelope_id: envelope_id.clone(),
        mutation: ChangeMutationDraft {
            batch_id: envelope_id,
            placement_epoch: 0,
            expected_graph_version: None,
            fencing_token: None,
            operations,
            outbox: Vec::new(),
        },
        privacy: PrivacyAttestation {
            policy_version: "agent-library-projection-v1".to_string(),
            sanitizer_version: "none".to_string(),
            sanitized_payload_digest: payload_digest.clone(),
        },
        material_class: MaterialClass::Attested,
        content_version: ContentVersion {
            object_id: object_id.clone(),
            digest_algorithm: "sha256".to_string(),
            digest: payload_digest,
            previous_digest,
            source_version: ContentVersionPosition::Sequence(*revision),
        },
        cursor: Some(ChangeCursor {
            source: source.to_string(),
            partition,
            position: CursorPosition::Sequence(*revision),
            expected_previous: previous.map(CursorPosition::Sequence),
        }),
        lineage: Vec::new(),
        policies: vec![PolicyRecord {
            policy_id: format!("{source}:{tenant}"),
            operation: MaterialOperation::Upsert,
            object_id,
            tenant: tenant.to_string(),
            classification: "internal".to_string(),
            policy_version: "agent-library-projection-v1".to_string(),
            subject_set_digest: "0".repeat(64),
            retention_policy: "default".to_string(),
            legal_hold: false,
        }],
        evidence: Vec::new(),
        features: Vec::new(),
        blobs: Vec::new(),
    }))
}

/// The sweep loop: claim, project, commit, acknowledge.
#[cfg(all(feature = "redb", feature = "rdf"))]
pub mod worker {
    use std::collections::{HashSet, VecDeque};
    use std::sync::Arc;
    use std::time::Duration;

    use tokio::sync::RwLock;

    use medulla_agent_types::agent_library::{AgentLibraryEntry, AgentLibraryOutboxEvent};
    use medulla_mutation_types::mutation_scope::MutationOutboxLease;
    use medulla_persistence_records::agent_library::{
        AgentLibraryStore, AGENT_LIBRARY_OUTBOX_TOPIC,
    };
    use medulla_protocol_types::change_envelope::ChangeEnvelopeDraft;
    use medulla_protocol_types::protocol::{Method, Request};
    use medulla_protocol_types_result_contract::change_envelope::{
        ChangeCursor, ContentVersion, CursorPosition,
    };
    use medulla_protocol_types_result_contract::result_contract::transactions::{
        ChangeEnvelopeBatch, ChangeEnvelopeOutcome,
    };
    use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
    use medulla_server_api::outbox_follower::{Follower, Waits};
    use medulla_server_api::state::ServerState;
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
    use medulla_transaction::OutboxWrite;
    use medulla_transaction::{OutboxClaimBudget, OutboxClaimOutcome, OutboxRejectReason};
    use medulla_work_types::scheduler_config::{OrchestrationLimits, SchedulerConfig};

    use super::{
        content_object_id, cursor_partition, draft_for_step, plan_component_step, plan_step,
        ProjectionStep, COMPONENT_CURSOR_SOURCE, CURSOR_SOURCE,
    };
    use medulla_agent_types::agent_component::{AgentComponentEntry, AgentComponentOutboxEvent};
    use medulla_persistence_records::agent_component::AGENT_COMPONENT_OUTBOX_TOPIC;
    use medulla_persistence_records::agent_library::arrivals::Arrivals;

    /// The label a failed blocking store task names.
    const BLOCKING_TASK: &str = "agent library projection";
    /// The worker's one durable consumer name on the tenant's outbox.
    pub const CONSUMER: &str = "agent-library-projection";
    /// The component stream's durable consumer name on the same outbox
    /// (MEDULLA-ORCH-VOCAB-R003.6).
    pub const COMPONENT_CONSUMER: &str = "agent-component-projection";

    /// Where the worker stands on one stream.
    pub struct Standing {
        subscribed: bool,
        follower: Follower,
    }

    impl Default for Standing {
        fn default() -> Self {
            Self {
                subscribed: false,
                follower: Follower::new(Waits::default()),
            }
        }
    }

    /// One outbox stream the worker projects: the entry stream or the component stream.
    #[derive(Clone, Copy, PartialEq, Eq)]
    enum Stream {
        Entries,
        Components,
    }

    impl Stream {
        fn consumer(self) -> &'static str {
            match self {
                Self::Entries => CONSUMER,
                Self::Components => COMPONENT_CONSUMER,
            }
        }

        fn topic(self) -> &'static str {
            match self {
                Self::Entries => AGENT_LIBRARY_OUTBOX_TOPIC,
                Self::Components => AGENT_COMPONENT_OUTBOX_TOPIC,
            }
        }

        fn source(self) -> &'static str {
            match self {
                Self::Entries => CURSOR_SOURCE,
                Self::Components => COMPONENT_CURSOR_SOURCE,
            }
        }
    }
    /// The service the worker signs its graph writes as.
    #[cfg(feature = "jobs")]
    const PROJECTION_SERVICE: &str = "agent-library-projection";
    /// How often one row is projected again at once after another writer of the tenant graph
    /// committed first.
    const WRITE_CONFLICT_RETRIES: u32 = 3;
    /// The closed list of refusals a later delivery can pass: another writer won the graph, or
    /// the engine could not serve the call. Every other refusal is final.
    const RETRYABLE_CODES: &[&str] = &[
        "WRITE_CONFLICT",
        "STALE_VERSION",
        "STALE_CONTENT_VERSION",
        "STALE_CURSOR",
        "BUSY",
        "UNAVAILABLE",
        "ENGINE_UNAVAILABLE",
        "DURABLE_READ_UNAVAILABLE",
        "SERVING_PROJECTION_AHEAD",
        "AUDIT_UNAVAILABLE",
        "INTERNAL",
    ];

    /// How one claimed row that did not commit ends.
    #[derive(Debug, PartialEq, Eq)]
    pub(super) enum Settle {
        /// The lease is given back, and the row is redelivered after a pause.
        Retry(String),
        /// The row is resolved as not projectable.
        Reject(OutboxRejectReason, String),
    }

    impl Settle {
        fn invalid(error: impl ToString) -> Self {
            Self::Reject(OutboxRejectReason::InvalidEvent, error.to_string())
        }
    }

    /// The code a refusal text leads with.
    fn refusal_code(refusal: &str) -> &str {
        refusal.split_once(':').map_or(refusal, |(code, _)| code)
    }

    /// Whether a refused dispatch may pass later. A denial is the domain's own answer: the
    /// originator holds no role in the tenant, and no retry changes that.
    pub(super) fn classify(refusal: String) -> Settle {
        let code = refusal_code(&refusal);
        if RETRYABLE_CODES.contains(&code) {
            Settle::Retry(refusal)
        } else if code == "ACCESS_DENIED" {
            Settle::Reject(OutboxRejectReason::DomainRefused, refusal)
        } else {
            Settle::Reject(OutboxRejectReason::ProjectionFailed, refusal)
        }
    }

    fn reject_label(reason: OutboxRejectReason) -> &'static str {
        match reason {
            OutboxRejectReason::InvalidEvent => "invalid_event",
            OutboxRejectReason::DomainRefused => "domain_refused",
            OutboxRejectReason::ProjectionFailed => "projection_failed",
            OutboxRejectReason::Operator => "operator",
        }
    }

    /// How long a claimed row stays leased.
    const LEASE_MS: u64 = 60_000;
    /// How long an idle worker waits at most; a commit with outbox rows ends the wait.
    const IDLE: Duration = Duration::from_millis(500);

    /// Run the projection worker over the entries stream.
    pub async fn run(state: Arc<RwLock<ServerState>>) {
        run_stream(state, Stream::Entries).await
    }

    /// The component stream's loop, the mirror of [`run`].
    pub async fn run_components(state: Arc<RwLock<ServerState>>) {
        run_stream(state, Stream::Components).await
    }

    async fn run_stream(state: Arc<RwLock<ServerState>>, stream: Stream) {
        let mut standing = Standing::default();
        let mut turns = 0_u64;
        loop {
            turns += 1;
            medulla_observe::spawn::progress(
                medulla_observe::registry::tasks::ProgressCursor::Counter(turns),
                turns,
            );
            let arrivals = Arrivals::from_now(&state).await;
            match sweep_stream(&state, &mut standing, stream, now_ms()).await {
                Ok(true) => {}
                Ok(false) => arrivals.wait(IDLE).await,
                Err(error) => {
                    tracing::warn!(
                        code = "AGENT_LIBRARY_PROJECTION_SWEEP_FAILED",
                        %error,
                        "agent library projection sweep failed"
                    );
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    }

    fn now_ms() -> u64 {
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms()
    }

    /// One sweep over the deployment tenant's entry stream, in claim order.
    /// Returns whether it settled any row, so an idle or failing worker backs off.
    pub async fn sweep(
        state: &Arc<RwLock<ServerState>>,
        standing: &mut Standing,
    ) -> Result<bool, String> {
        sweep_stream(state, standing, Stream::Entries, now_ms()).await
    }

    /// One sweep over the deployment tenant's component stream, in claim order.
    pub async fn sweep_components(
        state: &Arc<RwLock<ServerState>>,
        standing: &mut Standing,
    ) -> Result<bool, String> {
        sweep_components_at(state, standing, now_ms()).await
    }

    /// [`sweep_components`] at the instant `now_ms`.
    pub async fn sweep_components_at(
        state: &Arc<RwLock<ServerState>>,
        standing: &mut Standing,
        now_ms: u64,
    ) -> Result<bool, String> {
        sweep_stream(state, standing, Stream::Components, now_ms).await
    }

    async fn sweep_stream(
        state: &Arc<RwLock<ServerState>>,
        standing: &mut Standing,
        stream: Stream,
        now_ms: u64,
    ) -> Result<bool, String> {
        let (anonymous, server) = {
            let state = state.read().await;
            (state.local_anonymous, state.context.clone())
        };
        let tenant = if anonymous {
            VerifiedRequestContext::anonymous_local(None)
                .tenant()
                .to_string()
        } else {
            server.request_policy()?.expected_tenant.clone()
        };
        let store = medulla_persistence_records::agent_library::shared_agent_library(state).await?;
        // Counted before the claim reads the store, so a row that lands in between is asked for.
        let writes = store.outbox_writes(&tenant)?;
        if !standing.follower.asks(Some(writes), now_ms) {
            return Ok(false);
        }
        if !standing.subscribed {
            let (store, tenant) = (Arc::clone(&store), tenant.clone());
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_subscribe(&tenant, stream.consumer(), stream.topic())
            })
            .await?;
            standing.subscribed = true;
        }
        let limit = standing.follower.page(projection_batch(state).await);
        let outcome = claim(&store, &tenant, limit, stream, now_ms).await?;
        if !outcome.dead_lettered.is_empty() {
            medulla_kernel::metrics::process().outbox_dead_lettered(
                stream.consumer(),
                stream.topic(),
                "exhausted",
                outcome.dead_lettered.len() as u64,
            );
        }
        let resolved = !outcome.dead_lettered.is_empty();
        let idle_until_ms = outcome.idle_until_ms;
        let (settled, unsettled) = if starts_at_the_head(&outcome.claims) {
            settle_page(state, &store, &tenant, outcome.claims, stream).await
        } else {
            (0, outcome.claims)
        };
        let progressed = resolved || settled > 0;
        if !unsettled.is_empty() {
            let released = release(&store, &tenant, unsettled).await;
            let leases_end = if released { 0 } else { LEASE_MS + 1 };
            standing.follower.stop(now_ms, progressed, leases_end);
        } else if let Some(idle_until_ms) = idle_until_ms {
            standing
                .follower
                .find_nothing(Some(writes), idle_until_ms, now_ms);
        } else {
            standing.follower.reach_end();
        }
        // Progress is a settled row. A sweep whose every claim failed reports none, so the
        // worker takes its idle back-off instead of spinning on the failing row.
        Ok(made_progress(settled))
    }

    /// Whether the claimed rows follow the settled part of the stream. They do not when an earlier
    /// row is still leased, for example by a process that ended: the rows cannot be acknowledged
    /// before that one, so they are not projected either. A claim counts an attempt of the first
    /// unresolved row only, which tells it from the rows behind it.
    fn starts_at_the_head(claims: &[MutationOutboxLease]) -> bool {
        claims.first().is_none_or(|lease| lease.attempt > 0)
    }

    /// Project the claimed rows in their order and settle them. The stream is strictly ordered:
    /// at the first row that can not be settled now the page ends. Returns how many rows settled
    /// and the leases of all others, in their order.
    async fn settle_page(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        claims: Vec<MutationOutboxLease>,
        stream: Stream,
    ) -> (usize, Vec<MutationOutboxLease>) {
        let mut settled = 0usize;
        let mut waiting = VecDeque::from(claims);
        // Rows whose projection is committed, or that project nothing, waiting for the one
        // transaction that acknowledges them. A crash before it redelivers them, and the stored
        // offset skips what is already in the graph.
        let mut projected = Vec::new();
        while !waiting.is_empty() {
            let run = project_run(state, store, tenant, &mut waiting, &mut projected, stream);
            let (reason, error) = match run.await {
                Ok(()) => continue,
                Err(Settle::Reject(reason, error)) => (reason, error),
                Err(Settle::Retry(error)) => {
                    tracing::warn!(
                        code = "AGENT_LIBRARY_PROJECTION_FAILED",
                        %error,
                        "agent library projection: one row failed and will be redelivered"
                    );
                    break;
                }
            };
            tracing::warn!(
                code = "AGENT_LIBRARY_PROJECTION_REJECTED",
                reason = reject_label(reason),
                %error,
                "agent library projection: one row was refused and is rejected"
            );
            let run = std::mem::take(&mut projected);
            let (acknowledged, left) = acknowledge(store, tenant, run, stream).await;
            settled += acknowledged;
            projected = left;
            if !projected.is_empty() {
                break;
            }
            let Some(refused) = waiting.front().cloned() else {
                break;
            };
            if !settle(store, tenant, refused, Some(reason), stream).await {
                break;
            }
            waiting.pop_front();
            settled += 1;
        }
        let (acknowledged, mut unsettled) = acknowledge(store, tenant, projected, stream).await;
        unsettled.extend(waiting);
        (settled + acknowledged, unsettled)
    }

    /// Project rows from the front of `waiting` with one commit of the tenant graph and move them
    /// to `projected`. A run holds rows of one originator, each of another subject, so the rights
    /// of each row are judged for its own writer and no row waits for the offset of another one.
    /// When the commit is refused, every row of the run commits alone, which names the row that is
    /// at fault. After an error that row is the first one of `waiting`.
    async fn project_run(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        waiting: &mut VecDeque<MutationOutboxLease>,
        projected: &mut Vec<MutationOutboxLease>,
        stream: Stream,
    ) -> Result<(), Settle> {
        let mut run: Vec<PlannedRow> = Vec::new();
        let mut subjects = HashSet::new();
        let mut ended = Ok(());
        for lease in waiting.iter() {
            match plan_row(state, store, tenant, lease, stream).await {
                Ok(row) => {
                    let other_writer = run
                        .first()
                        .is_some_and(|first| first.originator != row.originator);
                    if other_writer || !subjects.insert(row.subject.clone()) {
                        break;
                    }
                    run.push(row);
                }
                Err(error) => {
                    ended = Err(error);
                    break;
                }
            }
        }
        if commit_together(state, tenant, &run, stream).await {
            projected.extend(waiting.drain(..run.len()));
            return ended;
        }
        for row in run {
            if let Err(error) = commit_row(state, tenant, row, stream).await {
                let lease = waiting.front().cloned();
                match (error, lease) {
                    (Settle::Retry(error), Some(lease))
                        if refusal_code(&error) == "WRITE_CONFLICT" =>
                    {
                        project(state, store, tenant, &lease, stream).await?;
                    }
                    (error, _) => return Err(error),
                }
            }
            projected.extend(waiting.pop_front());
        }
        ended
    }

    /// Give the leases of the rows that did not settle back, so that the next claim gets them in
    /// their order. Returns whether that is done; the leases expire otherwise.
    async fn release(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        leases: Vec<MutationOutboxLease>,
    ) -> bool {
        let (store, tenant) = (Arc::clone(store), tenant.to_string());
        let released =
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_release_all(&tenant, &leases)
            })
            .await;
        if let Err(error) = &released {
            tracing::warn!(
                code = "AGENT_LIBRARY_PROJECTION_RELEASE_FAILED",
                %error,
                "agent library projection: the rows behind a failed one wait for their leases"
            );
        }
        released.is_ok()
    }

    /// Acknowledge a run of projected rows, in their order and in one transaction. A run that is
    /// refused settles row by row up to the first refused one, which the rows behind it must wait
    /// for. Returns how many rows settled and the leases of the others.
    async fn acknowledge(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        rows: Vec<MutationOutboxLease>,
        stream: Stream,
    ) -> (usize, Vec<MutationOutboxLease>) {
        if rows.is_empty() {
            return (0, rows);
        }
        let rows = Arc::new(rows);
        let (batch, target, scope) = (Arc::clone(&rows), Arc::clone(store), tenant.to_string());
        let together =
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                let leases: Vec<_> = batch
                    .iter()
                    .map(|lease| (lease, granted_at(lease)))
                    .collect();
                target.outbox_ack_all(&scope, &leases)
            })
            .await
            .is_ok();
        if together {
            return (rows.len(), Vec::new());
        }
        for (settled, lease) in rows.iter().enumerate() {
            if !settle(store, tenant, lease.clone(), None, stream).await {
                return (settled, rows[settled..].to_vec());
            }
        }
        (rows.len(), Vec::new())
    }

    /// Resolve one row, and say so when it could not be.
    async fn settle(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: MutationOutboxLease,
        reason: Option<OutboxRejectReason>,
        stream: Stream,
    ) -> bool {
        let resolved = resolve(store, tenant, lease, reason, stream).await;
        if let Err(error) = &resolved {
            tracing::warn!(
                code = "AGENT_LIBRARY_PROJECTION_SETTLE_FAILED",
                %error,
                "agent library projection: one row could not be resolved"
            );
        }
        resolved.is_ok()
    }

    /// The instant the lease of a row was granted. The row settles at it: the lease is fenced by
    /// its epoch, so a page that took longer than one lease still resolves the rows nobody
    /// re-claimed.
    fn granted_at(lease: &MutationOutboxLease) -> u64 {
        lease.lease_until_ms.saturating_sub(LEASE_MS)
    }

    /// A sweep made progress only when it settled a row: a claim whose every row failed
    /// leaves them on their lease, and the worker must back off, never spin on them.
    pub(super) fn made_progress(settled: usize) -> bool {
        settled > 0
    }

    /// `orchestration_limits.projection_batch` of the policy in force: the
    /// stored scheduler policy, else the default.
    async fn projection_batch(state: &Arc<RwLock<ServerState>>) -> u32 {
        let stored = {
            let current = state.read().await;
            medulla_persistence::scheduler_config_store::shared_scheduler_config_store(&current)
                .and_then(|store| store.get())
        };
        let limits = match stored {
            Ok(Some(json)) => serde_json::from_str::<SchedulerConfig>(&json)
                .map(|config| config.orchestration_limits)
                .unwrap_or_default(),
            _ => OrchestrationLimits::default(),
        };
        limits.projection_batch
    }

    async fn claim(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        limit: u32,
        stream: Stream,
        now_ms: u64,
    ) -> Result<OutboxClaimOutcome, String> {
        let mut budget = OutboxClaimBudget::one_tenant(limit, LEASE_MS, now_ms)?;
        let (store, tenant) = (Arc::clone(store), tenant.to_string());
        medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
            store.outbox_claim(&tenant, stream.consumer(), &mut budget)
        })
        .await
    }

    /// Project one leased row; `Ok` acknowledges it. Another writer of the tenant graph can
    /// commit between the offset read and the commit, so a lost race reads again at once, a
    /// bounded number of times.
    async fn project(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: &MutationOutboxLease,
        stream: Stream,
    ) -> Result<(), Settle> {
        let mut retries = 0;
        loop {
            let planned = plan_row(state, store, tenant, lease, stream).await;
            let committed = match planned {
                Ok(row) => commit_row(state, tenant, row, stream).await,
                Err(error) => Err(error),
            };
            match committed {
                Err(Settle::Retry(error))
                    if retries < WRITE_CONFLICT_RETRIES
                        && refusal_code(&error) == "WRITE_CONFLICT" =>
                {
                    retries += 1;
                }
                settled => return settled,
            }
        }
    }

    /// What one row commits to the tenant graph, decided against the offset the graph holds.
    struct PlannedRow {
        /// The registered agent the row commits as.
        originator: String,
        /// The agent or component the row is about.
        subject: String,
        /// `None` when the row writes nothing.
        write: Option<PlannedWrite>,
    }

    struct PlannedWrite {
        revision: u64,
        draft: ChangeEnvelopeDraft,
    }

    async fn plan_row(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: &MutationOutboxLease,
        stream: Stream,
    ) -> Result<PlannedRow, Settle> {
        // The originator of the row: the authenticated caller the gateway
        // recorded on the outbox event (`performing_actor`). Every projection
        // of the row commits as that principal (MEDULLA-PLACEMENT-R790.3).
        // The row's subject: an agent for the entry stream, a component for the
        // component stream. A row from another tenant is never read.
        let (event, component, originator) = match stream {
            Stream::Entries => {
                let Ok(event) = medulla_storage_recovery::codec::decode_ledger_record::<
                    AgentLibraryOutboxEvent,
                >(&lease.record.intent.payload) else {
                    return Err(Settle::invalid(
                        "the outbox event is not a valid event of this tenant",
                    ));
                };
                if event.validate().is_err() || event.entry.tenant_id != tenant {
                    return Err(Settle::invalid(
                        "the outbox event is not a valid event of this tenant",
                    ));
                }
                let originator = event.performing_actor.clone();
                (Some(event), None, originator)
            }
            Stream::Components => {
                let Ok(event) = medulla_storage_recovery::codec::decode_ledger_record::<
                    AgentComponentOutboxEvent,
                >(&lease.record.intent.payload) else {
                    return Err(Settle::invalid(
                        "the outbox event is not a valid event of this tenant",
                    ));
                };
                if event.validate().is_err() || event.component.tenant_id != tenant {
                    return Err(Settle::invalid(
                        "the outbox event is not a valid event of this tenant",
                    ));
                }
                let originator = event.performing_actor.clone();
                (None, Some(event.component), originator)
            }
        };
        let agent_id = match (&event, &component) {
            (Some(event), _) => event.entry.agent_id.clone(),
            (None, Some(component)) => component.component_id.clone(),
            (None, None) => return Err(Settle::invalid("the outbox event names no subject")),
        };
        let (anonymous, server, registered) = {
            let state = state.read().await;
            (
                state.local_anonymous,
                state.context.clone(),
                state.isolation.registered_agent_ids(),
            )
        };
        // The row names its actor by persistence id; the projection acts as the registered
        // agent that persistence id belongs to, because the access chokepoint decides only
        // for a registered agent id. A row whose actor is no registered agent is refused.
        let originator = if anonymous {
            originator
        } else {
            VerifiedRequestContext::agent_id_for_persistence_id(
                &originator,
                registered.iter().map(String::as_str),
            )
            .ok_or_else(|| {
                Settle::invalid(
                    "AGENT_LIBRARY_ORIGINATOR_UNKNOWN: the outbox event's performing actor is no registered agent; its projection is refused",
                )
            })?
        };
        let graph = graph_of(tenant)?;
        let session = session_key(tenant, &agent_id, stream);
        let context = service_context(anonymous, &server, &originator, session.clone())?;
        // The graph is the tenant's own, so the originator reaches it with its tenant role
        // (MEDULLA-IDENTITY-R765.3) and with nothing else.
        medulla_server_api::api::reentry::ensure_internal_tenant_graph(
            state, 0, &context, &graph, &session,
        )
        .await
        .map_err(classify)?;
        let stored =
            stored_offset(state, &context, &graph, tenant, &agent_id, stream.source()).await?;
        let previous_digest = match stored {
            Some(_) => {
                let object_id = content_object_id(stream.source(), &agent_id);
                stored_digest(state, &context, &graph, tenant, object_id).await?
            }
            None => None,
        };
        let step = match (&event, &component) {
            (Some(event), _) => {
                let previous_entry = match stored {
                    Some(revision) => previous_revision(store, tenant, &agent_id, revision)
                        .await
                        .map_err(Settle::Retry)?,
                    None => None,
                };
                plan_step(event.kind, &event.entry, stored, previous_entry.as_ref())
            }
            (None, Some(component)) => {
                let previous = match stored {
                    Some(revision) => {
                        previous_component_revision(store, tenant, &agent_id, revision)
                            .await
                            .map_err(Settle::Retry)?
                    }
                    None => None,
                };
                plan_component_step(component, stored, previous.as_ref())
            }
            (None, None) => return Err(Settle::invalid("the outbox event names no subject")),
        };
        let draft = draft_for_step(stream.source(), tenant, &agent_id, &step, previous_digest)
            .map_err(Settle::invalid)?;
        let write = match (step, draft) {
            (ProjectionStep::Commit { revision, .. }, Some(draft)) => {
                Some(PlannedWrite { revision, draft })
            }
            _ => None,
        };
        Ok(PlannedRow {
            originator,
            subject: agent_id,
            write,
        })
    }

    /// The tenant's own graph.
    fn graph_of(tenant: &str) -> Result<String, Settle> {
        let tenant = medulla_identity_core_types_relations::tenancy::TenantId::new(tenant)
            .map_err(Settle::invalid)?;
        Ok(medulla_identity_core_types_relations::tenancy::tenant_graph(&tenant))
    }

    fn session_key(tenant: &str, subject: &str, stream: Stream) -> String {
        let partition = cursor_partition(subject);
        format!("{}:{tenant}:{partition}", stream.consumer())
    }

    /// Commit one planned row; one that writes nothing is done.
    async fn commit_row(
        state: &Arc<RwLock<ServerState>>,
        tenant: &str,
        row: PlannedRow,
        stream: Stream,
    ) -> Result<(), Settle> {
        let Some(PlannedWrite { revision, draft }) = row.write else {
            return Ok(());
        };
        let session = session_key(tenant, &row.subject, stream);
        let method = Method::ApplyChangeEnvelopeDraft {
            draft: Box::new(draft),
        };
        let key = format!("{session}:{revision}");
        let response = write_as(state, tenant, &row.originator, key, method).await?;
        match response.refusal_text() {
            Some(refusal) => Err(classify(refusal)),
            None => Ok(()),
        }
    }

    /// Commit the rows of one run in their order with one commit of the graph, all of them or
    /// none. Returns whether every row is in the graph now.
    async fn commit_together(
        state: &Arc<RwLock<ServerState>>,
        tenant: &str,
        run: &[PlannedRow],
        stream: Stream,
    ) -> bool {
        use sha2::{Digest, Sha256};
        let writes: Vec<_> = run.iter().filter_map(|row| row.write.as_ref()).collect();
        let Some(first) = run.first().filter(|_| writes.len() != 1) else {
            // One row commits alone, and its own refusal is the answer.
            return run.is_empty();
        };
        if writes.is_empty() {
            return true;
        }
        let mut content = Sha256::new();
        for write in &writes {
            content.update(write.draft.envelope_id.as_bytes());
            content.update([0]);
        }
        let key = format!(
            "{}:{tenant}:page:{}",
            stream.consumer(),
            hex::encode(content.finalize())
        );
        let method = Method::ApplyChangeEnvelopeDrafts {
            drafts: writes.iter().map(|write| write.draft.clone()).collect(),
        };
        let Ok(response) = write_as(state, tenant, &first.originator, key, method).await else {
            return false;
        };
        let Some(ResultPayload::Json(batch)) = response.result else {
            return false;
        };
        serde_json::from_value::<ChangeEnvelopeBatch>(batch).is_ok_and(|batch| {
            batch.results.len() == writes.len()
                && !batch
                    .results
                    .iter()
                    .any(|result| matches!(result, ChangeEnvelopeOutcome::Conflict(_)))
        })
    }

    /// Dispatch one write to the tenant graph as `originator`.
    async fn write_as(
        state: &Arc<RwLock<ServerState>>,
        tenant: &str,
        originator: &str,
        key: String,
        method: Method,
    ) -> Result<Response, Settle> {
        let (anonymous, server) = {
            let state = state.read().await;
            (state.local_anonymous, state.context.clone())
        };
        let context = service_context(anonymous, &server, originator, key)?;
        let request = Request {
            id: 0,
            graph: graph_of(tenant)?,
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        };
        Ok(
            medulla_server_api::api::reentry::dispatch_verified_request(state, request, context)
                .await,
        )
    }

    /// The stored entry revision `revision` of `agent_id`, the one whose
    /// triples the graph holds.
    async fn previous_revision(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        agent_id: &str,
        revision: u64,
    ) -> Result<Option<AgentLibraryEntry>, String> {
        let (store, tenant, agent_id) =
            (Arc::clone(store), tenant.to_string(), agent_id.to_string());
        let revisions =
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.revisions(&tenant, &agent_id)
            })
            .await?;
        Ok(revisions
            .into_iter()
            .find(|entry| entry.entry_revision == revision))
    }

    /// The stored component revision `revision` of `component_id`, the one whose triples the
    /// graph holds.
    async fn previous_component_revision(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        component_id: &str,
        revision: u64,
    ) -> Result<Option<AgentComponentEntry>, String> {
        let (store, tenant, component_id) = (
            Arc::clone(store),
            tenant.to_string(),
            component_id.to_string(),
        );
        let revisions =
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.component_revisions(&tenant, &component_id)
            })
            .await?;
        Ok(revisions
            .into_iter()
            .find(|entry| entry.entry_revision == revision))
    }

    /// The consumer offset of `agent_id`: the position of the change cursor
    /// the last committed projection envelope carried.
    async fn stored_offset(
        state: &Arc<RwLock<ServerState>>,
        context: &VerifiedRequestContext,
        graph: &str,
        tenant: &str,
        agent_id: &str,
        source: &str,
    ) -> Result<Option<u64>, Settle> {
        let method = Method::GetChangeCursor {
            source: source.to_string(),
            partition: cursor_partition(agent_id),
            tenant: tenant.to_string(),
        };
        let cursor: Option<ChangeCursor> = read_stored(state, context, graph, method).await?;
        match cursor.map(|cursor| cursor.position) {
            Some(CursorPosition::Sequence(revision)) => Ok(Some(revision)),
            Some(_) => Err(Settle::Retry(
                "the stored projection offset is not an entry revision".to_string(),
            )),
            None => Ok(None),
        }
    }

    /// The digest of the content version the graph holds for `object_id`.
    async fn stored_digest(
        state: &Arc<RwLock<ServerState>>,
        context: &VerifiedRequestContext,
        graph: &str,
        tenant: &str,
        object_id: String,
    ) -> Result<Option<String>, Settle> {
        let method = Method::GetContentVersion {
            object_id,
            tenant: tenant.to_string(),
        };
        let version: Option<ContentVersion> = read_stored(state, context, graph, method).await?;
        Ok(version.map(|version| version.digest))
    }

    /// Read one stored delivery record of the graph as the originator. A record that does not
    /// decode is left for the bounded attempts: no revision is written over a corrupt offset.
    async fn read_stored<T: serde::de::DeserializeOwned>(
        state: &Arc<RwLock<ServerState>>,
        context: &VerifiedRequestContext,
        graph: &str,
        method: Method,
    ) -> Result<Option<T>, Settle> {
        let corrupt = || Settle::Retry("the stored projection offset is corrupt".to_string());
        let request = Request {
            id: 0,
            graph: graph.to_string(),
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        };
        let response = medulla_server_api::api::reentry::dispatch_verified_request(
            state,
            request,
            context.clone(),
        )
        .await;
        if let Some(refusal) = response.refusal_text() {
            return Err(classify(refusal));
        }
        match response.result {
            Some(ResultPayload::Raw(bytes)) => medulla_types::msgpack::decode_bounded(
                &bytes,
                medulla_types::msgpack::MsgpackLimits::new(64 * 1024, 1_000, 16),
            )
            .map_err(|_| corrupt()),
            Some(ResultPayload::Json(value)) => {
                serde_json::from_value(value).map_err(|_| corrupt())
            }
            None => Ok(None),
            Some(_) => Err(corrupt()),
        }
    }

    /// The context one projection write of the row commits under
    /// (MEDULLA-PLACEMENT-R790.3, the Agent Library row): the projection acts
    /// as the authenticated caller the gateway recorded on the outbox event
    /// (`performing_actor`), holding exactly the row's scope set — minted the
    /// way the job runner mints a job's context. A row that names no actor is
    /// refused with a typed code, never run as a service actor. The anonymous
    /// local owner runs under its own identity; each secured dispatch gets a
    /// fresh nonce, and the offset cursor's `expected_previous` refuses a
    /// re-delivered revision, so a retry converges on the same revision
    /// instead of writing twice.
    fn service_context(
        anonymous: bool,
        server: &medulla_server_api_knob_config::server_context::ServerContext,
        originator: &str,
        key: String,
    ) -> Result<VerifiedRequestContext, Settle> {
        if anonymous {
            return Ok(VerifiedRequestContext::anonymous_local(Some(key)));
        }
        originator_context(server, originator)
    }

    #[cfg(feature = "jobs")]
    fn originator_context(
        server: &medulla_server_api_knob_config::server_context::ServerContext,
        originator: &str,
    ) -> Result<VerifiedRequestContext, Settle> {
        if originator.trim().is_empty() {
            return Err(Settle::invalid(
                "AGENT_LIBRARY_NO_ORIGINATOR: the outbox event names no performing actor; its projection is refused",
            ));
        }
        let tenant = server
            .request_policy()
            .map_err(|error| Settle::Retry(error.to_string()))?
            .expected_tenant
            .clone();
        let authority = medulla_jobs::actor_authority::actor_authority(
            originator,
            &tenant,
            medulla_jobs::actor_authority::AGENT_LIBRARY_PROJECTION_SCOPES,
        )
        .map_err(|error| {
            Settle::invalid(format!(
                "the agent library projection authority was not captured: {error:?}"
            ))
        })?;
        Ok(VerifiedRequestContext::acting_for_job(
            &authority,
            &format!("service:{PROJECTION_SERVICE}"),
        ))
    }

    /// The fail-closed answer of a build that carries no job authority: without
    /// the `jobs` feature there is no captured originator record to mint from,
    /// and a projection never falls back to a service actor (MEDULLA-
    /// PLACEMENT-R790.3), so every write is refused with a typed code.
    #[cfg(not(feature = "jobs"))]
    fn originator_context(
        _server: &medulla_server_api_knob_config::server_context::ServerContext,
        _originator: &str,
    ) -> Result<VerifiedRequestContext, Settle> {
        Err(Settle::Reject(
            OutboxRejectReason::ProjectionFailed,
            "AGENT_LIBRARY_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the projection is refused"
                .to_string(),
        ))
    }

    async fn resolve(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: MutationOutboxLease,
        reason: Option<OutboxRejectReason>,
        stream: Stream,
    ) -> Result<(), String> {
        let now_ms = granted_at(&lease);
        let (store, tenant) = (Arc::clone(store), tenant.to_string());
        let Some(reason) = reason else {
            return medulla_server_api::api::dispatch_support::blocking_task(
                BLOCKING_TASK,
                move || store.outbox_ack(&tenant, &lease, now_ms),
            )
            .await;
        };
        medulla_kernel::metrics::process().outbox_dead_lettered(
            stream.consumer(),
            stream.topic(),
            reject_label(reason),
            1,
        );
        let write = OutboxWrite::Reject {
            lease: Box::new(lease),
            reason,
            now_ms,
        };
        medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
            store.outbox_write(&tenant, write).map(drop)
        })
        .await
    }
}

#[cfg(all(test, feature = "rdf"))]
mod tests {
    use super::*;
    use medulla_agent_types::agent_component::{
        AgentComponentEntry, AgentComponentKind, ComponentDependency,
    };
    use medulla_agent_types::agent_library::{
        AgentLibraryEntry, AgentLibraryLifecycle, AgentLibraryMutationKind,
    };
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::change_envelope::CursorPosition;

    // spec: MEDULLA-PLACEMENT-R790.3
    #[cfg(feature = "redb")]
    #[test]
    fn a_sweep_whose_every_claimed_row_failed_reports_no_progress() {
        // Five rows claimed, none settled: the worker takes its idle back-off between sweeps.
        assert!(!worker::made_progress(0));
        assert!(worker::made_progress(1));
    }

    // spec: MEDULLA-ORCH-VOCAB-R003.6.1
    #[cfg(feature = "redb")]
    #[test]
    fn a_denial_is_final_and_a_lost_race_is_retried() {
        use medulla_transaction::OutboxRejectReason;
        use worker::{classify, Settle};
        for (refusal, reason) in [
            ("ACCESS_DENIED: no role", OutboxRejectReason::DomainRefused),
            ("SHACL_VIOLATION: x", OutboxRejectReason::ProjectionFailed),
        ] {
            assert_eq!(
                classify(refusal.to_string()),
                Settle::Reject(reason, refusal.to_string())
            );
        }
        for refusal in ["WRITE_CONFLICT: expected 1", "ENGINE_UNAVAILABLE", "BUSY"] {
            assert_eq!(
                classify(refusal.to_string()),
                Settle::Retry(refusal.to_string())
            );
        }
    }

    fn pin(component_id: &str, kind: AgentComponentKind) -> ComponentDependency {
        ComponentDependency {
            component_id: component_id.to_string(),
            kind,
            definition_digest: "a".repeat(64),
        }
    }

    pub(super) fn entry(revision: u64, lifecycle: AgentLibraryLifecycle) -> AgentLibraryEntry {
        AgentLibraryEntry {
            schema_version: 1,
            agent_id: "agent-a".to_string(),
            package_id: "package-a".to_string(),
            version: "1.0.0".to_string(),
            role: "researcher".to_string(),
            role_digest: "b".repeat(64),
            system_prompt: pin("prompt:a", AgentComponentKind::SystemPrompt),
            tools: Vec::new(),
            skills: Vec::new(),
            model_profile: pin("model:default", AgentComponentKind::ModelProfile),
            model_identity: "model:default".to_string(),
            ontologies: Vec::new(),
            tenant_id: "tenant-a".to_string(),
            actor_scope: "definition:builder".to_string(),
            purpose_id: "agent-library:definition".to_string(),
            policy_digest: "c".repeat(64),
            source_revision: format!("source:{revision}"),
            source_revision_digest: "d".repeat(64),
            runtime: Default::default(),
            instantiated_from: None,
            entry_revision: revision,
            lifecycle,
            definition_digest: "e".repeat(64),
            created_at_ms: 1,
            updated_at_ms: revision,
        }
    }

    // spec: MEDULLA-ORCH-VOCAB-R003.6.1
    #[test]
    fn replay_writes_nothing_newer_replaces_and_retire_removes() {
        let publish = AgentLibraryMutationKind::Publish;
        let first = entry(1, AgentLibraryLifecycle::Published);
        let second = entry(2, AgentLibraryLifecycle::Published);

        // The first revision adds its triples and moves the offset from none.
        let ProjectionStep::Commit {
            revision,
            previous,
            remove,
            add,
        } = plan_step(publish, &first, None, None)
        else {
            panic!("a first publish commits");
        };
        assert_eq!((revision, previous), (1, None));
        assert!(remove.is_empty());
        assert!(add.contains("memberOfLibrary"));

        // A replayed or older row writes nothing.
        assert_eq!(
            plan_step(publish, &first, Some(1), Some(&first)),
            ProjectionStep::Skip
        );
        assert_eq!(
            plan_step(publish, &first, Some(2), Some(&second)),
            ProjectionStep::Skip
        );

        // A newer revision removes the stored revision's triples, then adds its own.
        let step = plan_step(publish, &second, Some(1), Some(&first));
        let held = Some("f".repeat(64));
        let draft = draft_for_step(CURSOR_SOURCE, "tenant-a", "agent-a", &step, held.clone())
            .unwrap()
            .expect("a newer revision commits");
        let methods: Vec<&Method> = draft
            .mutation
            .operations
            .iter()
            .map(|operation| &operation.method)
            .collect();
        assert!(matches!(methods[0], Method::RemoveTriples { .. }));
        assert!(matches!(methods[1], Method::AddTriples { .. }));
        // The new content version chains from the one the graph holds.
        assert_eq!(draft.content_version.previous_digest, held);
        let cursor = draft.cursor.expect("the offset rides the same commit");
        assert_eq!(cursor.source, CURSOR_SOURCE);
        assert_eq!(cursor.position, CursorPosition::Sequence(2));
        assert_eq!(cursor.expected_previous, Some(CursorPosition::Sequence(1)));

        // A retire removes the stored triples and adds none.
        let tombstone = entry(3, AgentLibraryLifecycle::Retired);
        let ProjectionStep::Commit { remove, add, .. } = plan_step(
            AgentLibraryMutationKind::Retire,
            &tombstone,
            Some(2),
            Some(&second),
        ) else {
            panic!("a retire of a projected entry commits");
        };
        assert!(remove.contains("memberOfLibrary"));
        assert!(add.is_empty());

        // A retire of a never-projected entry, and a skip, draft nothing.
        assert_eq!(
            plan_step(AgentLibraryMutationKind::Retire, &tombstone, None, None),
            ProjectionStep::Skip
        );
        assert!(draft_for_step(
            CURSOR_SOURCE,
            "tenant-a",
            "agent-a",
            &ProjectionStep::Skip,
            None
        )
        .unwrap()
        .is_none());
    }

    fn card(revision: u64, lifecycle: AgentLibraryLifecycle) -> AgentComponentEntry {
        use medulla_agent_types::agent_component::{
            AgentComponentDraft, AgentComponentKind, DraftPublication, DraftSubject,
        };
        let digest = format!("sha256:{}", "1".repeat(64));
        let mut draft = AgentComponentDraft::bare(
            DraftSubject {
                component_id: "card-a",
                kind: AgentComponentKind::A2aAgentCard,
                version: "1.0.0",
                content_digest: &digest,
                summary: "card",
            },
            DraftPublication {
                tenant_id: "tenant-a",
                actor_scope: "agent-builder",
                purpose_id: "agent-construction",
                policy_digest: &digest,
                source_revision: "rev-1",
                source_revision_digest: &digest,
            },
        );
        draft.declared_capabilities = vec!["urn:vendor:summarize".to_string()];
        let mut entry = AgentComponentEntry::publish(draft, 1, 1).expect("the card publishes");
        entry.entry_revision = revision;
        entry.lifecycle = lifecycle;
        entry
    }

    // spec: MEDULLA-ORCH-VOCAB-R003.6
    #[test]
    fn component_step_replays_replaces_and_retires() {
        let first = card(1, AgentLibraryLifecycle::Published);
        let second = card(2, AgentLibraryLifecycle::Published);

        let ProjectionStep::Commit {
            revision,
            previous,
            remove,
            add,
        } = plan_component_step(&first, None, None)
        else {
            panic!("a first publish commits");
        };
        assert_eq!((revision, previous), (1, None));
        assert!(remove.is_empty());
        assert!(add.contains("providesCapability"));

        // A replayed or older row writes nothing.
        assert_eq!(
            plan_component_step(&first, Some(1), Some(&first)),
            ProjectionStep::Skip
        );
        assert_eq!(
            plan_component_step(&first, Some(2), Some(&second)),
            ProjectionStep::Skip
        );

        // A newer revision removes the stored triples, then adds its own, under the component source.
        let step = plan_component_step(&second, Some(1), Some(&first));
        let draft = draft_for_step(COMPONENT_CURSOR_SOURCE, "tenant-a", "card-a", &step, None)
            .unwrap()
            .expect("a newer revision commits");
        assert!(draft.envelope_id.starts_with("agent-component-projection:"));
        let cursor = draft.cursor.expect("the offset rides the same commit");
        assert_eq!(cursor.source, COMPONENT_CURSOR_SOURCE);
        assert_eq!(cursor.expected_previous, Some(CursorPosition::Sequence(1)));

        // A retire removes the stored triples and adds none.
        let retired = card(3, AgentLibraryLifecycle::Retired);
        let ProjectionStep::Commit { remove, add, .. } =
            plan_component_step(&retired, Some(2), Some(&second))
        else {
            panic!("a retire of a projected card commits");
        };
        assert!(remove.contains("providesCapability"));
        assert!(add.is_empty());
        assert_eq!(
            plan_component_step(&retired, None, None),
            ProjectionStep::Skip
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[cfg(feature = "jobs")]
    #[test]
    fn the_projection_commits_as_the_performing_actor_with_the_rows_scope_set() {
        use medulla_jobs::actor_authority::{actor_authority, AGENT_LIBRARY_PROJECTION_SCOPES};
        use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

        // The registry set is the classification table's Agent Library row.
        assert_eq!(
            AGENT_LIBRARY_PROJECTION_SCOPES,
            &["ingest:write", "ingest:read"]
        );

        // The originator record is the outbox event's `performing_actor` —
        // the authenticated caller the gateway recorded on the mutation.
        let authority = actor_authority(
            "agent:builder",
            "tenant-library",
            AGENT_LIBRARY_PROJECTION_SCOPES,
        )
        .expect("the performing actor's record captures");
        assert_eq!(authority.originator, "agent:builder");
        assert_eq!(authority.tenant, "tenant-library");
        let mut row_scopes: Vec<String> = AGENT_LIBRARY_PROJECTION_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        row_scopes.sort();
        assert_eq!(
            authority.scopes, row_scopes,
            "the record holds the row's set"
        );

        // The runner's mint gives the performing actor its own context:
        // principal and agent id the actor, the record's tenant and scopes,
        // the projection service as acting host and first delegation link.
        let runner = "service:agent-library-projection";
        let context = VerifiedRequestContext::acting_for_job(&authority, runner);
        assert_eq!(context.agent_id(), context.principal());
        assert_eq!(context.agent_id(), "agent:builder");
        assert_eq!(context.tenant(), "tenant-library");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![runner.to_string(), "agent:builder".to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(runner)
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[cfg(feature = "jobs")]
    #[test]
    fn a_row_with_no_performing_actor_names_no_originator() {
        // The record refuses an empty originator rather than fabricating an
        // actor; the mint answers the typed refusal instead of running.
        assert!(medulla_jobs::actor_authority::actor_authority(
            "",
            "tenant-library",
            medulla_jobs::actor_authority::AGENT_LIBRARY_PROJECTION_SCOPES
        )
        .is_err());
    }
}
