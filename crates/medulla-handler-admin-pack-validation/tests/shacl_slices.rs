//! MEDULLA-TYPED-PACKS-R023.3: SHACL validation runs in bounded ontology slices.
#![cfg(all(feature = "owl", feature = "shacl"))]

use medulla_catalog_types::connector_pack::PackViolationCode;
use medulla_handler_admin_pack_validation::admin::connector_pack::import::validation::validate_shapes_union_bounded;
use medulla_rdf_update::pack::union::scoped_union;

const SHAPES: &str = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <urn:ex:> .
ex:ThingShape a sh:NodeShape ;
    sh:targetClass ex:Thing ;
    sh:property [ sh:path ex:name ; sh:minCount 1 ] .
"#;

/// `count` independent things; the named ones carry a name, the rest do not.
fn independent_things(count: usize, unnamed: &[usize]) -> String {
    let mut text = String::from("@prefix ex: <urn:ex:> .\n");
    for index in 0..count {
        text.push_str(&format!("ex:t{index} a ex:Thing .\n"));
        if !unnamed.contains(&index) {
            text.push_str(&format!("ex:t{index} ex:name \"n{index}\" .\n"));
        }
    }
    text
}

fn triples(text: String) -> Vec<medulla_rdf::oxrdf::Triple> {
    scoped_union(&[text]).expect("the ontology parses").triples
}

// spec: MEDULLA-TYPED-PACKS-R023.3
#[test]
fn a_large_ontology_validates_in_slices_with_the_whole_union_result() {
    let shapes = vec![SHAPES.to_string()];
    let conforming = triples(independent_things(300, &[]));
    // 900 ontology triples against the shapes are over a budget of 1_000 steps as one union,
    // and inside it slice by slice.
    assert_eq!(
        validate_shapes_union_bounded(&shapes, &conforming, 1_000),
        Ok(())
    );
    // The same violation set a whole-union run gives: one unnamed thing violates.
    let violating = triples(independent_things(300, &[217]));
    assert_eq!(
        validate_shapes_union_bounded(&shapes, &violating, 1_000_000_000),
        Err((
            PackViolationCode::ShaclViolation,
            "ontology union does not conform to the shapes union"
        ))
    );
    assert_eq!(
        validate_shapes_union_bounded(&shapes, &violating, 1_000),
        validate_shapes_union_bounded(&shapes, &violating, 1_000_000_000),
    );
}

// spec: MEDULLA-TYPED-PACKS-R023.3
#[test]
fn one_oversized_slice_is_validation_budget_exceeded() {
    let shapes = vec![SHAPES.to_string()];
    // One connected component: every thing is the object of the hub, so no slice can be
    // smaller than the whole ontology.
    let mut text = String::from("@prefix ex: <urn:ex:> .\n");
    for index in 0..300 {
        text.push_str(&format!(
            "ex:hub ex:has ex:t{index} .\nex:t{index} a ex:Thing ; ex:name \"n{index}\" .\n"
        ));
    }
    assert_eq!(
        validate_shapes_union_bounded(&shapes, &triples(text), 1_000),
        Err((
            PackViolationCode::ValidationBudgetExceeded,
            "SHACL validation exceeds the deterministic evaluation budget"
        ))
    );
}
