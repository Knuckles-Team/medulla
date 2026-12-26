//! MEDULLA-DURABLE-KERNEL-R064: the memoized compiled shapes report exactly what
//! parse-per-write validation reports.

use medulla_rdf::oxrdf::{Graph, Literal, NamedNode, Term, Triple};
use medulla_shacl::{check_write, graph_from_turtle, validate, CompiledPolicy};

const SHAPES: &str = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <https://example.org/s#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:PersonShape a sh:NodeShape ; sh:targetClass ex:Person ;
  sh:property [ sh:path ex:name ; sh:minCount 1 ; sh:datatype xsd:string ] .
ex:OffShape a sh:NodeShape ; sh:deactivated true ; sh:targetClass ex:Person ;
  sh:property [ sh:path ex:age ; sh:minCount 1 ] .
"#;

const CONFORMING: &str = r#"
@prefix ex: <https://example.org/s#> .
ex:a a ex:Person ; ex:name "Ada" .
"#;

const VIOLATING: &str = r#"
@prefix ex: <https://example.org/s#> .
ex:b a ex:Person .
"#;

// spec: MEDULLA-DURABLE-KERNEL-R064
#[test]
fn compiled_shapes_report_the_same_as_parse_per_write() {
    let shapes = graph_from_turtle(SHAPES).unwrap();
    let compiled = CompiledPolicy::compile(shapes.clone());
    assert_eq!(
        compiled.root_count(),
        1,
        "the deactivated shape is not held"
    );
    for data_ttl in [CONFORMING, VIOLATING] {
        let data = graph_from_turtle(data_ttl).unwrap();
        let direct = validate(&shapes, &data).unwrap();
        let memoized = compiled.validate(&data).unwrap();
        assert_eq!(direct.conforms, memoized.conforms);
        assert_eq!(direct.results.len(), memoized.results.len());
    }
    let bad = graph_from_turtle(VIOLATING).unwrap();
    assert!(!compiled.validate(&bad).unwrap().conforms);
    let good = graph_from_turtle(CONFORMING).unwrap();
    assert!(compiled.validate(&good).unwrap().conforms);
}

/// One root shape per way a shape can read the data.
const EVERY_READ: &str = r#"
@prefix sh: <http://www.w3.org/ns/shacl#> .
@prefix ex: <https://example.org/s#> .
@prefix xsd: <http://www.w3.org/2001/XMLSchema#> .
ex:Count a sh:NodeShape ; sh:targetClass ex:C0 ; sh:property [ sh:path ex:p0 ; sh:maxCount 1 ] .
ex:Required a sh:NodeShape ; sh:targetClass ex:C1 ; sh:property [ sh:path ex:p1 ; sh:minCount 1 ] .
ex:Typed a sh:NodeShape ; sh:targetSubjectsOf ex:p2 ; sh:property [ sh:path ex:p2 ; sh:class ex:C2 ] .
ex:Kind a sh:NodeShape ; sh:targetObjectsOf ex:p3 ; sh:nodeKind sh:IRI .
ex:Node a sh:NodeShape ; sh:targetNode ex:n0 ; sh:property [ sh:path ex:p4 ; sh:hasValue ex:n1 ] .
ex:Inverse a sh:NodeShape ; sh:targetClass ex:C3 ;
  sh:property [ sh:path [ sh:inversePath ex:p5 ] ; sh:maxCount 1 ] .
ex:Walk a sh:NodeShape ; sh:targetClass ex:C0 ;
  sh:property [ sh:path [ sh:oneOrMorePath ex:p6 ] ; sh:maxCount 2 ] .
ex:Nested a sh:NodeShape ; sh:targetClass ex:C2 ; sh:property [ sh:path ex:p7 ; sh:node ex:Inner ] .
ex:Inner a sh:NodeShape ; sh:property [ sh:path ex:p1 ; sh:minCount 1 ] .
ex:Logic a sh:NodeShape ; sh:targetClass ex:C3 ;
  sh:or ( [ sh:path ex:p0 ; sh:minCount 1 ] [ sh:not [ sh:path ex:p2 ; sh:minCount 1 ] ] ) .
ex:Closed a sh:NodeShape ; sh:targetClass ex:C4 ; sh:closed true ;
  sh:ignoredProperties ( <http://www.w3.org/1999/02/22-rdf-syntax-ns#type> ) ;
  sh:property [ sh:path ex:p0 ] .
ex:Loop a sh:NodeShape ; sh:targetClass ex:C1 ;
  sh:sparql [ sh:message "loop" ; sh:prefixes ex:ns ;
    sh:select "SELECT $this WHERE { $this ex:p6+ $this }" ] .
ex:Crowd a sh:NodeShape ; sh:targetClass ex:C2 ;
  sh:sparql [ sh:message "crowd" ; sh:prefixes ex:ns ;
    sh:select """SELECT $this WHERE { { SELECT $this (COUNT(?o) AS ?n) WHERE { $this ex:p3 ?o } GROUP BY $this }
      FILTER(?n > 1) }""" ] .
ex:Absent a sh:NodeShape ; sh:targetClass ex:C3 ;
  sh:sparql [ sh:message "absent" ; sh:prefixes ex:ns ;
    sh:select "SELECT $this WHERE { ?o ex:p4 $this . FILTER NOT EXISTS { ?o a ex:C0 } }" ] .
ex:ns sh:declare [ sh:prefix "ex" ; sh:namespace "https://example.org/s#"^^xsd:anyURI ] .
"#;

/// Whether `graph` has an instance of `class`.
fn holds(graph: &Graph, class: &NamedNode) -> bool {
    let rdf_type = NamedNode::new("http://www.w3.org/1999/02/22-rdf-syntax-ns#type").unwrap();
    graph
        .subjects_for_predicate_object(&rdf_type, class)
        .next()
        .is_some()
}

/// A xorshift sequence: the same writes at every run.
struct Random(u64);

impl Random {
    fn below(&mut self, bound: u64) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0 % bound
    }

    fn triple(&mut self) -> Triple {
        let iri = |name: String| NamedNode::new(format!("https://example.org/s#{name}")).unwrap();
        let subject = iri(format!("n{}", self.below(6)));
        if self.below(3) == 0 {
            let rdf_type =
                NamedNode::new("http://www.w3.org/1999/02/22-rdf-syntax-ns#type").unwrap();
            return Triple::new(subject, rdf_type, iri(format!("C{}", self.below(6))));
        }
        let predicate = iri(format!("p{}", self.below(9)));
        let object: Term = if self.below(5) == 0 {
            Literal::new_simple_literal(format!("v{}", self.below(3))).into()
        } else {
            iri(format!("n{}", self.below(6))).into()
        };
        Triple::new(subject, predicate, object)
    }
}

/// MEDULLA-DURABLE-KERNEL-R064.2: checking only the shapes that read a triple of the write gives
/// what checking every shape gives, violation for violation and in the same order, over random
/// writes that add and remove. Every write is applied, so the base holds violations too.
// spec: MEDULLA-DURABLE-KERNEL-R064.2
#[test]
fn a_scoped_check_introduces_what_the_full_check_introduces() {
    let shapes = graph_from_turtle(EVERY_READ).unwrap();
    let policy = CompiledPolicy::compile(shapes.clone());
    let (mut refused, mut narrowed, mut skipped) = (0, 0, 0);
    for seed in 1..=40_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut base = Graph::new();
        for step in 0..60 {
            let additions: Vec<Triple> = (0..random.below(3)).map(|_| random.triple()).collect();
            let held: Vec<Triple> = base.iter().map(|triple| triple.into_owned()).collect();
            let removals: Vec<Triple> = (0..random.below(3))
                .filter(|_| !held.is_empty())
                .map(|_| held[random.below(held.len() as u64) as usize].clone())
                .filter(|triple| !additions.contains(triple))
                .collect();
            let full = check_write(&shapes, &base, &additions, &removals).unwrap();
            let scope = policy.scope(additions.iter().chain(&removals), |class| {
                holds(&base, class)
            });
            let scoped = policy
                .introduced(&scope, &base, &additions, &removals, &[])
                .unwrap();
            assert_eq!(
                format!("{:?}", full.introduced),
                format!("{scoped:?}"),
                "seed {seed} step {step}: +{additions:?} -{removals:?}"
            );
            refused += usize::from(!scoped.is_empty());
            narrowed += usize::from(scope.root_count() < policy.root_count());
            skipped += usize::from(scope.root_count() == 1);
            for triple in &removals {
                base.remove(triple);
            }
            for triple in &additions {
                base.insert(triple);
            }
        }
    }
    // The run means something only when it refuses, narrows, and leaves the closed shape alone.
    assert!(refused > 200, "{refused} writes introduce a violation");
    assert!(
        narrowed > 1_000,
        "{narrowed} writes are checked by fewer shapes"
    );
    assert!(
        skipped > 100,
        "{skipped} writes touch only what the closed shape reads"
    );
}

/// MEDULLA-DURABLE-KERNEL-R064.2: a constraint that cannot be evaluated, or whose reads cannot
/// be named, is checked at every write, so an unevaluable policy goes on refusing every write.
#[test]
fn a_constraint_whose_reads_are_unknown_is_checked_at_every_write() {
    let write = [Triple::new(
        NamedNode::new("https://example.org/s#n").unwrap(),
        NamedNode::new("https://example.org/s#unrelated").unwrap(),
        NamedNode::new("https://example.org/s#m").unwrap(),
    )];
    for select in [
        "SELECT $this WHERE { $this ?p ?o }",
        "SELECT $this WHERE { $this !ex:p ?o }",
        "SELECT $this WHERE { ?a ex:p* ?b }",
        "SELECT $this WHERE { GRAPH ex:g { $this ex:p ?o } }",
        "SELECT $this WHERE { $this ex:p ?o MINUS { $this ex:q ?o } }",
        "SELECT $this WHERE { $this ex:p ?o . FILTER(IF(true, true, false)) }",
        "SELECT $this WHERE { not a query",
    ] {
        let shapes = graph_from_turtle(&format!(
            "@prefix sh: <http://www.w3.org/ns/shacl#> . @prefix ex: <https://example.org/s#> . \
             @prefix xsd: <http://www.w3.org/2001/XMLSchema#> . \
             ex:S a sh:NodeShape ; sh:targetClass ex:T ; \
               sh:sparql [ sh:prefixes ex:ns ; sh:select \"{select}\" ] . \
             ex:ns sh:declare [ sh:prefix \"ex\" ; sh:namespace \"https://example.org/s#\"^^xsd:anyURI ] ."
        ))
        .unwrap();
        let policy = CompiledPolicy::compile(shapes);
        assert_eq!(
            policy.scope(write.iter(), |_| true).root_count(),
            1,
            "{select}"
        );
        assert_eq!(policy.always_checked().len(), 1, "{select}");
    }
}

/// The shapes the engine ships, as one graph.
fn shipped_shapes() -> Graph {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/../medulla-core/ontology");
    let mut files: Vec<_> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.to_string_lossy().ends_with("shapes.ttl"))
        .collect();
    files.sort();
    let mut shapes = Graph::new();
    for file in &files {
        let text = std::fs::read_to_string(file).unwrap();
        for triple in graph_from_turtle(&text).unwrap().iter() {
            shapes.insert(triple);
        }
    }
    shapes
}

/// The names and literals `shapes` speak of, in order: the terms of their triples and the
/// prefixed names of their queries.
fn vocabulary(shapes: &Graph) -> (Vec<NamedNode>, Vec<Term>) {
    use std::collections::{BTreeMap, BTreeSet, HashMap};
    let mut names = BTreeSet::new();
    let mut literals = BTreeMap::new();
    let mut queries = Vec::new();
    let mut prefixes: HashMap<Term, [Option<String>; 2]> = HashMap::new();
    for triple in shapes.iter().map(|triple| triple.into_owned()) {
        let local = triple.predicate.as_str().rsplit('#').next().unwrap();
        match &triple.object {
            Term::NamedNode(node) if !node.as_str().starts_with("http://www.w3.org/ns/shacl#") => {
                names.insert(node.as_str().to_string());
            }
            Term::Literal(value) => match local {
                "select" => queries.push(value.value().to_string()),
                "prefix" => {
                    prefixes.entry(triple.subject.into()).or_default()[0] =
                        Some(value.value().to_string());
                }
                "namespace" => {
                    prefixes.entry(triple.subject.into()).or_default()[1] =
                        Some(value.value().to_string());
                }
                "message" | "description" | "comment" => {}
                _ => {
                    literals.insert(triple.object.to_string(), triple.object.clone());
                }
            },
            _ => {}
        }
    }
    let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '-' | ':');
    for token in queries
        .iter()
        .flat_map(|query| query.split(|c| !is_name(c)))
    {
        let Some((prefix, local)) = token.split_once(':') else {
            continue;
        };
        for declared in prefixes.values() {
            if let [Some(name), Some(namespace)] = declared {
                if name == prefix && !local.is_empty() {
                    names.insert(format!("{namespace}{local}"));
                }
            }
        }
    }
    (
        names.into_iter().map(NamedNode::new_unchecked).collect(),
        literals.into_values().collect(),
    )
}

/// The `(class, property)` pairs of `shapes` whose nodes must have a value: taking the only value
/// away breaks the shape.
fn required_values(shapes: &Graph) -> Vec<(NamedNode, NamedNode)> {
    let sh = |local: &str| NamedNode::new(format!("http://www.w3.org/ns/shacl#{local}")).unwrap();
    let objects = |subject: &Term, predicate: &NamedNode| -> Vec<Term> {
        shapes
            .iter()
            .map(|triple| triple.into_owned())
            .filter(|triple| {
                Term::from(triple.subject.clone()) == *subject && triple.predicate == *predicate
            })
            .map(|triple| triple.object)
            .collect()
    };
    let target = sh("targetClass");
    let mut pairs = Vec::new();
    for triple in shapes.iter().map(|triple| triple.into_owned()) {
        let Term::NamedNode(class) = &triple.object else {
            continue;
        };
        if triple.predicate != target {
            continue;
        }
        for property in objects(&triple.subject.clone().into(), &sh("property")) {
            let required = objects(&property, &sh("minCount"))
                .iter()
                .any(|count| matches!(count, Term::Literal(count) if count.value() != "0"));
            for path in objects(&property, &sh("path")) {
                if let (true, Term::NamedNode(path)) = (required, path) {
                    pairs.push((class.clone(), path));
                }
            }
        }
    }
    pairs.sort_by_cached_key(|(class, path)| (class.to_string(), path.to_string()));
    pairs
}

/// `shapes` without the root shapes `failing` (`<iri>`).
fn without(shapes: &Graph, failing: &std::collections::BTreeSet<String>) -> Graph {
    let mut rest = shapes.clone();
    for shape in failing {
        let node = NamedNode::new(shape.trim_matches(['<', '>'])).unwrap();
        let off = NamedNode::new("http://www.w3.org/ns/shacl#deactivated").unwrap();
        let on = NamedNode::new("http://www.w3.org/2001/XMLSchema#boolean").unwrap();
        rest.insert(&Triple::new(
            node,
            off,
            Literal::new_typed_literal("true", on),
        ));
    }
    rest
}

/// MEDULLA-DURABLE-KERNEL-R064.2: nothing the full check refuses gets through for the shapes the
/// engine ships, among them the ones about owners, stewards, grants and secrets, over random
/// writes in their own words that add and remove. A shape that cannot be evaluated is left out
/// of the comparison, so every other one is still compared. A violation the scoped check reports
/// alone is one the full check finds before the write as well: two shapes share the property
/// shape, and the write is the first to put the node under one of them.
#[test]
fn a_scoped_check_of_the_shipped_shapes_introduces_what_the_full_check_introduces() {
    use std::collections::{BTreeSet, HashMap};
    let shapes = shipped_shapes();
    let policy = CompiledPolicy::compile(shapes.clone());
    assert!(policy.root_count() > 100, "{}", policy.root_count());
    let (names, literals) = vocabulary(&shapes);
    let required = required_values(&shapes);
    assert!(required.len() > 20, "{} required values", required.len());
    let rdf_type = NamedNode::new("http://www.w3.org/1999/02/22-rdf-syntax-ns#type").unwrap();
    let mut rests: HashMap<BTreeSet<String>, (Graph, CompiledPolicy)> = HashMap::new();
    let (mut violated, mut violated_by_removal) = (BTreeSet::new(), BTreeSet::new());
    let mut narrowed = 0;
    for seed in 1..=60_u64 {
        let mut random = Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut pick = |bound: usize| random.below(bound as u64) as usize;
        let mut base = Graph::new();
        let mut needed: Vec<Triple> = Vec::new();
        for step in 0..16 {
            // Every fourth write only removes, among others the values the write before it gave
            // to nodes that need them.
            let mut additions: Vec<Triple> = (0..if step % 4 == 3 { 0 } else { 12 })
                .map(|_| {
                    let node =
                        NamedNode::new_unchecked(format!("https://example.org/s#n{}", pick(5)));
                    let name = names[pick(names.len())].clone();
                    match pick(4) {
                        0 | 1 => Triple::new(node, rdf_type.clone(), name),
                        2 => Triple::new(node, name, literals[pick(literals.len())].clone()),
                        _ => {
                            let other = format!("https://example.org/s#n{}", pick(5));
                            Triple::new(node, name, NamedNode::new_unchecked(other))
                        }
                    }
                })
                .collect();
            if step % 4 == 2 {
                for n in 0..3 {
                    let node = NamedNode::new_unchecked(format!("https://example.org/s#r{n}"));
                    let (class, path) = required[pick(required.len())].clone();
                    let value = literals[pick(literals.len())].clone();
                    additions.push(Triple::new(node.clone(), rdf_type.clone(), class));
                    needed.push(Triple::new(node, path, value));
                }
                additions.extend(needed.iter().cloned());
            }
            let mut held: Vec<Triple> = base.iter().map(|triple| triple.into_owned()).collect();
            held.sort_by_cached_key(ToString::to_string);
            let removals: Vec<Triple> = (0..if held.is_empty() { 0 } else { 4 })
                .map(|_| held[pick(held.len())].clone())
                .chain(if step % 4 == 3 {
                    std::mem::take(&mut needed)
                } else {
                    Vec::new()
                })
                .filter(|triple| !additions.contains(triple))
                .collect();
            let scope = policy.scope(additions.iter().chain(&removals), |class| {
                holds(&base, class)
            });
            narrowed += usize::from(scope.root_count() < policy.root_count());
            let scoped = policy.introduced(&scope, &base, &additions, &removals, &[]);

            let mut after = base.clone();
            for triple in &removals {
                after.remove(triple);
            }
            for triple in &additions {
                after.insert(triple);
            }
            let failing: BTreeSet<String> = [&base, &after]
                .into_iter()
                .flat_map(|graph| policy.unevaluable(graph))
                .map(|(shape, _)| shape)
                .collect();
            let (rest, rest_policy) = rests.entry(failing).or_insert_with_key(|failing| {
                let rest = without(&shapes, failing);
                let compiled = CompiledPolicy::compile(rest.clone());
                (rest, compiled)
            });
            let full = check_write(rest, &base, &additions, &removals).unwrap();
            let rest_scope = rest_policy.scope(additions.iter().chain(&removals), |class| {
                holds(&base, class)
            });
            let compared = rest_policy
                .introduced(&rest_scope, &base, &additions, &removals, &[])
                .unwrap();
            let text = |violations: &[medulla_shacl::icv::IcvViolation]| {
                violations
                    .iter()
                    .map(|violation| format!("{violation:?}"))
                    .collect::<BTreeSet<_>>()
            };
            let (wanted, old) = (text(&full.introduced), text(&full.pre_existing));
            let at = format!("seed {seed} step {step}: +{additions:?} -{removals:?}");
            for found in std::iter::once(text(&compared)).chain(scoped.map(|all| text(&all))) {
                assert!(found.is_superset(&wanted), "missed at {at}");
            }
            assert!(
                text(&compared).difference(&wanted).all(|v| old.contains(v)),
                "invented at {at}"
            );
            let sources = full
                .introduced
                .iter()
                .map(|v| v.result.source_shape.clone());
            if additions.is_empty() {
                violated_by_removal.extend(sources);
            } else {
                violated.extend(sources);
            }
            base = after;
        }
    }
    assert!(
        narrowed > 500,
        "{narrowed} writes are checked by fewer shapes"
    );
    assert!(violated.len() > 50, "{} shapes by adding", violated.len());
    assert!(
        violated_by_removal.len() > 5,
        "{} shapes by removing",
        violated_by_removal.len()
    );
}
