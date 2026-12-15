//! Census: every scion-sdk link contract property resolves in the core ontology.
//!
//! Authority: the scion-sdk link contract registry (`scion_sdk/links/entries.py`
//! on main) names 16 contracts. Thirteen derived properties are declared by the
//! link-keys module (MEDULLA-CQ-XSRC-R014 to R026); `coversService`
//! (commercial-v1), `aliasOf` (core-foundation) and `requiresNutrient`
//! (nutrition-v1) were declared before this module and keep their declarations
//! (MEDULLA-CQ-XSRC-R027). The foundation terms `hasLinkKey`,
//! `referencesLinkKey`, `timelineOf` and `commitsService` are the emission
//! relationships (MEDULLA-CQ-XSRC-R013). The engine may not import the SDK
//! (dependency direction), so this test carries the list with the citation.
#![cfg(feature = "owl")]

use crate::common;

use common::{has_iri, parse_all, KG};

const CONTRACT_DOCUMENTS: [&str; 4] = [
    include_str!("../../medulla-core/ontology/link-keys-v1.ttl"),
    include_str!("../../medulla-core/ontology/commercial-v1.ttl"),
    include_str!("../../medulla-core/ontology/core-foundation-v1.ttl"),
    include_str!("../../medulla-core/ontology/nutrition-v1.ttl"),
];

const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL: &str = "http://www.w3.org/2002/07/owl#";

/// One row of the registry: contract name, derived property, and the reference
/// relationship when it differs from the derived property. The eight dual-role
/// contracts carry `None` because their reference relationship is the derived
/// property itself; the six peer contracts emit `hasLinkKey` on both sides.
const CONTRACTS: [(&str, &str, Option<&str>); 16] = [
    (
        "incident-timeline-link",
        "timelineChannel",
        Some("timelineOf"),
    ),
    ("service-slo-link", "observesService", None),
    ("workload-inventory-link", "sameHost", None),
    (
        "customer-commitment-link",
        "coversService",
        Some("commitsService"),
    ),
    ("code-data-link", "readsData", None),
    ("network-edge-link", "sameHostname", None),
    ("process-instance-link", "loadsProcess", None),
    ("control-evidence-link", "evidencesControl", None),
    ("identity-alias-links", "aliasOf", None),
    ("secret-repo-reference", "securesRepository", None),
    ("media-library-link", "sameMediaItem", None),
    ("robot-device-link", "sameDevice", None),
    ("source-citation-link", "citesCapture", None),
    ("workload-identity-link", "protectedByApp", None),
    ("cdc-table-link", "tracksTable", None),
    ("meal-nutrition-link", "requiresNutrient", None),
];

/// The emission relationships every contract reaches its key node through.
const FOUNDATION: [&str; 4] = [
    "hasLinkKey",
    "referencesLinkKey",
    "timelineOf",
    "commitsService",
];

fn resolves(triples: &[medulla_rdf::oxrdf::Triple], name: &str) -> bool {
    has_iri(
        triples,
        &format!("{KG}{name}"),
        RDF_TYPE,
        &format!("{OWL}ObjectProperty"),
    )
}

// spec: MEDULLA-CQ-XSRC-R028
#[test]
fn every_scion_sdk_contract_property_is_declared() {
    let triples = parse_all(&CONTRACT_DOCUMENTS);
    assert_eq!(CONTRACTS.len(), 16, "the registry names 16 contracts");
    for (contract, derived, reference) in CONTRACTS {
        assert!(
            resolves(&triples, derived),
            "{contract}: the derived property {derived} must resolve as an \
             owl:ObjectProperty in the core ontology, else certification reports \
             LINK_PROPERTY_UNDECLARED"
        );
        if let Some(reference) = reference {
            assert!(
                resolves(&triples, reference),
                "{contract}: the reference relationship {reference} must resolve \
                 as an owl:ObjectProperty in the core ontology"
            );
        }
    }
    for foundation in FOUNDATION {
        assert!(
            resolves(&triples, foundation),
            "the foundation term {foundation} must resolve as an owl:ObjectProperty"
        );
    }
}
