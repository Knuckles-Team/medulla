//! The parsed form of a schema document and what it claims (MEDULLA-SRC-AUTH-R003.2, R010.3).
//!
//! A right, an approval or a role is judged on the triples of a document, never on its text: the
//! same triple can be written in many ways. A [`ParsedDocument`] is made by the parser alone, so
//! whoever holds one holds the triples of that text. A few are kept by the digest this module
//! computes over the text, so a document is parsed once on its way from the attach to the
//! composition.

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, OnceLock};

use medulla_types_contract::contract::Digest256;
use oxrdf::{Term, Triple};

const APPROVED: &str = medulla_types::ontology_iri!("virtual-graph#approved");
const SOURCE_ROLE: &str = medulla_types::ontology_iri!("virtual-graph#sourceRole");
const XSD_BOOLEAN: &str = "http://www.w3.org/2001/XMLSchema#boolean";
const XSD_STRING: &str = "http://www.w3.org/2001/XMLSchema#string";

/// How many bytes of text the kept documents may have together, and how many verdicts are kept.
const KEPT_TEXT_BYTES: usize = 8 * 1024 * 1024;
const KEPT_CLAIMS: usize = 4_096;

/// The triples of one Turtle document.
#[derive(Debug)]
pub struct ParsedDocument {
    triples: Vec<Triple>,
    claims: DocumentClaims,
}

/// What a document says about approval and source roles.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct DocumentClaims {
    /// Whether it gives `vg:approved` any value but a plain `false`.
    pub(crate) approval: bool,
    /// The first `vg:sourceRole` value that is not a known role.
    pub(crate) unknown_role: Option<String>,
}

impl ParsedDocument {
    fn parse(document: &str) -> Result<Self, String> {
        medulla_types::query_bounds::admit_triple_terms(document)?;
        let triples = oxttl::TurtleParser::new()
            .for_reader(document.as_bytes())
            .map(|triple| triple.map_err(|error| format!("turtle parse: {error}")))
            .collect::<Result<Vec<_>, _>>()?;
        let claims = DocumentClaims::of(&triples);
        Ok(Self { triples, claims })
    }

    /// The triples in the order of the text, with the blank-node labels of the text.
    pub fn triples(&self) -> &[Triple] {
        &self.triples
    }

    /// Why a connector may not bring this document: it states an approval, or a role that does
    /// not exist (MEDULLA-SRC-AUTH-R003.2, R010.3). The attach of the pack judges the same.
    pub fn connector_refusal(&self) -> Option<&'static str> {
        if self.claims.approval {
            return Some(
                "APPROVAL_CLAIM_REFUSED: the document states vg:approved; approval is an operator assertion",
            );
        }
        self.claims.unknown_role.as_ref().map(|_| {
            "SOURCE_ROLE_UNKNOWN: vg:sourceRole is none of live_truth, historical_context, inspiration"
        })
    }
}

impl DocumentClaims {
    fn of(triples: &[Triple]) -> Self {
        let mut claims = Self::default();
        for triple in triples {
            match triple.predicate.as_str() {
                APPROVED => claims.approval |= !is_plain_false(&triple.object),
                SOURCE_ROLE if claims.unknown_role.is_none() => {
                    claims.unknown_role = unknown_role(&triple.object);
                }
                _ => {}
            }
        }
        claims
    }
}

fn is_plain_false(value: &Term) -> bool {
    matches!(value, Term::Literal(literal)
        if literal.value() == "false" && literal.datatype().as_str() == XSD_BOOLEAN)
}

fn unknown_role(value: &Term) -> Option<String> {
    match value {
        Term::Literal(literal)
            if literal.datatype().as_str() == XSD_STRING
                && super::SOURCE_ROLE_VALUES.contains(&literal.value()) =>
        {
            None
        }
        Term::Literal(literal) => Some(literal.value().to_string()),
        other => Some(other.to_string()),
    }
}

#[derive(Default)]
struct Kept {
    documents: VecDeque<(Digest256, usize, Arc<ParsedDocument>)>,
    bytes: usize,
    claims: HashMap<Digest256, DocumentClaims>,
    order: VecDeque<Digest256>,
}

fn kept() -> &'static parking_lot::Mutex<Kept> {
    static KEPT: OnceLock<parking_lot::Mutex<Kept>> = OnceLock::new();
    KEPT.get_or_init(Default::default)
}

fn locked() -> parking_lot::MutexGuard<'static, Kept> {
    // Every change of the map leaves it usable, so a panic elsewhere does not spoil it.
    kept().lock()
}

/// The parsed form of `document` with the digest of its text. An error is the parser's.
pub fn parsed_document(document: &str) -> Result<(Digest256, Arc<ParsedDocument>), String> {
    let digest = Digest256::sha256(document.as_bytes());
    parsed_as(digest, document).map(|parsed| (digest, parsed))
}

/// `digest` must have been computed over `document` in this process.
fn parsed_as(digest: Digest256, document: &str) -> Result<Arc<ParsedDocument>, String> {
    let held = locked()
        .documents
        .iter()
        .find(|(of, _, _)| *of == digest)
        .map(|(_, _, parsed)| Arc::clone(parsed));
    if let Some(parsed) = held {
        return Ok(parsed);
    }
    let parsed = Arc::new(ParsedDocument::parse(document)?);
    let mut kept = locked();
    if kept.claims.insert(digest, parsed.claims.clone()).is_none() {
        kept.order.push_back(digest);
        if kept.order.len() > KEPT_CLAIMS {
            if let Some(oldest) = kept.order.pop_front() {
                kept.claims.remove(&oldest);
            }
        }
    }
    if document.len() <= KEPT_TEXT_BYTES && !kept.documents.iter().any(|(of, _, _)| *of == digest) {
        kept.bytes += document.len();
        kept.documents
            .push_back((digest, document.len(), Arc::clone(&parsed)));
        while kept.bytes > KEPT_TEXT_BYTES {
            let Some((_, length, _)) = kept.documents.pop_front() else {
                break;
            };
            kept.bytes -= length;
        }
    }
    Ok(parsed)
}

/// The claims of a document whose `digest` the caller has just verified.
pub(crate) fn claims_of(digest: Digest256, document: &str) -> Result<DocumentClaims, String> {
    if let Some(claims) = locked().claims.get(&digest) {
        return Ok(claims.clone());
    }
    parsed_as(digest, document).map(|parsed| parsed.claims.clone())
}
