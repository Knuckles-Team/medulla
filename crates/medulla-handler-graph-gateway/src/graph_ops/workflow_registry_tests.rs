//! Workflow registry write proofs (MEDULLA-DECISION-ENGINE-R166.3, R166.4).

use super::workflow_registry::{admit_registration, Admitted, REFUSALS};
use medulla_graph_core::graph::GraphCore;
use medulla_method_contract::contract::ServerErrorCode;
use medulla_server_mutation::mutation::apply_coalescable_write;
use medulla_work_types_orchestration::orchestration::workflows::{
    read_registration, WorkflowIdentity, WorkflowLifecycle, WorkflowRegistrationEntry,
    WorkflowRegistryError, WorkflowStep,
};

const TENANT: &str = "tenant-a";

fn identity() -> WorkflowIdentity {
    WorkflowIdentity {
        workflow_id: "summarize".into(),
        version: "1.2.0".into(),
        content_digest: format!("sha256:{}", "a".repeat(64)),
    }
}

fn registration(identity: WorkflowIdentity) -> WorkflowRegistrationEntry {
    WorkflowRegistrationEntry {
        identity,
        owner_scope: String::new(),
        lifecycle: WorkflowLifecycle::Active,
        steps: Vec::new(),
        steps_digest: None,
        summary: None,
        questions: Vec::new(),
        skills: Vec::new(),
    }
}

fn stored(
    core: &GraphCore,
    identity: &WorkflowIdentity,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    core.get_node_properties(&WorkflowRegistrationEntry::node_id(identity))
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
}

// spec: MEDULLA-DECISION-ENGINE-R166
// spec: MEDULLA-DECISION-ENGINE-R166.3
#[test]
fn register_read_and_refuse_unknown() {
    let core = GraphCore::new();
    let request = registration(identity());
    let Admitted::Write(write, entry) =
        admit_registration(&core, TENANT, "scope-a", &request).unwrap()
    else {
        panic!("a first registration writes");
    };
    apply_coalescable_write(&core, &write).unwrap();

    let read =
        read_registration(stored(&core, &identity()).as_ref(), "scope-a", &identity()).unwrap();
    assert_eq!(read, entry);
    assert_eq!(read.identity.workflow_id, "summarize");
    assert_eq!(read.identity.version, "1.2.0");
    assert_eq!(read.identity.content_digest, identity().content_digest);
    assert_eq!(read.owner_scope, "scope-a");

    // A second tenant cannot read it.
    assert_eq!(
        read_registration(stored(&core, &identity()).as_ref(), "scope-b", &identity()),
        Err(WorkflowRegistryError::Unauthorized)
    );
    // Registration is idempotent.
    match admit_registration(&core, TENANT, "scope-a", &request).unwrap() {
        Admitted::Same(again) => assert_eq!(again, entry),
        Admitted::Write(..) => panic!("an equal registration commits nothing"),
    }
    // An unknown identity refuses.
    let mut unknown = identity();
    unknown.version = "2.0.0".into();
    assert_eq!(
        read_registration(stored(&core, &unknown).as_ref(), "scope-a", &unknown),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
}

// spec: MEDULLA-ORCH-VOCAB-R815.9
#[test]
fn reactivating_a_withdrawn_workflow_refuses() {
    let core = GraphCore::new();
    // A first registration must be active.
    let mut first = registration(identity());
    first.lifecycle = WorkflowLifecycle::Stale;
    let refused = admit_registration(&core, TENANT, "scope-a", &first).unwrap_err();
    assert_eq!(refused, "INVALID_ARGUMENT: a first registration is active");
    assert_eq!(core.node_count(), 0);

    let Admitted::Write(write, _) =
        admit_registration(&core, TENANT, "scope-a", &registration(identity())).unwrap()
    else {
        panic!("a first registration writes");
    };
    apply_coalescable_write(&core, &write).unwrap();

    let mut withdrawn = registration(identity());
    withdrawn.lifecycle = WorkflowLifecycle::Withdrawn;
    let Admitted::Write(write, _) =
        admit_registration(&core, TENANT, "scope-a", &withdrawn).unwrap()
    else {
        panic!("withdrawing an active workflow writes");
    };
    apply_coalescable_write(&core, &write).unwrap();

    let refused =
        admit_registration(&core, TENANT, "scope-a", &registration(identity())).unwrap_err();
    assert!(refused.starts_with("TRANSITION_REFUSED: "), "{refused}");
    assert!(refused.contains("terminal_state"), "{refused}");
    let held = stored(&core, &identity()).expect("the node stays");
    assert_eq!(held["lifecycle"], "withdrawn");
}

// spec: MEDULLA-DECISION-ENGINE-R166.4
#[test]
fn unknown_identity_refuses_without_default() {
    let core = GraphCore::new();
    let mut no_id = identity();
    no_id.workflow_id.clear();
    let mut no_version = identity();
    no_version.version.clear();
    let mut bad_digest = identity();
    bad_digest.content_digest = "md5:zz".into();
    for (bad, code) in [
        (no_id, "WORKFLOW_ID_MISSING"),
        (no_version, "WORKFLOW_VERSION_MISSING"),
        (bad_digest, "WORKFLOW_DIGEST_INVALID"),
    ] {
        let refused = admit_registration(&core, TENANT, "scope-a", &registration(bad)).unwrap_err();
        assert!(refused.starts_with(code), "{refused}");
    }
    assert_eq!(core.node_count(), 0, "a refused register writes nothing");

    let mut foreign = registration(identity());
    foreign.owner_scope = "scope-b".into();
    let refused = admit_registration(&core, TENANT, "scope-a", &foreign).unwrap_err();
    assert!(refused.starts_with("WORKFLOW_UNAUTHORIZED"), "{refused}");

    assert_eq!(
        read_registration(None, "scope-a", &identity()),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
    assert_eq!(
        WorkflowRegistryError::IdentityUnknown.code(),
        "WORKFLOW_IDENTITY_UNKNOWN"
    );
}

// spec: MEDULLA-DECISION-ENGINE-R166.4
#[test]
fn codes_are_unique_and_stable() {
    let mut sorted = REFUSALS.to_vec();
    sorted.sort_unstable();
    sorted.dedup();
    assert_eq!(sorted.len(), REFUSALS.len());
    for code in REFUSALS {
        assert!(
            ServerErrorCode::ALL
                .iter()
                .any(|item| item.as_str() == *code),
            "{code} is not a ServerErrorCode"
        );
    }
}

// spec: MEDULLA-DECISION-ENGINE-R166.7
#[test]
fn declared_skills_are_stored_and_read_back_and_a_bad_declaration_refuses() {
    use medulla_work_types_orchestration::orchestration::workflows::WorkflowSkill;
    let skill = |id: &str| WorkflowSkill {
        component_id: id.into(),
        kind: "skill".into(),
        definition_digest: format!("sha256:{id}"),
    };
    let core = GraphCore::new();
    let mut request = registration(identity());
    request.skills = vec![skill("skill-a"), skill("skill-b")];
    let Admitted::Write(write, entry) =
        admit_registration(&core, TENANT, "scope-a", &request).unwrap()
    else {
        panic!("a first registration writes");
    };
    apply_coalescable_write(&core, &write).unwrap();
    let read =
        read_registration(stored(&core, &identity()).as_ref(), "scope-a", &identity()).unwrap();
    assert_eq!(read.skills, request.skills);
    assert_eq!(read, entry);

    // The same declaration again commits nothing; another declaration updates the node.
    assert!(matches!(
        admit_registration(&core, TENANT, "scope-a", &request).unwrap(),
        Admitted::Same(_)
    ));
    request.skills = vec![skill("skill-a")];
    let Admitted::Write(write, _) = admit_registration(&core, TENANT, "scope-a", &request).unwrap()
    else {
        panic!("another skill list writes");
    };
    apply_coalescable_write(&core, &write).unwrap();
    let read =
        read_registration(stored(&core, &identity()).as_ref(), "scope-a", &identity()).unwrap();
    assert_eq!(read.skills, vec![skill("skill-a")]);

    // A registration declaring no skills reads none.
    let other = GraphCore::new();
    let Admitted::Write(write, _) =
        admit_registration(&other, TENANT, "scope-a", &registration(identity())).unwrap()
    else {
        panic!("a first registration writes");
    };
    apply_coalescable_write(&other, &write).unwrap();
    let read =
        read_registration(stored(&other, &identity()).as_ref(), "scope-a", &identity()).unwrap();
    assert!(read.skills.is_empty());

    // A foreign kind, a duplicate and an empty digest refuse and write nothing.
    let fresh = GraphCore::new();
    let mut wrong_kind = registration(identity());
    wrong_kind.skills = vec![WorkflowSkill {
        kind: "tool".into(),
        ..skill("skill-a")
    }];
    let mut twice = registration(identity());
    twice.skills = vec![skill("skill-a"), skill("skill-a")];
    let mut undigested = registration(identity());
    undigested.skills = vec![WorkflowSkill {
        definition_digest: " ".into(),
        ..skill("skill-a")
    }];
    for bad in [wrong_kind, twice, undigested] {
        let refused = admit_registration(&fresh, TENANT, "scope-a", &bad).unwrap_err();
        assert!(
            refused.starts_with("INVALID_ARGUMENT: workflow skills"),
            "{refused}"
        );
    }
    assert_eq!(fresh.node_count(), 0);
}

// spec: MEDULLA-DECISION-ENGINE-R166.8
#[test]
fn a_registration_keeps_its_steps_with_a_digest_of_its_own() {
    let step = |id: &str, deps: &[&str]| WorkflowStep {
        step_id: id.into(),
        depends_on: deps.iter().map(|dep| dep.to_string()).collect(),
        ..Default::default()
    };
    let core = GraphCore::new();
    let mut request = registration(identity());
    request.steps = vec![step("write", &["read"]), step("read", &[])];
    let Admitted::Write(write, entry) =
        admit_registration(&core, TENANT, "scope-a", &request).unwrap()
    else {
        panic!("a first registration writes");
    };
    apply_coalescable_write(&core, &write).unwrap();
    let read =
        read_registration(stored(&core, &identity()).as_ref(), "scope-a", &identity()).unwrap();
    assert_eq!(read, entry);
    assert_eq!(read.steps, request.steps);
    let digest = read.steps_digest.clone().expect("steps have a digest");
    assert_ne!(digest, read.identity.content_digest);

    // The same steps commit nothing, stated with the digest or without it; other steps write.
    request.steps_digest = Some(digest.clone());
    assert!(matches!(
        admit_registration(&core, TENANT, "scope-a", &request).unwrap(),
        Admitted::Same(_)
    ));
    let mut turned = request.clone();
    turned.steps.reverse();
    assert_eq!(turned.digest_of_steps(), Some(digest));
    let mut more = request.clone();
    more.steps.push(step("check", &["write"]));
    assert!(
        admit_registration(&core, TENANT, "scope-a", &more)
            .unwrap_err()
            .contains("steps_digest"),
        "a digest of other steps is refused"
    );
    more.steps_digest = None;
    assert!(matches!(
        admit_registration(&core, TENANT, "scope-a", &more).unwrap(),
        Admitted::Write(..)
    ));

    // An unknown dependency and a cycle refuse and write nothing.
    let fresh = GraphCore::new();
    for steps in [
        vec![step("a", &["gone"])],
        vec![step("a", &["b"]), step("b", &["a"])],
    ] {
        let mut bad = registration(identity());
        bad.steps = steps;
        let refused = admit_registration(&fresh, TENANT, "scope-a", &bad).unwrap_err();
        assert!(refused.starts_with("INVALID_ARGUMENT"), "{refused}");
    }
    assert_eq!(fresh.node_count(), 0);
}
