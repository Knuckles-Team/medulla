//! ICV write-path enforcement — the per-graph policy that turns [`crate::check_write`]
//! into a **constraint-enforced transaction** guard (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard).
//!
//! [`crate::icv::check_write`] is the pure decision function: given a base graph and a
//! proposed set of additions/removals, does the change INTRODUCE an integrity violation?
//! This module wires that decision into medulla-rdf's commit path via the [`medulla_rdf::guard::WriteGuard`]
//! hook (medulla-rdf defines the hook; medulla-shacl — which sits ABOVE medulla-rdf — implements it, so
//! there is no dependency cycle).
//!
//! A graph carries an [`IcvPolicy`]: its registered shapes graph. Every registered
//! policy enforces. An absent policy is itself a hard rejection, so a caller cannot
//! turn integrity off or convert a violation into an advisory write.
//!
//! [`IcvPolicyRegistry`] maps graph names → policies and implements [`medulla_rdf::guard::WriteGuard`],
//! so `medulla_rdf_update::update::execute` enforces ICV over every write.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use crate::compiled::{CompiledPolicy, PolicyScope};
use crate::icv::IcvViolation;
use crate::report::Severity;
use crate::shapes::Target;
use crate::validate::graph_from_turtle;
use medulla_rdf::guard::{GuardRejection, WriteGuard};
use medulla_rdf::oxrdf::{Graph, NamedNode, Term, Triple};

/// A per-graph ICV policy (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): the mandatory
/// registered integrity shapes.
#[derive(Debug, Clone)]
pub struct IcvPolicy {
    /// The SHACL shapes read as closed-world integrity constraints for this graph.
    compiled: Arc<CompiledPolicy>,
}

impl From<Arc<CompiledPolicy>> for IcvPolicy {
    fn from(compiled: Arc<CompiledPolicy>) -> Self {
        IcvPolicy { compiled }
    }
}

impl IcvPolicy {
    /// A policy over an already-parsed shapes graph.
    pub fn new(shapes: Graph) -> Self {
        Arc::new(CompiledPolicy::compile(shapes)).into()
    }

    /// The shapes graph of this policy.
    pub fn shapes(&self) -> &Graph {
        self.compiled.graph()
    }

    /// The parsed shapes, to scope a change with.
    pub fn compiled(&self) -> &CompiledPolicy {
        &self.compiled
    }

    /// A policy whose shapes are parsed from a Turtle document. Returns a parse-error
    /// string if the shapes fail to parse.
    pub fn from_turtle(shapes_ttl: &str) -> Result<Self, String> {
        Ok(Self::new(graph_from_turtle(shapes_ttl)?))
    }

    /// What the active shapes of this policy apply to.
    pub fn targets(&self) -> PolicyTargets {
        let mut targets = PolicyTargets::default();
        for shape in self.compiled.root_shapes() {
            for target in &shape.targets {
                match target {
                    Target::Class(class) => targets.classes.insert(class.clone()),
                    Target::SubjectsOf(predicate) | Target::ObjectsOf(predicate) => {
                        targets.predicates.insert(predicate.clone())
                    }
                    Target::Node(_) => {
                        targets.names_a_node = true;
                        true
                    }
                };
            }
        }
        targets
    }

    /// The violations a change introduces, for the shapes of `scope` and over the entailed
    /// post-state: `inferred` joins the projected graph before it is validated, and the asserted
    /// `base` stays the pre-state (MEDULLA-UNIFIED-DATA-PLANE-R796.1). `Err` iff a `sh:sparql`
    /// constraint in these shapes cannot be evaluated.
    pub fn introduced(
        &self,
        scope: &PolicyScope,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
        inferred: &[Triple],
    ) -> Result<Vec<IcvViolation>, String> {
        self.compiled
            .introduced(scope, base, additions, removals, inferred)
    }
}

/// What the shapes of a policy apply to. A graph none of whose triples is selected has no focus
/// node, so no shape can find a violation in it: a large write is decided triple by triple,
/// without a graph of its content.
#[derive(Debug, Clone, Default)]
pub struct PolicyTargets {
    classes: HashSet<NamedNode>,
    predicates: HashSet<NamedNode>,
    names_a_node: bool,
}

impl PolicyTargets {
    /// Whether a shape names its focus node itself (`sh:targetNode`), whatever the graph holds.
    pub fn names_a_node(&self) -> bool {
        self.names_a_node
    }

    /// Whether `triple` makes its subject or its object a focus node.
    pub fn selects(&self, triple: &Triple) -> bool {
        self.predicates.contains(&triple.predicate)
            || (triple.predicate.as_str() == crate::vocab::RDF_TYPE
                && matches!(&triple.object, Term::NamedNode(class) if self.classes.contains(class)))
    }
}

/// A registry of per-graph ICV policies (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard) that implements the medulla-rdf
/// [`WriteGuard`] hook. Register a policy for the default graph and/or named graphs, then
/// pass it to `medulla_rdf_update::update::execute` to enforce ICV on commit.
#[derive(Debug, Clone, Default)]
pub struct IcvPolicyRegistry {
    /// Policy for the default graph, if any.
    default: Option<IcvPolicy>,
    /// Policies for named graphs, keyed by bare IRI.
    named: HashMap<String, IcvPolicy>,
}

impl IcvPolicyRegistry {
    /// A new fail-closed registry. Graph writes remain unavailable until the graph or
    /// default policy is explicitly registered.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register (or replace) the policy for a graph — `None` = the default graph.
    pub fn set(&mut self, graph: Option<&str>, policy: IcvPolicy) -> &mut Self {
        match graph {
            None => self.default = Some(policy),
            Some(g) => {
                self.named.insert(g.to_string(), policy);
            }
        }
        self
    }

    /// Builder-style convenience: register a policy and return `self`.
    pub fn with(mut self, graph: Option<&str>, policy: IcvPolicy) -> Self {
        self.set(graph, policy);
        self
    }

    /// The policy governing a graph, if one is registered.
    pub fn policy(&self, graph: Option<&str>) -> Option<&IcvPolicy> {
        match graph {
            None => self.default.as_ref(),
            Some(g) => self.named.get(g),
        }
    }
}

impl WriteGuard for IcvPolicyRegistry {
    fn check_graph(
        &self,
        graph: Option<&str>,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
    ) -> Result<(), GuardRejection> {
        self.check_graph_inferred(graph, None, base, additions, removals, &[])
            .map(|_| ())
    }
}

impl IcvPolicyRegistry {
    /// [`WriteGuard::check_graph`] over the entailed post-state: `inferred` is merged into
    /// the post-state before it is validated (MEDULLA-UNIFIED-DATA-PLANE-R796.1). An accepted
    /// change returns what it introduces below the severity `Violation`. `scope` names the
    /// shapes to check when `base` was read for them; without one every shape is checked.
    pub fn check_graph_inferred(
        &self,
        graph: Option<&str>,
        scope: Option<&PolicyScope>,
        base: &Graph,
        additions: &[Triple],
        removals: &[Triple],
        inferred: &[Triple],
    ) -> Result<Vec<IcvViolation>, GuardRejection> {
        let Some(policy) = self.policy(graph) else {
            return Err(GuardRejection {
                graph: graph.map(str::to_string),
                message: "MEDULLA-KG.ontology.rdf-update-guard: no integrity policy is registered"
                    .to_string(),
                details: serde_json::json!({"reason": "integrity_policy_required"}),
            });
        };
        // A `sh:sparql` constraint that cannot be evaluated is a FAIL-CLOSED
        // rejection here too (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard, no masking): an integrity policy this
        // engine cannot actually check must never be silently treated as satisfied.
        let whole = policy.compiled.whole();
        let introduced = policy
            .introduced(scope.unwrap_or(&whole), base, additions, removals, inferred)
            .map_err(|error| GuardRejection {
                graph: graph.map(str::to_string),
                message: format!(
                    "MEDULLA-KG.ontology.rdf-update-guard: integrity policy could not be evaluated: {error}"
                ),
                details: serde_json::json!({"reason": "integrity_policy_unevaluable"}),
            })?;
        let accepted = introduced
            .iter()
            .all(|violation| violation.result.severity != Severity::Violation);
        if accepted {
            Ok(introduced)
        } else {
            Err(GuardRejection {
                graph: graph.map(|g| g.to_string()),
                message: format!(
                    "MEDULLA-KG.ontology.rdf-update-guard: change introduces {} integrity constraint violation(s)",
                    introduced.len()
                ),
                details: serde_json::to_value(&introduced)
                    .unwrap_or(serde_json::Value::Null),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIXES: &str = r#"
@prefix sh:   <http://www.w3.org/ns/shacl#> .
@prefix rdf:  <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .
@prefix ex:   <http://example.org/> .
"#;

    // A person may have at most one manager (a resource-valued maxCount — survives the
    // property-graph mapping, unlike a duplicate literal which the key-unique blob folds).
    const SHAPES: &str = r#"
ex:PersonShape a sh:NodeShape ;
    sh:targetClass ex:Person ;
    sh:property [ sh:path ex:manager ; sh:maxCount 1 ] .
"#;

    fn shapes_graph() -> Graph {
        graph_from_turtle(&format!("{PREFIXES}{SHAPES}")).unwrap()
    }

    fn triples(ttl: &str) -> Vec<Triple> {
        graph_from_turtle(&format!("{PREFIXES}{ttl}"))
            .unwrap()
            .iter()
            .map(|t| t.into_owned())
            .collect()
    }

    fn base_graph() -> Graph {
        graph_from_turtle(&format!(
            "{PREFIXES}{}",
            "ex:a a ex:Person ; ex:manager ex:m1 ."
        ))
        .unwrap()
    }

    #[test]
    fn enforce_rejects_violating_change() {
        let registry = IcvPolicyRegistry::new().with(None, IcvPolicy::new(shapes_graph()));
        let base = base_graph();
        // A SECOND manager breaks sh:maxCount 1.
        let add = triples("ex:a ex:manager ex:m2 .");
        let err = registry
            .check_graph(None, &base, &add, &[])
            .expect_err("enforce must reject a maxCount-breaking add");
        assert_eq!(err.graph, None);
        assert!(err.message.contains("MEDULLA-KG.ontology.rdf-update-guard"));
        // The structured detail carries the introduced violation(s) with their witness.
        let details = err.details.as_array().expect("details is an array");
        assert!(!details.is_empty());
        assert!(err.details.to_string().contains("witness"));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R747.2
    #[test]
    fn a_policy_selects_exactly_the_triples_that_make_a_focus_node() {
        let shapes = |ttl: &str| {
            IcvPolicy::new(graph_from_turtle(&format!("{PREFIXES}{ttl}")).unwrap()).targets()
        };
        let targets = shapes(
            "ex:A a sh:NodeShape ; sh:targetClass ex:Person . \
             ex:B a sh:NodeShape ; sh:targetSubjectsOf ex:owns . \
             ex:C a sh:NodeShape ; sh:targetObjectsOf ex:has . \
             ex:D a sh:NodeShape ; sh:deactivated true ; sh:targetClass ex:Old .",
        );
        assert!(!targets.names_a_node());
        for (ttl, selected) in [
            ("ex:a a ex:Person .", true),
            ("ex:a ex:owns ex:b .", true),
            ("ex:a ex:has ex:b .", true),
            ("ex:a a ex:Old .", false),
            ("ex:a a ex:Other .", false),
            ("ex:a ex:knows ex:Person .", false),
        ] {
            assert_eq!(targets.selects(&triples(ttl)[0]), selected, "{ttl}");
        }
        assert!(shapes("ex:E a sh:NodeShape ; sh:targetNode ex:a .").names_a_node());
    }

    #[test]
    fn enforce_accepts_clean_change() {
        let registry = IcvPolicyRegistry::new().with(None, IcvPolicy::new(shapes_graph()));
        let base = base_graph();
        // An unrelated fact introduces no violation.
        let add = triples("ex:a ex:nickname \"Ay\" .");
        assert!(registry.check_graph(None, &base, &add, &[]).is_ok());
    }

    #[test]
    fn absent_policy_rejects_the_write() {
        let registry = IcvPolicyRegistry::new();
        let base = base_graph();
        let add = triples("ex:a ex:manager ex:m2 .");
        let error = registry.check_graph(None, &base, &add, &[]).unwrap_err();
        assert_eq!(error.details["reason"], "integrity_policy_required");
    }

    #[test]
    fn from_turtle_parses_shapes() {
        let policy = IcvPolicy::from_turtle(&format!("{PREFIXES}{SHAPES}")).unwrap();
        assert!(!policy.shapes().is_empty());
    }
}
