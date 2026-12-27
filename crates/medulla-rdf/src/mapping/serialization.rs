use super::*;
use medulla_graph_core::graph::GraphRows;

/// Serialize the `GraphCore` back OUT to RDF triples — the inverse mapping. Edges →
/// object triples; node literal-cell properties → literal triples; the folded
/// `type` property is emitted as the `rdf:type` edge (so it round-trips once).
/// Multi-valued literals come from the same node image. The `:NamedGraph` marker
/// node is skipped because it is engine bookkeeping.
pub fn export_triples(core: &GraphCore, graph_name: &str) -> Result<Vec<Triple>, String> {
    let mut out: Vec<Triple> = Vec::new();
    let mut graph_registered = false;

    export_edge_triples(core, &mut out)?;

    for (id, props) in core.get_nodes() {
        if export_node_triples(&id, &props, &mut out)? {
            graph_registered = true;
        }
    }

    let _ = (graph_name, graph_registered);

    // The enumeration order above follows the core's hash maps, whose iteration
    // order is random per graph instance: the same triples exported from two
    // fresh graphs would come out in different orders, so a digest of the export
    // differed per graph and per run. The export is canonicalized by the terms'
    // own text — an injective key, so distinct triples never tie — making the
    // byte stream stable across graphs, runs and restarts (MEDULLA-UNIFIED-
    // DATA-PLANE-R026.2.2). The sort is decorate-then-sort so the comparator
    // never allocates.
    let mut keyed: Vec<((String, String, String), Triple)> = out
        .into_iter()
        .map(|triple| {
            (
                (
                    triple.subject.to_string(),
                    triple.predicate.to_string(),
                    triple.object.to_string(),
                ),
                triple,
            )
        })
        .collect();
    keyed.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(keyed.into_iter().map(|(_, triple)| triple).collect())
}

/// The nodes a bounded read covers (each an RDF node id, `<iri>`), and how each is read.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Focus {
    /// Nodes read with every edge that touches them.
    open: BTreeSet<String>,
    /// Nodes reached through an `rdf:type` edge, read with their outgoing edges alone: the edges
    /// entering a class are its instances, which a neighbourhood never holds.
    forward_only: BTreeSet<String>,
}

impl Focus {
    /// Exactly `ids`, each read with every edge that touches it.
    pub fn of_nodes(ids: &[String]) -> Self {
        Self {
            open: ids.iter().cloned().collect(),
            forward_only: BTreeSet::new(),
        }
    }

    /// Every node id of the focus, in order.
    pub fn into_ids(self) -> Vec<String> {
        let mut ids = self.open;
        ids.extend(self.forward_only);
        ids.into_iter().collect()
    }

    /// Add `id`; whether the walk must go on from it. A node reached forward-only and then
    /// openly is walked again.
    fn reach(&mut self, id: &str, forward_only: bool) -> bool {
        if self.open.contains(id) {
            return false;
        }
        if forward_only {
            return self.forward_only.insert(id.to_string());
        }
        self.forward_only.remove(id);
        self.open.insert(id.to_string())
    }
}

/// `seeds` (each an RDF node id, `<iri>`) and every node within `radius` hops of them, following
/// edges in either direction: the nodes whose triples a write with that reach must read
/// (MEDULLA-TYPED-PACKS-R051.2). Its cost follows the neighbourhood, never the graph: a walk that
/// followed an `rdf:type` edge to a class goes on along outgoing edges only, so it never reads
/// the other instances of the class. A policy that walks back from a class has no bounded radius.
pub fn expand_focus(core: &dyn GraphRows, seeds: &[String], radius: usize) -> Focus {
    expand_write_focus(core, seeds, &[], radius)
}

/// [`expand_focus`] for a write that also names `classes` as the object of an `rdf:type` triple
/// and nothing else: they are read as a class the walk reached.
pub fn expand_write_focus(
    core: &dyn GraphRows,
    seeds: &[String],
    classes: &[String],
    radius: usize,
) -> Focus {
    let mut focus = Focus::of_nodes(seeds);
    let mut frontier: Vec<(String, bool)> = seeds.iter().map(|id| (id.clone(), false)).collect();
    for class in classes {
        if focus.reach(class, true) {
            frontier.push((class.clone(), true));
        }
    }
    for _ in 0..radius {
        let mut next = Vec::new();
        for (id, forward_only) in &frontier {
            for other in core.successors(id) {
                let crossed = *forward_only || only_types(core, id, &other);
                if focus.reach(&other, crossed) {
                    next.push((other, crossed));
                }
            }
            if *forward_only {
                continue;
            }
            for other in core.predecessors(id) {
                if focus.reach(&other, false) {
                    next.push((other, false));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    focus
}

/// The triples of a change one shape reads, by node, and how the shape goes on from them.
pub struct FocusWalk<'a> {
    /// The subjects of the triples.
    pub subjects: &'a BTreeSet<String>,
    /// The objects of the triples, without the classes of `rdf:type`.
    pub objects: &'a BTreeSet<String>,
    /// Those classes.
    pub classes: &'a BTreeSet<String>,
    /// How far the shape reaches.
    pub radius: usize,
    /// Whether it reads along outgoing edges alone.
    pub forward: bool,
    /// The predicates it can take a step over.
    pub follows: &'a dyn Fn(&str) -> bool,
}

/// Add to `focus` what decides one shape after a change (MEDULLA-TYPED-PACKS-R051.6).
///
/// A shape that reads forward changes its verdict only on nodes that lead to a subject of the
/// change, and reads what those lead to: each node is read with its outgoing edges, so a node
/// many others point to, such as the library of an entry, does not bring the others in. Another
/// shape is followed in both directions, as [`expand_write_focus`] does.
pub fn expand_shape_focus(core: &dyn GraphRows, focus: &mut Focus, walk: &FocusWalk<'_>) {
    let mut own = Focus::default();
    let follows = |source: &str, target: &str| {
        core.edge_properties(source, target).iter().any(|blob| {
            medulla_types::msgpack::decode_edge_relationship(blob)
                .is_some_and(|relationship| (walk.follows)(&relationship))
        })
    };
    let leads_to = |id: &str| {
        let mut others = core.predecessors(id);
        others.retain(|other| follows(other, id));
        others
    };
    let mut frontier: Vec<(String, bool)> = Vec::new();
    if walk.forward {
        let mut nodes: Vec<String> = walk.subjects.iter().cloned().collect();
        let mut seen = walk.subjects.clone();
        for _ in 0..walk.radius {
            nodes = nodes
                .iter()
                .flat_map(|id| leads_to(id))
                .filter(|other| seen.insert(other.clone()))
                .collect();
            if nodes.is_empty() {
                break;
            }
        }
        seen.extend(walk.objects.iter().cloned());
        frontier.extend(seen.into_iter().map(|id| (id, true)));
    } else {
        let ends = walk.subjects.union(walk.objects);
        frontier.extend(ends.map(|id| (id.clone(), false)));
    }
    frontier.extend(walk.classes.iter().map(|id| (id.clone(), true)));
    frontier.retain(|(id, forward_only)| own.reach(id, *forward_only));
    for _ in 0..walk.radius {
        let mut next = Vec::new();
        for (id, forward_only) in &frontier {
            for other in core.successors(id) {
                let crossed = *forward_only || only_types(core, id, &other);
                if follows(id, &other) && own.reach(&other, crossed) {
                    next.push((other, crossed));
                }
            }
            if *forward_only {
                continue;
            }
            for other in leads_to(id) {
                if own.reach(&other, false) {
                    next.push((other, false));
                }
            }
        }
        if next.is_empty() {
            break;
        }
        frontier = next;
    }
    for (ids, forward_only) in [(own.open, false), (own.forward_only, true)] {
        for id in ids {
            focus.reach(&id, forward_only);
        }
    }
}

/// Whether every edge from `source` to `target` is an `rdf:type` edge.
fn only_types(core: &dyn GraphRows, source: &str, target: &str) -> bool {
    let edges = core.edge_properties(source, target);
    !edges.is_empty()
        && edges.iter().all(|blob| {
            medulla_types::msgpack::decode_edge_relationship(blob).as_deref() == Some(RDF_TYPE)
        })
}

/// The triples that touch `focus`: the literal and type triples of each focus node, every edge
/// leaving it and, unless the node is read forward only, every edge entering it. This is
/// [`export_triples`] restricted to the neighbourhood a write reads, so its cost follows the
/// batch, not the graph (MEDULLA-INGEST-WORKER-R921.3).
pub fn export_focus_triples(core: &dyn GraphRows, focus: &Focus) -> Result<Vec<Triple>, String> {
    let mut out: Vec<Triple> = Vec::new();
    let mut seen_edges: BTreeSet<(String, String)> = BTreeSet::new();
    let open = focus.open.iter().map(|id| (id, false));
    let forward_only = focus.forward_only.iter().map(|id| (id, true));
    for (id, forward_only) in open.chain(forward_only) {
        if let Some(props) = core.node_properties(id) {
            export_node_triples(id, &props, &mut out)?;
        }
        let outgoing = core.successors(id);
        let incoming = if forward_only {
            Vec::new()
        } else {
            core.predecessors(id)
        };
        let pairs = outgoing
            .into_iter()
            .map(|other| (id.clone(), other))
            .chain(incoming.into_iter().map(|other| (other, id.clone())));
        for (source, target) in pairs {
            if !seen_edges.insert((source.clone(), target.clone())) {
                continue;
            }
            for blob in core.edge_properties(&source, &target) {
                let Some(relationship) = medulla_types::msgpack::decode_edge_relationship(&blob)
                else {
                    continue;
                };
                if is_rdf_term(&source) && is_rdf_term(&target) {
                    out.push(make_triple(&source, &relationship, &target)?);
                }
            }
        }
    }
    Ok(out)
}

/// Project an off-lock [`medulla_graph_core::graph::GraphView`] snapshot to RDF triples — the
/// snapshot twin of [`export_triples`] over the same node/edge encodings (EH-196: the
/// data graph a query-time shape validation reads). Only resources are projected: a node
/// or edge endpoint whose id is not an RDF term (`<iri>` / `_:b`) is a plain property-
/// graph element with no RDF identity, so it contributes no triple rather than failing
/// the whole projection.
pub fn export_view_triples(
    view: &medulla_graph_core::graph::GraphView,
) -> Result<Vec<Triple>, String> {
    let mut out: Vec<Triple> = Vec::new();
    for ((s, o), blobs) in &view.edge_properties {
        if !is_rdf_term(s) || !is_rdf_term(o) {
            continue;
        }
        for blob in blobs {
            let relationship = medulla_types::msgpack::decode_edge_relationship(blob)
                .ok_or("edge missing relationship")?;
            out.push(make_triple(s, &relationship, o)?);
        }
    }
    for (id, props) in &view.node_properties {
        if is_rdf_term(id) {
            export_node_triples(id, props, &mut out)?;
        }
    }
    Ok(out)
}

/// Whether a graph node id is an RDF resource term (`<iri>` or `_:bnode`).
pub fn is_rdf_term(id: &str) -> bool {
    (id.starts_with('<') && id.ends_with('>')) || id.starts_with("_:")
}

/// Object triples from edges. Half of [`export_triples`]'s two sources. An edge endpoint whose
/// id is not an RDF term is a plain property-graph element with no RDF identity, so it
/// contributes no triple rather than failing the whole export (the [`export_view_triples`] rule).
fn export_edge_triples(core: &GraphCore, out: &mut Vec<Triple>) -> Result<(), String> {
    for (s, o, props) in core.get_edges() {
        if !is_rdf_term(&s) || !is_rdf_term(&o) {
            continue;
        }
        let relationship = medulla_types::msgpack::decode_edge_relationship(&props)
            .ok_or("edge missing relationship")?;
        out.push(make_triple(&s, &relationship, &o)?);
    }
    Ok(())
}

/// Literal triples + folded rdf:type from one node's property blob. Returns whether
/// this node was engine bookkeeping (a `__named_graph__:` marker) rather than RDF. A node
/// whose id is not an RDF term has no RDF identity and contributes no triple (the
/// [`export_view_triples`] rule). The other half of [`export_triples`]'s two sources.
fn export_node_triples(id: &str, props: &[u8], out: &mut Vec<Triple>) -> Result<bool, String> {
    if !is_rdf_term(id) {
        return Ok(false);
    }
    if id.starts_with("__named_graph__:") || id.starts_with("__icv_violation__:") {
        return Ok(true); // engine bookkeeping, not RDF.
    }
    let v = medulla_types::msgpack::decode_property_value(props).unwrap_or(serde_json::json!({}));
    let Some(obj) = v.as_object() else {
        return Ok(false);
    };
    // Skip the marker node by its type, too (defensive).
    if obj.get("type").and_then(|t| t.as_str()) == Some(NAMED_GRAPH_MARKER) {
        return Ok(true);
    }
    for (k, cell) in obj {
        export_node_cell(id, k, cell, out)?;
    }
    Ok(false)
}

/// Whether a node property key is a write-time stamp: the tenant placement key, in a `security`
/// build the RLS owner and access keys (MEDULLA-IDENTITY-R727.1, R760.9), and the engine-assigned transaction time
/// (MEDULLA-DURABLE-KERNEL-R078.1). A stamp is engine
/// bookkeeping of the row, never an RDF statement: neither the export nor a query shows it.
pub fn is_identity_stamp_key(key: &str) -> bool {
    let stamp = key == medulla_types::tenant_identity::NODE_TENANT_PROPERTY || key == "tx_from";
    #[cfg(feature = "security")]
    let stamp = stamp
        || key == medulla_graph_core::rls::RLS_OWNER_KEY
        || key == medulla_graph_core::rls::RLS_OWNER_ID_KEY
        || key == medulla_graph_core::rls::RLS_SHARED_SCOPE_KEY
        || key == medulla_graph_core::rls::RLS_GRANTS_KEY
        || key == medulla_graph_core::rls::RLS_GRANT_RIGHTS_KEY
        || key == medulla_graph_core::rls::RLS_VISIBILITY_KEY
        || medulla_graph_core::rls::AUTHOR_KEYS.contains(&key)
        || key == medulla_graph_core::rls::KEPT_FOR_KEY;
    stamp
}

/// One property cell of a node's blob → 0+ triples: the reserved multivalue cell
/// expands to one triple per collided value; `type` (emitted as an explicit rdf:type
/// edge already), `graph_name` (marker bookkeeping) and the identity stamps are skipped;
/// anything else is a plain literal cell. Extracted from [`export_node_triples`]'s per-key loop.
fn export_node_cell(
    id: &str,
    k: &str,
    cell: &serde_json::Value,
    out: &mut Vec<Triple>,
) -> Result<(), String> {
    if k == RDF_MULTI_VALUE_KEY {
        return export_multivalue_cell(id, cell, out);
    }
    if k == "type" || k == "graph_name" || is_identity_stamp_key(k) {
        return Ok(());
    }
    if let Some(lit) = cell_to_literal(cell) {
        let subj = parse_subject(id)?;
        let pred = NamedNode::new(k).map_err(|e| format!("bad pred iri {k}: {e}"))?;
        out.push(Triple::new(subj, pred, lit));
    }
    Ok(())
}

/// The reserved multivalue cell → one triple per `(predicate, value)` that collided
/// during lowering. Extracted from [`export_node_cell`].
fn export_multivalue_cell(
    id: &str,
    cell: &serde_json::Value,
    out: &mut Vec<Triple>,
) -> Result<(), String> {
    let Some(by_predicate) = cell.as_object() else {
        return Ok(());
    };
    for (predicate, values) in by_predicate {
        let pred =
            NamedNode::new(predicate).map_err(|e| format!("bad pred iri {predicate}: {e}"))?;
        for value in values.as_array().into_iter().flatten() {
            if let Some(lit) = cell_to_literal(value) {
                let subj = parse_subject(id)?;
                out.push(Triple::new(subj, pred.clone(), lit));
            }
        }
    }
    Ok(())
}

fn parse_subject(id: &str) -> Result<NamedOrBlankNode, String> {
    if let Some(iri) = id.strip_prefix('<').and_then(|s| s.strip_suffix('>')) {
        Ok(NamedOrBlankNode::NamedNode(
            NamedNode::new(iri).map_err(|e| format!("bad iri {iri}: {e}"))?,
        ))
    } else if let Some(b) = id.strip_prefix("_:") {
        Ok(NamedOrBlankNode::BlankNode(
            BlankNode::new(b).map_err(|e| format!("bad bnode {b}: {e}"))?,
        ))
    } else {
        Err(format!("node id is not a term: {id}"))
    }
}

fn make_triple(s: &str, p: &str, o: &str) -> Result<Triple, String> {
    let subj = parse_subject(s)?;
    let pred = NamedNode::new(p).map_err(|e| format!("bad pred {p}: {e}"))?;
    let obj: Term = if let Some(iri) = o.strip_prefix('<').and_then(|x| x.strip_suffix('>')) {
        Term::NamedNode(NamedNode::new(iri).map_err(|e| format!("bad obj iri {iri}: {e}"))?)
    } else if let Some(b) = o.strip_prefix("_:") {
        Term::BlankNode(BlankNode::new(b).map_err(|e| format!("bad obj bnode {b}: {e}"))?)
    } else {
        return Err(format!("object node id is not a term: {o}"));
    };
    Ok(Triple::new(subj, pred, obj))
}

/// Serialize triples to an N-Triples string (the canonical, order-independent form).
pub fn to_ntriples(triples: &[Triple]) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut ser = NTriplesSerializer::new().for_writer(&mut buf);
    for t in triples {
        ser.serialize_triple(t.as_ref())
            .map_err(|e| format!("nt serialize: {e}"))?;
    }
    ser.finish();
    String::from_utf8(buf).map_err(|e| format!("nt utf8: {e}"))
}

/// Serialize triples to a Turtle string (CONCEPT:MEDULLA-KG.ontology.content-negotiation-serializers — the `text/turtle` content-
/// negotiation form for CONSTRUCT/DESCRIBE). Mirrors [`to_ntriples`] but uses the oxttl
/// `TurtleSerializer`, which abbreviates predicate/object lists into compact Turtle.
pub fn to_turtle(triples: &[Triple]) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut ser = TurtleSerializer::new().for_writer(&mut buf);
    for t in triples {
        ser.serialize_triple(t.as_ref())
            .map_err(|e| format!("ttl serialize: {e}"))?;
    }
    ser.finish().map_err(|e| format!("ttl finish: {e}"))?;
    String::from_utf8(buf).map_err(|e| format!("ttl utf8: {e}"))
}

// ── MEDULLA-131: the RDF serialization matrix ────────────────────────────────────────
//
// Coverage beyond N-Triples/Turtle. The QUAD formats (N-Quads/TriG) place every triple
// in `graph` (a named-graph IRI) or the default graph; they ride the oxttl quad
// serializers already in the `rdf` feature (pure Rust, in pi — not a heavy dep). RDF/XML
// and JSON-LD 1.1 add pure-Rust quick-xml/oxjsonld codecs behind their own
// features (`rdf-xml`/`json-ld`), kept OUT of pi. These are the graph-result forms wired
// into the `/sparql` content-negotiation seam (CONCEPT:MEDULLA-KG.ontology.content-negotiation-serializers) for CONSTRUCT/DESCRIBE.

/// Lift a triple into a quad in the named `graph` (or the default graph when `None`).
fn triple_to_quad(t: &Triple, graph: Option<&str>) -> Result<Quad, String> {
    let g = match graph {
        Some(name) => GraphName::NamedNode(
            NamedNode::new(name).map_err(|e| format!("bad graph iri {name}: {e}"))?,
        ),
        None => GraphName::DefaultGraph,
    };
    Ok(Quad::new(
        t.subject.clone(),
        t.predicate.clone(),
        t.object.clone(),
        g,
    ))
}

/// Serialize triples to N-Quads, each placed in `graph` (or the default graph).
pub fn to_nquads(triples: &[Triple], graph: Option<&str>) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut ser = NQuadsSerializer::new().for_writer(&mut buf);
    for t in triples {
        ser.serialize_quad(triple_to_quad(t, graph)?.as_ref())
            .map_err(|e| format!("nq serialize: {e}"))?;
    }
    ser.finish();
    String::from_utf8(buf).map_err(|e| format!("nq utf8: {e}"))
}

/// Serialize triples to TriG (Turtle-with-named-graphs), placing each in `graph`.
pub fn to_trig(triples: &[Triple], graph: Option<&str>) -> Result<String, String> {
    let mut buf = Vec::new();
    let mut ser = TriGSerializer::new().for_writer(&mut buf);
    for t in triples {
        ser.serialize_quad(triple_to_quad(t, graph)?.as_ref())
            .map_err(|e| format!("trig serialize: {e}"))?;
    }
    ser.finish().map_err(|e| format!("trig finish: {e}"))?;
    String::from_utf8(buf).map_err(|e| format!("trig utf8: {e}"))
}

/// Serialize triples to RDF/XML (CONCEPT:MEDULLA-KG.ontology.feature, feature `rdf-xml`).
#[cfg(feature = "rdf-xml")]
pub fn to_rdfxml(triples: &[Triple]) -> Result<String, String> {
    crate::rdfxml::serialize(triples)
}

/// Serialize triples to JSON-LD 1.1 (CONCEPT:MEDULLA-KG.ontology.feature, feature `json-ld`). Expansion form;
/// context compaction/framing are a documented follow-up.
#[cfg(feature = "json-ld")]
pub fn to_jsonld(triples: &[Triple], graph: Option<&str>) -> Result<String, String> {
    use oxjsonld::JsonLdSerializer;
    let mut buf = Vec::new();
    let mut ser = JsonLdSerializer::new().for_writer(&mut buf);
    for t in triples {
        ser.serialize_quad(triple_to_quad(t, graph)?.as_ref())
            .map_err(|e| format!("jsonld serialize: {e}"))?;
    }
    ser.finish().map_err(|e| format!("jsonld finish: {e}"))?;
    String::from_utf8(buf).map_err(|e| format!("jsonld utf8: {e}"))
}

/// Project property-graph keys under a caller-supplied RDF namespace for validation.
/// RDF terms retain their identity; conflicting projected identities are refused.
#[cfg(feature = "sparql")]
pub fn export_view_projected(
    view: &medulla_graph_core::graph::GraphView,
    projection: &crate::sparql::Projection,
) -> Result<Vec<Triple>, String> {
    use std::collections::HashMap;
    if projection.base_iri.is_none() {
        return export_view_triples(view);
    }
    let mut identities = HashMap::new();
    for id in view.node_properties.keys() {
        let projected = projection.node_iri(id);
        if identities.insert(projected, id).is_some() {
            return Err("RDF projection has colliding node identities".into());
        }
    }
    let mut out = Vec::new();
    for ((s, o), blobs) in &view.edge_properties {
        let subject = projection.node_iri(s);
        let object = projection.node_iri(o);
        for blob in blobs {
            let relationship = medulla_types::msgpack::decode_edge_relationship(blob)
                .ok_or("edge missing relationship")?;
            out.push(make_triple(
                &subject,
                &projection.pred_iri(&relationship),
                &object,
            )?);
        }
    }
    for (id, props) in &view.node_properties {
        if id.starts_with("__named_graph__:") {
            continue;
        }
        let subject = projection.node_iri(id);
        let value = medulla_types::msgpack::decode_property_value(props).unwrap_or_default();
        let Some(fields) = value.as_object() else {
            continue;
        };
        if let Some(class) = fields.get("type").and_then(serde_json::Value::as_str) {
            if !is_rdf_term(id) {
                let class = projection
                    .node_type_iri(id, class)
                    .ok_or("missing projection")?;
                out.push(make_triple(
                    &subject,
                    "http://www.w3.org/1999/02/22-rdf-syntax-ns#type",
                    &class,
                )?);
            }
        }
        let datatypes = fields
            .get("source_datatypes")
            .map(|value| value.as_object().ok_or("invalid source datatype metadata"))
            .transpose()?;
        for (key, cell) in fields {
            if key == "type" || key == "graph_name" || key == "source_datatypes" {
                continue;
            }
            if key == RDF_MULTI_VALUE_KEY {
                export_multivalue_cell(&subject, cell, &mut out)?;
            } else if let Some(literal) =
                projected_literal(cell, datatypes.and_then(|values| values.get(key)))?
            {
                let predicate = NamedNode::new(projection.pred_iri(key))
                    .map_err(|e| format!("bad projected predicate: {e}"))?;
                out.push(Triple::new(parse_subject(&subject)?, predicate, literal));
            }
        }
    }
    Ok(out)
}

/// Native JSON scalars have RDF literal types; typed RDF cells retain their datatype.
#[cfg(feature = "sparql")]
fn projected_literal(
    cell: &serde_json::Value,
    datatype: Option<&serde_json::Value>,
) -> Result<Option<Literal>, String> {
    if let Some(datatype) = datatype {
        let datatype = datatype
            .as_str()
            .filter(|value| medulla_catalog_types::connector_pack::source_datatype_supported(value))
            .ok_or("invalid source datatype")?;
        let lexical = match cell {
            serde_json::Value::String(value) => value.clone(),
            serde_json::Value::Bool(value) => value.to_string(),
            serde_json::Value::Number(value) if datatype == "xsd:decimal" => {
                decimal_lexical(&value.to_string())?
            }
            serde_json::Value::Number(value) => value.to_string(),
            _ => return Err("source datatype requires a scalar".into()),
        };
        let iri = format!("http://www.w3.org/2001/XMLSchema#{}", &datatype[4..]);
        let node =
            NamedNode::new(iri).map_err(|error| format!("invalid source datatype: {error}"))?;
        return Ok(Some(Literal::new_typed_literal(lexical, node)));
    }
    if let Some(value) = cell.as_str() {
        return Ok(Some(Literal::new_simple_literal(value)));
    }
    let (lexical, datatype) = if let Some(value) = cell.as_bool() {
        (
            value.to_string(),
            "http://www.w3.org/2001/XMLSchema#boolean",
        )
    } else if let Some(value) = cell.as_i64() {
        (
            value.to_string(),
            "http://www.w3.org/2001/XMLSchema#integer",
        )
    } else if let Some(value) = cell.as_u64() {
        (
            value.to_string(),
            "http://www.w3.org/2001/XMLSchema#integer",
        )
    } else if let Some(value) = cell.as_f64() {
        (value.to_string(), "http://www.w3.org/2001/XMLSchema#double")
    } else {
        return Ok(cell_to_literal(cell));
    };
    let node = NamedNode::new(datatype).map_err(|error| format!("invalid datatype: {error}"))?;
    Ok(Some(Literal::new_typed_literal(lexical, node)))
}

/// Expand JSON exponent notation to an XML Schema decimal lexical form.
#[cfg(feature = "sparql")]
fn decimal_lexical(value: &str) -> Result<String, String> {
    let Some((mantissa, exponent)) = value.split_once(['e', 'E']) else {
        return Ok(value.to_owned());
    };
    let exponent: i32 = exponent.parse().map_err(|_| "invalid decimal exponent")?;
    let (sign, mantissa) = mantissa
        .strip_prefix('-')
        .map_or(("", mantissa), |v| ("-", v));
    let point = mantissa.find('.').unwrap_or(mantissa.len()) as i32 + exponent;
    let digits = mantissa.replace('.', "");
    if point <= 0 {
        return Ok(format!("{sign}0.{}{digits}", "0".repeat((-point) as usize)));
    }
    let point = point as usize;
    if point >= digits.len() {
        return Ok(format!(
            "{sign}{digits}{}",
            "0".repeat(point - digits.len())
        ));
    }
    Ok(format!("{sign}{}.{}", &digits[..point], &digits[point..]))
}

#[cfg(all(test, feature = "sparql"))]
mod projected_decimal_tests {
    use super::decimal_lexical;

    #[test]
    fn exponent_form_becomes_valid_decimal_lexical() {
        assert_eq!(decimal_lexical("1.25e-7").unwrap(), "0.000000125");
        assert_eq!(decimal_lexical("-1.25e+4").unwrap(), "-12500");
        assert_eq!(decimal_lexical("1.25").unwrap(), "1.25");
    }
}
