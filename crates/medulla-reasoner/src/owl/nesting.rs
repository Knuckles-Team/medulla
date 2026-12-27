//! How deep the class expressions of an ontology nest (MEDULLA-FEDERATED-QUERY-R769.4).
//!
//! A class expression is read, normalized and dropped level by level, and one that contains itself
//! through a blank node has no last level. The expressions over the limit of the process are found
//! here with a list of open work, never by recursion, and no parser goes into them.

use std::collections::{HashMap, HashSet};

use oxrdf::Term;

use super::{
    parse_rdf_list, term_key, TripleIndex, OWL_ALL_VALUES_FROM, OWL_INTERSECTION_OF,
    OWL_SOME_VALUES_FROM, OWL_UNION_OF,
};

const OWL_COMPLEMENT_OF: &str = "http://www.w3.org/2002/07/owl#complementOf";
const OWL_ON_CLASS: &str = "http://www.w3.org/2002/07/owl#onClass";

/// The constructs whose object is one expression.
const OF_ONE: [&str; 4] = [
    OWL_COMPLEMENT_OF,
    OWL_SOME_VALUES_FROM,
    OWL_ALL_VALUES_FROM,
    OWL_ON_CLASS,
];
/// The constructs whose object is a list of expressions.
const OF_MANY: [&str; 2] = [OWL_INTERSECTION_OF, OWL_UNION_OF];

/// Whether `predicate` puts one class expression into another.
pub(super) fn nests(predicate: &str) -> bool {
    OF_ONE.contains(&predicate) || OF_MANY.contains(&predicate)
}

fn parts(idx: &TripleIndex, id: &str) -> Vec<String> {
    let mut parts: Vec<String> = Vec::new();
    for predicate in OF_ONE {
        parts.extend(idx.first_object(id, predicate).map(term_key));
    }
    for predicate in OF_MANY {
        let list = idx.first_object(id, predicate);
        parts.extend(
            list.map(|head| parse_rdf_list(idx, head))
                .unwrap_or_default()
                .iter()
                .map(|member: &Term| term_key(member)),
        );
    }
    parts
}

/// The expressions among `roots` and their parts that nest more than `most` levels deep, or that
/// contain themselves.
pub(super) fn too_deep(idx: &TripleIndex, roots: &[String], most: usize) -> HashSet<String> {
    /// An expression whose parts are being measured is as deep as any limit: a part that leads
    /// back to it finds this number.
    const OPEN: usize = usize::MAX;
    let mut levels: HashMap<String, usize> = HashMap::new();
    for root in roots {
        let mut work = vec![(root.clone(), None::<Vec<String>>)];
        while let Some((id, measured)) = work.pop() {
            match measured {
                Some(parts) => {
                    let deepest = parts.iter().map(|part| levels[part]).max().unwrap_or(0);
                    levels.insert(id, deepest.saturating_add(1));
                }
                None if levels.contains_key(&id) => {}
                None => {
                    let parts = parts(idx, &id);
                    levels.insert(id.clone(), OPEN);
                    work.push((id, Some(parts.clone())));
                    work.extend(parts.into_iter().map(|part| (part, None)));
                }
            }
        }
    }
    levels.retain(|_, level| *level > most);
    levels.into_keys().collect()
}

#[cfg(test)]
mod tests {
    use super::super::{parse_ontology, refuse_deep_expressions, validate_supported_profile};
    use crate::tableau::parse_dl_ontology;
    use medulla_rdf::mapping::parse_turtle;

    const PREFIXES: &str = "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
        @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n@prefix ex: <http://ex/> .\n";

    /// `ex:A` below a chain of `levels` existential restrictions, and `ex:B` below `ex:C`.
    fn chain(levels: usize) -> Vec<oxrdf::Triple> {
        let mut text =
            format!("{PREFIXES}ex:A rdfs:subClassOf _:n0 .\nex:B rdfs:subClassOf ex:C .\n");
        for n in 0..levels {
            let next = if n + 1 == levels {
                "ex:End".to_string()
            } else {
                format!("_:n{}", n + 1)
            };
            text += &format!("_:n{n} owl:onProperty ex:p ; owl:someValuesFrom {next} .\n");
        }
        parse_turtle(&text).unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.4
    #[test]
    fn a_class_expression_over_the_limit_is_refused_and_never_entered() {
        let most = medulla_types::query_bounds::query_limits().nesting;
        let fits = chain(most - 1);
        assert_eq!(validate_supported_profile(&fits), Ok(()));
        assert_eq!(parse_ontology(&fits).gcis.len(), 2);
        for levels in [most + 1, 50_000] {
            let deep = chain(levels);
            let refused = validate_supported_profile(&deep).unwrap_err();
            assert!(refused.starts_with("QUERY_TOO_COMPLEX: "), "{refused}");
            // Whoever does not ask first still ends: the other axioms stay.
            assert_eq!(parse_ontology(&deep).gcis.len(), 1);
            assert_eq!(parse_dl_ontology(&deep).gcis.len(), 1);
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.4
    #[test]
    fn a_class_expression_that_contains_itself_is_refused() {
        let own = [
            "_:a owl:complementOf _:a .",
            "_:a owl:intersectionOf ( ex:X _:b ) . _:b owl:unionOf ( ex:Y _:a ) .",
            "_:a owl:onProperty ex:p ; owl:allValuesFrom _:a .",
        ];
        for body in own {
            let text = format!("{PREFIXES}ex:A rdfs:subClassOf _:a .\n{body}\n");
            let triples = parse_turtle(&text).unwrap();
            assert!(refuse_deep_expressions(&triples).is_err(), "{body}");
            assert!(parse_ontology(&triples).gcis.is_empty(), "{body}");
            assert!(parse_dl_ontology(&triples).gcis.is_empty(), "{body}");
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R769.4
    #[test]
    fn an_expression_many_others_name_is_measured_once() {
        let mut text = format!("{PREFIXES}ex:A rdfs:subClassOf _:n0 .\n");
        for n in 0..40 {
            text += &format!("_:n{n} owl:intersectionOf ( _:n{0} _:n{0} ) .\n", n + 1);
        }
        text += "_:n40 owl:complementOf ex:End .\n";
        assert_eq!(
            refuse_deep_expressions(&parse_turtle(&text).unwrap()),
            Ok(())
        );
    }
}
