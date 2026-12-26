//! The downtime scheduler tick (MEDULLA-DURABLE-KERNEL-R101.3).
//!
//! `server_startup::downtime_tick` calls [`run_tick`] every `downtime.tick_secs`
//! seconds. One tick finds the `dw:JobType` instances of the commons graph by their
//! label and reads them, with the nodes they point to, by a SPARQL `SELECT`. A graph
//! without one costs a tick a single lookup. The tick evaluates each precondition with
//! `medulla_rdf::sparql::execute` (a precondition holds when it answers
//! `QueryOutcome::Boolean(true)`). Only that reads the whole graph, so it happens in an
//! open window only, and a precondition that did not hold is asked again after
//! [`LEASE_TTL_MS`]. The tick asks
//! `medulla_jobs::downtime::select_for_window` which types fit the open window,
//! takes one `BackgroundIngestion` capacity lease per chosen type through
//! `AcquireCapacity`, and only then submits the type's job through the jobs seam.
//! A type whose lease is not granted submits nothing. The decision is written to the
//! commons graph as `dw:Selection` facts (R101.5) that the served `DowntimeSelections`
//! method pages.
//!
//! The capacity cells `downtime:cpu` and `downtime:memory` are the operator's to
//! provision; a tick against an unprovisioned or full cell leases nothing and so
//! submits nothing.

use std::cell::{OnceCell, RefCell};
use std::collections::{BTreeMap, BTreeSet};
use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};

use medulla_graph_core::graph::GraphView;
use medulla_jobs::downtime::{
    select_for_window, DowntimeJobType, DowntimeTypeRefusal, DowntimeWindow, ForegroundActivity,
    PreconditionEval, WindowContext, WindowKind,
};
use medulla_jobs::ResourceBudget;
use medulla_mutation_types::capacity_lease::{CapacityResourceClass, LeasePriority};
use medulla_protocol_types::protocol::Method;
use medulla_rdf::sparql::{Binding, Dataset, Projection, QueryOutcome};
use medulla_server_api::downtime::{ForegroundActivity as ServedActivity, FOREGROUND_ACTIVITY};
use medulla_server_api::state::ServerState;
use medulla_server_ops::api::ingest::DowntimeJobRequest;
use medulla_work_types_orchestration::downtime::{
    selection_vocab, DowntimeSelected, DowntimeSelectionRecord, DowntimeSkipReason, DowntimeSkipped,
};
use medulla_work_types_orchestration::native_control::{
    CapacityAcquireRequest, CapacityAcquireResult, CapacityDecision, CapacityDemand,
    NativeControlSchemaVersion,
};
use tokio::sync::RwLock;

/// The graph that holds the `dw:JobType` instances.
const COMMONS: &str = "__commons__";
/// The downtime vocabulary namespace; also the projection base, so node types and
/// property names read as `dw:` terms.
const DW: &str = "https://knuckles-team.github.io/ontology/downtime-work#";
/// The local name of the class of a job type.
const JOB_TYPE: &str = "JobType";
/// The capacity cell of the CPU budget, in milliseconds.
pub const CPU_CELL: &str = "downtime:cpu";
/// The capacity cell of the memory budget, in bytes.
pub const MEMORY_CELL: &str = "downtime:memory";
/// How long one background lease lasts, in milliseconds. A type holding an
/// unexpired lease is not selected again.
pub const LEASE_TTL_MS: u64 = 60_000;

const TYPES_QUERY: &str = "PREFIX dw: <https://knuckles-team.github.io/ontology/downtime-work#> \
SELECT ?t ?intent ?priority ?kind ?cpu ?mem ?start ?end WHERE { \
?t a dw:JobType ; dw:intent ?intent ; dw:priority ?priority ; dw:windowKind ?kind . \
OPTIONAL { ?t dw:hasBudget ?b . ?b dw:cpuMs ?cpu ; dw:memoryBytes ?mem } \
OPTIONAL { ?t dw:windowStartMs ?start } OPTIONAL { ?t dw:windowEndMs ?end } }";

const PRECONDITIONS_QUERY: &str =
    "PREFIX dw: <https://knuckles-team.github.io/ontology/downtime-work#> \
SELECT ?t ?query WHERE { ?t dw:hasPrecondition ?p . ?p dw:query ?query }";

/// What the tick remembers between runs: when each type last ran and until when
/// its lease holds. A restart forgets both; the job idempotency key keeps a
/// repeated selection inside one lease period from submitting twice.
#[derive(Debug, Default)]
pub struct TickMemory {
    last_run: BTreeMap<String, i64>,
    leased_until: BTreeMap<String, i64>,
    /// Until when a precondition that did not hold is taken as still not holding.
    refused_until: BTreeMap<String, i64>,
    intents_registered: bool,
}

static MEMORY: Mutex<Option<TickMemory>> = Mutex::new(None);

/// A boxed future, so the effects stay object-safe.
pub type EffectFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// The side effects of one tick: the capacity lease and the job submission.
pub trait TickEffects: Send + Sync {
    /// Take one background lease for `request`; `Ok(true)` when it was granted.
    fn lease<'a>(
        &'a self,
        request: CapacityAcquireRequest,
    ) -> EffectFuture<'a, Result<bool, String>>;
    /// Submit the job of one selected type and answer its job id.
    fn submit<'a>(
        &'a self,
        request: DowntimeJobRequest,
    ) -> EffectFuture<'a, Result<String, String>>;
}

/// The knob values one tick plans with.
#[derive(Clone, Copy, Debug)]
pub struct TickKnobs {
    /// Foreground request rate at or under which an idle window may open.
    pub idle_max_rps: u32,
    /// Seconds the foreground rate must stay quiet before an idle window opens.
    pub idle_quiet_secs: u32,
    /// Share of one core, in permille, a downtime window may spend per second.
    pub window_cpu_permille: u32,
    /// Memory, in bytes, a downtime window may hold.
    pub window_memory_bytes: u64,
    /// Seconds between downtime scheduler ticks.
    pub tick_secs: u64,
}

impl TickKnobs {
    /// The knob values installed at startup.
    pub fn installed() -> Self {
        let knobs = medulla_server_request_context::knob_config::knobs();
        Self {
            idle_max_rps: knobs.downtime_idle_max_rps,
            idle_quiet_secs: knobs.downtime_idle_quiet_secs,
            window_cpu_permille: knobs.downtime_window_cpu_permille,
            window_memory_bytes: knobs.downtime_window_memory_bytes,
            tick_secs: knobs.downtime_tick_secs,
        }
    }
}

/// The types one tick chose, before any lease.
#[derive(Debug, Default, PartialEq)]
pub struct TickPlan {
    /// The job types chosen to run in this window.
    pub selected: Vec<DowntimeJobType>,
    /// The job types skipped because a precondition did not hold.
    pub skipped_precondition: Vec<String>,
    /// The job types skipped because the window's budget ran out.
    pub skipped_budget: Vec<String>,
    /// The job types refused because they declare no budget (R101.4); no lease, capacity
    /// read or submission happens for them.
    pub budget_required: Vec<String>,
}

type Row = std::collections::HashMap<String, Binding>;

fn cell(row: &Row, name: &str) -> Option<String> {
    row.get(name).and_then(Binding::str_value)
}

fn number<T: std::str::FromStr>(row: &Row, name: &str) -> Option<T> {
    cell(row, name)?.trim().parse().ok()
}

/// Build the job types from the two `SELECT` result tables. A row that misses a
/// required column, or names a window kind other than `idle` or `declared`, is
/// not a job type and is left out. A type with no budget is kept with `None` budget values.
pub fn types_from_rows(type_rows: &[Row], precondition_rows: &[Row]) -> Vec<DowntimeJobType> {
    let mut preconditions: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for row in precondition_rows {
        if let (Some(iri), Some(query)) = (cell(row, "t"), cell(row, "query")) {
            preconditions.entry(iri).or_default().push(query);
        }
    }
    let mut seen = BTreeSet::new();
    let mut types = Vec::new();
    for row in type_rows {
        let Some(iri) = cell(row, "t") else { continue };
        let window = match cell(row, "kind").as_deref() {
            Some("idle") => WindowKind::Idle,
            Some("declared") => WindowKind::Declared,
            _ => continue,
        };
        let (Some(intent), Some(priority)) = (cell(row, "intent"), number::<u16>(row, "priority"))
        else {
            continue;
        };
        if !seen.insert(iri.clone()) {
            continue;
        }
        let mut found = preconditions.remove(&iri).unwrap_or_default();
        found.sort();
        types.push(DowntimeJobType {
            iri,
            intent,
            priority,
            // An absent budget stays `None`: `validate` refuses the type with `BudgetRequired`.
            budget: ResourceBudget {
                cpu_ms: number::<u64>(row, "cpu"),
                memory_bytes: number::<u64>(row, "mem"),
                ..ResourceBudget::default()
            },
            preconditions: found,
            window,
        });
    }
    types
}

/// Split `parsed` into the types that pass `DowntimeJobType::validate` and the IRIs of the
/// types refused for lack of a budget. Any other refusal is logged and the type is left out.
pub fn split_refused(
    parsed: &[DowntimeJobType],
    is_registered: &dyn Fn(&str) -> bool,
) -> (Vec<DowntimeJobType>, Vec<String>) {
    let mut types = Vec::new();
    let mut budget_required = Vec::new();
    for job_type in parsed {
        match job_type.validate(is_registered) {
            Ok(()) => types.push(job_type.clone()),
            Err(DowntimeTypeRefusal::BudgetRequired) => budget_required.push(job_type.iri.clone()),
            Err(refusal) => {
                tracing::warn!(iri = %job_type.iri, %refusal, "downtime job type refused");
            }
        }
    }
    (types, budget_required)
}

/// The declared window of one type: its own start and end, or `None` when it
/// names no complete window.
fn declared_windows(type_rows: &[Row]) -> BTreeMap<String, DowntimeWindow> {
    let mut windows = BTreeMap::new();
    for row in type_rows {
        if let (Some(iri), Some(start_ms), Some(end_ms)) = (
            cell(row, "t"),
            number::<i64>(row, "start"),
            number::<i64>(row, "end"),
        ) {
            windows.insert(
                iri,
                DowntimeWindow {
                    kind: WindowKind::Declared,
                    start_ms,
                    end_ms,
                },
            );
        }
    }
    windows
}

/// Asks the preconditions of the whole commons graph, which is copied for the first one asked.
struct GraphEval<'a> {
    core: &'a medulla_graph_core::graph::GraphCore,
    projection: &'a Projection,
    /// The refusals of earlier ticks that still stand.
    refused: &'a BTreeMap<String, i64>,
    now_ms: i64,
    view: OnceCell<GraphView>,
    newly_refused: RefCell<BTreeSet<String>>,
}

impl PreconditionEval for GraphEval<'_> {
    fn holds(&self, precondition: &str) -> bool {
        if self
            .refused
            .get(precondition)
            .is_some_and(|until| *until > self.now_ms)
        {
            return false;
        }
        let view = self.view.get_or_init(|| self.core.analysis_snapshot());
        let dataset = Dataset::new(view, Vec::new());
        let holds = matches!(
            medulla_rdf::sparql::execute(&dataset, precondition, self.projection, None),
            Ok(QueryOutcome::Boolean(true))
        );
        if !holds {
            self.newly_refused
                .borrow_mut()
                .insert(precondition.to_string());
        }
        holds
    }
}

/// Choose the types to run now: the idle window over every `idle` type, and each
/// distinct declared window over the `declared` types that name it. The leased
/// types are those whose lease has not yet lapsed. `served` is the request activity that
/// closes the idle window.
pub fn plan_tick(
    served: &ServedActivity,
    types: &[DowntimeJobType],
    declared: &BTreeMap<String, DowntimeWindow>,
    memory: &TickMemory,
    eval: &dyn PreconditionEval,
    knobs: TickKnobs,
    now_ms: i64,
) -> TickPlan {
    let reading = served.reading(now_ms.max(0) as u64);
    let held: BTreeSet<String> = memory
        .leased_until
        .iter()
        .filter(|(_, until)| **until > now_ms)
        .map(|(iri, _)| iri.clone())
        .collect();
    let context = WindowContext {
        now_ms,
        activity: ForegroundActivity {
            queue_empty: true,
            peak_rps: reading.peak_rps,
            quiet_secs: reading.quiet_secs,
        },
        budget: ResourceBudget {
            cpu_ms: Some(u64::from(knobs.window_cpu_permille).saturating_mul(knobs.tick_secs)),
            memory_bytes: Some(knobs.window_memory_bytes),
            ..ResourceBudget::default()
        },
        held: held.clone(),
        leased: held,
        idle_max_rps: knobs.idle_max_rps,
        idle_quiet_secs: knobs.idle_quiet_secs,
    };
    let mut groups: Vec<(DowntimeWindow, Vec<DowntimeJobType>)> = vec![(
        DowntimeWindow {
            kind: WindowKind::Idle,
            start_ms: 0,
            end_ms: 0,
        },
        types
            .iter()
            .filter(|t| t.window == WindowKind::Idle)
            .cloned()
            .collect(),
    )];
    let mut by_window: BTreeMap<(i64, i64), Vec<DowntimeJobType>> = BTreeMap::new();
    for job_type in types.iter().filter(|t| t.window == WindowKind::Declared) {
        if let Some(window) = declared.get(&job_type.iri) {
            by_window
                .entry((window.start_ms, window.end_ms))
                .or_default()
                .push(job_type.clone());
        }
    }
    for ((start_ms, end_ms), members) in by_window {
        groups.push((
            DowntimeWindow {
                kind: WindowKind::Declared,
                start_ms,
                end_ms,
            },
            members,
        ));
    }
    let mut plan = TickPlan::default();
    for (window, members) in &groups {
        let selection = select_for_window(members, window, &memory.last_run, eval, &context);
        for iri in &selection.selected {
            if let Some(job_type) = members.iter().find(|t| &t.iri == iri) {
                plan.selected.push(job_type.clone());
            }
        }
        plan.skipped_precondition
            .extend(selection.skipped_precondition);
        plan.skipped_budget.extend(selection.skipped_budget);
    }
    plan
}

/// The lease request of one selected type: CPU and memory from its budget, at
/// `BackgroundIngestion` priority.
pub fn lease_request(job_type: &DowntimeJobType, now_ms: i64) -> CapacityAcquireRequest {
    let key = idempotency_key(&job_type.iri, now_ms);
    CapacityAcquireRequest {
        schema_version: NativeControlSchemaVersion::V1,
        tenant_ref: medulla_server_request_identity::raft_authority::RaftMutationContext::internal_tenant_scope(),
        work_item_id: job_type.iri.clone(),
        owner_digest:
            medulla_server_request_identity::raft_authority::RaftMutationContext::internal_principal_fingerprint(),
        idempotency_key: key,
        priority: LeasePriority::BackgroundIngestion,
        demands: vec![
            CapacityDemand {
                cell_id: CPU_CELL.to_string(),
                resource_class: CapacityResourceClass::Cpu,
                amount: job_type.budget.cpu_ms.unwrap_or(0),
            },
            CapacityDemand {
                cell_id: MEMORY_CELL.to_string(),
                resource_class: CapacityResourceClass::Memory,
                amount: job_type.budget.memory_bytes.unwrap_or(0),
            },
        ],
        lease_id: None,
        ttl_ms: LEASE_TTL_MS,
        now_ms: now_ms.max(0) as u64,
        cost_budget_micros: None,
        token_budget: None,
        queue_ttl_ms: None,
    }
}

/// Names one selection of one type inside one lease period.
fn idempotency_key(iri: &str, now_ms: i64) -> String {
    format!("{iri}:{}", now_ms.max(0) / LEASE_TTL_MS as i64)
}

/// The id of the `dw:Selection` node of the tick at `at_ms`: ascending id order is newest first.
pub fn selection_id(at_ms: i64) -> String {
    format!("dw:selection/{:020}", i64::MAX - at_ms.max(0))
}

/// Lease and submit every selected type, in run order, and answer the decision: the plan's
/// precondition and budget skips, then the lease skips of this call.
pub async fn apply_plan(
    effects: &dyn TickEffects,
    memory: &mut TickMemory,
    plan: TickPlan,
    now_ms: i64,
) -> DowntimeSelectionRecord {
    let skip = |iri: String, reason| DowntimeSkipped { iri, reason };
    let budget_required = plan.budget_required;
    let mut decision = DowntimeSelectionRecord {
        selection_id: selection_id(now_ms),
        at_ms: now_ms,
        chosen: Vec::new(),
        skipped: plan
            .skipped_precondition
            .into_iter()
            .map(|iri| skip(iri, DowntimeSkipReason::PreconditionFalse))
            .chain(
                plan.skipped_budget
                    .into_iter()
                    .map(|iri| skip(iri, DowntimeSkipReason::BudgetDoesNotFit)),
            )
            .collect(),
    };
    for job_type in plan.selected {
        let granted = effects.lease(lease_request(&job_type, now_ms)).await;
        if !matches!(granted, Ok(true)) {
            decision
                .skipped
                .push(skip(job_type.iri, DowntimeSkipReason::LeaseNotGranted));
            continue;
        }
        let request = DowntimeJobRequest {
            iri: job_type.iri.clone(),
            intent: job_type.intent.clone(),
            priority: job_type.priority,
            cpu_ms: job_type.budget.cpu_ms.unwrap_or(0),
            memory_bytes: job_type.budget.memory_bytes.unwrap_or(0),
            idempotency_key: idempotency_key(&job_type.iri, now_ms),
        };
        memory
            .leased_until
            .insert(job_type.iri.clone(), now_ms + LEASE_TTL_MS as i64);
        match effects.submit(request).await {
            Ok(job_id) => {
                memory.last_run.insert(job_type.iri.clone(), now_ms);
                decision.chosen.push(DowntimeSelected {
                    iri: job_type.iri,
                    intent: job_type.intent,
                    job_id,
                    job: None,
                });
            }
            Err(error) => {
                tracing::warn!(iri = %job_type.iri, %error, "downtime job was not submitted");
            }
        }
    }
    decision.skipped.extend(
        budget_required
            .into_iter()
            .map(|iri| skip(iri, DowntimeSkipReason::BudgetRequired)),
    );
    decision
}

/// How many selections the commons graph keeps.
pub const SELECTIONS_KEPT: usize = 1_000;
/// How many existing selections one tick reads to find the ones to prune: the kept count less
/// the new one, plus room to catch up when more than the cap exist.
const PRUNE_READ: usize = 1_063;

fn encode(value: serde_json::Value) -> Vec<u8> {
    rmp_serde::to_vec_named(&value).unwrap_or_default()
}

/// The two writes of one entry: its node and the edge from the selection to it.
fn entry_methods(
    selection_id: &str,
    index: usize,
    iri: &str,
    catalog: &BTreeMap<String, DowntimeJobType>,
    mut properties: serde_json::Map<String, serde_json::Value>,
    edge: &str,
) -> [Method; 2] {
    let (priority, cpu_ms, memory_bytes) = catalog
        .get(iri)
        .map(|t| {
            (
                u64::from(t.priority),
                t.budget.cpu_ms.unwrap_or(0),
                t.budget.memory_bytes.unwrap_or(0),
            )
        })
        .unwrap_or((0, 0, 0));
    properties.insert("type".into(), selection_vocab::SELECTION_ENTRY.into());
    properties.insert(selection_vocab::JOB_TYPE.into(), iri.into());
    properties.insert(selection_vocab::PRIORITY.into(), priority.into());
    properties.insert(selection_vocab::CPU_MS.into(), cpu_ms.into());
    properties.insert(selection_vocab::MEMORY_BYTES.into(), memory_bytes.into());
    let node_id = format!("{selection_id}/{index}");
    [
        Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: encode(serde_json::Value::Object(properties)),
        },
        Method::AddEdge {
            source_id: selection_id.to_string(),
            target_id: node_id,
            properties_msgpack: encode(serde_json::json!({ "type": edge })),
        },
    ]
}

/// The batch that records `record` and prunes the selections beyond the newest
/// `SELECTIONS_KEPT`. `existing` is the commons graph's `dw:Selection` page, newest first.
pub fn selection_methods(
    record: &DowntimeSelectionRecord,
    catalog: &BTreeMap<String, DowntimeJobType>,
    existing: &[(String, Vec<u8>)],
) -> Vec<Method> {
    let count = record.chosen.len() + record.skipped.len();
    let mut selection = serde_json::Map::new();
    selection.insert("type".into(), selection_vocab::SELECTION.into());
    selection.insert(selection_vocab::AT_MS.into(), record.at_ms.into());
    selection.insert(selection_vocab::ENTRY_COUNT.into(), count.into());
    let mut methods = vec![Method::AddNode {
        node_id: record.selection_id.clone(),
        properties_msgpack: encode(serde_json::Value::Object(selection)),
    }];
    let mut index = 0;
    for chosen in &record.chosen {
        let mut properties = serde_json::Map::new();
        properties.insert(selection_vocab::OUTCOME.into(), "chosen".into());
        properties.insert(selection_vocab::JOB_ID.into(), chosen.job_id.clone().into());
        properties.insert(selection_vocab::INTENT.into(), chosen.intent.clone().into());
        methods.extend(entry_methods(
            &record.selection_id,
            index,
            &chosen.iri,
            catalog,
            properties,
            selection_vocab::CHOSEN,
        ));
        index += 1;
    }
    for skipped in &record.skipped {
        let mut properties = serde_json::Map::new();
        properties.insert(selection_vocab::OUTCOME.into(), "skipped".into());
        properties.insert(
            selection_vocab::SKIP_REASON.into(),
            skipped.reason.as_str().into(),
        );
        methods.extend(entry_methods(
            &record.selection_id,
            index,
            &skipped.iri,
            catalog,
            properties,
            selection_vocab::SKIPPED,
        ));
        index += 1;
    }
    for (id, bytes) in existing.iter().skip(SELECTIONS_KEPT - 1) {
        let entries = rmp_serde::from_slice::<serde_json::Value>(bytes)
            .ok()
            .and_then(|props| props[selection_vocab::ENTRY_COUNT].as_u64())
            .unwrap_or(0);
        for entry in 0..entries {
            methods.push(Method::RemoveNode {
                node_id: format!("{id}/{entry}"),
            });
        }
        methods.push(Method::RemoveNode {
            node_id: id.clone(),
        });
    }
    methods
}

/// Write one tick's record to the commons graph in one internal commit. A tick that chose
/// and skipped nothing writes nothing.
async fn record_selection(
    core: &Arc<medulla_graph_core::graph::GraphCore>,
    backend: &Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
    record: &DowntimeSelectionRecord,
    catalog: &BTreeMap<String, DowntimeJobType>,
) -> Result<(), String> {
    if record.chosen.is_empty() && record.skipped.is_empty() {
        return Ok(());
    }
    let existing = core.get_nodes_by_label_page(selection_vocab::SELECTION, None, PRUNE_READ);
    let methods = selection_methods(record, catalog, &existing);
    let batch_id = medulla_server_batch_compile::batch_compile::digest::opaque_coordinator_key(
        "downtime-selection",
        COMMONS,
        &record.at_ms.to_string(),
    );
    let principal =
        medulla_server_request_identity::raft_authority::RaftMutationContext::internal_principal_fingerprint();
    medulla_server_mutation::mutation_batch::commit_internal_graph_methods(
        medulla_server_mutation::mutation_batch::InternalGraphCommitRequest::new(
            Some(backend),
            core,
            medulla_server_mutation::mutation_batch::CommitOrigin {
                request_id: 0,
                principal: Some(&principal),
            },
            medulla_server_mutation::mutation_batch::CommitScope {
                tenant: medulla_mutation_types::mutation_scope::RESERVED_SYSTEM_TENANT,
                graph: COMMONS,
            },
            &batch_id,
            methods,
            &medulla_protocol_contracts::support_04::ResultPayload::Bool(true),
        ),
    )
    .await
    .map(|_| ())
}

/// The effects of a served engine: the capacity ledger of the persistence
/// backend and the jobs seam.
struct StateEffects {
    state: Arc<RwLock<ServerState>>,
    persist_dir: Option<String>,
    backend: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>,
}

impl TickEffects for StateEffects {
    fn lease<'a>(
        &'a self,
        request: CapacityAcquireRequest,
    ) -> EffectFuture<'a, Result<bool, String>> {
        Box::pin(async move {
            // The commit admits a maintenance batch in the commons scope: it runs under that
            // graph's lane and publishes at the version it made authoritative. The commit
            // runs as its own task, so the bound below can refuse this lease with a typed
            // retryable error without cancelling a commit that is already in flight: a
            // commit that lands after the bound still holds the lane until it has published
            // its version, so no other writer reads the scope between the commit and its
            // publication. A retry carries the same idempotency key and replays the lease.
            let bound = std::time::Duration::from_secs(10);
            let retry = || {
                format!(
                    "{}: the capacity ledger did not answer within {}s; retry the lease",
                    medulla_method_contract::contract::EngineErrorCode::EngineUnavailable.as_str(),
                    bound.as_secs()
                )
            };
            let state = Arc::clone(&self.state);
            let backend = Arc::clone(&self.backend);
            let commit = tokio::spawn(medulla_server_api::request_scope::task(async move {
                medulla_server_batch_compile::batch_compile::compile::commit_capacity_lease_published(
                    &state,
                    &backend,
                    COMMONS,
                    Method::AcquireCapacity { request },
                )
                .await
            }));
            let receipt = tokio::time::timeout(bound, commit)
                .await
                .map_err(|_| retry())?
                .map_err(|error| {
                    format!("INTERNAL: the capacity lease commit stopped: {error}")
                })??;
            let result: CapacityAcquireResult = rmp_serde::from_slice(&receipt)
                .map_err(|error| format!("capacity receipt is unreadable: {error}"))?;
            Ok(matches!(
                result.decision,
                CapacityDecision::Accepted | CapacityDecision::Replayed
            ))
        })
    }

    fn submit<'a>(
        &'a self,
        request: DowntimeJobRequest,
    ) -> EffectFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let jobs = medulla_server_ops::api::ingest::jobs_seam(&self.state)
                .await
                .ok_or_else(|| "INTERNAL: jobs surface unavailable".to_string())?;
            // The worker pool starts on the first job request otherwise, so a quiet engine
            // would hold the job Submitted for ever.
            medulla_handler_jobs::jobs::ensure_colocated_workers(&self.state).await?;
            jobs.submit_downtime_job(&self.persist_dir, &request)
        })
    }
}

/// The job types of the graph and the nodes they point to: budgets and preconditions. The
/// types are found by the label index, under the local name or the whole class IRI.
fn job_type_view(core: &medulla_graph_core::graph::GraphCore) -> Option<GraphView> {
    let labels = [JOB_TYPE.to_string(), format!("{DW}{JOB_TYPE}")];
    let mut ids: Vec<String> = labels
        .iter()
        .flat_map(|label| core.get_nodes_by_label(label, 0))
        .map(|(id, _)| id)
        .collect();
    if ids.is_empty() {
        return None;
    }
    let targets: Vec<String> = ids
        .iter()
        .flat_map(|id| core.get_successors(id).unwrap_or_default())
        .collect();
    ids.extend(targets);
    Some(core.get_subgraph(&ids))
}

/// Everything one tick reads from the commons graph, planned synchronously so no
/// graph view is held across an await.
fn plan_from_graph(
    core: &medulla_graph_core::graph::GraphCore,
    memory: &mut TickMemory,
    is_registered: &dyn Fn(&str) -> bool,
    served: &ServedActivity,
    knobs: TickKnobs,
    now_ms: i64,
) -> Result<(TickPlan, BTreeMap<String, DowntimeJobType>), String> {
    let Some(view) = job_type_view(core) else {
        return Ok(Default::default());
    };
    let dataset = Dataset::new(&view, Vec::new());
    let projection = Projection::from_wire(DW, "");
    let table = |query: &str| -> Result<Vec<Row>, String> {
        match medulla_rdf::sparql::execute(&dataset, query, &projection, None)? {
            QueryOutcome::Solutions(result) => Ok(result.solutions),
            _ => Err("a downtime query answered something other than a table".to_string()),
        }
    };
    let type_rows = table(TYPES_QUERY)?;
    let precondition_rows = table(PRECONDITIONS_QUERY)?;
    let parsed = types_from_rows(&type_rows, &precondition_rows);
    let (types, budget_required) = split_refused(&parsed, is_registered);
    let eval = GraphEval {
        core,
        projection: &projection,
        refused: &memory.refused_until,
        now_ms,
        view: OnceCell::new(),
        newly_refused: RefCell::default(),
    };
    let mut plan = plan_tick(
        served,
        &types,
        &declared_windows(&type_rows),
        memory,
        &eval,
        knobs,
        now_ms,
    );
    let newly_refused = eval.newly_refused.into_inner();
    memory.refused_until.retain(|_, until| *until > now_ms);
    memory.refused_until.extend(
        newly_refused
            .into_iter()
            .map(|precondition| (precondition, now_ms + LEASE_TTL_MS as i64)),
    );
    plan.budget_required = budget_required;
    let catalog = parsed
        .into_iter()
        .map(|job_type| (job_type.iri.clone(), job_type))
        .collect();
    Ok((plan, catalog))
}

/// Run one downtime tick; answers how many jobs it submitted.
pub async fn run_tick(state: &Arc<RwLock<ServerState>>, now_ms: i64) -> usize {
    let (core, persist_dir, backend) = {
        let current = state.read().await;
        let Some(entry) = current.registry.get(COMMONS) else {
            return 0;
        };
        (
            entry.core.clone(),
            current.persist_dir.clone(),
            current.persistence.clone(),
        )
    };
    let (Some(backend), Some(jobs)) = (
        backend,
        medulla_server_ops::api::ingest::jobs_seam(state).await,
    ) else {
        return 0;
    };
    let mut memory = MEMORY
        .lock()
        .ok()
        .and_then(|mut slot| slot.take())
        .unwrap_or_default();
    if !memory.intents_registered {
        match jobs.register_downtime_intents(&persist_dir) {
            Ok(()) => memory.intents_registered = true,
            Err(error) => {
                tracing::warn!(%error, "downtime intents were not registered");
                restore(memory);
                return 0;
            }
        }
    }
    let is_registered = |intent: &str| {
        jobs.intent_registered(&persist_dir, intent)
            .unwrap_or(false)
    };
    let planned = plan_from_graph(
        &core,
        &mut memory,
        &is_registered,
        &FOREGROUND_ACTIVITY,
        TickKnobs::installed(),
        now_ms,
    );
    let (plan, catalog) = match planned {
        Ok(planned) => planned,
        Err(error) => {
            tracing::warn!(%error, "downtime tick could not read the job types");
            restore(memory);
            return 0;
        }
    };
    let effects = StateEffects {
        state: state.clone(),
        persist_dir: persist_dir.clone(),
        backend: backend.clone(),
    };
    let decision = apply_plan(&effects, &mut memory, plan, now_ms).await;
    let submitted = decision.chosen.len();
    if let Err(error) = record_selection(&core, &backend, &decision, &catalog).await {
        tracing::warn!(%error, "the downtime selection was not recorded");
    }
    restore(memory);
    submitted
}

fn restore(memory: TickMemory) {
    if let Ok(mut slot) = MEMORY.lock() {
        *slot = Some(memory);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    struct Always(bool);
    impl PreconditionEval for Always {
        fn holds(&self, _precondition: &str) -> bool {
            self.0
        }
    }

    fn row(pairs: &[(&str, &str)]) -> Row {
        pairs
            .iter()
            .map(|(name, value)| (name.to_string(), Binding::string(*value)))
            .collect()
    }

    fn type_row(iri: &str, intent: &str, priority: u16) -> Row {
        let priority = priority.to_string();
        row(&[
            ("t", iri),
            ("intent", intent),
            ("priority", &priority),
            ("kind", "idle"),
            ("cpu", "100"),
            ("mem", "1048576"),
        ])
    }

    fn knobs() -> TickKnobs {
        TickKnobs {
            idle_max_rps: 1,
            idle_quiet_secs: 10,
            window_cpu_permille: 300,
            window_memory_bytes: 1 << 30,
            tick_secs: 1,
        }
    }

    /// Records every effect in order; a lease is granted unless its type is listed.
    struct Recording {
        denied: Vec<String>,
        log: Mutex<Vec<String>>,
        leases: Mutex<Vec<CapacityAcquireRequest>>,
    }

    impl TickEffects for Recording {
        fn lease<'a>(
            &'a self,
            request: CapacityAcquireRequest,
        ) -> EffectFuture<'a, Result<bool, String>> {
            Box::pin(async move {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("lease:{}", request.work_item_id));
                let granted = !self.denied.contains(&request.work_item_id);
                self.leases.lock().unwrap().push(request);
                Ok(granted)
            })
        }

        fn submit<'a>(
            &'a self,
            request: DowntimeJobRequest,
        ) -> EffectFuture<'a, Result<String, String>> {
            Box::pin(async move {
                self.log
                    .lock()
                    .unwrap()
                    .push(format!("submit:{}", request.iri));
                Ok(format!("job-{}", request.intent))
            })
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R101.3
    /// A tick reads the job types and what they point to. The whole graph is read for a
    /// precondition only, in an open window, and once in the time of a lease when it fails.
    #[test]
    fn a_tick_reads_the_job_types_and_not_the_graph() {
        let core = medulla_graph_core::graph::GraphCore::new();
        let node = |id: &str, properties: serde_json::Value| {
            core.add_node(id.into(), rmp_serde::to_vec_named(&properties).unwrap());
            core.mark_dirty();
        };
        let served = ServedActivity::new();
        let mut memory = TickMemory::default();
        let mut tick = |now_ms: i64| {
            let copies = core.whole_copies();
            let (plan, _) =
                plan_from_graph(&core, &mut memory, &|_| true, &served, knobs(), now_ms).unwrap();
            let selected: Vec<String> = plan.selected.into_iter().map(|job| job.iri).collect();
            (
                selected,
                plan.skipped_precondition,
                core.whole_copies() - copies,
            )
        };
        let iri = |id: &str| format!("<{DW}{id}>");
        node("fact", serde_json::json!({"type": "Fact"}));
        assert_eq!(tick(1_000_000), (vec![], vec![], 0), "no job type");

        let class = format!("{DW}{JOB_TYPE}");
        for (id, class) in [("free", JOB_TYPE), ("bound", class.as_str())] {
            let budget = format!("{id}-budget");
            node(
                id,
                serde_json::json!({
                    "type": class, "intent": "test", "priority": 1, "windowKind": "idle",
                }),
            );
            node(
                &budget,
                serde_json::json!({"type": "Budget", "cpuMs": 1, "memoryBytes": 1}),
            );
            let edge = rmp_serde::to_vec_named(&serde_json::json!({"relationship": "hasBudget"}));
            core.add_edge(id.into(), budget, edge.unwrap()).unwrap();
        }
        let (mut selected, skipped, copies) = tick(1_000_000);
        selected.sort();
        assert_eq!(selected.len(), 2, "{selected:?}");
        assert!(selected[0].contains("bound") && selected[1].contains("free"));
        assert_eq!((skipped, copies), (vec![], 0), "no precondition");

        node(
            "check",
            serde_json::json!({
                "type": "Precondition", "query": format!("ASK {{ ?s a {} }}", iri("Never")),
            }),
        );
        let edge = rmp_serde::to_vec_named(&serde_json::json!({"relationship": "hasPrecondition"}));
        core.add_edge("bound".into(), "check".into(), edge.unwrap())
            .unwrap();
        // Nothing was served since the epoch, so the window is closed for its first ten seconds.
        assert_eq!(tick(5_000), (vec![], vec![], 0), "closed window");
        for (now_ms, expected) in [
            (1_000_000, 1),
            (1_001_000, 0),
            (1_059_000, 0),
            (1_060_000, 1),
        ] {
            let (selected, skipped, copies) = tick(now_ms);
            assert_eq!(
                (selected.len(), skipped.len(), copies),
                (1, 1, expected),
                "{now_ms}"
            );
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R101.3
    #[tokio::test]
    async fn tick_enqueues_leased_jobs() {
        let type_rows = vec![
            type_row("dw:plan", "plan_evolution", 9),
            type_row("dw:refresh", "live_artifact_refresh", 5),
            type_row("dw:full", "plan_evolution", 1),
        ];
        let precondition_rows = vec![row(&[("t", "dw:plan"), ("query", "ASK { }")])];
        let types = types_from_rows(&type_rows, &precondition_rows);
        assert_eq!(types.len(), 3);
        assert_eq!(types[0].preconditions, ["ASK { }"]);

        let mut memory = TickMemory::default();
        // No request was served, which leaves the idle window open at the epoch.
        let plan = plan_tick(
            &ServedActivity::new(),
            &types,
            &BTreeMap::new(),
            &memory,
            &Always(true),
            knobs(),
            1_000_000,
        );
        let order: Vec<&str> = plan.selected.iter().map(|t| t.iri.as_str()).collect();
        assert_eq!(order, ["dw:plan", "dw:refresh", "dw:full"]);

        let effects = Recording {
            denied: vec!["dw:refresh".into()],
            log: Mutex::default(),
            leases: Mutex::default(),
        };
        let decision = apply_plan(&effects, &mut memory, plan, 1_000_000).await;
        // Every submitted job was preceded by its granted lease; the denied lease
        // submitted nothing.
        assert_eq!(
            *effects.log.lock().unwrap(),
            [
                "lease:dw:plan",
                "submit:dw:plan",
                "lease:dw:refresh",
                "lease:dw:full",
                "submit:dw:full"
            ]
        );
        assert_eq!(
            decision.skipped,
            [DowntimeSkipped {
                iri: "dw:refresh".into(),
                reason: DowntimeSkipReason::LeaseNotGranted
            }]
        );
        let submitted: Vec<&str> = decision.chosen.iter().map(|s| s.iri.as_str()).collect();
        assert_eq!(submitted, ["dw:plan", "dw:full"]);
        assert!(effects
            .leases
            .lock()
            .unwrap()
            .iter()
            .all(|lease| lease.priority == LeasePriority::BackgroundIngestion));

        // Inside the lease period the leased types are held and not selected again.
        let again = plan_tick(
            &ServedActivity::new(),
            &types,
            &BTreeMap::new(),
            &memory,
            &Always(true),
            knobs(),
            1_000_500,
        );
        let order: Vec<&str> = again.selected.iter().map(|t| t.iri.as_str()).collect();
        assert_eq!(order, ["dw:refresh"]);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R101.3
    #[test]
    fn rows_without_a_window_kind_or_a_number_are_not_job_types() {
        let mut bad_kind = type_row("dw:a", "plan_evolution", 1);
        bad_kind.insert("kind".into(), Binding::string("sometimes"));
        let mut no_cpu = type_row("dw:b", "plan_evolution", 1);
        no_cpu.remove("cpu");
        let ok = type_row("dw:c", "plan_evolution", 1);
        let types = types_from_rows(&[bad_kind, no_cpu, ok], &[]);
        // A row with no window kind is no job type. A row with no number keeps its absent
        // budget as `None` and `validate` refuses it, so it is never scheduled
        // (MEDULLA-DURABLE-KERNEL-R101.4).
        assert_eq!(types.len(), 2);
        let (valid, budget_required) = split_refused(&types, &|_| true);
        assert_eq!(valid.len(), 1);
        assert_eq!(valid[0].iri, "dw:c");
        assert_eq!(budget_required, ["dw:b"]);
    }

    /// Holds for every precondition except the literal `false`.
    struct NotFalse;
    impl PreconditionEval for NotFalse {
        fn holds(&self, precondition: &str) -> bool {
            precondition != "false"
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R101.5
    #[tokio::test]
    async fn selection_recorded() {
        let type_rows = vec![
            type_row("dw:a", "plan_evolution", 30),
            type_row("dw:b", "live_artifact_refresh", 20),
            type_row("dw:c", "plan_evolution", 10),
        ];
        let precondition_rows = vec![row(&[("t", "dw:c"), ("query", "false")])];
        let types = types_from_rows(&type_rows, &precondition_rows);
        let catalog: BTreeMap<String, DowntimeJobType> =
            types.iter().map(|t| (t.iri.clone(), t.clone())).collect();
        let dir = medulla_kernel::kernel::persistence::temp_dir("medulla-downtime", "selections");
        let backend: Arc<dyn medulla_server_api::api::persistence::PersistenceBackend> = Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                dir.to_string_lossy().into_owned(),
                64,
            )
            .expect("open redb backend"),
        );
        let core = Arc::new(medulla_graph_core::graph::GraphCore::new());
        let effects = Recording {
            denied: Vec::new(),
            log: Mutex::default(),
            leases: Mutex::default(),
        };
        let tick = |at_ms: i64| {
            let types = types.clone();
            let effects = &effects;
            async move {
                let mut memory = TickMemory::default();
                let plan = plan_tick(
                    &ServedActivity::new(),
                    &types,
                    &BTreeMap::new(),
                    &memory,
                    &NotFalse,
                    knobs(),
                    at_ms,
                );
                apply_plan(effects, &mut memory, plan, at_ms).await
            }
        };

        let first = tick(1_000_000).await;
        record_selection(&core, &backend, &first, &catalog)
            .await
            .expect("the first tick is recorded");
        let page = medulla_handler_jobs_workers::scheduler_config::selection_page(&core, None, 1);
        assert_eq!(page.next_after, None);
        assert_eq!(page.selections.len(), 1);
        let selection = &page.selections[0];
        assert_eq!(selection.chosen.len(), 2);
        assert_eq!(
            selection.skipped,
            [DowntimeSkipped {
                iri: "dw:c".into(),
                reason: DowntimeSkipReason::PreconditionFalse
            }]
        );

        for at_ms in 1_000_001..=1_001_000 {
            let record = tick(at_ms).await;
            record_selection(&core, &backend, &record, &catalog)
                .await
                .unwrap_or_else(|error| panic!("tick {at_ms} is recorded: {error}"));
        }
        assert_eq!(
            core.get_nodes_by_label_page(selection_vocab::SELECTION, None, 2_000)
                .len(),
            SELECTIONS_KEPT
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R101.4
    #[tokio::test]
    async fn budgetless_type_is_skipped_with_budget_required() {
        let mut no_budget = type_row("dw:nobudget", "plan_evolution", 5);
        no_budget.remove("cpu");
        no_budget.remove("mem");
        let parsed = types_from_rows(&[no_budget], &[]);
        assert_eq!(parsed.len(), 1);
        assert_eq!(parsed[0].budget.cpu_ms, None);
        let (types, budget_required) = split_refused(&parsed, &|_| true);
        assert!(types.is_empty());
        assert_eq!(budget_required, ["dw:nobudget"]);

        let mut memory = TickMemory::default();
        let mut plan = plan_tick(
            &ServedActivity::new(),
            &types,
            &BTreeMap::new(),
            &memory,
            &Always(true),
            knobs(),
            1_000_000,
        );
        plan.budget_required = budget_required;
        let effects = Recording {
            denied: Vec::new(),
            log: Mutex::default(),
            leases: Mutex::default(),
        };
        let decision = apply_plan(&effects, &mut memory, plan, 1_000_000).await;
        assert!(
            effects.log.lock().unwrap().is_empty(),
            "no lease request and no submission for a type without a budget"
        );
        assert!(decision.chosen.is_empty());
        assert_eq!(
            decision.skipped,
            [DowntimeSkipped {
                iri: "dw:nobudget".into(),
                reason: DowntimeSkipReason::BudgetRequired
            }]
        );
    }
}
