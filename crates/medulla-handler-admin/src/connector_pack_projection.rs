//! The connector-pack projection worker: the first Agent Library outbox
//! consumer (PB1, pack design §7.2, X10).
//!
//! Every committed import publishes one `medulla.connector-pack.import.v1` row on
//! its tenant's Agent Library outbox. This worker claims those rows and, for
//! each, projects its connector's CURRENT head into the `pack__<connector>`
//! graph and flips the head visible (the readiness gate) -- never the record
//! it leased, so a stale worker can never roll a newer projection back, and a
//! re-delivered row is idempotent.
//!
//! * A projected (or already visible) head is acknowledged.
//! * A failed projection is recorded on the head as `failed` (shown by
//!   `Status`, re-driven by the next import or by `ConnectorPack.Reproject`)
//!   and the row is REJECTED at once rather than burning its bounded retries,
//!   so it never holds the stream (X10-R2).
//! * A row that is not a pack import record is rejected as an invalid event.
//!
//! The pack projection commits as the principal that imported the pack, named
//! on the import record (MEDULLA-PLACEMENT-R790.3); it is started once, after
//! catalog recovery, and polls the deployment tenant's outbox.
//!
//! Native component revisions are drained by a second durable consumer on the
//! component revision topic ([`worker::native`], MEDULLA-TYPED-PACKS-R002.12),
//! started beside it and sharing its claim, settle, tenant and service-identity
//! helpers.

use std::sync::Arc;

use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;

/// Start the singleton projection worker. A build without the Agent Library,
/// the Blob CAS or the SHACL projection has nothing to project.
pub fn spawn(state: Arc<RwLock<ServerState>>) {
    #[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
    {
        // Both sweeps are registered tasks (MEDULLA-OBSERVE-R003.6); each reports one progress
        // call per turn of its loop.
        medulla_observe::spawn::spawn(
            medulla_observe::registry::tasks::TaskSpec {
                name: "connector-pack-projection-native".to_string(),
                owner: "h-admin".to_string(),
                kind: medulla_observe::registry::tasks::TaskKind::Projection,
            },
            worker::native::run(Arc::clone(&state)),
        );
        medulla_observe::spawn::spawn(
            medulla_observe::registry::tasks::TaskSpec {
                name: "connector-pack-projection".to_string(),
                owner: "h-admin".to_string(),
                kind: medulla_observe::registry::tasks::TaskKind::Projection,
            },
            worker::run(state),
        );
    }
    #[cfg(not(all(feature = "redb", feature = "blob", feature = "shacl")))]
    drop(state);
}

pub mod pack_admin;

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
pub(crate) mod failure_words;

#[cfg(all(feature = "redb", feature = "blob", feature = "shacl"))]
pub mod worker {
    use std::collections::{BTreeSet, VecDeque};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use tokio::sync::RwLock;

    use medulla_kernel::lock_recovery::LockRecovery;

    use medulla_catalog_types::{
        connector_pack::PackImportRecord, connector_pack::CONNECTOR_PACK_IMPORT_TOPIC,
    };
    use medulla_mutation_types::mutation_scope::MutationOutboxLease;
    use medulla_transaction::{OutboxClaimBudget, OutboxClaimOutcome, OutboxRejectReason};

    use medulla_connector_pack_records::connector_pack_rows::projection_retry::FailedAttempt;
    use medulla_method_contract::contract::ResourceId;
    use medulla_persistence_catalog_ledgers::connector_pack::admin::ConnectorPackAdminExt;
    use medulla_persistence_catalog_ledgers::connector_pack::projection::{
        ConnectorPackProjectionExt, ConnectorPackProjectionRetryExt,
    };
    use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
    use medulla_persistence_records::agent_library::arrivals::Arrivals;
    use medulla_persistence_records::agent_library::AgentLibraryStore;
    use medulla_server_api::state::ServerState;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;
    use medulla_transaction::OutboxWrite;

    #[cfg(feature = "jobs")]
    use medulla_jobs::actor_authority::{
        CONNECTOR_CATALOG_SCOPES as CATALOG_SCOPES, CONNECTOR_PACK_PROJECTION_SCOPES as PACK_SCOPES,
    };
    /// Without the job authority every write is refused, whatever it asks for.
    #[cfg(not(feature = "jobs"))]
    const PACK_SCOPES: &[&str] = &[];
    #[cfg(not(feature = "jobs"))]
    const CATALOG_SCOPES: &[&str] = &[];

    mod catalog;
    pub(crate) mod native;
    mod window;

    /// The label a failed blocking store task names.
    const BLOCKING_TASK: &str = "connector pack projection";

    /// The worker's one durable consumer name on every tenant's outbox.
    ///
    /// A durable subscription binds a consumer to ONE topic for good: moving
    /// it would move the consumer's whole ordered stream while its cursor
    /// still names positions in the old one, so the outbox refuses it. The
    /// import topic was renamed with the engine (`eg.connector-pack.import.v1`
    /// became `medulla.connector-pack.import.v1`); a store written before the
    /// rename still holds the previous consumer, subscribed to the retired
    /// topic, under the name `connector-pack-projection`. Reusing that name
    /// made every sweep fail on the refused subscription, so no import was
    /// ever projected and the catalog stayed dark. The consumer on the current
    /// topic is therefore a distinct identity; the retired one is never read
    /// again and its history is not replayed.
    pub const CONSUMER: &str = "connector-pack-projection-v2";
    /// Rows a sweep holds at most: claimed and not yet settled. The stream settles in its order,
    /// so the rows behind a slow connector wait here when they are done. A row is a few hundred
    /// bytes, and the bound is only there so that it has one.
    const HELD: usize = 1024;
    /// How long a claimed row stays leased. One that is still worked on after that is claimed
    /// again by the same sweep, which goes on with the new lease, up to [`longest`].
    const LEASE_MS: u64 = 120_000;
    /// How long one projection may run, its waiting for others included. The sweep then gives it
    /// up, so its row settles and its lease is not renewed any further. The default is many times
    /// what the largest pack takes, and with [`LEASE_MS`] the most the knob allows ends before the
    /// outbox gives the row up by itself.
    fn longest() -> Duration {
        let knobs = medulla_server_request_context::knob_config::knobs();
        Duration::from_secs(knobs.connector_pack_projection_longest_s)
    }
    /// How long the note about a projection that was given up may take.
    const NOTED: Duration = Duration::from_secs(30);
    /// How often a sweep that goes on and on says what it did.
    const REPORTED: Duration = Duration::from_secs(60);
    /// How long an idle worker waits at most; a commit with outbox rows ends the wait.
    const IDLE: Duration = Duration::from_millis(500);

    /// How many packs one sweep projects side by side: each reasons on one core, so more of them
    /// than the process has cores only wait for each other. A container's CPU limit counts.
    fn packs_side_by_side() -> usize {
        medulla_resource::detect_capacity().reserved_cpus().max(1)
    }

    /// A durable consumer and the topic it reads.
    type Reader = (&'static str, &'static str);
    const IMPORTS: Reader = (CONSUMER, CONNECTOR_PACK_IMPORT_TOPIC);

    /// What one row came to: the reason it is rejected, and whether a graph was committed.
    type Outcome = (Option<OutboxRejectReason>, bool);

    /// What a sweep decides: the connector of an import, or of a retry that is due. An import
    /// that cannot be read has none.
    type Record = Option<ResourceId>;

    /// The deployment tenant's import stream as one sweep works on it, with the retries that are
    /// due beside it. A row of the window has a lease unless it is a retry.
    struct ImportStream<'s, C> {
        state: &'s Arc<RwLock<ServerState>>,
        store: &'s Arc<AgentLibraryStore>,
        tenant: &'s str,
        clock: C,
        /// Rows that land after the last claim.
        arrivals: Option<Arrivals>,
        /// The leases of the claimed rows that are not settled, in the order of the stream.
        held: VecDeque<MutationOutboxLease>,
        /// The connectors of the retries that are not decided.
        retried: Retried,
        committed_graphs: usize,
        settled: usize,
        /// The most rows that were worked on at once and that rested at once, since the last report.
        most: (usize, usize),
        since: Instant,
    }

    type Retried = Arc<std::sync::Mutex<BTreeSet<ResourceId>>>;

    fn undecided(retried: &Retried) -> std::sync::MutexGuard<'_, BTreeSet<ResourceId>> {
        retried.lock_or_panic("the retries of a projection sweep")
    }

    /// The place of a row in the window: one of the stream, or the retry of a connector.
    enum Place {
        Import,
        Retry(ResourceId),
    }

    impl<C: Fn() -> RetryAt> window::Stream for ImportStream<'_, C> {
        type Lease = Place;
        type Record = Record;
        type Outcome = Outcome;

        async fn claim(
            &mut self,
            rows: usize,
        ) -> Result<Vec<window::Row<Self::Lease, Self::Record>>, String> {
            medulla_observe::spawn::heartbeat();
            self.arrivals = Some(Arrivals::from_now(self.state).await);
            let rows = u32::try_from(rows).unwrap_or(u32::MAX);
            let outcome = claim(self.store, self.tenant, CONSUMER, rows).await?;
            count_dead_lettered(&outcome, CONSUMER, CONNECTOR_PACK_IMPORT_TOPIC);
            let mut claimed = self.retries().await;
            for lease in outcome.claims {
                let same = |held: &&mut MutationOutboxLease| {
                    (&held.record.batch_id, held.record.ordinal)
                        == (&lease.record.batch_id, lease.record.ordinal)
                };
                if let Some(held) = self.held.iter_mut().find(same) {
                    // Its lease ran out while it is worked on.
                    *held = lease;
                    continue;
                }
                let record = connector_of(&lease);
                claimed.push(row(Place::Import, record));
                self.held.push_back(lease);
            }
            self.report_head();
            Ok(claimed)
        }

        async fn arrival(&mut self) {
            match self.arrivals.take() {
                Some(arrivals) => arrivals.wait(IDLE).await,
                None => tokio::time::sleep(IDLE).await,
            }
        }

        /// The stream is strictly ordered: runs of projected rows are acknowledged together,
        /// and a rejected row settles between them. What a retry came to stands at its pack.
        async fn settle(&mut self, rows: Vec<(Self::Lease, Option<Outcome>)>) {
            let mut acknowledged = Vec::new();
            self.settled += rows.len();
            for (place, outcome) in rows {
                // A task that failed rejects its row as a failed projection (dead-lettered and
                // counted), so the ordered stream still moves past it.
                let failed = (Some(OutboxRejectReason::ProjectionFailed), false);
                let (reason, projected) = outcome.unwrap_or(failed);
                let lease = match place {
                    Place::Import => self.held.pop_front(),
                    Place::Retry(connector) => {
                        // Also for a task that failed and could not say so itself.
                        undecided(&self.retried).remove(&connector);
                        self.committed_graphs += usize::from(projected);
                        None
                    }
                };
                let Some(lease) = lease else { continue };
                let Some(reason) = reason else {
                    acknowledged.push((lease, projected));
                    continue;
                };
                self.acknowledge(std::mem::take(&mut acknowledged)).await;
                settle(self.store, self.tenant, lease, Some(reason), IMPORTS).await;
            }
            self.acknowledge(acknowledged).await;
            self.report_head();
            if self.since.elapsed() >= REPORTED {
                self.report_progress();
            }
        }

        fn occupied(&mut self, working: usize, resting: usize) {
            self.most = (self.most.0.max(working), self.most.1.max(resting));
        }
    }

    impl<C: Fn() -> RetryAt> ImportStream<'_, C> {
        async fn acknowledge(&mut self, rows: Vec<(MutationOutboxLease, bool)>) {
            self.committed_graphs += acknowledge(self.store, self.tenant, rows, IMPORTS).await;
        }

        /// The packs whose retry is due now. One that runs is not due a second time: its state
        /// moves when it ends.
        async fn retries(&mut self) -> Vec<window::Row<Place, Record>> {
            let (store, tenant) = (Arc::clone(self.store), self.tenant.to_string());
            let now_ms = (self.clock)().now_ms;
            let due = medulla_server_api::api::dispatch_support::blocking_task(
                BLOCKING_TASK,
                move || store.due_connector_pack_retries(&tenant, now_ms),
            )
            .await;
            let due = due.unwrap_or_else(|error| {
                tracing::warn!(
                    code = "CONNECTOR_PACK_PROJECTION_RETRY_SCAN_FAILED",
                    %error,
                    "connector pack projection retry scan failed"
                );
                Vec::new()
            });
            let mut undecided = undecided(&self.retried);
            due.into_iter()
                .filter(|connector| undecided.insert(connector.clone()))
                .map(|connector| row(Place::Retry(connector.clone()), Some(connector)))
                .collect()
        }

        /// The head of the stream is the oldest row this sweep still holds, also while it claims
        /// further rows behind it.
        fn report_head(&self) {
            let head = self.held.front();
            report_head(
                head.map(|lease| (lease.record.created_at_ms, lease.attempt)),
                CONSUMER,
                CONNECTOR_PACK_IMPORT_TOPIC,
            );
        }

        /// One line for each non-empty sweep and one a minute while it goes on, so a drain of
        /// many minutes is never silent in the log (MEDULLA-DURABLE-KERNEL-R006.4).
        fn report_progress(&mut self) {
            let rows = std::mem::take(&mut self.settled);
            let committed_graphs = std::mem::take(&mut self.committed_graphs);
            let since = std::mem::replace(&mut self.since, Instant::now());
            let (most_at_work, most_at_rest) = std::mem::take(&mut self.most);
            tracing::info!(
                rows,
                committed_graphs,
                most_at_work,
                most_at_rest,
                elapsed_ms = u64::try_from(since.elapsed().as_millis()).unwrap_or(u64::MAX),
                "connector pack projection: projected rows of the import outbox"
            );
            catalog::report_commits();
        }
    }

    /// A row under its connector: independent connectors project side by side, one connector's
    /// rows one after another. An unreadable row depends on no other.
    fn row(lease: Place, record: Record) -> window::Row<Place, Record> {
        let key = record
            .as_ref()
            .map(|connector| connector.as_str().to_string());
        window::Row { lease, key, record }
    }

    /// The connector of a claimed import, or none when its record cannot be read.
    fn connector_of(lease: &MutationOutboxLease) -> Record {
        let record = medulla_storage_layout::codec::decode_ledger_record::<PackImportRecord>(
            &lease.record.intent.payload,
        );
        record.ok().map(|record| record.connector)
    }

    pub(super) async fn run(state: Arc<RwLock<ServerState>>) {
        crate::admin::connector_pack::importer_setting::report(
            state.read().await.connector_pack_importers.as_deref(),
        );
        let subscribed = AtomicBool::new(false);
        let mut turns = 0_u64;
        loop {
            turns += 1;
            medulla_observe::spawn::progress(
                medulla_observe::registry::tasks::ProgressCursor::Counter(turns),
                turns,
            );
            let arrivals = Arrivals::from_now(&state).await;
            match sweep(&state, &subscribed).await {
                Ok(true) => {}
                Ok(false) => arrivals.wait(IDLE).await,
                Err(error) => {
                    tracing::warn!(
                        code = "CONNECTOR_PACK_PROJECTION_SWEEP_FAILED",
                        %error,
                        "connector pack projection sweep failed"
                    );
                    tokio::time::sleep(IDLE).await;
                }
            }
        }
    }

    /// One sweep over the deployment tenant's import stream. Returns whether
    /// it did any work, so an idle worker backs off.
    pub async fn sweep(
        state: &Arc<RwLock<ServerState>>,
        subscribed: &AtomicBool,
    ) -> Result<bool, String> {
        sweep_at(state, subscribed, RetryAt::now, longest()).await
    }

    /// One sweep judged by `clock`: the time the retry backoff is measured against
    /// and the knobs it follows. Production passes [`RetryAt::now`]; a test passes
    /// the time it has advanced to, so the backoff never depends on the wall clock. A projection
    /// that runs for `longest` is given up.
    pub(crate) async fn sweep_at(
        state: &Arc<RwLock<ServerState>>,
        subscribed: &AtomicBool,
        clock: impl Fn() -> RetryAt + Copy + Send + 'static,
        longest: Duration,
    ) -> Result<bool, String> {
        let tenant = deployment_tenant(state).await?;
        let store = open_agent_library(state).await?;
        if !subscribed.load(Ordering::Acquire) {
            let (store, tenant) = (Arc::clone(&store), tenant.clone());
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                store.outbox_subscribe(&tenant, CONSUMER, CONNECTOR_PACK_IMPORT_TOPIC)?;
                for [name, other] in store.look_alike_connectors(&tenant).unwrap_or_default() {
                    tracing::warn!(
                        code = "CONNECTOR_PACK_NAMES_DIFFER_IN_CASE",
                        %name,
                        %other,
                        "two stored connectors have names that differ in letter case only"
                    );
                }
                Ok(())
            })
            .await?;
            subscribed.store(true, Ordering::Release);
        }
        let retried = Retried::default();
        let mut stream = ImportStream {
            state,
            store: &store,
            tenant: &tenant,
            clock,
            arrivals: None,
            held: VecDeque::new(),
            retried: Arc::clone(&retried),
            committed_graphs: 0,
            settled: 0,
            most: (0, 0),
            since: Instant::now(),
        };
        let limits = window::Limits {
            side_by_side: packs_side_by_side(),
            held: HELD,
        };
        let swept = window::sweep(&mut stream, limits, |record, seat| {
            let seat = Arc::new(seat);
            let (state, store, tenant) = (Arc::clone(state), Arc::clone(&store), tenant.clone());
            let retried = Arc::clone(&retried);
            async move {
                let decision = decide(&state, &store, &tenant, record.as_ref(), clock(), &seat);
                let outcome = match tokio::time::timeout(longest, decision).await {
                    Ok(outcome) => outcome,
                    Err(_) => {
                        give_up(&state, &store, &tenant, record.as_ref(), clock(), longest).await
                    }
                };
                if let Some(connector) = &record {
                    undecided(&retried).remove(connector);
                }
                outcome
            }
        })
        .await;
        if stream.settled > 0 {
            stream.report_progress();
        }
        Ok(swept? > 0)
    }

    /// Acknowledge a run of projected rows in one store transaction. When the run is refused,
    /// its rows settle one by one, so one bad lease costs the others nothing. Returns how many
    /// of the settled rows committed a graph.
    pub(super) async fn acknowledge(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        rows: Vec<(MutationOutboxLease, bool)>,
        reader: Reader,
    ) -> usize {
        if rows.is_empty() {
            return 0;
        }
        let rows = Arc::new(rows);
        let (batch, target, scope) = (Arc::clone(&rows), Arc::clone(store), tenant.to_string());
        let together =
            medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
                let leases: Vec<_> = batch
                    .iter()
                    .map(|(lease, _)| (lease, granted_at(lease)))
                    .collect();
                target.outbox_ack_all(&scope, &leases)
            })
            .await
            .is_ok();
        let mut committed = 0;
        for (lease, projected) in rows.iter() {
            let settled = together || settle(store, tenant, lease.clone(), None, reader).await;
            committed += usize::from(settled && *projected);
        }
        committed
    }

    /// Settle one row, and say so when it could not be (MEDULLA-TYPED-PACKS-R096.2: one row's
    /// failure never ends the sweep; the rows after it keep flowing).
    pub(super) async fn settle(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: MutationOutboxLease,
        reason: Option<OutboxRejectReason>,
        (consumer, topic): Reader,
    ) -> bool {
        let settled = resolve(store, tenant, lease, reason, consumer, topic).await;
        if let Err(error) = &settled {
            tracing::warn!(
                code = "CONNECTOR_PACK_PROJECTION_SETTLE_FAILED",
                consumer,
                %error,
                "connector pack projection: one row could not be resolved; the sweep continues"
            );
        }
        settled.is_ok()
    }

    /// The instant a lease was granted. Its row settles at this time (see [`resolve`]).
    fn granted_at(lease: &MutationOutboxLease) -> u64 {
        lease.lease_until_ms.saturating_sub(LEASE_MS)
    }

    /// The deployment tenant whose outbox the projection consumers poll.
    pub(super) async fn deployment_tenant(
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<String, String> {
        let (anonymous, server) = {
            let state = state.read().await;
            (state.local_anonymous, state.context.clone())
        };
        Ok(if anonymous {
            // Deployment authority owns the namespace; no signer/OIDC policy
            // exists (or is consulted) for an isolated anonymous store.
            VerifiedRequestContext::anonymous_local(None)
                .tenant()
                .to_string()
        } else {
            server.request_policy()?.expected_tenant.clone()
        })
    }

    /// Open/ensure the Agent Library store OUTSIDE the global write lock
    /// (MEDULLA-DURABLE-KERNEL-R006.4). The open is slow on a large store, and pre-G9
    /// the first sweep held the `ServerState` write lock across it — queueing
    /// the pre-listener critical path (matview reload, listener bind) behind
    /// the whole drain. A read lock adopts an already-ensured handle; the open
    /// itself runs unlocked, and only the publish takes a short write. The
    /// shared open slot also serializes it with request-side initialization.
    pub(super) async fn open_agent_library(
        state: &Arc<RwLock<ServerState>>,
    ) -> Result<Arc<AgentLibraryStore>, String> {
        medulla_persistence_records::agent_library::shared_agent_library(state).await
    }

    pub(super) async fn claim(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        consumer: &'static str,
        rows: u32,
    ) -> Result<OutboxClaimOutcome, String> {
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let mut budget = OutboxClaimBudget::one_tenant(rows, LEASE_MS, now_ms)?;
        let (store, tenant) = (Arc::clone(store), tenant.to_string());
        medulla_server_api::api::dispatch_support::blocking_task(BLOCKING_TASK, move || {
            store.outbox_claim(&tenant, consumer, &mut budget)
        })
        .await
    }

    pub(super) fn report(outcome: &OutboxClaimOutcome, consumer: &str, topic: &str) {
        count_dead_lettered(outcome, consumer, topic);
        let head = outcome.claims.first();
        let head = head.map(|lease| (lease.record.created_at_ms, lease.attempt));
        report_head(head, consumer, topic);
    }

    fn count_dead_lettered(outcome: &OutboxClaimOutcome, consumer: &str, topic: &str) {
        if !outcome.dead_lettered.is_empty() {
            medulla_kernel::metrics::process().outbox_dead_lettered(
                consumer,
                topic,
                "exhausted",
                outcome.dead_lettered.len() as u64,
            );
        }
    }

    /// Age and attempt of the oldest open row, given as its creation time and attempt.
    fn report_head(head: Option<(u64, u32)>, consumer: &str, topic: &str) {
        let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
        let (age_ms, attempt) = head.map_or((0, 0), |(created_at_ms, attempt)| {
            (now_ms.saturating_sub(created_at_ms), attempt)
        });
        medulla_kernel::metrics::process().set_outbox_head(consumer, topic, age_ms, attempt);
    }

    /// Project one leased import's connector: no reason on success, a reject
    /// reason on a non-retryable failure or an unreadable row, and whether the
    /// projection's graph commit ran (the sweep's drain log counts it —
    /// MEDULLA-DURABLE-KERNEL-R006.4).
    async fn decide(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        connector: Option<&ResourceId>,
        retry_at: RetryAt,
        seat: &Arc<window::Seat>,
    ) -> Outcome {
        match connector {
            None => (Some(OutboxRejectReason::InvalidEvent), false),
            Some(connector) => {
                match project(state, store, tenant, connector, retry_at, seat).await {
                    Ok(projected) => (None, projected),
                    Err(error) => {
                        // MEDULLA-TYPED-PACKS-R096.2: the row is resolved either way so
                        // the ordered stream keeps flowing; the failure moves into the
                        // pack's own retry state (terminal at once when not retryable).
                        let retryable =
                            crate::admin::connector_pack::reproject::is_retryable_projection_error(
                                &error,
                            );
                        tracing::warn!(
                            code = "CONNECTOR_PACK_PROJECTION_FAILED",
                            connector = connector.as_str(),
                            retryable,
                            %error,
                            "connector pack projection failed; the pack's retry state carries it"
                        );
                        let reason = (!retryable).then_some(OutboxRejectReason::ProjectionFailed);
                        (reason, false)
                    }
                }
            }
        }
    }

    /// Give up the projection of `connector` that did not end within `longest`. The pack's retry
    /// state carries it like any other failed attempt, so it runs again after its backoff and
    /// ends for good after the last one. What the given-up work may still write is fenced: the
    /// head turns visible and the catalog moves only from the state the work has read.
    async fn give_up(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        connector: Option<&ResourceId>,
        at: RetryAt,
        longest: Duration,
    ) -> Outcome {
        let Some(connector) = connector else {
            return (Some(OutboxRejectReason::ProjectionFailed), false);
        };
        let error = format!(
            "PACK_PROJECTION_STORE_BUSY: the projection did not end within {} ms",
            longest.as_millis()
        );
        tracing::warn!(
            code = "CONNECTOR_PACK_PROJECTION_GIVEN_UP",
            connector = connector.as_str(),
            %error,
            "connector pack projection given up; the pack's retry state carries it"
        );
        let noted = tokio::time::timeout(NOTED, async {
            let status = store.connector_pack_status(tenant, connector)?;
            let visible = status.head.is_none_or(|head| {
                head.visible_record_id.as_deref() == Some(head.record_id.as_str())
            });
            if visible {
                return catalog::fail(state, store, tenant, connector, at, &error).await;
            }
            let plan = store.prepare_connector_pack_projection(tenant, connector)?;
            record_failure(state, store, tenant, &plan, at, &error).await
        });
        let noted = noted
            .await
            .unwrap_or_else(|_| Err("the store did not answer".to_string()));
        let reason = noted
            .is_err()
            .then_some(OutboxRejectReason::ProjectionFailed);
        report_unrecorded(connector, noted);
        (reason, false)
    }

    async fn resolve(
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        lease: MutationOutboxLease,
        reason: Option<OutboxRejectReason>,
        consumer: &str,
        topic: &str,
    ) -> Result<(), String> {
        // The row settles at the instant its lease was granted. The lease is fenced by its
        // epoch (a later claim of the row supersedes it), so the settlement never depends on
        // how long the projection ran against the wall clock: a slow projection that nobody
        // re-claimed still resolves its row instead of leaving it pending for good.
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
            consumer,
            topic,
            reject_cause(reason),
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

    fn reject_cause(reason: OutboxRejectReason) -> &'static str {
        match reason {
            OutboxRejectReason::InvalidEvent => "invalid_event",
            OutboxRejectReason::DomainRefused => "domain_refused",
            OutboxRejectReason::ProjectionFailed => "projection_failed",
            OutboxRejectReason::Operator => "operator",
        }
    }

    /// Bring the graph of the connector's CURRENT head and the catalog that follows from it up
    /// to date. Returns whether anything was committed. An attempt that fails is recorded where it
    /// failed: at the graph of the head or at its catalog. A retry runs from there.
    pub(crate) async fn project(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        connector: &ResourceId,
        at: RetryAt,
        seat: &Arc<window::Seat>,
    ) -> Result<bool, String> {
        // The catalog is prepared while the graph is written, and committed after it
        // (MEDULLA-TYPED-PACKS-R106.33).
        let (tell, graph) = tokio::sync::watch::channel(None);
        let projecting = async {
            let projected = project_graph(state, store, tenant, connector, at).await;
            tell.send_replace(Some(projected.is_ok()));
            projected
        };
        let following = catalog::follow(state, store, tenant, connector, graph, seat);
        let (projected, followed) = tokio::join!(projecting, following);
        drop(medulla_server_api::api::dispatch_support::give_back_freed_memory());
        if let Err(error) = &followed {
            let recorded = catalog::fail(state, store, tenant, connector, at, error).await;
            report_unrecorded(connector, recorded);
        }
        Ok(projected? | followed?)
    }

    /// Project the connector's CURRENT head, unless it is already visible.
    /// Returns whether the projection's graph commit ran (a dark head that
    /// projects for the first time commits; an already-visible head does not).
    async fn project_graph(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        connector: &ResourceId,
        at: RetryAt,
    ) -> Result<bool, String> {
        let status = store.connector_pack_status(tenant, connector)?;
        let Some(head) = status.head else {
            return Ok(false);
        };
        if head.visible_record_id.as_deref() == Some(head.record_id.as_str()) {
            return Ok(false);
        }
        let plan = store.prepare_connector_pack_projection(tenant, connector)?;
        let Err(error) = attempt(state, store, tenant, &plan).await else {
            return Ok(true);
        };
        let recorded = record_failure(state, store, tenant, &plan, at, &error).await;
        report_unrecorded(connector, recorded);
        Err(error)
    }

    /// One attempt to project the graph of `plan`'s head.
    async fn attempt(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        plan: &medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionPlan,
    ) -> Result<(), String> {
        // An unresolved importer binding projects nothing until it is rebound
        // (MEDULLA-TYPED-PACKS-R074.2).
        store.connector_pack_importer(tenant, &plan.connector)?;
        let (anonymous, verified, context) =
            write_context(state, store, tenant, plan, None).await?;
        if !anonymous {
            pack_admin_access(state, &plan.importer).await?;
        }
        crate::admin::connector_pack::reproject::project_head(
            state, 0, &verified, store, context, plan,
        )
        .await
        .map(drop)
    }

    /// Record a failed attempt at the head it was made for, with the time of the next one. A head
    /// that was replaced meanwhile refuses it: the failure says nothing about the new one.
    async fn record_failure(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        plan: &medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionPlan,
        at: RetryAt,
        error: &str,
    ) -> Result<(), String> {
        let terms = crate::admin::connector_pack::reproject::pack_terms(state, plan, error).await;
        let failed = at.failed(&plan.connector, error, &terms);
        let prior = store.connector_pack_projection_retry(tenant, &plan.connector)?;
        let made = prior.map_or(0, |retry| retry.attempt);
        let step = format!("failed-{made}");
        let (_, _, context) = write_context(state, store, tenant, plan, Some(&step)).await?;
        store
            .fail_connector_pack_projection(context, plan, failed)
            .map(drop)
    }

    fn report_unrecorded(connector: &ResourceId, recorded: Result<(), String>) {
        if let Err(failure) = recorded {
            tracing::warn!(
                code = "CONNECTOR_PACK_PROJECTION_RETRY_UNRECORDED",
                connector = connector.as_str(),
                %failure,
                "connector pack projection retry state was not recorded"
            );
        }
    }

    /// The pack administration check of one projection (MEDULLA-TYPED-PACKS-R074.1): the
    /// importer the projection commits as holds the role NOW. An importer that lost the role
    /// ends `ACCESS_DENIED`; no fixed service actor writes a pack graph. The role itself is
    /// defined at `reproject::project_head`, which every projection passes.
    async fn pack_admin_access(
        state: &Arc<RwLock<ServerState>>,
        importer: &str,
    ) -> Result<(), String> {
        let guard = state.read().await;
        super::pack_admin::require_pack_admin(&guard.isolation, importer)
    }

    /// The verified identity and Agent Library context one projection write of
    /// `plan`'s head commits under; each call mints its own attempt nonce.
    async fn write_context(
        state: &Arc<RwLock<ServerState>>,
        store: &Arc<AgentLibraryStore>,
        tenant: &str,
        plan: &medulla_persistence_catalog_ledgers::connector_pack::projection::ConnectorPackProjectionPlan,
        step: Option<&str>,
    ) -> Result<
        (
            bool,
            VerifiedRequestContext,
            medulla_agent_types::agent_library::AgentLibraryMutationContext,
        ),
        String,
    > {
        let (anonymous, server) = {
            let state = state.read().await;
            (state.local_anonymous, state.context.clone())
        };
        // The operation key names the record and, for a step that writes a
        // different mutation of the same record (a retry attempt), the step: one
        // key never stands for two different mutations.
        let key_tail = match step {
            Some(step) => format!("{step}:{}", plan.record_id),
            None => plan.record_id.clone(),
        };
        let verified = if anonymous {
            VerifiedRequestContext::anonymous_local(Some(format!("{CONSUMER}:{key_tail}")))
        } else {
            originator_context(&server, &plan.importer)?
        };
        let context =
            medulla_persistence_records::agent_library::context::bind_agent_library_context(
                store,
                0,
                &verified,
                unbound_context(tenant),
                "connector-pack:reproject",
                true,
            )?;
        Ok((anonymous, verified, context))
    }

    /// When a retry decision is taken and under which knobs
    /// (MEDULLA-TYPED-PACKS-R096.2): production reads the clock and the
    /// registry; tests pass a later clock to make retries due.
    #[derive(Clone, Copy)]
    pub(crate) struct RetryAt {
        pub(crate) now_ms: u64,
        pub(crate) knobs:
            medulla_connector_pack_records::connector_pack_rows::projection_retry::RetryKnobs,
    }

    impl RetryAt {
        pub(crate) fn now() -> Self {
            let knobs = medulla_server_request_context::knob_config::knobs();
            Self {
                now_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
                knobs:
                    medulla_connector_pack_records::connector_pack_rows::projection_retry::RetryKnobs {
                        max_attempts: u32::try_from(knobs.connector_pack_projection_max_attempts)
                            .unwrap_or(u32::MAX),
                        backoff_ms: knobs.connector_pack_projection_backoff_ms,
                    },
            }
        }

        /// The attempt that ended now with `error`.
        pub(crate) fn failed(
            self,
            connector: &ResourceId,
            error: &str,
            terms: &super::failure_words::PackTerms,
        ) -> FailedAttempt {
            use crate::admin::connector_pack::reproject as codes;
            let code = codes::projection_error_code(error);
            FailedAttempt {
                detail: Some(super::failure_words::told(connector, &code, error, terms)),
                code,
                retryable: codes::is_retryable_projection_error(error),
                now_ms: self.now_ms,
                knobs: self.knobs,
            }
        }
    }

    /// The context one projection write of `plan`'s head commits under
    /// (MEDULLA-PLACEMENT-R790.3, the Connector-pack row): the projection acts
    /// as the principal that imported the pack, named on the import record,
    /// holding exactly the row's scope set — minted the way the job runner
    /// mints a job's context. A record that names no importer is refused with
    /// a typed code, never run as a service actor. Each dispatch gets a fresh
    /// nonce and idempotency key; the projection re-reasons the composed core
    /// corpus and completes the head, so a re-delivered row converges on the
    /// same head instead of writing twice.
    fn originator_context(
        server: &medulla_server_request_identity::server_context::ServerContext,
        importer: &str,
    ) -> Result<VerifiedRequestContext, String> {
        let tenant = &server.request_policy()?.expected_tenant;
        originator_with(tenant, importer, PACK_SCOPES)
    }

    /// The context of one agent this worker writes for in `tenant`, holding exactly `scopes`.
    #[cfg(feature = "jobs")]
    fn originator_with(
        tenant: &str,
        importer: &str,
        scopes: &[&str],
    ) -> Result<VerifiedRequestContext, String> {
        if importer.trim().is_empty() {
            return Err(
                "CONNECTOR_PACK_NO_ORIGINATOR: the import record names no importer; its projection is refused"
                    .to_string(),
            );
        }
        let authority = medulla_jobs::actor_authority::actor_authority(importer, tenant, scopes)
            .map_err(|error| {
                format!("the connector pack projection authority was not captured: {error:?}")
            })?;
        Ok(VerifiedRequestContext::acting_for_job(&authority, CONSUMER))
    }

    /// The fail-closed answer of a build that carries no job authority: without
    /// the `jobs` feature there is no captured originator record to mint from,
    /// and a projection never falls back to a service actor (MEDULLA-
    /// PLACEMENT-R790.3), so every write is refused with a typed code.
    #[cfg(not(feature = "jobs"))]
    fn originator_with(
        _tenant: &str,
        _importer: &str,
        _scopes: &[&str],
    ) -> Result<VerifiedRequestContext, String> {
        Err(
            "CONNECTOR_PACK_NO_JOB_AUTHORITY: this build carries no job authority (the \"jobs\" feature is off); the projection is refused"
                .to_string(),
        )
    }

    /// A context shell `bind_agent_library_context` fills in completely from
    /// the verified service identity.
    fn unbound_context(
        tenant: &str,
    ) -> medulla_agent_types::agent_library::AgentLibraryMutationContext {
        medulla_agent_types::agent_library::AgentLibraryMutationContext {
            request_id: 0,
            principal: String::new(),
            caller_principal: String::new(),
            attempt_nonce: medulla_method_contract::contract::Nonce::minted(),
            tenant_id: tenant.to_string(),
            actor_scope: String::new(),
            purpose_id: String::new(),
            policy_revision: String::new(),
            policy_digest: String::new(),
            policy_decision_id: String::new(),
            idempotency_key: String::new(),
            expected_revision: None,
            trace_id: None,
            created_at_ms: 0,
        }
    }

    /// Doors the served tests in `medulla-handler-admin-tests` use to reach crate-private items.
    #[cfg(any(test, feature = "test-support"))]
    pub mod test_access {
        use std::sync::atomic::AtomicBool;
        use std::sync::Arc;

        use medulla_connector_pack_records::connector_pack_rows::projection_retry::RetryKnobs;
        use medulla_persistence_records::agent_library::AgentLibraryStore;
        use medulla_server_api::state::ServerState;
        use tokio::sync::RwLock;

        /// When a retry decision is taken and under which knobs.
        #[derive(Clone, Copy)]
        pub struct RetryAt {
            /// The clock the retry backoff is measured against, in milliseconds.
            pub now_ms: u64,
            /// The knobs the backoff follows.
            pub knobs: RetryKnobs,
        }

        impl From<RetryAt> for super::RetryAt {
            fn from(at: RetryAt) -> Self {
                Self {
                    now_ms: at.now_ms,
                    knobs: at.knobs,
                }
            }
        }

        /// One sweep judged by `retry_at`.
        pub async fn sweep_at(
            state: &Arc<RwLock<ServerState>>,
            subscribed: &AtomicBool,
            retry_at: RetryAt,
        ) -> Result<bool, String> {
            sweep_within(state, subscribed, retry_at, super::longest()).await
        }

        /// One sweep judged by `retry_at` that gives a projection up after `longest`.
        pub async fn sweep_within(
            state: &Arc<RwLock<ServerState>>,
            subscribed: &AtomicBool,
            retry_at: RetryAt,
            longest: std::time::Duration,
        ) -> Result<bool, String> {
            super::sweep_at(state, subscribed, move || retry_at.into(), longest).await
        }

        /// Project the connector's current head, unless it is already visible.
        pub async fn project(
            state: &Arc<RwLock<ServerState>>,
            store: &Arc<AgentLibraryStore>,
            tenant: &str,
            connector: &medulla_method_contract::contract::ResourceId,
        ) -> Result<bool, String> {
            let (at, seat) = (
                super::RetryAt::now(),
                Arc::new(super::window::Seat::alone()),
            );
            super::project(state, store, tenant, connector, at, &seat).await
        }

        /// One sweep over the deployment tenant's component revision stream.
        pub async fn native_sweep(
            state: &Arc<RwLock<ServerState>>,
            subscribed: &AtomicBool,
        ) -> Result<bool, String> {
            super::native::sweep(state, subscribed).await
        }
    }
}

#[cfg(all(test, feature = "jobs", feature = "blob", feature = "shacl"))]
mod tests {
    use super::worker::CONSUMER;

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn the_projection_commits_as_the_pack_importer_with_the_rows_scope_set() {
        use medulla_jobs::actor_authority::{actor_authority, CONNECTOR_PACK_PROJECTION_SCOPES};
        use medulla_server_request_identity::authority_context::VerifiedRequestContext;

        // The registry set is the classification table's Connector-pack row.
        assert_eq!(CONNECTOR_PACK_PROJECTION_SCOPES, &["kg:read", "kg:write"]);

        // The originator record is the import record's `importer` — the
        // principal that imported the pack the projection projects.
        let authority = actor_authority(
            "agent:pack-importer",
            "tenant-pack",
            CONNECTOR_PACK_PROJECTION_SCOPES,
        )
        .expect("the importer's record captures");
        assert_eq!(authority.originator, "agent:pack-importer");
        assert_eq!(authority.tenant, "tenant-pack");
        let mut row_scopes: Vec<String> = CONNECTOR_PACK_PROJECTION_SCOPES
            .iter()
            .map(|scope| (*scope).to_string())
            .collect();
        row_scopes.sort();
        assert_eq!(
            authority.scopes, row_scopes,
            "the record holds the row's set"
        );

        // The runner's mint gives the importer its own context: principal and
        // agent id the importer, the record's tenant and scopes, the
        // projection consumer as acting host and first delegation link.
        let context = VerifiedRequestContext::acting_for_job(&authority, CONSUMER);
        assert_eq!(context.agent_id(), context.principal());
        assert_eq!(context.agent_id(), "agent:pack-importer");
        assert_eq!(context.tenant(), "tenant-pack");
        assert_eq!(context.claims().scopes, authority.scopes);
        assert_eq!(
            context.claims().delegation,
            vec![CONSUMER.to_string(), "agent:pack-importer".to_string()]
        );
        assert_eq!(
            context.acting_host().map(|host| host.principal.as_str()),
            Some(CONSUMER)
        );
    }

    // spec: MEDULLA-PLACEMENT-R790.3
    #[test]
    fn a_record_with_no_importer_names_no_originator() {
        // The record refuses an empty originator rather than fabricating an
        // importer; the mint answers the typed refusal instead of running.
        assert!(medulla_jobs::actor_authority::actor_authority(
            "",
            "tenant-pack",
            medulla_jobs::actor_authority::CONNECTOR_PACK_PROJECTION_SCOPES
        )
        .is_err());
    }
}
