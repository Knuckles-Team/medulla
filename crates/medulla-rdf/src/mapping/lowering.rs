use super::*;
use medulla_query_types::rdf_report::LoadReport;

/// Canonical lossless property-graph rows lowered from an RDF triple stream.
/// Every server surface consumes this representation so literal multiplicity,
/// typing edges, identifiers, and serialization cannot drift by transport.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoweredTripleGraph {
    pub nodes: Vec<(String, Vec<u8>)>,
    pub edges: Vec<(String, String, Vec<u8>)>,
    pub triples: usize,
    pub multivalue: usize,
    /// One entry per schema-defining triple OCCURRENCE that names a node id
    /// as subject or object (BUG A3, 2026-08-12) -- a duplicate id for every
    /// distinct axiom about it, mirroring exactly how many
    /// `GraphCore::mark_schema_ref` calls the equivalent incremental SPARQL
    /// UPDATE inserts (`medulla_rdf::update::insert_triple`) would make for the
    /// SAME triple set. The caller (`load_triples`) feeds each entry to
    /// `GraphCore::mark_schema_ref` once, in the SAME transaction as the node
    /// writes, so a bulk load and an equivalent sequence of incremental
    /// inserts leave the SAME live reverse-index refcount behind.
    pub schema_refs: Vec<String>,
}

/// Mutable accumulator threaded through [`lower_triples`]'s per-triple lowering: nodes'
/// property maps (keyed by canonical id), the edge list, values that collided into a
/// multivalue cell, and which node ids became TBox schema (A18).
#[derive(Default)]
struct LoweredAccum {
    node_props: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
    edges: Vec<(String, String, String)>,
    multivalue: Vec<(String, String, serde_json::Value)>,
    schema_refs: Vec<String>,
}

/// Whether a graph holds the relation `(subject, predicate, object)`, by canonical node ids.
type HoldsRelation<'a> = dyn Fn(&str, &str, &str) -> bool + 'a;

/// Lower one triple into `accum`: a literal object merges into (or multivalue-collides
/// with) the subject's property blob; a resource object becomes an edge, folding
/// `rdf:type` into the node-label property and flagging TBox schema refs (A18) exactly
/// as `crate::update::insert_resource_triple` does for the incremental path. Extracted
/// from [`lower_triples`]'s per-triple loop. A relation `holds` reports is one the graph
/// has already: it adds neither an edge nor a schema reference.
fn lower_one_triple(
    triple: &Triple,
    holds: &HoldsRelation<'_>,
    accum: &mut LoweredAccum,
) -> Result<(), String> {
    let subject = subject_id(&triple.subject);
    let predicate = triple.predicate.as_str().to_string();
    match &triple.object {
        Term::Literal(literal) => {
            let properties = accum.node_props.entry(subject.clone()).or_default();
            if properties.contains_key(&predicate) {
                accum
                    .multivalue
                    .push((subject, predicate, literal_to_cell(literal)));
            } else {
                properties.insert(predicate, literal_to_cell(literal));
            }
        }
        Term::Triple(_) => {}
        object => {
            let object_id = term_node_id(object)
                .ok_or_else(|| "RDF resource object has no canonical node id".to_string())?;
            accum.node_props.entry(subject.clone()).or_default();
            accum.node_props.entry(object_id.clone()).or_default();
            let held = holds(&subject, &predicate, &object_id);
            if predicate == RDF_TYPE {
                if let Term::NamedNode(node_type) = object {
                    accum
                        .node_props
                        .entry(subject.clone())
                        .or_default()
                        .entry("type".to_string())
                        .or_insert_with(|| {
                            serde_json::Value::String(node_type.as_str().to_string())
                        });
                    // A18: an explicit `rdf:type owl:Class`/`rdfs:Class`/...
                    // declaration makes the SUBJECT itself schema (TBox) --
                    // see the module-level A18 note above.
                    if !held && TBOX_TYPE_OBJECTS.contains(&node_type.as_str()) {
                        accum.schema_refs.push(subject.clone());
                    }
                }
            } else if !held && TBOX_SCHEMA_PREDICATES.contains(&predicate.as_str()) {
                // A18: a recognized RDFS/OWL schema predicate names an axiom
                // ABOUT both endpoints (a class/property reference on each
                // side), so both are schema -- see the module-level A18 note.
                accum.schema_refs.push(subject.clone());
                accum.schema_refs.push(object_id.clone());
            }
            if !held {
                accum.edges.push((subject, predicate, object_id));
            }
        }
    }
    Ok(())
}

/// Resolve every property key that collided across triples into a reserved multivalue
/// cell (`RDF_MULTI_VALUE_KEY`), appending each colliding value in triple order.
/// Extracted from [`lower_triples`]'s post-loop pass.
fn merge_multivalue_cells(accum: &mut LoweredAccum) -> Result<(), String> {
    for (subject, predicate, cell) in &accum.multivalue {
        let properties = accum.node_props.entry(subject.clone()).or_default();
        let extra = properties
            .entry(RDF_MULTI_VALUE_KEY.to_string())
            .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()));
        let extra_object = extra
            .as_object_mut()
            .ok_or_else(|| format!("reserved RDF multivalue cell on {subject} is not an object"))?;
        extra_object
            .entry(predicate.clone())
            .or_insert_with(|| serde_json::Value::Array(Vec::new()))
            .as_array_mut()
            .ok_or_else(|| format!("RDF multivalue predicate {predicate} is not an array"))?
            .push(cell.clone());
    }
    Ok(())
}

/// Encode every node's property map to its msgpack blob. Extracted from
/// [`lower_triples`]'s final encode pass.
fn encode_lowered_nodes(
    node_props: BTreeMap<String, serde_json::Map<String, serde_json::Value>>,
) -> Result<Vec<(String, Vec<u8>)>, String> {
    node_props
        .into_iter()
        .map(|(id, properties)| {
            let blob = rmp_serde::to_vec_named(&serde_json::Value::Object(properties))
                .map_err(|error| format!("encode RDF node {id}: {error}"))?;
            Ok((id, blob))
        })
        .collect()
}

/// Encode every edge's relationship property to its msgpack blob. Extracted from
/// [`lower_triples`]'s final encode pass.
fn encode_lowered_edges(
    edges: Vec<(String, String, String)>,
) -> Result<Vec<(String, String, Vec<u8>)>, String> {
    edges
        .into_iter()
        .map(|(source, predicate, target)| {
            let blob = rmp_serde::to_vec_named(&serde_json::json!({ "relationship": predicate }))
                .map_err(|error| format!("encode RDF edge: {error}"))?;
            Ok((source, target, blob))
        })
        .collect()
}

/// Lower RDF triples to deterministic graph rows without mutating a graph. A stream is a set:
/// a triple it repeats is lowered once.
pub fn lower_triples(
    triples: impl IntoIterator<Item = Triple>,
) -> Result<LoweredTripleGraph, String> {
    lower_new_triples(triples, &|_, _, _| false)
}

/// [`lower_triples`] without the relations `holds` reports.
fn lower_new_triples(
    triples: impl IntoIterator<Item = Triple>,
    holds: &HoldsRelation<'_>,
) -> Result<LoweredTripleGraph, String> {
    let mut accum = LoweredAccum::default();
    let mut count = 0usize;
    let mut seen: std::collections::HashSet<Triple> = std::collections::HashSet::new();

    for triple in triples {
        count += 1;
        if seen.contains(&triple) {
            continue;
        }
        lower_one_triple(&triple, holds, &mut accum)?;
        seen.insert(triple);
    }

    merge_multivalue_cells(&mut accum)?;

    let nodes = encode_lowered_nodes(accum.node_props)?;
    let edges = encode_lowered_edges(accum.edges)?;

    Ok(LoweredTripleGraph {
        nodes,
        edges,
        triples: count,
        multivalue: accum.multivalue.len(),
        schema_refs: accum.schema_refs,
    })
}

/// The graph methods that write `additions` to `core`, in the encoding [`load_triples`] uses
/// (MEDULLA-INGEST-WORKER-R921.4). A node an addition touches is written whole, with the held
/// properties of the node kept and the lowered ones laid over them, so a write never drops a
/// property the node already holds; an edge the graph already holds is not written again.
pub fn triples_to_methods(
    core: &GraphCore,
    additions: &[Triple],
) -> Result<Vec<medulla_protocol_types::protocol::Method>, String> {
    use medulla_protocol_types::protocol::Method;
    let touched: BTreeSet<String> = additions
        .iter()
        .flat_map(|triple| {
            [
                Some(subject_id(&triple.subject)),
                term_node_id(&triple.object),
            ]
        })
        .flatten()
        .collect();
    let focus: Vec<String> = touched.iter().cloned().collect();
    let mut seen: std::collections::HashSet<Triple> = std::collections::HashSet::new();
    let mut input: Vec<Triple> = Vec::new();
    for triple in super::serialization::export_focus_triples(core, &Focus::of_nodes(&focus))?
        .into_iter()
        .filter(|triple| touched.contains(&subject_id(&triple.subject)))
        .chain(additions.iter().cloned())
    {
        if seen.insert(triple.clone()) {
            input.push(triple);
        }
    }
    let lowered = lower_triples(input)?;
    let mut methods = Vec::new();
    for (id, blob) in lowered.nodes {
        if !touched.contains(&id) {
            continue;
        }
        let mut merged = match core
            .get_node_properties(&id)
            .and_then(|held| medulla_types::msgpack::decode_property_value(&held).ok())
        {
            Some(serde_json::Value::Object(held)) => held,
            _ => serde_json::Map::new(),
        };
        let serde_json::Value::Object(lowered_properties) =
            medulla_types::msgpack::decode_property_value(&blob)
                .map_err(|_| format!("decode lowered node {id}: malformed properties"))?
        else {
            return Err(format!("lowered node {id} is not an object"));
        };
        merged.extend(lowered_properties);
        methods.push(Method::AddNode {
            node_id: id,
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::Value::Object(merged))
                .map_err(|error| format!("encode node: {error}"))?,
        });
    }
    for (source, target, blob) in lowered.edges {
        let relationship = medulla_types::msgpack::decode_edge_relationship(&blob);
        let held = core
            .get_edge_properties(&source, &target)
            .iter()
            .any(|held| medulla_types::msgpack::decode_edge_relationship(held) == relationship);
        if !held {
            methods.push(Method::AddEdge {
                source_id: source,
                target_id: target,
                properties_msgpack: blob,
            });
        }
    }
    Ok(methods)
}

/// Register the `:NamedGraph` marker node-shape that links this RDF dataset to its
/// registry graph (CONCEPT:MEDULLA-KG.ontology.kg-native-rdf-sparql). Idempotent — re-loading the same graph leaves
/// one marker. `graph_name` is the registry key (the named-graph IRI/name).
pub fn register_named_graph(core: &GraphCore, graph_name: &str) {
    let id = format!("__named_graph__:{graph_name}");
    let blob = rmp_serde::to_vec_named(&serde_json::json!({
        "type": NAMED_GRAPH_MARKER,
        "graph_name": graph_name,
    }))
    .unwrap_or_default();
    core.add_node(id, blob);
}

/// Load an RDF triple stream into a `GraphCore` (one named graph), interning IRIs.
///
/// Multi-valued literal predicates are preserved losslessly in the authoritative
/// node blob: the FIRST literal lands at its ordinary predicate key and every
/// EXTRA literal lands under [`RDF_MULTI_VALUE_KEY`].
///
/// An RDF graph is a set (MEDULLA-FEDERATED-QUERY-R752.3): a relation the graph holds, or that
/// the stream repeats, is stored once.
pub fn load_triples(
    core: &GraphCore,
    iris: &mut IriStore,
    graph_name: &str,
    triples: impl IntoIterator<Item = Triple>,
) -> Result<LoadReport, String> {
    let lowered = lower_new_triples(triples, &|source, predicate, target| {
        core.holds_relationship(source, target, predicate)
    })?;
    for (id, _) in &lowered.nodes {
        iris.intern(id);
    }
    for (source, target, _) in &lowered.edges {
        iris.intern(source);
        iris.intern(target);
    }

    // Write the complete lossless rows in one GraphCore txn. The enclosing server
    // gateway stages this txn and durably publishes it once.
    let mut txn = core.txn();
    for (id, blob) in &lowered.nodes {
        txn.add_node(id.clone(), laid_over(core, id, blob)?);
    }
    for (source, target, blob) in &lowered.edges {
        txn.add_edge(source.clone(), target.clone(), blob.clone())?;
    }
    drop(txn);
    // BUG A3 (2026-08-12): mark every schema-defining triple occurrence this
    // bulk load contributed, so a bulk-loaded ontology is exactly as
    // TBox-exempt as the same triples inserted one at a time via SPARQL
    // UPDATE (`medulla_rdf::update::insert_triple`) would be -- see
    // `LoweredTripleGraph::schema_refs`'s doc.
    for id in &lowered.schema_refs {
        core.mark_schema_ref(id);
    }
    let _ = graph_name;

    Ok(LoadReport {
        triples: lowered.triples,
        multivalue: lowered.multivalue,
        removed: None,
    })
}

/// Add `cell` to the values `map` holds under `key`, the one join rule of an RDF write
/// (MEDULLA-FEDERATED-QUERY-R752.4): the first value stays at its key, every further value
/// joins [`RDF_MULTI_VALUE_KEY`], and a held value is not added again. Answers whether `map`
/// changed.
pub(crate) fn join_cell(
    map: &mut serde_json::Map<String, serde_json::Value>,
    key: &str,
    cell: serde_json::Value,
) -> bool {
    match map.get(key) {
        None => {
            map.insert(key.to_string(), cell);
            return true;
        }
        Some(held) if *held == cell => return false,
        Some(_) => {}
    }
    let values = map
        .entry(RDF_MULTI_VALUE_KEY.to_string())
        .or_insert_with(|| serde_json::Value::Object(serde_json::Map::new()))
        .as_object_mut()
        .and_then(|extras| {
            extras
                .entry(key.to_string())
                .or_insert_with(|| serde_json::Value::Array(Vec::new()))
                .as_array_mut()
        });
    match values {
        Some(values) if !values.contains(&cell) => {
            values.push(cell);
            true
        }
        _ => false,
    }
}

/// Join every value of one lowered node into the properties the node holds. The held node
/// type stays, as it does when one stream names two types.
fn join_lowered(
    held: &mut serde_json::Map<String, serde_json::Value>,
    lowered: serde_json::Map<String, serde_json::Value>,
) {
    let mut further = None;
    for (key, value) in lowered {
        if key == RDF_MULTI_VALUE_KEY {
            further = Some(value);
        } else if key == "type" {
            held.entry(key).or_insert(value);
        } else {
            join_cell(held, &key, value);
        }
    }
    let Some(serde_json::Value::Object(further)) = further else {
        return;
    };
    for (key, values) in further {
        if let serde_json::Value::Array(values) = values {
            for value in values {
                join_cell(held, &key, value);
            }
        }
    }
}

/// The blob one lowered node commits as: its values joined into the properties
/// the node already holds. `medulla_graph_core::graph::GraphTxn::add_node` writes a node WHOLE, so a batch
/// that only references a node it does not describe (an IRI object such as a
/// `prov:used` target, or a second batch over one subject) must not drop what
/// the first write held. An addition never removes a value (MEDULLA-FEDERATED-QUERY-R752.4):
/// only the stored row of the written node is read, and a node the store does not hold yet
/// commits the lowered blob unchanged.
fn laid_over(core: &GraphCore, id: &str, blob: &[u8]) -> Result<Vec<u8>, String> {
    let Some(held) = core.get_node_properties(id) else {
        return Ok(blob.to_vec());
    };
    let mut merged = match medulla_types::msgpack::decode_property_value(&held).ok() {
        Some(serde_json::Value::Object(held)) => held,
        _ => serde_json::Map::new(),
    };
    let serde_json::Value::Object(lowered_properties) =
        medulla_types::msgpack::decode_property_value(blob)
            .map_err(|_| format!("decode lowered node {id}: malformed properties"))?
    else {
        return Err(format!("lowered node {id} is not an object"));
    };
    join_lowered(&mut merged, lowered_properties);
    rmp_serde::to_vec_named(&serde_json::Value::Object(merged))
        .map_err(|error| format!("encode node {id}: {error}"))
}
