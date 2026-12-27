use super::*;
use medulla_types::query_bounds::admit_triple_terms;

/// Drain one oxrdf streaming parser into an owned vector, naming the syntax in every
/// error it reports.
///
/// The concrete-syntax readers differ only in their parser and that name; keeping the
/// drain here means a new syntax cannot report its errors in a different shape.
fn collect_parsed<T, E: std::fmt::Display>(
    syntax: &str,
    parsed: impl IntoIterator<Item = Result<T, E>>,
) -> Result<Vec<T>, String> {
    parsed
        .into_iter()
        .map(|item| item.map_err(|error| format!("{syntax} parse: {error}")))
        .collect()
}

/// How the refusal of a text with too many triples begins.
const TOO_MANY_TRIPLES: &str = "turtle exceeds maximum of ";

/// What a caller is told about `document`, a Turtle text of its request that a parser refused with
/// `error`: the line and the column of the first fault and nothing of the text. An `error` that is
/// about a limit stays as it is.
pub fn turtle_fault(document: &str, error: &str) -> String {
    use medulla_types_contract::contract::ServerErrorCode;
    let limits = [ServerErrorCode::QueryTooComplex.as_str(), TOO_MANY_TRIPLES];
    if limits.iter().any(|limit| error.starts_with(limit)) {
        return error.to_string();
    }
    let fault = TurtleParser::new()
        .for_slice(document.as_bytes())
        .find_map(Result::err);
    fault.map_or_else(
        || error.to_string(),
        |fault| {
            let place = fault.location().start;
            format!(
                "not Turtle at line {}, column {}",
                place.line + 1,
                place.column + 1
            )
        },
    )
}

/// The refusal `TURTLE_INVALID` of `part`, a Turtle text of a request, with [`turtle_fault`]. A
/// text that is too complex keeps its own refusal.
pub fn turtle_refusal(part: &str, document: &str, error: &str) -> String {
    use medulla_types_contract::contract::ServerErrorCode;
    let fault = turtle_fault(document, error);
    if fault.starts_with(ServerErrorCode::QueryTooComplex.as_str()) {
        return fault;
    }
    let code = ServerErrorCode::TurtleInvalid.as_str();
    format!("{code}: {part}: {fault}")
}

/// Parse `document`, the Turtle text a request gives as `part`; the refusal is that of
/// [`turtle_refusal`] (MEDULLA-TYPED-PACKS-R809.1).
pub fn parse_request_turtle(part: &str, document: &str) -> Result<Vec<Triple>, String> {
    parse_turtle(document).map_err(|error| turtle_refusal(part, document, &error))
}

/// Parse Turtle with fresh blank-node identities for this document.
pub fn parse_turtle(doc: &str) -> Result<Vec<Triple>, String> {
    parse_turtle_for_composition(doc).map(scope_document)
}

/// [`parse_turtle`] for a document that may use relative IRIs (`<#Map>`): they resolve
/// against `base` until the document declares its own `@base`.
pub fn parse_turtle_with_base(doc: &str, base: &str) -> Result<Vec<Triple>, String> {
    admit_triple_terms(doc)?;
    let parser = TurtleParser::new()
        .with_base_iri(base)
        .map_err(|error| format!("turtle base IRI: {error}"))?;
    collect_parsed("turtle", parser.for_reader(doc.as_bytes())).map(scope_document)
}

fn scope_document(triples: Vec<Triple>) -> Vec<Triple> {
    let scope = oxrdf::BlankNode::default();
    triples
        .into_iter()
        .map(|triple| scope_turtle_triple(triple, scope.as_str()))
        .collect()
}

/// Read one member before the caller applies its own document-local namespace.
/// Preserves source labels for existing catalog identities. Never union these
/// triples without first scoping their blank nodes to the owning document.
pub fn parse_turtle_for_composition(doc: &str) -> Result<Vec<Triple>, String> {
    admit_triple_terms(doc)?;
    collect_parsed("turtle", TurtleParser::new().for_reader(doc.as_bytes()))
}

fn scope_turtle_triple(mut triple: Triple, scope: &str) -> Triple {
    if let oxrdf::NamedOrBlankNode::BlankNode(node) = triple.subject {
        triple.subject = scoped_turtle_node(node, scope).into();
    }
    triple.object = match triple.object {
        oxrdf::Term::BlankNode(node) => scoped_turtle_node(node, scope).into(),
        oxrdf::Term::Triple(triple) => {
            oxrdf::Term::Triple(Box::new(scope_turtle_triple(*triple, scope)))
        }
        other => other,
    };
    triple
}

fn scoped_turtle_node(node: oxrdf::BlankNode, scope: &str) -> oxrdf::BlankNode {
    // Hex encodes arbitrary caller scopes without invalid labels or ambiguous joins.
    let prefix: String = scope.bytes().map(|byte| format!("{byte:02x}")).collect();
    oxrdf::BlankNode::new_unchecked(format!("s{prefix}x{}", node.as_str()))
}

/// Parse Turtle while refusing to retain more than `max_triples` emitted triples.
/// The caller must enforce its document byte budget before calling this helper.
pub fn parse_turtle_bounded(doc: &str, max_triples: usize) -> Result<Vec<Triple>, String> {
    admit_triple_terms(doc)?;
    let scope = oxrdf::BlankNode::default();
    let mut triples = Vec::new();
    for (index, triple) in TurtleParser::new().for_reader(doc.as_bytes()).enumerate() {
        let triple = triple.map_err(|error| format!("turtle parse: {error}"))?;
        if index == max_triples {
            return Err(format!("{TOO_MANY_TRIPLES}{max_triples} triples"));
        }
        triples.push(scope_turtle_triple(triple, scope.as_str()));
    }
    Ok(triples)
}

/// Parse an N-Triples document into oxrdf triples.
pub fn parse_ntriples(doc: &str) -> Result<Vec<Triple>, String> {
    admit_triple_terms(doc)?;
    collect_parsed("ntriples", NTriplesParser::new().for_reader(doc.as_bytes()))
}

/// Parse an N-Quads document into oxrdf quads (subject/predicate/object + graph name).
pub fn parse_nquads(doc: &str) -> Result<Vec<Quad>, String> {
    admit_triple_terms(doc)?;
    collect_parsed("nquads", NQuadsParser::new().for_reader(doc.as_bytes()))
}

/// Parse a TriG document into oxrdf quads.
pub fn parse_trig(doc: &str) -> Result<Vec<Quad>, String> {
    admit_triple_terms(doc)?;
    collect_parsed("trig", TriGParser::new().for_reader(doc.as_bytes()))
}

/// Parse an RDF/XML document into oxrdf triples (feature `rdf-xml`).
#[cfg(feature = "rdf-xml")]
pub fn parse_rdfxml(doc: &str) -> Result<Vec<Triple>, String> {
    crate::rdfxml::parse(doc)
}

/// Parse a JSON-LD 1.1 document into oxrdf quads (feature `json-ld`).
#[cfg(feature = "json-ld")]
pub fn parse_jsonld(doc: &str) -> Result<Vec<Quad>, String> {
    use oxjsonld::JsonLdParser;
    collect_parsed("jsonld", JsonLdParser::new().for_slice(doc.as_bytes()))
}

// ── MEDULLA-137: named-graph-aware `from_*` reader surface ────────────────────────────
//
// CONCEPT:MEDULLA-KG.ontology.completes-rdf-concrete-syntax completes the RDF 1.1 concrete-syntax matrix — TriG + N-Quads (quad,
// named-graph-aware) and RDF/XML — alongside Turtle/N-Triples (MEDULLA-050). The writers
// (`to_trig`/`to_nquads`/`to_rdfxml`) sit above; these `from_*` readers give the matrix
// a first-class, uniformly-named reader surface (delegating to the same oxttl/quick-xml
// parsers). Named-graph awareness: `from_trig`/`from_nquads` yield `Quad`s carrying the
// per-statement graph term; RDF/XML is a single-graph syntax so `from_rdfxml` yields
// triples.

/// MEDULLA-137: parse N-Quads into quads (subject/predicate/object + graph term). The
/// canonically-named reader for the `application/n-quads` form.
pub fn from_nquads(doc: &str) -> Result<Vec<Quad>, String> {
    parse_nquads(doc)
}

/// MEDULLA-137: parse TriG (named-graph-aware Turtle) into quads. The canonically-named
/// reader for the `application/trig` form.
pub fn from_trig(doc: &str) -> Result<Vec<Quad>, String> {
    parse_trig(doc)
}

/// MEDULLA-137: parse RDF/XML into triples (a single-graph syntax). The canonically-named
/// reader for the `application/rdf+xml` form (feature `rdf-xml`).
#[cfg(feature = "rdf-xml")]
pub fn from_rdfxml(doc: &str) -> Result<Vec<Triple>, String> {
    parse_rdfxml(doc)
}

#[cfg(test)]
mod bounded_tests {
    use super::*;

    #[test]
    fn bounded_turtle_accepts_the_limit_and_preserves_syntax_errors() {
        let document = "<urn:s> <urn:p> <urn:o> .";
        assert_eq!(
            parse_turtle_bounded(document, 1).unwrap(),
            parse_turtle(document).unwrap()
        );
        assert!(parse_turtle_bounded("", 0).unwrap().is_empty());
        assert!(parse_turtle_bounded(document, 0)
            .unwrap_err()
            .contains("maximum of 0 triples"));
        assert!(parse_turtle_bounded("not Turtle .", 1)
            .unwrap_err()
            .starts_with("turtle parse:"));
    }

    #[test]
    fn bounded_turtle_reports_syntax_errors_at_the_exact_limit() {
        let document = "<urn:s> <urn:p> <urn:o> .\nnot Turtle .";
        assert!(parse_turtle_bounded(document, 1)
            .unwrap_err()
            .starts_with("turtle parse:"));
        assert!(parse_turtle_bounded("not Turtle .", 0)
            .unwrap_err()
            .starts_with("turtle parse:"));
    }

    #[test]
    fn bounded_turtle_refuses_before_draining_the_rest_of_the_document() {
        let document = "<urn:s> <urn:p> <urn:o> .\n<urn:s> <urn:p> <urn:o> .\nnot Turtle .";
        assert!(parse_turtle_bounded(document, 1)
            .unwrap_err()
            .contains("maximum of 1 triples"));
    }
}

#[cfg(test)]
mod request_tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R809.1
    #[test]
    fn a_refused_text_of_a_request_names_the_place_and_nothing_of_the_text() {
        let refused = |text: &str| parse_request_turtle("ontology", text).unwrap_err();
        assert_eq!(
            refused("<urn:a> <urn:b> <urn:c> .\n<urn:a> secret:word 1 ."),
            "TURTLE_INVALID: ontology: not Turtle at line 2, column 9"
        );
        for text in [
            "<a> <b",
            "secret",
            "@prefix secret",
            "<urn:a> <urn:b> \"secret",
        ] {
            let refusal = refused(text);
            assert!(
                refusal.starts_with("TURTLE_INVALID: ontology: not Turtle at line 1, column "),
                "{refusal}"
            );
        }
        let deep = format!("<urn:a> <urn:b> {}", "<<( ".repeat(5_000));
        assert!(refused(&deep).starts_with("QUERY_TOO_COMPLEX"));
        // A text over the limit was not read to its end, so its later faults are not named.
        let long = turtle_refusal("shapes", "secret", "turtle exceeds maximum of 3 triples");
        assert_eq!(
            long,
            "TURTLE_INVALID: shapes: turtle exceeds maximum of 3 triples"
        );
        assert_eq!(parse_request_turtle("ontology", "").unwrap(), []);
    }
}

#[cfg(test)]
mod identity_tests {
    use super::*;

    // spec: MEDULLA-TYPED-PACKS-R093.1
    #[test]
    fn independent_parses_keep_blank_nodes_local_and_references_intact() {
        let doc = "_:b0 <urn:p> _:b0 . [] <urn:p> _:b0 .";
        let first = parse_turtle(doc).unwrap();
        let second = parse_turtle(doc).unwrap();
        let bounded = parse_turtle_bounded(doc, 2).unwrap();
        for triples in [&first, &second, &bounded] {
            assert_eq!(
                triples[0].subject.to_string(),
                triples[0].object.to_string()
            );
            assert_eq!(triples[0].object, triples[1].object);
            assert_ne!(triples[0].subject, triples[1].subject);
        }
        let subjects: std::collections::BTreeSet<_> = first
            .iter()
            .chain(&second)
            .chain(&bounded)
            .map(|triple| triple.subject.to_string())
            .collect();
        assert_eq!(subjects.len(), 6);
    }

    #[test]
    fn composition_preserves_existing_explicit_blank_labels() {
        let doc = "_:b0 <urn:p> _:b0 .";
        let triples = parse_turtle_for_composition(doc).unwrap();
        assert_eq!(triples[0].subject.to_string(), "_:b0");
        assert_eq!(triples[0].object.to_string(), "_:b0");
        assert_eq!(triples, parse_turtle_for_composition(doc).unwrap());
    }
}
