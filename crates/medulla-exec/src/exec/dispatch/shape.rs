//! `VALIDATE SHAPE` (EH-196): keep the rows whose node does — or does not — conform to
//! one named SHACL shape.
//!
//! Each row's node is validated as an explicit SHACL focus node against the named shape
//! (`medulla_shacl::validate_nodes`), over the RDF projection of the SAME snapshot the rest
//! of the plan reads (`medulla_rdf::mapping::export_view_triples`). The shapes graph is the
//! stage's own `USING` document when it has one, else the ctx-bound
//! [`medulla_exec_incremental::exec::ShapeSource`] (the graph's composed GraphSchema shapes on the served
//! path). The stage is a filter: an empty input stays empty, and row order and scores
//! are preserved.

use std::collections::HashSet;

use medulla_graph_core::graph::GraphView;
use medulla_query_types::wire::ShapeKeep;
use medulla_rdf::oxrdf::{BlankNode, NamedNode, Term};

use medulla_exec_incremental::exec::PlanCtx;
use medulla_exec_incremental::rowset::RowSet;

/// Run one `VALIDATE SHAPE` stage over `input`.
pub(super) fn validate_shape(
    ctx: &PlanCtx,
    input: RowSet,
    shape: &str,
    shapes: &str,
    projection_base: &str,
    keep: ShapeKeep,
    fail_on_fatal: bool,
) -> Result<RowSet, String> {
    if input.is_empty() {
        return Ok(input);
    }
    // MEDULLA-FEDERATED-QUERY-R005.700: an integrity shape is a named structural rule,
    // run in one pass by `run_named_shapes`; every other reference is a SHACL shape.
    if let Some(integrity) = medulla_types::shape_report::IntegrityShape::parse(shape)? {
        let rows = super::shape_integrity::run_named_shapes(
            ctx,
            input,
            &integrity,
            projection_base,
            keep,
        )?;
        return if fail_on_fatal {
            super::shape_integrity::refuse_on_fatal(rows)
        } else {
            Ok(rows)
        };
    }
    let shapes_graph = shapes_graph(ctx, shapes)?;
    let projection = medulla_rdf::sparql::Projection::from_wire(projection_base, "");
    let data_graph = data_graph(ctx.view, &projection)?;
    let focus = focus_terms(&input, &projection)?;
    let report = medulla_shacl::validate_nodes(&shapes_graph, &data_graph, bare_iri(shape), &focus)
        .map_err(|error| format!("VALIDATE SHAPE: {error}"))?;
    let violating: HashSet<&str> = report
        .results
        .iter()
        .map(|result| result.focus_node.as_str())
        .collect();
    let kept: HashSet<&str> = input
        .rows()
        .iter()
        .map(|row| row.id.as_str())
        .filter(|id| {
            violating.contains(projection.node_iri(id).as_str()) == (keep == ShapeKeep::Violating)
        })
        .collect();
    Ok(input.intersect_keep_order(&kept))
}

/// The stage's own `USING` document, else the ctx-bound graph shapes.
fn shapes_graph(ctx: &PlanCtx, shapes: &str) -> Result<medulla_rdf::oxrdf::Graph, String> {
    if !shapes.trim().is_empty() {
        return medulla_shacl::graph_from_turtle(shapes)
            .map_err(|error| medulla_rdf::mapping::turtle_refusal("shapes", shapes, &error));
    }
    let Some(source) = ctx.shape_source else {
        return Err(
            "VALIDATE SHAPE needs a shapes graph: pass `USING \"<turtle>\"`, or query \
                    a graph whose GraphSchema shapes are bound to this plan"
                .into(),
        );
    };
    source
        .shapes()
        .map_err(|error| format!("VALIDATE SHAPE: graph shapes: {error}"))
}

/// The snapshot's RDF projection as a SHACL data graph.
fn data_graph(
    view: &GraphView,
    projection: &medulla_rdf::sparql::Projection,
) -> Result<medulla_rdf::oxrdf::Graph, String> {
    let triples = medulla_rdf::mapping::export_view_projected(view, projection)
        .map_err(|error| format!("VALIDATE SHAPE: project the graph to RDF: {error}"))?;
    let mut graph = medulla_rdf::oxrdf::Graph::new();
    for triple in &triples {
        graph.insert(triple);
    }
    Ok(graph)
}

/// Every row id as an RDF term. A row whose id is not a term has no RDF identity and
/// cannot be a focus node, so the stage refuses rather than guessing a verdict for it.
fn focus_terms(
    input: &RowSet,
    projection: &medulla_rdf::sparql::Projection,
) -> Result<Vec<Term>, String> {
    input
        .rows()
        .iter()
        .map(|row| term(&projection.node_iri(&row.id)))
        .collect()
}

fn term(id: &str) -> Result<Term, String> {
    let not_a_term = || format!("VALIDATE SHAPE: row `{id}` is not an RDF resource term");
    if let Some(iri) = id.strip_prefix('<').and_then(|rest| rest.strip_suffix('>')) {
        return NamedNode::new(iri)
            .map(Term::NamedNode)
            .map_err(|_| not_a_term());
    }
    match id.strip_prefix("_:") {
        Some(label) => BlankNode::new(label)
            .map(Term::BlankNode)
            .map_err(|_| not_a_term()),
        None => Err(not_a_term()),
    }
}

/// A shape reference as a bare IRI (`<iri>` and `iri` name the same shape).
fn bare_iri(shape: &str) -> &str {
    shape
        .strip_prefix('<')
        .and_then(|rest| rest.strip_suffix('>'))
        .unwrap_or(shape)
}

#[cfg(test)]
mod tests;
