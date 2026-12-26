//! RDF load, update, rule-reasoning and shape-validation reports -- the result bodies of
//! `AddTriples`, `ApplyMutation`, `RunRules`, `ShaclValidate` and `ShexValidate`.
//!
//! The load, update and rule reports are the engine types themselves; medulla-rdf re-exports
//! them. The SHACL and ShEx reports are wire projections of `medulla_shacl::ValidationReport`
//! and `medulla_shex::ShexReport`, whose result rows carry modality-contract impls that must
//! stay in their own crates.

use serde::{Deserialize, Serialize};

/// Summary of an RDF triple load (`medulla_rdf::mapping::load_triples`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct LoadReport {
    /// Total triples consumed.
    pub triples: usize,
    /// Multi-valued literal extras encountered (second+ literal per `(s,p)`).
    pub multivalue: usize,
    /// The held values a replacing addition removed; absent unless the request asked to
    /// replace (MEDULLA-FEDERATED-QUERY-R752.5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub removed: Option<usize>,
}

/// What one staged chunk of a bulk RDF write left held (MEDULLA-FEDERATED-QUERY-R747.2).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RdfStageAck {
    /// The stage the chunk joined.
    pub stage_id: String,
    /// Chunks the stage holds now.
    pub chunks: u32,
    /// Bytes the stage holds now.
    pub bytes: u64,
}

/// One record of a graph's ICV violation log (MEDULLA-UNIFIED-DATA-PLANE-R794.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IcvViolationRecord {
    /// Position in the log; later records have larger values.
    pub seq: u64,
    /// The focus node of the violation (N-Triples term).
    pub focus_node: String,
    /// The shape that produced the violation (N-Triples term).
    pub shape: String,
    /// The violation message.
    pub message: String,
    /// The batch that introduced the violation; empty when none is known.
    pub batch_id: String,
}

/// The answer of `Method::IcvViolations`: the newest records of the log, newest first.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct IcvViolationsView {
    /// The records, newest first, at most the requested limit.
    pub violations: Vec<IcvViolationRecord>,
    /// The shapes that cannot be evaluated over the graph as it is now: every write that
    /// touches what one of them reads is refused until its cause is gone.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub unevaluable: Vec<UnevaluableShape>,
}

/// A shape of the integrity policy that cannot be evaluated over the stored graph.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UnevaluableShape {
    /// The shape, as the policy names it.
    pub shape: String,
    /// Why its evaluation fails.
    pub cause: String,
}
/// What a SPARQL Update run (`medulla_rdf::update::execute`) changed.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct UpdateReport {
    /// Update operations applied (one per `;`-separated clause).
    pub operations: usize,
    /// Triples inserted.
    pub inserted: usize,
    /// Triples deleted.
    pub deleted: usize,
}

/// One fact in a [`RuleReasonResponse`].
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RuleFact {
    pub predicate: String,
    pub args: Vec<String>,
    pub confidence: f64,
    pub derived: bool,
    /// The fact's proof tree when the request asked to `explain`; `None` otherwise.
    pub proof: Option<RuleProofNode>,
}

/// One node of a rule-derivation proof tree (EH-197) — the rule-side twin of the OWL
/// reasoner's `ProofNodeWire`. `rule == "asserted"` marks a leaf: a fact whose
/// confidence is its own assertion. Any other `rule` names the rule that fired over
/// `premises` (each a full sub-proof, in rule-body order) to give `confidence`.
/// `truncated` marks a node whose premises were cut by the proof's depth or size
/// budget, or because the premise is already being proved higher up the same branch.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RuleProofNode {
    pub predicate: String,
    pub args: Vec<String>,
    pub rule: String,
    pub confidence: f64,
    pub premises: Vec<RuleProofNode>,
    pub truncated: bool,
}

/// Whether a SPARQL witness term is a resource or a literal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SparqlObjectKind {
    Resource,
    Literal,
}

/// Whether a SPARQL row proof certifies the row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SparqlProofCoverage {
    /// Every required triple pattern is instantiated by a listed triple of the graph,
    /// and the binding satisfies every required-scope FILTER.
    Complete,
    /// The query uses algebra a witness does not certify (property paths, UNION,
    /// MINUS, aggregates, GRAPH, SERVICE, its own FROM dataset, a non-SELECT form), or
    /// the witness search hit its step budget. The listed triples, if any, exist but
    /// do not by themselves prove the row.
    Partial,
}

/// One ground triple of the queried graph that a SPARQL row's witness uses (EH-197).
/// Subject and a resource object are in the evaluator's `<iri>` / `_:b` form; the
/// predicate is a bare IRI; a literal object is its lexical value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SparqlWitnessTriple {
    pub subject: String,
    pub predicate: String,
    pub object: String,
    pub object_kind: SparqlObjectKind,
    /// Where an asserted triple comes from; absent when the queried graph states it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ProofSource>,
}

/// The source of an asserted premise (MEDULLA-FEDERATED-QUERY-R943.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ProofSource {
    /// The core vocabulary of the release (MEDULLA-FEDERATED-QUERY-R767).
    CoreVocabulary {},
}

/// The proof of one SPARQL SELECT row (EH-197): the ground triples that instantiate
/// the query's patterns under the row's bindings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SparqlRowProof {
    /// Index of the row in the result's `rows`.
    pub row: u64,
    pub witnesses: Vec<SparqlWitnessTriple>,
    pub coverage: SparqlProofCoverage,
}

/// One GeoSPARQL function a SPARQL query calls, as EXPLAIN reports it
/// (MEDULLA-FEDERATED-QUERY-R709.5).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SparqlSpatialUse {
    /// The function's local name under the `geof:` namespace (`sfWithin`, …).
    pub function: String,
    /// Whether a spatial index served the function; `false` means each candidate
    /// geometry was evaluated in the FILTER.
    pub index_used: bool,
}

/// Where a SPARQL query reads its graphs, as EXPLAIN reports it
/// (MEDULLA-FEDERATED-QUERY-R768.6).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SparqlReadFrom {
    pub source: SparqlReadSource,
    /// The setting that decides, and what follows from it for this query.
    pub reason: String,
}

/// The source of the rows of a SPARQL query (MEDULLA-FEDERATED-QUERY-R768.6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum SparqlReadSource {
    /// The copy of each graph that is kept in memory for the reader.
    View,
    /// The stored rows, for one graph at least.
    Store,
}

/// The serialisable rule-reasoning response.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RuleReasonResponse {
    pub facts: Vec<RuleFact>,
    pub same_as: Vec<(String, String)>,
    pub consistent: bool,
    pub conflicts: Vec<String>,
    pub registered_rules: Vec<String>,
    /// `false` when the fixpoint stopped at its step bound before converging
    /// (MEDULLA-FEDERATED-QUERY-R608.1); the facts are then the partial derivation.
    pub complete: bool,
    /// Rule evaluations the fixpoint ran.
    pub steps: u64,
    /// Rule evaluations that derived at least one new fact or confidence.
    pub rules_fired: u64,
    /// [`RULE_FIXPOINT_BOUND`] when the step bound stopped the fixpoint.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bound_code: Option<String>,
}

/// Bound code of a rule fixpoint stopped at its step bound (not an error).
pub const RULE_FIXPOINT_BOUND: &str = "RULE_FIXPOINT_BOUND";

/// SHACL result severity -- `sh:Violation` / `sh:Warning` / `sh:Info`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ShaclSeverity {
    Violation,
    Warning,
    Info,
}

/// One `sh:ValidationResult`. Terms are N-Triples lexical forms.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ShaclValidationResult {
    /// `sh:focusNode`.
    pub focus_node: String,
    /// `sh:resultPath`, for a property-shape result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path: Option<String>,
    /// `sh:value`, when the constraint component reports one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub value: Option<String>,
    /// `sh:sourceShape`.
    pub source_shape: String,
    /// `sh:sourceConstraintComponent`.
    pub constraint_component: String,
    /// `sh:resultMessage`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
    /// `sh:resultSeverity`.
    pub severity: ShaclSeverity,
}

/// An `sh:ValidationReport` (`Method::ShaclValidate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ShaclValidationReport {
    /// Sorted unique document digests of every committed SHACL source used by
    /// this validation. Explicit ad-hoc shapes carry none, so governance
    /// consumers can fail closed rather than mistaking caller-supplied
    /// constraints for committed authority.
    pub schema_digests: Vec<String>,
    /// The request graph's composed digest when committed GraphSchema shapes
    /// were used; absent only for explicit ad-hoc shapes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub composed_digest: Option<String>,
    /// `sh:conforms` -- true iff there are no results.
    pub conforms: bool,
    /// The `sh:result` list.
    pub results: Vec<ShaclValidationResult>,
}

/// One entry of a ShEx result shape map: one focus node tested against one shape label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ShexNodeResult {
    /// The focus node (N-Triples term form).
    pub node: String,
    /// The shape label (an IRI, or `START`).
    pub shape: String,
    pub conforms: bool,
    /// Why the node does not conform, when it does not.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}

/// A ShEx validation report over a whole shape map (`Method::ShexValidate`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ShexValidationReport {
    /// True iff every tested (node, shape) pair conforms.
    pub conforms: bool,
    /// One result per shape-map entry, in input order.
    pub results: Vec<ShexNodeResult>,
}

/// One node of a reconstructed OWL proof tree (CONCEPT:MEDULLA-KG.ontology.owl-proof-tree-explanation) — the wire
/// projection of `medulla_reasoner::owl::ProofNode`. `rule == "asserted"` marks a LEAF (a
/// reflexive seed or a base fact with no recorded justification — the proof bottoms
/// out there); any other `rule` is a completion rule name (`"CR-sub"`, `"CR-some⁺"`,
/// `"CR-instance"`, …) that consumed `premises` (each itself a full sub-proof) plus the
/// cited `axioms`. Recursive — `premises` nests to the tree's actual depth (never
/// flattened), so a client walks it exactly like the reasoner derived it.
#[cfg(feature = "owl")]
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProofNodeWire {
    pub sub: String,
    pub sup: String,
    pub rule: String,
    pub axioms: Vec<String>,
    pub confidence: f64,
    pub premises: Vec<ProofNodeWire>,
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-FEDERATED-QUERY-R608.1
    #[test]
    fn rule_response_round_trips_with_bound_fields() {
        let response = RuleReasonResponse {
            consistent: true,
            complete: false,
            steps: 1_000,
            rules_fired: 7,
            bound_code: Some(RULE_FIXPOINT_BOUND.to_string()),
            ..RuleReasonResponse::default()
        };
        let json = serde_json::to_value(&response).unwrap();
        assert_eq!(json["complete"], false);
        assert_eq!(json["steps"], 1_000);
        assert_eq!(json["rules_fired"], 7);
        assert_eq!(json["bound_code"], RULE_FIXPOINT_BOUND);
        let back: RuleReasonResponse = serde_json::from_value(json).unwrap();
        assert!(!back.complete);
        assert_eq!((back.steps, back.rules_fired), (1_000, 7));
        assert_eq!(back.bound_code.as_deref(), Some(RULE_FIXPOINT_BOUND));
    }
}
