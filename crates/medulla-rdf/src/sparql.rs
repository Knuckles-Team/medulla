//! W2 — Native SPARQL 1.1 evaluation over a `GraphView` (CONCEPT:MEDULLA-KG.ontology.concept-11).
//!
//! DECISION (embed-vs-compile, from the spike): we COMPILE `spargebra`'s parsed
//! algebra down to scans over OUR property-graph `GraphView`, rather than EMBED
//! oxigraph's evaluator over an adapter. Why this side:
//!   * spargebra is parser+algebra ONLY (no store, no async, tiny dep) — it gives
//!     the SPARQL 1.1 grammar + the typed `GraphPattern` algebra for free.
//!   * The evaluator walks that algebra resolving each triple pattern against the
//!     SAME `node_properties` / `edge_properties` / topology the medulla-plan executor
//!     reads. So a SPARQL BGP is literally "more scans over the one substrate" — no
//!     second copy of the graph, no oxigraph store to keep in sync.
//!
//! Increment-1 algebra coverage: BGP (triple-pattern match + join on shared vars),
//! FILTER (Bound + comparison + And/Or/Not), OPTIONAL (left-join), UNION, JOIN,
//! PROJECT, DISTINCT, SLICE, and a BASIC fixed-length property path (`p1/p2` seq
//! and a single predicate).
//!
//! Completeness increment (CONCEPT:MEDULLA-KG.query.sparql-completeness): aggregates (`COUNT`/`SUM`/`AVG`/`MIN`/
//! `MAX` with `GROUP BY` — the `Group`+`Extend` algebra), the fuller property paths
//! (`p+` / `p*` / `p?`, alternative `a|b`, inverse `^p`, and their nesting), and the
//! `GRAPH ?g { … }` named-graph form (a single dataset here ⇒ `?g` binds the request
//! graph). Sub-selects lower into the same algebra, while `SERVICE` resolves through
//! the injected, fail-closed remote SPARQL source.
//!
//! Performance note (carried from the spike): this evaluator does a full scan per
//! triple pattern + a materialized join. That is the documented naive-evaluator gap
//! — an SPO/POS index + selectivity join-ordering is W2 follow-on, not a substrate
//! limitation.

use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use spargebra::algebra::{
    AggregateExpression, AggregateFunction, Expression, Function, GraphPattern, OrderExpression,
    PropertyPathExpression,
};
use spargebra::term::{GroundTerm, NamedNodePattern, TermPattern, TriplePattern, Variable};
use spargebra::{Query, SparqlParser};

use medulla_types::msgpack::RDF_MULTI_VALUE_KEY;

mod dataset_names;
mod merged_node;
pub use dataset_names::{query_graph_names, QueryGraphNames};
mod graph_result;
mod term;
use self::graph_result::*;
mod algebra;
use self::algebra::*;
mod aggregate;
use self::aggregate::*;
mod budget;
use self::budget::ReadBudget;
pub use self::budget::{READ_MAX_BYTES, READ_MAX_SETTING, READ_TOO_LARGE};
mod flow;
use self::flow::{any_solution, existing, solutions_of, Existing};
mod source;
pub use self::source::{PartSink, RowSource};
#[cfg(test)]
mod flow_tests;
mod graph_match;
use self::graph_match::*;
mod core_tree;
mod triple_index;
use self::triple_index::TripleIndex;
mod expression;
use self::expression::*;
mod scalar;
use self::scalar::*;

mod bool_builtins;
use bool_builtins::{eval_bool_str_relation, term_type_test};
// EH-197 — witness proofs for SELECT rows (child module: it reuses the private
// pattern matcher and join rather than re-implementing them).
mod proof;
mod shape;
pub use shape::{query_shape, QueryForm, QueryShape, ShapeError};
// SERVICE delegation: pushdown eligibility, fallback and the bind-join budget.
mod service;
#[cfg(test)]
mod service_tests;
// EH-583 — multi-valued literal properties bind every value.
#[cfg(test)]
mod multivalue_tests;
pub use proof::{execute_explained, MAX_WITNESS_STEPS};
use service::ServiceCall;
pub use service::{RemoteSparql, ServiceBudget, SERVICE_BUDGET_EXCEEDED};

/// One solution: variable name → bound term (in our node-id / literal lexical form).
pub type Solution = HashMap<String, Binding>;

/// A bound value: an RDF term (MEDULLA-FEDERATED-QUERY-R742.3).
pub use self::term::{
    ebv, fmt_num, literal_compare, term_compare, term_equal, ArithOp, Binding, Literal, Numeric,
    RDF_LANG_STRING, XSD, XSD_BOOLEAN, XSD_DATETIME, XSD_DECIMAL, XSD_DOUBLE, XSD_FLOAT,
    XSD_INTEGER, XSD_STRING,
};

/// LPG→RDF projection vocabulary (CONCEPT:MEDULLA-KG.ontology.lpg-rdf-projection-vocabulary). Controls how the live property
/// graph is projected into RDF terms during SPARQL evaluation. The engine stays
/// GENERAL — it hardcodes NO ontology URL; the namespace + class-naming convention
/// are supplied by the caller (e.g. agent-utilities passes its `au:` namespace +
/// CamelCase so the engine projection matches its rdflib materialization).
///
/// [`Projection::raw`] (the default) is the IDENTITY projection: node-type and
/// property keys are emitted verbatim and `rdf:type` is NOT synthesized from the node
/// `type` field (it comes only from explicit typing edges, the prior behavior). When
/// a `base_iri` is set, native LPG keys are projected under it; with `camel_type` the
/// `rdf:type` object local name is CamelCased.
#[derive(Clone, Debug, Default)]
pub struct Projection {
    /// Base namespace IRI for projected node/property/type local names. `None` ⇒
    /// identity (the key is already a complete term, e.g. an RDF-loaded `<iri>`).
    pub base_iri: Option<String>,
    /// CamelCase the `rdf:type` object local name (matches AU's `.title()` mapping).
    pub camel_type: bool,
    /// Reads per asset name that `cat:relevance` fuses as its usage prior
    /// (MEDULLA-TYPED-PACKS-R108.16). The serving handler loads it from the usage series;
    /// `None` means no usage is known.
    pub usage: Option<std::sync::Arc<medulla_catalog_source_types::catalog_relevance::UsageIndex>>,
}

/// The `rdf:type` predicate IRI (bare, no angle brackets — predicates compare bare).
const RDF_TYPE_IRI: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";

impl Projection {
    /// The identity projection (verbatim keys, no `rdf:type` synthesis).
    pub fn raw() -> Self {
        Self::default()
    }

    /// Build from the wire `(base_iri, type_convention)` pair. An empty `base_iri`
    /// ⇒ identity. `type_convention == "camel"` ⇒ CamelCase the `rdf:type` object.
    pub fn from_wire(base_iri: &str, type_convention: &str) -> Self {
        if base_iri.is_empty() {
            return Self::raw();
        }
        Self {
            base_iri: Some(base_iri.to_string()),
            camel_type: type_convention.eq_ignore_ascii_case("camel"),
            usage: None,
        }
    }

    /// Project a graph node KEY to its subject/object binding string. Identity returns
    /// the key verbatim (RDF-loaded ids are already `<iri>`). Namespaced wraps a BARE
    /// local id as `<base + id_with_spaces_underscored>` (matching AU's `_uri`), but
    /// passes through a key that is already a term (`<iri>` / `_:bnode`).
    pub fn node_iri(&self, key: &str) -> String {
        match &self.base_iri {
            None => key.to_string(),
            Some(base) => {
                if key.starts_with('<') || key.starts_with("_:") {
                    key.to_string()
                } else {
                    format!("<{}{}>", base, key.replace(' ', "_"))
                }
            }
        }
    }

    /// Project a property / edge-relation KEY to its predicate IRI (bare — predicates
    /// compare without angle brackets). Identity returns it verbatim; namespaced
    /// prefixes a BARE key but passes through one that is already an IRI.
    pub fn pred_iri(&self, key: &str) -> String {
        match &self.base_iri {
            None => key.to_string(),
            Some(base) => {
                if key.contains("://") || key.starts_with("urn:") {
                    key.to_string()
                } else {
                    format!("{base}{key}")
                }
            }
        }
    }

    /// Project the `rdf:type` OBJECT (the node `type` value) to its class binding
    /// string. `None` in identity mode (no synthesis — `rdf:type` is edge-sourced).
    /// Namespaced: `<base + CamelCase(type)>` when `camel_type`, else the verbatim
    /// (space-underscored) local name.
    /// The `rdf:type` object a node with key `node_key` and stored `type` projects
    /// with: the one node-to-RDF typing rule every projection site uses. A `type`
    /// that is an absolute IRI (a mapped class of the composed schema) types the node
    /// as that class in every projection. An RDF-loaded node (`<iri>` / `_:b` key)
    /// under the identity projection carries its explicit typing edges already, so it
    /// is not typed a second time. Any other `type` follows [`Self::type_object_iri`].
    pub fn node_type_iri(&self, node_key: &str, ty: &str) -> Option<String> {
        if ty.contains("://") || ty.starts_with("urn:") {
            let rdf_loaded = node_key.starts_with('<') || node_key.starts_with("_:");
            if self.base_iri.is_none() && rdf_loaded {
                return None;
            }
            return Some(format!("<{ty}>"));
        }
        self.type_object_iri(ty)
    }

    /// Every `rdf:type` object one node blob asserts or entails: its own `type`/`node_type`
    /// first, then each class a reasoning pass recorded under `inferred_types`.
    pub fn node_type_objects(
        &self,
        node_key: &str,
        obj: &serde_json::Map<String, serde_json::Value>,
    ) -> Vec<String> {
        stated_types(obj)
            .filter_map(|ty| self.node_type_iri(node_key, ty))
            .collect()
    }

    /// The `(predicate IRI, object node)` pairs one node blob entails over a pair the graph
    /// already connects (see `medulla_graph_core::inference_keys::INFERRED_LINKS_KEY`).
    pub fn node_entailed_links(
        &self,
        obj: &serde_json::Map<String, serde_json::Value>,
    ) -> Vec<(String, String)> {
        stated_links(obj)
            .map(|(predicate, object)| (self.pred_iri(predicate), self.node_iri(object)))
            .collect()
    }

    pub fn type_object_iri(&self, ty: &str) -> Option<String> {
        let base = self.base_iri.as_ref()?;
        let local = if self.camel_type {
            camel_case(ty)
        } else {
            ty.replace(' ', "_")
        };
        Some(format!("<{base}{local}>"))
    }
}

/// The classes one node blob states or entails, in their stored form: its own `type`/`node_type`,
/// its mapped class, then each class a reasoning pass recorded.
fn stated_types(obj: &serde_json::Map<String, serde_json::Value>) -> impl Iterator<Item = &str> {
    let own = obj
        .get("type")
        .or_else(|| obj.get("node_type"))
        .and_then(|x| x.as_str());
    let entailed = obj
        .get(medulla_graph_core::inference_keys::INFERRED_TYPES_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str);
    // An ingested record keeps its class's label in `type` and the mapped class IRI whole
    // in `source_class_iri` (MEDULLA-INGEST-WORKER-R606.2): the IRI is the class the node is
    // typed with, where the bare label names none.
    let class_iri = obj
        .get("source_class_iri")
        .and_then(|x| x.as_str())
        .filter(move |class| {
            (class.contains("://") || class.starts_with("urn:")) && Some(*class) != own
        });
    own.into_iter().chain(class_iri).chain(entailed)
}

/// The `(predicate, object)` pairs one node blob entails over a connected pair, in their stored
/// form.
fn stated_links(
    obj: &serde_json::Map<String, serde_json::Value>,
) -> impl Iterator<Item = (&str, &str)> {
    obj.get(medulla_graph_core::inference_keys::INFERRED_LINKS_KEY)
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|link| {
            Some((
                link.get("predicate")?.as_str()?,
                link.get("object")?.as_str()?,
            ))
        })
}

/// CamelCase a local name to mirror AU's `s.replace(" ", "_").title().replace("_", "")`
/// (e.g. `agent` → `Agent`, `world_model` → `WorldModel`). A letter is uppercased when
/// it follows a non-letter (word start), else lowercased; non-letters are kept then the
/// underscores are removed.
fn camel_case(s: &str) -> String {
    let pre = s.replace(' ', "_");
    let mut out = String::with_capacity(pre.len());
    let mut prev_is_alpha = false;
    for c in pre.chars() {
        if c.is_alphabetic() {
            if prev_is_alpha {
                out.extend(c.to_lowercase());
            } else {
                out.extend(c.to_uppercase());
            }
            prev_is_alpha = true;
        } else {
            out.push(c);
            prev_is_alpha = false;
        }
    }
    out.replace('_', "")
}

/// A materialized SELECT result: the projected variable order + the solution rows.
#[derive(Debug, Clone)]
pub struct SparqlResult {
    pub vars: Vec<String>,
    pub solutions: Vec<Solution>,
}

impl SparqlResult {
    /// Project to a row table: `vars` columns, each row a `Vec<Option<Binding>>` aligned to
    /// `vars` (`None` = unbound). The protocol layer maps each term to its wire form.
    pub fn to_rows(&self) -> (Vec<String>, Vec<Vec<Option<Binding>>>) {
        let rows = self
            .solutions
            .iter()
            .map(|s| self.vars.iter().map(|v| s.get(v).cloned()).collect())
            .collect();
        (self.vars.clone(), rows)
    }
}

/// The rows of a solution table as one-line text per term (`<iri>`, `_:label`, the lexical
/// form of a literal), for assertions and diagnostics. The wire carries the typed terms.
impl SparqlResult {
    /// Like [`Self::to_rows`], with each term rendered by [`Binding::display_text`].
    pub fn to_text_rows(&self) -> (Vec<String>, Vec<Vec<Option<String>>>) {
        let (vars, rows) = self.to_rows();
        let rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|cell| cell.map(|term| term.display_text()))
                    .collect()
            })
            .collect();
        (vars, rows)
    }
}

/// Parse a SPARQL 1.1 query string into the spargebra algebra.
pub fn parse_query(q: &str) -> Result<Query, String> {
    medulla_types::query_bounds::admit_sparql(q)?;
    SparqlParser::new()
        .parse_query(q)
        .map_err(|e| format!("sparql parse: {e}"))
}

/// An RDF dataset over live property-graph views (CONCEPT:MEDULLA-KG.query.named-graph-support — true named-graph
/// semantics): a DEFAULT graph plus zero-or-more NAMED graphs, each a `GraphView`.
/// `GRAPH <g> { … }` evaluates against the matching named member (empty if absent);
/// `GRAPH ?g { … }` ranges over the named members binding `?g` to each — instead of
/// collapsing every named-graph form onto the single default graph (the prior behavior).
pub struct Dataset<'a> {
    default: &'a dyn RowSource,
    /// `(bare graph IRI, that graph)` — the named graphs of the dataset.
    named: Vec<(String, &'a dyn RowSource)>,
    /// True when the caller already resolved the query's own `FROM` / `FROM NAMED` clauses
    /// into `default` and `named` (MEDULLA-FEDERATED-QUERY-R746.2), so evaluation does not
    /// scope the dataset a second time.
    resolved: bool,
    /// Whether the class and property tree of the core is part of the default graph.
    core_tree: bool,
    /// What one query over the dataset may hold in memory.
    read_max_bytes: u64,
}

impl<'a> Dataset<'a> {
    /// A multi-graph dataset. `default` is the default graph; `named` is the set of
    /// named graphs keyed by their BARE graph IRI (no angle brackets). The class and property
    /// tree of the core is part of the default graph (MEDULLA-FEDERATED-QUERY-R767).
    pub fn new(default: &'a GraphView, named: Vec<(String, &'a GraphView)>) -> Self {
        Self {
            default,
            named: sources(named),
            resolved: false,
            core_tree: true,
            read_max_bytes: READ_MAX_BYTES,
        }
    }

    /// The dataset for queries that may hold `bytes` bytes each (MEDULLA-FEDERATED-QUERY-R768.4).
    pub fn within(self, bytes: u64) -> Self {
        Self {
            read_max_bytes: bytes,
            ..self
        }
    }

    /// A dataset whose `default` and `named` graphs are already the result of the query's
    /// own dataset clauses and the request's dataset parameters: `FROM` and `FROM NAMED`
    /// in the query text do not narrow it again (MEDULLA-FEDERATED-QUERY-R746.2).
    pub fn resolved(default: &'a GraphView, named: Vec<(String, &'a GraphView)>) -> Self {
        Self {
            default,
            named: sources(named),
            resolved: true,
            core_tree: false,
            read_max_bytes: READ_MAX_BYTES,
        }
    }

    /// The dataset with `default` as its default graph.
    pub fn reading(self, default: &'a dyn RowSource) -> Self {
        Self { default, ..self }
    }

    /// The dataset with `graph` as one more named graph.
    pub fn with_named(mut self, iri: String, graph: &'a dyn RowSource) -> Self {
        self.named.push((iri, graph));
        self
    }

    /// A resolved dataset whose default graph no clause has named, so that it has the tree of the
    /// core.
    pub fn with_core_tree(self) -> Self {
        Self {
            core_tree: true,
            ..self
        }
    }

    /// The dataset without the tree of the core: a statement that writes reads what is stored.
    pub fn as_stored(self) -> Self {
        Self {
            core_tree: false,
            ..self
        }
    }

    fn named_graph(&self, iri: &str) -> Option<&'a dyn RowSource> {
        self.named.iter().find(|(n, _)| n == iri).map(|(_, v)| *v)
    }
}

fn sources<'a>(views: Vec<(String, &'a GraphView)>) -> Vec<(String, &'a dyn RowSource)> {
    let sources = views.into_iter();
    sources
        .map(|(name, view)| (name, view as &dyn RowSource))
        .collect()
}

/// RDF-merge a set of graph views into ONE owned view (CONCEPT:MEDULLA-KG.ontology.from-from-named), used to build
/// the `FROM`-scoped default graph: node-property and edge-property maps are unioned
/// as sets (MEDULLA-FEDERATED-QUERY-R752.3): a relation that an earlier view brings is not taken
/// from a later one, and a node states the values of every view, each once.
/// Only the SPARQL-scanned maps are populated — the topology (`graph`/`node_map`) is not
/// needed by the pattern matcher, which reads `node_properties`/`edge_properties` only.
pub fn merge_views<'v>(views: impl Iterator<Item = &'v GraphView>) -> GraphView {
    let mut out = GraphView::default();
    for v in views {
        merge_into(&mut out, v);
    }
    out
}

/// Add `v` to `out` as [`merge_views`] does.
pub fn merge_into(out: &mut GraphView, v: &GraphView) {
    use std::collections::hash_map::Entry;
    for (k, cell) in &v.node_properties {
        match out.node_properties.entry(k.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(cell.clone());
            }
            Entry::Occupied(mut slot) => {
                if let Some(node) = merged_node::merged_node(slot.get(), cell) {
                    slot.insert(Arc::new(node));
                }
            }
        }
    }
    for (k, blobs) in &v.edge_properties {
        match out.edge_properties.entry(k.clone()) {
            Entry::Vacant(slot) => {
                slot.insert(blobs.clone());
            }
            Entry::Occupied(mut slot) => {
                let name = |blob: &Vec<u8>| medulla_types::msgpack::decode_edge_relationship(blob);
                let held: Vec<Option<String>> = slot.get().iter().map(|blob| name(blob)).collect();
                let new = blobs.iter().filter(|blob| !held.contains(&name(blob)));
                slot.get_mut().extend(new.cloned());
            }
        }
    }
    // BUG A3 (2026-08-12): each source view's TBox membership (derived at
    // ITS OWN snapshot time, `GraphCore::schema_refs`) must survive the
    // merge too -- omitting this would silently drop the schema exemption
    // for a class/property node reached only through a multi-graph
    // `FROM`/`GRAPH` merge, since `filter_view` no longer has a `_schema`
    // property key on the (now schema-blind) merged blob to fall back to.
    out.schema_node_ids
        .extend(v.schema_node_ids.iter().cloned());
}

/// The active evaluation context: the dataset, the graph the current scans resolve
/// against (the default, or a `GRAPH`-scoped named graph), the LPG→RDF projection, and
/// the OPTIONAL remote-`SERVICE` client (CONCEPT:MEDULLA-KG.query.sparql-service-federation-client; `None` ⇒ SERVICE is unavailable).
struct Ctx<'a> {
    ds: &'a Dataset<'a>,
    active: &'a dyn RowSource,
    /// Whether the active graph is a default graph with the tree of the core.
    core_tree: bool,
    proj: &'a Projection,
    service: Option<&'a dyn RemoteSparql>,
    /// The values fixed once for the whole query: the `NOW()` instant and the `BASE` that
    /// `IRI()` resolves a relative reference against (MEDULLA-FEDERATED-QUERY-R742.1).
    env: &'a QueryEnv<'a>,
    /// The first coded refusal a FILTER function raised (`CODE: detail`). A refusal is
    /// not a SPARQL expression error: the query ends with it instead of failing the
    /// row safe (MEDULLA-FEDERATED-QUERY-R709.4).
    refusal: &'a std::sync::OnceLock<String>,
    budget: &'a ReadBudget,
    existing: &'a Existing,
}

/// A function from a relative IRI reference to its RFC 3986 resolution against the query `BASE`.
type BaseResolver<'q> = Box<dyn Fn(&str) -> Option<String> + 'q>;

/// The values one query evaluation fixes before it reads a row.
///
/// `NOW()` returns one value for the whole query, so the instant is read once here and every
/// row sees it. `base` resolves the relative references `IRI()` is given; a query with no
/// `BASE` has none, and a relative reference is then an error value.
struct QueryEnv<'q> {
    now: String,
    base: Option<BaseResolver<'q>>,
}

impl<'q> QueryEnv<'q> {
    /// An environment with the current instant and no base.
    fn unbased() -> Self {
        QueryEnv {
            now: now_xsd_datetime(),
            base: None,
        }
    }

    /// An environment for `query`: the current instant and the query's `BASE`, if it has one.
    fn of_query(query: &'q Query) -> Self {
        let base = match query {
            Query::Select { base_iri, .. }
            | Query::Ask { base_iri, .. }
            | Query::Construct { base_iri, .. }
            | Query::Describe { base_iri, .. } => base_iri.as_ref(),
        };
        QueryEnv {
            now: now_xsd_datetime(),
            base: base.map(|base| {
                Box::new(move |reference: &str| {
                    base.resolve(reference)
                        .ok()
                        .map(|resolved| resolved.as_str().to_string())
                }) as BaseResolver<'q>
            }),
        }
    }

    /// Resolve `reference` against the query `BASE`; `None` when the query has no `BASE`
    /// or the reference does not resolve.
    fn resolve(&self, reference: &str) -> Option<String> {
        self.base.as_ref().and_then(|resolve| resolve(reference))
    }
}

impl<'a> Ctx<'a> {
    /// Record a coded refusal; the first one wins.
    fn refuse(&self, coded: String) {
        let _ = self.refusal.set(coded);
    }

    /// End the evaluation with the recorded refusal, if any.
    fn refused<T>(&self, outcome: Result<T, String>) -> Result<T, String> {
        match self.refusal.get() {
            Some(coded) => Err(coded.clone()),
            None => outcome,
        }
    }

    /// Re-scope the context to a different active graph (entering a `GRAPH` block).
    fn with_active(&self, active: &'a dyn RowSource) -> Ctx<'a> {
        Ctx {
            ds: self.ds,
            active,
            core_tree: false,
            proj: self.proj,
            service: self.service,
            env: self.env,
            refusal: self.refusal,
            budget: self.budget,
            existing: self.existing,
        }
    }
}

/// The outcome of evaluating ANY SPARQL query form (CONCEPT:MEDULLA-KG.query.named-graph-support).
#[derive(Debug, Clone)]
pub enum QueryOutcome {
    /// `SELECT` — a solution table.
    Solutions(SparqlResult),
    /// `ASK` — a boolean (`true` iff the pattern has ≥1 solution).
    Boolean(bool),
    /// `CONSTRUCT` / `DESCRIBE` — an RDF graph (a set of triples).
    #[cfg(feature = "rdf")]
    Graph(Vec<oxrdf::Triple>),
}

impl QueryOutcome {
    /// Convert the typed outcome to the flat row table used by tabular wire clients.
    pub fn into_table(self) -> SparqlResult {
        match self {
            QueryOutcome::Solutions(result) => result,
            QueryOutcome::Boolean(value) => {
                let mut solution = Solution::new();
                solution.insert("ask".to_string(), Binding::boolean(value));
                SparqlResult {
                    vars: vec!["ask".to_string()],
                    solutions: vec![solution],
                }
            }
            #[cfg(feature = "rdf")]
            QueryOutcome::Graph(triples) => {
                let vars = vec![
                    "subject".to_string(),
                    "predicate".to_string(),
                    "object".to_string(),
                ];
                let solutions = triples
                    .iter()
                    .filter_map(|triple| {
                        let mut solution = Solution::new();
                        solution.insert(
                            "subject".to_string(),
                            Binding::from_subject(&triple.subject),
                        );
                        solution.insert(
                            "predicate".to_string(),
                            Binding::iri(triple.predicate.as_str()),
                        );
                        solution.insert("object".to_string(), Binding::from_term(&triple.object)?);
                        Some(solution)
                    })
                    .collect();
                SparqlResult { vars, solutions }
            }
        }
    }
}

/// Parse and evaluate any SPARQL query form over a named-graph-aware [`Dataset`].
/// This is the sole execution API. A configured remote `SERVICE` client is explicit;
/// `None` rejects non-SILENT federation rather than selecting another execution path.
pub fn execute(
    ds: &Dataset,
    query_str: &str,
    proj: &Projection,
    service: Option<&dyn RemoteSparql>,
) -> Result<QueryOutcome, String> {
    let q = parse_query(query_str)?;
    evaluate_query(ds, &q, proj, service)
}

/// Evaluate a parsed query of ANY form over a [`Dataset`] under projection `proj`.
///
/// * `SELECT`    → the projected solution table.
/// * `ASK`       → `true` iff the WHERE pattern yields ≥1 solution.
/// * `CONSTRUCT` → the WHERE solutions instantiated against the template triples.
/// * `DESCRIBE`  → the triples describing each bound resource (subject- AND
///   object-position — a minimal concise bounded description over the active graph).
fn evaluate_query(
    ds: &Dataset,
    query: &Query,
    proj: &Projection,
    service: Option<&dyn RemoteSparql>,
) -> Result<QueryOutcome, String> {
    // FROM / FROM NAMED (CONCEPT:MEDULLA-KG.ontology.from-from-named): if the query carries a dataset spec, honor it
    // to scope the active dataset instead of always using the server-registered one.
    // `merged_default` owns the FROM-union view (if any) so it outlives the borrow.
    let merged_default;
    let scoped_ds;
    let ds: &Dataset = match query.dataset().filter(|_| !ds.resolved) {
        Some(qd) => {
            merged_default = if qd.default.is_empty() {
                None
            } else {
                // Default graph = the RDF-merge of every named `FROM <g>` graph.
                let named = qd.default.iter().filter_map(|g| ds.named_graph(g.as_str()));
                Some(source::merged(named)?)
            };
            let default = merged_default
                .as_ref()
                .map_or(ds.default, |merged| merged as &dyn RowSource);
            // Named graphs = the `FROM NAMED <g>` set (all of them if none given).
            let named = match &qd.named {
                Some(names) => names
                    .iter()
                    .filter_map(|g| {
                        ds.named_graph(g.as_str())
                            .map(|v| (g.as_str().to_string(), v))
                    })
                    .collect(),
                None => ds.named.clone(),
            };
            scoped_ds = Dataset {
                default,
                named,
                resolved: false,
                // `FROM` names the whole default graph.
                core_tree: ds.core_tree && qd.default.is_empty(),
                read_max_bytes: ds.read_max_bytes,
            };
            &scoped_ds
        }
        None => ds,
    };
    let refusal = std::sync::OnceLock::new();
    let (budget, existing) = (ReadBudget::of(ds.read_max_bytes), Existing::default());
    let env = QueryEnv::of_query(query);
    let ctx = Ctx {
        ds,
        active: ds.default,
        core_tree: ds.core_tree,
        proj,
        service,
        env: &env,
        refusal: &refusal,
        budget: &budget,
        existing: &existing,
    };
    ctx.refused(evaluate_form(&ctx, query))
}

/// Evaluate the query form under an already-scoped context.
fn evaluate_form(ctx: &Ctx, query: &Query) -> Result<QueryOutcome, String> {
    // MEDULLA-UNIFIED-DATA-PLANE-R764.4: a literal catalog search text over the knob or
    // blank ends the query with its coded refusal even when the query has no solution,
    // where the per-solution check of `eval_catalog_function` never runs.
    let pattern = match query {
        Query::Select { pattern, .. }
        | Query::Ask { pattern, .. }
        | Query::Construct { pattern, .. }
        | Query::Describe { pattern, .. } => pattern,
    };
    if let Some(coded) = catalog_text_refusal(pattern) {
        return Err(coded);
    }
    match query {
        Query::Select { pattern, .. } => {
            let (solutions, _share) = solutions_of(ctx, "the answer", pattern)?;
            let vars = collect_vars(pattern);
            Ok(QueryOutcome::Solutions(SparqlResult { vars, solutions }))
        }
        Query::Ask { pattern, .. } => Ok(QueryOutcome::Boolean(any_solution(ctx, pattern)?)),
        #[cfg(feature = "rdf")]
        Query::Construct {
            template, pattern, ..
        } => {
            let (solutions, _share) = solutions_of(ctx, "the answer", pattern)?;
            Ok(QueryOutcome::Graph(construct_graph(template, &solutions)))
        }
        #[cfg(feature = "rdf")]
        Query::Describe { pattern, .. } => {
            let (solutions, _share) = solutions_of(ctx, "the answer", pattern)?;
            let vars = collect_vars(pattern);
            let described = describe_resources(ctx, &vars, &solutions)?;
            Ok(QueryOutcome::Graph(described))
        }
        #[cfg(not(feature = "rdf"))]
        _ => Err("medulla-rdf SPARQL: CONSTRUCT/DESCRIBE need the `rdf` feature".into()),
    }
}

/// The GeoSPARQL functions `query_str` calls, sorted and deduplicated, each with
/// whether a spatial index served it (MEDULLA-FEDERATED-QUERY-R709.5). The native
/// evaluator has no spatial index on this path, so every function reports
/// `index_used: false`: each candidate geometry is evaluated in the FILTER.
pub fn spatial_functions(
    query_str: &str,
) -> Vec<medulla_query_types::rdf_report::SparqlSpatialUse> {
    const GEOF: &str = "<http://www.opengis.net/def/function/geosparql/";
    let Ok(query) = parse_query(query_str) else {
        return Vec::new();
    };
    let text = query.to_string();
    let mut names: Vec<&str> = text
        .match_indices(GEOF)
        .filter_map(|(at, _)| text[at + GEOF.len()..].split_once('>').map(|(n, _)| n))
        .collect();
    names.sort_unstable();
    names.dedup();
    names
        .into_iter()
        .map(
            |function| medulla_query_types::rdf_report::SparqlSpatialUse {
                function: function.to_string(),
                index_used: false,
            },
        )
        .collect()
}

/// Evaluate just a WHERE graph pattern over a dataset → its raw solutions. Used by the
/// SPARQL UPDATE executor (`DELETE/INSERT … WHERE`) and DESCRIBE.
pub fn eval_where(
    ds: &Dataset,
    pattern: &GraphPattern,
    proj: &Projection,
) -> Result<Vec<Solution>, String> {
    // MEDULLA-UNIFIED-DATA-PLANE-R764.4: the same coded refusal as the query path.
    if let Some(coded) = catalog_text_refusal(pattern) {
        return Err(coded);
    }
    let refusal = std::sync::OnceLock::new();
    let (budget, existing) = (ReadBudget::of(ds.read_max_bytes), Existing::default());
    let env = QueryEnv::unbased();
    let ctx = Ctx {
        ds,
        active: ds.default,
        core_tree: ds.core_tree,
        proj,
        // UPDATE/DESCRIBE WHERE never spans a remote SERVICE (CONCEPT:MEDULLA-KG.query.sparql-service-federation-client).
        service: None,
        env: &env,
        refusal: &refusal,
        budget: &budget,
        existing: &existing,
    };
    let solutions = solutions_of(&ctx, "the solutions of an update", pattern);
    ctx.refused(solutions.map(|(solutions, _share)| solutions))
}

#[cfg(test)]
mod tests {
    include!("sparql/tests/query.rs");
    include!("sparql/tests/filters.rs");
    include!("sparql/tests/builtins.rs");

    #[test]
    fn a_property_node_with_an_iri_type_projects_rdf_type_once() {
        let class = "https://knuckles-team.github.io/ontology/core#Position";
        let raw = super::Projection::raw();
        // A property-graph node (no RDF identity) is typed as its mapped class.
        assert_eq!(
            raw.node_type_iri("source:abc", class),
            Some(format!("<{class}>"))
        );
        // An RDF-loaded node already carries its explicit typing edge.
        assert_eq!(raw.node_type_iri("<https://example.org/p1>", class), None);
        assert_eq!(raw.node_type_iri("_:b0", class), None);
        // A bare type keeps the identity projection's no-synthesis rule.
        assert_eq!(raw.node_type_iri("source:abc", "agent"), None);
        // A namespaced projection keeps an absolute class verbatim.
        let namespaced = super::Projection::from_wire("https://example.org/", "camel");
        assert_eq!(
            namespaced.node_type_iri("x", class),
            Some(format!("<{class}>"))
        );
        assert_eq!(
            namespaced.node_type_iri("x", "world_model"),
            Some("<https://example.org/WorldModel>".to_string())
        );
    }
}
