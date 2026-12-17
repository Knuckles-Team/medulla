//! The shared core is held to the full computation: for every graph, the result of
//! [`reason_distributed_weighted`] over the saturated shipped core plus the graph's own
//! axioms equals the result over the whole union computed from scratch
//! (MEDULLA-FEDERATED-QUERY-R010.2).

use rand::seq::SliceRandom;
use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

use super::*;
use medulla_rdf::mapping::parse_turtle;

const NOW: u64 = 1_000_000;
const PREFIXES: &str = "@prefix ex: <http://example.org/> .\n\
@prefix owl: <http://www.w3.org/2002/07/owl#> .\n\
@prefix rdf: <http://www.w3.org/1999/02/22-rdf-syntax-ns#> .\n\
@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n";

fn view(individuals: &[(String, String)]) -> medulla_graph_core::graph::GraphView {
    let core = medulla_graph_core::graph::GraphCore::new();
    for (id, class) in individuals {
        let blob = rmp_serde::to_vec_named(&serde_json::json!({
            "type": class,
            "confidence": 1.0,
            "last_access": NOW,
        }))
        .unwrap();
        core.add_node(id.clone(), blob);
    }
    core.analysis_snapshot()
}

fn request<'a>(
    views: &'a [&'a medulla_graph_core::graph::GraphView],
    extra: &'a [Triple],
) -> WeightedReasonRequest<'a> {
    WeightedReasonRequest {
        views,
        extra_ontology_triples: extra,
        now: NOW,
        half_life: 30.0,
        class_base: "http://example.org/",
        target_class: "",
        min_confidence: 0.0,
    }
}

fn close(left: f64, right: f64) -> bool {
    (left - right).abs() <= 1e-9
}

fn assert_same(label: &str, shared: &WeightedReasonResult, fresh: &WeightedReasonResult) {
    assert_eq!(shared.consistent, fresh.consistent, "{label}: consistent");
    assert_eq!(
        shared.unsatisfiable, fresh.unsatisfiable,
        "{label}: unsatisfiable"
    );
    let pairs = |rows: &[(String, String, f64)]| -> Vec<(String, String)> {
        rows.iter()
            .map(|(a, b, _)| (a.clone(), b.clone()))
            .collect()
    };
    assert_eq!(
        pairs(&shared.subclasses),
        pairs(&fresh.subclasses),
        "{label}: subclasses"
    );
    assert_eq!(
        pairs(&shared.instances),
        pairs(&fresh.instances),
        "{label}: instances"
    );
    for (left, right) in shared
        .subclasses
        .iter()
        .zip(&fresh.subclasses)
        .chain(shared.instances.iter().zip(&fresh.instances))
    {
        assert!(
            close(left.2, right.2),
            "{label}: confidence of {} {} differs: {} against {}",
            left.0,
            left.1,
            left.2,
            right.2
        );
    }
    type Fact = (String, String, String, bool);
    let facts = |result: &WeightedReasonResult| -> BTreeSet<Fact> {
        result
            .property_facts
            .iter()
            .map(|fact| {
                (
                    fact.subject.clone(),
                    fact.predicate.clone(),
                    fact.object.clone(),
                    fact.asserted,
                )
            })
            .collect()
    };
    assert_eq!(facts(shared), facts(fresh), "{label}: property facts");
}

/// Two ordered name pairs.
type NamePairs = Vec<(String, String)>;

/// A named subclass pair and a named disjoint pair of the shipped core.
fn core_vocabulary() -> (NamePairs, NamePairs) {
    let triples = tbox_triples_from_view(&view(&[]));
    let named = |term: &NamedOrBlankNode| match term {
        NamedOrBlankNode::NamedNode(node) => Some(node.as_str().to_string()),
        NamedOrBlankNode::BlankNode(_) => None,
    };
    let mut subclass = Vec::new();
    let mut disjoint = Vec::new();
    for triple in &triples {
        let (Some(subject), Term::NamedNode(object)) = (named(&triple.subject), &triple.object)
        else {
            continue;
        };
        match triple.predicate.as_str() {
            RDFS_SUBCLASS_OF if subject != object.as_str() => {
                subclass.push((subject, object.as_str().to_string()));
            }
            "http://www.w3.org/2002/07/owl#disjointWith" => {
                disjoint.push((subject, object.as_str().to_string()));
            }
            _ => {}
        }
    }
    assert!(
        subclass.len() > 10 && !disjoint.is_empty(),
        "the core has axioms"
    );
    (subclass, disjoint)
}

struct Case {
    label: String,
    turtle: String,
    individuals: Vec<(String, String)>,
}

fn individual(id: &str, class: &str) -> (String, String) {
    (format!("<http://example.org/{id}>"), class.to_string())
}

fn fixed_cases(subclass: &[(String, String)], disjoint: &[(String, String)]) -> Vec<Case> {
    let (sub, sup) = &subclass[0];
    let (other_sub, other_sup) = &subclass[subclass.len() / 2];
    let (left, right) = &disjoint[0];
    let case = |label: &str, body: String, individuals: Vec<(String, String)>| Case {
        label: label.to_string(),
        turtle: format!("{PREFIXES}{body}"),
        individuals,
    };
    vec![
        case("no axioms of its own", String::new(), vec![]),
        case(
            "a subclass of a core class",
            format!("ex:Mine rdfs:subClassOf <{sup}> .\n"),
            vec![individual("a", "<http://example.org/Mine>")],
        ),
        case(
            "an extra superclass on a core class",
            format!(
                "<{sub}> rdfs:subClassOf ex:Above .\nex:Above rdfs:subClassOf <{other_sup}> .\n"
            ),
            vec![individual("b", &format!("<{sub}>"))],
        ),
        case(
            "an equivalence on a core class",
            format!("<{other_sub}> owl:equivalentClass ex:Same .\n"),
            vec![individual("c", "<http://example.org/Same>")],
        ),
        case(
            "disjointness between core classes",
            format!("ex:Both rdfs:subClassOf <{left}> , <{right}> .\n"),
            vec![individual("d", "<http://example.org/Both>")],
        ),
        case(
            "a property chain",
            "ex:p owl:propertyChainAxiom ( ex:q ex:r ) .\n\
             ex:x ex:q ex:y .\nex:y ex:r ex:z .\n"
                .to_string(),
            vec![],
        ),
        case(
            "a contradiction with the core",
            format!(
                "ex:Clash rdfs:subClassOf <{left}> .\nex:Clash rdfs:subClassOf <{right}> .\n\
                 <{left}> owl:disjointWith <{right}> .\n"
            ),
            vec![individual("e", "<http://example.org/Clash>")],
        ),
        case(
            "a restriction the tableau must decide",
            format!(
                "ex:Holder rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:has ;\
                 owl:minCardinality 1 ] .\nex:Holder rdfs:subClassOf <{sup}> .\n"
            ),
            vec![individual("f", "<http://example.org/Holder>")],
        ),
    ]
}

fn random_cases(subclass: &[(String, String)], disjoint: &[(String, String)]) -> Vec<Case> {
    let mut rng = ChaCha8Rng::seed_from_u64(0x0d17_c0de);
    let mut cases = Vec::new();
    for round in 0..3 {
        let mut body = String::new();
        let mut individuals = Vec::new();
        let local = |rng: &mut ChaCha8Rng| format!("ex:C{}", rng.gen_range(0..6));
        let core_class = |rng: &mut ChaCha8Rng| {
            let pair = subclass.choose(rng).expect("core subclass pairs");
            if rng.gen_bool(0.5) {
                pair.0.clone()
            } else {
                pair.1.clone()
            }
        };
        for _ in 0..rng.gen_range(2..6) {
            match rng.gen_range(0..6) {
                0 => body.push_str(&format!("{} rdfs:subClassOf <{}> .\n", local(&mut rng), core_class(&mut rng))),
                1 => body.push_str(&format!("<{}> rdfs:subClassOf {} .\n", core_class(&mut rng), local(&mut rng))),
                2 => body.push_str(&format!("{} rdfs:subClassOf {} .\n", local(&mut rng), local(&mut rng))),
                3 => body.push_str(&format!("{} owl:equivalentClass <{}> .\n", local(&mut rng), core_class(&mut rng))),
                4 => {
                    let (a, b) = disjoint.choose(&mut rng).expect("core disjoint pairs");
                    body.push_str(&format!("{} rdfs:subClassOf <{a}> .\n{} rdfs:subClassOf <{b}> .\n", local(&mut rng), local(&mut rng)));
                }
                _ => body.push_str(&format!(
                    "{} rdfs:subClassOf [ a owl:Restriction ; owl:onProperty ex:p{} ; owl:someValuesFrom <{}> ] .\n",
                    local(&mut rng),
                    rng.gen_range(0..3),
                    core_class(&mut rng)
                )),
            }
        }
        for index in 0..rng.gen_range(1..4) {
            individuals.push(individual(
                &format!("r{round}i{index}"),
                &format!("<http://example.org/C{}>", rng.gen_range(0..6)),
            ));
        }
        cases.push(Case {
            label: format!("random ontology {round}"),
            turtle: format!("{PREFIXES}{body}"),
            individuals,
        });
    }
    cases
}

/// One shared reasoner serves every case in turn, as an engine does; each case is held to
/// a fresh reasoner's full computation over the whole union.
#[test]
fn the_shared_core_gives_the_result_of_the_full_computation() {
    let (subclass, disjoint) = core_vocabulary();
    let shared = OwlReasoner::default();
    let mut cases = fixed_cases(&subclass, &disjoint);
    cases.extend(random_cases(&subclass, &disjoint));
    for case in cases {
        let extra = parse_turtle(&case.turtle).expect("the case axioms parse");
        let graph = view(&case.individuals);
        let views = [&graph];
        let request = request(&views, &extra);
        let split = reason_distributed_weighted_with(&shared, &request, true)
            .expect("the shared call completes");
        let fresh = reason_distributed_weighted_with(&OwlReasoner::default(), &request, false)
            .expect("the full call completes");
        assert_same(&case.label, &split, &fresh);
    }
}

/// Two graphs on one core share it, and two views of different cores do not.
#[test]
fn views_of_one_core_share_it_and_a_second_core_takes_the_full_path() {
    let shared = OwlReasoner::default();
    let first = view(&[individual("g1", "<http://example.org/A>")]);
    let second = view(&[individual("g2", "<http://example.org/B>")]);
    assert!(core_share::split_views(&shared.cores, &[&first, &second], &[]).is_some());

    let mut sources = (*first.schema_sources).clone();
    sources.core.clear();
    let mut odd = view(&[]);
    odd.schema_sources = Arc::new(sources);
    assert!(core_share::split_views(&shared.cores, &[&first, &odd], &[]).is_none());
}

/// The fill the engine starts at boot leaves the reasoner ready, runs once, and does not
/// change what a call answers.
#[test]
fn a_filled_core_answers_as_the_full_computation_does() {
    let (subclass, disjoint) = core_vocabulary();
    let reasoner = OwlReasoner::default();
    assert_eq!(reasoner.core_fill_status().state, CoreFillState::Idle);
    reasoner.fill_core();
    let CoreFillState::Ready { .. } = reasoner.core_fill_status().state else {
        panic!("the fill of the shipped core completes");
    };
    reasoner.fill_core();
    assert_eq!(reasoner.core_fill_status().waited_calls, 0);
    let case = fixed_cases(&subclass, &disjoint).swap_remove(1);
    let extra = parse_turtle(&case.turtle).expect("the case axioms parse");
    let graph = view(&case.individuals);
    let views = [&graph];
    let request = request(&views, &extra);
    let filled = reason_distributed_weighted(&reasoner, &request).expect("the call completes");
    let fresh = reason_distributed_weighted_with(&OwlReasoner::default(), &request, false)
        .expect("the full call completes");
    assert_same(&case.label, &filled, &fresh);
}
