//! Mandatory graph-scoped SHACL integrity enforcement.
//!
//! The validated Turtle source is authoritative graph control state in
//! [`GraphCore`]. It therefore participates in the same staged MutationBatch,
//! redb transaction, recovery image, and Raft snapshot as the rows it governs.
//! This module only compiles that source into medulla-shacl's native guard at the
//! write boundary; it owns no process-global or pre-commit policy mirror.
//!
//! [`check_native_write`] (W4.13) extends the same registered policy to direct
//! property-graph writes (Cypher / native `GraphCore` mutations), gated by the
//! `MEDULLA_ICV_NATIVE_WRITES` env var. It is a TWO-level opt-in — the
//! process-wide gate, AND the graph's authoritative schema-source set — and
//! deliberately NOT fail-closed like the RDF path: a graph that never
//! registered a policy is simply not opted in, so its native writes are
//! unaffected either way.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, OnceLock};

use medulla_rdf::guard::{GuardRejection, WriteGuard};
use medulla_rdf::oxrdf::{Graph, NamedOrBlankNode, Term, Triple};
use medulla_shacl::policy::{IcvPolicy, IcvPolicyRegistry};

use medulla_graph_core::graph::GraphCore;
use medulla_graph_schema_sources::GraphSchemaSource;
use medulla_graph_schema_sources::SchemaSourceOrigin;
use medulla_graph_schema_sources::OPERATOR_SOURCE_ID;

use medulla_graph_schema_sources::IcvMode;

/// The node type of one record of a graph's violation log (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
pub const ICV_VIOLATION_LABEL: &str = "IcvViolation";
/// Id prefix of a violation-log node: engine bookkeeping, never exported as RDF.
pub const ICV_VIOLATION_ID_PREFIX: &str = "__icv_violation__:";

/// The mode of the graph's operator policy; `Enforce` when none is configured.
pub fn icv_mode(core: &GraphCore) -> IcvMode {
    core.schema_sources()
        .dynamic
        .get(OPERATOR_SOURCE_ID)
        .map(|source| source.icv_mode)
        .unwrap_or_default()
}

fn violation_seq(id: &str) -> Option<u64> {
    id.strip_prefix(ICV_VIOLATION_ID_PREFIX)?.parse().ok()
}

/// The shape a violation names. A property shape is an anonymous node of the shapes graph, so
/// the log names the declared shape that holds it (`sh:property`), which a reader can find.
fn declared_shape(policy: &IcvPolicy, shape: &str) -> String {
    const SH_PROPERTY: &str = "http://www.w3.org/ns/shacl#property";
    let mut current = shape.to_string();
    for _ in 0..8 {
        if !current.starts_with("_:") {
            break;
        }
        let parent = policy
            .shapes
            .iter()
            .find(|triple| {
                triple.predicate.as_str() == SH_PROPERTY && triple.object.to_string() == current
            })
            .map(|triple| triple.subject.to_string());
        match parent {
            Some(parent) => current = parent,
            None => break,
        }
    }
    current
}

/// The change one accepted write makes to the graph's violation log
/// (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
#[derive(Debug, Default)]
pub struct ViolationLog {
    /// The records to write: node id and properties.
    pub added: Vec<(String, Vec<u8>)>,
    /// The oldest records, dropped beyond the log's bound.
    pub dropped: Vec<String>,
}

impl ViolationLog {
    /// Write the change to `core`: committed one-shot writes, because the log is read back by
    /// label and the label index must not serve a stale answer.
    pub fn apply(self, core: &GraphCore) {
        for (id, record) in self.added {
            core.put_node(id, record);
        }
        if self.dropped.is_empty() {
            return;
        }
        for id in self.dropped {
            core.remove_node(id);
        }
        core.mark_dirty();
    }
}

/// The log change that appends the introduced violations to the one log the cores of `held` hold
/// together and drops the oldest records beyond the bound (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
fn violation_log(
    held: &[&GraphCore],
    policy: &IcvPolicy,
    introduced: &[medulla_shacl::icv::IcvViolation],
) -> ViolationLog {
    let mut log = ViolationLog::default();
    if introduced.is_empty() {
        return log;
    }
    let max =
        usize::try_from(medulla_server_api_knob_config::knob_config::knobs().icv_violation_log_max)
            .unwrap_or(usize::MAX);
    let mut seqs: std::collections::BTreeSet<u64> = held
        .iter()
        .flat_map(|core| core.get_nodes_by_label(ICV_VIOLATION_LABEL, 0))
        .filter_map(|(id, _)| violation_seq(&id))
        .collect();
    let mut next = seqs.last().map_or(0, |last| last + 1);
    for violation in introduced {
        let result = &violation.result;
        let message = result
            .message
            .clone()
            .unwrap_or_else(|| result.constraint_component.clone());
        let record = serde_json::json!({
            "type": ICV_VIOLATION_LABEL,
            "seq": next,
            "focus_node": result.focus_node,
            "shape": declared_shape(policy, &result.source_shape),
            "message": message,
            "batch_id": "",
        });
        if let Ok(blob) = rmp_serde::to_vec_named(&record) {
            log.added
                .push((format!("{ICV_VIOLATION_ID_PREFIX}{next:020}"), blob));
            seqs.insert(next);
            next += 1;
        }
    }
    let excess = seqs.len().saturating_sub(max.max(1));
    for seq in seqs.into_iter().take(excess) {
        let id = format!("{ICV_VIOLATION_ID_PREFIX}{seq:020}");
        // One write can introduce more records than the log holds.
        match log.added.iter().position(|(added, _)| *added == id) {
            Some(position) => drop(log.added.remove(position)),
            None => log.dropped.push(id),
        }
    }
    log
}

/// The newest `limit` records of the graph's violation log, newest first
/// (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
pub fn icv_violations(
    core: &GraphCore,
    limit: usize,
) -> Vec<medulla_query_types::rdf_report::IcvViolationRecord> {
    use medulla_query_types::rdf_report::IcvViolationRecord;
    let mut records: Vec<IcvViolationRecord> = core
        .get_nodes_by_label(ICV_VIOLATION_LABEL, 0)
        .into_iter()
        .filter_map(|(id, blob)| {
            let seq = violation_seq(&id)?;
            let value = medulla_types::msgpack::decode_property_value(&blob).ok()?;
            let text = |key: &str| {
                value
                    .get(key)
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            Some(IcvViolationRecord {
                seq,
                focus_node: text("focus_node"),
                shape: text("shape"),
                message: text("message"),
                batch_id: text("batch_id"),
            })
        })
        .collect();
    records.sort_by_key(|r| std::cmp::Reverse(r.seq));
    records.truncate(limit);
    records
}

/// Stage the policy, in one of the modes `enforce`, `record` or `none`
/// (MEDULLA-UNIFIED-DATA-PLANE-R794.1), on the request graph. The optional wire
/// target is an assertion, not an alternate route: cross-graph configuration
/// must be dispatched and authorized against that graph explicitly.
pub fn configure(
    core: &GraphCore,
    request_graph: &str,
    graph: Option<&str>,
    mode: &str,
    shapes_ttl: &str,
) -> Result<(), String> {
    configure_policy(core, request_graph, graph, mode, false, shapes_ttl)
}

/// [`configure`] with the `inferences` flag of the policy (MEDULLA-UNIFIED-DATA-PLANE-R796.1):
/// when set, the commit-time check runs over the graph's entailments.
pub fn configure_policy(
    core: &GraphCore,
    request_graph: &str,
    graph: Option<&str>,
    mode: &str,
    inferences: bool,
    shapes_ttl: &str,
) -> Result<(), String> {
    if request_graph.trim().is_empty() {
        return Err("IcvConfigure: request graph must not be empty".to_string());
    }
    if graph.is_some_and(|target| target != request_graph) {
        return Err(
            "IcvConfigure: target graph must match the authorized request graph".to_string(),
        );
    }
    let mode = IcvMode::parse(mode)?;
    if shapes_ttl.trim().is_empty() {
        return Err("IcvConfigure: a non-empty `shapes_ttl` is required".to_string());
    }
    let mut sources = (*core.schema_sources()).clone();
    sources.attach_dynamic(
        OPERATOR_SOURCE_ID.to_string(),
        GraphSchemaSource::new(
            SchemaSourceOrigin::Operator,
            Some(Arc::from(shapes_ttl)),
            None,
            0,
        )?,
    )?;
    // The mode is policy state even when the shapes document is unchanged.
    if let Some(operator) = sources.dynamic.get_mut(OPERATOR_SOURCE_ID) {
        operator.icv_mode = mode;
        operator.icv_inferences = inferences;
    }
    crate::schema_compose::validate_and_compose(&sources)
        .map_err(|error| format!("IcvConfigure: {error}"))?;
    core.install_schema_sources(Arc::new(sources));
    Ok(())
}

enum PolicyAuthority<'a> {
    Single(&'a GraphCore),
    Routed(&'a HashMap<String, Arc<GraphCore>>),
}

/// A derived write guard backed exclusively by authoritative graph images.
/// `Single` is used by graph-scoped RPC mutation staging; `Routed` follows the
/// SPARQL endpoint store's `"" = default graph` convention.
pub struct CoreIcvGuard<'a> {
    authority: PolicyAuthority<'a>,
    /// The resolved freshness of each graph's entailments, keyed by graph name (`""` is the
    /// default graph). A graph whose policy asks for inferences and that has no entry here is
    /// refused: the freshness is read by the caller, never assumed.
    entailments: HashMap<String, EntailmentFreshness>,
    /// The nodes (`<iri>` / `_:label`) a write touches, when the caller handed the guard only
    /// their one-hop neighbourhood as `base`: entailments then come from those nodes alone,
    /// so the check costs the batch, never the graph (MEDULLA-TYPED-PACKS-R051.2).
    focus: Option<Vec<String>>,
    /// The cores that hold the violation log the write continues, when it is not the judged one.
    log: Option<&'a [&'a GraphCore]>,
}

/// Whether the graph's materialized entailments may be read by a commit-time check
/// (MEDULLA-UNIFIED-DATA-PLANE-R796.1). `Stale` entailments are never used: the write is
/// evaluated over the asserted triples and a refusal says `entailments stale`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntailmentFreshness {
    /// The entailments match the graph (the materialization status is `Fresh`).
    Fresh,
    /// The materialization status is `Stale`.
    Stale,
}

impl<'a> CoreIcvGuard<'a> {
    pub fn single(core: &'a GraphCore) -> Self {
        Self {
            authority: PolicyAuthority::Single(core),
            entailments: HashMap::new(),
            focus: None,
            log: None,
        }
    }

    /// The same guard reading entailments from `focus` alone; `base` is then the
    /// neighbourhood of those nodes, not the graph.
    pub fn with_focus(mut self, focus: Vec<String>) -> Self {
        self.focus = Some(focus);
        self
    }

    /// The same guard continuing the violation log the cores of `held` hold together.
    pub fn with_log(mut self, held: &'a [&'a GraphCore]) -> Self {
        self.log = Some(held);
        self
    }

    /// The same guard with the resolved freshness of `graph`'s entailments
    /// (MEDULLA-UNIFIED-DATA-PLANE-R796.1); `None` names the default graph.
    pub fn with_entailments(
        mut self,
        graph: Option<&str>,
        entailments: EntailmentFreshness,
    ) -> Self {
        self.entailments
            .insert(graph.unwrap_or("").to_string(), entailments);
        self
    }

    pub fn routed(graphs: &'a HashMap<String, Arc<GraphCore>>) -> Self {
        Self {
            authority: PolicyAuthority::Routed(graphs),
            entailments: HashMap::new(),
            focus: None,
            log: None,
        }
    }

    fn resolve(&self, graph: Option<&str>) -> Option<&GraphCore> {
        match &self.authority {
            PolicyAuthority::Single(core) => Some(*core),
            PolicyAuthority::Routed(graphs) => graphs.get(graph.unwrap_or("")).map(Arc::as_ref),
        }
    }
}

impl WriteGuard for CoreIcvGuard<'_> {
    fn check_graph(
        &self,
        graph: Option<&str>,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
    ) -> Result<(), GuardRejection> {
        let log = self.judge(graph, base, additions, removals)?;
        if let Some(core) = self.resolve(graph) {
            log.apply(core);
        }
        Ok(())
    }
}

impl CoreIcvGuard<'_> {
    /// Refuse the change, or return its records in the violation log: in `Record` every
    /// violation the change introduces, in `Enforce` the ones whose shape only warns
    /// (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
    fn judge(
        &self,
        graph: Option<&str>,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
    ) -> Result<ViolationLog, GuardRejection> {
        let Some(core) = self.resolve(graph) else {
            return Err(GuardRejection {
                graph: graph.map(str::to_string),
                message: "MEDULLA-KG.ontology.rdf-update-guard: graph authority is not loaded"
                    .to_string(),
                details: serde_json::json!({"reason": "graph_authority_required"}),
            });
        };
        let own = [core];
        let held = self.log.unwrap_or(&own);
        let mode = icv_mode(core);
        if mode == IcvMode::None {
            return Ok(ViolationLog::default());
        }
        let policy = compiled_policy(core).map_err(|_| GuardRejection {
            graph: graph.map(str::to_string),
            message:
                "MEDULLA-KG.ontology.rdf-update-guard: authoritative integrity policy is invalid"
                    .to_string(),
            details: serde_json::json!({"reason": "integrity_policy_invalid"}),
        })?;
        // A class a resource serves resolves against the composed schema, the one schema
        // authority (MEDULLA-TYPED-PACKS-R106.4), so its typing joins the checked additions.
        let typings = composed_class_typings(core, additions);
        let checked: std::borrow::Cow<'_, [Triple]> = if typings.is_empty() {
            std::borrow::Cow::Borrowed(additions)
        } else {
            std::borrow::Cow::Owned(additions.iter().cloned().chain(typings).collect())
        };
        // A policy that asks for inferences is checked over the entailed post-state unless the
        // materialization is stale (MEDULLA-UNIFIED-DATA-PLANE-R796.1).
        let wants_inferences = icv_inferences(core);
        let freshness = if wants_inferences {
            Some(
                self.entailments
                    .get(graph.unwrap_or(""))
                    .copied()
                    .ok_or_else(|| GuardRejection {
                        graph: graph.map(str::to_string),
                        message: "MEDULLA-KG.ontology.rdf-update-guard: the freshness of the graph's entailments was not resolved"
                            .to_string(),
                        details: serde_json::json!({"reason": "entailment_freshness_unresolved"}),
                    })?,
            )
        } else {
            None
        };
        let stale = freshness == Some(EntailmentFreshness::Stale);
        let entailed = if wants_inferences && !stale {
            match &self.focus {
                Some(focus) => entailed_over(
                    focus.iter().filter_map(|id| {
                        core.get_node_properties(id).map(|blob| (id.clone(), blob))
                    }),
                    base,
                    &checked,
                    removals,
                ),
                None => entailed_triples(core, base, &checked, removals),
            }
        } else {
            Vec::new()
        };
        if mode == IcvMode::Record {
            let check = policy
                .check_with_inferences(base, &checked, removals, &entailed)
                .map_err(|error| GuardRejection {
                    graph: graph.map(str::to_string),
                    message: format!(
                        "MEDULLA-KG.ontology.rdf-update-guard: integrity policy could not be evaluated: {error}"
                    ),
                    details: serde_json::json!({"reason": "integrity_policy_unevaluable"}),
                })?;
            return Ok(violation_log(held, &policy, &check.introduced));
        }
        let registry = IcvPolicyRegistry::new().with(graph, policy);
        let warned = registry
            .check_graph_inferred(graph, base, &checked, removals, &entailed)
            .map_err(|rejection| {
                object_model_refusal(match registry.policy(graph) {
                    Some(policy) => resolve_source_shapes(policy, rejection),
                    None => rejection,
                })
            })
            .map_err(|rejection| name_first_violation(rejection, additions, removals))
            .map_err(|mut rejection| {
                if stale {
                    rejection.message.push_str(" (entailments stale)");
                }
                rejection
            })?;
        Ok(registry
            .policy(graph)
            .map(|policy| violation_log(held, policy, &warned))
            .unwrap_or_default())
    }
}

/// The freshness of `graph`'s entailments for one guarded write (MEDULLA-UNIFIED-DATA-PLANE-R796.1).
///
/// A policy that does not ask for inferences never reads them, so no status is read. A policy
/// that does reads the materialization status through the installed entailment authority,
/// and a build with none installed, or a failed read, refuses the write.
pub async fn resolve_entailments(
    state: &Arc<tokio::sync::RwLock<crate::state::ServerState>>,
    core: &GraphCore,
    graph: &str,
) -> Result<EntailmentFreshness, String> {
    if !icv_inferences(core) {
        return Ok(EntailmentFreshness::Fresh);
    }
    let (authority, persist_dir) = {
        let current = state.read().await;
        (
            current.seams.entailments.get().cloned(),
            current.persist_dir.clone(),
        )
    };
    let Some(authority) = authority else {
        return Err(crate::api::entailment_authority::ENTAILMENT_AUTHORITY_MISSING.to_string());
    };
    let stale = authority.is_stale(persist_dir.as_deref(), graph).await?;
    Ok(if stale {
        EntailmentFreshness::Stale
    } else {
        EntailmentFreshness::Fresh
    })
}

/// Whether the operator policy of the graph asks for the commit-time check to run over the
/// graph's entailments (MEDULLA-UNIFIED-DATA-PLANE-R796.1).
pub fn icv_inferences(core: &GraphCore) -> bool {
    core.schema_sources()
        .dynamic
        .get(OPERATOR_SOURCE_ID)
        .is_some_and(|source| source.icv_inferences)
}

const RDFS_SUBCLASS_OF: &str = "http://www.w3.org/2000/01/rdf-schema#subClassOf";

/// The entailments of the post-state (`base` minus `removals` plus `additions`)
/// (MEDULLA-UNIFIED-DATA-PLANE-R796.1): the `rdf:type` closure over `rdfs:subClassOf`, and the
/// classes and links a reasoning pass stored on the graph's nodes under
/// `inference_keys::INFERRED_TYPES_KEY` and `INFERRED_LINKS_KEY`, the set served SPARQL reads.
fn entailed_triples(
    core: &GraphCore,
    base: &Graph,
    additions: &[Triple],
    removals: &[Triple],
) -> Vec<Triple> {
    entailed_over(core.get_nodes().into_iter(), base, additions, removals)
}

/// [`entailed_triples`] restricted to the stored entailments of the `focus` nodes (each a node id,
/// `<iri>`): the entailed view a batch admission reads without scanning the graph
/// (MEDULLA-INGEST-WORKER-R921.3). It is the same function, so admission adds no second
/// entailment path.
pub fn entailed_triples_for(
    core: &GraphCore,
    focus: &[String],
    base: &Graph,
    additions: &[Triple],
) -> Vec<Triple> {
    let nodes = focus
        .iter()
        .filter_map(|id| core.get_node_properties(id).map(|blob| (id.clone(), blob)))
        .collect::<Vec<_>>();
    entailed_over(nodes.into_iter(), base, additions, &[])
}

/// How many entailed triples the graph stores on the `focus` nodes (each `<iri>`): the classes and
/// links a reasoning pass attached to them (MEDULLA-INGEST-WORKER-R921.8).
pub fn stored_entailment_count(core: &GraphCore, focus: &[String]) -> u64 {
    entailed_triples_for(core, focus, &Graph::new(), &[]).len() as u64
}

fn entailed_over(
    nodes: impl Iterator<Item = (String, Vec<u8>)>,
    base: &Graph,
    additions: &[Triple],
    removals: &[Triple],
) -> Vec<Triple> {
    use medulla_graph_core::inference_keys::{INFERRED_LINKS_KEY, INFERRED_TYPES_KEY};
    use medulla_rdf::oxrdf::NamedNode;

    let removed: HashSet<&Triple> = removals.iter().collect();
    let post: Vec<Triple> = base
        .iter()
        .map(|triple| triple.into_owned())
        .filter(|triple| !removed.contains(triple))
        .chain(additions.iter().cloned())
        .collect();
    let mut supers: HashMap<&str, Vec<&str>> = HashMap::new();
    for triple in &post {
        if triple.predicate.as_str() != RDFS_SUBCLASS_OF {
            continue;
        }
        if let (NamedOrBlankNode::NamedNode(sub), Term::NamedNode(sup)) =
            (&triple.subject, &triple.object)
        {
            supers.entry(sub.as_str()).or_default().push(sup.as_str());
        }
    }
    let mut out = Vec::new();
    let rdf_type = NamedNode::new_unchecked(RDF_TYPE);
    for triple in &post {
        if triple.predicate.as_str() != RDF_TYPE {
            continue;
        }
        let Term::NamedNode(class) = &triple.object else {
            continue;
        };
        let mut seen: HashSet<&str> = HashSet::new();
        let mut pending = vec![class.as_str()];
        while let Some(current) = pending.pop() {
            for &sup in supers.get(current).into_iter().flatten() {
                if seen.insert(sup) {
                    pending.push(sup);
                    out.push(Triple::new(
                        triple.subject.clone(),
                        rdf_type.clone(),
                        NamedNode::new_unchecked(sup),
                    ));
                }
            }
        }
    }
    let iri = |text: &str| NamedNode::new(text.trim_matches(['<', '>'])).ok();
    for (id, blob) in nodes {
        let Some(subject) = iri(&id) else { continue };
        let Ok(serde_json::Value::Object(props)) =
            medulla_types::msgpack::decode_property_value(&blob)
        else {
            continue;
        };
        for class in props
            .get(INFERRED_TYPES_KEY)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(serde_json::Value::as_str)
        {
            if let Some(class) = iri(class) {
                out.push(Triple::new(subject.clone(), rdf_type.clone(), class));
            }
        }
        for link in props
            .get(INFERRED_LINKS_KEY)
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            let field = |key: &str| link.get(key).and_then(serde_json::Value::as_str);
            if let (Some(predicate), Some(object)) = (
                field("predicate").and_then(iri),
                field("object").and_then(iri),
            ) {
                out.push(Triple::new(subject.clone(), predicate, object));
            }
        }
    }
    out
}

/// The predicate naming the class a catalog resource serves.
const SERVES_CLASS: &str = "https://knuckles-team.github.io/ontology/connector-pack#servesClass";
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL_CLASS: &str = "http://www.w3.org/2002/07/owl#Class";

/// The `owl:Class` typing of every class `additions` serve (`cp:servesClass`) that the graph's
/// composed schema declares, so the one schema authority resolves them.
fn composed_class_typings(core: &GraphCore, additions: &[Triple]) -> Vec<Triple> {
    use medulla_rdf::oxrdf::{NamedOrBlankNode, Term};

    let referenced: HashSet<&str> = additions
        .iter()
        .filter(|triple| triple.predicate.as_str() == SERVES_CLASS)
        .filter_map(|triple| match &triple.object {
            Term::NamedNode(node) => Some(node.as_str()),
            _ => None,
        })
        .collect();
    if referenced.is_empty() {
        return Vec::new();
    }
    let Ok(composed) = crate::schema_compose::validate_and_compose(&core.schema_sources()) else {
        return Vec::new();
    };
    composed
        .ontology
        .iter()
        .filter(|triple| {
            triple.predicate.as_str() == RDF_TYPE
                && matches!(&triple.object, Term::NamedNode(object) if object.as_str() == OWL_CLASS)
                && matches!(&triple.subject, NamedOrBlankNode::NamedNode(subject)
                    if referenced.contains(subject.as_str()))
        })
        .cloned()
        .collect()
}

/// The catalog shapes whose violation has a stable wire code (MEDULLA-TYPED-PACKS-R106.4):
/// the shape IRI and the `ServerErrorCode` token it refuses with.
pub const CATALOG_SHAPE_CODES: &[(&str, &str)] = &[
    (
        "https://knuckles-team.github.io/ontology/catalog#ServesClassShape",
        "UNRESOLVED_REFERENCE",
    ),
    (
        "https://knuckles-team.github.io/ontology/catalog#ResourceConnectorShape",
        "RESOURCE_UNOWNED",
    ),
    (
        "https://knuckles-team.github.io/ontology/catalog#LineageEdgePairShape",
        "LINEAGE_EDGE_UNPAIRED",
    ),
    (
        "https://knuckles-team.github.io/ontology/catalog#LineageEdgeShape",
        "VALUE_CONSTRAINT_VIOLATED",
    ),
    (
        "https://knuckles-team.github.io/ontology/catalog#AnnotationShape",
        "VALUE_CONSTRAINT_VIOLATED",
    ),
];

/// The code a catalog shape refuses with, when it has one.
fn catalog_shape_code(shape: &str) -> Option<&'static str> {
    CATALOG_SHAPE_CODES
        .iter()
        .find(|(iri, _)| *iri == shape)
        .map(|(_, code)| *code)
}

/// A property constraint's result names the anonymous property shape (`_:...`) as its
/// `sh:sourceShape`, while the code table keys on the declared shape IRI: resolve every
/// blank-node source shape to the declared shape that holds it (the violation log's own
/// walk) BEFORE [`object_model_refusal`] consults the table, so a catalog property-shape
/// refusal carries its typed code instead of the uncoded guard text the method boundary
/// masks as INTERNAL (MEDULLA-TYPED-PACKS-R108.12).
fn resolve_source_shapes(policy: &IcvPolicy, rejection: GuardRejection) -> GuardRejection {
    let Some(violations) = rejection.details.as_array() else {
        return rejection;
    };
    let mut resolved = Vec::with_capacity(violations.len());
    for violation in violations {
        let mut entry = violation.clone();
        let anonymous = entry
            .get("source_shape")
            .and_then(serde_json::Value::as_str)
            .is_some_and(|shape| shape.starts_with("_:"));
        if anonymous {
            if let Some(object) = entry.as_object_mut() {
                if let Some(shape) = object
                    .get("source_shape")
                    .and_then(serde_json::Value::as_str)
                    .map(str::to_string)
                {
                    object.insert(
                        "source_shape".to_string(),
                        serde_json::Value::String(declared_shape(policy, &shape)),
                    );
                }
            }
        }
        resolved.push(entry);
    }
    GuardRejection {
        graph: rejection.graph,
        message: rejection.message,
        details: serde_json::Value::Array(resolved),
    }
}

/// Name an object-model violation by its typed code (MEDULLA-TYPED-PACKS-R650.4).
///
/// A violation of a shape the pack's object model compiled to
/// (`OBJECT_MODEL_NS`) refuses as `VALUE_CONSTRAINT_VIOLATED` (a value breaks its
/// value type) or `LINK_CARDINALITY_EXCEEDED` (a node has more links than the
/// cap). The refusal carries the rule (the shape IRI), the property path and the
/// SHA-256 of the offending value; the raw value is never copied
/// (MEDULLA-TYPED-PACKS-R650.5). Any other rejection passes through unchanged.
pub fn object_model_refusal(rejection: GuardRejection) -> GuardRejection {
    use medulla_core_lifecycle::ontology::object_model::OBJECT_MODEL_NS;

    let Some(violations) = rejection.details.as_array() else {
        return rejection;
    };
    let text = |violation: &serde_json::Value, key: &str| -> Option<String> {
        violation
            .get(key)
            .and_then(serde_json::Value::as_str)
            .map(|term| term.trim_matches(['<', '>']).to_string())
    };
    let mut typed = Vec::new();
    for violation in violations {
        let Some(rule) = text(violation, "source_shape")
            .filter(|r| r.starts_with(OBJECT_MODEL_NS) || catalog_shape_code(r).is_some())
        else {
            continue;
        };
        let component = text(violation, "constraint_component").unwrap_or_default();
        let code = if let Some(code) = catalog_shape_code(&rule) {
            code
        } else if component.ends_with("MaxCountConstraintComponent") {
            "LINK_CARDINALITY_EXCEEDED"
        } else if [
            "DatatypeConstraintComponent",
            "PatternConstraintComponent",
            "MinInclusiveConstraintComponent",
            "MaxInclusiveConstraintComponent",
            "MaxLengthConstraintComponent",
            "InConstraintComponent",
        ]
        .iter()
        .any(|suffix| component.ends_with(suffix))
        {
            "VALUE_CONSTRAINT_VIOLATED"
        } else {
            continue;
        };
        let value_digest = violation
            .get("value")
            .and_then(serde_json::Value::as_str)
            .map(|value| {
                medulla_types_contract::contract::Digest256::sha256(value.as_bytes()).to_hex()
            });
        typed.push(serde_json::json!({
            "code": code,
            "rule": rule,
            "path": text(violation, "path"),
            "value_digest": value_digest,
        }));
    }
    let Some(first) = typed.first() else {
        return rejection;
    };
    let message = format!(
        "{}: rule {} on property {}{}{}",
        first["code"].as_str().unwrap_or_default(),
        first["rule"].as_str().unwrap_or_default(),
        first["path"].as_str().unwrap_or("(none)"),
        first["value_digest"]
            .as_str()
            .map(|digest| format!(" value sha256 {digest}"))
            .unwrap_or_default(),
        if typed.len() > 1 {
            format!(" (+{} more)", typed.len() - 1)
        } else {
            String::new()
        },
    );
    GuardRejection {
        graph: rejection.graph,
        message,
        details: serde_json::Value::Array(typed),
    }
}

/// Name the first violation of an integrity refusal in its message, so a caller can act on it
/// (MEDULLA-UNIFIED-DATA-PLANE-R794.3): the declared shape, the property path and the constraint
/// component, and the focus node when the write itself names it. A stored node the write does not
/// name, and every offending value, stay out of the message. A refusal that already leads with a
/// typed code, or lists no violation, passes through unchanged.
fn name_first_violation(
    mut rejection: GuardRejection,
    additions: &[Triple],
    removals: &[Triple],
) -> GuardRejection {
    let Some(violation) = rejection.details.as_array().and_then(|all| all.first()) else {
        return rejection;
    };
    if violation.get("code").is_some() {
        return rejection;
    }
    let text = |key: &str| violation.get(key).and_then(serde_json::Value::as_str);
    let Some(shape) = text("source_shape") else {
        return rejection;
    };
    let mut named = format!(": shape {}", shape.trim_matches(['<', '>']));
    if let Some(path) = text("path") {
        named.push_str(&format!(" on property {}", path.trim_matches(['<', '>'])));
    }
    if let Some(component) = text("constraint_component") {
        let component = component.trim_matches(['<', '>']);
        let local = component
            .rsplit_once('#')
            .map_or(component, |(_, name)| name);
        named.push_str(&format!(" ({local})"));
    }
    let written = |node: &str| {
        additions
            .iter()
            .chain(removals)
            .any(|triple| triple.subject.to_string() == node)
    };
    if let Some(node) = text("focus_node").filter(|node| written(node)) {
        named.push_str(&format!(" for node {}", node.trim_matches(['<', '>'])));
    }
    rejection.message.push_str(&named);
    rejection
}

/// Refuse a `cat:MetricAsset` write whose formula names a glossary term that does not exist or
/// carries a malformed reference (MEDULLA-TYPED-PACKS-R108.11). A reference is written in braces:
/// `{term:<prefLabel>}` resolves by exact, trimmed, case-sensitive `skos:prefLabel` against the
/// `cat:CatalogGlossaryTerm` nodes of the base graph `check_before_write` exports and the additions of the same write
/// (never by node IRI); `{prop:<IRI>}` is an absolute IRI with no whitespace, syntax-checked here
/// and resolved by the UQL evaluation. Any other prefix or an unclosed brace is refused too. The
/// refusal leads with `METRIC_TERM_UNRESOLVED`; a refused batch commits nothing.
fn guard_metric_terms(
    core: &GraphCore,
    base: &[Triple],
    triples: &[Triple],
) -> Result<(), GuardRejection> {
    const PREF_LABEL: &str = "http://www.w3.org/2004/02/skos/core#prefLabel";
    let cat = "https://knuckles-team.github.io/ontology/catalog#";
    let formula_key = format!("{cat}metricFormula");
    let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    let term_class = format!("{cat}CatalogGlossaryTerm");
    let refuse = |detail: String| GuardRejection {
        graph: None,
        message: format!("METRIC_TERM_UNRESOLVED: {detail}"),
        details: serde_json::Value::Null,
    };
    let formulas: Vec<&str> = triples
        .iter()
        .filter(|t| t.predicate.as_str() == formula_key)
        .filter_map(|t| match &t.object {
            Term::Literal(value) => Some(value.value()),
            _ => None,
        })
        .collect();
    if formulas.is_empty() {
        return Ok(());
    }
    // The references of every formula, checked for form before any term lookup.
    let mut wanted: Vec<String> = Vec::new();
    for formula in formulas {
        let mut rest = formula;
        while let Some(open) = rest.find('{') {
            let after = &rest[open + 1..];
            let Some(close) = after.find('}') else {
                return Err(refuse("a reference is not closed".to_string()));
            };
            let reference = &after[..close];
            if let Some(label) = reference.strip_prefix("term:") {
                wanted.push(label.trim().to_string());
            } else if let Some(iri) = reference.strip_prefix("prop:") {
                if iri.chars().any(char::is_whitespace)
                    || medulla_rdf::oxrdf::NamedNode::new(iri).is_err()
                {
                    return Err(refuse(format!("`{{prop:{iri}}}` is not an absolute IRI")));
                }
            } else {
                return Err(refuse(format!(
                    "`{{{reference}}}` is not a term or property reference"
                )));
            }
            rest = &after[close + 1..];
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let mut known: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
    // Terms in the same write.
    let term_subjects: std::collections::HashSet<&NamedOrBlankNode> = base
        .iter()
        .chain(triples)
        .filter(|t| {
            t.predicate.as_str() == rdf_type
                && matches!(&t.object, Term::NamedNode(class) if class.as_str() == term_class)
        })
        .map(|t| &t.subject)
        .collect();
    for triple in base.iter().chain(triples) {
        if triple.predicate.as_str() == PREF_LABEL && term_subjects.contains(&triple.subject) {
            if let Term::Literal(value) = &triple.object {
                known.insert(value.value().trim().to_string());
            }
        }
    }
    // Terms already in the graph.
    for label in [term_class.clone(), format!("<{term_class}>")] {
        for (_, bytes) in core.get_nodes_by_label(&label, 0) {
            let Ok(serde_json::Value::Object(node)) =
                medulla_types::msgpack::decode_property_value(&bytes)
            else {
                continue;
            };
            for key in [PREF_LABEL, "prefLabel"] {
                match node.get(key) {
                    Some(serde_json::Value::String(text)) => {
                        known.insert(text.trim().to_string());
                    }
                    Some(serde_json::Value::Array(values)) => {
                        known.extend(
                            values
                                .iter()
                                .filter_map(|v| v.as_str())
                                .map(|t| t.trim().to_string()),
                        );
                    }
                    _ => {}
                }
            }
        }
    }
    match wanted.iter().find(|label| !known.contains(*label)) {
        Some(label) => Err(refuse(format!(
            "no glossary term has the preferred label `{label}`"
        ))),
        None => Ok(()),
    }
}

/// Enforce the policy on a direct property-graph RDF write. Export failure and
/// absent/invalid policy are hard rejections before any live mutation occurs.
/// `entailments` is the freshness of the graph's entailments, read from the materialization
/// status by the caller through [`resolve_entailments`] (MEDULLA-UNIFIED-DATA-PLANE-R796.1).
pub fn check_before_write(
    core: &Arc<GraphCore>,
    graph_name: &str,
    additions: &[Triple],
    removals: &[Triple],
    entailments: EntailmentFreshness,
) -> Result<(), GuardRejection> {
    check_before_write_logged(
        core,
        &[core.as_ref()],
        graph_name,
        additions,
        removals,
        entailments,
    )
    .map(|log| log.apply(core))
}

/// [`check_before_write`] for a write that commits rows of its own: the change to the violation
/// log is returned, so it commits with them (MEDULLA-UNIFIED-DATA-PLANE-R794.1). `held` names the
/// cores that hold the log so far: the serving graph and the rows staged before this change.
pub fn check_before_write_logged(
    core: &Arc<GraphCore>,
    held: &[&GraphCore],
    graph_name: &str,
    additions: &[Triple],
    removals: &[Triple],
    entailments: EntailmentFreshness,
) -> Result<ViolationLog, GuardRejection> {
    // The write reads the neighbourhood its policy can reach from the nodes it names, and the
    // whole graph when the policy reaches without bound (MEDULLA-TYPED-PACKS-R051.2). A
    // policy that cannot be composed has no radius: the guard below refuses it as it always did.
    let radius = match compiled_radius(core, graph_name) {
        Ok(radius) => radius,
        Err(_) => medulla_shacl::radius::FocusRadius::Unbounded,
    };
    let read_error = |error: String| {
        GuardRejection {
        graph: Some(graph_name.to_string()),
        message: format!(
            "MEDULLA-KG.ontology.rdf-update-guard: could not read the base graph to evaluate ICV: {error}"
        ),
        details: serde_json::Value::Null,
    }
    };
    let (exported, focus) = match radius {
        medulla_shacl::radius::FocusRadius::Bounded(hops) => {
            let focus = medulla_rdf::mapping::expand_write_focus(
                core,
                &write_focus(additions, removals),
                &write_classes(additions, removals),
                hops,
            );
            let exported =
                medulla_rdf::mapping::export_focus_triples(core, &focus).map_err(read_error)?;
            (exported, Some(focus.into_ids()))
        }
        medulla_shacl::radius::FocusRadius::Unbounded => (
            medulla_rdf::mapping::export_triples(core, graph_name).map_err(read_error)?,
            None,
        ),
    };
    guard_metric_terms(core.as_ref(), &exported, additions)?;
    let mut base = Graph::new();
    for triple in &exported {
        base.insert(triple);
    }
    let guard = CoreIcvGuard::single(core.as_ref())
        .with_log(held)
        .with_entailments(Some(graph_name), entailments);
    let guard = match focus {
        Some(focus) => guard.with_focus(focus),
        None => guard,
    };
    guard.judge(Some(graph_name), &base, additions, removals)
}

/// The node ids (`<iri>` / `_:label`) a write names as subject, or as object of any predicate
/// but `rdf:type`: a class a write only types a node with is one of [`write_classes`].
pub fn write_focus(additions: &[Triple], removals: &[Triple]) -> Vec<String> {
    let mut focus = std::collections::BTreeSet::new();
    for triple in additions.iter().chain(removals) {
        match &triple.subject {
            NamedOrBlankNode::NamedNode(node) => focus.insert(format!("<{}>", node.as_str())),
            NamedOrBlankNode::BlankNode(node) => focus.insert(format!("_:{}", node.as_str())),
        };
        if triple.predicate.as_str() == RDF_TYPE {
            continue;
        }
        focus.extend(resource_id(&triple.object));
    }
    focus.into_iter().collect()
}

/// The node ids of the classes a write types a node with.
pub fn write_classes(additions: &[Triple], removals: &[Triple]) -> Vec<String> {
    additions
        .iter()
        .chain(removals)
        .filter(|triple| triple.predicate.as_str() == RDF_TYPE)
        .filter_map(|triple| resource_id(&triple.object))
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect()
}

/// The node id of a resource term; a literal has none.
fn resource_id(term: &Term) -> Option<String> {
    match term {
        Term::NamedNode(node) => Some(format!("<{}>", node.as_str())),
        Term::BlankNode(node) => Some(format!("_:{}", node.as_str())),
        _ => None,
    }
}

/// Process-wide native-write gate (CONCEPT:W4.13), cached for the life of the
/// process. `1`/`true`/`yes`/`on` (case-sensitive, trimmed) enable it; anything
/// else — including unset — leaves native writes unenforced.
pub fn native_write_gate_enabled() -> bool {
    static GATE: OnceLock<bool> = OnceLock::new();
    *GATE.get_or_init(|| {
        std::env::var("MEDULLA_ICV_NATIVE_WRITES")
            .map(|v| matches!(v.trim(), "1" | "true" | "yes" | "on"))
            .unwrap_or(false)
    })
}

/// Enforce a graph's registered integrity policy on a native (non-RDF) write —
/// a Cypher mutation or any other direct `GraphCore` change — when the
/// `MEDULLA_ICV_NATIVE_WRITES` gate is on. `before`/`after` are the
/// pre- and post-mutation graph images (the commit path's authoritative base
/// and its staged copy). A rejection carries the same witness-bearing
/// [`GuardRejection`] shape the RDF write path returns.
pub fn check_native_write(
    graph_name: &str,
    before: &GraphCore,
    after: &GraphCore,
) -> Result<(), GuardRejection> {
    check_native_write_gated(native_write_gate_enabled(), graph_name, before, after)
}

/// The gate-explicit core of [`check_native_write`], split out so tests can
/// exercise enforcement without mutating process-global env state (which
/// would race other tests in the same binary).
fn check_native_write_gated(
    gate_enabled: bool,
    graph_name: &str,
    before: &GraphCore,
    after: &GraphCore,
) -> Result<(), GuardRejection> {
    if !gate_enabled {
        return Ok(());
    }
    // Deliberately NOT fail-closed (unlike `check_before_write`): a graph that
    // never registered an integrity policy is simply not opted in.
    let Some(()) = registered_native_shape_policy(before) else {
        return Ok(());
    };
    let export = |core: &GraphCore, label: &str| -> Result<Vec<Triple>, GuardRejection> {
        medulla_rdf::mapping::export_triples(core, graph_name).map_err(|error| GuardRejection {
            graph: Some(graph_name.to_string()),
            message: format!(
                "MEDULLA-KG.ontology.rdf-update-guard: could not read the {label} graph image to evaluate ICV: {error}"
            ),
            details: serde_json::Value::Null,
        })
    };
    let before_set: HashSet<Triple> = export(before, "before")?.into_iter().collect();
    let after_set: HashSet<Triple> = export(after, "after")?.into_iter().collect();
    if before_set == after_set {
        // Fast no-op: no observable RDF-projected change, so no writer pays for
        // a shapes evaluation.
        return Ok(());
    }
    let additions: Vec<Triple> = after_set.difference(&before_set).cloned().collect();
    let removals: Vec<Triple> = before_set.difference(&after_set).cloned().collect();
    let mut base = Graph::new();
    for triple in &before_set {
        base.insert(triple);
    }
    let mode = icv_mode(before);
    if mode == IcvMode::None {
        return Ok(());
    }
    let icv_policy = compiled_policy(before).map_err(|_| GuardRejection {
        graph: Some(graph_name.to_string()),
        message: "MEDULLA-KG.ontology.rdf-update-guard: authoritative integrity policy is invalid"
            .to_string(),
        details: serde_json::json!({"reason": "integrity_policy_invalid"}),
    })?;
    if mode == IcvMode::Record {
        let check = icv_policy
            .check(&base, &additions, &removals)
            .map_err(|error| GuardRejection {
                graph: Some(graph_name.to_string()),
                message: format!(
                    "MEDULLA-KG.ontology.rdf-update-guard: integrity policy could not be evaluated: {error}"
                ),
                details: serde_json::json!({"reason": "integrity_policy_unevaluable"}),
            })?;
        violation_log(&[before], &icv_policy, &check.introduced).apply(before);
        return Ok(());
    }
    let registry = IcvPolicyRegistry::new().with(Some(graph_name), icv_policy);
    let warned = registry
        .check_graph_inferred(Some(graph_name), &base, &additions, &removals, &[])
        .map_err(|rejection| {
            object_model_refusal(match registry.policy(Some(graph_name)) {
                Some(policy) => resolve_source_shapes(policy, rejection),
                None => rejection,
            })
        })?;
    if let Some(policy) = registry.policy(Some(graph_name)) {
        violation_log(&[before], policy, &warned).apply(before);
    }
    Ok(())
}

fn registered_native_shape_policy(core: &GraphCore) -> Option<()> {
    core.schema_sources().has_shapes().then_some(())
}

/// The focus radius of the graph's composed shapes, kept on the compiled entry. The one time
/// it is computed for a composed digest it is logged with the graph, the digest prefix and, for
/// an unbounded policy, the shape and reason (MEDULLA-TYPED-PACKS-R051.2).
pub fn compiled_radius(
    core: &GraphCore,
    graph_name: &str,
) -> Result<medulla_shacl::radius::FocusRadius, String> {
    let sources = core.schema_sources();
    let composed = crate::schema_compose::validate_and_compose(&sources)?;
    let digest = sources.composed_digest().to_hex();
    Ok(composed.focus_radius_noting(|report| {
        if report.unbounded_by.is_empty() {
            tracing::info!(
                graph = graph_name,
                digest = &digest[..12],
                radius = ?report.radius,
                "write guard focus radius"
            );
            return;
        }
        // Every shape that has no bound, so one run names the whole next fix.
        let offenders = report
            .unbounded_by
            .iter()
            .map(|(shape, reason)| format!("{shape} ({reason})"))
            .collect::<Vec<_>>()
            .join("; ");
        tracing::info!(
            graph = graph_name,
            digest = &digest[..12],
            radius = "Unbounded",
            unbounded_shapes = report.unbounded_by.len(),
            offenders = offenders.as_str(),
            "write guard focus radius"
        );
    }))
}

fn compiled_policy(core: &GraphCore) -> Result<IcvPolicy, String> {
    let sources = core.schema_sources();
    let composed = crate::schema_compose::validate_and_compose(&sources)?;
    Ok(IcvPolicy::new(composed.shapes.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIXES: &str = r#"
@prefix sh:   <http://www.w3.org/ns/shacl#> .
@prefix ex:   <http://example.org/> .
"#;
    const SHAPES: &str = r#"
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .
"#;

    fn triple(s: &str, p: &str, o: &str) -> Triple {
        use medulla_rdf::oxrdf::NamedNode;
        Triple::new(
            NamedNode::new_unchecked(s),
            NamedNode::new_unchecked(p),
            NamedNode::new_unchecked(o),
        )
    }

    /// MEDULLA-TYPED-PACKS-R051.2: what a write reads is its own neighbourhood. The
    /// triples handed to the guard as the base are the same for a graph of ten nodes and
    /// a graph of a thousand, so the Nth equal batch costs what the first did.
    #[test]
    fn a_write_reads_its_neighbourhood_not_the_graph() {
        let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
        let person = "http://example.org/Person";
        let focus_reads = |unrelated: usize| {
            let core = Arc::new(GraphCore::new());
            let mut iris = medulla_rdf::mapping::IriStore::default();
            let existing: Vec<Triple> = (0..unrelated)
                .map(|n| triple(&format!("http://example.org/other{n}"), rdf_type, person))
                .chain([triple("http://example.org/a", rdf_type, person)])
                .collect();
            medulla_rdf::mapping::load_triples(&core, &mut iris, "g", existing).unwrap();
            let batch = [triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m1",
            )];
            let one_hop = medulla_shacl::radius::focus_radius(
                &medulla_shacl::graph_from_turtle(&format!("{PREFIXES}{SHAPES}")).unwrap(),
            );
            let medulla_shacl::radius::FocusRadius::Bounded(hops) = one_hop else {
                panic!("a direct-path policy has a radius");
            };
            let focus = medulla_rdf::mapping::expand_focus(&core, &write_focus(&batch, &[]), hops);
            medulla_rdf::mapping::export_focus_triples(&core, &focus)
                .unwrap()
                .len()
        };
        assert_eq!(focus_reads(10), focus_reads(1000));
        assert_eq!(
            write_focus(
                &[triple(
                    "http://example.org/a",
                    "http://example.org/p",
                    "http://example.org/b"
                )],
                &[]
            ),
            vec![
                "<http://example.org/a>".to_string(),
                "<http://example.org/b>".to_string()
            ]
        );
    }

    /// MEDULLA-TYPED-PACKS-R051.2: a write that types a node reads the class it names and none of
    /// the class's other instances, and a write on the class itself reads every instance,
    /// because a shape may walk from an instance to its class.
    #[test]
    fn typing_a_node_never_reads_the_other_instances_of_its_class() {
        let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
        let person = "http://example.org/Person";
        let core = Arc::new(GraphCore::new());
        load(
            &core,
            (0..100)
                .map(|n| triple(&format!("http://example.org/other{n}"), rdf_type, person))
                .chain([triple(
                    person,
                    "http://example.org/badge",
                    "http://example.org/gold",
                )])
                .collect(),
        );
        let read = |write: Triple| {
            let write = [write];
            medulla_rdf::mapping::expand_write_focus(
                &core,
                &write_focus(&write, &[]),
                &write_classes(&write, &[]),
                3,
            )
            .into_ids()
        };
        assert_eq!(
            read(triple("http://example.org/new", rdf_type, person)),
            vec![
                "<http://example.org/Person>",
                "<http://example.org/gold>",
                "<http://example.org/new>",
            ]
        );
        let on_the_class = read(triple(
            person,
            "http://example.org/badge",
            "http://example.org/silver",
        ));
        assert_eq!(on_the_class.len(), 103, "{on_the_class:?}");
    }

    const TWO_HOP_SHAPES: &str = r#"
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ( ex:manager ex:dept ) ; sh:maxCount 1 ] .
"#;

    fn load(core: &GraphCore, triples: Vec<Triple>) {
        let mut iris = medulla_rdf::mapping::IriStore::default();
        medulla_rdf::mapping::load_triples(core, &mut iris, "graph", triples).unwrap();
    }

    /// MEDULLA-TYPED-PACKS-R051.2: the radius is the policy's, so a constraint that
    /// reaches two hops is still enforced when the write lands at the far end.
    #[test]
    fn a_two_hop_constraint_is_refused_for_a_write_at_its_far_end() {
        let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
        let core = Arc::new(GraphCore::new());
        configure(
            core.as_ref(),
            "graph",
            Some("graph"),
            "enforce",
            &format!("{PREFIXES}{TWO_HOP_SHAPES}"),
        )
        .unwrap();
        load(
            &core,
            vec![
                triple(
                    "http://example.org/a",
                    rdf_type,
                    "http://example.org/Person",
                ),
                triple(
                    "http://example.org/a",
                    "http://example.org/manager",
                    "http://example.org/m1",
                ),
                triple(
                    "http://example.org/m1",
                    "http://example.org/dept",
                    "http://example.org/d1",
                ),
            ],
        );
        let second_dept = [triple(
            "http://example.org/m1",
            "http://example.org/dept",
            "http://example.org/d2",
        )];
        let error = check(&core, "graph", &second_dept).unwrap_err();
        assert!(error.details.to_string().contains("witness"), "{error:?}");
    }

    /// MEDULLA-TYPED-PACKS-R051.2: a policy with an unbounded path has no radius, so the
    /// graph keeps the full check.
    #[test]
    fn an_unbounded_path_policy_keeps_the_full_graph_check() {
        let core = Arc::new(GraphCore::new());
        configure(
            core.as_ref(),
            "graph",
            Some("graph"),
            "enforce",
            &format!(
                "{PREFIXES}ex:PersonShape a sh:NodeShape ; sh:targetClass ex:Person ; \
                 sh:property [ sh:path [ sh:oneOrMorePath ex:manager ] ; sh:maxCount 1 ] ."
            ),
        )
        .unwrap();
        assert_eq!(
            compiled_radius(core.as_ref(), "graph").unwrap(),
            medulla_shacl::radius::FocusRadius::Unbounded
        );
    }

    fn check(
        core: &Arc<GraphCore>,
        graph_name: &str,
        additions: &[Triple],
    ) -> Result<(), GuardRejection> {
        check_before_write(core, graph_name, additions, &[], EntailmentFreshness::Fresh)
    }

    #[test]
    fn immutable_core_shapes_are_the_default_policy() {
        let core = Arc::new(GraphCore::new());
        let add = vec![triple(
            "http://example.org/a",
            "http://example.org/manager",
            "http://example.org/m2",
        )];
        assert!(check(&core, "graph", &add).is_ok());
    }

    #[test]
    fn immutable_tool_shape_rejects_an_unclassified_tool() {
        let core = Arc::new(GraphCore::new());
        let add = vec![triple(
            "http://example.org/tool",
            "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
            "https://knuckles-team.github.io/ontology/core#Tool",
        )];
        let error = check(&core, "graph", &add).unwrap_err();
        assert!(error.details.to_string().contains("witness"));
    }

    #[test]
    fn enforce_rejects_a_shape_violation() {
        let core = Arc::new(GraphCore::new());
        configure(
            core.as_ref(),
            "graph",
            Some("graph"),
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        let add = vec![
            triple(
                "http://example.org/a",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                "http://example.org/Person",
            ),
            triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m1",
            ),
            triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m2",
            ),
        ];
        let error = check(&core, "graph", &add).unwrap_err();
        assert!(error.details.to_string().contains("witness"));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.3
    #[test]
    fn a_refusal_names_the_shape_the_property_and_the_written_node() {
        let core = Arc::new(GraphCore::new());
        let pack = "https://knuckles-team.github.io/ontology/connector-pack#";
        let rdf_type = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
        let tool = "tool://widget-mcp/list_widgets";
        // The component id of a surface tool is the engine's own stamp
        // (MEDULLA-TYPED-PACKS-R102.8): a raw triple write of an unstamped tool is refused.
        let add = vec![
            triple(tool, rdf_type, &format!("{pack}SurfaceTool")),
            triple(
                tool,
                &format!("{pack}operatesOn"),
                "http://example.org/Widget",
            ),
        ];
        let error = check(&core, "graph", &add).unwrap_err();
        assert!(
            error.message.ends_with(&format!(
                "change introduces 1 integrity constraint violation(s): shape {pack}ToolShape on \
                 property {pack}componentId (MinCountConstraintComponent) for node {tool}"
            )),
            "{}",
            error.message
        );
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.3
    #[test]
    fn a_refusal_never_names_a_stored_node_the_write_does_not_name() {
        let violation = serde_json::json!([{
            "focus_node": "<http://example.org/stored>",
            "path": "<http://example.org/manager>",
            "value": "\"private\"",
            "source_shape": "<http://example.org/PersonShape>",
            "constraint_component": "http://www.w3.org/ns/shacl#MaxCountConstraintComponent",
        }]);
        let rejection = GuardRejection {
            graph: None,
            message: "refused".to_string(),
            details: violation,
        };
        let removal = [triple(
            "http://example.org/other",
            "http://example.org/manager",
            "http://example.org/stored",
        )];
        assert_eq!(
            name_first_violation(rejection, &[], &removal).message,
            "refused: shape http://example.org/PersonShape on property \
             http://example.org/manager (MaxCountConstraintComponent)"
        );
    }

    #[test]
    fn enforce_accepts_a_clean_change() {
        let core = Arc::new(GraphCore::new());
        configure(
            core.as_ref(),
            "graph",
            None,
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        let add = vec![
            triple(
                "http://example.org/a",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                "http://example.org/Person",
            ),
            triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m1",
            ),
        ];
        assert!(check(&core, "graph", &add).is_ok());
    }

    #[test]
    fn cross_graph_configuration_is_rejected_without_mutation() {
        let core = GraphCore::new();
        assert!(configure(
            &core,
            "authorized",
            Some("other"),
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .is_err());
        assert!(!core
            .schema_sources()
            .dynamic
            .contains_key(OPERATOR_SOURCE_ID));
    }

    fn two_managers() -> Vec<Triple> {
        vec![
            triple(
                "http://example.org/a",
                "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                "http://example.org/Person",
            ),
            triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m1",
            ),
            triple(
                "http://example.org/a",
                "http://example.org/manager",
                "http://example.org/m2",
            ),
        ]
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.1
    #[test]
    fn each_mode_gives_its_verdict_and_record_logs_the_violation() {
        let core = Arc::new(GraphCore::new());
        let shapes = format!("{PREFIXES}{SHAPES}");
        let set = |mode: &str| configure(core.as_ref(), "graph", None, mode, &shapes).unwrap();

        set("enforce");
        assert!(check(&core, "graph", &two_managers()).is_err());
        assert!(icv_violations(core.as_ref(), 10).is_empty());

        set("record");
        assert_eq!(icv_mode(core.as_ref()), IcvMode::Record);
        assert!(check(&core, "graph", &two_managers()).is_ok());
        let log = icv_violations(core.as_ref(), 10);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].focus_node, "<http://example.org/a>");
        assert!(log[0].shape.contains("PersonShape"));

        set("none");
        assert!(check(&core, "graph", &two_managers()).is_ok());
        assert_eq!(
            icv_violations(core.as_ref(), 10).len(),
            1,
            "none logs nothing"
        );

        // Switching back to enforce does not retro-validate, and refuses again.
        set("enforce");
        assert!(check(&core, "graph", &two_managers()).is_err());
        assert!(configure(core.as_ref(), "graph", None, "audit", &shapes)
            .unwrap_err()
            .starts_with("INVALID_ARGUMENT"));
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.1
    /// `Enforce` accepts a change that only warns and records it once.
    #[test]
    fn enforce_records_what_a_shape_only_warns_about() {
        let core = Arc::new(GraphCore::new());
        let shapes = SHAPES.replace("sh:maxCount 1", "sh:maxCount 1 ; sh:severity sh:Warning");
        let shapes = format!("{PREFIXES}{shapes}");
        configure(core.as_ref(), "graph", None, "enforce", &shapes).unwrap();
        assert!(check(&core, "graph", &two_managers()).is_ok());
        let log = icv_violations(core.as_ref(), 10);
        assert_eq!(log.len(), 1);
        assert_eq!(log[0].focus_node, "<http://example.org/a>");
        assert!(log[0].shape.contains("PersonShape"));

        // A caller that commits its own rows gets the records, numbered after the serving graph
        // and the rows staged so far, and nothing is written for it.
        let fresh = Arc::new(GraphCore::new());
        fresh.install_schema_sources(core.schema_sources());
        let staged = GraphCore::new();
        let judge = |staged: &GraphCore| {
            check_before_write_logged(
                &fresh,
                &[core.as_ref(), staged],
                "graph",
                &two_managers(),
                &[],
                EntailmentFreshness::Fresh,
            )
            .unwrap()
        };
        let records = judge(&staged);
        assert_eq!(records.added.len(), 1);
        assert_eq!(violation_seq(&records.added[0].0), Some(1));
        assert!(icv_violations(fresh.as_ref(), 10).is_empty());
        records.apply(&staged);
        assert_eq!(violation_seq(&judge(&staged).added[0].0), Some(2));
    }

    const CLASS_SHAPES: &str = r#"
@prefix sh:   <http://www.w3.org/ns/shacl#> .
@prefix ex:   <http://example.org/> .
ex:OwnerShape a sh:NodeShape ;
    sh:targetClass ex:Owner ;
    sh:property [ sh:path ex:owns ; sh:class ex:Animal ] .
"#;

    fn owner_of_a_dog() -> Vec<Triple> {
        let (a, rex) = ("http://example.org/a", "http://example.org/rex");
        vec![
            triple(a, RDF_TYPE, "http://example.org/Owner"),
            triple(a, "http://example.org/owns", rex),
            triple(rex, RDF_TYPE, "http://example.org/Dog"),
            triple(
                "http://example.org/Dog",
                RDFS_SUBCLASS_OF,
                "http://example.org/Animal",
            ),
        ]
    }

    #[test]
    fn an_inferred_type_satisfies_a_class_shape_only_when_the_flag_is_set() {
        let write = |inferences: bool, freshness: EntailmentFreshness| {
            let core = Arc::new(GraphCore::new());
            configure_policy(
                core.as_ref(),
                "graph",
                None,
                "enforce",
                inferences,
                CLASS_SHAPES,
            )
            .unwrap();
            check_before_write(&core, "graph", &owner_of_a_dog(), &[], freshness)
        };
        // Without the flag the asserted triples alone fail the class shape.
        assert!(write(false, EntailmentFreshness::Fresh).is_err());
        // With the flag the subclass entailment satisfies it and the write commits.
        assert!(write(true, EntailmentFreshness::Fresh).is_ok());
        // Stale entailments are not used: the write refuses and says so.
        let refused = write(true, EntailmentFreshness::Stale).unwrap_err();
        assert!(refused.message.contains("entailments stale"), "{refused}");
    }

    #[test]
    fn retired_modes_and_empty_shapes_are_rejected() {
        let core = GraphCore::new();
        assert!(configure(&core, "graph", None, "warn", &format!("{PREFIXES}{SHAPES}")).is_err());
        assert!(configure(&core, "graph", None, "off", &format!("{PREFIXES}{SHAPES}")).is_err());
        assert!(configure(&core, "graph", None, "enforce", "").is_err());
    }

    // ── native-write ICV gate (W4.13) ────────────────────────────────────

    const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

    fn node_id(iri: &str) -> String {
        format!("<{iri}>")
    }

    /// A single property cell in the `medulla_rdf::mapping` convention: an object with
    /// a `value` (and, unused here, optional `datatype`/`lang`) — NOT a bare JSON
    /// string, which `cell_to_literal` would silently skip on export.
    fn cell(value: &str) -> serde_json::Value {
        serde_json::json!({"value": value})
    }

    fn msgpack(props: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&props).unwrap()
    }

    /// Add an `ex:Person` node with the given id and `ex:name`. Property-blob
    /// keys must be full predicate IRIs (bare, no angle brackets); `rdf:type`
    /// round-trips through `export_triples` only as an explicit edge, never the
    /// scalar `"type"` field, so the class node + typed edge are added too.
    fn add_person(core: &GraphCore, id: &str, name: &str) {
        core.add_node(
            node_id(id),
            msgpack(serde_json::json!({"http://example.org/name": cell(name)})),
        );
        core.add_node(node_id("http://example.org/Person"), Vec::new());
        core.add_edge(
            node_id(id),
            node_id("http://example.org/Person"),
            msgpack(serde_json::json!({"relationship": RDF_TYPE})),
        )
        .unwrap();
    }

    fn add_manager(core: &GraphCore, person_id: &str, manager_id: &str) {
        core.add_node(node_id(manager_id), Vec::new());
        core.add_edge(
            node_id(person_id),
            node_id(manager_id),
            msgpack(serde_json::json!({"relationship": "http://example.org/manager"})),
        )
        .unwrap();
    }

    /// A staged copy of `core` — a fresh `GraphCore` seeded from its current
    /// snapshot, mirroring `commit_mutation_inner`'s own
    /// `GraphCore::from_snapshot(base_snapshot, source_version)` staging step.
    fn staged_copy(core: &GraphCore) -> GraphCore {
        GraphCore::from_snapshot(core.snapshot(), 0).expect("snapshot round-trip")
    }

    #[test]
    fn native_write_rejects_a_maxcount_breaking_change_when_opted_in() {
        let before = GraphCore::new();
        configure(
            &before,
            "graph",
            None,
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        add_person(&before, "http://example.org/a", "Ay");
        add_manager(&before, "http://example.org/a", "http://example.org/m1");

        let after = staged_copy(&before);
        // A second manager breaks sh:maxCount 1 -- a pure native write, no Turtle.
        add_manager(&after, "http://example.org/a", "http://example.org/m2");

        let error = check_native_write_gated(true, "graph", &before, &after).unwrap_err();
        assert!(error.details.to_string().contains("witness"));
    }

    #[test]
    fn native_write_accepts_a_clean_native_change_when_opted_in() {
        let before = GraphCore::new();
        configure(
            &before,
            "graph",
            None,
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        add_person(&before, "http://example.org/a", "Ay");
        add_manager(&before, "http://example.org/a", "http://example.org/m1");

        let after = staged_copy(&before);
        // An unrelated node introduces no violation.
        add_person(&after, "http://example.org/b", "Bee");

        assert!(check_native_write_gated(true, "graph", &before, &after).is_ok());
    }

    #[test]
    fn native_write_unaffected_when_graph_never_opted_in() {
        // No `configure(...)` call: the graph never registered an integrity
        // policy, so it is not opted in -- even with the gate on, even with a
        // change that WOULD violate the shape above.
        let before = GraphCore::new();
        add_person(&before, "http://example.org/a", "Ay");
        add_manager(&before, "http://example.org/a", "http://example.org/m1");

        let after = staged_copy(&before);
        add_manager(&after, "http://example.org/a", "http://example.org/m2");

        assert!(check_native_write_gated(true, "graph", &before, &after).is_ok());
    }

    #[test]
    fn native_write_unaffected_when_gate_disabled() {
        // The public entry point reads the real (unset-by-default) env gate.
        // No test in this binary sets MEDULLA_ICV_NATIVE_WRITES, so this
        // proves the default-off posture even on an opted-in graph with a
        // violating change.
        let before = GraphCore::new();
        configure(
            &before,
            "graph",
            None,
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        add_person(&before, "http://example.org/a", "Ay");
        add_manager(&before, "http://example.org/a", "http://example.org/m1");

        let after = staged_copy(&before);
        add_manager(&after, "http://example.org/a", "http://example.org/m2");

        assert!(check_native_write("graph", &before, &after).is_ok());
    }

    #[test]
    fn native_write_no_observable_change_is_a_fast_no_op() {
        let before = GraphCore::new();
        configure(
            &before,
            "graph",
            None,
            "enforce",
            &format!("{PREFIXES}{SHAPES}"),
        )
        .unwrap();
        add_person(&before, "http://example.org/a", "Ay");
        add_manager(&before, "http://example.org/a", "http://example.org/m1");

        // A staged copy with no further mutation: identical RDF projection.
        let after = staged_copy(&before);

        assert!(check_native_write_gated(true, "graph", &before, &after).is_ok());
    }

    /// EH-382 bench (revives the medulla-core-verify A11 measurement, where every write
    /// recomposed: 1.55 s against 2.66 ms for a cache-hit clone). After the first
    /// compile of an attached schema, the per-write policy is served from the
    /// compiled cache, so a write costs a digest and a shapes clone, not a
    /// parse + K1–K7 + EL⁺/RL classification.
    #[test]
    fn per_write_policy_cost_after_the_first_compile_is_a_cache_hit() {
        use std::time::{Duration, Instant};

        let classes: String = (0..60)
            .map(|index| format!("ex:Class{index} a owl:Class ; rdfs:subClassOf ex:Root .\n"))
            .collect();
        let properties: String = (0..30)
            .map(|index| {
                format!(
                    "ex:prop{index} a owl:ObjectProperty ; rdfs:domain ex:Class{index} ; rdfs:range ex:Root .\n"
                )
            })
            .collect();
        let ontology = format!(
            "@prefix ex: <http://example/eh382-bench/> . \
             @prefix owl: <http://www.w3.org/2002/07/owl#> . \
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> . \
             ex:Root a owl:Class .\n{classes}{properties}"
        );
        let core = GraphCore::new();
        let mut sources = (*core.schema_sources()).clone();
        let origin = SchemaSourceOrigin::Admin {
            name: "bench".to_string(),
        };
        let source = GraphSchemaSource::new(origin, None, Some(Arc::from(ontology)), 0).unwrap();
        sources
            .attach_dynamic("admin:bench".to_string(), source)
            .unwrap();
        core.install_schema_sources(Arc::new(sources));

        let started = Instant::now();
        compiled_policy(&core).unwrap();
        let first_compile = started.elapsed();
        let mut per_write: Vec<Duration> = (0..31)
            .map(|_| {
                let started = Instant::now();
                compiled_policy(&core).unwrap();
                started.elapsed()
            })
            .collect();
        per_write.sort_unstable();
        let median = per_write[per_write.len() / 2];
        eprintln!(
            "EH-382 bench: first_compile={first_compile:?} per_write_median={median:?} \
             per_write_max={:?} ratio={:.1}x (60 classes, 30 properties, one dynamic source)",
            per_write[per_write.len() - 1],
            first_compile.as_nanos() as f64 / median.as_nanos().max(1) as f64
        );
        assert!(
            median * 50 < first_compile,
            "a cached write must cost a small fraction of a compile: \
             first_compile={first_compile:?} per_write_median={median:?}"
        );
    }
}
