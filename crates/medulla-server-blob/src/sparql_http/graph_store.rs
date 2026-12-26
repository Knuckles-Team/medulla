//! Graph Store HTTP routing and RDF conversion helpers.

use std::collections::HashMap;
use std::sync::Arc;

use medulla_graph_core::graph::GraphCore;
use medulla_server_api::state::ServerState;
use medulla_server_request_context::http1::HttpMessage;

use super::reader::{ReadableGraph, Reader};
use super::{choose_ct, parse_form, percent_decode, signed_request, DEFAULT_GRAPH_ENV};
use medulla_rdf_update::graph_media::{serialize_graph, GRAPH_MEDIA_TYPES as GRAPH_FORMS};
use medulla_server_api::api::dispatch_support::SPARQL_HTTP_UPDATE_EVENT;

/// W3C SPARQL 1.1 Graph Store HTTP Protocol: route reads and signed writes for one graph.
pub(super) async fn handle_graph_store(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    bearer: &Option<medulla_server_authentication::auth::BearerCredential>,
    req: &HttpMessage,
    path: &str,
    query_string: &str,
) -> (&'static str, &'static str, String) {
    let params = parse_form(query_string);
    let Some(graph) = gsp_target(path, &params) else {
        return (
            "400 Bad Request",
            "text/plain",
            "graph store protocol: name the graph via /rdf-graphs/service?graph=<iri> \
             (or ?default) or /rdf-graphs/<name>"
                .to_string(),
        );
    };

    match req.method.as_str() {
        "GET" | "HEAD" => graph_read(state, bearer.as_ref(), req, &params, graph).await,
        "PUT" | "POST" => graph_write(state, req, graph).await,
        "DELETE" => graph_delete(state, req, graph).await,
        _ => (
            "405 Method Not Allowed",
            "text/plain",
            "graph store protocol: use GET/PUT/POST/DELETE/HEAD".to_string(),
        ),
    }
}

async fn graph_read(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    bearer: Option<&medulla_server_authentication::auth::BearerCredential>,
    req: &HttpMessage,
    params: &HashMap<String, String>,
    graph: String,
) -> (&'static str, &'static str, String) {
    // A graph read has no per-request envelope to verify (the writes below carry a signed one),
    // so its sender is the one of the SPARQL query leg. MEDULLA-FEDERATED-QUERY-R740.6, R740.7.
    let server = state.read().await.context.clone();
    let Some(reader) = Reader::of(
        &server,
        bearer,
        req.header("authorization"),
        "graph-store-http-client",
    ) else {
        medulla_kernel::metrics::process().access_denied();
        return (
            "403 Forbidden",
            "text/plain",
            "ACCESS_DENIED: Graph Store HTTP GET/HEAD requires a valid \
             Authorization: Bearer <token> (static secret or JWT) credential"
                .to_string(),
        );
    };
    let open = match open_for(state, &reader, &graph).await {
        Ok(open) => open,
        Err(refusal) => return ("503 Service Unavailable", "text/plain", refusal),
    };
    let Some(readable) = open else {
        return (
            "404 Not Found",
            "text/plain",
            format!("no such graph: {graph}"),
        );
    };
    let ct = choose_ct(
        req.header("accept"),
        params
            .get("output")
            .or_else(|| params.get("format"))
            .map(|s| s.as_str()),
        GRAPH_FORMS,
    );
    let head_only = req.method == "HEAD";
    let out = medulla_kernel::kernel::dispatch_support::spawn_blocking(move || {
        let triples = export_graph(&readable.rows(), &graph)?;
        serialize_graph(ct, &triples)
    })
    .await;
    match out {
        Ok(Ok(body)) => ("200 OK", ct, if head_only { String::new() } else { body }),
        Ok(Err(e)) => ("500 Internal Server Error", "text/plain", e),
        Err(e) => (
            "500 Internal Server Error",
            "text/plain",
            format!("compute task failed: {e}"),
        ),
    }
}

/// The graph as `reader` may see it; `None` when there is none it may read.
async fn open_for(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    reader: &Reader,
    graph: &str,
) -> Result<Option<ReadableGraph>, String> {
    if !reader.may_read(&*state.read().await, graph) {
        return Ok(None);
    }
    let _open =
        medulla_server_api::api::reentry::open_graphs(state, vec![graph.to_string()]).await?;
    reader.open(&*state.read().await, graph)
}

async fn graph_write(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    req: &HttpMessage,
    graph: String,
) -> (&'static str, &'static str, String) {
    // PUT replaces the graph and POST merges into it; both build their update text with
    // the one function the served `RDF_GRAPH_WRITE_EVENT` uses (MEDULLA-FEDERATED-QUERY-R740.3).
    let mode = if req.method == "PUT" {
        RdfWriteMode::Replace
    } else {
        RdfWriteMode::Merge
    };
    // An inline body over its bound refuses before it is parsed (MEDULLA-FEDERATED-QUERY-R747.4).
    if let Err(message) = medulla_server_api::rdf_body_bound::check_inline_body(
        "graph-store write",
        req.body.len(),
        medulla_server_api::rdf_body_bound::STAGE_ALTERNATIVE,
    ) {
        return ("413 Content Too Large", "text/plain", message);
    }
    let query = match rdf_graph_write_update(req.header("content-type"), &req.text(), &graph, mode)
    {
        Ok(query) => query,
        Err(refusal) => return (refusal.http_status(), "text/plain", refusal.message()),
    };
    let created = !state.read().await.registry.exists(&graph);
    let method = medulla_protocol_types::protocol::Method::ApplyMutation {
        event_type: SPARQL_HTTP_UPDATE_EVENT.to_string(),
        query,
        idempotency_key: None,
    };
    let request = match signed_request(req, graph, method) {
        Ok(request) => request,
        Err(error) => return ("401 Unauthorized", "text/plain", error),
    };
    let response = medulla_server_api::api::reentry::dispatch(state, request).await;
    mutation_response(response.error, created)
}

async fn graph_delete(
    state: &Arc<tokio::sync::RwLock<ServerState>>,
    req: &HttpMessage,
    graph: String,
) -> (&'static str, &'static str, String) {
    if !state.read().await.registry.exists(&graph) {
        return (
            "404 Not Found",
            "text/plain",
            format!("no such graph: {graph}"),
        );
    }
    let method = medulla_protocol_types::protocol::Method::ApplyMutation {
        event_type: SPARQL_HTTP_UPDATE_EVENT.to_string(),
        query: "CLEAR DEFAULT".to_string(),
        idempotency_key: None,
    };
    let request = match signed_request(req, graph, method) {
        Ok(request) => request,
        Err(error) => return ("401 Unauthorized", "text/plain", error),
    };
    let response = medulla_server_api::api::reentry::dispatch(state, request).await;
    mutation_response(response.error, false)
}

fn mutation_response(error: Option<String>, created: bool) -> (&'static str, &'static str, String) {
    match error {
        None if created => ("201 Created", "text/plain", String::new()),
        None => ("204 No Content", "text/plain", String::new()),
        Some(error) if error.starts_with("ACCESS_DENIED") => ("403 Forbidden", "text/plain", error),
        Some(error) => ("400 Bad Request", "text/plain", error),
    }
}

/// Resolve the Graph Store target from indirect query or direct path naming.
pub(super) fn gsp_target(path: &str, params: &HashMap<String, String>) -> Option<String> {
    if path == "/rdf-graphs/service" || path == "/rdf-graphs/service/" {
        if params.contains_key("default") {
            return Some(gsp_default_graph());
        }
        return params.get("graph").filter(|g| !g.is_empty()).cloned();
    }
    let name = path.strip_prefix("/rdf-graphs/")?;
    if name.is_empty() {
        return None;
    }
    // A path segment is not a form field: a literal `+` stays a `+` (it is `%20` that is a space).
    Some(percent_decode(&name.replace('+', "%2B")))
}

pub(super) fn gsp_default_graph() -> String {
    std::env::var(DEFAULT_GRAPH_ENV).unwrap_or_else(|_| "__commons__".to_string())
}

/// Longest graph name, in bytes, a served graph write or read may address
/// (MEDULLA-FEDERATED-QUERY-R740.5).
pub const GRAPH_NAME_MAX_BYTES: usize = 2048;

/// Most triples one graph write may hold (MEDULLA-FEDERATED-QUERY-R740.1).
pub const RDF_BODY_MAX_TRIPLES: usize = 1_000_000;

/// Why a graph write body was refused (MEDULLA-FEDERATED-QUERY-R740.1). Every refusal
/// leaves the store unchanged: the body is parsed before any update is planned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RdfBodyRefusal {
    /// The media type is none of the six the engine reads.
    MediaTypeUnsupported {
        /// The media type as sent, parameters removed.
        media_type: String,
    },
    /// The body does not parse as its media type.
    ParseFailed {
        /// The parser's error text.
        detail: String,
    },
    /// A quad names a graph other than the default graph and the target graph.
    DatasetGraphMismatch,
    /// The body holds more than [`RDF_BODY_MAX_TRIPLES`] triples.
    BodyTooLarge,
    /// The `graph` field of a served graph write is empty, longer than
    /// [`GRAPH_NAME_MAX_BYTES`] or holds a control character
    /// (MEDULLA-FEDERATED-QUERY-R740.5).
    GraphInvalid {
        /// What is wrong with the name.
        detail: String,
    },
}

impl RdfBodyRefusal {
    /// The wire code of the refusal.
    pub fn code(&self) -> &'static str {
        use medulla_method_contract::contract::ServerErrorCode as Code;
        match self {
            Self::MediaTypeUnsupported { .. } => Code::RdfMediaTypeUnsupported,
            Self::ParseFailed { .. } => Code::RdfParseFailed,
            Self::DatasetGraphMismatch => Code::RdfDatasetGraphMismatch,
            Self::BodyTooLarge => Code::RdfBodyTooLarge,
            Self::GraphInvalid { .. } => return "INVALID_ARGUMENT",
        }
        .as_str()
    }

    /// The HTTP status line of the refusal on the graph-store route.
    pub fn http_status(&self) -> &'static str {
        match self {
            Self::MediaTypeUnsupported { .. } => "415 Unsupported Media Type",
            Self::ParseFailed { .. } => "400 Bad Request",
            Self::DatasetGraphMismatch => "422 Unprocessable Entity",
            Self::BodyTooLarge => "413 Content Too Large",
            Self::GraphInvalid { .. } => "400 Bad Request",
        }
    }

    /// The error text `CODE: detail`; it names no triple of the body.
    pub fn message(&self) -> String {
        let detail = match self {
            Self::MediaTypeUnsupported { media_type } => {
                format!("media type `{media_type}` is not one of the six RDF media types")
            }
            Self::ParseFailed { detail } => detail.clone(),
            Self::DatasetGraphMismatch => {
                "a quad names a graph other than the default graph and the target graph".into()
            }
            Self::BodyTooLarge => {
                format!("the body holds more than {RDF_BODY_MAX_TRIPLES} triples")
            }
            Self::GraphInvalid { detail } => detail.clone(),
        };
        format!("{}: {detail}", self.code())
    }
}

/// The media type of a `Content-Type` value: parameters removed, lower case.
fn media_type_essence(content_type: &str) -> String {
    content_type
        .split(';')
        .next()
        .unwrap_or_default()
        .trim()
        .to_ascii_lowercase()
}

/// The triples of the quads that name the default graph or `graph`; any other graph name
/// is a mismatch.
fn quads_in_graph(
    quads: Vec<medulla_rdf::oxrdf::Quad>,
    graph: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, RdfBodyRefusal> {
    use medulla_rdf::oxrdf::{GraphName, Triple};
    let mut triples = Vec::with_capacity(quads.len());
    for quad in quads {
        match &quad.graph_name {
            GraphName::DefaultGraph => {}
            GraphName::NamedNode(name) if name.as_str() == graph => {}
            _ => return Err(RdfBodyRefusal::DatasetGraphMismatch),
        }
        triples.push(Triple::new(quad.subject, quad.predicate, quad.object));
    }
    Ok(triples)
}

fn parse_failed(error: String) -> RdfBodyRefusal {
    RdfBodyRefusal::ParseFailed { detail: error }
}

/// Parse one graph write body by its exact media type (MEDULLA-FEDERATED-QUERY-R740.1).
///
/// The parser is chosen from the media type with its parameters removed: N-Triples,
/// Turtle, N-Quads, TriG, JSON-LD and, with the `rdf-xml` feature, RDF/XML. A quad
/// parser returns triples only when every quad names the default graph or `graph`.
pub fn parse_rdf_body(
    content_type: &str,
    body: &str,
    graph: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, RdfBodyRefusal> {
    use medulla_rdf::mapping;
    let media_type = media_type_essence(content_type);
    let triples = match media_type.as_str() {
        "application/n-triples" => mapping::parse_ntriples(body).map_err(parse_failed)?,
        "text/turtle" => {
            mapping::parse_turtle_bounded(body, RDF_BODY_MAX_TRIPLES).map_err(|error| {
                if error.contains("exceeds maximum") {
                    RdfBodyRefusal::BodyTooLarge
                } else {
                    parse_failed(error)
                }
            })?
        }
        "application/n-quads" => {
            quads_in_graph(mapping::parse_nquads(body).map_err(parse_failed)?, graph)?
        }
        "application/trig" => {
            quads_in_graph(mapping::parse_trig(body).map_err(parse_failed)?, graph)?
        }
        "application/ld+json" => quads_in_graph(
            medulla_rdf_update::jsonld::from_jsonld(body).map_err(parse_failed)?,
            graph,
        )?,
        #[cfg(feature = "rdf-xml")]
        "application/rdf+xml" => mapping::parse_rdfxml(body).map_err(parse_failed)?,
        _ => return Err(RdfBodyRefusal::MediaTypeUnsupported { media_type }),
    };
    if triples.len() > RDF_BODY_MAX_TRIPLES {
        return Err(RdfBodyRefusal::BodyTooLarge);
    }
    Ok(triples)
}

/// How a graph write treats the triples already in the graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RdfWriteMode {
    /// Clear the graph, then insert the body (HTTP `PUT`).
    Replace,
    /// Insert the body next to what the graph holds (HTTP `POST`).
    Merge,
    /// Clear the graph and take no body (HTTP `DELETE`; MEDULLA-FEDERATED-QUERY-R740.5).
    Delete,
}

/// The update text of one graph write: the one function behind both the graph-store route
/// and the served `RDF_GRAPH_WRITE_EVENT` (MEDULLA-FEDERATED-QUERY-R740.3). The text
/// commits through the one SPARQL update coordinator.
pub fn rdf_graph_write_update(
    content_type: &str,
    body: &str,
    graph: &str,
    mode: RdfWriteMode,
) -> Result<String, RdfBodyRefusal> {
    let triples = parse_rdf_body(content_type, body, graph)?;
    let ntriples = medulla_rdf::mapping::to_ntriples(&triples).map_err(parse_failed)?;
    Ok(match mode {
        RdfWriteMode::Replace => format!("CLEAR DEFAULT; INSERT DATA {{\n{ntriples}}}"),
        RdfWriteMode::Merge => format!("INSERT DATA {{\n{ntriples}}}"),
        RdfWriteMode::Delete => "CLEAR DEFAULT".to_string(),
    })
}

/// A graph name a served graph write or read may address: non-empty, at most
/// [`GRAPH_NAME_MAX_BYTES`] bytes, no control character. The name is kept byte for byte, so a
/// `#` and percent-encoded bytes belong to it (MEDULLA-FEDERATED-QUERY-R740.5).
pub fn validate_graph_name(graph: &str) -> Result<(), RdfBodyRefusal> {
    let detail = if graph.is_empty() {
        "the graph name is empty"
    } else if graph.len() > GRAPH_NAME_MAX_BYTES {
        "the graph name is longer than 2048 bytes"
    } else if graph.chars().any(char::is_control) {
        "the graph name holds a control character"
    } else {
        return Ok(());
    };
    Err(RdfBodyRefusal::GraphInvalid {
        detail: detail.to_string(),
    })
}

/// One `RDF_GRAPH_WRITE_EVENT` resolved: the graph it targets, what it does there and the
/// update text that commits it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RdfGraphWrite {
    /// The target graph: the envelope's `graph`, else the request graph.
    pub graph: String,
    /// `replace`, `merge` or `delete`.
    pub mode: RdfWriteMode,
    /// The SPARQL update text that commits the write.
    pub update: String,
}

/// Resolve one `RDF_GRAPH_WRITE_EVENT`: its `query` is one JSON object
/// `{media_type, mode, body, graph?}` with `mode` `replace`, `merge` or `delete`
/// (MEDULLA-FEDERATED-QUERY-R740.3, R740.5). An envelope that is not that object refuses
/// `RDF_PARSE_FAILED`; a `delete` needs neither `media_type` nor `body`.
pub fn rdf_graph_write_event(
    query: &str,
    request_graph: &str,
) -> Result<RdfGraphWrite, RdfBodyRefusal> {
    let envelope: serde_json::Value = serde_json::from_str(query)
        .map_err(|error| parse_failed(format!("the write envelope is not JSON: {error}")))?;
    let field = |name: &str| {
        envelope
            .get(name)
            .and_then(serde_json::Value::as_str)
            .ok_or_else(|| parse_failed(format!("the write envelope has no string `{name}`")))
    };
    let graph = match envelope.get("graph") {
        None | Some(serde_json::Value::Null) => request_graph.to_string(),
        Some(serde_json::Value::String(graph)) => {
            validate_graph_name(graph)?;
            graph.clone()
        }
        Some(_) => {
            return Err(parse_failed(
                "the write envelope `graph` is not a string".into(),
            ))
        }
    };
    let mode = match field("mode")? {
        "replace" => RdfWriteMode::Replace,
        "merge" => RdfWriteMode::Merge,
        "delete" => RdfWriteMode::Delete,
        other => {
            return Err(parse_failed(format!(
                "the write mode `{other}` is none of `replace`, `merge` and `delete`"
            )))
        }
    };
    let update = match mode {
        RdfWriteMode::Delete => "CLEAR DEFAULT".to_string(),
        _ => rdf_graph_write_update(field("media_type")?, field("body")?, &graph, mode)?,
    };
    Ok(RdfGraphWrite {
        graph,
        mode,
        update,
    })
}

/// The update text of one `RDF_GRAPH_WRITE_EVENT` against `graph`; see [`rdf_graph_write_event`].
pub fn rdf_graph_write_event_update(query: &str, graph: &str) -> Result<String, RdfBodyRefusal> {
    rdf_graph_write_event(query, graph).map(|write| write.update)
}

pub(super) fn export_graph(
    core: &GraphCore,
    name: &str,
) -> Result<Vec<medulla_rdf::oxrdf::Triple>, String> {
    medulla_rdf::mapping::export_triples(core, name)
}
