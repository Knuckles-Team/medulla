//! Declaration contract for the link-key vocabulary module (MEDULLA-CQ-XSRC-R013 to
//! R028): the foundation terms, the thirteen derived contract properties with their
//! union domain/range and chain axioms, and the chains the three already-declared
//! properties gain. The engine never imports the connector SDK; the property list
//! lives in the census test with its authority citation.
#![cfg(feature = "owl")]

use crate::common;

use common::{has_iri, parse_all, KG, RDFS};
use medulla_rdf::oxrdf::{NamedNode, NamedOrBlankNode, Term, Triple};

const DOCUMENT: &str = include_str!("../../medulla-core/ontology/link-keys-v1.ttl");
const RDF_TYPE: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#type";
const OWL: &str = "http://www.w3.org/2002/07/owl#";
const RDF: &str = "http://www.w3.org/1999/02/22-rdf-syntax-ns#";
const BFO: &str = "http://purl.obolibrary.org/obo/BFO_";
const INFRA: &str = "https://knuckles-team.github.io/ontology/infrastructure#";
const PLACEMENT: &str = "https://knuckles-team.github.io/ontology/placement#";
const CATALOG: &str = "https://knuckles-team.github.io/ontology/catalog#";

fn triples() -> Vec<Triple> {
    parse_all(&[DOCUMENT])
}

/// True when `subject` carries an `rdfs:label` literal whose value is `label`.
fn has_label(triples: &[Triple], subject: &str, label: &str) -> bool {
    let subject = NamedNode::new(subject).unwrap();
    triples.iter().any(|t| {
        t.subject == NamedOrBlankNode::NamedNode(subject.clone())
            && t.predicate.as_str() == format!("{RDFS}label")
            && matches!(&t.object, Term::Literal(l) if l.value() == label)
    })
}

/// The class IRIs a `rdfs:domain`/`rdfs:range` object stands for: the named class
/// itself, or every member of the blank-node `owl:unionOf` list it opens.
fn class_terms(triples: &[Triple], subject: &str, predicate: &str) -> Vec<String> {
    let subject = NamedNode::new(subject).unwrap();
    let mut found = Vec::new();
    for triple in triples.iter().filter(|t| {
        t.subject == NamedOrBlankNode::NamedNode(subject.clone())
            && t.predicate.as_str() == predicate
    }) {
        match &triple.object {
            Term::NamedNode(node) => found.push(node.as_str().to_string()),
            Term::BlankNode(filler) => {
                let filler = NamedOrBlankNode::BlankNode(filler.clone());
                let head = triples
                    .iter()
                    .find(|t| {
                        t.subject == filler && t.predicate.as_str() == format!("{OWL}unionOf")
                    })
                    .map(|t| t.object.clone())
                    .unwrap_or(triple.object.clone());
                found.extend(list_members(triples, &head));
            }
            _ => {}
        }
    }
    found.sort();
    found
}

/// Every `rdf:first` of an `rdf:rest` chain, in list order.
fn list_members(triples: &[Triple], head: &Term) -> Vec<String> {
    let mut members = Vec::new();
    let mut next = Some(head.clone());
    while let Some(Term::BlankNode(cell)) = next.take() {
        let current = NamedOrBlankNode::BlankNode(cell);
        for triple in triples
            .iter()
            .filter(|t| t.subject == current && t.predicate.as_str() == format!("{RDF}first"))
        {
            if let Term::NamedNode(node) = &triple.object {
                members.push(node.as_str().to_string());
            }
        }
        next = triples
            .iter()
            .find(|t| t.subject == current && t.predicate.as_str() == format!("{RDF}rest"))
            .map(|t| t.object.clone());
    }
    members
}

/// Every `owl:propertyChainAxiom` list on `subject`, one entry per axiom.
fn chains_for(triples: &[Triple], sup: &str) -> Vec<Vec<String>> {
    let subject = NamedNode::new(sup).unwrap();
    triples
        .iter()
        .filter(|t| {
            t.subject == NamedOrBlankNode::NamedNode(subject.clone())
                && t.predicate.as_str() == format!("{OWL}propertyChainAxiom")
        })
        .map(|t| list_members(triples, &t.object))
        .collect()
}

/// One derived contract property: declared as an object property with a label,
/// the exact union domain and range, and the exact chain axiom.
fn assert_contract(property: &str, domain: &[&str], range: &[&str], chain: &[&str]) {
    let triples = triples();
    let subject = format!("{KG}{property}");
    let domain_iri = format!("{RDFS}domain");
    let range_iri = format!("{RDFS}range");
    assert!(has_iri(
        &triples,
        &subject,
        RDF_TYPE,
        &format!("{OWL}ObjectProperty")
    ));
    let subject_node = NamedNode::new(&subject).unwrap();
    assert!(
        triples.iter().any(|t| {
            t.subject == NamedOrBlankNode::NamedNode(subject_node.clone())
                && t.predicate.as_str() == format!("{RDFS}label")
                && t.object.is_literal()
        }),
        "{property} carries a label"
    );
    let mut expected_domain: Vec<String> = domain.iter().map(|s| s.to_string()).collect();
    expected_domain.sort();
    assert_eq!(
        class_terms(&triples, &subject, &domain_iri),
        expected_domain
    );
    let mut expected_range: Vec<String> = range.iter().map(|s| s.to_string()).collect();
    expected_range.sort();
    assert_eq!(class_terms(&triples, &subject, &range_iri), expected_range);
    let expected_chain: Vec<String> = chain.iter().map(|s| s.to_string()).collect();
    assert_eq!(chains_for(&triples, &subject), vec![expected_chain]);
}

// spec: MEDULLA-CQ-XSRC-R013
#[test]
fn link_key_foundation_terms_are_declared() {
    let triples = triples();
    for (class, parent, label) in [
        ("LinkKey", format!("{BFO}0000031"), "Link Key".to_string()),
        (
            "CdcConnector",
            format!("{KG}SoftwareComponent"),
            "CDC Connector".to_string(),
        ),
    ] {
        let subject = format!("{KG}{class}");
        assert!(has_iri(
            &triples,
            &subject,
            RDF_TYPE,
            &format!("{OWL}Class")
        ));
        assert!(has_iri(
            &triples,
            &subject,
            &format!("{RDFS}subClassOf"),
            &parent
        ));
        assert!(has_label(&triples, &subject, &label));
    }
    for property in ["hasLinkKey", "referencesLinkKey"] {
        let subject = format!("{KG}{property}");
        assert!(has_iri(
            &triples,
            &subject,
            RDF_TYPE,
            &format!("{OWL}ObjectProperty")
        ));
        assert!(has_iri(
            &triples,
            &subject,
            &format!("{RDFS}range"),
            &format!("{KG}LinkKey")
        ));
    }
    for (helper, inverse) in [
        ("linkKeyRecord", "hasLinkKey"),
        ("timelineRecord", "timelineOf"),
    ] {
        assert!(has_iri(
            &triples,
            &format!("{KG}{helper}"),
            &format!("{OWL}inverseOf"),
            &format!("{KG}{inverse}")
        ));
    }
    for (reference, label) in [
        ("timelineOf", "timeline of"),
        ("commitsService", "commits service"),
    ] {
        let subject = format!("{KG}{reference}");
        assert!(has_iri(
            &triples,
            &subject,
            RDF_TYPE,
            &format!("{OWL}ObjectProperty")
        ));
        assert!(has_iri(
            &triples,
            &subject,
            &format!("{RDFS}range"),
            &format!("{KG}LinkKey")
        ));
        assert!(has_iri(
            &triples,
            &subject,
            &format!("{RDFS}subPropertyOf"),
            &format!("{KG}referencesLinkKey")
        ));
        assert!(has_label(&triples, &subject, label));
    }
}

/// Each peer contract that derives a property: its emission relationship and inverse.
const PEER_PAIRS: [(&str, &str); 5] = [
    ("hasHostKey", "hostKeyRecord"),
    ("hasHostnameKey", "hostnameKeyRecord"),
    ("hasMediaKey", "mediaKeyRecord"),
    ("hasDeviceKey", "deviceKeyRecord"),
    ("hasAliasKey", "aliasKeyRecord"),
];

// spec: MEDULLA-CQ-XSRC-R013
#[test]
fn each_peer_contract_has_its_own_pair_under_the_general_one() {
    let triples = triples();
    let sub_property = format!("{RDFS}subPropertyOf");
    for (emission, inverse) in PEER_PAIRS {
        let (emission, inverse) = (format!("{KG}{emission}"), format!("{KG}{inverse}"));
        for (subject, predicate, object) in [
            (
                &emission,
                RDF_TYPE.to_string(),
                format!("{OWL}ObjectProperty"),
            ),
            (&emission, sub_property.clone(), format!("{KG}hasLinkKey")),
            (&emission, format!("{RDFS}range"), format!("{KG}LinkKey")),
            (
                &inverse,
                RDF_TYPE.to_string(),
                format!("{OWL}ObjectProperty"),
            ),
            (&inverse, sub_property.clone(), format!("{KG}linkKeyRecord")),
            (&inverse, format!("{OWL}inverseOf"), emission.clone()),
        ] {
            assert!(
                has_iri(&triples, subject, &predicate, &object),
                "{subject} {predicate} {object}"
            );
        }
    }
    // No property chains over the general pair: it would join the keys of every contract.
    let general = [format!("{KG}hasLinkKey"), format!("{KG}linkKeyRecord")];
    for triple in triples
        .iter()
        .filter(|t| t.predicate.as_str() == format!("{OWL}propertyChainAxiom"))
    {
        assert_ne!(
            list_members(&triples, &triple.object),
            general,
            "{}",
            triple.subject
        );
    }
}

// spec: MEDULLA-CQ-XSRC-R014
#[test]
fn timeline_channel_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "timelineChannel",
        &[&format!("{KG}Incident"), &format!("{KG}Change")],
        &[
            &format!("{KG}MessageChannel"),
            &format!("{KG}MailingList"),
            &format!("{KG}EmailCampaign"),
        ],
        &[&format!("{KG}hasLinkKey"), &format!("{KG}timelineRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R015
#[test]
fn observes_service_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "observesService",
        &[
            &format!("{KG}Monitor"),
            &format!("{KG}Dashboard"),
            &format!("{KG}StatusPage"),
            &format!("{KG}Panel"),
        ],
        &[
            &format!("{KG}LinkKey"),
            &format!("{INFRA}Service"),
            &format!("{KG}BusinessService"),
        ],
        &[
            &format!("{KG}observesService"),
            &format!("{KG}linkKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R016
#[test]
fn same_host_is_declared_with_domain_range_and_chain() {
    let hosts = [
        format!("{PLACEMENT}Host"),
        format!("{KG}Machine"),
        format!("{INFRA}Device"),
        format!("{INFRA}Workload"),
    ];
    let refs: Vec<&str> = hosts.iter().map(String::as_str).collect();
    assert_contract(
        "sameHost",
        &refs,
        &refs,
        &[&format!("{KG}hasHostKey"), &format!("{KG}hostKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R017
#[test]
fn reads_data_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "readsData",
        &[&format!("{KG}Symbol")],
        &[
            &format!("{KG}LinkKey"),
            &format!("{KG}Table"),
            &format!("{KG}Topic"),
            &format!("{KG}Collection"),
        ],
        &[&format!("{KG}readsData"), &format!("{KG}linkKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R018
#[test]
fn same_hostname_is_declared_with_domain_range_and_chain() {
    let edges = [
        format!("{INFRA}ProxyRoute"),
        format!("{INFRA}DnsRecord"),
        format!("{INFRA}DNSRewrite"),
        format!("{INFRA}Tunnel"),
    ];
    let refs: Vec<&str> = edges.iter().map(String::as_str).collect();
    assert_contract(
        "sameHostname",
        &refs,
        &refs,
        &[
            &format!("{KG}hasHostnameKey"),
            &format!("{KG}hostnameKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R019
#[test]
fn loads_process_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "loadsProcess",
        &[&format!("{KG}CalendarEvent"), &format!("{KG}Application")],
        &[&format!("{KG}LinkKey"), &format!("{KG}ProcessModel")],
        &[&format!("{KG}loadsProcess"), &format!("{KG}linkKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R020
#[test]
fn evidences_control_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "evidencesControl",
        &[&format!("{KG}Incident"), &format!("{CATALOG}Asset")],
        &[&format!("{KG}LinkKey"), &format!("{KG}SecurityControl")],
        &[
            &format!("{KG}evidencesControl"),
            &format!("{KG}linkKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R021
#[test]
fn secures_repository_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "securesRepository",
        &[&format!("{KG}Credential"), &format!("{KG}Alert")],
        &[&format!("{KG}LinkKey"), &format!("{KG}Repository")],
        &[
            &format!("{KG}securesRepository"),
            &format!("{KG}linkKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R022
#[test]
fn same_media_item_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "sameMediaItem",
        &[&format!("{KG}MediaItem")],
        &[&format!("{KG}MediaItem")],
        &[&format!("{KG}hasMediaKey"), &format!("{KG}mediaKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R023
#[test]
fn same_device_is_declared_with_domain_range_and_chain() {
    // Single-member unions on both sides: the contract's peer classes are
    // broader than Device, so named-node domain/range typing must not fire.
    assert_contract(
        "sameDevice",
        &[&format!("{INFRA}Device")],
        &[&format!("{INFRA}Device")],
        &[
            &format!("{KG}hasDeviceKey"),
            &format!("{KG}deviceKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R024
#[test]
fn cites_capture_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "citesCapture",
        &[&format!("{KG}Citation"), &format!("{KG}SearchHit")],
        &[&format!("{KG}LinkKey"), &format!("{KG}WebCapture")],
        &[&format!("{KG}citesCapture"), &format!("{KG}linkKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R025
#[test]
fn protected_by_app_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "protectedByApp",
        &[&format!("{KG}Deployment"), &format!("{INFRA}ProxyRoute")],
        &[&format!("{KG}LinkKey"), &format!("{KG}Application")],
        &[
            &format!("{KG}protectedByApp"),
            &format!("{KG}linkKeyRecord"),
        ],
    );
}

// spec: MEDULLA-CQ-XSRC-R026
#[test]
fn tracks_table_is_declared_with_domain_range_and_chain() {
    assert_contract(
        "tracksTable",
        &[&format!("{KG}CdcConnector")],
        &[&format!("{KG}LinkKey"), &format!("{KG}Table")],
        &[&format!("{KG}tracksTable"), &format!("{KG}linkKeyRecord")],
    );
}

// spec: MEDULLA-CQ-XSRC-R027
#[test]
fn declared_contract_properties_gain_the_link_key_chain() {
    let triples = triples();
    // coversService (commercial-v1) and aliasOf (core-foundation) keep their
    // existing declarations; this module adds only their chain axioms.
    assert_eq!(
        chains_for(&triples, &format!("{KG}coversService")),
        vec![vec![
            format!("{KG}commitsService"),
            format!("{KG}linkKeyRecord"),
        ]]
    );
    assert_eq!(
        chains_for(&triples, &format!("{KG}aliasOf")),
        vec![vec![
            format!("{KG}hasAliasKey"),
            format!("{KG}aliasKeyRecord"),
        ]]
    );
    // Neither property is redeclared (no type, domain or range) by this module.
    for property in ["coversService", "aliasOf"] {
        let subject = NamedNode::new(format!("{KG}{property}")).unwrap();
        for predicate in [
            format!("{RDFS}domain"),
            format!("{RDFS}range"),
            RDF_TYPE.to_string(),
        ] {
            assert!(
                !triples.iter().any(|t| {
                    t.subject == NamedOrBlankNode::NamedNode(subject.clone())
                        && t.predicate.as_str() == predicate.as_str()
                }),
                "{property} must not be redeclared with {predicate} here"
            );
        }
    }
    // requiresNutrient keeps its own derivation in nutrition-v1 and gets NO
    // link-key chain (MEDULLA-CQ-XSRC-R027): the module mentions it nowhere.
    let requires_nutrient = NamedNode::new(format!("{KG}requiresNutrient")).unwrap();
    assert!(
        !triples
            .iter()
            .any(|t| { t.subject == NamedOrBlankNode::NamedNode(requires_nutrient.clone()) }),
        "requiresNutrient keeps its nutrition-v1 derivation"
    );
}
