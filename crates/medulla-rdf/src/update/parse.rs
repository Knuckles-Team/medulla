use std::collections::HashSet;

use oxrdf::Triple;
use spargebra::algebra::GraphTarget;
use spargebra::term::{GraphName, GraphNamePattern};
use spargebra::{GraphUpdateOperation, SparqlParser, Update};

/// Parse a SPARQL 1.1 UPDATE string into the spargebra model.
pub fn parse_update(update_str: &str) -> Result<Update, String> {
    medulla_types::query_bounds::admit_sparql(update_str)?;
    SparqlParser::new()
        .parse_update(update_str)
        .map_err(|e| format!("INVALID_ARGUMENT: sparql update parse: {e}"))
}

/// Extract the ground triples an `INSERT DATA { … }` update inserts (CONCEPT:MEDULLA-KG.txn.isolation-ryow-begin-set), so
/// a caller that must STAGE (not directly apply) the axioms — e.g. the pgwire cross-modal
/// transaction seam — can lower them to graph-native methods with the SAME RDF ⇄
/// property-graph mapping the loader uses. Only `INSERT DATA` operations contribute
/// (the staging-insert case); other update ops (DELETE DATA, DELETE/INSERT … WHERE,
/// CLEAR/DROP/…) are ignored — a txn that needs them applies directly via [`execute`].
pub fn insert_data_triples(update_str: &str) -> Result<Vec<Triple>, String> {
    let update = parse_update(update_str)?;
    let mut out = Vec::new();
    for op in &update.operations {
        if let GraphUpdateOperation::InsertData { data } = op {
            for q in data {
                out.push(Triple::new(
                    q.subject.clone(),
                    q.predicate.clone(),
                    q.object.clone(),
                ));
            }
        }
    }
    Ok(out)
}

/// Why every `LOAD` without `SILENT` is refused.
pub(super) const LOAD_REFUSAL: &str = "LOAD: remote-URL load is not supported from the engine \
     write path (use AddTriples / source_sync); add SILENT to ignore";

/// Refuse an update that holds a `LOAD` without `SILENT`. The decision needs no address, so no
/// name is looked up and no connection is opened (MEDULLA-FEDERATED-QUERY-R707.7).
pub fn refuse_load(update: &Update) -> Result<(), String> {
    let loads = update
        .operations
        .iter()
        .any(|operation| matches!(operation, GraphUpdateOperation::Load { silent: false, .. }));
    if loads {
        return Err(LOAD_REFUSAL.to_string());
    }
    Ok(())
}

/// The constant named-graph IRIs an UPDATE references (so a caller — e.g. the `/sparql`
/// endpoint — can pre-create them in its registry before executing). Covers ground data,
/// CREATE/CLEAR/DROP targets, and constant insert/delete pattern
/// graph names — the practical "write to a new named graph" cases.
pub fn referenced_named_graphs(update: &Update) -> Vec<String> {
    let mut out = HashSet::new();
    for op in &update.operations {
        collect_op_named_graphs(op, &mut out);
    }
    out.into_iter().collect()
}

/// Whether `update` removes the whole content of `graph` (`None` is the default graph) by a
/// `CLEAR` or a `DROP`; `COPY` and `MOVE` are parsed into a `DROP` and an insert.
pub fn clears_graph(update: &Update, graph: Option<&str>) -> bool {
    update.operations.iter().any(|operation| match operation {
        GraphUpdateOperation::Clear { graph: target, .. }
        | GraphUpdateOperation::Drop { graph: target, .. } => match target {
            GraphTarget::DefaultGraph => graph.is_none(),
            GraphTarget::NamedNode(name) => graph == Some(name.as_str()),
            GraphTarget::NamedGraphs => graph.is_some(),
            GraphTarget::AllGraphs => true,
        },
        _ => false,
    })
}

/// Collect the constant named-graph IRIs one update operation references. Extracted
/// from [`referenced_named_graphs`]'s per-operation match.
fn collect_op_named_graphs(op: &GraphUpdateOperation, out: &mut HashSet<String>) {
    match op {
        GraphUpdateOperation::InsertData { data } => {
            push_named_graph_names(data.iter().map(|q| &q.graph_name), out);
        }
        GraphUpdateOperation::DeleteData { data } => {
            push_named_graph_names(data.iter().map(|q| &q.graph_name), out);
        }
        GraphUpdateOperation::DeleteInsert { insert, delete, .. } => {
            push_pattern_graph_names(insert.iter().map(|qp| &qp.graph_name), out);
            push_pattern_graph_names(delete.iter().map(|gqp| &gqp.graph_name), out);
        }
        GraphUpdateOperation::Create { graph, .. } => {
            out.insert(graph.as_str().to_string());
        }
        GraphUpdateOperation::Clear { graph, .. } | GraphUpdateOperation::Drop { graph, .. } => {
            push_graph_target(graph, out);
        }
        // A `LOAD` is refused, and `LOAD SILENT` changes nothing: neither needs its graph.
        GraphUpdateOperation::Load { .. } => {}
    }
}

/// Insert every `GraphName::NamedNode` from `names` into `out`.
fn push_named_graph_names<'a>(
    names: impl Iterator<Item = &'a GraphName>,
    out: &mut HashSet<String>,
) {
    for g in names {
        if let GraphName::NamedNode(n) = g {
            out.insert(n.as_str().to_string());
        }
    }
}

/// Insert every `GraphNamePattern::NamedNode` from `names` into `out`.
fn push_pattern_graph_names<'a>(
    names: impl Iterator<Item = &'a GraphNamePattern>,
    out: &mut HashSet<String>,
) {
    for g in names {
        if let GraphNamePattern::NamedNode(n) = g {
            out.insert(n.as_str().to_string());
        }
    }
}

/// Insert `t` into `out` when it is a `GraphTarget::NamedNode`.
fn push_graph_target(t: &GraphTarget, out: &mut HashSet<String>) {
    if let GraphTarget::NamedNode(n) = t {
        out.insert(n.as_str().to_string());
    }
}
