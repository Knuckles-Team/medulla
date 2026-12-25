use super::super::{compose_validated_sources, compose_whole, SCHEMA_ENTRY_ABOX_BUDGET};
use super::*;

const PREFIXES: &str = "@prefix ex: <http://example.org/kept/> .\n\
    @prefix kg: <https://knuckles-team.github.io/ontology/core#> .\n\
    @prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
    @prefix sh: <http://www.w3.org/ns/shacl#> .\n\
    @prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n";

fn admin(name: &str, shapes: Option<&str>, ontology: Option<&str>) -> GraphSchemaSources {
    let document = |text: &str| Arc::from(format!("{PREFIXES}{text}"));
    let origin = SchemaSourceOrigin::Admin {
        name: name.to_string(),
    };
    let source =
        GraphSchemaSource::new(origin, shapes.map(document), ontology.map(document), 0).unwrap();
    let mut sources = GraphSchemaSources::default();
    sources
        .attach_dynamic(format!("admin:{name}"), source)
        .unwrap();
    sources
}

/// A document that adds to a named shape of the core.
fn core_shape() -> String {
    let core = compose_whole(&GraphSchemaSources::default()).unwrap();
    let shape = core.shapes().iter().find_map(|triple| {
        let named = triple.subject.to_string();
        let is_shape = triple.object.to_string() == format!("<{}>", super::super::SH_NODE_SHAPE);
        (is_shape && named.starts_with('<')).then_some(named)
    });
    let shape = shape.expect("the core names a shape");
    format!("{shape} a sh:NodeShape ; sh:targetClass ex:Ticket .")
}

/// Documents that enter, each kind of refusal, and one that carries shapes. A document that does
/// not parse is no case: the attach refuses it (MEDULLA-SRC-AUTH-R003.2).
fn cases() -> Vec<GraphSchemaSources> {
    let ontology = |name, text| admin(name, None, Some(text));
    vec![
        ontology(
            "class",
            "ex:Ticket a owl:Class ; rdfs:subClassOf kg:Event .",
        ),
        ontology("individual", "ex:Ticket a owl:Class . ex:t1 a ex:Ticket ."),
        ontology(
            "incoherent",
            "ex:Both rdfs:subClassOf ex:A , ex:B . ex:A owl:disjointWith ex:B .",
        ),
        ontology(
            "no-model",
            "ex:A owl:disjointWith ex:B . ex:i a ex:A , ex:B .",
        ),
        ontology("redefines", "kg:Tool a owl:ObjectProperty ."),
        ontology("profile", "ex:parent a owl:ReflexiveProperty ."),
        admin(
            "shapes",
            Some("ex:Shape a sh:NodeShape ; sh:targetClass ex:Ticket ."),
            Some("ex:Ticket a owl:Class ."),
        ),
        // No shape excuses an axiom: the ontology beside it is refused as it is without it.
        admin(
            "shapes-incoherent",
            Some("ex:Shape a sh:NodeShape ; sh:targetClass ex:Both ."),
            Some("ex:Both rdfs:subClassOf ex:A , ex:B . ex:A owl:disjointWith ex:B ."),
        ),
        admin("core-shape", Some(&core_shape()), None),
    ]
}

type Entered = Result<ComposedSchema, String>;

fn enter(composed: Entered) -> Entered {
    let composed = composed?;
    composed.require_abox_consistency(SCHEMA_ENTRY_ABOX_BUDGET)?;
    Ok(composed)
}

/// A rendering without blank-node names: an anonymous node is named anew by every parse.
fn rendered(triples: impl Iterator<Item = String>) -> Vec<String> {
    let plain = |word: &str| match word.starts_with("_:") {
        true => "_:".to_string(),
        false => word.to_string(),
    };
    let mut lines: Vec<String> = triples
        .map(|line| line.split(' ').map(plain).collect::<Vec<_>>().join(" "))
        .collect();
    lines.sort();
    lines
}

/// Everything a composition decides, or its refusal.
fn answer(entered: &Entered) -> Result<(Vec<String>, Vec<String>), String> {
    let composed = entered.as_ref().map_err(Clone::clone)?;
    Ok((
        rendered(composed.ontology().iter().map(ToString::to_string)),
        rendered(composed.shapes().iter().map(|triple| triple.to_string())),
    ))
}

// spec: MEDULLA-TYPED-PACKS-R051.3
#[test]
fn a_composition_on_the_kept_core_answers_as_the_whole_one_in_any_order() {
    let cases = cases();
    let whole: Vec<_> = cases
        .iter()
        .map(|sources| answer(&enter(compose_whole(sources))))
        .collect();
    assert_eq!(whole.iter().filter(|answer| answer.is_ok()).count(), 3);
    let same = |at: usize| {
        let entered = enter(compose_validated_sources(&cases[at]));
        assert!(answer(&entered) == whole[at], "case {at}");
    };
    (0..cases.len()).for_each(same);
    (0..cases.len()).rev().for_each(same);
    std::thread::scope(|scope| {
        for start in 0..4 {
            let (same, cases) = (&same, &cases);
            scope.spawn(move || (start..start + 4).for_each(|at| same(at % cases.len())));
        }
    });
}

// spec: MEDULLA-TYPED-PACKS-R051.3
#[test]
fn an_attached_document_is_composed_on_the_one_kept_core() {
    let cases = cases();
    let first = compose(&cases[0]).unwrap();
    let second = compose(&cases[1]).unwrap();
    let core = |composed: &ComposedSchema| Arc::clone(&composed.entering.as_ref().unwrap().core);
    assert!(Arc::ptr_eq(&core(&first), &core(&second)));
    assert!(Arc::ptr_eq(first.policy(), second.policy()));
    assert_eq!(first.entering.as_ref().unwrap().added.len(), 2);
    let ordered = |pair: &[Triple]| pair[0].to_string() < pair[1].to_string();
    assert!(first.ontology().windows(2).all(ordered));
}

// spec: MEDULLA-TYPED-PACKS-R051.3
#[test]
fn every_refusal_is_composed_whole() {
    let kept: Vec<bool> = cases()
        .iter()
        .map(|sources| compose(sources).is_some())
        .collect();
    // The individuals of `no-model` are decided where the schema enters, not here.
    assert_eq!(
        kept,
        [true, true, false, true, false, false, true, false, false]
    );
}

// spec: MEDULLA-TYPED-PACKS-R051.3
#[test]
fn attached_shapes_are_compiled_with_the_core_and_change_no_other_policy() {
    let cases = cases();
    let (plain, shaped) = (compose(&cases[0]).unwrap(), compose(&cases[6]).unwrap());
    let size = |composed: &ComposedSchema| composed.shapes().len();
    assert_eq!(size(&shaped), size(&plain) + 2);
    let core = &plain.entering.as_ref().unwrap().core;
    assert!(Arc::ptr_eq(plain.policy(), &core.policy));
    assert_eq!(size(&compose(&cases[1]).unwrap()), size(&plain));
}

// spec: MEDULLA-TYPED-PACKS-R051.3
#[test]
fn another_core_replaces_the_kept_one_with_its_cache() {
    let sources = &cases()[0];
    let mut kept = None;
    let first = current(&mut kept, sources).unwrap();
    assert!(Arc::ptr_eq(&first, &current(&mut kept, sources).unwrap()));
    let mut other = sources.clone();
    let name = other.core.keys().next().unwrap().clone();
    let source = other.core.remove(&name).unwrap();
    other.core.insert(format!("{name}-moved"), source);
    let second = current(&mut kept, &other).unwrap();
    assert!(!Arc::ptr_eq(&first, &second));
    let weak = Arc::downgrade(&first);
    drop(first);
    assert!(weak.upgrade().is_none(), "nothing holds the replaced core");
}
