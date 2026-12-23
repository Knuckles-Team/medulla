//! Typed principal metadata admission (MEDULLA-IDENTITY-R023.8 to R023.11).
//!
//! `compile_methods` calls [`admit_all`] on the whole write set before it
//! compiles anything. A node write that carries one of the labels `Preference`,
//! `ClientMetadata` or `InteractionNetwork` is validated as [`TypedMetadata`],
//! its owner is replaced by the verified principal, and the version and
//! provenance keys are stamped. Any other write passes untouched. A refusal
//! happens before any durable write, so nothing is committed.

use std::fmt;

use medulla_protocol_types::protocol::Method;
use medulla_types_contract::contract::ServerErrorCode;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use {
    medulla_identity_types::identity::metadata::TypedMetadata,
    medulla_identity_types::identity::metadata::METADATA_SCHEMA_VERSION,
};

/// The three graph labels of typed principal metadata.
pub const METADATA_LABELS: [&str; 3] = ["Preference", "ClientMetadata", "InteractionNetwork"];

/// The refusal code for a caller that may not write the record.
const ACCESS_DENIED: &str = "ACCESS_DENIED";

/// The ontology the records are admitted under; its digest is stamped on each record.
const SCHEMA_TTL: &str = include_str!("../../../medulla-core/ontology/identity_metadata.ttl");

/// Node keys the caller may never choose: the admission step fills them.
const SERVER_KEYS: [&str; 6] = [
    "owner",
    "owner_tenant",
    "revision",
    "actor",
    "schema_digest",
    "parent_revision",
];

/// The verified caller of one write set.
#[derive(Debug, Clone, Copy)]
pub struct MetadataCaller<'a> {
    /// The verified principal; `None` for an engine-internal write.
    pub principal: Option<&'a str>,
    /// The verified tenant.
    pub tenant: &'a str,
}

/// A refused metadata write: a stable code and a message naming the field path only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetadataRefusal {
    /// The wire code.
    pub code: &'static str,
    /// The message; it holds a field path and no hidden identity.
    pub message: String,
}

impl fmt::Display for MetadataRefusal {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

fn refuse(code: ServerErrorCode, message: impl Into<String>) -> MetadataRefusal {
    MetadataRefusal {
        code: code.as_str(),
        message: message.into(),
    }
}

/// The digest of the schema the records are admitted under (SHA-256, lowercase hex).
pub fn schema_digest() -> String {
    hex::encode(Sha256::digest(SCHEMA_TTL.as_bytes()))
}

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn mentions_label(blob: &[u8]) -> bool {
    METADATA_LABELS
        .iter()
        .any(|label| contains(blob, label.as_bytes()))
}

/// True when `text` names a metadata label as a whole word.
fn text_names_label(text: &str) -> bool {
    METADATA_LABELS.iter().any(|label| {
        text.match_indices(label).any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + label.len()..].chars().next();
            let word = |c: Option<char>| c.is_some_and(|c| c.is_alphanumeric() || c == '_');
            !word(before) && !word(after)
        })
    })
}

/// Whether the RDF document of an `AddTriples` names a metadata label where a label can stand:
/// in a type statement, in a label field or in the name of a resource. The text of any other
/// literal is content and names none (MEDULLA-IDENTITY-R023.17). A document that can not be read
/// is judged by its bare text, so it is never admitted for being unreadable.
#[cfg(feature = "rdf")]
fn dataset_names_label(method: &Method) -> bool {
    use medulla_rdf::mapping::{parse_nquads, parse_ntriples, parse_trig, parse_turtle};
    use medulla_rdf::oxrdf::{Quad, Triple};
    let Method::AddTriples {
        turtle,
        ntriples,
        nquads,
        trig,
        ..
    } = method
    else {
        return false;
    };
    let triples = |text: &str, parse: fn(&str) -> Result<Vec<Triple>, String>| {
        may_name_label(text)
            && parse(text).map_or_else(
                |_| text_names_label(text),
                |read| read.iter().any(rdf_label::in_triple),
            )
    };
    let quads = |text: &str, parse: fn(&str) -> Result<Vec<Quad>, String>| {
        may_name_label(text)
            && parse(text).map_or_else(
                |_| text_names_label(text),
                |read| read.iter().any(rdf_label::in_quad),
            )
    };
    triples(turtle, parse_turtle)
        || triples(ntriples, parse_ntriples)
        || quads(nquads, parse_nquads)
        || quads(trig, parse_trig)
}

/// A build without RDF reads no document: the bare text decides.
#[cfg(not(feature = "rdf"))]
fn dataset_names_label(method: &Method) -> bool {
    statement_text(method).is_some_and(|texts| texts.iter().any(|text| text_names_label(text)))
}

/// Whether reading `text` could yield a metadata label: it holds one, an escape that could spell
/// one, or a namespace that ends inside one (`<urn:x#Pref>` with `p:erence`). Every other
/// document is not parsed a second time.
#[cfg(feature = "rdf")]
fn may_name_label(text: &str) -> bool {
    let bytes = text.as_bytes();
    mentions_label(bytes)
        || text.contains("\\u")
        || text.contains("\\U")
        || text.match_indices('>').any(|(end, _)| {
            METADATA_LABELS.iter().any(|label| {
                (1..label.len()).any(|cut| bytes[..end].ends_with(&label.as_bytes()[..cut]))
            })
        })
}

/// Where a label can stand in an RDF statement.
#[cfg(feature = "rdf")]
mod rdf_label {
    use super::{text_names_label, METADATA_LABELS};
    use medulla_rdf::oxrdf::{GraphName, NamedOrBlankNode, Quad, Term, Triple};

    /// The node keys the engine reads a label from, as the last part of a property name.
    const LABEL_FIELDS: [&str; 4] = ["type", "node_type", "label", "labels"];

    /// The part of an IRI after its last separator.
    fn local_name(iri: &str) -> &str {
        iri.rsplit(['#', '/', ':']).next().unwrap_or(iri)
    }

    fn is_label(name: &str) -> bool {
        METADATA_LABELS.contains(&name)
    }

    fn in_statement(subject: &NamedOrBlankNode, predicate: &str, object: &Term) -> bool {
        let labels = LABEL_FIELDS.contains(&local_name(predicate));
        let object = match object {
            Term::NamedNode(node) if labels => text_names_label(node.as_str()),
            Term::NamedNode(node) => is_label(local_name(node.as_str())),
            Term::Literal(literal) => labels && is_label(literal.value().trim()),
            Term::Triple(quoted) => in_triple(quoted),
            Term::BlankNode(_) => false,
        };
        object
            || is_label(local_name(predicate))
            || matches!(subject, NamedOrBlankNode::NamedNode(node)
                if is_label(local_name(node.as_str())))
    }

    pub(super) fn in_triple(triple: &Triple) -> bool {
        in_statement(&triple.subject, triple.predicate.as_str(), &triple.object)
    }

    pub(super) fn in_quad(quad: &Quad) -> bool {
        in_statement(&quad.subject, quad.predicate.as_str(), &quad.object)
            || matches!(&quad.graph_name, GraphName::NamedNode(node)
                if is_label(local_name(node.as_str())))
    }
}

fn properties_of(method: &mut Method) -> Option<&mut Vec<u8>> {
    match method {
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        }
        | Method::TxnAddNode {
            properties_msgpack, ..
        } => Some(properties_msgpack),
        _ => None,
    }
}

fn node_id_of(method: &Method) -> &str {
    match method {
        Method::AddNode { node_id, .. }
        | Method::CreateNodeIfAbsent { node_id, .. }
        | Method::TxnAddNode { node_id, .. } => node_id,
        _ => "",
    }
}

/// The property blob a node-writing method carries, without taking the method mutably
/// (MEDULLA-DECISION-ENGINE-R173.8 reads it; admission above edits it through
/// [`properties_of`]).
pub(crate) fn properties_blob(method: &Method) -> Option<&[u8]> {
    match method {
        Method::AddNode {
            properties_msgpack, ..
        }
        | Method::CreateNodeIfAbsent {
            properties_msgpack, ..
        }
        | Method::TxnAddNode {
            properties_msgpack, ..
        } => Some(properties_msgpack),
        _ => None,
    }
}

/// The text of a write route whose body is a statement or a document.
pub(crate) fn statement_text(method: &Method) -> Option<Vec<&str>> {
    match method {
        Method::ApplyMutation { query, .. }
        | Method::Sql { query, .. }
        | Method::CypherQuery { query, .. } => Some(vec![query.as_str()]),
        Method::AddTriples {
            turtle,
            ntriples,
            nquads,
            trig,
            ..
        } => Some(vec![
            turtle.as_str(),
            ntriples.as_str(),
            nquads.as_str(),
            trig.as_str(),
        ]),
        _ => None,
    }
}

fn label_of(props: &Map<String, Value>) -> Option<&str> {
    ["type", "node_type"]
        .iter()
        .filter_map(|key| props.get(*key).and_then(Value::as_str))
        .find(|label| METADATA_LABELS.contains(label))
}

fn is_hex_digest(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// The durable, hashed identity of a raw principal id: the same
/// `principal:sha256:<hex>` form as `VerifiedRequestContext::principal_persistence_id`.
pub fn principal_persistence_id(principal_id: &str) -> String {
    format!(
        "principal:sha256:{}",
        hex::encode(Sha256::digest(principal_id.as_bytes()))
    )
}

fn is_hashed_principal(value: &str) -> bool {
    value
        .strip_prefix("principal:sha256:")
        .is_some_and(is_hex_digest)
}

/// Whether the raw `claimed` principal is the writing principal. A hashed
/// writer is compared in the hashed domain; durable rows never hold the raw id.
fn is_writer(claimed: &str, principal: &str) -> bool {
    if is_hashed_principal(principal) {
        principal_persistence_id(claimed) == principal
    } else {
        claimed == principal
    }
}

/// Whether a record was already admitted for a hashed writer. The mutation
/// gateway admits a node write with the hashed principal before it applies the
/// write to the graph; a later compile of that same write under the carrying
/// agent's id must keep that stamp rather than re-stamp the record with a
/// different identity than the graph holds.
fn already_admitted(props: &Map<String, Value>, principal: &str) -> bool {
    !is_hashed_principal(principal)
        && props
            .get("owner")
            .and_then(Value::as_str)
            .is_some_and(is_hashed_principal)
        && props.get("actor") == props.get("owner")
        && props.get("schema_digest").and_then(Value::as_str) == Some(schema_digest().as_str())
}

/// Whether `row` is a record the admission still stamps: it does not look like an admitted one,
/// which [`already_admitted`] would keep as it is.
pub(crate) fn is_unadmitted(row: &Map<String, Value>) -> bool {
    label_of(row).is_some() && !already_admitted(row, "")
}

/// Whether `row` is a record that names `principal` of `tenant` as its owner and its actor, as
/// [`admit`] stamps it.
pub(crate) fn is_record_of(row: &Map<String, Value>, principal: &str, tenant: &str) -> bool {
    let text = |key: &str| row.get(key).and_then(Value::as_str);
    text("owner")
        .is_some_and(|owner| owner == principal || owner == principal_persistence_id(principal))
        && text("actor") == text("owner")
        && text("owner_tenant")
            .is_some_and(|named| medulla_types::tenant_identity::same_tenant(named, tenant))
}

fn resolves(principal_id: &str, caller: &MetadataCaller<'_>) -> bool {
    // Bound, not early-returned (the 1.100 `needless_bool` extension reads the
    // early-return-plus-cfg-tail pair as bool literals); the `||` keeps the
    // short-circuit order identical under the security feature.
    let writer = caller
        .principal
        .is_some_and(|principal| is_writer(principal_id, principal));
    #[cfg(feature = "security")]
    {
        writer || crate::identity_view::any_manages(principal_id)
    }
    #[cfg(not(feature = "security"))]
    {
        writer
    }
}

/// Parse and validate the typed body of a record: its node keys without the
/// label, the provenance keys and the keys the admission step stamps.
fn typed_body(label: &str, props: &Map<String, Value>) -> Result<TypedMetadata, MetadataRefusal> {
    let mut body = props.clone();
    // The write chokepoints stamp the tenant, the time and the owner before this admission.
    super::node_stamp::remove_writer_stamps(&mut body);
    for key in [
        "type",
        "node_type",
        "supersedes",
        "source_digest",
        "mapping_version",
    ]
    .into_iter()
    .chain(SERVER_KEYS)
    {
        body.remove(key);
    }
    body.entry("schema_version")
        .or_insert(json!(METADATA_SCHEMA_VERSION));
    let mut tagged = Map::new();
    tagged.insert(label.to_owned(), Value::Object(body));
    let typed: TypedMetadata = serde_json::from_value(Value::Object(tagged)).map_err(|error| {
        refuse(
            ServerErrorCode::MetadataUntyped,
            format!("{label} body is not valid: {error}"),
        )
    })?;
    typed.validate().map_err(|error| {
        refuse(
            ServerErrorCode::MetadataSchemaInvalid,
            format!("{label}: {error}"),
        )
    })?;
    Ok(typed)
}

/// Validate the body, stamp the server keys and return the stamped properties plus
/// the typed record.
fn admit_record(
    label: &str,
    mut props: Map<String, Value>,
    caller: &MetadataCaller<'_>,
) -> Result<(Map<String, Value>, TypedMetadata), MetadataRefusal> {
    let Some(principal) = caller.principal.filter(|p| !p.is_empty()) else {
        return Err(MetadataRefusal {
            code: ACCESS_DENIED,
            message: "metadata is written by a verified principal".into(),
        });
    };
    if already_admitted(&props, principal) {
        let typed = typed_body(label, &props)?;
        return Ok((props, typed));
    }
    // A caller-supplied owner is ignored: the verified principal's hashed
    // identity replaces it.
    let parent_revision = props
        .get("parent_revision")
        .and_then(Value::as_u64)
        .unwrap_or(0);
    for key in SERVER_KEYS {
        props.remove(key);
    }
    let supersedes = props.get("supersedes").cloned();
    let source_digest = props.get("source_digest").cloned();
    let mapping_version = props.get("mapping_version").cloned();
    let typed = typed_body(label, &props)?;
    if let Some(supersedes) = &supersedes {
        if supersedes.as_str().is_none_or(|id| id.is_empty()) {
            return Err(refuse(
                ServerErrorCode::MetadataSchemaInvalid,
                "supersedes must name a node id",
            ));
        }
    } else if parent_revision > 0 {
        return Err(refuse(
            ServerErrorCode::MetadataSchemaInvalid,
            "parent_revision requires supersedes",
        ));
    }
    match (&source_digest, &mapping_version) {
        (None, None) => {}
        (Some(digest), Some(version))
            if digest.as_str().is_some_and(is_hex_digest)
                && version.as_str().is_some_and(|v| !v.is_empty()) => {}
        _ => {
            return Err(refuse(
                ServerErrorCode::MetadataSchemaInvalid,
                "source_digest (64 lowercase hex) and mapping_version come together",
            ))
        }
    }
    if let TypedMetadata::InteractionNetwork(network) = &typed {
        if !is_writer(network.subject.as_str(), principal) {
            if !resolves(network.subject.as_str(), caller) {
                return Err(refuse(
                    ServerErrorCode::MetadataPrincipalUnknown,
                    "InteractionNetwork.subject does not resolve",
                ));
            }
            return Err(MetadataRefusal {
                code: ACCESS_DENIED,
                message: "InteractionNetwork.subject must be the writing principal".into(),
            });
        }
        if !resolves(network.peer.as_str(), caller) {
            return Err(refuse(
                ServerErrorCode::MetadataPrincipalUnknown,
                "InteractionNetwork.peer does not resolve",
            ));
        }
    }
    props.insert("type".into(), json!(label));
    props.insert("schema_version".into(), json!(METADATA_SCHEMA_VERSION));
    props.insert("owner".into(), json!(principal));
    props.insert("owner_tenant".into(), json!(caller.tenant));
    props.insert("actor".into(), json!(principal));
    props.insert("revision".into(), json!(parent_revision + 1));
    props.insert("parent_revision".into(), json!(parent_revision));
    props.insert("schema_digest".into(), json!(schema_digest()));
    Ok((props, typed))
}

fn principal_node(principal_id: &str) -> String {
    format!("principal:{principal_id}")
}

fn encode(props: &Map<String, Value>) -> Result<Vec<u8>, MetadataRefusal> {
    rmp_serde::to_vec_named(&Value::Object(props.clone())).map_err(|error| {
        refuse(
            ServerErrorCode::MetadataSchemaInvalid,
            format!("record does not encode: {error}"),
        )
    })
}

/// Admit one method. A metadata node write comes back stamped, followed by the
/// edge writes of an interaction; every other method comes back unchanged.
pub fn admit(
    mut method: Method,
    caller: &MetadataCaller<'_>,
) -> Result<Vec<Method>, MetadataRefusal> {
    if let Some(texts) = statement_text(&method) {
        let names_label = match &method {
            Method::AddTriples { .. } => dataset_names_label(&method),
            _ => texts.iter().any(|text| text_names_label(text)),
        };
        if names_label {
            return Err(refuse(
                ServerErrorCode::MetadataUntyped,
                "typed metadata is written as a node write with a typed body, not as a statement",
            ));
        }
        return Ok(vec![method]);
    }
    let node_id = node_id_of(&method).to_owned();
    let Some(blob) = properties_of(&mut method) else {
        return Ok(vec![method]);
    };
    if !mentions_label(blob) {
        return Ok(vec![method]);
    }
    let Ok(props) = medulla_types::msgpack::decode_property_object(blob) else {
        return Ok(vec![method]);
    };
    let Some(label) = label_of(&props).map(str::to_owned) else {
        return Ok(vec![method]);
    };
    let (stamped, typed) = admit_record(&label, props, caller)?;
    *blob = encode(&stamped)?;
    let mut out = vec![method];
    if let TypedMetadata::InteractionNetwork(network) = &typed {
        let relation = stamped
            .get("relation")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        // The principal nodes are plain node writes: the atomic graph-row kernel
        // that commits a served node write lowers `AddNode`, not
        // `CreateNodeIfAbsent`, and their two keys are the same on every write.
        for principal_id in [network.subject.as_str(), network.peer.as_str()] {
            out.push(Method::AddNode {
                node_id: principal_node(principal_id),
                properties_msgpack: encode(
                    json!({ "type": "Person", "principal_id": principal_id })
                        .as_object()
                        .expect("object literal"),
                )?,
            });
        }
        out.push(Method::AddEdge {
            source_id: principal_node(network.subject.as_str()),
            target_id: principal_node(network.peer.as_str()),
            properties_msgpack: encode(
                json!({
                    "type": relation,
                    "weight_milli": network.weight_milli,
                    "record": node_id,
                })
                .as_object()
                .expect("object literal"),
            )?,
        });
    }
    Ok(out)
}

/// Admit a whole write set in order.
pub fn admit_all(
    methods: Vec<Method>,
    caller: &MetadataCaller<'_>,
) -> Result<Vec<Method>, MetadataRefusal> {
    let mut out = Vec::with_capacity(methods.len());
    for method in methods {
        out.extend(admit(method, caller)?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn add_node(id: &str, props: Value) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&props).unwrap(),
        }
    }

    fn caller() -> MetadataCaller<'static> {
        MetadataCaller {
            principal: Some("usr:alice"),
            tenant: "acme",
        }
    }

    fn props_of_first(out: &[Method]) -> Map<String, Value> {
        let Method::AddNode {
            properties_msgpack, ..
        } = &out[0]
        else {
            panic!("first method is the node write");
        };
        medulla_types::msgpack::decode_property_object(properties_msgpack).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R023.9
    #[test]
    fn untyped_and_foreign_writes_are_refused_before_compilation() {
        // A label without a valid body.
        let untyped = admit(add_node("p1", json!({"type": "Preference"})), &caller());
        assert_eq!(untyped.unwrap_err().code, "METADATA_UNTYPED");
        // A statement route cannot write the label.
        let statement = Method::ApplyMutation {
            event_type: "x".into(),
            query: "CREATE (:Preference {key: 'a'})".into(),
            idempotency_key: None,
        };
        assert_eq!(
            admit(statement, &caller()).unwrap_err().code,
            "METADATA_UNTYPED"
        );
        // Other writes pass untouched.
        let plain = add_node("d1", json!({"type": "Doc"}));
        let out = admit(plain, &caller()).unwrap();
        assert!(matches!(out.as_slice(), [Method::AddNode { .. }]));
    }

    #[cfg(feature = "rdf")]
    fn add_triples(syntax: &str, document: &str) -> Method {
        let body = |name: &str| {
            if name == syntax {
                document.to_owned()
            } else {
                String::new()
            }
        };
        Method::AddTriples {
            turtle: body("turtle"),
            ntriples: body("ntriples"),
            nquads: body("nquads"),
            trig: body("trig"),
            replace_named: false,
        }
    }

    // spec: MEDULLA-IDENTITY-R023.17
    #[cfg(feature = "rdf")]
    #[test]
    fn a_metadata_label_is_refused_in_every_form_a_document_can_write_it() {
        const TYPE: &str = "<http://www.w3.org/1999/02/22-rdf-syntax-ns#type>";
        let documents = [
            (
                "turtle",
                "<urn:r:1> a <https://x.example/o#Preference> .".to_owned(),
            ),
            (
                "turtle",
                "@prefix o: <https://x.example/o#> . <urn:r:1> a o:ClientMetadata .".to_owned(),
            ),
            (
                "turtle",
                "@prefix p: <https://x.example/o#Pref> . <urn:r:1> a p:erence .".to_owned(),
            ),
            (
                "turtle",
                "@base <https://x.example/o> . <urn:r:1> a <#InteractionNetwork> .".to_owned(),
            ),
            (
                "turtle",
                format!("<urn:r:1> {TYPE} <https://x.example/o#\\u0050reference> ."),
            ),
            ("turtle", format!("<urn:r:1> {TYPE} \"Preference\" .")),
            (
                "turtle",
                "<urn:r:1> a <urn:t:Doc>, <urn:Preference> .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> a <https://x.example/Preference/v1> .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:p> [ a <https://x.example/o#Preference> ] .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:node_type> \"Preference\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:type> \"\"\"Preference\"\"\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:label> \"Preference\"@en .".to_owned(),
            ),
            (
                "turtle",
                "<urn:r:1> <urn:f:labels> \"\\u0050reference\" .".to_owned(),
            ),
            (
                "turtle",
                "<urn:c:Mine> <urn:s:subClassOf> <https://x.example/o#Preference> .".to_owned(),
            ),
            (
                "ntriples",
                format!("<urn:r:1> {TYPE} <https://x.example/o#Preference> .\n"),
            ),
            (
                "nquads",
                format!("<urn:r:1> {TYPE} <https://x.example/o#Preference> <urn:g:1> .\n"),
            ),
            (
                "trig",
                "<urn:g:1> { <urn:r:1> a <https://x.example/o#Preference> . }".to_owned(),
            ),
            // A document no parser reads is judged by its bare text.
            ("turtle", "<urn:r:1> a Preference".to_owned()),
        ];
        for (syntax, document) in documents {
            let refused = admit(add_triples(syntax, &document), &caller());
            assert_eq!(
                refused.map_err(|refusal| refusal.code).err(),
                Some("METADATA_UNTYPED"),
                "{syntax}: {document}"
            );
        }
    }

    // spec: MEDULLA-IDENTITY-R023.17
    #[cfg(feature = "rdf")]
    #[test]
    fn a_text_that_uses_the_word_of_a_metadata_label_is_content() {
        let turtle = "@prefix rdfs: <http://www.w3.org/2000/01/rdf-schema#> .\n\
            # Preference\n\
            <urn:tool:1> a <https://x.example/o#Tool> ;\n\
              rdfs:label \"Get Preference Center Data\" ;\n\
              rdfs:comment \"Direct Preference Optimization; ClientMetadata\", \"Preference\" .";
        let ntriples = "<urn:tool:1> <urn:p:description> \"a <urn:x#Preference> .\" .\n";
        let nquads = "<urn:tool:1> <urn:p:description> \"InteractionNetwork\" <urn:g:1> .\n";
        let trig = "<urn:g:1> { <urn:tool:1> <urn:p:description> \"Preference\" . }";
        for (syntax, document) in [
            ("turtle", turtle),
            ("ntriples", ntriples),
            ("nquads", nquads),
            ("trig", trig),
        ] {
            let admitted = admit(add_triples(syntax, document), &caller());
            assert!(
                matches!(admitted.as_deref(), Ok([Method::AddTriples { .. }])),
                "{syntax}: {admitted:?}"
            );
        }
        // A statement language is not read here: its bare text decides as before.
        let sql = Method::ApplyMutation {
            event_type: "x".into(),
            query: "CREATE (:Doc {note: 'Preference'})".into(),
            idempotency_key: None,
        };
        assert_eq!(admit(sql, &caller()).unwrap_err().code, "METADATA_UNTYPED");
    }

    // spec: MEDULLA-IDENTITY-R023.8
    #[test]
    fn accepted_record_is_stamped_with_version_and_owner() {
        let out = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": "theme", "value": "dark",
                       "share": "tenant", "owner": "usr:mallory"}),
            ),
            &caller(),
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["owner"], "usr:alice");
        assert_eq!(props["owner_tenant"], "acme");
        assert_eq!(props["revision"], 1);
        assert_eq!(props["schema_version"], 1);
        assert_eq!(props["schema_digest"], schema_digest());
    }

    // spec: MEDULLA-IDENTITY-R023.10
    #[test]
    fn invalid_records_are_refused_with_their_code() {
        let long_key = "k".repeat(65);
        let over = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": long_key, "value": "v", "share": "private"}),
            ),
            &caller(),
        );
        assert_eq!(over.unwrap_err().code, "METADATA_SCHEMA_INVALID");
        let foreign = admit(
            add_node(
                "n1",
                json!({"type": "InteractionNetwork", "subject": "usr:bob",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &caller(),
        );
        // An unknown subject does not resolve; a known non-writer is ACCESS_DENIED
        // (driven over the wire, where the identity store holds the peer).
        assert_eq!(foreign.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
        let unknown = admit(
            add_node(
                "n2",
                json!({"type": "InteractionNetwork", "subject": "usr:alice",
                       "peer": "usr:nobody", "relation": "follows", "weight_milli": 5}),
            ),
            &caller(),
        );
        assert_eq!(unknown.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
        let anonymous = admit(
            add_node(
                "p2",
                json!({"type": "Preference", "key": "a", "value": "b", "share": "private"}),
            ),
            &MetadataCaller {
                principal: None,
                tenant: "acme",
            },
        );
        assert_eq!(anonymous.unwrap_err().code, "ACCESS_DENIED");
    }

    // spec: MEDULLA-IDENTITY-R023.10
    #[test]
    fn a_hashed_writer_is_checked_and_stamped_in_the_hashed_domain() {
        let hashed = principal_persistence_id("usr:alice");
        let writer = MetadataCaller {
            principal: Some(&hashed),
            tenant: "acme",
        };
        let out = admit(
            add_node(
                "p1",
                json!({"type": "Preference", "key": "theme", "value": "dark",
                       "share": "private", "owner": "usr:mallory", "actor": "usr:mallory"}),
            ),
            &writer,
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["owner"], hashed.as_str());
        assert_eq!(props["actor"], hashed.as_str());
        // A later compile under the carrying agent's id keeps the admitted stamp.
        let recompiled = admit(out[0].clone(), &caller()).unwrap();
        assert_eq!(props_of_first(&recompiled)["owner"], hashed.as_str());
        // The writer's own raw id is the subject; another, unknown id does not resolve.
        let own = admit(
            add_node(
                "n1",
                json!({"type": "InteractionNetwork", "subject": "usr:alice",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &writer,
        );
        assert!(own.is_ok(), "{own:?}");
        let unknown = admit(
            add_node(
                "n2",
                json!({"type": "InteractionNetwork", "subject": "usr:nobody",
                       "peer": "usr:alice", "relation": "follows", "weight_milli": 5}),
            ),
            &writer,
        );
        assert_eq!(unknown.unwrap_err().code, "METADATA_PRINCIPAL_UNKNOWN");
    }

    // spec: MEDULLA-IDENTITY-R023.11
    #[test]
    fn provenance_keys_are_filled_and_validated() {
        let digest = "a".repeat(64);
        let out = admit(
            add_node(
                "c1",
                json!({"type": "ClientMetadata", "client_id": "cli:1", "kind": "cli",
                       "version": "1.0", "capabilities": ["read"],
                       "source_digest": digest, "mapping_version": "m1",
                       "supersedes": "c0", "parent_revision": 1}),
            ),
            &caller(),
        )
        .unwrap();
        let props = props_of_first(&out);
        assert_eq!(props["actor"], "usr:alice");
        assert_eq!(props["revision"], 2);
        assert_eq!(props["parent_revision"], 1);
        assert_eq!(props["source_digest"], digest.as_str());
        let bad = admit(
            add_node(
                "c2",
                json!({"type": "ClientMetadata", "client_id": "cli:1", "kind": "cli",
                       "version": "1.0", "capabilities": [], "source_digest": "XYZ",
                       "mapping_version": "m1"}),
            ),
            &caller(),
        );
        assert_eq!(bad.unwrap_err().code, "METADATA_SCHEMA_INVALID");
    }
}
