use std::sync::Arc;

#[cfg(feature = "shacl")]
use tokio::sync::RwLock;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
#[cfg(feature = "shacl")]
use medulla_server_api::state::ServerState;

/// The serialized bodies of one `AddTriples` request; exactly one is expected to be set.
#[cfg(feature = "rdf")]
pub(super) struct AddTriplesBodies<'a> {
    pub(super) turtle: &'a str,
    pub(super) ntriples: &'a str,
    pub(super) nquads: &'a str,
    pub(super) trig: &'a str,
    /// Replace the held values of the pairs the body names.
    pub replace_named: bool,
}

/// Parse Turtle/N-Triples and store into the target graph; route multi-valued
/// literal extras to the lossless quad store when configured.
#[cfg(feature = "rdf")]
pub(super) async fn handle_add_triples(
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
    read_authority: Option<&medulla_server_api_knob_config::carrier::GraphReadAuthority>,
    bodies: &AddTriplesBodies<'_>,
    #[cfg(feature = "shacl")] entailments: medulla_server_api::icv_guard::EntailmentFreshness,
) -> Response {
    #[cfg(not(feature = "shacl"))]
    return Response::err(
        req_id,
        "AddTriples requires the shacl integrity-guard feature",
    );

    let mut triples = match parse_one_of(
        graph_name,
        bodies.turtle,
        bodies.ntriples,
        bodies.nquads,
        bodies.trig,
    ) {
        Ok(t) => t,
        Err(e) => return Response::err(req_id, e),
    };

    // MEDULLA-TYPED-PACKS-R108.4, R108.13, R108.16: the catalog guards, one function for every
    // write path (see `guard_graph_write`).
    if let Err(refusal) =
        super::catalog_guard::guard_graph_write(&mut triples, core, read_authority)
    {
        return Response::err(req_id, refusal);
    }

    // MEDULLA-FEDERATED-QUERY-R752.5: the old values are read here, on the staged image the
    // gateway publishes once, so the removal and the addition are one commit.
    let replaced = if bodies.replace_named {
        match medulla_rdf::update::replaced_triples(core, &triples) {
            Ok(replaced) => replaced,
            Err(error) => return Response::err(req_id, error),
        }
    } else {
        Vec::new()
    };

    // X5-enforce (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): reject BEFORE the write
    // lands. Missing feature, policy, or invalid policy all fail closed.
    #[cfg(feature = "shacl")]
    if let Err(rej) = medulla_server_api::icv_guard::check_before_write(
        core,
        graph_name,
        &triples,
        &replaced,
        entailments,
    ) {
        return Response::err(req_id, guard_refusal("AddTriples", rej));
    }

    // Record the named-graph marker linking this RDF dataset to its registry graph.
    medulla_rdf::mapping::register_named_graph(core, graph_name);

    medulla_rdf::update::remove_replaced(core, &replaced);
    let mut iris = medulla_rdf::mapping::IriStore::default();
    let report = medulla_rdf::mapping::load_triples(core, &mut iris, graph_name, triples).map(
        |mut report| {
            report.removed = bodies.replace_named.then_some(replaced.len());
            report
        },
    );
    match report {
        Ok(r) => Response::ok(
            req_id,
            ResultPayload::of_ref::<
                medulla_protocol_types_result_contract::result_contract::graph::AddTriples,
            >(&r),
        ),
        Err(e) => Response::err(req_id, format!("AddTriples error: {e}")),
    }
}

/// The wire refusal of an integrity guard rejection of `operation`.
#[cfg(feature = "shacl")]
pub(super) fn guard_refusal(
    operation: &str,
    rejection: medulla_rdf::guard::GuardRejection,
) -> String {
    // An object-model refusal leads with its typed code, so the wire code is
    // the refusal's own (MEDULLA-TYPED-PACKS-R650.4).
    let typed = [
        "VALUE_CONSTRAINT_VIOLATED",
        "LINK_CARDINALITY_EXCEEDED",
        "UNRESOLVED_REFERENCE",
        "RESOURCE_UNOWNED",
        "LINEAGE_EDGE_UNPAIRED",
        "METRIC_TERM_UNRESOLVED",
    ]
    .iter()
    .any(|code| rejection.message.starts_with(code));
    if typed {
        return rejection.message;
    }
    // MEDULLA-UNIFIED-DATA-PLANE-R794.3: the guard's refusal is the engine's
    // declared SHACL-violation token with the guard's own text as its detail;
    // uncoded text would be masked as an unclassified INTERNAL.
    format!("SHACL_VIOLATION: {operation} rejected: {rejection}")
}

/// Serialize the target graph back OUT to N-Triples (unioning the lossless extras).
#[cfg(feature = "rdf")]
pub(super) async fn handle_get_rdf(
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
) -> Response {
    let exported = medulla_rdf::mapping::export_triples(core, graph_name);
    match exported.and_then(|t| medulla_rdf::mapping::to_ntriples(&t)) {
        Ok(nt) => Response::ok(
            req_id,
            ResultPayload::of::<
                medulla_protocol_types_result_contract::result_contract::reasoning::GetRdf,
            >(nt),
        ),
        Err(e) => Response::err(req_id, format!("GetRdf error: {e}")),
    }
}

/// Physically RETRACT triples from the target graph (CONCEPT:MEDULLA-KG.query.named-graph-support) — the durable
/// inverse of `AddTriples`. Routes through the reusable `medulla_rdf::update::remove_triples`
/// engine op (surgical: literal cells + the one matching typed edge). Returns the count.
#[cfg(feature = "rdf")]
pub(super) async fn handle_remove_triples(
    #[cfg(feature = "shacl")] _state: &Arc<RwLock<ServerState>>,
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
    turtle: String,
    ntriples: String,
    #[cfg(feature = "shacl")] entailments: medulla_server_api::icv_guard::EntailmentFreshness,
) -> Response {
    #[cfg(not(feature = "shacl"))]
    return Response::err(
        req_id,
        "RemoveTriples requires the shacl integrity-guard feature",
    );

    let triples = match parse_either(&turtle, &ntriples) {
        Ok(t) => t,
        Err(e) => return Response::err(req_id, e),
    };

    // X5-enforce (CONCEPT:MEDULLA-KG.ontology.rdf-update-guard): reject BEFORE the
    // removal lands — see `handle_add_triples`.
    #[cfg(feature = "shacl")]
    {
        if let Err(rej) = medulla_server_api::icv_guard::check_before_write(
            core,
            graph_name,
            &[],
            &triples,
            entailments,
        ) {
            return Response::err(
                req_id,
                // MEDULLA-UNIFIED-DATA-PLANE-R794.3: the declared SHACL-violation
                // token leads the guard's own text (R794.3).
                format!("SHACL_VIOLATION: RemoveTriples rejected: {rej}"),
            );
        }
    }

    let removed = medulla_rdf::update::remove_triples(core, &triples);
    Response::ok(
        req_id,
        ResultPayload::scalar::<
            medulla_protocol_types_result_contract::result_contract::graph::RemoveTriples,
        >(removed as u64),
    )
}

/// DROP the target named graph's RDF content (CONCEPT:MEDULLA-KG.query.named-graph-support).
/// The lossless dataset lives inside the authoritative graph snapshot, so this
/// one clear is staged and committed atomically.
#[cfg(feature = "rdf")]
pub(super) async fn handle_drop_named_graph(
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
    #[cfg(feature = "shacl")] entailments: medulla_server_api::icv_guard::EntailmentFreshness,
) -> Response {
    #[cfg(not(feature = "shacl"))]
    return Response::err(
        req_id,
        "DropNamedGraph requires the shacl integrity-guard feature",
    );

    #[cfg(feature = "shacl")]
    {
        let removals = match medulla_rdf::mapping::export_triples(core, graph_name) {
            Ok(removals) => removals,
            Err(error) => return Response::err(req_id, error),
        };
        if let Err(rejection) = medulla_server_api::icv_guard::check_before_write(
            core,
            graph_name,
            &[],
            &removals,
            entailments,
        ) {
            return Response::err(
                req_id,
                // MEDULLA-UNIFIED-DATA-PLANE-R794.3: the declared SHACL-violation
                // token leads the guard's own text (R794.3).
                format!("SHACL_VIOLATION: DropNamedGraph rejected: {rejection}"),
            );
        }
    }
    core.clear();
    Response::ok(req_id, ResultPayload::String("ok".to_string()))
}

/// The triples of a dataset that belong to `graph_name`: every quad must name the default
/// graph or `graph_name`. A quad that names another graph refuses the whole body
/// `RDF_DATASET_GRAPH_MISMATCH` (MEDULLA-FEDERATED-QUERY-R752.1), so one refusal writes
/// nothing: the request graph is the only graph one `AddTriples` commits.
#[cfg(feature = "rdf")]
fn dataset_triples(
    quads: Vec<medulla_rdf::oxrdf::Quad>,
    graph_name: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    use medulla_rdf::oxrdf::{GraphName, Triple};
    let mut triples = Vec::with_capacity(quads.len());
    for quad in quads {
        match &quad.graph_name {
            GraphName::DefaultGraph => {}
            GraphName::NamedNode(name) if name.as_str() == graph_name => {}
            _ => {
                return Err(format!(
                    "{}: a quad names a graph other than the default graph and the target graph",
                    medulla_types_contract::contract::ServerErrorCode::RdfDatasetGraphMismatch
                        .as_str()
                ))
            }
        }
        triples.push(Triple {
            subject: quad.subject,
            predicate: quad.predicate,
            object: quad.object,
        });
    }
    Ok(triples)
}

/// Parse exactly one of the four text fields of `AddTriples` (whichever is non-empty):
/// Turtle, N-Triples, N-Quads or TriG (MEDULLA-FEDERATED-QUERY-R752.1). None or more than one
/// refuses `INVALID_ARGUMENT`; the whole request holds at most
/// [`medulla_server_blob::sparql_http::RDF_BODY_MAX_TRIPLES`] triples.
#[cfg(feature = "rdf")]
pub(super) fn parse_one_of(
    graph_name: &str,
    turtle: &str,
    ntriples: &str,
    nquads: &str,
    trig: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    use medulla_types_contract::contract::ServerErrorCode as Code;
    let given: Vec<&str> = [
        ("turtle", turtle),
        ("ntriples", ntriples),
        ("nquads", nquads),
        ("trig", trig),
    ]
    .iter()
    .filter(|(_, text)| !text.trim().is_empty())
    .map(|(name, _)| *name)
    .collect();
    let parse_failed = |error: String| format!("{}: {error}", Code::RdfParseFailed.as_str());
    let triples = match given.as_slice() {
        ["turtle"] => medulla_rdf::mapping::parse_turtle(turtle).map_err(parse_failed)?,
        ["ntriples"] => medulla_rdf::mapping::parse_ntriples(ntriples).map_err(parse_failed)?,
        ["nquads"] => dataset_triples(
            medulla_rdf::mapping::parse_nquads(nquads).map_err(parse_failed)?,
            graph_name,
        )?,
        ["trig"] => dataset_triples(
            medulla_rdf::mapping::parse_trig(trig).map_err(parse_failed)?,
            graph_name,
        )?,
        _ => {
            return Err(
                "INVALID_ARGUMENT: AddTriples: provide exactly one of `turtle`, `ntriples`, `nquads` or `trig`"
                    .into(),
            )
        }
    };
    if triples.len() > medulla_server_blob::sparql_http::RDF_BODY_MAX_TRIPLES {
        return Err(format!(
            "{}: the body holds more than {} triples",
            Code::RdfBodyTooLarge.as_str(),
            medulla_server_blob::sparql_http::RDF_BODY_MAX_TRIPLES
        ));
    }
    Ok(triples)
}

/// Parse exactly one of Turtle / N-Triples (whichever is non-empty).
#[cfg(feature = "rdf")]
pub(super) fn parse_either(
    turtle: &str,
    ntriples: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    use medulla_types_contract::contract::ServerErrorCode as Code;
    let parse_failed = |error: String| format!("{}: {error}", Code::RdfParseFailed.as_str());
    match (turtle.trim().is_empty(), ntriples.trim().is_empty()) {
        (false, true) => medulla_rdf::mapping::parse_turtle(turtle).map_err(parse_failed),
        (true, false) => medulla_rdf::mapping::parse_ntriples(ntriples).map_err(parse_failed),
        (true, true) => Err("INVALID_ARGUMENT: both `turtle` and `ntriples` are empty".into()),
        (false, false) => {
            Err("INVALID_ARGUMENT: provide exactly one of `turtle` or `ntriples`".into())
        }
    }
}

#[cfg(all(test, feature = "rdf"))]
mod tests {
    use super::*;

    const TRIG: &str = r#"
<urn:g:a> { <urn:s1> <urn:p> <urn:o1> . }
<urn:g:b> { <urn:s2> <urn:p> <urn:o2> . }
<urn:s0> <urn:p> <urn:o0> .
"#;

    #[test]
    fn quads_group_by_graph_and_one_refusal_writes_nothing() {
        // The default graph and the target graph are written; a body that also names
        // another graph is refused whole, so no triple of it is produced.
        let own = "<urn:g:a> { <urn:s1> <urn:p> <urn:o1> . }\n<urn:s0> <urn:p> <urn:o0> .";
        let triples = parse_one_of("urn:g:a", "", "", "", own).unwrap();
        assert_eq!(triples.len(), 2);

        let refused = parse_one_of("urn:g:a", "", "", "", TRIG).unwrap_err();
        assert!(
            refused.starts_with("RDF_DATASET_GRAPH_MISMATCH"),
            "{refused}"
        );

        let nquads =
            "<urn:s1> <urn:p> <urn:o1> <urn:g:a> .\n<urn:s2> <urn:p> <urn:o2> <urn:g:b> .\n";
        let refused = parse_one_of("urn:g:a", "", "", nquads, "").unwrap_err();
        assert!(
            refused.starts_with("RDF_DATASET_GRAPH_MISMATCH"),
            "{refused}"
        );

        let malformed = parse_one_of("urn:g:a", "", "", "not nquads", "").unwrap_err();
        assert!(malformed.starts_with("RDF_PARSE_FAILED"), "{malformed}");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R740.1
    #[test]
    fn a_turtle_or_ntriples_body_no_parser_reads_refuses_with_the_parse_code() {
        // A scheme-less IRI inside `<>` is no absolute IRI: the parser's text rides as the
        // detail of RDF_PARSE_FAILED and is never masked as an unclassified INTERNAL.
        let turtle = parse_one_of("g", "<bpmn-task-1> <urn:p> <urn:o> .", "", "", "").unwrap_err();
        assert!(turtle.starts_with("RDF_PARSE_FAILED: "), "{turtle}");
        let ntriples =
            parse_one_of("g", "", "<bpmn-task-1> <urn:p> <urn:o> .", "", "").unwrap_err();
        assert!(ntriples.starts_with("RDF_PARSE_FAILED: "), "{ntriples}");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R740.1
    #[test]
    fn a_remove_body_no_parser_reads_refuses_with_the_parse_code() {
        let turtle = parse_either("<bpmn-task-1> <urn:p> <urn:o> .", "").unwrap_err();
        assert!(turtle.starts_with("RDF_PARSE_FAILED: "), "{turtle}");
        let ntriples = parse_either("", "<bpmn-task-1> <urn:p> <urn:o> .").unwrap_err();
        assert!(ntriples.starts_with("RDF_PARSE_FAILED: "), "{ntriples}");
        assert_eq!(
            parse_either("<urn:s> <urn:p> <urn:o> .", "").unwrap().len(),
            1
        );
    }

    #[test]
    fn exactly_one_of_four_text_fields_is_required() {
        let two = parse_one_of(
            "g",
            "<urn:a> <urn:p> <urn:b> .",
            "<urn:a> <urn:p> <urn:b> .",
            "",
            "",
        );
        assert!(two.unwrap_err().starts_with("INVALID_ARGUMENT"));
        assert!(parse_one_of("g", "", "", "", "")
            .unwrap_err()
            .starts_with("INVALID_ARGUMENT"));
    }
}
