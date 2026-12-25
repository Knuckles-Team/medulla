use super::SourceApprovalEvent::{Approve, ChangeCovered, Retract};
use super::SourceApprovalState::{Approved, Ended, Proposed};
use super::*;
use crate::{GraphSchemaSources, SchemaSourceOrigin};

const HEAD: &str = "@prefix vg: <https://knuckles-team.github.io/ontology/virtual-graph#> .\n\
     @prefix k: <urn:t:> .\n";
const APPROVED: &str = "k:a a vg:SourceConnection ; vg:endpointRef k:e .\n\
     k:c a vg:MetadataContract ; vg:contractSource k:a .\n\
     k:m a vg:VirtualMapping ; vg:mapsContract k:c ; vg:approved true ;\n\
       vg:hasPredicateFieldPair [ vg:field \"title\" ] .";
const FOREIGN: &str = "k:c vg:contractSource k:b .";
const MAPPING: &str = "urn:t:m";

fn attach(sources: &mut GraphSchemaSources, id: &str, text: &str) -> bool {
    attach_revision(sources, id, 1, text)
}

/// Attach one version of a document. The versions of a pack advance.
fn attach_revision(sources: &mut GraphSchemaSources, id: &str, revision: u64, text: &str) -> bool {
    let origin = match id.split_once(':') {
        Some(("pack", connector)) => SchemaSourceOrigin::Pack {
            connector: connector.to_string(),
            record_id: format!("connector-pack:{connector}:{revision}"),
            tenant: None,
        },
        Some((_, name)) => SchemaSourceOrigin::Admin {
            name: name.to_string(),
        },
        None => SchemaSourceOrigin::Operator,
    };
    let document: Arc<str> = Arc::from(format!("{HEAD}{text}"));
    let source = GraphSchemaSource::new(origin, None, Some(document), 1).unwrap();
    sources.attach_dynamic(id.to_string(), source).unwrap()
}

fn state(sources: &GraphSchemaSources) -> SourceApprovalState {
    sources.approvals.state(MAPPING)
}

// spec: MEDULLA-SRC-AUTH-R003.8
#[test]
fn every_edge_and_refusal_of_the_source_approval() {
    for from in [Proposed, Approved, Ended] {
        assert_eq!(from.apply(Approve, true), Ok(Approved));
        assert_eq!(from.apply(Approve, false), Ok(Ended));
    }
    for from in [Approved, Ended] {
        assert_eq!(from.apply(ChangeCovered, true), Ok(Ended));
        assert_eq!(from.apply(Retract, true), Ok(Proposed));
    }
    for event in [ChangeCovered, Retract] {
        assert!(Proposed.apply(event, true).is_err());
    }
    assert_eq!(SOURCE_APPROVAL_MACHINE.edges.len(), 10);
}

// spec: MEDULLA-SRC-AUTH-R003.8
#[test]
fn an_ended_approval_comes_back_only_from_an_operator() {
    let mut sources = GraphSchemaSources::default();
    assert!(attach(&mut sources, "admin:one", APPROVED));
    assert_eq!(state(&sources), Approved);

    attach(&mut sources, "pack:a", FOREIGN);
    assert_eq!(state(&sources), Ended);
    let ended: Vec<_> = sources.approvals.ended().collect();
    assert_eq!(ended[0].0, MAPPING);
    assert!(ended[0].1.contains("'pack:a'"), "{}", ended[0].1);
    // While the statement is there an operator can not approve past it.
    attach(&mut sources, "admin:one", APPROVED);
    assert_eq!(state(&sources), Ended);

    // The statement is taken back, by another version of the pack or by its removal.
    attach_revision(&mut sources, "pack:a", 2, "k:x a vg:MetadataContract .");
    assert_eq!(state(&sources), Ended);
    assert!(sources.detach_dynamic("pack:a"));
    assert_eq!(state(&sources), Ended);
    // The store keeps it ended as well.
    let bytes = rmp_serde::to_vec_named(&sources).unwrap();
    let mut loaded: GraphSchemaSources = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(loaded, sources);

    // The same document again is the act of an operator, and it is a change to be stored.
    assert!(attach(&mut loaded, "admin:one", APPROVED));
    assert_eq!(state(&loaded), Approved);
    assert_eq!(loaded.approvals.ended().count(), 0);
}

// spec: MEDULLA-SRC-AUTH-R003.8
#[test]
fn an_operator_who_changes_what_is_covered_has_to_approve_again() {
    let mut sources = GraphSchemaSources::default();
    attach(&mut sources, "admin:one", APPROVED);
    attach(
        &mut sources,
        "admin:two",
        "k:x vg:url \"https://x.example\" .",
    );
    assert_eq!(state(&sources), Approved);
    attach(
        &mut sources,
        "admin:two",
        "k:e vg:url \"https://b.example\" .",
    );
    assert_eq!(state(&sources), Ended);
    attach(&mut sources, "admin:one", APPROVED);
    assert_eq!(state(&sources), Approved);
    // Without a document that states it there is no approval, and none to come back to.
    sources.detach_dynamic("admin:one");
    assert_eq!(state(&sources), Proposed);
    assert!(sources.approvals.is_empty());
}

// spec: MEDULLA-SRC-AUTH-R003.8
#[test]
fn a_store_of_an_earlier_release_keeps_the_approvals_it_states() {
    #[derive(Serialize)]
    struct Earlier<'a> {
        core: BTreeMap<String, ()>,
        dynamic: &'a BTreeMap<String, GraphSchemaSource>,
    }
    let mut sources = GraphSchemaSources::default();
    attach(&mut sources, "admin:one", APPROVED);
    let earlier = |sources: &GraphSchemaSources| {
        let earlier = Earlier {
            core: BTreeMap::new(),
            dynamic: &sources.dynamic,
        };
        rmp_serde::to_vec_named(&earlier).unwrap()
    };
    let bytes = earlier(&sources);
    let loaded: GraphSchemaSources = rmp_serde::from_slice(&bytes).unwrap();
    assert_eq!(state(&loaded), Approved);
    let stored: crate::stored::StoredSchemaSources = rmp_serde::from_slice(&bytes).unwrap();
    assert!(!stored.is_current(), "the upgrade writes the approvals");
    attach(&mut sources, "pack:a", FOREIGN);
    let loaded: GraphSchemaSources = rmp_serde::from_slice(&earlier(&sources)).unwrap();
    assert_eq!(state(&loaded), Ended);
}
