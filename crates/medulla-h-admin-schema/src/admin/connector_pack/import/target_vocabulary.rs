//! MEDULLA-TYPED-PACKS-R819.1: a pack mapping may target a tenant's own vocabulary.
//!
//! A pack lists the ontology IRIs of the tenant's runtime-imported vocabularies it maps into in
//! `target_vocabulary` (empty means the core modules only). The import resolves each listed IRI
//! against the vocabularies the tenant has imported. A mapping target that is a term of a listed
//! vocabulary validates; a target that is a term of an imported vocabulary the pack did not list
//! refuses `PACK_MAPPING_TARGET_UNKNOWN` naming the term; a listed IRI that is not imported
//! refuses `PACK_VOCABULARY_NOT_IMPORTED`.

use std::collections::{BTreeMap, BTreeSet};

use medulla_catalog_types::connector_pack::ConnectorSchemaMapping;

/// The most vocabularies one pack may list.
pub const MAX_TARGET_VOCABULARIES: usize = 32;

/// The terms (classes and properties) each imported tenant ontology declares, by ontology IRI.
pub type TenantVocabularies = BTreeMap<String, BTreeSet<String>>;

/// Every term a mapping targets: its class and each target field name.
fn targets(mapping: &ConnectorSchemaMapping) -> impl Iterator<Item = &str> {
    std::iter::once(mapping.ontology_class.as_str())
        .chain(mapping.fields.values().map(String::as_str))
}

/// Whether a target is an absolute IRI, so it could belong to a tenant vocabulary.
fn is_iri(term: &str) -> bool {
    term.starts_with("http://") || term.starts_with("https://") || term.starts_with("urn:")
}

/// Whether any mapping target is an absolute IRI.
pub fn names_absolute_terms(mappings: &[&ConnectorSchemaMapping]) -> bool {
    mappings.iter().flat_map(|m| targets(m)).any(is_iri)
}

/// Resolve the listed vocabularies and every mapping target. `Err` carries the refusal code and
/// detail as `CODE: detail`.
pub fn check(
    listed: &[String],
    mappings: &[&ConnectorSchemaMapping],
    tenant: &TenantVocabularies,
) -> Result<(), String> {
    if listed.len() > MAX_TARGET_VOCABULARIES {
        return Err(format!(
            "MALFORMED_INDEX: target_vocabulary lists {} IRIs, the bound is {MAX_TARGET_VOCABULARIES}",
            listed.len()
        ));
    }
    for iri in listed {
        if !tenant.contains_key(iri) {
            return Err(format!(
                "PACK_VOCABULARY_NOT_IMPORTED: target vocabulary <{iri}> is not imported for this tenant"
            ));
        }
    }
    let listed: BTreeSet<&str> = listed.iter().map(String::as_str).collect();
    for term in mappings
        .iter()
        .flat_map(|m| targets(m))
        .filter(|t| is_iri(t))
    {
        let in_listed = tenant
            .iter()
            .any(|(iri, terms)| listed.contains(iri.as_str()) && terms.contains(term));
        if in_listed {
            continue;
        }
        if let Some((iri, _)) = tenant
            .iter()
            .find(|(iri, terms)| !listed.contains(iri.as_str()) && terms.contains(term))
        {
            return Err(format!(
                "PACK_MAPPING_TARGET_UNKNOWN: <{term}> is a term of <{iri}>, which the pack does not list in target_vocabulary"
            ));
        }
    }
    Ok(())
}

/// The classes and properties a Turtle ontology document declares.
#[cfg(feature = "rdf")]
pub fn declared_terms(document: &str) -> Result<BTreeSet<String>, String> {
    use medulla_rdf::oxrdf::Term;
    const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
    const DECLARING: [&str; 6] = [
        "http://www.w3.org/2002/07/owl#Class",
        "http://www.w3.org/2000/01/rdf-schema#Class",
        "http://www.w3.org/2002/07/owl#ObjectProperty",
        "http://www.w3.org/2002/07/owl#DatatypeProperty",
        "http://www.w3.org/2002/07/owl#AnnotationProperty",
        "http://www.w3.org/1999/02/22-rdf-syntax-ns#Property",
    ];
    let mut out = BTreeSet::new();
    for triple in medulla_rdf::mapping::parse_turtle(document)? {
        let declares = triple.predicate.as_str() == RDF_TYPE
            && matches!(&triple.object, Term::NamedNode(n) if DECLARING.contains(&n.as_str()));
        if let (true, medulla_rdf::oxrdf::NamedOrBlankNode::NamedNode(subject)) =
            (declares, &triple.subject)
        {
            out.insert(subject.as_str().to_string());
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R819.1
    #[cfg(feature = "rdf")]
    #[test]
    fn declared_terms_are_the_classes_and_properties_of_the_document() {
        let terms = declared_terms(
            "@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
             <http://t/o#A> a owl:Class .\n<http://t/o#p> a owl:DatatypeProperty .\n\
             <http://t/o#x> <http://t/o#q> <http://t/o#y> .\n",
        )
        .unwrap();
        assert_eq!(
            terms,
            BTreeSet::from(["http://t/o#A".to_string(), "http://t/o#p".to_string()])
        );
    }
}
