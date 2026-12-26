//! The Turtle of a pack as the engine reads it.
//!
//! An author's document can name a term a release has renamed, or an address of a namespace it
//! has moved. Import, projection and attach read a document through [`admit`], so all three see
//! the current addresses and the graph holds no other. The stored body stays the author's bytes:
//! the pack digest covers it.

use std::collections::{BTreeMap, BTreeSet};

use medulla_rdf::oxrdf::{Literal, NamedNode, NamedOrBlankNode, Term};

use crate::retired_terms::{current_iri, document_may_name_retired, is_untranslated, rewrite_text};

/// What [`admit`] changed in one document.
#[derive(Debug, Default)]
pub struct Admitted {
    /// The document to read; `None` when nothing changed.
    pub text: Option<String>,
    /// Every retired address the document names, with the one it is read as.
    pub renamed: BTreeMap<String, String>,
    /// Every address of a retired namespace that nothing translates. The import refuses them.
    pub untranslated: BTreeSet<String>,
}

/// Read `text` with every retired address replaced.
pub fn admit(text: &str) -> Result<Admitted, String> {
    let mut admitted = Admitted::default();
    if !document_may_name_retired(text) {
        return Ok(admitted);
    }
    let mut kept = Vec::new();
    for mut triple in medulla_rdf::mapping::parse_turtle_for_composition(text)? {
        if let NamedOrBlankNode::NamedNode(node) = &mut triple.subject {
            admitted.rename(node);
        }
        admitted.rename(&mut triple.predicate);
        match &mut triple.object {
            Term::NamedNode(node) => admitted.rename(node),
            Term::Literal(literal) => admitted.rename_in(literal),
            _ => {}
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

impl Admitted {
    fn rename(&mut self, node: &mut NamedNode) {
        let named = current_iri(node.as_str());
        if let Some(current) = named {
            self.renamed
                .insert(node.as_str().to_string(), current.clone());
            *node = NamedNode::new_unchecked(current);
        } else if is_untranslated(node.as_str()) {
            self.untranslated.insert(node.as_str().to_string());
        }
    }

    /// The type of a literal is an address, and its text can hold some, as `xsd:anyURI` does.
    fn rename_in(&mut self, literal: &mut Literal) {
        if literal.language().is_some() {
            return;
        }
        let mut datatype = literal.datatype().into_owned();
        self.rename(&mut datatype);
        let text = rewrite_text(literal.value());
        if let Some(text) = &text {
            self.renamed
                .insert(literal.value().to_string(), text.clone());
        }
        if text.is_some() || datatype.as_ref() != literal.datatype() {
            let text = text.unwrap_or_else(|| literal.value().to_string());
            *literal = Literal::new_typed_literal(text, datatype);
        }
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
                machine.to_string()
            )])
        );
        // A longer name that starts with a retired one is another term.
        let other = format!("{PREFIXES}ex:Node rdfs:subClassOf infra:HostLimit .\n");
        assert!(admit(&other).unwrap().text.is_none());
    }

    // spec: MEDULLA-TYPED-PACKS-R105.10.6
    #[test]
    fn an_address_of_a_retired_namespace_is_read_or_named() {
        let old = "http://knuckles.team/kg";
        let text = format!(
            "@prefix kg: <{old}#> .\n\
             @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
             @prefix xsd: <http://www.w3.org/2001/XMLSchema#> .\n\
             <{old}/blender#Scene> rdfs:subClassOf kg:Artifact ;\n\
                 rdfs:isDefinedBy \"{old}/blender\"^^xsd:anyURI .\n"
        );
        let admitted = admit(&text).unwrap();
        let read = admitted.text.unwrap();
        assert!(!read.contains("knuckles.team/"), "{read}");
        for iri in [
            medulla_types::ontology_iri!("blender#Scene"),
            medulla_types::ontology_iri!("core#Artifact"),
        ] {
            assert!(read.contains(&format!("<{iri}>")), "{read}");
        }
        assert!(admitted.untranslated.is_empty());

        let unknown = "http://knuckles.team/other#Thing";
        let text = format!("<{unknown}> <https://example.org/p> <https://example.org/o> .\n");
        let admitted = admit(&text).unwrap();
        assert_eq!(admitted.untranslated, BTreeSet::from([unknown.to_string()]));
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
