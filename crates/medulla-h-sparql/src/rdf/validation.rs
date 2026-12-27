use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_protocol_types_result_contract::support_04::ResultPayload;
#[cfg(feature = "shacl")]
use tokio::sync::RwLock;

/// The data half of a `ShaclValidate` request: an inline Turtle document, typed
/// triples, or neither (the live graph).
#[cfg(feature = "shacl")]
pub(super) struct ShaclData<'a> {
    pub(super) turtle: &'a str,
    pub(super) triples: Option<&'a [medulla_catalog_source_types::ontology_inspection::RdfTriple]>,
    /// A stored graph read as the data graph (MEDULLA-FEDERATED-QUERY-R753.1).
    pub(super) stored: Option<&'a StoredGraph>,
}

/// A stored graph a `ShaclValidate` request names, resolved and read-checked.
#[cfg(feature = "shacl")]
pub(super) struct StoredGraph {
    name: String,
    core: Arc<GraphCore>,
}

/// The refusal of a stored graph the caller cannot read or that does not exist. It names
/// no graph, so the call is no existence oracle (MEDULLA-FEDERATED-QUERY-R753.1).
#[cfg(feature = "shacl")]
const STORED_GRAPH_DENIED: &str = "ACCESS_DENIED: ShaclValidate: a named graph is not readable";

/// Refuse a source combination outside the rule: at most one data source of `data_graph`,
/// `data_triples` and `data_graph_name`, and at most one shapes source of `shapes` and
/// `shapes_graph_name` (MEDULLA-FEDERATED-QUERY-R753.1).
#[cfg(feature = "shacl")]
pub(super) fn check_sources(
    shapes: Option<&str>,
    shapes_graph_name: Option<&str>,
    data: &ShaclSourceFlags,
) -> Result<(), String> {
    let data_sources = [data.turtle, data.triples, data.stored]
        .into_iter()
        .filter(|set| *set)
        .count();
    if data_sources > 1 {
        return Err(
            "INVALID_ARGUMENT: ShaclValidate: give one of data_graph, data_triples or data_graph_name"
                .to_string(),
        );
    }
    let inline_shapes = shapes.is_some_and(|document| !document.trim().is_empty());
    if inline_shapes && shapes_graph_name.is_some() {
        return Err(
            "INVALID_ARGUMENT: ShaclValidate: give shapes or shapes_graph_name, not both"
                .to_string(),
        );
    }
    Ok(())
}

/// Which data sources a request sets.
#[cfg(feature = "shacl")]
pub(super) struct ShaclSourceFlags {
    pub(super) turtle: bool,
    pub(super) triples: bool,
    pub(super) stored: bool,
}

/// Resolve one named graph under the registry read lock and check read access with the
/// caller's authority; the core is projected for the caller's row policy only after the
/// lock is released.
#[cfg(feature = "shacl")]
pub(super) async fn resolve_stored_graph(
    state: &Arc<RwLock<medulla_server_api::state::ServerState>>,
    authority: &medulla_server_api_knob_config::carrier::GraphReadAuthority,
    name: &str,
) -> Result<StoredGraph, String> {
    let core = {
        let s = state.read().await;
        let entry = s
            .registry
            .get(name)
            .ok_or_else(|| STORED_GRAPH_DENIED.to_string())?;
        medulla_server_auth::access::check_graph_access(
            &s.isolation,
            authority.actor(),
            name,
            entry.graph_type,
            entry.owner.as_deref(),
            entry.importing.as_deref(),
            medulla_isolation::isolation::AccessLevel::Read,
        )
        .map_err(|_| STORED_GRAPH_DENIED.to_string())?;
        entry.core.clone()
    };
    Ok(StoredGraph {
        name: name.to_string(),
        core: authority.project_core(&core),
    })
}

/// Export a stored graph into an RDF graph, refusing one above `max_triples`
/// (`RDF_BODY_TOO_LARGE`).
#[cfg(feature = "shacl")]
fn stored_graph_to_rdf(
    stored: &StoredGraph,
    max_triples: usize,
) -> Result<medulla_rdf::oxrdf::Graph, String> {
    let triples = medulla_rdf::mapping::export_triples(&stored.core, &stored.name)
        .map_err(|error| format!("ShaclValidate: export stored graph: {error}"))?;
    if triples.len() > max_triples {
        return Err(format!(
            "{}: ShaclValidate: a stored graph holds more than {max_triples} triples",
            medulla_types_contract::contract::ServerErrorCode::RdfBodyTooLarge.as_str()
        ));
    }
    let mut graph = medulla_rdf::oxrdf::Graph::new();
    for triple in &triples {
        graph.insert(triple);
    }
    Ok(graph)
}

#[cfg(feature = "shacl")]
fn stored_graph_max_triples() -> usize {
    medulla_server_api_knob_config::knob_config::knobs().shacl_stored_graph_max_triples as usize
}

/// Validate the request graph (or an inline `data_graph` Turtle document, or typed
/// `data_triples`) against SHACL constraints (CONCEPT:MEDULLA-KG.ontology.concept-6),
/// returning a `Json` `sh:ValidationReport`. Omitted/empty `shapes` means the
/// request graph's composed GraphSchema shapes. Read-only: with no data given it
/// exports the LIVE graph's RDF (the same triples `GetRdf` serializes) and
/// validates that.
#[cfg(feature = "shacl")]
pub(super) async fn handle_shacl_validate(
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
    shapes: Option<String>,
    shapes_stored: Option<&StoredGraph>,
    data: ShaclData<'_>,
) -> Response {
    let shapes = match shapes_stored {
        Some(stored) => {
            stored_graph_to_rdf(stored, stored_graph_max_triples()).map(|graph| LoadedShaclShapes {
                graph,
                schema_digests: Vec::new(),
                composed_digest: None,
            })
        }
        None => load_shacl_shapes(core, shapes.as_deref()),
    };
    let shapes = match shapes {
        Ok(shapes) => shapes,
        Err(error) => return Response::err(req_id, error),
    };
    let data = match load_shacl_data(graph_name, core, &data) {
        Ok(graph) => graph,
        Err(error) => return Response::err(req_id, error),
    };
    let report = match medulla_shacl::validate(&shapes.graph, &data) {
        Ok(report) => report,
        Err(error) => return Response::err(req_id, format!("ShaclValidate: {error}")),
    };
    Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::reasoning::ShaclValidate,
        >(shacl_report_wire(
            report,
            shapes.schema_digests,
            shapes.composed_digest,
        )),
    )
}

/// The graph's composed GraphSchema SHACL shapes as a plan [`medulla_plan::exec::ShapeSource`]
/// (EH-196): a served `VALIDATE SHAPE` stage without its own `USING` document validates
/// against exactly the shapes `ShaclValidate` uses when its `shapes` is omitted — one
/// composition path ([`load_shacl_shapes`]), resolved only when a stage asks.
#[cfg(all(feature = "shacl", feature = "owl-plan"))]
pub struct ServedShapes<'a> {
    core: &'a GraphCore,
}

#[cfg(all(feature = "shacl", feature = "owl-plan"))]
impl<'a> ServedShapes<'a> {
    pub fn new(core: &'a GraphCore) -> Self {
        Self { core }
    }
}

#[cfg(all(feature = "shacl", feature = "owl-plan"))]
impl medulla_exec_incremental::exec::ShapeSource for ServedShapes<'_> {
    fn shapes(&self) -> Result<medulla_rdf::oxrdf::Graph, String> {
        load_shacl_shapes(self.core, None).map(|loaded| loaded.graph)
    }
}

#[cfg(feature = "shacl")]
struct LoadedShaclShapes {
    graph: medulla_rdf::oxrdf::Graph,
    schema_digests: Vec<String>,
    composed_digest: Option<String>,
}

#[cfg(feature = "shacl")]
fn load_shacl_shapes(core: &GraphCore, shapes: Option<&str>) -> Result<LoadedShaclShapes, String> {
    if let Some(shapes) = shapes.filter(|document| !document.trim().is_empty()) {
        return medulla_shacl::graph_from_turtle(shapes)
            .map(|graph| LoadedShaclShapes {
                graph,
                schema_digests: Vec::new(),
                composed_digest: None,
            })
            .map_err(|error| medulla_rdf::mapping::turtle_refusal("shapes", shapes, &error));
    }
    let sources = core.schema_sources();
    let composed_digest = sources.composed_digest().to_hex();
    let mut schema_digests: Vec<String> = sources
        .all()
        .filter_map(|(_, source)| source.shapes_sha256.map(|digest| digest.to_hex()))
        .collect();
    schema_digests.sort_unstable();
    schema_digests.dedup();
    medulla_server_api::schema_compose::validate_and_compose(&sources)
        .and_then(|composed| {
            if composed.shapes().is_empty() {
                return Err("no committed GraphSchema SHACL sources".to_string());
            }
            Ok(LoadedShaclShapes {
                graph: composed.shapes().clone(),
                schema_digests,
                composed_digest: Some(composed_digest),
            })
        })
        .map_err(|error| format!("ShaclValidate: composed GraphSchema is invalid: {error}"))
}

#[cfg(feature = "shacl")]
fn load_shacl_data(
    graph_name: &str,
    core: &Arc<GraphCore>,
    data: &ShaclData<'_>,
) -> Result<medulla_rdf::oxrdf::Graph, String> {
    let has_turtle = !data.turtle.trim().is_empty();
    if let Some(stored) = data.stored {
        return stored_graph_to_rdf(stored, stored_graph_max_triples());
    }
    if has_turtle && data.triples.is_some() {
        return Err("ShaclValidate: give data_graph or data_triples, not both".to_string());
    }
    if let Some(triples) = data.triples {
        return super::typed_triples::graph_from_typed_triples(triples)
            .map_err(|error| format!("ShaclValidate: bad data_triples: {error}"))
            .and_then(stamp_authored_surface);
    }
    if has_turtle {
        return medulla_shacl::graph_from_turtle(data.turtle)
            .map_err(|error| {
                medulla_rdf::mapping::turtle_refusal("data_graph", data.turtle, &error)
            })
            .and_then(stamp_authored_surface);
    }
    let triples = medulla_rdf::mapping::export_triples(core, graph_name)
        .map_err(|error| format!("ShaclValidate: export live graph: {error}"))?;
    let mut graph = medulla_rdf::oxrdf::Graph::new();
    for triple in &triples {
        graph.insert(triple);
    }
    Ok(graph)
}

/// An inline data graph with the engine's connector-surface stamps added
/// (MEDULLA-TYPED-PACKS-R102.8): the shapes ask for the stamped identity of a
/// tool, and an author never writes it, so the data is checked in the form the
/// projection would store. A graph that authors a stamped property is refused.
/// A graph with no connector-surface node is returned as it came.
#[cfg(feature = "shacl")]
fn stamp_authored_surface(
    graph: medulla_rdf::oxrdf::Graph,
) -> Result<medulla_rdf::oxrdf::Graph, String> {
    let authored: Vec<_> = graph.iter().map(|triple| triple.into_owned()).collect();
    let stamped =
        medulla_persistence_catalog_ledgers::connector_pack::surface_stamp::stamp_authored(
            authored,
        )
        .map_err(|refusal| format!("{refusal} (ShaclValidate)"))?;
    let mut out = medulla_rdf::oxrdf::Graph::new();
    for triple in &stamped {
        out.insert(triple);
    }
    Ok(out)
}

/// The `ShaclValidate` wire body of an engine SHACL report.
#[cfg(feature = "shacl")]
fn shacl_report_wire(
    report: medulla_shacl::ValidationReport,
    schema_digests: Vec<String>,
    composed_digest: Option<String>,
) -> medulla_query_types::rdf_report::ShaclValidationReport {
    use medulla_query_types::rdf_report::{
        ShaclSeverity, ShaclValidationReport, ShaclValidationResult,
    };
    let results = report
        .results
        .into_iter()
        .map(|result| ShaclValidationResult {
            focus_node: result.focus_node,
            path: result.path,
            value: result.value,
            source_shape: result.source_shape,
            constraint_component: result.constraint_component,
            message: result.message,
            severity: match result.severity {
                medulla_shacl::Severity::Violation => ShaclSeverity::Violation,
                medulla_shacl::Severity::Warning => ShaclSeverity::Warning,
                medulla_shacl::Severity::Info => ShaclSeverity::Info,
            },
        })
        .collect();
    ShaclValidationReport {
        schema_digests,
        composed_digest,
        conforms: report.conforms,
        results,
    }
}

/// Validate the request graph (or an inline `data_graph` Turtle document) against a
/// **ShExJ** `schema` for a `shape_map` (`[node_iri, shape_label]` pairs) (CONCEPT:MEDULLA-KG.compute.concept-2),
/// returning a `Json` `ShexReport`. Read-only: an empty `data_graph` exports the LIVE
/// graph's RDF (the same triples `GetRdf` serializes) and validates that.
#[cfg(feature = "shex")]
pub(super) async fn handle_shex_validate(
    req_id: u64,
    graph_name: &str,
    core: &Arc<GraphCore>,
    schema: String,
    data_graph: String,
    shape_map: Vec<[String; 2]>,
) -> Response {
    let schema = match medulla_shex::Schema::from_shexj(&schema) {
        Ok(s) => s,
        Err(e) => {
            return Response::err(
                req_id,
                format!("INVALID_ARGUMENT: ShexValidate: bad schema: {e}"),
            )
        }
    };
    // Data graph: an inline Turtle document, else the live graph's exported RDF.
    let data = if data_graph.trim().is_empty() {
        let exported = medulla_rdf::mapping::export_triples(core, graph_name);
        match exported {
            Ok(triples) => {
                let mut g = medulla_rdf::oxrdf::Graph::new();
                for t in &triples {
                    g.insert(t);
                }
                g
            }
            Err(e) => {
                return Response::err(
                    req_id,
                    format!("INVALID_ARGUMENT: ShexValidate: export live graph: {e}"),
                )
            }
        }
    } else {
        match medulla_shex::graph_from_turtle(&data_graph) {
            Ok(g) => g,
            Err(e) => {
                let fault = medulla_rdf::mapping::turtle_fault(&data_graph, &e);
                return Response::err(
                    req_id,
                    format!("INVALID_ARGUMENT: ShexValidate: bad data graph: {fault}"),
                );
            }
        }
    };
    let pairs: Vec<(&str, &str)> = shape_map
        .iter()
        .map(|p| (p[0].as_str(), p[1].as_str()))
        .collect();
    let map = medulla_shex::ShapeMap::from_iri_pairs(&pairs);
    let report = medulla_shex::validate(&schema, &data, &map);
    Response::ok(
        req_id,
        ResultPayload::of::<
            medulla_protocol_types_result_contract::result_contract::reasoning::ShexValidate,
        >(shex_report_wire(report)),
    )
}

/// The `ShexValidate` wire body of an engine ShEx report.
#[cfg(feature = "shex")]
fn shex_report_wire(
    report: medulla_shex::ShexReport,
) -> medulla_query_types::rdf_report::ShexValidationReport {
    use medulla_query_types::rdf_report::{ShexNodeResult, ShexValidationReport};
    let results = report
        .results
        .into_iter()
        .map(|result| ShexNodeResult {
            node: result.node,
            shape: result.shape,
            conforms: result.conforms,
            reason: result.reason,
        })
        .collect();
    ShexValidationReport {
        conforms: report.conforms,
        results,
    }
}

#[cfg(all(test, feature = "shacl"))]
mod tests {
    use super::*;

    const SHAPES: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n\
                          @prefix ex: <http://example/> .\n\
                          ex:Named a sh:NodeShape ; sh:targetClass ex:Person ;\n\
                          sh:property [ sh:path ex:name ; sh:minCount 1 ] .\n";
    const DATA: &str = "@prefix ex: <http://example/> .\n\
                        ex:alice a ex:Person ; ex:name \"Alice\" .\n\
                        ex:bob a ex:Person ; ex:age \"3\" .\n";

    fn stored(name: &str, turtle: &str) -> StoredGraph {
        let core = Arc::new(GraphCore::new());
        let mut iris = medulla_rdf::mapping::IriStore::default();
        medulla_rdf::mapping::load_triples(
            &core,
            &mut iris,
            name,
            medulla_rdf::mapping::parse_turtle(turtle).unwrap(),
        )
        .unwrap();
        StoredGraph {
            name: name.to_string(),
            core,
        }
    }

    fn report_json(response: Response) -> serde_json::Value {
        assert!(response.error.is_none(), "{:?}", response.error);
        match response.result {
            Some(ResultPayload::Json(mut report)) => {
                // Every parsed document gets fresh blank-node identities, so the label of an
                // anonymous source shape differs per document; the report equality is over
                // the verdicts, with each blank-node label read as one placeholder.
                for result in report["results"].as_array_mut().into_iter().flatten() {
                    if result["source_shape"]
                        .as_str()
                        .is_some_and(|shape| shape.starts_with("_:"))
                    {
                        result["source_shape"] = serde_json::json!("_:anonymous");
                    }
                }
                report
            }
            other => panic!("expected a validation report, got {other:?}"),
        }
    }

    fn flags(turtle: bool, triples: bool, stored: bool) -> ShaclSourceFlags {
        ShaclSourceFlags {
            turtle,
            triples,
            stored,
        }
    }

    // spec: MEDULLA-FEDERATED-QUERY-R753.1
    #[tokio::test]
    async fn stored_and_inline_sources_give_equal_reports_and_bad_combinations_refuse() {
        let data = stored("data", DATA);
        let shapes = stored("shapes", SHAPES);
        let live = Arc::new(GraphCore::new());

        let inline = handle_shacl_validate(
            1,
            "g",
            &live,
            Some(SHAPES.to_string()),
            None,
            ShaclData {
                turtle: DATA,
                triples: None,
                stored: None,
            },
        )
        .await;
        let by_name = handle_shacl_validate(
            1,
            "g",
            &live,
            None,
            Some(&shapes),
            ShaclData {
                turtle: "",
                triples: None,
                stored: Some(&data),
            },
        )
        .await;
        let inline = report_json(inline);
        assert_eq!(inline["conforms"], false);
        assert_eq!(inline["results"].as_array().unwrap().len(), 1);
        assert_eq!(inline, report_json(by_name));

        for refused in [
            check_sources(None, None, &flags(true, false, true)),
            check_sources(None, None, &flags(false, true, true)),
            check_sources(None, None, &flags(true, true, false)),
            check_sources(Some(SHAPES), Some("shapes"), &flags(false, false, false)),
        ] {
            assert!(refused.unwrap_err().starts_with("INVALID_ARGUMENT"));
        }
        assert!(check_sources(Some(" "), Some("shapes"), &flags(false, false, true)).is_ok());
        assert!(check_sources(None, None, &flags(false, false, false)).is_ok());

        let too_large = stored_graph_to_rdf(&data, 1).unwrap_err();
        assert!(too_large.starts_with("RDF_BODY_TOO_LARGE"), "{too_large}");
        assert!(stored_graph_to_rdf(&data, 10_000).is_ok());
    }
}

#[cfg(all(test, feature = "shacl"))]
mod graph_schema_shapes_tests {
    use std::sync::Arc;

    use super::*;
    use medulla_graph_schema_sources::GraphSchemaSource;
    use medulla_graph_schema_sources::SchemaSourceOrigin;

    #[test]
    fn omitted_and_empty_shapes_use_the_same_composed_graph_schema() {
        let core = GraphCore::new();
        let omitted = load_shacl_shapes(&core, None).unwrap();
        let empty = load_shacl_shapes(&core, Some(" \n\t")).unwrap();

        assert!(!omitted.graph.is_empty());
        assert_eq!(omitted.graph.len(), empty.graph.len());
        assert!(omitted
            .graph
            .iter()
            .all(|triple| empty.graph.contains(triple)));
        assert_eq!(omitted.schema_digests, empty.schema_digests);
        assert_eq!(omitted.composed_digest, empty.composed_digest);
    }

    #[test]
    fn explicit_shapes_remain_an_ad_hoc_validation_graph() {
        let core = GraphCore::new();
        let explicit = load_shacl_shapes(
            &core,
            Some(
                "@prefix sh: <http://www.w3.org/ns/shacl#> .\n\
                 @prefix ex: <http://example/> .\n\
                 ex:Only a sh:NodeShape ; sh:targetClass ex:Thing .\n",
            ),
        )
        .unwrap();

        assert_eq!(explicit.graph.len(), 2);
        assert!(explicit.schema_digests.is_empty());
        assert_eq!(explicit.composed_digest, None);
    }

    #[test]
    fn validation_receipt_pins_the_snapshot_even_when_live_schema_changes() {
        let live = GraphCore::new();
        let snapshot = live.fork();
        let loaded = load_shacl_shapes(&snapshot, None).unwrap();
        let used_digest = loaded.composed_digest.clone().unwrap();

        let mut updated = (*live.schema_sources()).clone();
        updated
            .attach_dynamic(
                "admin:race".to_string(),
                GraphSchemaSource::new(
                    SchemaSourceOrigin::Admin {
                        name: "race".to_string(),
                    },
                    Some(Arc::from(
                        "@prefix sh: <http://www.w3.org/ns/shacl#> .\n\
                         @prefix ex: <http://example/> .\n\
                         ex:Race a sh:NodeShape ; sh:targetClass ex:RaceTarget .\n",
                    )),
                    None,
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        live.install_schema_sources(Arc::new(updated));
        let later_digest = live.schema_sources().composed_digest().to_hex();

        let report =
            medulla_shacl::validate(&loaded.graph, &medulla_rdf::oxrdf::Graph::new()).unwrap();
        let receipt = shacl_report_wire(report, loaded.schema_digests, loaded.composed_digest);
        assert_ne!(used_digest, later_digest);
        assert_eq!(
            receipt.composed_digest.as_deref(),
            Some(used_digest.as_str())
        );
        assert!(!receipt.schema_digests.is_empty());
        assert!(receipt
            .schema_digests
            .iter()
            .all(|digest| digest.len() == 64));
    }
}

/// EH-196 — a `VALIDATE SHAPE` stage with no `USING` document validates against the
/// graph's committed GraphSchema shapes through [`ServedShapes`].
#[cfg(all(test, feature = "shacl", feature = "owl-plan"))]
mod served_shapes_tests {
    use std::sync::Arc;

    use medulla_query_types::wire::{Op, Plan, ShapeKeep};

    use super::*;
    use medulla_graph_schema_sources::GraphSchemaSource;
    use medulla_graph_schema_sources::SchemaSourceOrigin;

    const SHAPES: &str = "@prefix sh: <http://www.w3.org/ns/shacl#> .\n\
                          @prefix ex: <http://example/> .\n\
                          ex:Named a sh:NodeShape ;\n\
                          sh:property [ sh:path ex:name ; sh:minCount 1 ] .\n";

    fn people_with_schema() -> GraphCore {
        let core = GraphCore::new();
        let data = "@prefix ex: <http://example/> .\n\
                    ex:alice a ex:Person ; ex:name \"Alice\" .\n\
                    ex:bob a ex:Person ; ex:age \"3\" .\n";
        let mut iris = medulla_rdf::mapping::IriStore::default();
        medulla_rdf::mapping::load_triples(
            &core,
            &mut iris,
            "g",
            medulla_rdf::mapping::parse_turtle(data).unwrap(),
        )
        .unwrap();
        let mut sources = (*core.schema_sources()).clone();
        sources
            .attach_dynamic(
                "admin:named".to_string(),
                GraphSchemaSource::new(
                    SchemaSourceOrigin::Admin {
                        name: "named".to_string(),
                    },
                    Some(Arc::from(SHAPES)),
                    None,
                    0,
                )
                .unwrap(),
            )
            .unwrap();
        core.install_schema_sources(Arc::new(sources));
        core
    }

    // spec: MEDULLA-FEDERATED-QUERY-R005
    #[test]
    fn a_stage_without_using_validates_against_the_graph_schema_shapes() {
        let core = people_with_schema();
        let view = core.analysis_snapshot();
        let semantic = medulla_semantic_index::semantic::SemanticStore::new();
        let shapes = ServedShapes::new(&core);
        let ctx = medulla_exec_incremental::exec::PlanCtx::new(&view, &semantic)
            .with_shape_source(&shapes);
        let plan = Plan::new(vec![
            Op::SparqlBgp {
                query: "SELECT ?p WHERE { ?p a <http://example/Person> }".into(),
                var: "p".into(),
            },
            Op::ValidateShape {
                shape: "<http://example/Named>".into(),
                shapes: String::new(),
                projection_base: String::new(),
                keep: ShapeKeep::Violating,
                fail_on_fatal: false,
            },
        ]);
        let rows = medulla_exec::exec::execute(&plan, &ctx).unwrap();
        let ids: Vec<&str> = rows.rows().iter().map(|row| row.id.as_str()).collect();
        assert_eq!(ids, vec!["<http://example/bob>"]);
    }
}
