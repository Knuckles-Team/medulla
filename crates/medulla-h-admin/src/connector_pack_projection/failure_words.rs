//! What a reader of a pack learns about a failed projection or catalog
//! (MEDULLA-TYPED-PACKS-R106.11).
//!
//! The error of a failed attempt can come from any layer, and can name a path, a graph or a value
//! of a row. So it goes to the log of the server. The state of the pack, which the overview and
//! the status show, gets a code, a sentence that is always the same, and the mark of the line in
//! the log. Only for [`JUDGES_THE_PACK`] it also names the places at fault, and each of them is a
//! term the pack itself brought.

use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};

use medulla_catalog_types::connector_pack::MAX_PROJECTION_FAILURE_DETAIL_BYTES;
use medulla_rdf::oxrdf::{NamedOrBlankNode, Term, Triple};
use medulla_types_contract::contract::ResourceId;

/// The code of a pack that somebody described who is not the host.
pub(crate) const NOT_DESCRIBED_BY_THE_HOST: &str = "PACK_DESCRIPTION_NOT_OF_HOST";

/// Said for every code that is not in [`JUDGES_THE_PACK`].
const NOT_THE_PACK: &str = "the engine could not finish this step; the log of the server has the \
                            reason";

/// How many places one answer names.
const MAX_NAMED: usize = 8;

/// The refusals that judge what the pack holds or what its host stated, with what they mean. A
/// code that is missing here gets [`NOT_THE_PACK`].
const JUDGES_THE_PACK: &[(&str, &str)] = &[
    (
        NOT_DESCRIBED_BY_THE_HOST,
        "the host itself has to describe this pack; who described it is no System identity, so \
         its catalog is not written, and waiting does not help",
    ),
    (
        "ATTACH_PACK_SCHEMA_AMBIGUOUS",
        "two schema documents of the pack have one address",
    ),
    (
        "ATTACH_PACK_SCHEMA_INVALID",
        "a schema document of the pack cannot be read",
    ),
    (
        "ATTACH_PACK_SCHEMA_TOO_LARGE",
        "the schema documents of the pack are larger than the bound",
    ),
    (
        "CROSSWALK_CATEGORY_CONFLICT",
        "a crosswalk of the pack joins classes of different categories",
    ),
    (
        "CROSSWALK_CONFLICT",
        "two crosswalks of the pack contradict each other",
    ),
    (
        "CROSSWALK_EVIDENCE_INVALID",
        "the evidence of a crosswalk of the pack does not hold",
    ),
    (
        "CROSSWALK_LIMIT_EXCEEDED",
        "the pack has more crosswalks than the bound",
    ),
    (
        "CROSSWALK_SOURCE_UNKNOWN",
        "a crosswalk of the pack starts at a class that is not declared",
    ),
    (
        "CROSSWALK_TARGET_UNKNOWN",
        "a crosswalk of the pack ends at a class that is not declared",
    ),
    (
        "DESCRIPTOR_APPROVAL_CLASS_MISSING",
        "a capability the pack declares has no approval class",
    ),
    (
        "DESCRIPTOR_SIDE_EFFECT_MISSING",
        "a capability the pack declares has no side effect class",
    ),
    (
        "EXTERNAL_KIND_MISMATCH",
        "an external schema of the pack maps a term to another kind of term",
    ),
    (
        "EXTERNAL_KIND_UNSUPPORTED",
        "an external schema of the pack has a kind the engine does not know",
    ),
    (
        "EXTERNAL_TERM_DUPLICATE",
        "an external schema of the pack names a term twice",
    ),
    (
        "OBJECT_MODEL_INVALID",
        "the object model of the pack is not valid",
    ),
    (
        "ONTOLOGY_CORE_CONFLICT",
        "an ontology of the pack contradicts the core",
    ),
    (
        "ONTOLOGY_HIERARCHY_CYCLE",
        "the classes of the pack form a cycle",
    ),
    (
        "ONTOLOGY_INCONSISTENT",
        "the ontologies of the pack contradict each other or the core",
    ),
    ("ONTOLOGY_INVALID", "an ontology of the pack is not valid"),
    (
        "PACK_PROJECTION_CAPABILITY_INVALID",
        "the pack declares a capability that is not valid",
    ),
    (
        "PACK_PROJECTION_SURFACE_IRI_INVALID",
        "an address in the pack is not a valid IRI",
    ),
    (
        "PROMPT_UNBOUND",
        "a system prompt of the pack names no class or capability",
    ),
    (
        "SCHEMA_SOURCES_TOO_LARGE",
        "the schema documents of the pack are larger than the bound",
    ),
    (
        "SCHEMA_SOURCE_REGRESSION",
        "the new schema of the pack takes something away that is in use",
    ),
    ("SEED_BULK_DATA", "the seed of the pack holds bulk data"),
    ("SEED_INVALID", "the seed of the pack is not valid"),
    (
        "SEED_SHACL_VIOLATION",
        "the seed of the pack breaks a shape",
    ),
    (
        "SEED_TOO_LARGE",
        "the seed of the pack is larger than the bound",
    ),
    ("SEED_TURTLE_INVALID", "the seed of the pack cannot be read"),
    (
        "SHACL_VIOLATION",
        "what the pack says breaks a shape of the graph",
    ),
    ("SHAPES_INVALID", "the shapes of the pack are not valid"),
];

fn judged(code: &str) -> Option<&'static str> {
    let entry = JUDGES_THE_PACK.iter().find(|(known, _)| *known == code);
    entry.map(|(_, sentence)| *sentence)
}

/// Whether the words for `code` name places in the pack, so that its terms are worth reading.
pub(crate) fn names_places(code: &str) -> bool {
    judged(code).is_some()
}

/// The terms a pack brought: the only ones a failure is told with.
#[derive(Debug, Default)]
pub(crate) struct PackTerms(BTreeSet<String>);

impl PackTerms {
    pub(crate) fn add(&mut self, term: impl Into<String>) {
        self.0.insert(term.into());
    }

    pub(crate) fn add_triples<'a>(&mut self, triples: impl IntoIterator<Item = &'a Triple>) {
        for triple in triples {
            if let NamedOrBlankNode::NamedNode(node) = &triple.subject {
                self.add(node.as_str());
            }
            self.add(triple.predicate.as_str());
            if let Term::NamedNode(node) = &triple.object {
                self.add(node.as_str());
            }
        }
    }

    /// The terms of the pack `error` names, in its order and each once.
    fn named_in<'a>(&self, error: &'a str) -> Vec<&'a str> {
        let mut named = Vec::new();
        for word in words(error) {
            if self.0.contains(word) && !named.contains(&word) {
                named.push(word);
            }
        }
        named
    }
}

/// The words of a message, without the marks that enclose or end them.
fn words(error: &str) -> impl Iterator<Item = &str> {
    error
        .split(|c: char| c.is_whitespace() || c.is_control() || "<>\"'`()[]{}|".contains(c))
        .map(|word| word.trim_end_matches([',', ';', ':', '.']))
        .filter(|word| !word.is_empty())
}

/// The words for a reader of the pack, and the line in the log they point to.
pub(crate) fn told(connector: &ResourceId, code: &str, error: &str, terms: &PackTerms) -> String {
    static LINES: AtomicU64 = AtomicU64::new(0);
    // Made of a clock and a counter: a digest of the error would let a reader test a guess at it.
    let mark = format!(
        "{:x}-{:x}",
        medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        LINES.fetch_add(1, Ordering::Relaxed)
    );
    tracing::warn!(
        code = "CONNECTOR_PACK_ATTEMPT_FAILED",
        connector = connector.as_str(),
        refusal = code,
        mark,
        %error,
        "an attempt at a connector pack failed; its state names this line by the mark"
    );
    sentence(code, error, terms, &mark)
}

fn sentence(code: &str, error: &str, terms: &PackTerms, mark: &str) -> String {
    let mut said = format!("{code}: ");
    let Some(meaning) = judged(code) else {
        let _ = write!(said, "{NOT_THE_PACK} (log mark {mark})");
        return said;
    };
    let end = format!(" (log mark {mark})");
    said.push_str(meaning);
    let cause = words(error).find(|word| {
        *word != code
            && medulla_protocol_types_result_contract::error_registry::declared_error_code(word)
    });
    if let Some(cause) = cause {
        let _ = write!(said, "; cause {cause}");
    }
    // The refusal of a size says the size and then the bound.
    let sizes: Vec<u64> = words(error).filter_map(|word| word.parse().ok()).collect();
    if let (true, [size, bound]) = (code.ends_with("_TOO_LARGE"), sizes.as_slice()) {
        let _ = write!(said, "; {size} bytes, at most {bound}");
    }
    for (place, term) in terms
        .named_in(error)
        .into_iter()
        .take(MAX_NAMED)
        .enumerate()
    {
        let before = if place == 0 { "; at " } else { ", " };
        if said.len() + before.len() + term.len() + end.len() > MAX_PROJECTION_FAILURE_DETAIL_BYTES
        {
            break;
        }
        said.push_str(before);
        said.push_str(term);
    }
    said + &end
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_protocol_types_result_contract::error_registry::declared_error_codes;

    const SECRET: &str = "/data/tenant-b/graph.redb";
    const TERM: &str = "https://example.org/pack#Broken";

    fn terms() -> PackTerms {
        let mut terms = PackTerms::default();
        terms.add(TERM);
        terms
    }

    // spec: MEDULLA-TYPED-PACKS-R106.11
    #[test]
    fn no_code_of_the_registry_shows_the_text_of_an_error() {
        let codes: Vec<_> = declared_error_codes().collect();
        assert!(codes.len() > 500, "{}", codes.len());
        for code in codes
            .into_iter()
            .chain(["PACK_PROJECTION_FAILED", "NEVER_HEARD_OF"])
        {
            let error = format!("{code}: '{SECRET}' of tenant-b, row <urn:b:4711>: <{TERM}>");
            let said = sentence(code, &error, &terms(), "m-1");
            for hidden in [SECRET, "tenant-b", "4711", "row"] {
                assert!(!said.contains(hidden), "{said}");
            }
            assert!(said.starts_with(&format!("{code}: ")), "{said}");
            assert!(said.ends_with("(log mark m-1)"), "{said}");
            assert_eq!(said.contains(TERM), names_places(code), "{said}");
            assert_eq!(said.contains(NOT_THE_PACK), !names_places(code), "{said}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.11
    #[test]
    fn every_code_that_judges_a_pack_is_declared_and_stands_once() {
        let declared: BTreeSet<_> = declared_error_codes().collect();
        let mut seen = BTreeSet::new();
        for (code, _) in JUDGES_THE_PACK {
            assert!(declared.contains(code), "{code}");
            assert!(seen.insert(code), "{code}");
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R106.11
    #[test]
    fn an_error_inside_another_one_gives_only_its_code() {
        let error = format!("ONTOLOGY_INVALID: <{TERM}>: RDF_PARSE_FAILED: near {SECRET}");
        assert_eq!(
            sentence("ONTOLOGY_INVALID", &error, &terms(), "m-1"),
            format!(
                "ONTOLOGY_INVALID: an ontology of the pack is not valid; cause RDF_PARSE_FAILED; \
                 at {TERM} (log mark m-1)"
            )
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.11
    #[test]
    fn a_refused_size_says_the_size_and_the_bound() {
        let error = format!("SEED_TOO_LARGE: '{TERM}' has 12 bytes; maximum is 10");
        assert_eq!(
            sentence("SEED_TOO_LARGE", &error, &terms(), "m-1"),
            format!(
                "SEED_TOO_LARGE: the seed of the pack is larger than the bound; 12 bytes, at \
                 most 10; at {TERM} (log mark m-1)"
            )
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R106.11
    #[test]
    fn many_long_terms_stay_below_the_bound_and_keep_the_mark() {
        let mut terms = PackTerms::default();
        let long: Vec<String> = (0..20)
            .map(|at| format!("urn:{at}:{}", "x".repeat(300)))
            .collect();
        long.iter().for_each(|term| terms.add(term.as_str()));
        let said = sentence("SEED_INVALID", &long.join(" "), &terms, "m-1");
        assert!(said.len() <= MAX_PROJECTION_FAILURE_DETAIL_BYTES);
        assert!(said.contains(&long[0]) && said.ends_with("(log mark m-1)"));
    }
}
