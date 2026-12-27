//! Workflow registry read proofs (MEDULLA-DECISION-ENGINE-R166.3, R166.4).

use medulla_graph_core::graph::GraphCore;
use medulla_server_api_knob_config::seen_workflows::seen_workflow;
use medulla_work_types_orchestration::orchestration::workflows::{
    WorkflowHolder, WorkflowIdentity, WorkflowLifecycle, WorkflowRegistrationEntry,
    WorkflowRegistryError,
};

fn identity() -> WorkflowIdentity {
    WorkflowIdentity {
        workflow_id: "summarize".into(),
        version: "1.2.0".into(),
        content_digest: format!("sha256:{}", "a".repeat(64)),
    }
}

fn holder(scope: &str) -> WorkflowHolder<'_> {
    WorkflowHolder {
        tenant_scope: scope,
        person: Some("alice"),
    }
}

fn read_from_core(
    core: &GraphCore,
    scope: &str,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    seen_workflow(core, |_, _| true, holder(scope), identity)
}

fn seeded(scope: &str) -> GraphCore {
    let core = GraphCore::new();
    let entry = WorkflowRegistrationEntry {
        identity: identity(),
        owner_scope: scope.into(),
        owner: None,
        owner_ref: Some(holder(scope).reference()),
        lifecycle: WorkflowLifecycle::Active,
        steps: Vec::new(),
        steps_digest: None,
        summary: None,
        questions: Vec::new(),
        skills: Vec::new(),
    };
    core.add_node(
        entry.node_id(),
        rmp_serde::to_vec_named(&entry.node_properties("tenant-a", holder(scope))).unwrap(),
    );
    core
}

// spec: MEDULLA-DECISION-ENGINE-R166.3
#[test]
fn read_returns_the_stored_registration_to_its_owner_only() {
    let core = seeded("scope-a");
    let read = read_from_core(&core, "scope-a", &identity()).unwrap();
    assert_eq!(read.identity, identity());
    assert_eq!(read.lifecycle, WorkflowLifecycle::Active);
    assert_eq!(
        read_from_core(&core, "scope-b", &identity()),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
}

// spec: MEDULLA-DECISION-ENGINE-R166.4
#[test]
fn read_of_an_unknown_identity_refuses_and_returns_no_default() {
    let core = GraphCore::new();
    assert_eq!(
        read_from_core(&core, "scope-a", &identity()),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
    let mut other = identity();
    other.version = "9.9.9".into();
    assert_eq!(
        read_from_core(&seeded("scope-a"), "scope-a", &other),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
}
