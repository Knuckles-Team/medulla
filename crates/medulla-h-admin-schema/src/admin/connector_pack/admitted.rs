//! The Turtle of a pack as the engine reads it.
//!
//! An author's document can name a term a release has renamed. Import, projection and attach
//! read a document through [`admit`], so all three see the current terms. The stored body stays
//! the author's bytes: the pack digest covers it.

use std::collections::BTreeMap;

use medulla_rdf::oxrdf::{NamedNode, NamedOrBlankNode, Term};

use crate::retired_terms::current_term;

/// What [`admit`] changed in one document.
#[derive(Debug, Default)]
pub struct Admitted {
    /// The document to read; `None` when nothing changed.
    pub text: Option<String>,
    /// Every retired term the document names, with the term it is read as.
    pub renamed: BTreeMap<String, &'static str>,
}

/// Read `text` with every retired term replaced.
pub fn admit(text: &str) -> Result<Admitted, String> {
    let mut admitted = Admitted::default();
    let mut kept = Vec::new();
    for mut triple in medulla_rdf::mapping::parse_turtle_for_composition(text)? {
        let renamed = &mut admitted.renamed;
        if let NamedOrBlankNode::NamedNode(node) = &mut triple.subject {
            rename(node, renamed);
        }
        rename(&mut triple.predicate, renamed);
        if let Term::NamedNode(node) = &mut triple.object {
            rename(node, renamed);
        }
        kept.push(triple);
    }
    if !admitted.renamed.is_empty() {
        admitted.text = Some(medulla_rdf::mapping::to_ntriples(&kept)?);
    }
    Ok(admitted)
}

/// [`admit`] for a reader that needs only the document. The import has reported the changes.
pub fn admitted_text(text: &str) -> Result<std::borrow::Cow<'_, str>, String> {
    Ok(match admit(text)?.text {
        Some(text) => text.into(),
        None => text.into(),
    })
}

fn rename(node: &mut NamedNode, renamed: &mut BTreeMap<String, &'static str>) {
    if let Some(current) = current_term(node.as_str()) {
        renamed.insert(node.as_str().to_string(), current);
        *node = NamedNode::new_unchecked(current);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PREFIXES: &str =
        "@prefix cp: <https://knuckles-team.github.io/ontology/connector-pack#> .\n\
        @prefix infra: <https://knuckles-team.github.io/ontology/infrastructure#> .\n\
        @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
        @prefix ex: <https://example.org/> .\n";

    // spec: MEDULLA-TYPED-PACKS-R105.10.6
    #[test]
    fn a_retired_term_is_read_as_the_current_one() {
        let text = format!("{PREFIXES}ex:Node rdfs:subClassOf infra:Host .\n");
        let admitted = admit(&text).unwrap();
        let machine = medulla_types::ontology_iri!("core#Machine");
        assert_eq!(
            admitted.text.unwrap(),
            format!(
                "<https://example.org/Node> \
                 <http://www.w3.org/2000/01/rdf-schema#subClassOf> <{machine}> .\n"
            )
        );
        assert_eq!(
            admitted.renamed,
            BTreeMap::from([(
                medulla_types::ontology_iri!("infrastructure#Host").to_string(),
                machine
            )])
        );
        // A longer name that starts with a retired one is another term.
        let other = format!("{PREFIXES}ex:Node rdfs:subClassOf infra:HostLimit .\n");
        assert!(admit(&other).unwrap().text.is_none());
    }

    // spec: MEDULLA-TYPED-PACKS-R105.10.6
    #[test]
    fn a_document_without_a_retired_term_keeps_its_bytes() {
        let text =
            format!("{PREFIXES}ex:a rdfs:label \"A\" ; rdfs:seeAlso [ rdfs:label \"b\" ] .\n");
        assert!(matches!(
            admitted_text(&text).unwrap(),
            std::borrow::Cow::Borrowed(kept) if kept == text
        ));
    }
}
