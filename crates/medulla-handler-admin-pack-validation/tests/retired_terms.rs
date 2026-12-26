//! The table of retired addresses and what replaces each one.

use std::collections::BTreeSet;

use medulla_handler_admin_pack_validation::retired_terms::{
    rewrite_text, NAMESPACE_REWRITES, RETIRED_TERMS,
};

// spec: MEDULLA-TYPED-PACKS-R105.10.6
#[test]
fn every_retired_namespace_maps_under_the_one_base() {
    let base = medulla_types::ontology_base::ONTOLOGY_BASE;
    for (old, new) in NAMESPACE_REWRITES {
        assert!(new.starts_with(base), "{old} -> {new}");
        assert!(!old.starts_with(base), "{old} is already under the base");
        let sample = if old.ends_with(['#', '/']) {
            format!("{old}X")
        } else {
            (*old).to_string()
        };
        let rewritten = rewrite_text(&sample).unwrap_or_else(|| panic!("{old} not rewritten"));
        assert!(rewritten.starts_with(base), "{old} -> {rewritten}");
        assert_eq!(rewrite_text(&rewritten), None, "{old} is not idempotent");
    }
}

// spec: MEDULLA-TYPED-PACKS-R105.10.3, MEDULLA-TYPED-PACKS-R105.10.5
#[test]
fn every_retired_term_maps_to_a_live_term_under_the_one_base() {
    let base = medulla_types::ontology_base::ONTOLOGY_BASE;
    let olds: BTreeSet<&str> = RETIRED_TERMS.iter().map(|(old, _)| *old).collect();
    assert_eq!(
        olds.len(),
        RETIRED_TERMS.len(),
        "one entry per retired term"
    );
    for (old, new) in RETIRED_TERMS {
        assert!(
            old.starts_with(base) && new.starts_with(base),
            "{old} -> {new}"
        );
        assert!(!old.ends_with(['#', '/']), "{old} is a whole IRI");
        assert!(!olds.contains(new), "{new} is itself retired");
        assert_eq!(rewrite_text(old).as_deref(), Some(*new), "{old}");
        assert_eq!(rewrite_text(new), None, "{new} is not idempotent");
        // A longer live name that starts with the retired one is kept.
        assert_eq!(rewrite_text(&format!("{old}Shape")), None, "{old}Shape");
    }
    let tool = medulla_types::ontology_iri!("connector-pack#Tool");
    let surface = medulla_types::ontology_iri!("connector-pack#SurfaceTool");
    assert_eq!(
        rewrite_text(&format!("<{tool}> <{tool}>")).as_deref(),
        Some(format!("<{surface}> <{surface}>").as_str())
    );
    // A retired-namespace IRI whose rewrite is a retired term lands on the
    // live term in one call.
    assert_eq!(
        rewrite_text("http://knuckles.team/kg/connector-pack#Tool").as_deref(),
        Some(surface)
    );
}

// spec: MEDULLA-TYPED-PACKS-R105.10.6
#[test]
fn rewrites_follow_the_published_map() {
    let cases = [
        ("http://knuckles.team/kg#Person", "core#Person"),
        ("http://knuckles.team/kg", "core"),
        (
            "http://knuckles.team/kg/infrastructure#Host",
            "core#Machine",
        ),
        ("http://knuckles.team/kg/commercial", "commercial"),
        (
            "http://knuckles.team/kg/arbora#CredentialLease",
            "admission#CredentialLease",
        ),
        (
            "http://knuckles.team/kg/artcraft/cadcraft#Part",
            "connector/cadcraft#Part",
        ),
        (
            "http://knuckles.team/kg/concept/AU/KG/memory",
            "concept#KG/memory",
        ),
        (
            "http://knuckles.team/kg/concept/EG/KG/memory",
            "concept#KG/memory",
        ),
        (
            "http://knuckles.team/kg/scheme/AU",
            "concept-scheme#governed-concepts",
        ),
        (
            "http://knuckles.team/kg/scheme/EG",
            "concept-scheme#governed-concepts",
        ),
        ("http://knuckles.team/kg/pillar/ORCH", "pillar#ORCH"),
        (
            "http://knuckles.team/xsrc#supplier-acme",
            "source-record#supplier-acme",
        ),
        ("http://knuckles.team/test/recorded#a", "test/recorded#a"),
        ("http://medulla/owl#confidence", "reasoning#confidence"),
        (
            "http://epistemic-graph/owl#confidence",
            "reasoning#confidence",
        ),
        (
            "http://agent-utilities.dev/ontology#HardwareNode",
            "core#Machine",
        ),
        (
            "https://agent-utilities.dev/ontology#PlatformService",
            "infrastructure#PlatformService",
        ),
        (
            "https://knuckles-team.github.io/scion-sdk/breaker#Open",
            "circuit-breaker#Open",
        ),
        (
            "https://knuckles-team.github.io/agent-connector-sdk/access#AccessContract",
            "access#AccessContract",
        ),
    ];
    for (old, new) in cases {
        assert_eq!(
            rewrite_text(old).as_deref(),
            Some(format!("{}{new}", medulla_types::ontology_base::ONTOLOGY_BASE).as_str()),
            "{old}"
        );
    }
    // A look-alike host is not a retired namespace.
    assert_eq!(rewrite_text("http://knuckles.team/kgx"), None);
    // Text around a retired IRI is kept.
    assert_eq!(
        rewrite_text("a <http://knuckles.team/kg#A> b").as_deref(),
        Some(
            format!(
                "a <{}core#A> b",
                medulla_types::ontology_base::ONTOLOGY_BASE
            )
            .as_str()
        )
    );
}
