//! Private implementation module for the analytics job handler: the `QualityEvaluate`
//! claim (MEDULLA-UNIFIED-DATA-PLANE-R762.3).
//!
//! The claim reads the approved `QualityRule` nodes of the job's verified tenant that
//! target the job's dataset, compiles each with `compile_rule`, measures it over the
//! target in the tenant's own table store, scores it with `evaluate_rule`, and counts
//! consecutive failures with `track_failure`. A streak of `knob
//! quality.incident_after_failures` failures records an anomaly with the incident
//! authority, which opens one incident per signature or joins the open one. The score
//! nodes, the `scoreOf` edges, the rules' updated failure counters and the incident
//! nodes commit as ONE `MutationBatch`. A rule in the `proposed` state is skipped and
//! counted in the job result as `skipped_proposed`.
//!
//! Measurement per compiled rule kind (MEDULLA-UNIFIED-DATA-PLANE-R762.9): a SQL rule
//! runs its pushed aggregate over the tenant's table store; a shape rule validates the
//! tenant's nodes of the target label as SHACL focus nodes against one shape of the
//! graph's composed GraphSchema shapes; a freshness rule reads the change-capture lag of
//! the tenant's durable cursor for the target source.

use medulla_jobs::model::Checkpoint;
use medulla_jobs::store::JobStore;
use medulla_jobs::{ResultColumn, TypedJobResult};
use medulla_protocol_types::protocol::Method;
use medulla_server_api::state::ServerState;

use super::data_plane_write::{
    commit_job_methods, edge_method, node_method, upsert_operations_to_methods,
};
use super::prelude_std::*;
use super::*;
use crate::quality_rule::{
    tenant_node_id, QUALITY_RULE_LABEL, RULE_BODY_PROPERTY, RULE_FAILURES_PROPERTY,
    RULE_STATE_PROPERTY,
};
use medulla_catalog_types::incident::{AnomalyReading, IncidentStatus};
use medulla_core::data_product::{check_contract, LiveContractState};
use medulla_core::quality::{
    compile_rule, evaluate_rule, track_failure, CompiledRule, Evaluation, IncidentSink,
    Measurement, QualityAnomaly,
};
use medulla_protocol_types_result_contract::change_envelope::{ChangeCursor, CursorPosition};
use medulla_stream::telemetry::incident_authority::IncidentAuthority;
use medulla_stream::telemetry::incident_nodes::{
    incident_operations, incident_record, INCIDENT_TYPE,
};
use serde_json::{Map, Value};
use {
    medulla_catalog_source_types::data_product::product_schema_digest,
    medulla_catalog_source_types::data_product::ContractPromise,
    medulla_catalog_source_types::data_product::ContractViolation,
    medulla_catalog_source_types::data_product::DataContract,
    medulla_catalog_source_types::data_product::DataProduct,
};
use {
    medulla_catalog_source_types::quality::QualityRule,
    medulla_catalog_source_types::quality::QualityScore,
    medulla_catalog_source_types::quality::RuleState,
};

/// The node type of one quality score.
pub(super) const QUALITY_SCORE_LABEL: &str = "QualityScore";
/// Score → rule edge relation.
pub(super) const SCORE_OF: &str = "scoreOf";

/// The prefix of a graph-shape rule target: `graph:<label>`.
#[cfg(feature = "shacl")]
const GRAPH_TARGET_PREFIX: &str = "graph:";

/// The verified target of one quality claim.
pub(super) struct QualityTarget {
    pub target: String,
    pub tenant_scope: String,
    pub tenant: String,
    pub agent: String,
}

/// One stored rule of the tenant, with its node and failure counter.
struct StoredRule {
    node_id: String,
    /// The rule as the node holds it.
    body: Value,
    rule: QualityRule,
    failures: u32,
}

/// The failures of one rule in a row, written while the node still holds the rule that was
/// evaluated: a rule that was put again in between starts at zero.
fn count_failures(stored: &StoredRule, failures: u32) -> Result<Method, String> {
    let encode = |key: &str, value: Value| {
        rmp_serde::to_vec_named(&serde_json::json!({ key: value }))
            .map_err(|_| "quality rule encoding failed".to_string())
    };
    Ok(Method::CompareAndSetNodeFields {
        node_id: stored.node_id.clone(),
        conditions_msgpack: encode(RULE_BODY_PROPERTY, stored.body.clone())?,
        updates_msgpack: encode(RULE_FAILURES_PROPERTY, failures.into())?,
    })
}

/// The rules one claim evaluates, and how many proposed rules it skipped.
struct LoadedRules {
    approved: Vec<StoredRule>,
    skipped_proposed: u64,
}

fn stored_rule(
    node_id: String,
    properties: &[u8],
    target: &QualityTarget,
) -> Option<(StoredRule, bool)> {
    let node = medulla_types::msgpack::decode_property_value(properties).ok()?;
    let properties = node.as_object()?;
    if properties.get("tenant_id").and_then(Value::as_str) != Some(target.tenant.as_str()) {
        return None;
    }
    let body = properties.get(RULE_BODY_PROPERTY)?;
    let rule: QualityRule = serde_json::from_str(body.as_str()?).ok()?;
    if rule.target != target.target {
        return None;
    }
    let state: RuleState =
        serde_json::from_value(properties.get(RULE_STATE_PROPERTY)?.clone()).ok()?;
    let failures = properties
        .get(RULE_FAILURES_PROPERTY)
        .and_then(Value::as_u64)
        .unwrap_or(0)
        .min(u64::from(u32::MAX)) as u32;
    let approved = state.kind() == medulla_types::quality_rule_machine::RuleStateKind::Approved;
    Some((
        StoredRule {
            node_id,
            body: body.clone(),
            rule,
            failures,
        },
        approved,
    ))
}

/// The tenant's rules on the claim's target, approved first-class, proposed counted.
fn load_rules(core: &medulla_graph_core::graph::GraphCore, target: &QualityTarget) -> LoadedRules {
    let limit = medulla_server_api_knob_config::knob_config::knobs().quality_max_rules as usize;
    let mut loaded = LoadedRules {
        approved: Vec::new(),
        skipped_proposed: 0,
    };
    for (node_id, properties) in core.get_nodes_by_label(QUALITY_RULE_LABEL, limit) {
        match stored_rule(node_id, &properties, target) {
            Some((rule, true)) => loaded.approved.push(rule),
            Some((_, false)) => loaded.skipped_proposed += 1,
            None => {}
        }
    }
    loaded.approved.sort_by(|a, b| a.rule.id.cmp(&b.rule.id));
    loaded
}

/// Why one rule was not scored.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Unscored {
    rule: String,
    code: String,
}

/// Measure one compiled SQL rule over the tenant's native target: the two counts of the
/// compiled statement.
#[cfg(feature = "query")]
fn measure_sql(
    view: &medulla_graph_core::graph::GraphView,
    store: &medulla_table_store::tables::TableStore,
    statement: &str,
) -> Result<Measurement, String> {
    let result = medulla_sql::sql::exec_sql_typed_with_tables(view, store, statement)?;
    let row = result
        .rows
        .first()
        .ok_or_else(|| "the quality statement returned no row".to_string())?;
    let count = |index: usize| -> Result<u64, String> {
        row.get(index)
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_i64().map(|v| v.max(0) as u64))
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
            .ok_or_else(|| "the quality statement returned no count".to_string())
    };
    let checked = count(0)?;
    let passed = count(1)?.min(checked);
    Ok(Measurement::Rows {
        checked,
        failed: checked - passed,
    })
}

/// The one statement that measures every SQL rule of a claim over their shared target in a
/// single scan: `rows_checked` once, then one `COUNT(*) FILTER (WHERE <predicate>)` per rule
/// in order (MEDULLA-UNIFIED-DATA-PLANE-R762.6). The predicates are the ones `compile_rule`
/// already checked as single row predicates.
fn batch_statement(target: &str, predicates: &[&str]) -> String {
    let passed: Vec<String> = predicates
        .iter()
        .enumerate()
        .map(|(index, predicate)| {
            format!(
                "COUNT(*) FILTER (WHERE {}) AS rows_passed_{index}",
                predicate.trim()
            )
        })
        .collect();
    format!(
        "SELECT COUNT(*) AS rows_checked, {} FROM {target}",
        passed.join(", ")
    )
}

/// The measurement of every rule of one batch row: the shared `rows_checked` and each rule's
/// `rows_passed`.
fn batch_measurements(row: &[Value], rules: usize) -> Result<Vec<Measurement>, String> {
    let count = |index: usize| -> Result<u64, String> {
        row.get(index)
            .and_then(|value| {
                value
                    .as_u64()
                    .or_else(|| value.as_i64().map(|v| v.max(0) as u64))
                    .or_else(|| value.as_str().and_then(|text| text.parse().ok()))
            })
            .ok_or_else(|| "the quality statement returned no count".to_string())
    };
    let checked = count(0)?;
    (1..=rules)
        .map(|index| {
            let passed = count(index)?.min(checked);
            Ok(Measurement::Rows {
                checked,
                failed: checked - passed,
            })
        })
        .collect()
}

/// Measure every SQL rule of the claim with one scan of the target. `None` when the batch
/// cannot run (one rule's predicate does not plan): the rules are then measured one by one, so
/// a bad rule is reported unscored alone.
#[cfg(feature = "query")]
fn measure_sql_batch(
    view: &medulla_graph_core::graph::GraphView,
    store: &medulla_table_store::tables::TableStore,
    target: &str,
    predicates: &[&str],
) -> Option<Vec<Measurement>> {
    if predicates.is_empty() {
        return Some(Vec::new());
    }
    let result = medulla_sql::sql::exec_sql_typed_with_tables(
        view,
        store,
        &batch_statement(target, predicates),
    )
    .ok()?;
    batch_measurements(result.rows.first()?, predicates.len()).ok()
}

/// The source partition a freshness rule reads: the whole-source cursor.
const FRESHNESS_PARTITION: &str = "";

/// The capture lag of one durable change cursor at `now_ms`: the time since the newest
/// source position it accepted. Only a time-ordered cursor has a lag.
fn cursor_lag(cursor: Option<&ChangeCursor>, now_ms: i64) -> Result<u64, String> {
    match cursor.map(|cursor| &cursor.position) {
        Some(CursorPosition::TimestampMillis(at)) => Ok(now_ms.saturating_sub(*at).max(0) as u64),
        Some(_) => Err(
            "QUALITY_MEASURE_UNAVAILABLE: the source cursor carries no capture time".to_string(),
        ),
        None => Err(
            "QUALITY_MEASURE_UNAVAILABLE: no change capture is recorded for the source".to_string(),
        ),
    }
}

/// The change-capture lag of the claim's source, read once per claim from the tenant's
/// durable cursor (MEDULLA-UNIFIED-DATA-PLANE-R008 cursor rows, keyed by graph, tenant,
/// source and partition). Read only when an approved freshness rule needs it.
async fn freshness_lag(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    target: &QualityTarget,
    rules: &[StoredRule],
    now_ms: i64,
) -> Option<Result<u64, String>> {
    let needed = rules.iter().any(|stored| {
        matches!(
            compile_rule(&stored.rule),
            Ok(CompiledRule::Freshness { .. })
        )
    });
    if !needed {
        return None;
    }
    Some(read_capture_lag(state, graph, target, now_ms).await)
}

/// The capture lag of the claim's source at `now_ms`, from the tenant's durable cursor.
async fn read_capture_lag(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    target: &QualityTarget,
    now_ms: i64,
) -> Result<u64, String> {
    let persistence = state.read().await.persistence.clone();
    let Some(backend) = persistence else {
        return Err(
            "QUALITY_MEASURE_UNAVAILABLE: change-capture persistence is unavailable".to_string(),
        );
    };
    let fname = medulla_kernel::persist::sanitize(graph);
    let cursor = backend
        .read_change_cursor(&fname, &target.tenant, &target.target, FRESHNESS_PARTITION)
        .await
        .map_err(|_| "QUALITY_MEASURE_UNAVAILABLE: the change cursor cannot be read".to_string())?;
    cursor_lag(cursor.as_ref(), now_ms)
}

/// The namespace a shape IRI lives in: everything up to and including its last `#`,
/// `/` or `:`. The tenant's nodes are projected under it, so the shape's property paths
/// name the node properties in the shape's own vocabulary.
#[cfg(feature = "shacl")]
fn shape_namespace(iri: &str) -> &str {
    iri.rfind(['#', '/'])
        .or_else(|| iri.rfind(':'))
        .map_or(iri, |at| &iri[..=at])
}

/// The rows the job's actor may read: the same row-level predicate every served graph
/// read applies (`IsolationLayer::filter_view`, which `GraphReadAuthority::filter_view`
/// delegates to), applied to the snapshot a shape rule validates.
pub(super) struct ActorRows {
    #[cfg(feature = "security")]
    isolation: medulla_isolation::isolation::IsolationLayer,
    #[cfg(feature = "security")]
    actor: String,
}

impl ActorRows {
    pub(super) async fn of(state: &Arc<RwLock<ServerState>>, actor: &str) -> Self {
        #[cfg(feature = "security")]
        {
            Self {
                isolation: state.read().await.isolation.clone(),
                actor: actor.to_string(),
            }
        }
        #[cfg(not(feature = "security"))]
        {
            let _ = (state, actor);
            Self {}
        }
    }

    /// The snapshot of `core` with every row the actor may not read removed.
    #[cfg(feature = "shacl")]
    pub(super) fn view(
        &self,
        core: &medulla_graph_core::graph::GraphCore,
    ) -> medulla_graph_core::graph::GraphView {
        self.restrict(core.analysis_snapshot())
    }

    /// `view` with every row the actor may not read removed.
    pub(super) fn restrict(
        &self,
        view: medulla_graph_core::graph::GraphView,
    ) -> medulla_graph_core::graph::GraphView {
        #[cfg(feature = "security")]
        {
            let mut view = view;
            self.isolation.filter_view(&self.actor, &mut view);
            view
        }
        #[cfg(not(feature = "security"))]
        {
            view
        }
    }
}

/// Measure one shape rule: the nodes of the target label that the job's actor may read
/// are the focus nodes, validated against the shape `iri` of the graph's composed
/// GraphSchema shapes over the RDF projection of that same row-filtered snapshot. A
/// node with any validation result is a failed row.
#[cfg(feature = "shacl")]
fn measure_shape(
    core: &medulla_graph_core::graph::GraphCore,
    rows: &ActorRows,
    target: &QualityTarget,
    iri: &str,
) -> Result<Measurement, String> {
    use medulla_rdf::oxrdf::{NamedNode, Term};
    let label = target
        .target
        .strip_prefix(GRAPH_TARGET_PREFIX)
        .unwrap_or(&target.target);
    let composed =
        medulla_server_api::schema_compose::validate_and_compose(&core.schema_sources())?;
    if composed.shapes().is_empty() {
        return Err("the graph has no committed GraphSchema shapes".to_string());
    }
    let view = rows.view(core);
    let projection = medulla_rdf::sparql::Projection::from_wire(shape_namespace(iri), "");
    let mut data = medulla_rdf::oxrdf::Graph::new();
    for triple in &medulla_rdf::mapping::export_view_projected(&view, &projection)? {
        data.insert(triple);
    }
    let mut labelled: Vec<&String> = view
        .node_properties
        .iter()
        .filter(|(_, properties)| {
            medulla_types::msgpack::decode_property_value(properties)
                .ok()
                .is_some_and(|node| node.get("type").and_then(Value::as_str) == Some(label))
        })
        .map(|(node_id, _)| node_id)
        .collect();
    labelled.sort_unstable();
    labelled.truncate(
        medulla_server_api_knob_config::knob_config::knobs().quality_max_focus_nodes as usize,
    );
    let mut focus = Vec::with_capacity(labelled.len());
    for node_id in labelled {
        let projected = projection.node_iri(node_id);
        let bare = projected
            .strip_prefix('<')
            .and_then(|rest| rest.strip_suffix('>'))
            .unwrap_or(&projected);
        let node = NamedNode::new(bare)
            .map_err(|_| format!("node `{node_id}` has no RDF identity under the shape"))?;
        focus.push(Term::NamedNode(node));
    }
    let report = medulla_shacl::validate_nodes(composed.shapes(), &data, iri, &focus)?;
    let violating: std::collections::HashSet<&str> = report
        .results
        .iter()
        .map(|result| result.focus_node.as_str())
        .collect();
    let failed = focus
        .iter()
        .filter(|node| violating.contains(node.to_string().as_str()))
        .count();
    Ok(Measurement::Rows {
        checked: focus.len() as u64,
        failed: failed as u64,
    })
}

#[cfg(not(feature = "shacl"))]
fn measure_shape(
    _core: &medulla_graph_core::graph::GraphCore,
    _rows: &ActorRows,
    _target: &QualityTarget,
    _iri: &str,
) -> Result<Measurement, String> {
    Err("this worker has no SHACL validator".to_string())
}

/// What one measurement reads: the snapshot, the tenant's table store and the claim's
/// change-capture lag.
#[cfg(feature = "query")]
struct MeasureInputs<'a> {
    core: &'a medulla_graph_core::graph::GraphCore,
    view: &'a medulla_graph_core::graph::GraphView,
    store: &'a medulla_table_store::tables::TableStore,
    target: &'a QualityTarget,
    rows: &'a ActorRows,
    lag: Option<&'a Result<u64, String>>,
}

/// Measure one compiled rule (MEDULLA-UNIFIED-DATA-PLANE-R762.9): a SQL rule over the
/// tenant's native target, a shape rule over the tenant's focus nodes, a freshness rule
/// from the claim's change-capture lag. A rule that cannot be measured is reported
/// unscored with `QUALITY_MEASURE_UNAVAILABLE` and writes no score.
#[cfg(feature = "query")]
fn measure(inputs: &MeasureInputs<'_>, compiled: &CompiledRule) -> Result<Measurement, String> {
    match compiled {
        CompiledRule::Sql { statement } => measure_sql(inputs.view, inputs.store, statement)
            .map_err(|error| format!("QUALITY_MEASURE_UNAVAILABLE: {error}")),
        CompiledRule::Shape { iri } => measure_shape(inputs.core, inputs.rows, inputs.target, iri)
            .map_err(|error| format!("QUALITY_MEASURE_UNAVAILABLE: {error}")),
        CompiledRule::Freshness { .. } => match inputs.lag {
            Some(Ok(lag)) => Ok(Measurement::LagMs(*lag)),
            Some(Err(refusal)) => Err(refusal.clone()),
            None => {
                Err("QUALITY_MEASURE_UNAVAILABLE: the change-capture lag was not read".to_string())
            }
        },
    }
}

/// Every approved rule measured and scored, in rule-id order, plus the rules that could
/// not be scored.
#[cfg(feature = "query")]
fn evaluate_rules(
    persist_dir: &Path,
    core: &medulla_graph_core::graph::GraphCore,
    target: &QualityTarget,
    rules: &[StoredRule],
    rows: &ActorRows,
    lag: Option<&Result<u64, String>>,
    at: i64,
) -> Result<(Vec<Evaluation>, Vec<Unscored>), String> {
    let store =
        medulla_server_auth::sql_tables::tenant_table_store(&target.tenant_scope, persist_dir)
            .map_err(|_| {
                "QUALITY_MEASURE_UNAVAILABLE: the tenant table store cannot be opened".to_string()
            })?;
    let view = core.analysis_snapshot();
    let inputs = MeasureInputs {
        core,
        view: &view,
        store: &store,
        target,
        rows,
        lag,
    };
    let mut scored = Vec::with_capacity(rules.len());
    let mut unscored = Vec::new();
    // One scan measures every SQL rule of the claim (they share the claim's target).
    let sql_rules: Vec<&StoredRule> = rules
        .iter()
        .filter(|stored| matches!(compile_rule(&stored.rule), Ok(CompiledRule::Sql { .. })))
        .collect();
    let predicates: Vec<&str> = sql_rules
        .iter()
        .map(|stored| stored.rule.expression.trim())
        .collect();
    let mut batched: std::collections::HashMap<&str, Measurement> =
        std::collections::HashMap::new();
    if let Some(measurements) = measure_sql_batch(&view, &store, &target.target, &predicates) {
        for (stored, measurement) in sql_rules.iter().zip(measurements) {
            batched.insert(stored.rule.id.as_str(), measurement);
        }
    }
    for stored in rules {
        let outcome = compile_rule(&stored.rule)
            .map_err(|refusal| refusal.to_string())
            .and_then(|compiled| {
                match batched.remove(stored.rule.id.as_str()) {
                    Some(measurement) => Ok(measurement),
                    None => measure(&inputs, &compiled),
                }
                .map(|measurement| evaluate_rule(&stored.rule, &compiled, measurement, at))
            });
        match outcome {
            Ok(evaluation) => scored.push(evaluation),
            Err(refusal) => unscored.push(Unscored {
                rule: stored.rule.id.clone(),
                code: refusal.split(':').next().unwrap_or_default().to_string(),
            }),
        }
    }
    Ok((scored, unscored))
}

#[cfg(not(feature = "query"))]
fn evaluate_rules(
    _persist_dir: &Path,
    _core: &medulla_graph_core::graph::GraphCore,
    _target: &QualityTarget,
    _rules: &[StoredRule],
    _rows: &ActorRows,
    _lag: Option<&Result<u64, String>>,
    _at: i64,
) -> Result<(Vec<Evaluation>, Vec<Unscored>), String> {
    Err("QUALITY_MEASURE_UNAVAILABLE: this worker has no native table store".to_string())
}

/// The anomalies a failing streak reports, stamped with the evaluation time.
struct AnomalySink {
    at_ms: u64,
    readings: Vec<AnomalyReading>,
}

impl IncidentSink for AnomalySink {
    fn record_anomaly(&mut self, anomaly: &QualityAnomaly) {
        self.readings.push(AnomalyReading {
            entity_ref: anomaly.entity_ref.clone(),
            signal: anomaly.signal.clone(),
            observed: anomaly.observed,
            baseline: anomaly.baseline,
            at_ms: self.at_ms,
        });
    }
}

/// The node type of one broken data contract promise (MEDULLA-TYPED-PACKS-R805.3).
pub(super) const CONTRACT_VIOLATION_LABEL: &str = "ContractViolation";
/// The property catalog ingest writes the schema digest under (`cat:schemaDigest`).
const SCHEMA_DIGEST_PROPERTY: &str =
    "https://knuckles-team.github.io/ontology/catalog#schemaDigest";

/// One broken promise with the reading that anomaly detection sees.
struct ProductViolation {
    violation: ContractViolation,
    dataset: String,
    observed: f64,
    baseline: f64,
}

/// The node property naming a promise: `schema`, `freshness` or `quality`.
fn promise_kind(promise: &ContractPromise) -> &'static str {
    match promise {
        ContractPromise::Schema => "schema",
        ContractPromise::Quality { .. } => "quality",
        ContractPromise::Freshness => "freshness",
        ContractPromise::Unverifiable { .. } => "unverifiable",
    }
}

/// The `cat:schemaDigest` ingest wrote on dataset node `id`, when the node carries one.
fn dataset_schema_digest(core: &medulla_graph_core::graph::GraphCore, id: &str) -> Option<String> {
    let bytes = core.get_node_properties(id)?;
    let node = medulla_types::msgpack::decode_property_value(&bytes).ok()?;
    node.get(SCHEMA_DIGEST_PROPERTY)?
        .as_str()
        .map(str::to_string)
}

/// The newest score of `rule`: this run's evaluation, else the newest stored `QualityScore`.
fn latest_score(
    core: &medulla_graph_core::graph::GraphCore,
    evaluations: &[Evaluation],
    tenant: &str,
    rule: &str,
) -> Option<QualityScore> {
    if let Some(evaluation) = evaluations.iter().find(|e| e.score.rule == rule) {
        return Some(evaluation.score.clone());
    }
    let limit =
        medulla_server_api_knob_config::knob_config::knobs().quality_max_focus_nodes as usize;
    core.get_nodes_by_label(QUALITY_SCORE_LABEL, limit)
        .into_iter()
        .filter_map(|(_, properties)| {
            let node = medulla_types::msgpack::decode_property_value(&properties).ok()?;
            if node.get("tenant_id")?.as_str()? != tenant || node.get("rule")?.as_str()? != rule {
                return None;
            }
            Some(QualityScore {
                rule: rule.to_string(),
                value: node.get("value")?.as_f64()?,
                passed: node.get("passed")?.as_bool()?,
                at: node.get("at")?.as_i64()?,
                query_digest: node
                    .get("query_digest")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                rows_checked: node
                    .get("rows_checked")
                    .and_then(Value::as_u64)
                    .unwrap_or(0),
                rows_failed: node.get("rows_failed").and_then(Value::as_u64).unwrap_or(0),
                checker: node
                    .get("checker")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
            })
        })
        .max_by_key(|score| score.at)
}

/// Check one product's contract against live state. A promise with no observation fails closed:
/// a dataset without an ingested `cat:schemaDigest` has no live schema, and a source without a
/// time-ordered capture cursor has no watermark age, so each records an `Unverifiable`
/// violation (never a silent skip).
fn product_violations(
    core: &medulla_graph_core::graph::GraphCore,
    tenant: &str,
    product: &DataProduct,
    contract: &DataContract,
    evaluations: &[Evaluation],
    capture_lag_ms: Option<u64>,
    at_ms: u64,
) -> Vec<ProductViolation> {
    let digests: Vec<String> = product
        .datasets
        .iter()
        .filter_map(|dataset| dataset_schema_digest(core, dataset))
        .collect();
    let schema_observed = digests.len() == product.datasets.len();
    let live = LiveContractState {
        schema_digest: if schema_observed {
            product_schema_digest(&digests)
        } else {
            String::new()
        },
        quality: contract
            .quality_rules
            .iter()
            .filter_map(|rule| latest_score(core, evaluations, tenant, rule))
            .collect(),
        watermark_age_s: capture_lag_ms.unwrap_or(0) / 1000,
        at_ms,
    };
    let dataset = product.datasets.first().cloned().unwrap_or_default();
    let mut checked: Vec<ContractViolation> = check_contract(product, contract, &live)
        .into_iter()
        .filter(|violation| match violation.promise {
            ContractPromise::Schema => schema_observed,
            ContractPromise::Freshness => capture_lag_ms.is_some(),
            _ => true,
        })
        .collect();
    let unverifiable = |of: &str| ContractViolation {
        product: product.id.clone(),
        promise: ContractPromise::Unverifiable { of: of.to_string() },
        observed: format!("the {of} promise cannot be verified: no live observation"),
        at_ms,
    };
    if !schema_observed {
        checked.push(unverifiable("schema"));
    }
    if capture_lag_ms.is_none() {
        checked.push(unverifiable("freshness"));
    }
    checked
        .into_iter()
        .map(|violation| {
            let reading = violation.observed.parse::<f64>().unwrap_or(1.0);
            let (observed, baseline) = match violation.promise {
                ContractPromise::Schema => (1.0, 0.0),
                ContractPromise::Quality { .. } => (reading, 1.0),
                ContractPromise::Freshness => (reading, contract.freshness_s as f64),
                ContractPromise::Unverifiable { .. } => (1.0, 0.0),
            };
            ProductViolation {
                violation,
                dataset: dataset.clone(),
                observed,
                baseline,
            }
        })
        .collect()
}

/// Every broken promise of the tenant's data products whose datasets name the claim's target
/// (the dataset a quality rule is declared on), read after the scores of this run are known (MEDULLA-TYPED-PACKS-R805.3).
async fn contract_violations(
    state: &Arc<RwLock<ServerState>>,
    graph: &str,
    core: &medulla_graph_core::graph::GraphCore,
    target: &QualityTarget,
    dataset: &str,
    evaluations: &[Evaluation],
    at_ms: i64,
) -> Result<Vec<ProductViolation>, String> {
    #[cfg(feature = "security")]
    {
        let Some(store) = state.read().await.isolation.policy_store() else {
            return Ok(Vec::new());
        };
        let products: Vec<(DataProduct, DataContract)> = store
            .data_products(&target.tenant)
            .map_err(|error| error.to_string())?
            .into_iter()
            .filter(|(product, _)| product.datasets.iter().any(|held| held == dataset))
            .collect();
        if products.is_empty() {
            return Ok(Vec::new());
        }
        let lag = read_capture_lag(state, graph, target, at_ms).await.ok();
        let mut out = Vec::new();
        for (product, contract) in &products {
            out.extend(product_violations(
                core,
                &target.tenant,
                product,
                contract,
                evaluations,
                lag,
                at_ms.max(0) as u64,
            ));
        }
        Ok(out)
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = (state, graph, core, target, dataset, evaluations, at_ms);
        Ok(Vec::new())
    }
}

/// What one claim decided: the graph methods to commit and the result rows.
struct QualityOutcome {
    methods: Vec<Method>,
    scores: Vec<(Evaluation, u32)>,
    incident_ids: Vec<String>,
}

/// Count each rule's streak, lower the scores, the updated rules and the incidents the
/// streaks opened or joined into graph methods.
fn quality_outcome(
    core: &medulla_graph_core::graph::GraphCore,
    target: &QualityTarget,
    rules: &[StoredRule],
    evaluations: Vec<Evaluation>,
    violations: &[ProductViolation],
    at_ms: u64,
) -> Result<QualityOutcome, String> {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    let incident_after = knobs.quality_incident_after_failures as u32;
    let mut sink = AnomalySink {
        at_ms,
        readings: Vec::new(),
    };
    let mut methods = Vec::with_capacity(evaluations.len() * 3);
    let mut scores = Vec::with_capacity(evaluations.len());
    for evaluation in evaluations {
        let Some(stored) = rules
            .iter()
            .find(|rule| rule.rule.id == evaluation.score.rule)
        else {
            continue;
        };
        let failures = track_failure(
            stored.failures,
            &stored.rule,
            &evaluation,
            incident_after,
            &mut sink,
        );
        let score_id = tenant_node_id(
            "quality_score",
            &target.tenant,
            &[&stored.rule.id, &evaluation.score.at.to_string()],
        );
        methods.push(node_method(
            score_id.clone(),
            &serde_json::json!({
                "type": QUALITY_SCORE_LABEL,
                "rule": stored.rule.id,
                "target": stored.rule.target,
                "value": evaluation.score.value,
                "passed": evaluation.score.passed,
                "at": evaluation.score.at,
                "query_digest": evaluation.score.query_digest,
                "rows_checked": evaluation.score.rows_checked,
                "rows_failed": evaluation.score.rows_failed,
                "checker": evaluation.score.checker,
                "tenant_id": target.tenant,
                "_owner": target.agent,
            }),
        )?);
        methods.push(edge_method(
            score_id,
            stored.node_id.clone(),
            &serde_json::json!({
                "relationship": SCORE_OF,
                "tenant_id": target.tenant,
                "_owner": target.agent,
            }),
        )?);
        methods.push(count_failures(stored, failures)?);
        scores.push((evaluation, failures));
    }
    for broken in violations {
        let violation = &broken.violation;
        let kind = promise_kind(&violation.promise);
        let rule = match &violation.promise {
            ContractPromise::Quality { rule } => rule.as_str(),
            ContractPromise::Unverifiable { of } => of.as_str(),
            _ => "",
        };
        let at = violation.at_ms.to_string();
        methods.push(node_method(
            tenant_node_id(
                "contract_violation",
                &target.tenant,
                &[&violation.product, kind, rule, &at],
            ),
            &serde_json::json!({
                "type": CONTRACT_VIOLATION_LABEL,
                "product": violation.product,
                "dataset": broken.dataset,
                "promise": kind,
                "rule": rule,
                "observed": violation.observed,
                "at_ms": violation.at_ms,
                "evidence_class": "observation",
                "tenant_id": target.tenant,
                "_owner": target.agent,
            }),
        )?);
        sink.readings.push(AnomalyReading {
            entity_ref: format!("product:{}", violation.product),
            signal: format!("contract_violation:{kind}"),
            observed: broken.observed,
            baseline: broken.baseline,
            at_ms,
        });
    }
    let incident_ids = if sink.readings.is_empty() {
        Vec::new()
    } else {
        let limit = knobs.quality_max_incidents as usize;
        let records = core
            .get_nodes_by_label(INCIDENT_TYPE, limit)
            .into_iter()
            .filter_map(|(_, properties)| incident_record(&properties))
            .filter(|record| {
                record.tenant == target.tenant && record.status != IncidentStatus::Resolved
            });
        let mut authority = IncidentAuthority::load(records);
        let touched = authority
            .correlate(
                Some(&target.tenant),
                sink.readings,
                knobs.quality_incident_window_ms,
            )
            .map_err(|refusal| refusal.code().to_string())?;
        let (operations, _) =
            incident_operations(authority.changes(), &target.tenant, &target.agent)?;
        methods.extend(upsert_operations_to_methods(&operations)?);
        touched
    };
    Ok(QualityOutcome {
        methods,
        scores,
        incident_ids,
    })
}

pub(super) async fn execute_quality_claim(
    state: &Arc<RwLock<ServerState>>,
    store: &Arc<JobStore>,
    job: &medulla_jobs::AnalyticsJob,
    worker_ref: &str,
    epoch: u64,
    target: QualityTarget,
) -> Result<(), String> {
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.1,
                label: "evaluating".to_string(),
                state_blob: None,
                updated_at_ms: unix_ms(),
            },
            unix_ms(),
        )
        .map_err(|error| error.to_string())?;
    let (graph, _, core) = resolve_core_ref(state, &job.input_snapshot.graph)
        .await
        .ok_or_else(|| "analytics target graph is unavailable".to_string())?;
    let persist_dir = state
        .read()
        .await
        .persist_dir
        .clone()
        .map(std::path::PathBuf::from);
    let Some(persist_dir) = persist_dir else {
        let _ = store.fail_attempt_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            "QUALITY_MEASURE_UNAVAILABLE",
            unix_ms(),
        );
        return Ok(());
    };
    let rules = load_rules(&core, &target);
    let at = unix_ms();
    let lag = freshness_lag(state, &graph, &target, &rules.approved, at).await;
    let rows_of_actor = ActorRows::of(state, &target.agent).await;
    let measured_core = Arc::clone(&core);
    let (measured, target, rules) =
        medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
            let measured = evaluate_rules(
                &persist_dir,
                &measured_core,
                &target,
                &rules.approved,
                &rows_of_actor,
                lag.as_ref(),
                at,
            );
            (measured, target, rules)
        })
        .await
        .map_err(|_| "quality kernel failed".to_string())?;
    let (evaluations, unscored) = match measured {
        Ok(measured) => measured,
        Err(refusal) => {
            let code = refusal
                .split(':')
                .next()
                .unwrap_or("QUALITY_MEASURE_UNAVAILABLE");
            let _ = store.fail_attempt_fenced(&job.job_id, worker_ref, epoch, code, unix_ms());
            return Ok(());
        }
    };
    let violations = contract_violations(
        state,
        &graph,
        &core,
        &target,
        &target.target.clone(),
        &evaluations,
        at,
    )
    .await?;
    let outcome = quality_outcome(
        &core,
        &target,
        &rules.approved,
        evaluations,
        &violations,
        at.max(0) as u64,
    )?;
    commit_job_methods(state, job, "quality-evaluate", outcome.methods).await?;
    let now = unix_ms();
    store
        .checkpoint_fenced(
            &job.job_id,
            worker_ref,
            epoch,
            Checkpoint {
                progress: 0.9,
                label: "scored".to_string(),
                state_blob: None,
                updated_at_ms: now,
            },
            now,
        )
        .map_err(|error| error.to_string())?;
    let result = typed_quality_result(
        job,
        &target,
        &outcome.scores,
        &unscored,
        &outcome.incident_ids,
        rules.skipped_proposed,
    )?;
    let staged = store
        .stage_result_fenced(&job.job_id, worker_ref, epoch, result, unix_ms())
        .map_err(|error| error.to_string())?;
    publish_staged_result(state, store, staged, worker_ref, epoch).await
}

/// One result row per rule: its score and evidence, or why it was not scored. Every row
/// carries the job's `skipped_proposed` count and the incidents the run opened or joined.
fn typed_quality_result(
    job: &medulla_jobs::AnalyticsJob,
    target: &QualityTarget,
    scores: &[(Evaluation, u32)],
    unscored: &[Unscored],
    incident_ids: &[String],
    skipped_proposed: u64,
) -> Result<TypedJobResult, String> {
    let dataset = job.input_snapshot.dataset_ref.clone();
    let row = |rule: &str, outcome: Vec<(&str, Value)>| {
        let mut row = BTreeMap::from([
            (
                "id".to_string(),
                serde_json::json!(format!("quality_run:{}:{rule}", job.job_id)),
            ),
            ("kind".to_string(), serde_json::json!("quality_score")),
            ("confidence".to_string(), serde_json::json!(1.0)),
            ("evidence_refs".to_string(), serde_json::json!([dataset])),
            ("source_refs".to_string(), serde_json::json!([dataset])),
            ("proof_ids".to_string(), serde_json::json!([])),
            ("contradiction_ids".to_string(), serde_json::json!([])),
            ("target".to_string(), serde_json::json!(target.target)),
            ("rule".to_string(), serde_json::json!(rule)),
            (
                "skipped_proposed".to_string(),
                serde_json::json!(skipped_proposed),
            ),
            ("incident_ids".to_string(), serde_json::json!(incident_ids)),
        ]);
        for (name, value) in outcome {
            row.insert(name.to_string(), value);
        }
        row
    };
    let mut rows: Vec<BTreeMap<String, Value>> = scores
        .iter()
        .map(|(evaluation, failures)| {
            row(
                &evaluation.score.rule,
                vec![
                    ("value", serde_json::json!(evaluation.score.value)),
                    ("passed", serde_json::json!(evaluation.score.passed)),
                    ("consecutive_failures", serde_json::json!(failures)),
                    (
                        "query_digest",
                        serde_json::json!(evaluation.score.query_digest),
                    ),
                    (
                        "rows_checked",
                        serde_json::json!(evaluation.score.rows_checked),
                    ),
                    (
                        "rows_failed",
                        serde_json::json!(evaluation.score.rows_failed),
                    ),
                    ("checker", serde_json::json!(evaluation.score.checker)),
                    ("code", Value::Null),
                ],
            )
        })
        .collect();
    rows.extend(unscored.iter().map(|unscored| {
        row(
            &unscored.rule,
            vec![
                ("value", Value::Null),
                ("passed", Value::Null),
                ("consecutive_failures", Value::Null),
                ("query_digest", Value::Null),
                ("rows_checked", Value::Null),
                ("rows_failed", Value::Null),
                ("checker", Value::Null),
                ("code", serde_json::json!(unscored.code)),
            ],
        )
    }));
    if rows.is_empty() {
        rows.push(row(
            "",
            vec![
                ("value", Value::Null),
                ("passed", Value::Null),
                ("consecutive_failures", Value::Null),
                ("query_digest", Value::Null),
                ("rows_checked", Value::Null),
                ("rows_failed", Value::Null),
                ("checker", Value::Null),
                ("code", Value::Null),
            ],
        ));
    }
    TypedJobResult::new(
        [
            ("id", "string", false),
            ("kind", "string", false),
            ("confidence", "float64", false),
            ("evidence_refs", "list<string>", false),
            ("source_refs", "list<string>", false),
            ("proof_ids", "list<string>", false),
            ("contradiction_ids", "list<string>", false),
            ("target", "string", false),
            ("rule", "string", false),
            ("skipped_proposed", "int64", false),
            ("incident_ids", "list<string>", false),
            ("value", "float64", true),
            ("passed", "bool", true),
            ("consecutive_failures", "int64", true),
            ("query_digest", "string", true),
            ("rows_checked", "int64", true),
            ("rows_failed", "int64", true),
            ("checker", "string", true),
            ("code", "string", true),
        ]
        .into_iter()
        .map(|(name, logical_type, nullable)| ResultColumn {
            name: name.to_string(),
            logical_type: logical_type.to_string(),
            nullable,
        })
        .collect(),
        rows,
        vec![dataset],
        Vec::new(),
        None,
        None,
        reproducibility_manifest(&job.input_snapshot, &job.algo, &job.policy),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use {
        medulla_catalog_source_types::quality::QualityDimension,
        medulla_catalog_source_types::quality::QualitySeverity,
    };

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R762.6
    #[test]
    fn a_hundred_sql_rules_are_one_statement_that_scans_the_target_once() {
        let predicates: Vec<String> = (0..100).map(|n| format!("v >= {n}")).collect();
        let refs: Vec<&str> = predicates.iter().map(String::as_str).collect();
        let statement = batch_statement("q100", &refs);
        // The dataset is read by exactly one scan: one FROM for all hundred rules.
        assert_eq!(statement.matches(" FROM ").count(), 1);
        assert_eq!(statement.matches("COUNT(*) FILTER (WHERE").count(), 100);
        assert!(statement.starts_with("SELECT COUNT(*) AS rows_checked, "));
        assert!(statement.ends_with(" FROM q100"));
        // The row of that scan yields one measurement per rule.
        let mut row = vec![serde_json::json!(1000)];
        row.extend((0..100).map(|n| serde_json::json!(1000 - n)));
        let measured = batch_measurements(&row, 100).unwrap();
        assert_eq!(measured.len(), 100);
        assert!(matches!(
            measured[7],
            Measurement::Rows {
                checked: 1000,
                failed: 7
            }
        ));
    }

    fn target() -> QualityTarget {
        QualityTarget {
            target: "orders".into(),
            tenant_scope: "scope".into(),
            tenant: "acme".into(),
            agent: "agent-1".into(),
        }
    }

    fn rule_node(tenant: &str, target: &str, state: RuleState, failures: u32) -> Vec<u8> {
        let rule = QualityRule {
            id: "r1".into(),
            target: target.into(),
            dimension: QualityDimension::Completeness,
            expression: "email IS NOT NULL".into(),
            threshold: 0.9,
            severity: QualitySeverity::Critical,
        };
        rmp_serde::to_vec_named(&serde_json::json!({
            "type": QUALITY_RULE_LABEL,
            RULE_BODY_PROPERTY: serde_json::to_string(&rule).unwrap(),
            RULE_STATE_PROPERTY: serde_json::to_value(&state).unwrap(),
            RULE_FAILURES_PROPERTY: failures,
            "tenant_id": tenant,
        }))
        .unwrap()
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R762.3
    #[test]
    fn only_the_tenants_rules_on_the_target_load_and_proposed_ones_are_counted() {
        let approved = RuleState::Approved {
            approver: "steward".into(),
        };
        let (rule, active) = stored_rule(
            "n1".into(),
            &rule_node("acme", "orders", approved.clone(), 2),
            &target(),
        )
        .unwrap();
        assert!(active);
        assert_eq!(rule.failures, 2);
        let (_, active) = stored_rule(
            "n2".into(),
            &rule_node("acme", "orders", RuleState::Proposed, 0),
            &target(),
        )
        .unwrap();
        assert!(!active);
        assert!(stored_rule(
            "n3".into(),
            &rule_node("globex", "orders", approved.clone(), 0),
            &target()
        )
        .is_none());
        assert!(stored_rule(
            "n4".into(),
            &rule_node("acme", "customers", approved, 0),
            &target()
        )
        .is_none());
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R762.3
    #[test]
    fn the_third_failure_opens_one_incident_in_the_same_batch() {
        let core = medulla_graph_core::graph::GraphCore::new();
        let approved = RuleState::Approved {
            approver: "steward".into(),
        };
        let (stored, _) = stored_rule(
            "n1".into(),
            &rule_node("acme", "orders", approved, 2),
            &target(),
        )
        .unwrap();
        let compiled = compile_rule(&stored.rule).unwrap();
        let failing = evaluate_rule(
            &stored.rule,
            &compiled,
            Measurement::Rows {
                checked: 10,
                failed: 5,
            },
            7,
        );
        let outcome = quality_outcome(
            &core,
            &target(),
            std::slice::from_ref(&stored),
            vec![failing],
            &[],
            7,
        )
        .unwrap();
        assert_eq!(outcome.scores[0].1, 3);
        assert_eq!(outcome.incident_ids.len(), 1);
        let incident_nodes = outcome
            .methods
            .iter()
            .filter(|method| matches!(method, Method::AddNode { node_id, .. } if node_id == &outcome.incident_ids[0]))
            .count();
        assert_eq!(incident_nodes, 1);
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R762.9
    #[test]
    fn a_time_ordered_cursor_has_a_lag_and_any_other_cursor_is_unavailable() {
        let cursor = |position| ChangeCursor {
            source: "orders_feed".into(),
            partition: String::new(),
            position,
            expected_previous: None,
        };
        assert_eq!(
            cursor_lag(Some(&cursor(CursorPosition::TimestampMillis(1_000))), 4_000),
            Ok(3_000)
        );
        // A source clock ahead of the engine is no lag, never a negative one.
        assert_eq!(
            cursor_lag(Some(&cursor(CursorPosition::TimestampMillis(9_000))), 4_000),
            Ok(0)
        );
        for unavailable in [
            cursor_lag(Some(&cursor(CursorPosition::Sequence(7))), 4_000),
            cursor_lag(None, 4_000),
        ] {
            assert!(unavailable
                .unwrap_err()
                .starts_with("QUALITY_MEASURE_UNAVAILABLE:"));
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R762.9
    #[cfg(feature = "shacl")]
    #[test]
    fn a_shape_iri_projects_nodes_under_its_own_namespace() {
        assert_eq!(
            shape_namespace("https://knuckles-team.github.io/ontology/quality#CustomerShape"),
            "https://knuckles-team.github.io/ontology/quality#"
        );
        assert_eq!(
            shape_namespace("https://example.org/shapes/Customer"),
            "https://example.org/shapes/"
        );
        assert_eq!(shape_namespace("urn:shape:Customer"), "urn:shape:");
    }
    // spec: MEDULLA-TYPED-PACKS-R805.3
    #[test]
    fn a_broken_contract_writes_an_observation_node_and_an_incident_reading() {
        use {
            medulla_catalog_source_types::data_product::DataContract,
            medulla_catalog_source_types::data_product::DataProduct,
        };
        let core = medulla_graph_core::graph::GraphCore::new();
        let product = DataProduct {
            id: "orders".into(),
            owner: "alice".into(),
            version: "1.0.0".into(),
            datasets: vec!["ds-1".into()],
            terms: Vec::new(),
            ports: Vec::new(),
        };
        let contract = DataContract {
            product: "orders".into(),
            schema_digest: format!("sha256:{}", "0".repeat(64)),
            quality_rules: Vec::new(),
            freshness_s: 60,
        };
        let broken = product_violations(&core, "acme", &product, &contract, &[], Some(120_000), 9);
        assert_eq!(
            broken.len(),
            2,
            "freshness is broken and the missing schema digest is unverifiable"
        );
        assert_eq!(broken[0].violation.promise, ContractPromise::Freshness);
        assert_eq!(broken[0].violation.observed, "120");
        assert_eq!(
            broken[1].violation.promise,
            ContractPromise::Unverifiable {
                of: "schema".into()
            }
        );
        let unseen = product_violations(&core, "acme", &product, &contract, &[], None, 9);
        assert_eq!(
            unseen
                .iter()
                .map(|b| b.violation.promise.clone())
                .collect::<Vec<_>>(),
            vec![
                ContractPromise::Unverifiable {
                    of: "schema".into()
                },
                ContractPromise::Unverifiable {
                    of: "freshness".into()
                },
            ]
        );
        let outcome = quality_outcome(&core, &target(), &[], Vec::new(), &broken, 9).unwrap();
        assert_eq!(outcome.incident_ids.len(), 1);
        let violation_nodes = outcome
            .methods
            .iter()
            .filter(|method| {
                matches!(method, Method::AddNode { properties_msgpack, .. }
                if medulla_types::msgpack::decode_property_value(properties_msgpack)
                    .ok()
                    .and_then(|node| node.get("type").and_then(Value::as_str).map(str::to_string))
                    == Some(CONTRACT_VIOLATION_LABEL.to_string()))
            })
            .count();
        assert_eq!(violation_nodes, 2);
    }
}
