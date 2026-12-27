//! The executor's schedule tick (MEDULLA-PLACEMENT-R751.753).
//!
//! One task beside the worker pool wakes every `jobs.schedule_poll_s` seconds. Per graph holding
//! `Schedule` nodes it contends for the leader lease record (compare-and-set on its revision,
//! `MEDULLA-PLACEMENT-R751.761`), and only the leader computes due windows. Each fresh window
//! is recorded in the `TickLedger`, checked under `DaemonLeadership::authorize`, submitted as the
//! job of the schedule's task kind (`MEDULLA-PLACEMENT-R751.762`) and acknowledged by a
//! `ScheduleTick` node. The node id carries the window, so a tick replayed by a later leader
//! finds its acknowledgement and submits nothing.
//!
//! Before it submits, each window is decided by `medulla_jobs::schedule_run::decide_window`
//! (R751.755 to R751.757, R751.760): a paused schedule, a window missed while no leader acted,
//! a spent budget, a still-active run of the schedule or of its exclusion group, or a window
//! inside the group spacing records a `skipped` tick with its reason and submits nothing. The
//! tick node and the schedule's `ScheduleRun` record (cursor, last fired window, active work
//! item, budget usage) are written in one batch, so two leaders cannot both fire a window.
//! A window whose work is refused records a `refused` tick with the code of the refusal.

use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api::state::ServerState;

use medulla_graph_core::graph::GraphCore;
use medulla_jobs::leader_lease::{contend, LeaseCell, LeaseRecord, LEASE_NODE_ID};
use medulla_jobs::schedule::{
    job_for_task_kind, ScheduleRecord, ScheduleTick, TickLedger, TickStatus,
};
use medulla_jobs::schedule_run::{
    decide_window, finished_usage, PassScan, ScheduleRun, TickOutcome, WindowFacts,
};
use medulla_protocol_types::protocol::Request;
use medulla_types::clock::Clock;
use medulla_types_contract::schedule_machine::ScheduleState;
use serde_json::{json, Value};

use super::*;
use medulla_h_jobs_executor_quality::jobs::prelude_std::*;

const SERVICE: &str = "scheduler";
/// The recorded outcome of a due window whose work the engine refused to submit.
const REFUSED: &str = "refused";
pub(super) const TICK_NODE_TYPE: &str = "ScheduleTick";
/// Longest time a cached schedule list is kept without a re-read.
const SCHEDULE_REREAD_MS: u64 = 60_000;

/// The code a refusal starts with; `INTERNAL` for one that names none.
fn refusal_code(error: &str) -> &str {
    let code = error.split(':').next().unwrap_or_default();
    let is_code = !code.is_empty()
        && code
            .bytes()
            .all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'_');
    if is_code {
        code
    } else {
        "INTERNAL"
    }
}

/// The graph node id of one acknowledged tick.
pub(super) fn tick_node_id(tenant: &str, name: &str, window_ms: u64) -> String {
    format!("schedule-tick:{tenant}:{name}:{window_ms}")
}

fn decode_node(core: &GraphCore, id: &str) -> Option<Value> {
    let raw = core.get_node_properties(id)?;
    medulla_types::msgpack::decode_property_value(&raw).ok()
}

/// Whether the row `id` is there, or why it can not be read: a fault of the store, or content
/// that does not decode (MEDULLA-DURABLE-KERNEL-R086.13).
fn row_is_stored(core: &GraphCore, id: &str) -> Result<bool, String> {
    let Some(raw) = core
        .get_node_properties_checked(id)
        .map_err(|error| error.reason)?
    else {
        return Ok(false);
    };
    medulla_types::msgpack::decode_property_value(&raw)
        .map(|_| true)
        .map_err(|_| "the row does not decode".to_string())
}

/// The lease record of one graph, compared and set on its revision.
struct GraphLeaseCell<'a> {
    core: &'a GraphCore,
}

impl LeaseCell for GraphLeaseCell<'_> {
    fn read(&self) -> LeaseRecord {
        decode_node(self.core, LEASE_NODE_ID)
            .and_then(|fields| LeaseRecord::from_fields(&fields))
            .unwrap_or_default()
    }

    fn compare_and_set(&self, expected_revision: u64, next: &LeaseRecord) -> bool {
        let mut conditions = serde_json::Map::new();
        conditions.insert("revision".into(), expected_revision.into());
        self.core
            .compare_and_set_fields(LEASE_NODE_ID, &conditions, &next.to_fields())
    }
}

#[derive(Default)]
struct ScheduleCache {
    by_graph: BTreeMap<String, (u64, u64, Vec<ScheduleRecord>)>,
    /// Graphs whose due windows this engine has followed without a gap. A graph not in the set
    /// (a new process, or a pass that was due while another engine led) is scanned from each
    /// schedule's cursor, so the windows nobody acted on are recorded as missed.
    followed: std::collections::BTreeSet<String>,
    /// Graphs whose schedules that wait for their owner this engine has reported.
    reported: std::collections::BTreeSet<String>,
    /// When each graph's stored queries were last re-linted (MEDULLA-FEDERATED-QUERY-R708.9).
    relinted_at: BTreeMap<String, u64>,
    /// A retention (days) a harness injects in place of the process environment's.
    dashboard_retention_days: Option<u64>,
}

impl ScheduleCache {
    /// The schedules of `graph`, re-read when the graph changed or the list is a minute old.
    fn schedules(&mut self, graph: &str, core: &GraphCore, now_ms: u64) -> Vec<ScheduleRecord> {
        let version = core.version();
        if let Some((read_at, seen, list)) = self.by_graph.get(graph) {
            if *seen == version && now_ms < read_at + SCHEDULE_REREAD_MS {
                return list.clone();
            }
        }
        let mut list = Vec::new();
        for id in core
            .nodes_by_property("type", "Schedule")
            .unwrap_or_default()
        {
            if let Some(record) = decode_node(core, &id)
                .and_then(|node| node.get("schedule_body")?.as_str().map(str::to_string))
                .and_then(|body| super::schedules::read_body(&body).ok())
            {
                list.push(record);
            }
        }
        self.by_graph
            .insert(graph.to_string(), (now_ms, version, list.clone()));
        list
    }
}

/// Start the tick task once per process, on the engine clock.
pub(super) fn ensure_schedule_tick(state: Arc<RwLock<ServerState>>) {
    spawn_schedule_tick(
        state,
        Arc::new(medulla_kernel::kernel::dispatch_support::EngineClock),
    );
}

/// The tick task reading time from `clock`, the one engine clock seam
/// (`medulla_types::clock::Clock`); a pass never reads the wall clock itself.
fn spawn_schedule_tick(state: Arc<RwLock<ServerState>>, clock: Arc<dyn Clock>) {
    medulla_observe::lifecycle::spawn_until_stopped(async move {
        let host = format!("engine:{}:{}", std::process::id(), clock.now_ms());
        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        loop {
            let poll_s = medulla_server_api_knob_config::knob_config::knobs().jobs_schedule_poll_s;
            tokio::time::sleep(Duration::from_secs(poll_s)).await;
            // A composition that drives the tick on its own clock owns it: this task stands down.
            if state
                .read()
                .await
                .seams
                .external_schedule_tick
                .get()
                .is_some()
            {
                continue;
            }
            tick_once(
                &state,
                &host,
                &mut cache,
                &mut last_ms,
                clock.as_ref(),
                poll_s,
            )
            .await;
        }
    });
}

/// One wake of the tick task: read `clock` once, decide every window from the previous wake
/// to that instant and move `last_ms` past it.
async fn tick_once(
    state: &Arc<RwLock<ServerState>>,
    host: &str,
    cache: &mut ScheduleCache,
    last_ms: &mut u64,
    clock: &dyn Clock,
    poll_s: u64,
) {
    // A held engine follows no schedule: after its release every graph starts with the rule for
    // the windows it missed (MEDULLA-DURABLE-KERNEL-R862.20).
    let now = clock.now_ms();
    if !state.read().await.hold.allows(EngineWork::Schedules) {
        cache.followed.clear();
        *last_ms = now + 1;
        return;
    }
    let from = std::mem::replace(last_ms, now + 1);
    if let Err(error) = Box::pin(tick_pass(state, host, cache, from, now, poll_s)).await {
        eprintln!("schedule tick pass failed: {error}");
    }
}

async fn tick_pass(
    state: &Arc<RwLock<ServerState>>,
    host: &str,
    cache: &mut ScheduleCache,
    from_ms: u64,
    now_ms: u64,
    poll_s: u64,
) -> Result<(), String> {
    let graphs: Vec<(String, Arc<GraphCore>)> = {
        let s = state.read().await;
        s.registry
            .all_entries()
            .into_iter()
            .map(|entry| (entry.name.clone(), entry.core.clone()))
            .collect()
    };
    let store = outbox_job_store(state).await?;
    let lookback_ms = medulla_server_api_knob_config::knob_config::knobs()
        .jobs_schedule_missed_lookback_s
        .saturating_mul(1_000);
    for (graph, core) in graphs {
        purge_due_dashboards(
            state,
            &graph,
            &core,
            host,
            now_ms,
            poll_s,
            cache.dashboard_retention_days,
        )
        .await?;
        if graph == medulla_server_api_knob_config::knob_config::default_ingest_graph() {
            Box::pin(recover_drains(
                state, &graph, &core, &store, host, now_ms, poll_s,
            ))
            .await?;
            // MEDULLA-DECISION-ENGINE-R073.6: a claim event whose publish was interrupted after
            // the claim store committed is published now. The publisher leases each row under one
            // consumer and its graph write replays by row, so concurrent or repeated passes
            // publish each row once.
            #[cfg(feature = "statechart")]
            if let Err(error) =
                Box::pin(crate::memory_event_publisher::publish_claim_events(state)).await
            {
                eprintln!("MEMORY_EVENT_RECOVERY_FAILED: {error}");
            }
            // MEDULLA-DURABLE-KERNEL-R877.3: the graphs of a bundle import that stopped before
            // it was `ready` are deleted, and its record is set `aborted`.
            if let Err(error) = Box::pin(
                medulla_h_jobs_executor_quality::bundle_import_recovery::recover_bundle_imports(
                    state, now_ms,
                ),
            )
            .await
            {
                eprintln!("BUNDLE_IMPORT_RECOVERY_FAILED: {error}");
            }
        }
        relint_stored_queries(state, &graph, &core, cache, host, now_ms, poll_s).await?;
        let schedules = cache.schedules(&graph, &core, now_ms);
        if cache.reported.insert(graph.clone()) {
            let waiting = schedules
                .iter()
                .filter(|record| record.state == ScheduleState::AwaitingOwner)
                .count();
            if waiting > 0 {
                eprintln!(
                    "schedules: {waiting} of graph '{graph}' wait for their owner and fire \
                     nothing; ScheduleResume confirms one"
                );
            }
        }
        let scan = PassScan {
            from_ms,
            followed: cache.followed.contains(&graph),
            lookback_ms,
        };
        let mut due = Vec::new();
        for record in &schedules {
            let start = scan.start_ms(&record.spec, &load_run(&core, record));
            if let Ok(windows) = record.spec.due_windows(start, now_ms + 1) {
                due.extend(windows.into_iter().map(|window| (window, record.clone())));
            }
        }
        if due.is_empty() {
            cache.followed.insert(graph);
            continue;
        }
        due.sort_by(|a, b| (a.0, &a.1.name).cmp(&(b.0, &b.1.name)));
        if decode_node(&core, LEASE_NODE_ID).is_none() {
            let fields = LeaseRecord::default().to_fields();
            commit(state, &graph, vec![upsert(LEASE_NODE_ID, fields)]).await?;
        }
        let cell = GraphLeaseCell { core: &core };
        let ttl_ms = poll_s.max(1) * 3_000;
        let Some(_) = contend(&cell, host, now_ms, ttl_ms).map_err(|e| format!("{e:?}"))? else {
            cache.followed.remove(&graph);
            continue;
        };
        cache.followed.insert(graph.clone());
        // The exclusion groups whose member fired earlier in this pass. The run
        // record that names that work item is committed through the graph and is
        // not yet guaranteed to be readable by the next member's check, so the
        // pass carries it itself: a later member of the group is skipped, never
        // fired beside it (MEDULLA-PLACEMENT-R751.760).
        let mut fired_groups: std::collections::BTreeMap<(String, String), String> =
            BTreeMap::new();
        for (window, record) in due {
            let tick = ScheduleTick {
                schedule_id: ScheduleRecord::node_id(&record.tenant, &record.name),
                window_start_ms: window,
            };
            let tick_id = tick_node_id(&record.tenant, &record.name, window);
            // A window whose tick or run record can not be read does not fire: it may have fired.
            // The next pass reads the windows since the last recorded one again.
            let run_id = ScheduleRun::node_id(&record.tenant, &record.name);
            let stored = row_is_stored(&core, &run_id).and_then(|_| row_is_stored(&core, &tick_id));
            let ticked = match stored {
                Ok(ticked) => ticked,
                Err(error) => {
                    tracing::warn!("schedule tick {tick_id} waits for its record: {error}");
                    cache.followed.remove(&graph);
                    continue;
                }
            };
            let mut ledger = TickLedger::default();
            if ticked {
                ledger.record(&tick).map_err(|e| e.to_string())?;
                ledger.acknowledge(&tick);
            }
            if !matches!(ledger.record(&tick), Ok(TickStatus::Fresh)) {
                continue;
            }
            // Leadership is re-validated before every fire: the batch a previous window
            // committed can replace the graph image the lease record lives in, and a fire
            // must never act on a lease this engine no longer holds.
            if decode_node(&core, LEASE_NODE_ID).is_none() {
                let fields = LeaseRecord::default().to_fields();
                commit(state, &graph, vec![upsert(LEASE_NODE_ID, fields)]).await?;
            }
            let Some(fence) = contend(&cell, host, now_ms, ttl_ms).map_err(|e| format!("{e:?}"))?
            else {
                cache.followed.remove(&graph);
                break;
            };
            cell.read()
                .leadership()
                .authorize(host, fence, now_ms)
                .map_err(|e| e.to_string())?;
            let mut run = load_run(&core, &record);
            settle(&mut run, &store);
            run.roll_period(window, &record.budget);
            let (mut group_run_active, group_last_fired_ms) =
                group_facts(&core, &store, &record, &schedules);
            if let Some(group) = record.exclusion_group.as_deref() {
                if let Some(fired) = fired_groups.get(&(record.tenant.clone(), group.to_string())) {
                    if fired != &record.name {
                        group_run_active = true;
                    }
                }
            }
            let facts = WindowFacts {
                window_ms: window,
                live_from_ms: scan.live_from_ms(&record.spec),
                own_run_active: run
                    .active_job
                    .as_deref()
                    .is_some_and(|job| job_active(&store, job)),
                group_run_active,
                group_last_fired_ms,
            };
            let decided = decide_window(&record, &run, &facts);
            let (mut outcome, mut reason) = (decided.as_str(), decided.reason().to_string());
            let mut job_id = String::new();
            if decided == TickOutcome::Fired {
                match Box::pin(submit_scheduled_job(state, &graph, &record, window)).await {
                    Ok(submitted) => {
                        job_id = submitted;
                        run.active_job = Some(job_id.clone());
                        run.last_fired_ms = Some(window);
                        if let Some(group) = record.exclusion_group.clone() {
                            fired_groups
                                .insert((record.tenant.clone(), group), record.name.clone());
                        }
                    }
                    // A refusal ends this window only; the other schedules still fire.
                    Err(error) => {
                        eprintln!("schedule tick {tick_id} refused: {error}");
                        outcome = REFUSED;
                        reason = refusal_code(&error).to_string();
                    }
                }
            }
            run.cursor_ms = Some(window);
            ledger.acknowledge(&tick);
            let mut fields = serde_json::Map::new();
            fields.insert("type".into(), TICK_NODE_TYPE.into());
            fields.insert("schedule".into(), record.name.clone().into());
            fields.insert(
                medulla_types::tenant_identity::NODE_TENANT_PROPERTY.into(),
                record.tenant.clone().into(),
            );
            fields.insert("window_start_ms".into(), window.into());
            fields.insert("host".into(), host.into());
            fields.insert("outcome".into(), outcome.into());
            fields.insert("reason".into(), reason.into());
            fields.insert("job_id".into(), job_id.into());
            fields.insert("used_run_s".into(), run.used_run_s.into());
            fields.insert("used_tokens".into(), run.used_tokens.into());
            let run_fields = run.to_fields(&record.tenant, &record.name);
            commit(
                state,
                &graph,
                // The commit brings the graph back to its stored rows, so the lease this engine
                // fired under is stored with the tick and never falls back to an earlier holder.
                vec![
                    upsert(LEASE_NODE_ID, cell.read().to_fields()),
                    upsert(&tick_id, fields),
                    upsert(&run_id, run_fields),
                ],
            )
            .await?;
        }
    }
    Ok(())
}

/// The page tasks the Running drains of `core` are waiting on that the queue does not hold: a
/// drain whose node advanced but whose next page was never enqueued (a crash between the task ack
/// and the enqueue). A drain updated within one poll interval is in flight and is left alone.
fn missing_drain_pages(
    core: &GraphCore,
    store: &JobStore,
    now_ms: u64,
    poll_s: u64,
) -> Vec<medulla_source_types_machine::ingest_job::IngestJobEnvelope> {
    let grace_ms = i64::try_from(poll_s.saturating_mul(1_000)).unwrap_or(i64::MAX);
    let now = i64::try_from(now_ms).unwrap_or(i64::MAX);
    let mut missing = Vec::new();
    for id in core
        .nodes_by_property("type", "SourceDrain")
        .unwrap_or_default()
    {
        let Some(Value::Object(properties)) = decode_node(core, &id) else {
            continue;
        };
        let Some(body) = properties.get("drain_record").and_then(Value::as_str) else {
            continue;
        };
        let Ok(record) =
            serde_json::from_str::<medulla_ingestion_types::ingest_drain::DrainRecord>(body)
        else {
            continue;
        };
        if now.saturating_sub(record.updated_at_ms) < grace_ms {
            continue;
        }
        let Ok(Some(page)) = medulla_source_types_machine::ingest_job::recovery_page(&record)
        else {
            continue;
        };
        if matches!(
            store.get(&medulla_source_types_machine::ingest_job::task_id(&page)),
            Err(medulla_jobs::JobError::NotFound(_))
        ) {
            missing.push(page);
        }
    }
    missing
}

/// Enqueue the missing next page of every Running drain (MEDULLA-INGEST-WORKER-R605.2).
///
/// The drain ack writes the drain node first, then acks the page task, then enqueues the next
/// page; a crash after the node write leaves a Running drain with no task for its cursor page.
/// This pass, on the leader only, enqueues that page under its deterministic task id, so it
/// cannot duplicate a page the ack handler enqueues concurrently.
async fn recover_drains(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    core: &GraphCore,
    store: &JobStore,
    host: &str,
    now_ms: u64,
    poll_s: u64,
) -> Result<(), String> {
    let missing = missing_drain_pages(core, store, now_ms, poll_s);
    if missing.is_empty() {
        return Ok(());
    }
    if decode_node(core, LEASE_NODE_ID).is_none() {
        commit(
            state,
            graph,
            vec![upsert(LEASE_NODE_ID, LeaseRecord::default().to_fields())],
        )
        .await?;
    }
    let cell = GraphLeaseCell { core };
    let ttl_ms = poll_s.max(1) * 3_000;
    let Some(fence) = contend(&cell, host, now_ms, ttl_ms).map_err(|e| format!("{e:?}"))? else {
        return Ok(());
    };
    cell.read()
        .leadership()
        .authorize(host, fence, now_ms)
        .map_err(|e| e.to_string())?;
    let at = i64::try_from(now_ms).unwrap_or(i64::MAX);
    for page in missing {
        let task = medulla_source_types_machine::ingest_job::task_id(&page);
        let payload = serde_json::to_string(&page).map_err(|error| error.to_string())?;
        let spec = medulla_jobs::TaskSubmit {
            tenant: page.tenant.clone(),
            actor: SERVICE.to_string(),
            tenant_capability: medulla_h_jobs_executor_quality::task_queue::tenant_capability(
                &page.tenant,
            ),
            queue: page.lane().queue_name().to_string(),
            kind: page.kind.task_kind().to_string(),
            payload_ref: payload,
            idempotency_key: task.clone(),
            priority: medulla_work_types::task_queue::default_priority(),
            not_before_ms: 0,
            job_id: Some(task),
            max_attempts: Some(u32::MAX),
        };
        store.submit_task(spec, at).map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Purge the dashboards of `graph` whose retention has ended (MEDULLA-TYPED-PACKS-R109.2).
///
/// Runs on the leader only: the graph's leader lease is contended as the schedule windows
/// contend it, and a pass that does not hold it purges nothing. It reads the `DashboardAsset`
/// nodes with `removed_at_ms` set, tests each with `medulla_core_lifecycle::dashboard::purge_due` against
/// the `catalog.dashboard_retention_days` knob and commits one batch that nulls the body on the
/// asset node and on every `DashboardRevision` node, keeping the revision nodes themselves.
async fn purge_due_dashboards(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    core: &GraphCore,
    host: &str,
    now_ms: u64,
    poll_s: u64,
    retention_override: Option<u64>,
) -> Result<(), String> {
    use medulla_core_lifecycle::dashboard::{purge_due, purge_operations, state_from_properties};
    let retention_days = retention_override
        .unwrap_or_else(medulla_types_contract::dashboard::dashboard_retention_days);
    let mut operations = Vec::new();
    for id in core
        .nodes_by_property(
            "type",
            medulla_types_contract::dashboard::DASHBOARD_ASSET_LABEL,
        )
        .unwrap_or_default()
    {
        let Some(Value::Object(properties)) = decode_node(core, &id) else {
            continue;
        };
        let Some(stored) = state_from_properties(&properties) else {
            continue;
        };
        if purge_due(&stored, now_ms, retention_days) {
            operations.extend(purge_operations(&stored.asset.id, stored.asset.revision));
        }
    }
    if operations.is_empty() {
        return Ok(());
    }
    if decode_node(core, LEASE_NODE_ID).is_none() {
        commit(
            state,
            graph,
            vec![upsert(LEASE_NODE_ID, LeaseRecord::default().to_fields())],
        )
        .await?;
    }
    let cell = GraphLeaseCell { core };
    let ttl_ms = poll_s.max(1) * 3_000;
    let Some(fence) = contend(&cell, host, now_ms, ttl_ms).map_err(|e| format!("{e:?}"))? else {
        return Ok(());
    };
    cell.read()
        .leadership()
        .authorize(host, fence, now_ms)
        .map_err(|e| e.to_string())?;
    commit(state, graph, operations).await
}

/// Re-lint the stored query versions of `graph` against the trust flags (MEDULLA-FEDERATED-QUERY-R708.9).
///
/// At most once per `stored_query.relint_period_s` per graph, on the leader only. Each stored
/// version names the assets it reads (recorded at its put); a version that reads an asset
/// flagged `deprecation` carries one `STORED_QUERY_DEPRECATED_ASSET` warning per asset on its
/// `StoredQueryLint` node. A node is rewritten only when its warnings change, and a version
/// whose warnings cleared has its node's list emptied. The lint warns; it never stops a run.
async fn relint_stored_queries(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    core: &GraphCore,
    cache: &mut ScheduleCache,
    host: &str,
    now_ms: u64,
    poll_s: u64,
) -> Result<(), String> {
    use medulla_source_types::stored_query::{lint_stored_query, StoredQueryWarning};
    use {
        medulla_catalog_source_types::stewardship::deprecated_assets,
        medulla_catalog_source_types::stewardship::TRUST_FLAG_LABEL,
    };
    let period_ms = medulla_server_api_knob_config::knob_config::knobs()
        .stored_query_relint_period_s
        .saturating_mul(1_000);
    if let Some(last) = cache.relinted_at.get(graph) {
        if now_ms < last.saturating_add(period_ms) {
            return Ok(());
        }
    }
    let queries = core
        .nodes_by_property("type", "StoredQuery")
        .unwrap_or_default();
    if queries.is_empty() {
        cache.relinted_at.insert(graph.to_string(), now_ms);
        return Ok(());
    }
    let flags: Vec<serde_json::Map<String, Value>> = core
        .get_nodes_by_label(TRUST_FLAG_LABEL, usize::MAX)
        .into_iter()
        .filter_map(|(_, blob)| medulla_types::msgpack::decode_property_object(&blob).ok())
        .collect();
    let mut operations = Vec::new();
    for id in queries {
        let Some(Value::Object(node)) = decode_node(core, &id) else {
            continue;
        };
        let text = |key: &str| node.get(key).and_then(Value::as_str).unwrap_or_default();
        let version = node.get("version").and_then(Value::as_u64).unwrap_or(0);
        let references: Vec<String> = node
            .get("references")
            .and_then(|value| serde_json::from_value(value.clone()).ok())
            .unwrap_or_default();
        let warnings: Vec<StoredQueryWarning> = lint_stored_query(
            &references,
            &deprecated_assets(&flags, text("author_tenant")),
        );
        let lint_id = format!("stored_query_lint:{}:{version}", text("name"));
        let held: Vec<StoredQueryWarning> = decode_node(core, &lint_id)
            .and_then(|lint| serde_json::from_value(lint.get("warnings")?.clone()).ok())
            .unwrap_or_default();
        if warnings == held {
            continue;
        }
        let mut fields = serde_json::Map::new();
        fields.insert("type".into(), "StoredQueryLint".into());
        fields.insert("name".into(), text("name").into());
        fields.insert("version".into(), version.into());
        fields.insert(
            "warnings".into(),
            serde_json::to_value(&warnings).map_err(|e| e.to_string())?,
        );
        fields.insert("linted_at_ms".into(), now_ms.into());
        operations.push(upsert(&lint_id, fields));
    }
    cache.relinted_at.insert(graph.to_string(), now_ms);
    if operations.is_empty() {
        return Ok(());
    }
    if decode_node(core, LEASE_NODE_ID).is_none() {
        commit(
            state,
            graph,
            vec![upsert(LEASE_NODE_ID, LeaseRecord::default().to_fields())],
        )
        .await?;
    }
    let cell = GraphLeaseCell { core };
    let ttl_ms = poll_s.max(1) * 3_000;
    let Some(fence) = contend(&cell, host, now_ms, ttl_ms).map_err(|e| format!("{e:?}"))? else {
        return Ok(());
    };
    cell.read()
        .leadership()
        .authorize(host, fence, now_ms)
        .map_err(|e| e.to_string())?;
    commit(state, graph, operations).await
}

/// The schedules with a time that passed and that nobody acted on, and the oldest of these times:
/// what a held engine did not fire (`MEDULLA-DURABLE-KERNEL-R862.21`).
pub(super) async fn passed_schedules(
    state: &Arc<RwLock<ServerState>>,
) -> Result<(u64, Option<u64>), String> {
    let mut graphs: Vec<String> = {
        let current = state.read().await;
        let listed = current.registry.list().into_iter();
        listed.map(|(graph, _)| graph).collect()
    };
    graphs.sort();
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let scan = PassScan {
        from_ms: now_ms,
        followed: false,
        lookback_ms: medulla_server_api_knob_config::knob_config::knobs()
            .jobs_schedule_missed_lookback_s
            .saturating_mul(1_000),
    };
    let mut cache = ScheduleCache::default();
    let mut oldest = Vec::new();
    // One graph at a time: after a restore most of them are not in memory yet.
    for name in graphs {
        let opened = medulla_server_api::api::reentry::open_graphs(state, vec![name]).await?;
        for (graph, core) in opened {
            for record in cache.schedules(&graph, &core, now_ms) {
                if record.state != ScheduleState::Enabled {
                    continue;
                }
                let start = scan
                    .start_ms(&record.spec, &load_run(&core, &record))
                    .max(record.resumed_ms);
                let windows = record.spec.due_windows(start, now_ms + 1);
                oldest.extend(windows.ok().and_then(|due| due.into_iter().min()));
            }
        }
    }
    Ok((oldest.len() as u64, oldest.into_iter().min()))
}

/// The run record of a schedule, the initial one when none is stored.
fn load_run(core: &GraphCore, record: &ScheduleRecord) -> ScheduleRun {
    let id = ScheduleRun::node_id(&record.tenant, &record.name);
    ScheduleRun::from_fields(decode_node(core, &id).as_ref())
}

/// Whether the work item is still active. A work item the store no longer holds is finished.
fn job_active(store: &JobStore, job_id: &str) -> bool {
    store
        .get(job_id)
        .map(|job| !job.state.is_terminal())
        .unwrap_or(false)
}

/// Charge the schedule for its last work item once it has finished.
fn settle(run: &mut ScheduleRun, store: &JobStore) {
    let Some(job_id) = run.active_job.clone() else {
        return;
    };
    match store.get(&job_id) {
        Ok(job) => {
            if let Some(usage) = finished_usage(&job) {
                run.charge(usage);
            }
        }
        Err(_) => run.active_job = None,
    }
}

/// Whether another member of the schedule's exclusion group has an active work item, and the
/// newest fired window of any member. Group members are the schedules of the same tenant that
/// name the same group.
fn group_facts(
    core: &GraphCore,
    store: &JobStore,
    record: &ScheduleRecord,
    schedules: &[ScheduleRecord],
) -> (bool, Option<u64>) {
    let Some(group) = record.exclusion_group.as_deref() else {
        return (false, None);
    };
    let mut active = false;
    let mut last_fired = None;
    for member in schedules.iter().filter(|other| {
        other.tenant == record.tenant && other.exclusion_group.as_deref() == Some(group)
    }) {
        let run = load_run(core, member);
        last_fired = last_fired.max(run.last_fired_ms);
        if member.name != record.name {
            active |= run
                .active_job
                .as_deref()
                .is_some_and(|job| job_active(store, job));
        }
    }
    (active, last_fired)
}

fn upsert(id: &str, fields: serde_json::Map<String, Value>) -> Value {
    json!({"op": "upsert_node", "id": id, "properties": fields})
}

/// The context one fired window's submit rides (MEDULLA-IDENTITY-R762): the
/// schedule's own owner — the originator the record names — under the
/// authority captured for it, minted the way the job runner mints a job's
/// context. The scheduler holds no identity of its own: the standing service
/// grant is gone (MEDULLA-IDENTITY-R762), and the submit path's graph check
/// resolves the caller from the persisted store (MEDULLA-IDENTITY-R765.3), so
/// the tick dispatches as the owner and never as a fixed service actor. A
/// schedule that names no originator, or another one than its owner, is refused
/// with a typed code: a stored record may be older than the guard of its write.
/// Without sign-in the owner is the owner of the instance or a program with a name of its own.
async fn owner_context(
    state: &Arc<RwLock<ServerState>>,
    record: &ScheduleRecord,
    session: String,
) -> Result<VerifiedRequestContext, String> {
    if record.state == ScheduleState::AwaitingOwner || !super::schedules::names_its_owner(record) {
        return Err(
            "SCHEDULE_NO_ORIGINATOR: the schedule names no originator that is its owner; its \
             fired window is refused"
                .to_string(),
        );
    }
    let without_sign_in = {
        let state = state.read().await;
        state
            .local_anonymous
            .then(|| state.isolation.registered_agent_ids())
    };
    if let Some(registered) = without_sign_in {
        return VerifiedRequestContext::without_sign_in(
            &record.originator,
            &registered,
            &record.tenant,
            medulla_jobs::actor_authority::SCHEDULE_TICK_SCOPES
                .iter()
                .map(|scope| (*scope).to_string())
                .collect(),
            session,
        );
    }
    let tenant = medulla_types::tenant_identity::tenant_scope_of(&record.tenant);
    let authority = medulla_jobs::actor_authority::actor_authority(
        &record.originator,
        &tenant,
        medulla_jobs::actor_authority::SCHEDULE_TICK_SCOPES,
    )
    .map_err(|_| {
        "SCHEDULE_NO_ORIGINATOR: the schedule names no originator; its fired \
         window is refused"
            .to_string()
    })?;
    Ok(VerifiedRequestContext::acting_for_job(
        &authority,
        super::submit::SCHEDULER_SERVICE_ACTOR,
    ))
}

async fn dispatch(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    record: &ScheduleRecord,
    session: String,
    method: Method,
) -> Result<Response, String> {
    // The request id is part of a job submit's batch identity, so it is derived from the
    // session: one window always submits under one identity (a replay of it answers the job it
    // made), and the next window under another. A shared id would make every window of a
    // schedule replay the first window's job.
    let id = {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(session.as_bytes());
        u64::from_le_bytes(digest[..8].try_into().expect("eight bytes"))
    };
    let context = owner_context(state, record, session).await?;
    let response = medulla_server_api::api::reentry::dispatch_verified_request(
        state,
        Request {
            id,
            graph: graph.to_string(),
            auth_token: String::new(),
            agent_id: Some(context.agent_id().to_string()),
            method,
            trace_id: None,
        },
        context,
    )
    .await;
    response.refusal_text().map_or(Ok(response), Err)
}

/// Write `ops` as one batch. The tick's housekeeping writes — the dashboard purge,
/// the lease record, the relint receipt, the tick ledger — are the engine maintaining
/// its own schedule state, so they commit through the engine-internal MutationBatch
/// path under an engine principal. They must not ride the service actor's dispatch:
/// the service actor is not a System caller, and the row-write guard refuses its
/// writes to rows it does not see (MEDULLA-IDENTITY-R760). A fired job keeps its
/// owner-substituted submit path (`submit_scheduled_job`).
async fn commit(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    ops: Vec<Value>,
) -> Result<(), String> {
    let operations_msgpack = rmp_serde::to_vec_named(&ops)
        .map_err(|_| "schedule tick batch encoding failed".to_string())?;
    let (persistence, core) = {
        let s = state.read().await;
        (
            s.persistence.clone(),
            s.registry.get(graph).map(|entry| Arc::clone(&entry.core)),
        )
    };
    let persistence = persistence.ok_or_else(|| {
        "SCHEDULE_TICK_PERSISTENCE_UNAVAILABLE: the tick's housekeeping commit needs the authoritative backend".to_string()
    })?;
    let core = core.ok_or_else(|| format!("SCHEDULE_TICK_GRAPH_UNRESIDENT: graph '{graph}'"))?;
    // One batch identity per call: the lease and ledger writes of one pass can share a
    // millisecond, and a repeated id would replay the first write-set over the second.
    let batch_id = format!(
        "{SERVICE}:{graph}:{}:{}",
        unix_ms(),
        Nonce::minted().to_hex()
    );
    let result = ResultPayload::Json(json!({ "operations": ops.len() }));
    medulla_server_mutation::mutation_batch::commit_internal_graph_methods_with_nonce(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            Some(&persistence),
            &core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: 0,
                principal: Some("engine:schedule-tick"),
            },
            medulla_server_mutation::mutation_batch::CommitScope {
                tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                graph,
            },
            &batch_id,
            vec![Method::BatchUpdate { operations_msgpack }],
            &result,
        ),
    )
    .await
    .map(|_| ())
}

/// Submit the job of the schedule's task kind; the idempotency session names the tick, so a
/// replay of the same window cannot create a second job.
async fn submit_scheduled_job(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    record: &ScheduleRecord,
    window_ms: u64,
) -> Result<String, String> {
    if record.task_kind == medulla_jobs::schedule::PAPER_INTAKE_TASK_KIND {
        return enqueue_paper_intake(state, record, window_ms).await;
    }
    if record.task_kind == medulla_jobs::schedule::AGENT_RUN_TASK_KIND {
        return enqueue_agent_run(state, record, window_ms).await;
    }
    let job = job_for_task_kind(&record.task_kind).map_err(|e| e.to_string())?;
    let spec = SubmitJobSpec {
        graph: graph.to_string(),
        // The fired job belongs to the schedule's owner, not to this service. The tick
        // dispatches as that owner, under the authority captured for it
        // (MEDULLA-IDENTITY-R762), so the spec names the same originator and the served
        // Submit records it as the job's originator (MEDULLA-IDENTITY-R761.1.3).
        tenant: record.tenant.clone(),
        actor: record.originator.clone(),
        purpose: format!("schedule:{}", record.name),
        priority: 0,
        deadline_unix_ms: None,
        quota_cpu_ms: None,
        memory_bytes: None,
        io_bytes: None,
        output_bytes: None,
        worker_pool: String::new(),
        worker_region: String::new(),
        required_capabilities: (!job.required_capability.is_empty())
            .then(|| job.required_capability.to_string())
            .into_iter()
            .collect(),
        max_attempts: 1,
        backoff_ms: 0,
        kind: JobKind::MineAssociate {
            transactions: Vec::new(),
            min_support: job.min_support,
            min_confidence: job.min_confidence,
            algorithm: job.algorithm.to_string(),
        },
    };
    let session = tick_node_id(&record.tenant, &record.name, window_ms);
    let response = dispatch(
        state,
        graph,
        record,
        session,
        Method::AnalyticsJob {
            op: JobOp::Submit(spec),
        },
    )
    .await?;
    submitted_job_id(&response).ok_or_else(|| "scheduled job submit returned no job id".to_string())
}

/// The graph that holds the platform goals.
const COMMONS_GRAPH: &str = "__commons__";
/// The node label of a platform goal in the commons graph.
const PLATFORM_GOAL_LABEL: &str = "PlatformGoal";
/// The ingest queue a paper intake task is enqueued on.
const PAPER_INTAKE_QUEUE: &str = "ingest";

/// The run id of one paper intake firing: `sha256(schedule_id + boundary)`.
pub(crate) fn paper_intake_run_id(schedule_id: &str, boundary_ms: u64) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(schedule_id.as_bytes());
    hasher.update(boundary_ms.to_string().as_bytes());
    hex::encode(hasher.finalize())
}

/// The ids of the `:PlatformGoal` nodes of the commons graph, sorted. None when the commons graph
/// is not resident.
async fn platform_goal_ids(state: &Arc<RwLock<ServerState>>) -> Vec<String> {
    let core = {
        let current = state.read().await;
        current
            .registry
            .get(COMMONS_GRAPH)
            .map(|entry| entry.core.clone())
    };
    let mut ids: Vec<String> = core
        .map(|core| {
            core.get_nodes_by_label(PLATFORM_GOAL_LABEL, usize::MAX)
                .into_iter()
                .map(|(id, _)| id)
                .collect()
        })
        .unwrap_or_default();
    ids.sort();
    ids
}

/// Enqueue the one `paper_intake` task of the window (MEDULLA-REPO-INGEST-R006.6): its payload
/// names the run id, the cycle boundary and the platform goal ids, and its idempotency key is the
/// run id, so a repeated firing of the same boundary writes nothing. The queue row is the only
/// write. A repeat answers the run id and reports `PAPER_INTAKE_DUPLICATE_RUN`.
async fn enqueue_paper_intake(
    state: &Arc<RwLock<ServerState>>,
    record: &ScheduleRecord,
    window_ms: u64,
) -> Result<String, String> {
    let schedule_id = ScheduleRecord::node_id(&record.tenant, &record.name);
    let run_id = paper_intake_run_id(&schedule_id, window_ms);
    let goal_ids = platform_goal_ids(state).await;
    let payload = serde_json::to_string(&json!({
        "kind": medulla_jobs::schedule::PAPER_INTAKE_TASK_KIND,
        "run_id": run_id,
        "cycle_boundary_ms": window_ms,
        "goal_ids": goal_ids,
    }))
    .map_err(|error| error.to_string())?;
    let (job_id, duplicate) = submit_queue_task(
        state,
        record,
        PAPER_INTAKE_QUEUE,
        medulla_jobs::schedule::PAPER_INTAKE_TASK_KIND,
        &run_id,
        payload,
        Some(u32::MAX),
    )
    .await?;
    if duplicate {
        eprintln!(
            "{}: run {run_id} already holds a queue row",
            medulla_jobs::schedule::PAPER_INTAKE_DUPLICATE_RUN
        );
    }
    Ok(job_id)
}

/// Enqueue the one `agent_run` task of the window (MEDULLA-PLACEMENT-R751.762.1): its payload names
/// the run id, the schedule, the cycle boundary and the originator the run acts for, and its
/// idempotency key is the run id, so a repeated firing of the same window writes nothing. The
/// queue row is the only write; the consumer that claims the task runs the agent.
async fn enqueue_agent_run(
    state: &Arc<RwLock<ServerState>>,
    record: &ScheduleRecord,
    window_ms: u64,
) -> Result<String, String> {
    let schedule_id = ScheduleRecord::node_id(&record.tenant, &record.name);
    let run_id = paper_intake_run_id(&schedule_id, window_ms);
    let payload = serde_json::to_string(&json!({
        "kind": medulla_jobs::schedule::AGENT_RUN_TASK_KIND,
        "run_id": run_id,
        "schedule": record.name,
        "cycle_boundary_ms": window_ms,
        "originator": record.originator,
    }))
    .map_err(|error| error.to_string())?;
    submit_queue_task(
        state,
        record,
        medulla_jobs::schedule::AGENT_RUN_QUEUE,
        medulla_jobs::schedule::AGENT_RUN_TASK_KIND,
        &run_id,
        payload,
        None,
    )
    .await
    .map(|(job_id, _)| job_id)
}

/// Submit one queued task for a fired window and answer its job id and whether the run already
/// held a queue row.
async fn submit_queue_task(
    state: &Arc<RwLock<ServerState>>,
    record: &ScheduleRecord,
    queue: &str,
    kind: &str,
    run_id: &str,
    payload: String,
    max_attempts: Option<u32>,
) -> Result<(String, bool), String> {
    // The task belongs to the agent the record names, like the job of any other kind; a record
    // that names none queues nothing.
    let owner = owner_context(state, record, run_id.to_string()).await?;
    let actor = medulla_server_api_knob_config::carrier::CarrierAuthority::from_verified(&owner)?
        .actor_scope()
        .to_string();
    let store = outbox_job_store(state).await?;
    let now_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms() as i64;
    let spec = medulla_jobs::TaskSubmit {
        tenant: record.tenant.clone(),
        actor,
        tenant_capability: medulla_h_jobs_executor_quality::task_queue::tenant_capability(
            &record.tenant,
        ),
        queue: queue.to_string(),
        kind: kind.to_string(),
        payload_ref: payload,
        idempotency_key: run_id.to_string(),
        priority: medulla_work_types::task_queue::default_priority(),
        not_before_ms: 0,
        job_id: Some(run_id.to_string()),
        max_attempts,
    };
    match store.submit_task(spec, now_ms).map_err(|e| e.to_string())? {
        medulla_jobs::TaskSubmitOutcome::Enqueued(job) => Ok((job.job_id, false)),
        medulla_jobs::TaskSubmitOutcome::Duplicate => Ok((run_id.to_string(), true)),
    }
}

/// The work item id a submit response carries.
fn submitted_job_id(response: &Response) -> Option<String> {
    let record = match response.result.as_ref()? {
        ResultPayload::Json(value) => value.clone(),
        ResultPayload::Raw(bytes) => rmp_serde::from_slice::<Value>(bytes).ok()?,
        _ => return None,
    };
    record.get("job_id")?.as_str().map(str::to_string)
}

// MEDULLA-TYPED-PACKS-R109.4: the purge of a deleted dashboard runs through the real schedule
// tick pass (`tick_pass` -> `purge_due_dashboards`) on a served engine state, with the retention
// knob at its one-day floor and a controlled clock handed to the pass, never a faked null body.
#[cfg(test)]
mod dashboard_purge_tick_tests {
    use super::*;
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::support_04::GraphType;
    use medulla_server_auth::auth::{
        dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller,
    };
    use medulla_types_contract::dashboard::{
        dashboard_node_id, dashboard_revision_node_id, DashboardAssetOp, DashboardBody,
        DashboardPanel,
    };

    const SECRET: &str = "dashboard-purge-tick-test-secret";
    const ISSUER: &str = "dashboard-purge-tick-test-issuer";
    const TENANT: &str = "tenant-shared";
    const GRAPH: &str = "dashboard-purge-tick-test";
    const DAY_MS: u64 = 86_400_000;

    fn next_nonce() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    async fn call(state: &Arc<RwLock<ServerState>>, method: Method) -> Response {
        let id = next_nonce() + 1;
        let request = scoped_test_request_on(
            SECRET,
            id,
            GRAPH,
            method,
            ScopedTestCaller {
                principal: ISSUER,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("dashboard-purge-nonce-{id}"),
                idempotency_key: &format!("dashboard-purge-key-{id}"),
            },
        );
        dispatch_test_on_heap(state, request).await
    }

    async fn dashboard(state: &Arc<RwLock<ServerState>>, op: DashboardAssetOp) -> Response {
        call(state, Method::DashboardAsset { op: Box::new(op) }).await
    }

    async fn core_of(state: &Arc<RwLock<ServerState>>) -> Arc<GraphCore> {
        let s = state.read().await;
        s.registry
            .all_entries()
            .into_iter()
            .find(|entry| entry.name == GRAPH)
            .expect("the dashboard graph")
            .core
            .clone()
    }

    #[tokio::test]
    // spec: MEDULLA-TYPED-PACKS-R109.4
    async fn the_schedule_tick_purges_a_deleted_dashboard_after_its_retention_and_a_read_refuses_purged(
    ) {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        std::mem::forget(dir);
        let state = Arc::new(RwLock::new(server));
        let created = call(
            &state,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);

        let body = DashboardBody {
            panels: vec![DashboardPanel {
                id: "p0".into(),
                source: "orders".into(),
                query: "SELECT * FROM orders".into(),
                terms: Vec::new(),
                concepts: Vec::new(),
            }],
            layout: Value::Null,
            parameters: Value::Null,
        };
        for revision in 0..2 {
            let saved = dashboard(
                &state,
                DashboardAssetOp::Save {
                    id: "purge-me".into(),
                    body: body.clone(),
                    revision,
                },
            )
            .await;
            assert!(saved.error.is_none(), "{:?}", saved.error);
        }
        let kept = dashboard(
            &state,
            DashboardAssetOp::Save {
                id: "kept".into(),
                body: body.clone(),
                revision: 0,
            },
        )
        .await;
        assert!(kept.error.is_none(), "{:?}", kept.error);
        let deleted = dashboard(
            &state,
            DashboardAssetOp::Delete {
                id: "purge-me".into(),
                expected_revision: None,
            },
        )
        .await;
        assert!(deleted.error.is_none(), "{:?}", deleted.error);

        let core = core_of(&state).await;
        let removed_ms = decode_node(&core, &dashboard_node_id("purge-me"))
            .and_then(|node| node.get("removed_at_ms").and_then(Value::as_u64))
            .expect("the delete stamped removed_at_ms");
        let body_of = |id: &str| decode_node(&core, id).and_then(|node| node.get("body").cloned());
        let mut cache = ScheduleCache {
            dashboard_retention_days: Some(1),
            ..ScheduleCache::default()
        };

        // One pass a moment before the retention ends purges nothing.
        tick_pass(
            &state,
            "engine:test",
            &mut cache,
            removed_ms,
            removed_ms + DAY_MS - 1,
            1,
        )
        .await
        .unwrap();
        assert!(body_of(&dashboard_node_id("purge-me")).is_some_and(|b| !b.is_null()));

        // One pass once the retention has ended nulls the body of the asset and of every
        // revision, keeps the revision nodes, and leaves the live dashboard alone.
        tick_pass(
            &state,
            "engine:test",
            &mut cache,
            removed_ms + DAY_MS,
            removed_ms + DAY_MS + 1,
            1,
        )
        .await
        .unwrap();
        for id in [
            dashboard_node_id("purge-me"),
            dashboard_revision_node_id("purge-me", 1),
            dashboard_revision_node_id("purge-me", 2),
        ] {
            assert!(decode_node(&core, &id).is_some(), "{id} stays");
            assert!(
                body_of(&id).is_none_or(|b| b.is_null()),
                "{id} body is purged"
            );
        }
        assert!(body_of(&dashboard_node_id("kept")).is_some_and(|b| !b.is_null()));

        // The next read refuses as purged, and the restore is refused too.
        let read = dashboard(
            &state,
            DashboardAssetOp::Get {
                id: "purge-me".into(),
            },
        )
        .await;
        assert!(
            read.refusal_text()
                .is_some_and(|e| e.contains("DASHBOARD_PURGED")),
            "{:?}",
            read.error
        );
    }
}

// MEDULLA-PLACEMENT-R751.759: the owned schedule lifecycle through the real tick task body. The
// tick reads one injected clock (`tick_once`), so the test moves a `ManualClock` by whole windows
// and never sleeps or polls. Schedules are created, paused, resumed and read through the served
// `AnalyticsJob` methods; the resume instant and the work-item timestamps come from the engine
// clock, which the test sets to the manual clock with `with_engine_clock_offset`.
#[cfg(test)]
mod schedule_lifecycle_tick_tests {
    use super::*;
    use medulla_kernel::kernel::dispatch_support::{
        authoritative_now_ms, with_engine_clock_offset,
    };
    use medulla_persistence::redb_backend::RedbBackend;
    use medulla_protocol_types::protocol::Method;
    use medulla_protocol_types_result_contract::result_contract::coordination::ScheduleTickList;
    use medulla_protocol_types_result_contract::support_04::GraphType;
    use medulla_server_auth::auth::{
        dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller,
    };
    use medulla_types::clock::ManualClock;

    const SECRET: &str = "schedule-lifecycle-tick-test-secret";
    const ISSUER: &str = "schedule-lifecycle-tick-test-issuer";
    const TENANT: &str = "tenant-shared";
    const GRAPH: &str = "schedule-lifecycle-tick-test";
    const EVERY_MS: u64 = 2_000;
    const PERIOD_S: u64 = 12;
    const POLL_S: u64 = 1;
    /// How far ahead of the wall the manual clock starts.
    const AHEAD_MS: u64 = 3_600_000;

    fn next_nonce() -> u64 {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
    }

    /// The engine clock a served call reads: the manual clock, set as an offset from the wall.
    fn engine_offset(clock: &ManualClock) -> u64 {
        clock.now_ms().saturating_sub(authoritative_now_ms())
    }

    async fn call(
        state: &Arc<RwLock<ServerState>>,
        clock: &ManualClock,
        method: Method,
    ) -> Response {
        let id = next_nonce() + 1;
        let request = scoped_test_request_on(
            SECRET,
            id,
            GRAPH,
            method,
            ScopedTestCaller {
                principal: ISSUER,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("schedule-lifecycle-nonce-{id}"),
                idempotency_key: &format!("schedule-lifecycle-key-{id}"),
            },
        );
        with_engine_clock_offset(engine_offset(clock), dispatch_test_on_heap(state, request)).await
    }

    fn body<T: serde::de::DeserializeOwned>(response: Response) -> T {
        assert!(response.error.is_none(), "failed: {:?}", response.error);
        match response.result {
            Some(ResultPayload::Json(value)) => serde_json::from_value(value).expect("typed body"),
            Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(&bytes).expect("typed body"),
            other => panic!("unexpected payload {other:?}"),
        }
    }

    async fn job_op(state: &Arc<RwLock<ServerState>>, clock: &ManualClock, op: JobOp) -> Response {
        call(state, clock, Method::AnalyticsJob { op }).await
    }

    async fn create(
        state: &Arc<RwLock<ServerState>>,
        clock: &ManualClock,
        name: &str,
        task_kind: &str,
        budget: Option<(u64, u64, u64)>,
    ) {
        let start_ms = clock.now_ms();
        let (max_run_s, max_tokens, period_s) = match budget {
            Some((run_s, tokens, period)) => (Some(run_s), Some(tokens), Some(period)),
            None => (None, None, None),
        };
        let created = job_op(
            state,
            clock,
            JobOp::ScheduleCreate {
                graph: GRAPH.into(),
                name: name.into(),
                spec: json!({"interval": {"every_ms": EVERY_MS, "start_ms": start_ms}}),
                task_kind: task_kind.into(),
                max_run_s,
                max_tokens,
                period_s,
                exclusion_group: None,
                min_spacing_s: None,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);
    }

    async fn ticks(
        state: &Arc<RwLock<ServerState>>,
        clock: &ManualClock,
        name: &str,
    ) -> ScheduleTickList {
        body(
            job_op(
                state,
                clock,
                JobOp::ScheduleTicks {
                    graph: GRAPH.into(),
                    name: name.into(),
                    limit: None,
                },
            )
            .await,
        )
    }

    /// Cancel the work item the schedule's newest fired tick submitted.
    async fn finish_last_run(state: &Arc<RwLock<ServerState>>, clock: &ManualClock, name: &str) {
        let list = ticks(state, clock, name).await;
        let job_id = list
            .ticks
            .iter()
            .rev()
            .find_map(|tick| tick.work_item_id.clone())
            .expect("a fired tick links its work item");
        let cancelled = job_op(
            state,
            clock,
            JobOp::Cancel {
                job_id: job_id.clone(),
            },
        )
        .await;
        assert!(
            cancelled.error.is_none(),
            "cancel {job_id} of {name}: {:?} among {:?}",
            cancelled.refusal_text(),
            list.ticks
        );
    }

    /// One wake of the tick task at the manual clock's instant.
    async fn wake(
        state: &Arc<RwLock<ServerState>>,
        cache: &mut ScheduleCache,
        last_ms: &mut u64,
        clock: &ManualClock,
    ) {
        with_engine_clock_offset(
            engine_offset(clock),
            tick_once(state, "engine:test", cache, last_ms, clock, POLL_S),
        )
        .await;
    }

    #[tokio::test]
    // spec: MEDULLA-PLACEMENT-R751.762.1
    async fn an_agent_run_schedule_enqueues_one_task_and_the_engine_runs_nothing() {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        server.seams.external_schedule_tick.set(()).unwrap();
        std::mem::forget(dir);
        let state = Arc::new(RwLock::new(server));
        let clock = ManualClock::new((authoritative_now_ms() + AHEAD_MS) / EVERY_MS * EVERY_MS);
        let window0 = clock.now_ms();
        let created = call(
            &state,
            &clock,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);

        // Only `agent_run` is admitted; a neighbouring kind is still refused.
        let refused = job_op(
            &state,
            &clock,
            JobOp::ScheduleCreate {
                graph: GRAPH.into(),
                name: "roles".into(),
                spec: json!({"interval": {"every_ms": EVERY_MS, "start_ms": window0}}),
                task_kind: "roles.run".into(),
                max_run_s: None,
                max_tokens: None,
                period_s: None,
                exclusion_group: None,
                min_spacing_s: None,
            },
        )
        .await;
        assert!(
            refused
                .refusal_text()
                .is_some_and(|e| e.contains("INVALID_SCHEDULE")),
            "{:?}",
            refused.error
        );

        create(&state, &clock, "agents", "agent_run", None).await;
        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;

        // The window fired and linked the one task it enqueued.
        let list = ticks(&state, &clock, "agents").await;
        assert_eq!(list.ticks.len(), 1, "{:?}", list.ticks);
        assert_eq!(list.ticks[0].outcome, "fired");
        assert_eq!(list.ticks[0].window_start_ms, window0);
        let task_id = list.ticks[0]
            .work_item_id
            .clone()
            .expect("the fired tick links its queued task");

        // The task sits unclaimed on the tenant's `agent_run` queue and carries the run's
        // identity; nothing in the engine claimed or ran it.
        let store = outbox_job_store(&state)
            .await
            .expect("the process job store resolves");
        let task = store.get(&task_id).expect("the queued task is stored");
        assert_eq!(task.algo.family, "task.agent_run");
        assert_eq!(task.algo.algorithm, "agent_run");
        assert!(
            matches!(task.state, medulla_jobs::model::JobState::Submitted { .. }),
            "{:?}",
            task.state
        );
        let payload: Value =
            serde_json::from_slice(task.input_payload.as_deref().expect("a payload")).unwrap();
        assert_eq!(payload["kind"], "agent_run");
        assert_eq!(payload["run_id"], task_id);
        assert_eq!(payload["schedule"], "agents");
        assert_eq!(payload["cycle_boundary_ms"], window0);
        assert_eq!(payload["originator"], ISSUER);
        let load = store.task_queue_load(TENANT, "agent_run").unwrap();
        assert_eq!((load.queued, load.running), (1, 0));

        // A second wake inside the same window enqueues nothing more.
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let load = store.task_queue_load(TENANT, "agent_run").unwrap();
        assert_eq!((load.queued, load.running), (1, 0));
    }

    /// Without sign-in a program with a name of its own keeps its schedule, and each window runs
    /// with the rights the program has at that moment.
    #[cfg(feature = "security")]
    #[tokio::test]
    // spec: MEDULLA-IDENTITY-R761.1.3
    async fn without_sign_in_a_window_runs_as_the_program_that_planned_it() {
        use medulla_identity_core_types::acl::{
            AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
        };
        const PROGRAM: &str = "agent:planner";
        let (state, clock) = ticked_state().await;
        let write = Grant {
            role: "planner".into(),
            resource: ResourceSelector::Graph(GRAPH.into()),
            action: RbacAction::Write,
            effect: GrantEffect::Allow,
        };
        {
            let mut state = state.write().await;
            state.local_anonymous = true;
            state.isolation.add_role(Role::new("planner"));
            state.isolation.add_grant(Grant {
                action: RbacAction::Read,
                ..write.clone()
            });
            state.isolation.add_grant(write.clone());
            for (agent_id, role, roles) in [
                ("anonymous", AgentRole::System, vec![]),
                (PROGRAM, AgentRole::Agent, vec!["planner".to_string()]),
            ] {
                state.isolation.register_agent(AgentIdentity {
                    agent_id: agent_id.to_string(),
                    role,
                    teams: Vec::new(),
                    roles,
                });
            }
        }
        let create = JobOp::ScheduleCreate {
            graph: GRAPH.into(),
            name: "planned".into(),
            spec: json!({"interval": {"every_ms": EVERY_MS, "start_ms": clock.now_ms()}}),
            task_kind: "agent_run".into(),
            max_run_s: None,
            max_tokens: None,
            period_s: None,
            exclusion_group: None,
            min_spacing_s: None,
        };
        let created = with_engine_clock_offset(
            engine_offset(&clock),
            medulla_server_api::api::reentry::dispatch_verified_request(
                &state,
                Request {
                    id: 1,
                    graph: GRAPH.into(),
                    auth_token: String::new(),
                    agent_id: Some(PROGRAM.into()),
                    method: Method::AnalyticsJob { op: create },
                    trace_id: None,
                },
                VerifiedRequestContext::sandbox_tenant(
                    PROGRAM,
                    TENANT,
                    vec!["*".to_string()],
                    "plan".to_string(),
                ),
            ),
        )
        .await;
        assert_eq!(created.refusal_text(), None);

        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let store = outbox_job_store(&state).await.expect("the job store");
        let queued = || {
            store
                .task_queue_load(TENANT, "agent_run")
                .expect("the queue")
                .queued
        };
        assert_eq!(queued(), 1, "the program may write the graph: it runs");

        // The program loses its right; the next window may not do what it may not.
        assert!(state.write().await.isolation.remove_grant(&write));
        clock.advance_ms(EVERY_MS);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        assert_eq!(queued(), 1, "a window ran for a program without the right");
    }

    /// A state with [`GRAPH`] whose tick the test wakes itself, and its clock at the start of a
    /// window.
    async fn ticked_state() -> (Arc<RwLock<ServerState>>, ManualClock) {
        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        // This test is the tick: it wakes the pass itself on the injected clock, so the engine's
        // own wall-clock tick task stands down for this state instead of contending for the lease.
        server.seams.external_schedule_tick.set(()).unwrap();
        std::mem::forget(dir);
        let state = Arc::new(RwLock::new(server));

        // The clock starts on a window boundary and every wake lands half a window after one,
        // so no resume instant ever ties with a window. The engine clock moves ahead of the wall
        // by an offset that cannot be negative, so the manual clock starts far enough ahead that
        // the real time this test takes never overtakes it.
        let clock = ManualClock::new((authoritative_now_ms() + AHEAD_MS) / EVERY_MS * EVERY_MS);
        let created = call(
            &state,
            &clock,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);
        // The runs this test finishes are its own: the schedule policy declares no colocated
        // executor, so no pool worker claims a fired work item on the wall clock.
        let mut policy: medulla_work_types::scheduler_config::SchedulerConfig =
            body(call(&state, &clock, Method::GetSchedulerConfig).await);
        policy.analytics_workers = 0;
        let stored = call(
            &state,
            &clock,
            Method::SetSchedulerConfig { config: policy },
        )
        .await;
        assert!(stored.error.is_none(), "{:?}", stored.refusal_text());
        (state, clock)
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.9
    /// Two states of one process, each with a directory of its own, share no jobs and no workers.
    #[tokio::test]
    async fn states_of_one_process_share_no_jobs_and_no_workers() {
        let (state, clock) = Box::pin(ticked_state()).await;
        let (other, _) = Box::pin(ticked_state()).await;
        create(&state, &clock, "runs", "association.refresh", None).await;
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        let store = outbox_job_store(&state).await.unwrap();
        assert!(other.read().await.seams.job_workers.get().is_none());
        let other_store = outbox_job_store(&other).await.unwrap();
        for served in [&state, &other] {
            assert!(served.read().await.seams.job_workers.get().is_some());
        }

        let mut cache = ScheduleCache::default();
        wake(&state, &mut cache, &mut last_ms, &clock).await;

        let fired = ticks(&state, &clock, "runs").await.ticks;
        let job = fired[0].work_item_id.as_deref().expect("a fired window");
        assert!(store.get(job).is_ok());
        assert!(other_store.get(job).is_err());
    }

    // spec: MEDULLA-IDENTITY-R761.1.3
    /// A schedule that names no agent queues no task, whoever its record names as the owner.
    #[tokio::test]
    async fn a_schedule_without_an_originator_queues_no_task() {
        let (state, clock) = Box::pin(ticked_state()).await;
        let store = outbox_job_store(&state).await.unwrap();
        for (task_kind, queue) in [
            (
                medulla_jobs::schedule::AGENT_RUN_TASK_KIND,
                medulla_jobs::schedule::AGENT_RUN_QUEUE,
            ),
            (
                medulla_jobs::schedule::PAPER_INTAKE_TASK_KIND,
                PAPER_INTAKE_QUEUE,
            ),
        ] {
            let record = ScheduleRecord {
                name: task_kind.to_string(),
                owner: "principal:sha256:somebody".to_string(),
                originator: String::new(),
                tenant: TENANT.to_string(),
                spec: medulla_jobs::schedule::ScheduleSpec::Interval {
                    every_ms: EVERY_MS,
                    start_ms: 0,
                },
                task_kind: task_kind.to_string(),
                state: Default::default(),
                before_wait: None,
                resumed_ms: 0,
                budget: medulla_jobs::schedule_run::ScheduleBudget {
                    max_run_s: 60,
                    max_tokens: 1,
                    period_s: 60,
                },
                exclusion_group: None,
                min_spacing_s: 0,
            };
            let refused = submit_scheduled_job(&state, GRAPH, &record, clock.now_ms())
                .await
                .unwrap_err();
            assert!(refused.starts_with("SCHEDULE_NO_ORIGINATOR"), "{refused}");
            assert_eq!(store.task_queue_load(TENANT, queue).unwrap().queued, 0);
        }
    }

    // spec: MEDULLA-IDENTITY-R761.1.3
    /// A stored schedule in the name of somebody else records a refused window, and the other
    /// schedules of the pass still fire.
    #[tokio::test]
    async fn a_stored_schedule_of_somebody_else_is_refused_and_stops_no_other() {
        let (state, clock) = Box::pin(ticked_state()).await;
        create(&state, &clock, "runs", "association.refresh", None).await;
        let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
        let own = core.nodes_by_property("type", "Schedule").unwrap();
        let node = decode_node(&core, &own[0]).unwrap();
        let record: ScheduleRecord =
            serde_json::from_str(node["schedule_body"].as_str().unwrap()).unwrap();
        let somebody =
            medulla_server_api_knob_config::mutation_batch::identity_metadata::principal_persistence_id(
                "somebody",
            );
        // Both names sort before the schedule that must still fire. The first record is one of a
        // release without the originator field, the second names two people.
        let planted = [
            ("a-older", String::new()),
            ("b-mixed", record.originator.clone()),
        ];
        for (name, originator) in &planted {
            let foreign = ScheduleRecord {
                name: name.to_string(),
                owner: somebody.clone(),
                originator: originator.clone(),
                ..record.clone()
            };
            let mut fields = node.as_object().unwrap().clone();
            fields.insert("name".into(), (*name).into());
            fields.insert("_owner".into(), somebody.clone().into());
            let body = serde_json::to_string(&foreign).unwrap();
            fields.insert("schedule_body".into(), body.into());
            let id = ScheduleRecord::node_id(&foreign.tenant, name);
            commit(&state, GRAPH, vec![upsert(&id, fields)])
                .await
                .unwrap();
        }

        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;

        for (name, _) in &planted {
            let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
            let id = tick_node_id(&record.tenant, name, clock.now_ms() - EVERY_MS / 4);
            let tick = decode_node(&core, &id).expect("the window is recorded");
            assert_eq!(tick["outcome"], REFUSED, "{name}: {tick}");
            assert_eq!(tick["reason"], "SCHEDULE_NO_ORIGINATOR", "{name}: {tick}");
            assert_eq!(tick["job_id"], "", "{name}: {tick}");
        }
        let fired = ticks(&state, &clock, "runs").await.ticks;
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert!(fired[0].work_item_id.is_some(), "{fired:?}");
    }

    #[test]
    fn a_refused_window_records_the_code_and_no_text() {
        assert_eq!(refusal_code("ACCESS_DENIED: row 'x'"), "ACCESS_DENIED");
        assert_eq!(refusal_code("the store of tenant x is busy"), "INTERNAL");
        assert_eq!(refusal_code(""), "INTERNAL");
    }

    // spec: MEDULLA-PLACEMENT-R751.755
    /// The job of a window is stored before its tick row. A stop between the two makes no second
    /// job: the window is submitted again under the same identity and answers the first job.
    #[tokio::test]
    async fn a_window_whose_tick_row_was_lost_gets_its_first_job() {
        let (state, clock) = Box::pin(ticked_state()).await;
        create(&state, &clock, "runs", "association.refresh", None).await;
        let window_ms = clock.now_ms();
        let core = state.read().await.registry.get(GRAPH).unwrap().core.clone();
        let own = core.nodes_by_property("type", "Schedule").unwrap();
        let node = decode_node(&core, &own[0]).unwrap();
        let body = node["schedule_body"].as_str().unwrap();
        let record = super::super::schedules::read_body(body).unwrap();
        let store = outbox_job_store(&state).await.expect("the job store");

        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        let first = with_engine_clock_offset(
            engine_offset(&clock),
            submit_scheduled_job(&state, GRAPH, &record, window_ms),
        )
        .await
        .unwrap();
        assert!(ticks(&state, &clock, "runs").await.ticks.is_empty());

        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let fired = ticks(&state, &clock, "runs").await.ticks;
        assert_eq!(fired.len(), 1, "{fired:?}");
        assert_eq!(fired[0].work_item_id.as_ref(), Some(&first));
        assert_eq!(store.list_ids().unwrap().len(), 1);

        // The queued kinds: one task for one window.
        let queued = ScheduleRecord {
            name: "asks".to_string(),
            task_kind: medulla_jobs::schedule::AGENT_RUN_TASK_KIND.to_string(),
            ..record
        };
        let mut tasks = Vec::new();
        for _ in 0..2 {
            tasks.push(
                submit_scheduled_job(&state, GRAPH, &queued, window_ms)
                    .await
                    .unwrap(),
            );
        }
        assert_eq!(tasks[0], tasks[1]);
        let queue = medulla_jobs::schedule::AGENT_RUN_QUEUE;
        assert_eq!(store.task_queue_load(TENANT, queue).unwrap().queued, 1);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R082.8
    /// A scheduled job that failed is not started again: the schedule fires at its next window.
    #[tokio::test]
    async fn a_failed_run_is_not_fired_again_before_the_next_window() {
        let (state, clock) = Box::pin(ticked_state()).await;
        create(&state, &clock, "runs", "association.refresh", None).await;
        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let fired = ticks(&state, &clock, "runs").await.ticks;
        let job_id = fired[0].work_item_id.clone().expect("a fired job");

        let store = outbox_job_store(&state).await.expect("the job store");
        let capabilities = store
            .get(&job_id)
            .unwrap()
            .policy
            .placement
            .required_capabilities;
        let now = i64::try_from(clock.now_ms()).unwrap();
        let quota = medulla_jobs::store::TenantJobQuota::default();
        let claim = store
            .claim_job(&job_id, "worker", &capabilities, now, 60_000, quota)
            .unwrap()
            .expect("the job is claimed");
        let code = medulla_h_jobs_executor_quality::jobs::executor_claim::PUBLICATION_CONFLICT;
        store
            .fail_terminal_fenced(&job_id, "worker", claim.lease.epoch, code, now)
            .unwrap();

        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        assert_eq!(ticks(&state, &clock, "runs").await.ticks.len(), 1);
        clock.advance_ms(EVERY_MS);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let fired = ticks(&state, &clock, "runs").await.ticks;
        assert_eq!(fired.len(), 2, "{fired:?}");
        assert_ne!(fired[1].work_item_id.as_ref(), Some(&job_id));
    }

    #[tokio::test]
    // spec: MEDULLA-PLACEMENT-R751.759
    // spec: MEDULLA-IDENTITY-R761.1.3
    async fn an_owned_schedule_runs_pauses_skips_and_reports_on_an_injected_clock() {
        let (state, clock) = Box::pin(ticked_state()).await;
        let window0 = clock.now_ms();
        create(&state, &clock, "runs", "association.refresh", None).await;
        create(
            &state,
            &clock,
            "budget",
            "association.refresh",
            Some((1, 1_000_000, PERIOD_S)),
        )
        .await;
        // The remote kind needs a worker capability no worker holds: its run stays active.
        create(&state, &clock, "remote", "association.remote", None).await;

        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();

        // Window 0: every schedule fires and links the work item it submitted.
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        for name in ["runs", "budget", "remote"] {
            let list = ticks(&state, &clock, name).await;
            assert_eq!(list.ticks.len(), 1, "{name}: {:?}", list.ticks);
            assert_eq!(list.ticks[0].outcome, "fired", "{name}");
            assert_eq!(list.ticks[0].window_start_ms, window0, "{name}");
            assert!(
                list.ticks[0].work_item_id.is_some(),
                "{name} links its work item"
            );
            assert_eq!(list.ticks[0].reason, "", "{name}");
        }
        // The fired job records the schedule's creator, a resolvable agent, as its originator,
        // never the owner's persistence id (MEDULLA-IDENTITY-R761.1.3); the owner's own cancel
        // below succeeds because the owner scope is derived from that same originator. The
        // served record never carries the authority (MEDULLA-PLACEMENT-R790.1), so the
        // durable job is read from the store.
        let fired = ticks(&state, &clock, "runs").await.ticks[0]
            .work_item_id
            .clone()
            .expect("the fired tick links its job");
        let store = outbox_job_store(&state)
            .await
            .expect("the process job store resolves");
        let durable = store.get(&fired).expect("the fired job is stored");
        let authority = durable
            .policy
            .authority
            .as_ref()
            .expect("the fired job records its originator's authority");
        assert_eq!(authority.originator, ISSUER);

        // Window 1: a run that finished charged the budget, so the budget schedule skips; the
        // remote run is still active, so it skips for overlap; the finished run fires again.
        finish_last_run(&state, &clock, "runs").await;
        finish_last_run(&state, &clock, "budget").await;
        clock.advance_ms(EVERY_MS);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let runs = ticks(&state, &clock, "runs").await;
        assert_eq!(runs.ticks.len(), 2, "{:?}", runs.ticks);
        assert_eq!(runs.ticks[1].outcome, "fired");
        let budget = ticks(&state, &clock, "budget").await;
        assert_eq!(budget.ticks[1].outcome, "skipped", "{:?}", budget.ticks);
        assert_eq!(budget.ticks[1].reason, "budget_exhausted");
        assert!(budget.ticks[1].work_item_id.is_none());
        assert!(budget.ticks[1].used_run_s >= 1);
        let remote = ticks(&state, &clock, "remote").await;
        assert_eq!(remote.ticks[1].outcome, "skipped", "{:?}", remote.ticks);
        assert_eq!(remote.ticks[1].reason, "overlap");
        assert!(remote.ticks[1].work_item_id.is_none());

        // Pause: the window that comes due while paused is skipped and nothing fires late.
        let paused = job_op(
            &state,
            &clock,
            JobOp::SchedulePause {
                graph: GRAPH.into(),
                name: "runs".into(),
            },
        )
        .await;
        assert!(paused.error.is_none(), "{:?}", paused.error);
        let paused_at_ms = clock.now_ms();
        finish_last_run(&state, &clock, "runs").await;
        clock.advance_ms(EVERY_MS);
        wake(&state, &mut cache, &mut last_ms, &clock).await;
        let runs = ticks(&state, &clock, "runs").await;
        let skipped = runs.ticks.last().expect("a paused tick");
        assert_eq!(skipped.outcome, "skipped", "{:?}", runs.ticks);
        assert_eq!(skipped.reason, "paused");
        assert!(skipped.window_start_ms >= paused_at_ms);
        assert!(skipped.work_item_id.is_none());

        // Resume: the schedule fires again from its next window, without backfill.
        let resumed = job_op(
            &state,
            &clock,
            JobOp::ScheduleResume {
                graph: GRAPH.into(),
                name: "runs".into(),
                seen: None,
            },
        )
        .await;
        assert!(resumed.error.is_none(), "{:?}", resumed.error);
        let resumed_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS);
        wake(&state, &mut cache, &mut last_ms, &clock).await;

        // The served history reports every outcome in time order with the budget used.
        let history = ticks(&state, &clock, "runs").await;
        assert_eq!(history.schedule, "runs");
        let windows: Vec<u64> = history
            .ticks
            .iter()
            .map(|tick| tick.window_start_ms)
            .collect();
        assert!(
            windows.windows(2).all(|pair| pair[0] < pair[1]),
            "{windows:?}"
        );
        let latest = history.ticks.last().expect("a tick after resume");
        assert_eq!(latest.outcome, "fired", "{:?}", history.ticks);
        assert!(latest.window_start_ms >= resumed_ms);
        assert!(latest.work_item_id.is_some());
        assert!(history.ticks.iter().any(|tick| tick.outcome == "skipped"));
        assert_eq!(
            windows.len(),
            4,
            "one tick per window, none backfilled: {windows:?}"
        );
    }

    // spec: MEDULLA-PLACEMENT-R751.764
    #[tokio::test]
    async fn the_calendar_lists_enabled_windows_and_recorded_ticks_for_a_bounded_range() {
        use medulla_protocol_types_result_contract::result_contract::coordination::ScheduleCalendar;

        let dir = tempfile::tempdir().unwrap();
        let mut server = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ISSUER),
        );
        server.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let backend =
            RedbBackend::open(dir.path().join("graphs").to_string_lossy().into_owned(), 64)
                .unwrap();
        server.persistence = Some(Arc::new(backend));
        std::mem::forget(dir);
        let state = Arc::new(RwLock::new(server));
        let clock = ManualClock::new(authoritative_now_ms() / EVERY_MS * EVERY_MS);
        let window0 = clock.now_ms();
        let created = call(
            &state,
            &clock,
            Method::CreateGraph {
                graph_name: GRAPH.into(),
                graph_type: GraphType::Global,
            },
        )
        .await;
        assert!(created.error.is_none(), "{:?}", created.error);
        create(&state, &clock, "runs", "association.refresh", None).await;
        let mut cache = ScheduleCache::default();
        let mut last_ms = clock.now_ms();
        clock.advance_ms(EVERY_MS / 4);
        wake(&state, &mut cache, &mut last_ms, &clock).await;

        let calendar = |from_ms: u64, to_ms: u64| {
            job_op(
                &state,
                &clock,
                JobOp::ScheduleCalendar {
                    graph: GRAPH.into(),
                    from_ms,
                    to_ms,
                },
            )
        };
        let read: ScheduleCalendar = body(calendar(window0, window0 + 3 * EVERY_MS).await);
        assert_eq!(
            read.entries
                .iter()
                .map(|entry| entry.at_ms)
                .collect::<Vec<_>>(),
            [window0, window0 + EVERY_MS, window0 + 2 * EVERY_MS]
        );
        assert!(read
            .entries
            .iter()
            .all(|entry| entry.schedule_id == "runs" && !entry.agent_id.is_empty()));
        assert_eq!(read.logs.len(), 1, "{:?}", read.logs);
        assert_eq!(read.logs[0].at_ms, window0);
        assert_eq!(read.logs[0].outcome, "fired");

        // An empty range and a range over 31 days are refused.
        for (from_ms, to_ms) in [(window0, window0), (window0, window0 + 32 * 86_400_000)] {
            let refused = calendar(from_ms, to_ms).await;
            assert!(
                refused
                    .error
                    .as_deref()
                    .is_some_and(|error| error.contains("INVALID_ARGUMENT")),
                "{:?}",
                refused.error
            );
        }

        // A paused schedule has no windows ahead; its recorded tick stays in the logs.
        let paused = job_op(
            &state,
            &clock,
            JobOp::SchedulePause {
                graph: GRAPH.into(),
                name: "runs".into(),
            },
        )
        .await;
        assert!(paused.error.is_none(), "{:?}", paused.error);
        let read: ScheduleCalendar = body(calendar(window0, window0 + 3 * EVERY_MS).await);
        assert!(read.entries.is_empty());
        assert_eq!(read.logs.len(), 1);
    }
}
