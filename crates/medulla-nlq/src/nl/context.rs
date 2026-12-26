//! Schema-grounded natural-language planning (MEDULLA-FEDERATED-QUERY-R058.4.7.1, R058.4.8).
//!
//! The planner may only target names the queried graph actually has. A
//! [`SchemaContext`] is read off ONE snapshot: every node label with the
//! property keys stored under it, every edge relationship, and the ontology
//! property names that map onto stored keys. It renders the planner's schema
//! hint, and [`SchemaContext::ground`] validates a parsed candidate against it
//! before anything executes:
//!
//! * a label, property or relationship the graph has passes unchanged;
//! * an ontology name (`assignedTo`) or a spelling variant (`Assigned_To`) of a
//!   stored key (`assigned_to`) is rewritten to the stored key (a repair);
//! * anything else is a typed [`SchemaViolation`], never executed.
//!
//! [`plan_grounded`] runs the bounded correction loop: a parse error or a
//! schema violation goes back to the planner as a typed message, and the loop
//! stops after `max_steps` with every step's text and outcome.

use std::collections::{BTreeMap, BTreeSet};

use medulla_method_contract::contract::Digest256;
use serde::{Deserialize, Serialize};

use medulla_graph_core::graph::GraphView;
use medulla_query_types::nl_query::{CertifiedTermUse, NlCorrection, NlDialect};
use medulla_query_types::wire::{Op, OpKind, Plan, Pred};

use super::certified::{
    certified_hint, check_certified_definitions, corrections_hint, CertifiedTerm,
};
use super::ground_sources::{self, IdentifierFamily, SourceCatalogs};
use super::{enforce_budget, NlPlanner, NlQueryBudget, NlQueryError};

/// Labels kept in the schema hint (MEDULLA-FEDERATED-QUERY-R058.4.2).
pub const MAX_LABELS: usize = 60;
/// Properties listed per label in the schema hint (MEDULLA-FEDERATED-QUERY-R058.4.2).
pub const MAX_PROPERTIES_PER_LABEL: usize = 16;
/// Default and maximum planner steps of one request (MEDULLA-FEDERATED-QUERY-R058.4.1).
pub const DEFAULT_MAX_STEPS: usize = 3;
/// Upper bound on `max_steps`.
pub const MAX_STEPS: usize = 4;
/// Lower bound on `max_steps`.
pub const MIN_STEPS: usize = 1;
/// Catalog tables kept in the context (MEDULLA-FEDERATED-QUERY-R058.4.1).
pub const MAX_TABLES: usize = 60;
/// Columns kept per catalog table (MEDULLA-FEDERATED-QUERY-R058.4.1).
pub const MAX_COLUMNS_PER_TABLE: usize = 64;

/// The dialects that have a natural-language planner today, in the order a tie in
/// `auto` choice resolves (MEDULLA-FEDERATED-QUERY-R058.4.2): UQL, the SQL planner of
/// MEDULLA-FEDERATED-QUERY-R058.4.10 and the SPARQL planner of
/// MEDULLA-FEDERATED-QUERY-R058.4.11. A deployment offers the subset whose planner is
/// configured.
pub const PLANNER_DIALECTS: [NlDialect; 3] = [NlDialect::Uql, NlDialect::Sql, NlDialect::Sparql];

/// A request asked for a `max_steps` outside `1..=4` (MEDULLA-FEDERATED-QUERY-R058.4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StepsInvalid {
    /// The refused value.
    pub requested: u32,
}

impl StepsInvalid {
    /// The registered refusal code.
    pub fn code(&self) -> &'static str {
        "NL_STEPS_INVALID"
    }
}

impl std::fmt::Display for StepsInvalid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "max_steps {} is outside {MIN_STEPS}..={MAX_STEPS}",
            self.requested
        )
    }
}

impl std::error::Error for StepsInvalid {}

/// The planner step budget of a request: absent means [`DEFAULT_MAX_STEPS`],
/// present must lie in `1..=4` (MEDULLA-FEDERATED-QUERY-R058.4.1).
pub fn resolve_max_steps(requested: Option<u32>) -> Result<usize, StepsInvalid> {
    match requested {
        None => Ok(DEFAULT_MAX_STEPS),
        Some(n) if (MIN_STEPS as u32..=MAX_STEPS as u32).contains(&n) => Ok(n as usize),
        Some(requested) => Err(StepsInvalid { requested }),
    }
}

/// One SQL catalog table visible to the caller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NlTable {
    /// Table name.
    pub name: String,
    /// Column names, at most [`MAX_COLUMNS_PER_TABLE`].
    pub columns: Vec<String>,
}

/// One ontology property, reduced to what grounding needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OntologyProperty {
    /// IRI local name, e.g. `assignedTo`.
    pub name: String,
    /// `rdfs:label`, e.g. `assigned to`.
    pub label: Option<String>,
    /// `rdfs:domain` local names; empty means any label.
    pub domains: Vec<String>,
}

/// What the graph stores under one label.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct LabelSchema {
    /// Nodes seen with this label in the snapshot.
    pub nodes: usize,
    /// Property keys stored on those nodes.
    pub fields: BTreeSet<String>,
    /// Ontology property name → the stored key it maps onto.
    pub ontology: BTreeMap<String, String>,
}

/// The labels, properties and relationships one graph snapshot holds.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SchemaContext {
    labels: BTreeMap<String, LabelSchema>,
    /// SQL catalog tables visible to the caller (MEDULLA-FEDERATED-QUERY-R058.4.1).
    tables: Vec<NlTable>,
    /// RDF properties of the composed ontology (MEDULLA-FEDERATED-QUERY-R058.4.1).
    properties: BTreeSet<String>,
    /// SHA-256 (64 lowercase hex) of the canonical bytes of labels, tables and
    /// properties; empty until [`SchemaContext::seal`] runs.
    digest: String,
    relationships: BTreeSet<String>,
    unlabelled: LabelSchema,
    edge_schemas: BTreeMap<String, LabelSchema>,
    untyped_edges: LabelSchema,
    /// Federation sources the owner-scoped served registry authorizes. An
    /// absent catalog refuses foreign stages rather than inventing authority.
    foreign_sources: Option<BTreeSet<String>>,
    /// Caller-authorized catalogs of the source-native identifier families
    /// (MEDULLA-FEDERATED-QUERY-R058.4.7.2).
    #[serde(default)]
    sources: SourceCatalogs,
    /// Attribute keys of event nodes (a numeric `ts` and an `attrs` object) in the snapshot.
    #[serde(default)]
    event_attributes: BTreeSet<String>,
}

impl Default for SchemaContext {
    fn default() -> Self {
        let mut context = Self {
            labels: BTreeMap::new(),
            tables: Vec::new(),
            properties: BTreeSet::new(),
            digest: String::new(),
            relationships: BTreeSet::new(),
            unlabelled: LabelSchema::default(),
            edge_schemas: BTreeMap::new(),
            untyped_edges: LabelSchema::default(),
            foreign_sources: None,
            sources: SourceCatalogs::default(),
            event_attributes: BTreeSet::new(),
        };
        context.seal();
        context
    }
}

/// A name in a candidate plan that the graph does not have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SchemaViolation {
    /// `MATCH (:Label)` names a label no node carries.
    UnknownLabel { label: String, known: Vec<String> },
    /// A predicate names a property no node in scope stores.
    UnknownProperty {
        property: String,
        labels: Vec<String>,
        known: Vec<String>,
    },
    /// A traversal names a relationship no edge carries.
    UnknownRelationship {
        relationship: String,
        known: Vec<String>,
    },
    /// `FOREIGN` names a source the caller has not registered.
    UnknownSource { source: String, known: Vec<String> },
    /// An inline foreign adapter has no owner-scoped registry identity to ground.
    UnboundForeignSource,
    /// A source-native identifier (decision-record column, series, CEP attribute,
    /// UDF id, RDF IRI) the caller's catalog for that family does not hold
    /// (MEDULLA-FEDERATED-QUERY-R058.4.7.2).
    UnknownIdentifier {
        family: IdentifierFamily,
        identifier: String,
        known: Vec<String>,
    },
}

impl SchemaViolation {
    /// The stable reason code a refusal carries.
    pub fn code(&self) -> &'static str {
        match self {
            Self::UnknownLabel { .. } => "NL_SCHEMA_UNKNOWN_LABEL",
            Self::UnknownProperty { .. } => "NL_SCHEMA_UNKNOWN_PROPERTY",
            Self::UnknownRelationship { .. } => "NL_SCHEMA_UNKNOWN_RELATIONSHIP",
            Self::UnknownSource { .. } => "NL_SCHEMA_UNKNOWN_SOURCE",
            Self::UnboundForeignSource => "NL_SCHEMA_UNBOUND_FOREIGN_SOURCE",
            Self::UnknownIdentifier { .. } => "NL_IDENTIFIER_UNKNOWN",
        }
    }
}

impl std::fmt::Display for SchemaViolation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let code = self.code();
        match self {
            Self::UnknownLabel { label, known } => write!(
                f,
                "{code}: label `{label}` is not in the graph (labels: {})",
                list(known)
            ),
            Self::UnknownProperty {
                property,
                labels,
                known,
            } => write!(
                f,
                "{code}: property `{property}` is not stored on {} (properties: {})",
                list(labels),
                list(known)
            ),
            Self::UnknownRelationship {
                relationship,
                known,
            } => write!(
                f,
                "{code}: relationship `{relationship}` is not in the graph (relationships: {})",
                list(known)
            ),
            Self::UnboundForeignSource => write!(f,
                "{code}: foreign stage has no owner-scoped schema identity; bind the source registry and name a registered source"),
            Self::UnknownIdentifier {
                family,
                identifier,
                known,
            } => write!(
                f,
                "{code}{{family: {}}}: `{identifier}` is not in the caller's {} catalog (known: {})",
                family.as_str(),
                family.as_str(),
                list(known)
            ),
            Self::UnknownSource { source, known } => write!(
                f,
                "{code}: foreign source `{source}` is not registered (sources: {})",
                list(known)
            ),
        }
    }
}

fn list(names: &[String]) -> String {
    if names.is_empty() {
        "none".to_string()
    } else {
        names.join(", ")
    }
}

/// One rename grounding applied: the planner's name and the stored name it ran as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Repair {
    pub from: String,
    pub to: String,
}

/// A candidate plan that only names what the graph has.
#[derive(Debug, Clone, PartialEq)]
pub struct Grounded {
    pub plan: Plan,
    pub repairs: Vec<Repair>,
}

/// One planner step: the text it produced and what happened to it
/// (MEDULLA-FEDERATED-QUERY-R058.4.1). `dialect` is always `uql` today.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NlPlanStep {
    pub dialect: String,
    pub query_text: String,
    pub outcome: String,
}

/// The result of the bounded correction loop: the UQL that will run (the
/// planner's text, or its canonical form after a repair), the parsed plan,
/// and every step.
#[derive(Debug, Clone)]
pub struct GroundedCandidate {
    pub uql: String,
    pub plan: Plan,
    pub steps: Vec<NlPlanStep>,
    pub repairs: Vec<Repair>,
    /// The certified terms the accepted candidate used (MEDULLA-FEDERATED-QUERY-R058.6).
    pub certified: Vec<CertifiedTermUse>,
}

/// Lower-case alphanumerics only: `assigned_to`, `assignedTo` and `assigned to`
/// all normalize to `assignedto`.
fn norm(name: &str) -> String {
    name.chars()
        .filter(char::is_ascii_alphanumeric)
        .map(|c| c.to_ascii_lowercase())
        .collect()
}

/// Which labels the rows flowing into an op can carry.
#[derive(Debug, Clone)]
enum Scope {
    /// Rows come from these labels.
    Labels(BTreeSet<String>),
    /// Rows can be any local node.
    AnyLocal,
    /// Stored edge properties, restricted to a relationship when present.
    Edges(Option<String>),
}

/// Fusion returns the union of its branches' local node scopes. Foreign rows
/// carry ids and scores only; property filters rematerialize the local snapshot.
#[cfg(feature = "text")]
fn union_scope(left: Scope, right: Scope) -> Scope {
    match (left, right) {
        (Scope::Labels(mut left), Scope::Labels(right)) => {
            left.extend(right);
            Scope::Labels(left)
        }
        _ => Scope::AnyLocal,
    }
}

impl SchemaContext {
    /// The one schema read of a natural-language request
    /// (MEDULLA-FEDERATED-QUERY-R058.4.3): the labels, keys and relationships of
    /// `view`, the composed ontology `properties` linked onto stored keys, and the
    /// SQL catalog `tables` the caller can see. The caller runs it once per request
    /// and every planner step reads the result.
    pub fn from_graph_schema(
        view: &GraphView,
        properties: &[OntologyProperty],
        tables: Vec<NlTable>,
    ) -> Self {
        let mut context = Self::from_view(view);
        context.link_ontology(properties);
        context.set_tables(tables);
        context
    }

    /// Collect labels, property keys and relationships from `view`.
    pub fn from_view(view: &GraphView) -> Self {
        let mut context = Self::default();
        for blob in view.node_properties.values() {
            if let Ok(serde_json::Value::Object(props)) =
                medulla_types::msgpack::decode_property_value(blob.as_slice())
            {
                context.observe_node(&props);
            }
        }
        for blobs in view.edge_properties.values() {
            for blob in blobs {
                if let Ok(serde_json::Value::Object(props)) =
                    medulla_types::msgpack::decode_property_value(blob.as_slice())
                {
                    let schema =
                        if let Some(rel) = props.get("relationship").and_then(|v| v.as_str()) {
                            context.observe_relationship(rel);
                            context.edge_schemas.entry(rel.to_string()).or_default()
                        } else {
                            &mut context.untyped_edges
                        };
                    schema.fields.extend(props.keys().cloned());
                }
            }
        }
        context.seal();
        context
    }

    /// The digest of the canonical bytes of the label names, the tables and the
    /// properties (MEDULLA-FEDERATED-QUERY-R058.4.1): SHA-256 as 64 lowercase hex.
    pub fn compute_digest(&self) -> String {
        let labels: Vec<&String> = self.labels.keys().collect();
        let bytes = serde_json::to_vec(&(labels, &self.tables, &self.properties))
            .expect("strings and vectors always serialize");
        Digest256::sha256(&bytes).to_hex()
    }

    /// Store the current digest; construction and every bulk mutator call it.
    pub fn seal(&mut self) {
        self.digest = self.compute_digest();
    }

    /// The stored digest.
    pub fn digest(&self) -> &str {
        &self.digest
    }

    /// Refuse a deserialized context whose stored digest is not its content's.
    pub fn validate(&self) -> Result<(), String> {
        let expected = self.compute_digest();
        if self.digest == expected {
            Ok(())
        } else {
            Err(format!(
                "schema context digest `{}` does not match its content `{expected}`",
                self.digest
            ))
        }
    }

    /// Set the caller-visible SQL catalog tables, sorted by name and capped at
    /// [`MAX_TABLES`] tables of [`MAX_COLUMNS_PER_TABLE`] columns each.
    pub fn set_tables(&mut self, mut tables: Vec<NlTable>) {
        tables.sort_by(|a, b| a.name.cmp(&b.name));
        tables.dedup_by(|a, b| a.name == b.name);
        tables.truncate(MAX_TABLES);
        for table in &mut tables {
            table.columns.truncate(MAX_COLUMNS_PER_TABLE);
        }
        self.tables = tables;
        self.seal();
    }

    /// The catalog tables.
    pub fn tables(&self) -> &[NlTable] {
        &self.tables
    }

    /// The ontology properties.
    pub fn properties(&self) -> &BTreeSet<String> {
        &self.properties
    }

    /// Record one node's labels and property keys.
    pub fn observe_node(&mut self, props: &serde_json::Map<String, serde_json::Value>) {
        self.digest.clear();
        if props.get("ts").is_some_and(serde_json::Value::is_u64) {
            if let Some(serde_json::Value::Object(attrs)) = props.get("attrs") {
                self.event_attributes.extend(attrs.keys().cloned());
            }
        }
        let labels = node_labels(props);
        if labels.is_empty() {
            self.unlabelled.nodes += 1;
            self.unlabelled.fields.extend(props.keys().cloned());
        }
        for label in labels {
            let entry = self.labels.entry(label).or_default();
            entry.nodes += 1;
            // Label-bearing keys remain queryable SQL properties too.
            entry.fields.extend(props.keys().cloned());
        }
    }

    /// Record one edge relationship.
    pub fn observe_relationship(&mut self, relationship: &str) {
        if !relationship.is_empty() {
            self.relationships.insert(relationship.to_string());
        }
    }

    /// Map ontology property names onto the stored keys they name
    /// (MEDULLA-FEDERATED-QUERY-R058.4.8). A property maps onto a stored key of a
    /// label in its domain (any label when it declares none) when the key
    /// normalizes to the property's local name or its `rdfs:label`.
    pub fn link_ontology(&mut self, properties: &[OntologyProperty]) {
        self.properties
            .extend(properties.iter().map(|p| p.name.clone()));
        self.seal();
        for property in properties {
            let names: BTreeSet<String> = std::iter::once(norm(&property.name))
                .chain(property.label.as_deref().map(norm))
                .filter(|n| !n.is_empty())
                .collect();
            for (label, schema) in &mut self.labels {
                if in_domain(label, &property.domains) {
                    link_property(schema, &property.name, &names);
                }
            }
        }
    }

    /// Declare the federation sources the caller may name in `FOREIGN`.
    pub fn declare_foreign_sources(&mut self, sources: BTreeSet<String>) {
        self.foreign_sources = Some(sources);
    }

    /// Bind the caller-authorized catalogs of the source-native identifier families
    /// (MEDULLA-FEDERATED-QUERY-R058.4.7.2). A family left `None` stays unchecked. The
    /// CEP catalog is the snapshot's event attributes joined with any names given.
    pub fn declare_source_catalogs(&mut self, mut catalogs: SourceCatalogs) {
        if let Some(cep) = catalogs.cep_attributes.as_mut() {
            cep.extend(self.event_attributes.iter().cloned());
        }
        self.sources = catalogs;
    }

    /// True when the snapshot holds no labelled node.
    pub fn is_empty(&self) -> bool {
        self.labels.is_empty()
    }

    /// The label schema for `label`, if the graph has it.
    pub fn label(&self, label: &str) -> Option<&LabelSchema> {
        self.labels.get(label)
    }

    /// The relationships edges carry.
    pub fn relationships(&self) -> &BTreeSet<String> {
        &self.relationships
    }

    /// The schema hint for `question`: labels with node counts, their properties
    /// (ontology-mapped ones as `ontologyName = stored_key`, then the ones the
    /// question mentions, capped per label), and the relationships.
    pub fn hint(&self, question: &str) -> String {
        if self.labels.is_empty() && self.unlabelled.nodes == 0 {
            return "The graph holds no labelled nodes.".to_string();
        }
        let tokens = question_tokens(question);
        let mut out = String::from(
            "Graph schema. Use ONLY these labels, properties and relationships; \
             property names are case-sensitive. WHERE compares properties; RETURN takes \
             score channels and, in a query that opens with MATCH, `label` and \
             properties.\nLabels:\n",
        );
        for (label, schema) in self.ranked_labels(&tokens) {
            out.push_str(&format!(
                "  :{label} ({} nodes): {}\n",
                schema.nodes,
                hint_fields(schema, &tokens).join(", ")
            ));
        }
        if self.unlabelled.nodes > 0 {
            out.push_str(&format!(
                "  Unlabelled ({} nodes, use MATCH ()): {}\n",
                self.unlabelled.nodes,
                hint_fields(&self.unlabelled, &tokens).join(", ")
            ));
        }
        out.push_str(&format!(
            "Relationships: {}\n",
            list(&self.relationships.iter().cloned().collect::<Vec<_>>())
        ));
        for (rel, schema) in &self.edge_schemas {
            out.push_str(&format!(
                "  Edge :{rel} properties: {}\n",
                hint_fields(schema, &tokens).join(", ")
            ));
        }
        if !self.tables.is_empty() {
            // The caller's readable SQL catalog tables are part of the one context
            // every planner step reads (MEDULLA-FEDERATED-QUERY-R058.4.3).
            out.push_str("SQL tables:\n");
            for table in &self.tables {
                out.push_str(&format!(
                    "  {} ({})\n",
                    table.name,
                    table.columns.join(", ")
                ));
            }
        }
        if let Some(sources) = &self.foreign_sources {
            out.push_str(&format!(
                "Foreign sources: {}\n",
                list(&sources.iter().cloned().collect::<Vec<_>>())
            ));
        }
        out
    }

    /// Labels in hint order: those the question names first, then by node count.
    fn ranked_labels(&self, tokens: &BTreeSet<String>) -> Vec<(&String, &LabelSchema)> {
        let mut labels: Vec<(&String, &LabelSchema)> = self.labels.iter().collect();
        labels.sort_by_key(|(label, schema)| {
            (
                !mentions(tokens, label),
                std::cmp::Reverse(schema.nodes),
                (*label).clone(),
            )
        });
        labels.truncate(MAX_LABELS);
        labels
    }

    /// Link the request to the schema (MEDULLA-FEDERATED-QUERY-R058.4.2). Each label,
    /// catalog table and ontology property scores `shared_tokens / request_tokens`,
    /// where a shared token is a request token that names the item or one of its
    /// parts (plural `s` ignored). Only items with a nonzero score are linked. They
    /// sort by score, then by name ascending, and are kept to at most
    /// [`MAX_LABELS`] labels, [`MAX_TABLES`] tables and [`MAX_PROPERTIES_PER_LABEL`]
    /// properties per label; the ontology properties follow the label cap.
    /// The request tokens come from the one tokenizer, `question_tokens`.
    pub fn link_schema(&self, request: &str) -> LinkedSchema {
        let tokens = question_tokens(request);
        let label_names: Vec<&String> = self.labels.keys().collect();
        let labels = rank_linked(&label_names, &tokens, MAX_LABELS);
        let tables = rank_linked(
            &self.tables.iter().map(|t| &t.name).collect::<Vec<_>>(),
            &tokens,
            MAX_TABLES,
        );
        let properties = rank_linked(
            &self.properties.iter().collect::<Vec<_>>(),
            &tokens,
            MAX_LABELS,
        );
        let label_properties = labels
            .iter()
            .filter_map(|label| {
                let schema = self.labels.get(label)?;
                let fields: Vec<&String> = schema.fields.iter().collect();
                Some((
                    label.clone(),
                    rank_linked(&fields, &tokens, MAX_PROPERTIES_PER_LABEL),
                ))
            })
            .collect();
        LinkedSchema {
            labels,
            tables,
            properties,
            label_properties,
        }
    }

    /// Validate `plan` against the snapshot and rewrite ontology names and
    /// spelling variants to the stored names (MEDULLA-FEDERATED-QUERY-R058.4.7.1).
    pub fn ground(&self, plan: &Plan) -> Result<Grounded, SchemaViolation> {
        let mut repairs = Vec::new();
        self.ground_source_native(&plan.ops)?;
        let (ops, _) = self.ground_ops(&plan.ops, Scope::AnyLocal, &mut repairs)?;
        Ok(Grounded {
            plan: Plan::new(ops),
            repairs,
        })
    }

    fn ground_ops(
        &self,
        ops: &[Op],
        mut scope: Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<(Vec<Op>, Scope), SchemaViolation> {
        let mut out = Vec::with_capacity(ops.len());
        let mut node_rows = false;
        for op in ops {
            if let (true, Op::Project { channels }) = (node_rows, op) {
                let channels = self.ground_columns(channels, &scope, repairs)?;
                out.push(Op::Project { channels });
                continue;
            }
            let (grounded, next) = self.ground_op(op, scope, repairs)?;
            node_rows = match op {
                Op::Scan { .. } | Op::ScanAll {} => true,
                other => node_rows && keeps_node_rows(other),
            };
            out.push(grounded);
            scope = next;
        }
        Ok((out, scope))
    }

    /// `RETURN` over the nodes a `MATCH` scanned: a name that is neither a score channel
    /// nor `label` is a node-property column (MEDULLA-TYPED-PACKS-R802.8), so it is
    /// resolved like a predicate property.
    fn ground_columns(
        &self,
        channels: &[String],
        scope: &Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<Vec<String>, SchemaViolation> {
        let scores = OpKind::score_channels();
        channels
            .iter()
            .map(|name| {
                if scores.contains(&name.as_str()) || name == "label" {
                    Ok(name.clone())
                } else {
                    self.resolve_property(name, scope, repairs)
                }
            })
            .collect()
    }

    fn ground_op(
        &self,
        op: &Op,
        scope: Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<(Op, Scope), SchemaViolation> {
        match op {
            Op::Scan { label } => self.ground_scan(label, repairs),
            Op::ScanAll {} => Ok((op.clone(), Scope::AnyLocal)),
            Op::Filter { preds } => {
                let preds = self.ground_preds(preds, &scope, repairs)?;
                Ok((Op::Filter { preds }, scope))
            }
            Op::Traverse { rel, min, max } => {
                let rel = self.resolve_relationship(rel, repairs)?;
                let (min, max) = (*min, *max);
                Ok((Op::Traverse { rel, min, max }, Scope::AnyLocal))
            }
            Op::Expand { .. } | Op::Propagate { .. } => {
                Ok((self.ground_edge_op(op, repairs)?, Scope::AnyLocal))
            }
            #[cfg(feature = "text")]
            Op::FuseRrf { branches, k } => {
                let mut grounded = Vec::with_capacity(branches.len());
                let mut output_scope: Option<Scope> = None;
                for branch in branches {
                    let (ops, branch_scope) = self.ground_ops(branch, scope.clone(), repairs)?;
                    grounded.push(ops);
                    output_scope = Some(match output_scope {
                        None => branch_scope,
                        Some(previous) => union_scope(previous, branch_scope),
                    });
                }
                Ok((
                    Op::FuseRrf {
                        branches: grounded,
                        k: *k,
                    },
                    output_scope.unwrap_or(scope),
                ))
            }
            Op::Foreign { name } => {
                self.check_foreign_source(name)?;
                Ok((op.clone(), Scope::AnyLocal))
            }
            #[cfg(feature = "federation")]
            Op::ForeignScan { source, .. } => {
                match source.as_ref() {
                    medulla_query_types::wire::ForeignSourceSpec::Named { name } => {
                        self.check_foreign_source(name)?
                    }
                    _ => return Err(SchemaViolation::UnboundForeignSource),
                }
                // JOIN intersects the incoming ids, or reads the foreign source as the
                // first stage. Both paths later rematerialize properties from this same
                // local snapshot.
                Ok((op.clone(), Scope::AnyLocal))
            }
            Op::Attribute {
                input,
                value,
                method,
            } => {
                use medulla_query_types::wire::{AttributionInput, AttributionMethod};
                let mut input = input.clone();
                let mut method = method.clone();
                if let AttributionInput::Property { name } = &mut input {
                    *name = self.resolve_property(name, &scope, repairs)?;
                }
                if let AttributionMethod::Owen { by } = &mut method {
                    *by = self.resolve_property(by, &scope, repairs)?;
                }
                Ok((
                    Op::Attribute {
                        input,
                        value: *value,
                        method,
                    },
                    scope,
                ))
            }
            #[cfg(feature = "owl")]
            Op::SparqlBgp { .. } | Op::Reason { .. } => Ok((op.clone(), Scope::AnyLocal)),
            #[cfg(feature = "geo")]
            Op::SpatialScan { layer, bbox } => {
                let layer = self.resolve_label(layer, repairs)?;
                Ok((Op::SpatialScan { layer, bbox: *bbox }, Scope::AnyLocal))
            }
            #[cfg(feature = "tensor")]
            Op::TensorScan { layer } => {
                let layer = self.resolve_label(layer, repairs)?;
                Ok((Op::TensorScan { layer }, Scope::AnyLocal))
            }
            Op::DecisionScan { .. } => Ok((op.clone(), Scope::AnyLocal)),
            #[cfg(feature = "timeseries")]
            Op::Window { .. }
            | Op::WindowAgg { .. }
            | Op::TsScan { .. }
            | Op::SensorFuse { .. }
            | Op::SensorAlign { .. }
            | Op::Events { .. } => Ok((op.clone(), Scope::AnyLocal)),
            #[cfg(feature = "wasm-udf")]
            Op::Udf { .. } => Ok((op.clone(), Scope::AnyLocal)),
            #[cfg(feature = "stream")]
            Op::Cep { .. } => Ok((op.clone(), Scope::AnyLocal)),
            #[cfg(feature = "epistemic")]
            Op::EvidenceFor { .. }
            | Op::EvidenceForEach
            | Op::Contradicts { .. }
            | Op::ContradictsEach
            | Op::SupportedBy { .. }
            | Op::ExplainBelief { .. } => Ok((op.clone(), Scope::AnyLocal)),
            _ => Ok((op.clone(), scope)),
        }
    }

    /// Check every source-native identifier of `ops` against its family's catalog
    /// (MEDULLA-FEDERATED-QUERY-R058.4.7.2): one arm per family, each calling the
    /// grounding function of [`ground_sources`]. Nothing is rewritten.
    fn ground_source_native(&self, ops: &[Op]) -> Result<(), SchemaViolation> {
        let derived = derived_channels(ops);
        self.ground_source_ops(ops, &derived)
    }

    fn ground_source_ops(
        &self,
        ops: &[Op],
        derived: &BTreeSet<String>,
    ) -> Result<(), SchemaViolation> {
        let _ = derived;
        for op in ops {
            match op {
                Op::DecisionScan { preds } => {
                    let mut columns = Vec::new();
                    for pred in preds {
                        pred_columns(pred, &mut columns);
                    }
                    ground_sources::ground_decision_records(&self.sources, &columns)?;
                }
                #[cfg(feature = "timeseries")]
                Op::TsScan { series, .. } => {
                    ground_sources::ground_timeseries(&self.sources, series)?;
                }
                #[cfg(feature = "timeseries")]
                Op::Events { channels } => {
                    ground_sources::ground_series_channels(&self.sources, channels, derived)?;
                }
                #[cfg(feature = "stream")]
                Op::Cep { pattern } => {
                    let attributes = cep_attributes(pattern);
                    ground_sources::ground_cep(&self.sources, &attributes, derived)?;
                }
                #[cfg(feature = "wasm-udf")]
                Op::Udf { id } => ground_sources::ground_udf(&self.sources, id)?,
                #[cfg(feature = "owl")]
                Op::SparqlBgp { query, .. } => ground_sources::ground_rdf(&self.sources, query)?,
                #[cfg(feature = "owl")]
                Op::Reason {
                    target_class,
                    ontology,
                } if ontology.is_empty() => {
                    ground_sources::ground_rdf_class(&self.sources, target_class)?;
                }
                #[cfg(feature = "text")]
                Op::FuseRrf { branches, .. } => {
                    for branch in branches {
                        self.ground_source_ops(branch, derived)?;
                    }
                }
                _ => {}
            }
        }
        Ok(())
    }

    fn check_foreign_source(&self, name: &str) -> Result<(), SchemaViolation> {
        match &self.foreign_sources {
            Some(sources) if !sources.contains(name) => Err(SchemaViolation::UnknownSource {
                source: name.to_string(),
                known: sources.iter().cloned().collect(),
            }),
            None => Err(SchemaViolation::UnboundForeignSource),
            _ => Ok(()),
        }
    }

    /// `MATCH (:label)` always reads the local snapshot, even when a later
    /// stage replaces its rows with foreign data.
    fn ground_scan(
        &self,
        label: &str,
        repairs: &mut Vec<Repair>,
    ) -> Result<(Op, Scope), SchemaViolation> {
        let label = self.resolve_label(label, repairs)?;
        let scope = Scope::Labels(BTreeSet::from([label.clone()]));
        Ok((Op::Scan { label }, scope))
    }

    /// `Expand`/`Propagate`: resolve the optional relationship name.
    fn ground_edge_op(&self, op: &Op, repairs: &mut Vec<Repair>) -> Result<Op, SchemaViolation> {
        let mut op = op.clone();
        let (rel, edge_preds) = match &mut op {
            Op::Expand {
                rel, edge_preds, ..
            }
            | Op::Propagate {
                rel, edge_preds, ..
            } => (rel, edge_preds),
            _ => return Ok(op),
        };
        if let Some(name) = rel.as_ref() {
            *rel = Some(self.resolve_relationship(name, repairs)?);
        }
        *edge_preds = self.ground_preds(edge_preds, &Scope::Edges(rel.clone()), repairs)?;
        Ok(op)
    }

    fn ground_preds(
        &self,
        preds: &[Pred],
        scope: &Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<Vec<Pred>, SchemaViolation> {
        preds
            .iter()
            .map(|pred| self.ground_pred(pred, scope, repairs))
            .collect()
    }

    fn ground_pred(
        &self,
        pred: &Pred,
        scope: &Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<Pred, SchemaViolation> {
        let mut pred = pred.clone();
        match &mut pred {
            Pred::And { preds } | Pred::Or { preds } => {
                *preds = self.ground_preds(preds, scope, repairs)?;
            }
            Pred::Not { pred: inner } => {
                **inner = self.ground_pred(inner, scope, repairs)?;
            }
            Pred::JsonPath { path, .. } => {
                // The snapshot schema records top-level keys, not document
                // shapes. Check the root key; deeper path segments keep their
                // existing JSONPath semantics and are never guessed.
                if let Some(medulla_graph_row_rules::jsonpath::Segment::Key(key)) =
                    medulla_graph_row_rules::jsonpath::parse_path(path)
                        .as_deref()
                        .and_then(|p| p.first())
                {
                    let schemas = self.scope_schemas(scope);
                    let fields: BTreeSet<&String> =
                        schemas.iter().flat_map(|s| s.fields.iter()).collect();
                    if !fields.iter().any(|field| field.as_str() == key) {
                        return Err(self.unknown_property(key, scope, &fields));
                    }
                }
            }
            other => {
                if let Some(prop) = pred_property(other) {
                    *prop = self.resolve_property(prop, scope, repairs)?;
                }
            }
        }
        Ok(pred)
    }

    fn resolve_label(
        &self,
        label: &str,
        repairs: &mut Vec<Repair>,
    ) -> Result<String, SchemaViolation> {
        if self.labels.contains_key(label) {
            return Ok(label.to_string());
        }
        match unique_match(self.labels.keys(), label) {
            Some(found) => Ok(repaired(repairs, label, found)),
            None => Err(SchemaViolation::UnknownLabel {
                label: label.to_string(),
                known: self.labels.keys().take(MAX_LABELS).cloned().collect(),
            }),
        }
    }

    fn resolve_relationship(
        &self,
        rel: &str,
        repairs: &mut Vec<Repair>,
    ) -> Result<String, SchemaViolation> {
        if self.relationships.contains(rel) {
            return Ok(rel.to_string());
        }
        match unique_match(self.relationships.iter(), rel) {
            Some(found) => Ok(repaired(repairs, rel, found)),
            None => Err(SchemaViolation::UnknownRelationship {
                relationship: rel.to_string(),
                known: self.relationships.iter().cloned().collect(),
            }),
        }
    }

    fn resolve_property(
        &self,
        prop: &str,
        scope: &Scope,
        repairs: &mut Vec<Repair>,
    ) -> Result<String, SchemaViolation> {
        let schemas = self.scope_schemas(scope);
        if (prop == "id" && !matches!(scope, Scope::Edges(_)))
            || schemas.iter().any(|s| s.fields.contains(prop))
        {
            return Ok(prop.to_string());
        }
        if let Some(stored) = ontology_target(&schemas, prop) {
            return Ok(repaired(repairs, prop, stored));
        }
        let fields: BTreeSet<&String> = schemas.iter().flat_map(|s| s.fields.iter()).collect();
        match unique_match(fields.iter().copied(), prop) {
            Some(found) => Ok(repaired(repairs, prop, found)),
            None => Err(self.unknown_property(prop, scope, &fields)),
        }
    }

    /// The stored schemas against which this operation reads properties.
    fn scope_schemas(&self, scope: &Scope) -> Vec<&LabelSchema> {
        match scope {
            Scope::AnyLocal => self
                .labels
                .values()
                .chain(std::iter::once(&self.unlabelled))
                .collect(),
            Scope::Edges(Some(rel)) => self.edge_schemas.get(rel).into_iter().collect(),
            Scope::Edges(None) => self
                .edge_schemas
                .values()
                .chain(std::iter::once(&self.untyped_edges))
                .collect(),
            Scope::Labels(labels) => labels
                .iter()
                .filter_map(|label| self.labels.get(label))
                .collect(),
        }
    }

    fn unknown_property(
        &self,
        prop: &str,
        scope: &Scope,
        fields: &BTreeSet<&String>,
    ) -> SchemaViolation {
        let labels = match scope {
            Scope::Labels(labels) => labels.iter().cloned().collect(),
            Scope::Edges(Some(rel)) => vec![format!("edges :{rel}")],
            Scope::Edges(None) => vec!["any edge".to_string()],
            _ => vec!["any label".to_string()],
        };
        SchemaViolation::UnknownProperty {
            property: prop.to_string(),
            labels,
            known: fields
                .iter()
                .take(MAX_PROPERTIES_PER_LABEL * 2)
                .map(|f| (*f).clone())
                .collect(),
        }
    }
}

/// The columns a decision-log predicate reads.
fn pred_columns(pred: &Pred, out: &mut Vec<String>) {
    match pred {
        Pred::And { preds } | Pred::Or { preds } => {
            preds.iter().for_each(|p| pred_columns(p, out));
        }
        Pred::Not { pred } => pred_columns(pred, out),
        Pred::JsonPath { path, .. } => {
            if let Some(medulla_graph_row_rules::jsonpath::Segment::Key(key)) =
                medulla_graph_row_rules::jsonpath::parse_path(path)
                    .as_deref()
                    .and_then(|p| p.first())
            {
                out.push(key.to_string());
            }
        }
        other => {
            let mut leaf = other.clone();
            if let Some(prop) = pred_property(&mut leaf) {
                out.push(prop.clone());
            }
        }
    }
}

/// Whether a stage passes scanned nodes on as plain node rows. After any other stage a row
/// can carry columns of its own (group keys, foreign cells, series values), which the
/// snapshot's property names do not describe.
fn keeps_node_rows(op: &Op) -> bool {
    match op {
        Op::Filter { .. }
        | Op::Traverse { .. }
        | Op::Expand { .. }
        | Op::Propagate { .. }
        | Op::Rank { .. }
        | Op::RankEmbed { .. }
        | Op::RankNodeDistance { .. }
        | Op::RankMentions {}
        | Op::RankMmr { .. }
        | Op::AsOf { .. }
        | Op::Order { .. }
        | Op::Skip { .. }
        | Op::RequireNonEmpty { .. }
        | Op::Decay { .. }
        | Op::ScoreAtLeast { .. }
        | Op::Attribute { .. }
        | Op::Limit { .. } => true,
        #[cfg(feature = "text")]
        Op::RankText { .. } => true,
        _ => false,
    }
}

/// The value channels a plan's `DERIVE ... AS name` stages define.
fn derived_channels(ops: &[Op]) -> BTreeSet<String> {
    let mut names = BTreeSet::new();
    for op in ops {
        match op {
            #[cfg(feature = "timeseries")]
            Op::Derive { columns } => names.extend(columns.iter().map(|c| c.name.clone())),
            #[cfg(feature = "text")]
            Op::FuseRrf { branches, .. } => {
                for branch in branches {
                    names.extend(derived_channels(branch));
                }
            }
            _ => {}
        }
    }
    names
}

/// Every attribute name a CEP pattern's matchers read.
#[cfg(feature = "stream")]
fn cep_attributes(spec: &medulla_query_types::wire::CepPatternSpec) -> Vec<String> {
    use medulla_query_types::wire::{CepAttrPredSpec, CepMatcherSpec, CepNodeSpec};
    fn matcher(m: &CepMatcherSpec, out: &mut Vec<String>) {
        for pred in &m.preds {
            let (CepAttrPredSpec::Eq { field, .. }
            | CepAttrPredSpec::Gt { field, .. }
            | CepAttrPredSpec::Lt { field, .. }
            | CepAttrPredSpec::Exists { field }) = pred;
            out.push(field.clone());
        }
    }
    fn node(n: &CepNodeSpec, out: &mut Vec<String>) {
        match n {
            CepNodeSpec::Sequence(matchers) => matchers.iter().for_each(|m| matcher(m, out)),
            CepNodeSpec::Within { pattern, .. } => node(pattern, out),
            CepNodeSpec::Absence { a, b, .. } => {
                matcher(a, out);
                matcher(b, out);
            }
        }
    }
    let mut out = Vec::new();
    node(&spec.pattern, &mut out);
    out
}

/// The labels a node carries, under the same keys the engine's label scan reads.
fn node_labels(props: &serde_json::Map<String, serde_json::Value>) -> BTreeSet<String> {
    let mut labels: BTreeSet<String> = medulla_graph_core::graph::NODE_LABEL_KEYS
        .iter()
        .filter_map(|key| props.get(*key).and_then(|v| v.as_str()))
        .map(str::to_string)
        .collect();
    if let Some(list) = props.get("labels").and_then(|v| v.as_array()) {
        labels.extend(list.iter().filter_map(|v| v.as_str()).map(str::to_string));
    }
    labels.retain(|label| !label.is_empty());
    labels
}

fn in_domain(label: &str, domains: &[String]) -> bool {
    domains.is_empty() || domains.iter().any(|d| d == label)
}

/// Link `name` to the one stored key of `schema` whose normal form is in `names`.
fn link_property(schema: &mut LabelSchema, name: &str, names: &BTreeSet<String>) {
    if schema.fields.contains(name) {
        return;
    }
    let mut hits = schema.fields.iter().filter(|f| names.contains(&norm(f)));
    if let (Some(stored), None) = (hits.next(), hits.next()) {
        let stored = stored.clone();
        schema.ontology.insert(name.to_string(), stored);
    }
}

/// The stored key an ontology name maps onto, when every label in scope agrees.
fn ontology_target(schemas: &[&LabelSchema], prop: &str) -> Option<String> {
    let targets: BTreeSet<&String> = schemas
        .iter()
        .filter_map(|s| s.ontology.get(prop))
        .collect();
    let mut targets = targets.into_iter();
    match (targets.next(), targets.next()) {
        (Some(stored), None) => Some(stored.clone()),
        _ => None,
    }
}

/// The one candidate whose normal form equals `name`'s; `None` for zero or several.
fn unique_match<'a>(candidates: impl Iterator<Item = &'a String>, name: &str) -> Option<String> {
    let wanted = norm(name);
    let mut hits = candidates.filter(|c| norm(c) == wanted);
    match (hits.next(), hits.next()) {
        (Some(found), None) => Some(found.clone()),
        _ => None,
    }
}

fn repaired(repairs: &mut Vec<Repair>, from: &str, to: String) -> String {
    repairs.push(Repair {
        from: from.to_string(),
        to: to.clone(),
    });
    to
}

/// The node property a leaf predicate reads.
fn pred_property(pred: &mut Pred) -> Option<&mut String> {
    match pred {
        Pred::Eq { prop, .. }
        | Pred::GtNum { prop, .. }
        | Pred::LtNum { prop, .. }
        | Pred::Cmp { prop, .. }
        | Pred::In { prop, .. }
        | Pred::Between { prop, .. }
        | Pred::IsNull { prop } => Some(prop),
        #[cfg(feature = "geo")]
        Pred::SpatialWithin { column, .. }
        | Pred::SpatialDWithin { column, .. }
        | Pred::SpatialContains { column, .. }
        | Pred::SpatialCovers { column, .. }
        | Pred::SpatialTouches { column, .. }
        | Pred::SpatialCrosses { column, .. }
        | Pred::SpatialOverlaps { column, .. }
        | Pred::SpatialEquals { column, .. }
        | Pred::SpatialDisjoint { column, .. } => Some(column),
        _ => None,
    }
}

/// The labels, tables and RDF properties a request links to, best first
/// (MEDULLA-FEDERATED-QUERY-R058.4.2).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LinkedSchema {
    /// Linked graph labels, at most [`MAX_LABELS`].
    pub labels: Vec<String>,
    /// Linked SQL catalog tables, at most [`MAX_TABLES`].
    pub tables: Vec<String>,
    /// Linked RDF properties of the composed ontology, at most [`MAX_LABELS`].
    pub properties: Vec<String>,
    /// Linked property keys per linked label, at most [`MAX_PROPERTIES_PER_LABEL`] each.
    pub label_properties: BTreeMap<String, Vec<String>>,
}

/// The dialect a request is planned in (MEDULLA-FEDERATED-QUERY-R058.4.2). An explicit
/// dialect with no planner in `available` refuses [`NlQueryError::PlannerUnconfigured`].
/// `auto` scores UQL by linked labels, `sql` by linked tables and `sparql` by linked RDF
/// properties; the highest score wins, and a tie or an all-zero score chooses UQL, then
/// `sql`, then `sparql`.
pub fn choose_dialect(
    requested: NlDialect,
    linked: &LinkedSchema,
    available: &[NlDialect],
) -> Result<NlDialect, NlQueryError> {
    match requested {
        NlDialect::Auto => {
            let mut best = NlDialect::Uql;
            let mut best_score = linked.labels.len();
            for (dialect, score) in [
                (NlDialect::Sql, linked.tables.len()),
                (NlDialect::Sparql, linked.properties.len()),
            ] {
                if available.contains(&dialect) && score > best_score {
                    best = dialect;
                    best_score = score;
                }
            }
            Ok(best)
        }
        explicit if available.contains(&explicit) => Ok(explicit),
        _ => Err(NlQueryError::PlannerUnconfigured),
    }
}

/// Names with a nonzero overlap with the request tokens: score descending, then name
/// ascending, truncated to `keep`. The score `shared / request_tokens` shares one
/// denominator, so the shared count orders them.
fn rank_linked(names: &[&String], tokens: &BTreeSet<String>, keep: usize) -> Vec<String> {
    let mut scored: Vec<(usize, &String)> = names
        .iter()
        .filter_map(|name| {
            let shared = shared_tokens(tokens, name);
            (shared > 0).then_some((shared, *name))
        })
        .collect();
    scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    scored.truncate(keep);
    scored.into_iter().map(|(_, name)| name.clone()).collect()
}

/// Request tokens that name `name` or one of its camelCase or `_`-separated parts,
/// ignoring a plural `s`.
fn shared_tokens(tokens: &BTreeSet<String>, name: &str) -> usize {
    let mut spaced = String::new();
    let mut previous_lower = false;
    for c in name.chars() {
        if c.is_ascii_uppercase() && previous_lower {
            spaced.push(' ');
        }
        previous_lower = c.is_ascii_lowercase() || c.is_ascii_digit();
        spaced.push(c);
    }
    let mut parts: BTreeSet<String> = question_terms(&spaced).into_iter().collect();
    parts.insert(norm(name));
    tokens
        .iter()
        .filter(|t| parts.contains(*t) || parts.contains(t.trim_end_matches('s')))
        .count()
}

fn question_tokens(question: &str) -> BTreeSet<String> {
    question_terms(question).into_iter().collect()
}

pub use crate::terms::question_terms;

/// True when a question token matches `name` or one of its `_`-separated parts,
/// ignoring a plural `s`.
fn mentions(tokens: &BTreeSet<String>, name: &str) -> bool {
    let whole = norm(name);
    let parts = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .map(str::to_ascii_lowercase);
    std::iter::once(whole).chain(parts).any(|part| {
        !part.is_empty() && (tokens.contains(&part) || tokens.contains(&format!("{part}s")))
    })
}

/// The properties one label lists in the hint: ontology-mapped first (as
/// `ontologyName = stored_key`), then the ones the question mentions, then the
/// rest, capped at [`MAX_PROPERTIES_PER_LABEL`].
fn hint_fields(schema: &LabelSchema, tokens: &BTreeSet<String>) -> Vec<String> {
    let mapped: BTreeSet<&String> = schema.ontology.values().collect();
    let mut out: Vec<String> = schema
        .ontology
        .iter()
        .map(|(name, stored)| format!("{name} = {stored}"))
        .collect();
    let mut rest: Vec<&String> = schema
        .fields
        .iter()
        .filter(|f| !mapped.contains(f))
        .collect();
    rest.sort_by_key(|f| (!mentions(tokens, f), (*f).clone()));
    out.extend(rest.into_iter().cloned());
    out.truncate(MAX_PROPERTIES_PER_LABEL);
    out
}

/// Run the bounded correction loop (MEDULLA-FEDERATED-QUERY-R058.4.2, R058.4.7):
/// plan, enforce the budget, parse with the caller grammar and ground against
/// `context`. A parse error or schema violation goes back to the planner as a
/// typed message; after `max_steps` failed steps the request is refused with
/// [`NlQueryError::StepsExhausted`] carrying every step. An over-budget answer is
/// refused at once, as before.
pub fn plan_grounded(
    planner: &dyn NlPlanner,
    nl: &str,
    context: &SchemaContext,
    budget: NlQueryBudget,
    max_steps: usize,
) -> Result<GroundedCandidate, NlQueryError> {
    plan_grounded_certified(planner, nl, context, budget, max_steps, &[], &[])
}

/// [`plan_grounded`] with the certified-definition check of
/// MEDULLA-FEDERATED-QUERY-R058.6: a candidate that grounds but uses a certified
/// term without its lineage costs one step and returns to the planner as typed
/// feedback; when the budget ends on such a mismatch the request is refused with
/// [`NlQueryError::DefinitionConflict`]. The approved pairs recorded for the same
/// question (MEDULLA-FEDERATED-QUERY-R058.7) join the planning context.
pub fn plan_grounded_certified(
    planner: &dyn NlPlanner,
    nl: &str,
    context: &SchemaContext,
    budget: NlQueryBudget,
    max_steps: usize,
    terms: &[CertifiedTerm],
    corrections: &[NlCorrection],
) -> Result<GroundedCandidate, NlQueryError> {
    let hint = format!(
        "{}{}{}",
        context.hint(nl),
        certified_hint(terms, nl),
        corrections_hint(corrections, nl)
    );
    let mut steps: Vec<NlPlanStep> = Vec::new();
    let mut last_was_conflict = false;
    for _ in 0..max_steps.clamp(1, MAX_STEPS) {
        let prompt = feedback_hint(&hint, &steps);
        let text = planner.plan(nl, &prompt).map_err(NlQueryError::Planner)?;
        enforce_budget(&text, budget)?;
        match ground_text(context, &text) {
            Ok((uql, grounded)) => {
                let check = check_certified_definitions(terms, nl, &uql);
                if let Some(mismatch) = check.mismatches.first() {
                    steps.push(step(&text, &mismatch.to_string()));
                    last_was_conflict = true;
                    continue;
                }
                steps.push(step(&text, "accepted"));
                return Ok(GroundedCandidate {
                    uql,
                    plan: grounded.plan,
                    steps,
                    repairs: grounded.repairs,
                    certified: check.used,
                });
            }
            Err(outcome) => {
                if is_mutation_shaped(&text) {
                    return Err(NlQueryError::MutationRefused { query: text });
                }
                steps.push(step(&text, &outcome));
                last_was_conflict = false;
            }
        }
    }
    if last_was_conflict {
        return Err(NlQueryError::DefinitionConflict { steps });
    }
    Err(NlQueryError::StepsExhausted { steps })
}

/// Whether a candidate that did not parse is shaped as a write: a write keyword
/// as a whole word. UQL has no write statements, so these never parse, and the
/// refusal names the cause instead of asking the planner for a correction.
fn is_mutation_shaped(text: &str) -> bool {
    const WRITE_WORDS: [&str; 10] = [
        "CREATE", "DELETE", "SET", "DROP", "INSERT", "UPDATE", "MERGE", "REMOVE", "ALTER",
        "TRUNCATE",
    ];
    text.split(|c: char| !c.is_ascii_alphanumeric() && c != '_')
        .any(|word| WRITE_WORDS.iter().any(|w| word.eq_ignore_ascii_case(w)))
}

/// Parse and ground one candidate; the disclosed UQL is the planner's text
/// unless grounding rewrote a name, in which case it is the canonical text of
/// the plan that will run.
fn ground_text(context: &SchemaContext, text: &str) -> Result<(String, Grounded), String> {
    let plan = medulla_uql::parse(text).map_err(|e| e.render(text))?;
    let grounded = context.ground(&plan).map_err(|v| v.to_string())?;
    if grounded.repairs.is_empty() {
        return Ok((text.to_string(), grounded));
    }
    let uql = grounded
        .plan
        .to_uql()
        .map_err(|e| format!("repaired plan has no canonical UQL: {e:?}"))?;
    Ok((uql, grounded))
}

fn step(text: &str, outcome: &str) -> NlPlanStep {
    NlPlanStep {
        dialect: "uql".to_string(),
        query_text: text.to_string(),
        outcome: outcome.to_string(),
    }
}

/// The schema hint plus the typed outcome of every refused step.
fn feedback_hint(hint: &str, steps: &[NlPlanStep]) -> String {
    let mut out = hint.to_string();
    for step in steps {
        out.push_str(&format!(
            "\nA previous answer was refused.\nAnswer: {}\nReason: {}\nReply with ONE corrected \
             UQL query that uses only the schema above.",
            step.query_text, step.outcome
        ));
    }
    out
}

/// Rewrite a follow-up `question` into one standalone question against the
/// earlier turns (MEDULLA-FEDERATED-QUERY-R058.8). An empty `history` returns
/// the question unchanged. Otherwise the configured planner request is reused
/// with a rewrite instruction carrying the turns, oldest first; an empty answer
/// or one longer than 2000 characters is [`NlQueryError::RewriteFailed`].
pub fn rewrite_follow_up(
    planner: &dyn NlPlanner,
    question: &str,
    history: &[medulla_query_types::nl_query::NlTurn],
) -> Result<String, NlQueryError> {
    if history.is_empty() {
        return Ok(question.to_string());
    }
    let rewritten = planner
        .plan(question, &rewrite_hint(history))
        .map_err(NlQueryError::Planner)?;
    let rewritten = rewritten.trim();
    let chars = rewritten.chars().count();
    if chars == 0 {
        return Err(NlQueryError::RewriteFailed(
            "the planner returned an empty question".into(),
        ));
    }
    if chars > medulla_query_types::nl_query::NL_TURN_QUESTION_MAX_CHARS {
        return Err(NlQueryError::RewriteFailed(format!(
            "the rewritten question holds {chars} characters, more than {}",
            medulla_query_types::nl_query::NL_TURN_QUESTION_MAX_CHARS
        )));
    }
    Ok(rewritten.to_string())
}

/// The rewrite instruction: the earlier turns, then the reply contract.
fn rewrite_hint(history: &[medulla_query_types::nl_query::NlTurn]) -> String {
    let mut out = String::from(
        "Rewrite the question as ONE standalone question. Resolve every pronoun and \
         reference against the earlier turns below. Reply with the question only, not a \
         query.\nEarlier turns, oldest first:\n",
    );
    for (i, turn) in history.iter().enumerate() {
        out.push_str(&format!("{}. Question: {}\n", i + 1, turn.question));
        if let Some(summary) = &turn.answer_summary {
            out.push_str(&format!("   Answer: {summary}\n"));
        }
    }
    out
}

#[cfg(test)]
#[path = "context_tests.rs"]
mod tests;
