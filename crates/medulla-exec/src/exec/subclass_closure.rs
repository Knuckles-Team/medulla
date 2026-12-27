//! The composed ontology's `rdfs:subClassOf` closure behind a UQL label scan
//! (MEDULLA-ORCH-VOCAB-R014.8).
//!
//! The closure is a pure function of the schema sources' documents, which change
//! only when a source is attached, so it is computed once per composition (keyed by
//! the composed digest) and shared by every scan over that composition. Building it
//! reads every ontology document line by line, which a scan must not repeat per
//! request (MEDULLA-FEDERATED-QUERY-R040.1).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use medulla_types_contract::contract::Digest256;
use parking_lot::Mutex;

/// Transitive ancestors of a class, keyed by the class's local name.
pub(super) type Ancestors = BTreeMap<String, BTreeSet<String>>;

/// Compositions kept at once: one per graph in play, bounded so a long-lived
/// engine that composes many distinct sources never grows without limit.
const MAX_CACHED_COMPOSITIONS: usize = 32;

static CLOSURES: Mutex<BTreeMap<Digest256, Arc<Ancestors>>> = Mutex::new(BTreeMap::new());

/// The closure of `view`'s composed schema sources: the cached one for this
/// composition, else built now and kept.
pub(super) fn closure_of(view: &GraphView) -> Arc<Ancestors> {
    let key = view.schema_sources.composed_digest();
    let cached = CLOSURES.lock().get(&key).cloned();
    if let Some(found) = cached {
        return found;
    }
    // Built outside the lock: a concurrent miss builds the same value twice, once.
    let built = Arc::new(subclass_ancestors(view));
    let mut kept = CLOSURES.lock();
    if kept.len() >= MAX_CACHED_COMPOSITIONS {
        kept.clear();
    }
    kept.insert(key, Arc::clone(&built));
    built
}

/// The classes whose nodes a scan of `label` answers beside those that carry it themselves.
pub fn classes_below(view: &GraphView, label: &str) -> Vec<String> {
    let ancestors = closure_of(view);
    let below = ancestors
        .iter()
        .filter(|(_, reached)| reached.contains(label));
    below.map(|(class, _)| class.clone()).collect()
}

/// True when one of the node's class labels -- the `type`/`node_type`/`label`
/// scalars and the `labels` array, the SAME fields
/// [`medulla_graph_core::graph::node_carries_label`] reads -- reaches `label`
/// through the composed ontology's subclass closure.
pub(super) fn carries_via_subclass(
    v: &serde_json::Value,
    label: &str,
    ancestors: &Ancestors,
) -> bool {
    let Some(props) = v.as_object() else {
        return false;
    };
    let scalars = medulla_graph_core::graph::NODE_LABEL_KEYS
        .iter()
        .filter_map(|key| props.get(*key).and_then(|x| x.as_str()));
    let arrays = props
        .get("labels")
        .and_then(|x| x.as_array())
        .into_iter()
        .flatten()
        .filter_map(|x| x.as_str());
    scalars.chain(arrays).any(|class| {
        ancestors
            .get(class)
            .is_some_and(|reached| reached.contains(label))
    })
}

/// The local name of one ontology term: what follows an IRI's last `#`, `/` or
/// `:`, or a prefixed name's `:`. Blank nodes (`[`) and literals (`"`) name
/// restrictions and values, not classes, so they have no local name.
fn class_local_name(raw: &str) -> Option<String> {
    let term = raw.trim().trim_end_matches(['.', ';', ',']).trim();
    if term.is_empty() {
        return None;
    }
    let iri = match term.chars().next()? {
        '<' => term.trim_start_matches('<').trim_end_matches('>'),
        '[' | '"' => return None,
        _ => term,
    };
    let local = iri.rsplit(['#', '/', ':']).next().unwrap_or("");
    if local.is_empty()
        || !local
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-' || c == '.')
    {
        return None;
    }
    Some(local.to_string())
}

/// The transitive `rdfs:subClassOf` ancestors of every class the composed
/// ontology declares, keyed by LOCAL NAME: the node `type` properties and the
/// UQL labels are bare local names, so the closure is built over local names
/// too. Blank-node and literal objects are skipped (they name restrictions).
///
/// The core catalog's Turtle is written with one subject per unindented line
/// and indented predicate continuations, so the scanner tracks the last
/// unindented subject and pairs it with every `subClassOf` object of its block
/// -- the same line-level reading `exec/company_context.rs` does when it checks
/// a class declaration. A term whose local name is not a plain identifier
/// (prose inside a comment literal, a restriction body) is skipped, so the
/// scan never fabricates a class the ontology does not declare.
fn subclass_ancestors(view: &GraphView) -> Ancestors {
    let mut parents: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for (_, document) in view.schema_sources.ontologies() {
        let mut subject = String::new();
        for line in document.lines() {
            let trimmed = line.trim_start();
            if trimmed.is_empty() || trimmed.starts_with('#') || trimmed.starts_with('@') {
                continue;
            }
            if !line.starts_with(char::is_whitespace) {
                if let Some(first) = trimmed.split_whitespace().next() {
                    subject.clear();
                    subject.push_str(first);
                }
            }
            let Some((_, after)) = trimmed.split_once("subClassOf") else {
                continue;
            };
            let Some(child) = class_local_name(&subject) else {
                continue;
            };
            for term in after.split(',') {
                if let Some(parent) = class_local_name(term) {
                    parents.entry(child.clone()).or_default().insert(parent);
                }
            }
        }
    }
    let mut classes: BTreeSet<String> = parents.keys().cloned().collect();
    for sets in parents.values() {
        classes.extend(sets.iter().cloned());
    }
    let mut ancestors: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    for class in classes {
        let mut reached: BTreeSet<String> = BTreeSet::new();
        let mut frontier: Vec<String> = parents
            .get(&class)
            .map(|up| up.iter().cloned().collect())
            .unwrap_or_default();
        while let Some(next) = frontier.pop() {
            if !reached.insert(next.clone()) {
                continue;
            }
            if let Some(up) = parents.get(&next) {
                frontier.extend(up.iter().cloned());
            }
        }
        if !reached.is_empty() {
            ancestors.insert(class, reached);
        }
    }
    ancestors
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_graph_core::graph::GraphCore;
    use medulla_graph_schema_sources::{GraphSchemaSource, GraphSchemaSources, SchemaSourceOrigin};

    const AXIOM: &str = r#"
@prefix ex: <http://ex/> .
@prefix owl: <http://www.w3.org/2002/07/owl#> .
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .
ex:ClosureChild a owl:Class ; rdfs:subClassOf ex:ClosureParent .
ex:ClosureParent a owl:Class .
"#;

    fn view_with(ontology: Option<&str>) -> GraphView {
        let mut view = GraphCore::new().analysis_snapshot();
        let mut sources = GraphSchemaSources::default();
        if let Some(document) = ontology {
            sources
                .attach_dynamic(
                    "admin:closure".to_string(),
                    GraphSchemaSource::new(
                        SchemaSourceOrigin::Admin {
                            name: "closure".to_string(),
                        },
                        None,
                        Some(Arc::from(document)),
                        0,
                    )
                    .unwrap(),
                )
                .unwrap();
        }
        view.schema_sources = Arc::new(sources);
        view
    }

    /// Verifies MEDULLA-ORCH-VOCAB-R014.8: the closure is built once per composition and
    /// shared by every scan over it, so a scan's cost does not include re-reading the
    /// ontology documents (the work counted is builds per composition, not time).
    #[test]
    fn one_composition_builds_its_closure_once() {
        let first_view = view_with(Some(AXIOM));
        let second_view = view_with(Some(AXIOM));
        let first = closure_of(&first_view);
        let again = closure_of(&first_view);
        let other_view_same_composition = closure_of(&second_view);
        assert!(Arc::ptr_eq(&first, &again));
        assert!(Arc::ptr_eq(&first, &other_view_same_composition));
    }

    /// Verifies MEDULLA-ORCH-VOCAB-R014.8: a different composition gets its own closure, so
    /// an attached subclass axiom answers and a view without it does not.
    #[test]
    fn a_different_composition_gets_its_own_closure() {
        let declared = closure_of(&view_with(Some(AXIOM)));
        let undeclared = closure_of(&view_with(None));
        assert!(declared
            .get("ClosureChild")
            .is_some_and(|reached| reached.contains("ClosureParent")));
        assert!(!undeclared.contains_key("ClosureChild"));
    }
}
