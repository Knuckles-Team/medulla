//! More matches than one record holds (MEDULLA-DECISION-ENGINE-R065.1).

use super::*;
use crate::decision_record::tests::{commit_context, decided, request, seed_library, TENANT};
use crate::decision_record::DecisionRecordExt;
use medulla_agent_types::agent_component::{
    AgentComponentKind, AgentComponentPublishRequest, ComponentDependency,
};
use medulla_decision_statistical_types::decision::tool_set::ToolSet;
use medulla_persistence_records::agent_component::test_component_draft;
use medulla_persistence_records::agent_fixtures::{mutation_context, open_agent_store};
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_types_contract::contract::BoundedVec;

/// Ninety tools that provide nothing the question asks for, with ids before those of the library.
fn add_others(store: &AgentLibraryStore) {
    for nonce in 0..90 {
        let mut component = test_component_draft(TENANT, &format!("a-tool-{nonce:02}"));
        component.kind = AgentComponentKind::Tool;
        let key = format!("other:{nonce}");
        let context = mutation_context(store, TENANT, &key, nonce, 0, "agent-component:publish");
        let publish = AgentComponentPublishRequest {
            context,
            evaluation_receipt_digest: None,
            component,
            body: None,
        };
        store.publish_component(publish, None).expect("publishes");
    }
}

fn matches(store: &AgentLibraryStore) -> Vec<AgentComponentEntry> {
    let scope = request(TENANT).candidates;
    let found = store.assembly_candidates(TENANT, &scope, &ToolSet::default());
    found.expect("every match is read")
}

fn ids(entries: &[AgentComponentEntry]) -> Vec<&str> {
    entries.iter().map(|e| e.component_id.as_str()).collect()
}

// spec: MEDULLA-DECISION-ENGINE-R065.1
#[test]
fn the_best_of_many_matches_are_kept_and_the_record_says_how_many_there_were() {
    let (_dir, store) = open_agent_store();
    seed_library(&store, TENANT);
    let few = matches(&store).len();
    assert_eq!(decided(&store, TENANT).record.inputs.candidate_cut, None);
    add_others(&store);
    let found = matches(&store);
    assert_eq!(found.len(), few + 90);

    let (best, cut) = best_candidates(found.clone(), &request(TENANT)).unwrap();
    let cut = cut.expect("some are left out");
    assert_eq!(best.len(), MAX_ASSEMBLY_CANDIDATES);
    assert_eq!(cut.matched, found.len() as u64);
    assert!(cut.last_rank >= best.len() as u64 && cut.last_rank <= cut.matched);
    // What the question needs is in, and so is the one component of each other kind.
    for id in ["tool-web", "model-a", "prompt-a", "skill-a", "ontology-a"] {
        assert!(ids(&best).contains(&id), "{id}");
    }
    let again = best_candidates(found, &request(TENANT)).unwrap();
    assert_eq!((again.0, again.1), (best, Some(cut)));

    // The decision is made over the best, says so, and is committed: the commit ranks the same.
    let record = decided(&store, TENANT).record;
    assert_eq!(record.inputs.candidates.len(), MAX_ASSEMBLY_CANDIDATES);
    let cut = record
        .inputs
        .candidate_cut
        .as_ref()
        .expect("the cut is recorded");
    assert_eq!(cut.matched, few as u64 + 90);
    let digest = record.inputs.catalog_digest.clone();
    let context = commit_context(&store, TENANT, "commit-best", 200);
    store
        .commit_decision_record(context, &record, &digest, (None, &|_: &str| true))
        .expect("commits");
}

// spec: MEDULLA-DECISION-ENGINE-R065.1
#[test]
fn a_component_the_question_names_is_never_left_out_and_a_denied_one_never_kept() {
    let (_dir, store) = open_agent_store();
    seed_library(&store, TENANT);
    add_others(&store);
    let found = matches(&store);
    let (best, _) = best_candidates(found.clone(), &request(TENANT)).unwrap();
    let left_out: Vec<&AgentComponentEntry> =
        found.iter().filter(|entry| !best.contains(entry)).collect();

    let mut asked = request(TENANT);
    let pins = left_out.iter().map(|entry| ComponentDependency {
        component_id: entry.component_id.clone(),
        kind: entry.kind,
        definition_digest: entry.definition_digest.clone(),
    });
    asked.requirements.pins = BoundedVec::new(pins.collect()).unwrap();
    let denied = best[0].component_id.clone();
    asked.requirements.denies = BoundedVec::new(vec![denied.clone()]).unwrap();
    let (kept, _) = best_candidates(found.clone(), &asked).unwrap();
    for entry in left_out {
        assert!(kept.contains(entry), "{}", entry.component_id);
    }
    assert!(!ids(&kept).contains(&denied.as_str()));
    assert!(ids(&kept).contains(&"tool-web"));
}
