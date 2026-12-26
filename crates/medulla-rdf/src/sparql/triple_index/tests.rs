use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use serde_json::{json, Value};

use super::super::*;

fn blob(value: Value) -> Arc<Vec<u8>> {
    Arc::new(rmp_serde::to_vec_named(&value).unwrap())
}

/// A view with every shape a row can have: literals of one and of many values, a typed cell,
/// stated and entailed classes, an entailed link, parallel and repeated edges, an edge without a
/// relation and a row that does not decode.
fn view() -> GraphView {
    let mut view = GraphView::default();
    let nodes = [
        ("<urn:a>", json!({"urn:name": "a", "type": "tool"})),
        (
            "<urn:b>",
            json!({
                "urn:name": {"value": "b", "lang": "en"},
                "urn:size": [1, 2],
                RDF_MULTI_VALUE_KEY: {"urn:name": ["bee"]},
            }),
        ),
        (
            "plain",
            json!({
                "name": "a",
                "node_type": "world_model",
                "source_class_iri": "https://example.org/C",
                "inferred_types": ["https://example.org/D"],
                "inferred_links": [{"predicate": "urn:next", "object": "<urn:a>"}],
            }),
        ),
        ("_:c", json!({})),
    ];
    for (id, node) in nodes {
        view.node_properties.insert(id.to_string(), blob(node));
    }
    view.node_properties
        .insert("<urn:broken>".into(), Arc::new(vec![0xc1]));
    let edges = [
        (
            "<urn:a>",
            "<urn:b>",
            vec!["urn:next", "urn:next", "urn:knows"],
        ),
        ("<urn:b>", "_:c", vec!["urn:next"]),
        ("_:c", "<urn:a>", vec!["urn:next"]),
        ("plain", "<urn:a>", vec!["next"]),
    ];
    for (from, to, relations) in edges {
        let mut blobs: Vec<_> = relations
            .into_iter()
            .map(|relation| blob(json!({"relationship": relation})))
            .collect();
        blobs.push(blob(json!({"weight": 1})));
        view.edge_properties
            .insert((from.to_string(), to.to_string()), blobs);
    }
    view
}

/// The solutions of `tp` over every triple of the view, with nothing left out beforehand.
fn full_scan(ctx: &Ctx, tp: &TriplePattern) -> Vec<Solution> {
    let mut out = Vec::new();
    let mut resources = |subject: &str, predicate: &str, object: &str| {
        let mut sol = Solution::new();
        if bind_subject(&tp.subject, subject, &mut sol)
            && bind_predicate_iri(&tp.predicate, predicate, &mut sol)
            && bind_object_node(&tp.object, object, &mut sol)
        {
            out.push(sol);
        }
    };
    for ((s, o), blobs) in &ctx.active.whole().unwrap().edge_properties {
        for blob in blobs {
            let edge = medulla_types::msgpack::decode_property_value(blob).unwrap();
            if let Some(relation) = edge.get("relationship").and_then(Value::as_str) {
                resources(
                    &ctx.proj.node_iri(s),
                    &ctx.proj.pred_iri(relation),
                    &ctx.proj.node_iri(o),
                );
            }
        }
    }
    let rows: Vec<(String, Value)> = ctx
        .active
        .whole()
        .unwrap()
        .node_properties
        .iter()
        .filter_map(|(id, blob)| {
            let row = medulla_types::msgpack::decode_property_value(blob).ok()?;
            Some((id.clone(), row))
        })
        .collect();
    for (id, row) in &rows {
        let row = row.as_object().unwrap();
        for class in ctx.proj.node_type_objects(id, row) {
            resources(&ctx.proj.node_iri(id), RDF_TYPE_IRI, &class);
        }
        for (predicate, object) in ctx.proj.node_entailed_links(row) {
            resources(&ctx.proj.node_iri(id), &predicate, &object);
        }
    }
    for (id, row) in &rows {
        for (key, cell) in literal_cells(row.as_object().unwrap()) {
            let Some(literal) = Binding::from_cell(cell) else {
                continue;
            };
            let mut sol = Solution::new();
            if bind_subject(&tp.subject, &ctx.proj.node_iri(id), &mut sol)
                && bind_predicate_iri(&tp.predicate, &ctx.proj.pred_iri(key), &mut sol)
                && bind_object_literal(&tp.object, &literal, &mut sol)
            {
                out.push(sol);
            }
        }
    }
    out
}

fn sorted(solutions: Vec<Solution>) -> Vec<String> {
    let mut rows: Vec<String> = solutions
        .into_iter()
        .map(|solution| {
            let mut cells: Vec<_> = solution.into_iter().collect();
            cells.sort_by(|left, right| left.0.cmp(&right.0));
            format!("{cells:?}")
        })
        .collect();
    rows.sort();
    rows
}

// spec: MEDULLA-FEDERATED-QUERY-R768.2
#[test]
fn the_index_gives_the_solutions_of_the_full_scan() {
    let view = view();
    let ds = Dataset::new(&view, Vec::new()).as_stored();
    let refusal = std::sync::OnceLock::new();
    let (budget, existing) = (ReadBudget::of(READ_MAX_BYTES), Existing::default());
    let env = QueryEnv::unbased();
    let node = |iri: &str| oxrdf::NamedNode::new(iri).unwrap();
    let variable = |name: &str| TermPattern::Variable(Variable::new(name).unwrap());
    let subjects = [
        variable("s"),
        TermPattern::NamedNode(node("urn:a")),
        TermPattern::NamedNode(node("https://example.org/plain")),
    ];
    let predicates = [
        NamedNodePattern::Variable(Variable::new("p").unwrap()),
        NamedNodePattern::NamedNode(node("urn:next")),
        NamedNodePattern::NamedNode(node("urn:name")),
        NamedNodePattern::NamedNode(node("urn:size")),
        NamedNodePattern::NamedNode(node("https://example.org/next")),
        NamedNodePattern::NamedNode(node(RDF_TYPE_IRI)),
        NamedNodePattern::NamedNode(node("urn:nowhere")),
    ];
    let objects = [
        variable("o"),
        // One variable twice: only equal ends may match, as in the full scan.
        variable("s"),
        TermPattern::NamedNode(node("urn:a")),
        TermPattern::NamedNode(node("https://example.org/D")),
        TermPattern::Literal(oxrdf::Literal::new_simple_literal("a")),
    ];
    let mut found = 0;
    for proj in [
        Projection::raw(),
        Projection::from_wire("https://example.org/", "camel"),
    ] {
        let ctx = Ctx {
            ds: &ds,
            active: ds.default,
            core_tree: ds.core_tree,
            proj: &proj,
            service: None,
            env: &env,
            refusal: &refusal,
            budget: &budget,
            existing: &existing,
        };
        for subject in &subjects {
            for predicate in &predicates {
                for object in &objects {
                    let tp = TriplePattern {
                        subject: subject.clone(),
                        predicate: predicate.clone(),
                        object: object.clone(),
                    };
                    let expected = sorted(full_scan(&ctx, &tp));
                    found += expected.len();
                    assert_eq!(sorted(flow_tests::matches(&ctx, &tp)), expected, "{tp}");
                }
            }
        }
    }
    assert!(found > 60, "the patterns match something: {found}");
}

/// Rows enough for several parts, decoded side by side: every row stands once, under its own
/// name, also an end that has no row.
// spec: MEDULLA-TYPED-PACKS-R106.34
#[test]
fn an_index_made_in_parts_names_every_row_once() {
    const ROWS: usize = 5_000;
    let id = |n: usize| format!("<urn:n{}>", n % ROWS);
    let mut view = GraphView::default();
    let mut expected = std::collections::BTreeSet::new();
    for n in 0..ROWS {
        let link = json!([{"predicate": "urn:next", "object": id(n + 2)}]);
        let row = json!({"urn:name": n, "type": "tool", "inferred_links": link});
        view.node_properties.insert(id(n), blob(row));
        let edge = vec![blob(json!({"relationship": "urn:knows"}))];
        let gone = format!("<urn:gone{}>", n % 7);
        view.edge_properties
            .insert((id(n), id(n + 1)), edge.clone());
        view.edge_properties.insert((gone.clone(), id(n)), edge);
        expected.insert(("literal", id(n), "urn:name".to_string()));
        expected.insert(("type", id(n), "tool".to_string()));
        expected.insert(("link", id(n), id(n + 2)));
        expected.insert(("edge", id(n), id(n + 1)));
        expected.insert(("edge", gone, id(n)));
    }

    let index = triple_index::TripleIndex::of(&view);
    let name = |number: u32| index.id(number).to_string();
    let mut found = Vec::new();
    for (key, nodes) in index.literals() {
        found.extend(nodes.iter().map(|n| ("literal", name(*n), key.to_string())));
    }
    for (class, nodes) in index.types() {
        found.extend(nodes.iter().map(|n| ("type", name(*n), class.to_string())));
    }
    for (_, links) in index.links() {
        found.extend(links.iter().map(|(n, to)| ("link", name(*n), to.clone())));
    }
    for (_, edges) in index.edges() {
        let ends = |edge: &triple_index::Edge| ("edge", name(edge.subject), name(edge.object));
        found.extend(edges.iter().map(ends));
    }
    assert_eq!(found.len(), expected.len());
    assert!(found.into_iter().collect::<std::collections::BTreeSet<_>>() == expected);
}
