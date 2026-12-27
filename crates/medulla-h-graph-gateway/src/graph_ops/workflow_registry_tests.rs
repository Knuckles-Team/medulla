//! Workflow registry write proofs (MEDULLA-DECISION-ENGINE-R166.3, R166.4).

use super::workflow_registry::{admit_registration, Admitted, Registrar, REFUSALS};
use medulla_graph_core::graph::GraphCore;
use medulla_h_graph_ops::graph_ops::policy_source::apply_node_write;
use medulla_server_api_knob_config::seen_workflows::seen_workflow;
use medulla_types_contract::contract::ServerErrorCode;
use medulla_work_types_orchestration::orchestration::workflows::{
    WorkflowHolder, WorkflowIdentity, WorkflowLifecycle, WorkflowOwner, WorkflowRegistrationEntry,
    WorkflowRegistryError, WorkflowStep,
};

const TENANT: &str = "tenant-a";

fn identity() -> WorkflowIdentity {
    WorkflowIdentity {
        workflow_id: "summarize".into(),
        version: "1.2.0".into(),
        content_digest: String::new(),
    }
}

/// The person `who` of the scope `scope`, who may not write for the tenant.
fn person<'a>(who: &'a str, scope: &'a str) -> Registrar<'a> {
    Registrar {
        tenant_id: TENANT,
        tenant_scope: scope,
        person: Some(who),
        process: false,
        for_the_tenant: false,
    }
}

const ALICE: &str = "alice";

fn admit(core: &GraphCore, request: &WorkflowRegistrationEntry) -> Result<Admitted, String> {
    admit_registration(core, person(ALICE, "scope-a"), request)
}

/// Admit, commit, and answer what the engine answers.
fn put(
    core: &GraphCore,
    registrar: Registrar<'_>,
    request: &WorkflowRegistrationEntry,
) -> Result<WorkflowRegistrationEntry, String> {
    match admit_registration(core, registrar, request)? {
        Admitted::Same(entry) => Ok(entry),
        Admitted::Write(write, entry) => {
            assert!(apply_node_write(core, &write)?, "nothing raced");
            Ok(entry)
        }
    }
}

fn seen(
    core: &GraphCore,
    who: &str,
    scope: &str,
    identity: &WorkflowIdentity,
) -> Result<WorkflowRegistrationEntry, WorkflowRegistryError> {
    let reader = WorkflowHolder {
        tenant_scope: scope,
        person: Some(who),
    };
    // The row rule of the store, for the rows these tests write.
    let sees = |_: &str, row: &[u8]| {
        let row = medulla_types::msgpack::decode_property_object(row).unwrap();
        row["_shared_scope"] == "org" || row["_owner_id"] == who
    };
    seen_workflow(core, sees, reader, identity)
}

fn registration(identity: WorkflowIdentity) -> WorkflowRegistrationEntry {
    WorkflowRegistrationEntry {
        identity,
        owner_scope: String::new(),
        owner: None,
        owner_ref: None,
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
    entry: &WorkflowRegistrationEntry,
) -> Option<serde_json::Map<String, serde_json::Value>> {
    core.get_node_properties(&entry.node_id())
        .and_then(|blob| medulla_types::msgpack::decode_property_object(&blob).ok())
}

// spec: MEDULLA-DECISION-ENGINE-R166
// spec: MEDULLA-DECISION-ENGINE-R166.3
#[test]
fn register_read_and_refuse_unknown() {
    let core = GraphCore::new();
    let request = registration(identity());
    let entry = put(&core, person(ALICE, "scope-a"), &request).unwrap();
    let named = entry.identity.clone();
    assert_eq!(named.content_digest, request.digest_of_content());
    assert_eq!(seen(&core, ALICE, "scope-a", &named).unwrap(), entry);
    assert_eq!(entry.owner_scope, "scope-a");
    assert_eq!(entry.owner, Some(WorkflowOwner::Mine));

    // Another tenant reads nothing, and learns nothing.
    assert_eq!(
        seen(&core, ALICE, "scope-b", &named),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
    // Registration is idempotent, also as the engine answered it.
    for again in [&request, &entry] {
        match admit(&core, again).unwrap() {
            Admitted::Same(same) => assert_eq!(same, entry),
            Admitted::Write(..) => panic!("an equal registration commits nothing"),
        }
    }
    // An unknown identity refuses.
    let mut unknown = named;
    unknown.version = "2.0.0".into();
    assert_eq!(
        seen(&core, ALICE, "scope-a", &unknown),
        Err(WorkflowRegistryError::IdentityUnknown)
    );
}

// spec: MEDULLA-DECISION-ENGINE-R166.10
#[test]
fn a_registration_belongs_to_one_person_or_to_the_tenant() {
    let core = GraphCore::new();
    let (alice, bob) = (person(ALICE, "scope-a"), person("bob", "scope-a"));
    let process = Registrar {
        process: true,
        for_the_tenant: true,
        ..person("process", "scope-a")
    };
    let mut request = registration(identity());
    request.summary = Some("Pay a bill".into());
    let of_alice = put(&core, alice, &request).unwrap();

    // Bob does not see it, and what he registers under the same names is his own.
    assert!(seen(&core, "bob", "scope-a", &of_alice.identity).is_err());
    let mut other = registration(identity());
    other.summary = Some("Send a bill".into());
    let of_bob = put(&core, bob, &other).unwrap();
    assert_ne!(of_bob.node_id(), of_alice.node_id());
    assert_ne!(of_bob.owner_ref, of_alice.owner_ref);
    assert_eq!(
        seen(&core, ALICE, "scope-a", &of_alice.identity).unwrap(),
        of_alice
    );

    // His withdrawal of hers is that of one he never registered, whether hers is there or not.
    let mut withdrawn = request.clone();
    withdrawn.lifecycle = WorkflowLifecycle::Withdrawn;
    let absent = put(&GraphCore::new(), person("carol", "scope-a"), &withdrawn).unwrap_err();
    let hers = put(&core, person("carol", "scope-a"), &withdrawn).unwrap_err();
    assert_eq!(hers, absent);
    let mut named = of_alice.clone();
    named.lifecycle = WorkflowLifecycle::Withdrawn;
    let refused = put(&core, bob, &named).unwrap_err();
    assert!(refused.starts_with("WORKFLOW_UNAUTHORIZED"), "{refused}");
    for owner in [WorkflowOwner::Tenant, WorkflowOwner::Shared] {
        let mut asked = request.clone();
        asked.owner = Some(owner);
        let refused = put(&core, bob, &asked).unwrap_err();
        assert!(refused.starts_with("WORKFLOW_UNAUTHORIZED"), "{refused}");
    }

    // The process registers for the tenant unless it says otherwise, and each member reads it.
    let mut common = registration(identity());
    common.summary = Some("The way we pay".into());
    let of_tenant = put(&core, process, &common).unwrap();
    assert_eq!(of_tenant.owner, Some(WorkflowOwner::Tenant));
    for who in [ALICE, "bob"] {
        let seen = seen(&core, who, "scope-a", &of_tenant.identity).unwrap();
        assert_eq!(seen, of_tenant);
    }
    assert_eq!(core.node_count(), 3);
    withdrawn.owner = Some(WorkflowOwner::Mine);
    let gone = put(&core, alice, &withdrawn).unwrap();
    assert_eq!(gone.lifecycle, WorkflowLifecycle::Withdrawn);
}

// spec: MEDULLA-DECISION-ENGINE-R166.10
#[test]
fn a_version_keeps_its_content() {
    let core = GraphCore::new();
    let mut request = registration(identity());
    request.summary = Some("Pay a bill".into());
    request.questions = vec!["How do I pay?".into(), "Who pays?".into()];
    let first = put(&core, person(ALICE, "scope-a"), &request).unwrap();
    let mut turned = request.clone();
    turned.questions.reverse();
    assert!(matches!(admit(&core, &turned).unwrap(), Admitted::Same(same) if same == first));

    let mut changed = request.clone();
    changed.summary = Some("Pay two bills".into());
    let refused = admit(&core, &changed).unwrap_err();
    assert!(
        refused.starts_with("WORKFLOW_DIGEST_INVALID") && refused.contains("new version"),
        "{refused}"
    );
    changed.identity.version = "1.3.0".into();
    put(&core, person(ALICE, "scope-a"), &changed).unwrap();

    // A digest that is sent must be the one of the content.
    changed.identity.version = "1.4.0".into();
    changed.identity.content_digest = first.identity.content_digest.clone();
    let refused = admit(&core, &changed).unwrap_err();
    assert!(refused.starts_with("WORKFLOW_DIGEST_INVALID"), "{refused}");
    changed.identity.content_digest = changed.digest_of_content();
    assert!(matches!(
        admit(&core, &changed).unwrap(),
        Admitted::Write(..)
    ));

    // Two registrations of one version at the same time: the second write finds the first.
    let fresh = GraphCore::new();
    let Admitted::Write(one, _) = admit(&fresh, &request).unwrap() else {
        panic!("a first registration writes");
    };
    let mut second = request.clone();
    second.summary = None;
    let Admitted::Write(two, _) = admit(&fresh, &second).unwrap() else {
        panic!("a first registration writes");
    };
    assert_eq!(apply_node_write(&fresh, &one), Ok(true));
    assert_eq!(apply_node_write(&fresh, &two), Ok(false));
}

// spec: MEDULLA-ORCH-VOCAB-R815.9
#[test]
fn reactivating_a_withdrawn_workflow_refuses() {
    let core = GraphCore::new();
    // A first registration must be active.
    let mut first = registration(identity());
    first.lifecycle = WorkflowLifecycle::Stale;
    let refused = admit(&core, &first).unwrap_err();
    assert_eq!(refused, "INVALID_ARGUMENT: a first registration is active");
    assert_eq!(core.node_count(), 0);

    let Admitted::Write(write, _) = admit(&core, &registration(identity())).unwrap() else {
        panic!("a first registration writes");
    };
    assert_eq!(apply_node_write(&core, &write), Ok(true));

    let mut withdrawn = registration(identity());
    withdrawn.lifecycle = WorkflowLifecycle::Withdrawn;
    let Admitted::Write(write, _) = admit(&core, &withdrawn).unwrap() else {
        panic!("withdrawing an active workflow writes");
    };
    assert_eq!(apply_node_write(&core, &write), Ok(true));

    let refused = admit(&core, &registration(identity())).unwrap_err();
    assert!(refused.starts_with("TRANSITION_REFUSED: "), "{refused}");
    assert!(refused.contains("terminal_state"), "{refused}");
    let held = put(&core, person(ALICE, "scope-a"), &withdrawn).unwrap();
    let held = stored(&core, &held).expect("the node stays");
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
        let refused = admit(&core, &registration(bad)).unwrap_err();
        assert!(refused.starts_with(code), "{refused}");
    }
    assert_eq!(core.node_count(), 0, "a refused register writes nothing");

    let mut foreign = registration(identity());
    foreign.owner_scope = "scope-b".into();
    let refused = admit(&core, &foreign).unwrap_err();
    assert!(refused.starts_with("WORKFLOW_UNAUTHORIZED"), "{refused}");

    let mut unknown = identity();
    unknown.content_digest = registration(identity()).digest_of_content();
    assert_eq!(
        seen(&core, ALICE, "scope-a", &unknown),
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
    let Admitted::Write(write, entry) = admit(&core, &request).unwrap() else {
        panic!("a first registration writes");
    };
    assert_eq!(apply_node_write(&core, &write), Ok(true));
    let read = seen(&core, ALICE, "scope-a", &entry.identity).unwrap();
    assert_eq!(read.skills, request.skills);
    assert_eq!(read, entry);

    // The same declaration again commits nothing; another one needs a new version.
    assert!(matches!(admit(&core, &request).unwrap(), Admitted::Same(_)));
    request.skills = vec![skill("skill-a")];
    let refused = admit(&core, &request).unwrap_err();
    assert!(refused.starts_with("WORKFLOW_DIGEST_INVALID"), "{refused}");

    // A registration declaring no skills reads none.
    let other = GraphCore::new();
    let Admitted::Write(write, entry) = admit(&other, &registration(identity())).unwrap() else {
        panic!("a first registration writes");
    };
    assert_eq!(apply_node_write(&other, &write), Ok(true));
    let read = seen(&other, ALICE, "scope-a", &entry.identity).unwrap();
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
        let refused = admit(&fresh, &bad).unwrap_err();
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
    let Admitted::Write(write, entry) = admit(&core, &request).unwrap() else {
        panic!("a first registration writes");
    };
    assert_eq!(apply_node_write(&core, &write), Ok(true));
    let read = seen(&core, ALICE, "scope-a", &entry.identity).unwrap();
    assert_eq!(read, entry);
    assert_eq!(read.steps, request.steps);
    let digest = read.steps_digest.clone().expect("steps have a digest");
    assert_ne!(digest, read.identity.content_digest);

    // The same steps commit nothing, stated with the digest or without it; other steps are
    // another version.
    request.steps_digest = Some(digest.clone());
    assert!(matches!(admit(&core, &request).unwrap(), Admitted::Same(_)));
    let mut turned = request.clone();
    turned.steps.reverse();
    assert_eq!(turned.digest_of_steps(), Some(digest));
    let mut more = request.clone();
    more.steps.push(step("check", &["write"]));
    assert!(
        admit(&core, &more).unwrap_err().contains("steps_digest"),
        "a digest of other steps is refused"
    );
    more.steps_digest = None;
    more.identity.version = "2.0.0".into();
    assert!(matches!(admit(&core, &more).unwrap(), Admitted::Write(..)));

    // An unknown dependency and a cycle refuse and write nothing.
    let fresh = GraphCore::new();
    for steps in [
        vec![step("a", &["gone"])],
        vec![step("a", &["b"]), step("b", &["a"])],
    ] {
        let mut bad = registration(identity());
        bad.steps = steps;
        let refused = admit(&fresh, &bad).unwrap_err();
        assert!(refused.starts_with("INVALID_ARGUMENT"), "{refused}");
    }
    assert_eq!(fresh.node_count(), 0);
}
