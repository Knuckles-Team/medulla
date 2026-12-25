//! Private implementation module for the analytics job handler: the `AnalyticalQuery` claim
//! (MEDULLA-FEDERATED-QUERY-R731).
//!
//! The claim runs one `UnifiedQuery` plan or `Sparql` query with no node budget over the
//! snapshot of the job's graph, reading rows only through the job actor's row-level view
//! (`executor_quality::ActorRows`), and publishes the result rows through the same durable
//! publication path as every analytics result. The query is the job's input: it is read only
//! here and never logged.

use medulla_jobs::model::Checkpoint;
use medulla_jobs::store::JobStore;
use medulla_jobs::{ResultColumn, TypedJobResult};

use super::executor_quality::ActorRows;
use super::*;
use medulla_server_api::state::ServerState;
use medulla_work_types::jobs::AnalyticalQuery;

/// The verified target of one analytical query claim.
pub(super) struct AnalyticalTarget {
    pub query: AnalyticalQuery,
    pub agent: String,
}

/// The result of one analytical run: the extra columns and one map per row.
struct AnalyticalRows {
    columns: Vec<(String, &'static str, bool)>,
    rows: Vec<BTreeMap<String, serde_json::Value>>,
}

pub(super) async fn execute_analytical_claim(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    epoch: u64,
    target: AnalyticalTarget,
) -> Result<(), String> {
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.1,
                label: "running".to_string(),
                state_blob: None,
                updated_at_ms: unix_ms(),
            },
            unix_ms(),
        )
        .map_err(|error| error.to_string())?;
    // RCA-federated F13: the INFO job-activity run lines — before the query runs and
    // at the computed checkpoint — name the query's VARIANT so the next latency run
    // discriminates which leg (Unified or Sparql) stalls. The query text is the job's
    // input and is never logged.
    let query_kind = match &target.query {
        AnalyticalQuery::Unified { .. } => "unified",
        AnalyticalQuery::Sparql { .. } => "sparql",
    };
    tracing::info!(
        job_id = %job.job_id,
        graph = %job.input_snapshot.graph,
        query_kind,
        "analytics job running"
    );
    let (_, _, core) = resolve_core_ref(state, &job.input_snapshot.graph)
        .await
        .ok_or_else(|| "analytics target graph is unavailable".to_string())?;
    let rows_of_actor = ActorRows::of(state, &target.agent).await;
    let AnalyticalTarget { query, .. } = target;
    let ran = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        run_analytical(&core, &rows_of_actor, query)
    })
    .await
    .map_err(|_| "analytical query task failed".to_string())?;
    let (found, read_version) = match ran {
        Ok(found) => found,
        Err(error) => {
            // Only the class: the text of a refusal can quote the query.
            let class = error
                .split_once(':')
                .map_or(error.as_str(), |(code, _)| code);
            let declared =
                medulla_protocol_types_result_contract::error_registry::declared_error_code(class);
            tracing::warn!(
                job_id = %job.job_id,
                query_kind,
                class = if declared { class } else { "unclassified" },
                "analytics job attempt failed: the query was refused"
            );
            let _ = fail_attempt(
                store,
                &job.job_id,
                worker_ref,
                epoch,
                "kernel_failure",
                unix_ms(),
            );
            return Ok(());
        }
    };
    let now = unix_ms();
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.9,
                label: "computed".to_string(),
                state_blob: None,
                updated_at_ms: now,
            },
            now,
        )
        .map_err(|error| error.to_string())?;
    tracing::info!(
        job_id = %job.job_id,
        query_kind,
        pinned_version = job.input_snapshot.version,
        read_version = ?read_version,
        "analytics job computed"
    );
    // RCA-federated F13: a result the typed contract refuses (for example more rows than its
    // collection limit) leaves the job `Failed` as `worker_execution_failed`; the refusal
    // names its reason here, which is never the query text.
    let refused = |error: &dyn std::fmt::Display| {
        tracing::warn!(
            job_id = %job.job_id,
            query_kind,
            error = %error,
            "analytics job result refused"
        );
    };
    let result =
        typed_analytical_result(job, found, read_version).inspect_err(|error| refused(error))?;
    let staged = store
        .stage_result_fenced(&job.job_id, worker_ref, epoch, result, unix_ms())
        .inspect_err(|error| refused(error))
        .map_err(|error| error.to_string())?;
    publish_staged_result(state, store, staged, worker_ref, epoch).await
}

/// Run the query over the actor's rows with no node budget.
#[cfg(feature = "query")]
fn run_analytical(
    core: &medulla_graph_core::graph::GraphCore,
    rows_of_actor: &ActorRows,
    query: AnalyticalQuery,
) -> Result<(AnalyticalRows, Option<u64>), String> {
    // The job reads the live graph, not the version it pinned at submit: later writes,
    // including the published results of other jobs, are visible to it. The version it read
    // is recorded in the result only when no write landed while the snapshot was taken
    // (MEDULLA-FEDERATED-QUERY-R731.1).
    // The row filter runs after the version is settled: it reads only the snapshot, and on a
    // large graph it is slow enough for a write to land during every attempt.
    let (snapshot, read_version) =
        snapshot_at_a_version(|| core.version(), || core.analysis_snapshot());
    let view = rows_of_actor.restrict(snapshot);
    let found = match query {
        AnalyticalQuery::Unified { plan_msgpack } => {
            let plan: medulla_query_types::wire::Plan = rmp_serde::from_slice(&plan_msgpack)
                .map_err(|_| "analytical plan decoding failed".to_string())?;
            let semantic = core.semantic_store.read();
            let ctx = medulla_exec_incremental::exec::PlanCtx::new(&view, &semantic);
            let unified = medulla_server_api::request_scope::refuse_unreadable(|| {
                medulla_server_ops::api::query_txn::query_support::execute_rows(&plan, &ctx)
            })??;
            let mut texts = std::collections::BTreeSet::new();
            let mut values = std::collections::BTreeSet::new();
            for row in &unified {
                texts.extend(row.texts.keys().cloned());
                values.extend(row.values.keys().cloned());
            }
            let rows = unified
                .iter()
                .map(|row| {
                    let mut out = base_row(&row.id, row.score.map(f64::from));
                    for name in &texts {
                        out.insert(
                            name.clone(),
                            row.texts
                                .get(name)
                                .map_or(serde_json::Value::Null, |term| serde_json::json!(term)),
                        );
                    }
                    for name in &values {
                        out.insert(
                            name.clone(),
                            row.values
                                .get(name)
                                .map_or(serde_json::Value::Null, |value| serde_json::json!(value)),
                        );
                    }
                    out
                })
                .collect();
            let columns = texts
                .into_iter()
                .map(|name| (name, "string", true))
                .chain(values.into_iter().map(|name| (name, "float64", true)))
                .collect();
            AnalyticalRows { columns, rows }
        }
        AnalyticalQuery::Sparql {
            query,
            base_iri,
            type_convention,
        } => run_analytical_sparql(&view, &query, &base_iri, &type_convention)?,
    };
    Ok((found, read_version))
}

#[cfg(not(feature = "query"))]
fn run_analytical(
    _core: &medulla_graph_core::graph::GraphCore,
    _rows_of_actor: &ActorRows,
    _query: AnalyticalQuery,
) -> Result<(AnalyticalRows, Option<u64>), String> {
    Err("analytical query jobs are not built into this worker".to_string())
}

#[cfg(all(feature = "query", feature = "shacl"))]
fn run_analytical_sparql(
    view: &medulla_graph_core::graph::GraphView,
    query: &str,
    base_iri: &str,
    type_convention: &str,
) -> Result<AnalyticalRows, String> {
    let projection = medulla_rdf::sparql::Projection::from_wire(base_iri, type_convention);
    let dataset = medulla_rdf::sparql::Dataset::new(view, Vec::new());
    let (vars, table) = medulla_rdf::sparql::execute(&dataset, query, &projection, None)?
        .into_table()
        .to_rows();
    let rows = table
        .iter()
        .enumerate()
        .map(|(index, row)| {
            let mut out = base_row(&format!("row:{index}"), None);
            for (name, cell) in vars.iter().zip(row) {
                out.insert(
                    name.clone(),
                    cell.as_ref()
                        .map_or(serde_json::Value::Null, |text| serde_json::json!(text)),
                );
            }
            out
        })
        .collect();
    Ok(AnalyticalRows {
        columns: vars
            .into_iter()
            .map(|name| (name, "string", true))
            .collect(),
        rows,
    })
}

#[cfg(all(feature = "query", not(feature = "shacl")))]
fn run_analytical_sparql(
    _view: &medulla_graph_core::graph::GraphView,
    _query: &str,
    _base_iri: &str,
    _type_convention: &str,
) -> Result<AnalyticalRows, String> {
    Err("analytical SPARQL jobs are not built into this worker".to_string())
}

#[cfg(feature = "query")]
/// How many times a snapshot is retaken when a write lands while it is taken.
#[cfg(feature = "query")]
const SNAPSHOT_ATTEMPTS: usize = 3;

/// Take a snapshot and the version it reflects. The version is read before and after the
/// snapshot: equal means no write landed between the reads, so the snapshot is at that
/// version. A write in between retakes the snapshot, up to [`SNAPSHOT_ATTEMPTS`] times;
/// when every attempt saw a write, the last snapshot is returned with no version rather
/// than a version it may not reflect.
#[cfg(feature = "query")]
fn snapshot_at_a_version<T>(
    version: impl Fn() -> u64,
    mut take: impl FnMut() -> T,
) -> (T, Option<u64>) {
    let mut attempt = 0;
    loop {
        let before = version();
        let snapshot = take();
        let stable = version() == before;
        attempt += 1;
        if stable || attempt == SNAPSHOT_ATTEMPTS {
            return (snapshot, stable.then_some(before));
        }
    }
}

/// The KnowledgeBatch fields every row carries, with its id and score.
fn base_row(id: &str, score: Option<f64>) -> BTreeMap<String, serde_json::Value> {
    BTreeMap::from([
        ("id".to_string(), serde_json::json!(id)),
        (
            "kind".to_string(),
            serde_json::json!("analytical_query_row"),
        ),
        ("confidence".to_string(), serde_json::json!(1.0)),
        ("evidence_refs".to_string(), serde_json::json!([])),
        ("source_refs".to_string(), serde_json::json!([])),
        ("proof_ids".to_string(), serde_json::json!([])),
        ("contradiction_ids".to_string(), serde_json::json!([])),
        (
            "score".to_string(),
            score.map_or(serde_json::Value::Null, |score| serde_json::json!(score)),
        ),
    ])
}

fn typed_analytical_result(
    job: &medulla_jobs::AnalyticsJob,
    found: AnalyticalRows,
    read_version: Option<u64>,
) -> Result<TypedJobResult, String> {
    let dataset = job.input_snapshot.dataset_ref.clone();
    let AnalyticalRows { columns, mut rows } = found;
    // A result row cites its evidence and its source: the input snapshot the query read and
    // the graph it read it from (MEDULLA-JOBS typed result rows).
    let evidence = serde_json::json!([dataset.clone()]);
    let source = serde_json::json!([job.input_snapshot.graph.clone()]);
    for row in &mut rows {
        for (name, _, _) in &columns {
            row.entry(name.clone()).or_insert(serde_json::Value::Null);
        }
        row.insert("evidence_refs".to_string(), evidence.clone());
        row.insert("source_refs".to_string(), source.clone());
    }
    let schema = [
        ("id", "string", false),
        ("kind", "string", false),
        ("confidence", "float64", false),
        ("evidence_refs", "list<string>", false),
        ("source_refs", "list<string>", false),
        ("proof_ids", "list<string>", false),
        ("contradiction_ids", "list<string>", false),
        ("score", "float64", true),
    ]
    .into_iter()
    .map(|(name, logical_type, nullable)| (name.to_string(), logical_type, nullable))
    .chain(columns)
    .map(|(name, logical_type, nullable)| ResultColumn {
        name,
        logical_type: logical_type.to_string(),
        nullable,
    })
    .collect();
    let mut manifest = reproducibility_manifest(&job.input_snapshot, &job.algo, &job.policy);
    manifest.read_snapshot_version = read_version;
    TypedJobResult::new(
        schema,
        rows,
        vec![dataset],
        Vec::new(),
        None,
        None,
        manifest,
    )
}

#[cfg(all(test, feature = "query"))]
mod tests {
    use super::{snapshot_at_a_version, SNAPSHOT_ATTEMPTS};
    use std::cell::Cell;

    // spec: MEDULLA-FEDERATED-QUERY-R731.1
    #[test]
    fn a_quiet_graph_records_the_version_it_read() {
        let version = Cell::new(7_u64);
        let (snapshot, read) = snapshot_at_a_version(|| version.get(), || version.get());
        assert_eq!((snapshot, read), (7, Some(7)));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R731.1
    #[test]
    fn a_write_between_the_two_reads_retakes_the_snapshot() {
        let version = Cell::new(7_u64);
        let takes = Cell::new(0_usize);
        let (snapshot, read) = snapshot_at_a_version(
            || version.get(),
            || {
                takes.set(takes.get() + 1);
                let seen = version.get();
                // A write lands during the first snapshot only.
                if takes.get() == 1 {
                    version.set(seen + 1);
                }
                seen
            },
        );
        assert_eq!(takes.get(), 2);
        assert_eq!((snapshot, read), (8, Some(8)));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R731.1
    #[test]
    fn a_graph_written_during_every_attempt_records_no_version() {
        let version = Cell::new(7_u64);
        let takes = Cell::new(0_usize);
        let (_, read) = snapshot_at_a_version(
            || version.get(),
            || {
                takes.set(takes.get() + 1);
                version.set(version.get() + 1);
            },
        );
        assert_eq!(takes.get(), SNAPSHOT_ATTEMPTS);
        assert_eq!(read, None);
    }
}
