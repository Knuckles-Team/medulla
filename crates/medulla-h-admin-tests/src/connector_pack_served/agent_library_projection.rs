//! The Agent Library projection on a secured engine: a member's rows settle, and a row of an
//! originator without a role in the tenant ends as one rejection.

use std::sync::atomic::AtomicBool;

use medulla_agent_types::agent_component::{
    AgentComponentDraft, AgentComponentFacts, AgentComponentKind, AgentComponentMutationKind,
    AgentComponentOp, AgentComponentPublishRequest, AgentComponentRevisionRef, ComponentDependency,
};
use medulla_agent_types::agent_library::{
    AgentLibraryEntry, AgentLibraryEntryDraft, AgentLibraryOp, AgentLibraryPublishRequest,
    AgentLibraryRetireRequest, AgentLibraryWriteResult,
};
use medulla_h_admin_content::agent_library_projection::worker::{
    sweep, sweep_components, COMPONENT_CONSUMER, CONSUMER,
};
use medulla_h_admin_content::agent_library_projection::{cursor_partition, CURSOR_SOURCE};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_mutation_types::mutation_outbox::{
    MutationOutboxOp, MutationOutboxStatusView, NativeOutboxScope, NativeOutboxStore,
    OutboxDeadLetterPage, OutboxRewindReceipt, OutboxTarget, RewindTarget,
};
use medulla_persistence_records::agent_component::{
    seed_component_for_test, seed_draft_components_for_test,
};
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_protocol_types::change_envelope::{
    ChangeEnvelopeDraft, ChangeMutationDraft, MaterialClass, CHANGE_ENVELOPE_VERSION,
};
use medulla_protocol_types::mutation_batch::MutationOperation;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::change_envelope::{
    ChangeCursor, ContentVersion, ContentVersionPosition, CursorPosition, MaterialOperation,
    PolicyRecord, PrivacyAttestation,
};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response};

use super::{context, ok, refused, Served, TENANT};

/// A principal that holds the tenant role and nothing else.
pub(super) const MEMBER: &str = "projection-served-member";
/// A second principal of the same tenant.
pub(super) const SECOND_MEMBER: &str = "projection-served-second-member";
/// A registered principal without any role.
const STRANGER: &str = "projection-served-stranger";
pub(super) const SCOPES: &[&str] =
    medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES;

pub(super) async fn register(served: &Served, agent_id: &str, roles: Vec<String>) {
    let identity = AgentIdentity {
        agent_id: agent_id.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles,
    };
    let mut state = served.state.write().await;
    state.isolation.try_register_agent(identity).unwrap();
}

pub(super) fn member_role() -> String {
    format!(
        "tenant:{}",
        medulla_types::tenant_identity::tenant_scope_of(TENANT)
    )
}

pub(super) fn tenant_graph() -> String {
    medulla_identity_core_types_relations::tenancy::tenant_graph_name(TENANT, None).unwrap()
}

/// An administrator makes the graph of the tenant; the members of the tenant write in it.
async fn create_tenant_graph(served: &Served) {
    let create = Method::CreateGraph {
        graph_name: tenant_graph(),
        graph_type: GraphType::Tenant,
    };
    let created = served.call("create", create).await;
    assert!(created.error.is_none(), "{created:?}");
}

fn digest(fill: char) -> String {
    format!("sha256:{}", fill.to_string().repeat(64))
}

fn pin(component_id: &str, kind: AgentComponentKind) -> ComponentDependency {
    ComponentDependency {
        component_id: component_id.to_string(),
        kind,
        definition_digest: digest('2'),
    }
}

/// An entry whose pinned components exist in the store.
async fn entry(served: &Served, agent_id: &str, nonce_base: u8) -> AgentLibraryEntryDraft {
    let mut draft = AgentLibraryEntryDraft {
        agent_id: agent_id.to_string(),
        package_id: format!("package:{agent_id}"),
        version: "1.0.0".to_string(),
        role: "researcher".to_string(),
        role_digest: digest('1'),
        system_prompt: pin(
            &format!("prompt:{agent_id}"),
            AgentComponentKind::SystemPrompt,
        ),
        tools: vec![pin(&format!("tool:{agent_id}"), AgentComponentKind::Tool)],
        skills: vec![pin(&format!("skill:{agent_id}"), AgentComponentKind::Skill)],
        model_profile: pin(
            &format!("model:{agent_id}"),
            AgentComponentKind::ModelProfile,
        ),
        model_identity: format!("model:{agent_id}"),
        ontologies: vec![pin(
            &format!("ontology:{agent_id}"),
            AgentComponentKind::Ontology,
        )],
        tenant_id: TENANT.to_string(),
        actor_scope: "definition:builder".to_string(),
        purpose_id: "agent-library:definition".to_string(),
        policy_digest: digest('7'),
        source_revision: "source:1".to_string(),
        source_revision_digest: digest('8'),
        runtime: Default::default(),
        instantiated_from: None,
    };
    let store = served.state.write().await.ensure_agent_library().unwrap();
    seed_draft_components_for_test(&store, &mut draft, nonce_base);
    draft
}

/// Publish the entry as `principal` in the graph of the tenant, where it is cataloged.
async fn try_publish(
    served: &Served,
    principal: &str,
    draft: &AgentLibraryEntryDraft,
    expected_revision: u64,
) -> Response {
    let key = format!("publish:{}:{expected_revision}", draft.agent_id);
    let mut context = context(&key);
    context.expected_revision = Some(expected_revision);
    let op = AgentLibraryOp::Publish {
        request: Box::new(AgentLibraryPublishRequest {
            context,
            entry: draft.clone(),
        }),
    };
    let method = Method::AgentLibrary { op };
    served
        .call_as_on(&tenant_graph(), principal, SCOPES, &key, method)
        .await
}

async fn publish(
    served: &Served,
    principal: &str,
    draft: &AgentLibraryEntryDraft,
    expected_revision: u64,
) -> AgentLibraryEntry {
    let response = try_publish(served, principal, draft, expected_revision).await;
    let written: AgentLibraryWriteResult = ok("Publish", response);
    written.entry
}

async fn retire(served: &Served, principal: &str, agent_id: &str, expected_revision: u64) {
    let key = format!("retire:{agent_id}");
    let mut context = context(&key);
    context.expected_revision = Some(expected_revision);
    let op = AgentLibraryOp::Retire {
        request: AgentLibraryRetireRequest {
            context,
            agent_id: agent_id.to_string(),
        },
    };
    let response = served
        .call_as(principal, SCOPES, &key, Method::AgentLibrary { op })
        .await;
    let _: AgentLibraryWriteResult = ok("Retire", response);
}

/// The triples of `graph` that name `needle`, and the graph version they were read at. The rows
/// with which the publication itself catalogs an entry in this graph are not of the projection.
async fn triples(served: &Served, graph: &str, needle: &str) -> (Vec<String>, u64) {
    let state = served.state.read().await;
    let core = &state.registry.get(graph).expect("the graph exists").core;
    let mut held: Vec<String> = medulla_rdf::mapping::export_triples(core, graph)
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .filter(|triple| triple.contains(needle) && !triple.starts_with("<urn:medulla:asset:"))
        .collect();
    held.sort();
    (held, core.version())
}

async fn cursor(served: &Served, key: &str, source: &str, partition: &str) -> Option<ChangeCursor> {
    let method = Method::GetChangeCursor {
        source: source.to_string(),
        partition: partition.to_string(),
        tenant: TENANT.to_string(),
    };
    let response = served
        .call_as_on(&tenant_graph(), MEMBER, SCOPES, key, method)
        .await;
    ok("GetChangeCursor", response)
}

async fn projected_revision(served: &Served, key: &str, agent_id: &str) -> CursorPosition {
    cursor(served, key, CURSOR_SOURCE, &cursor_partition(agent_id))
        .await
        .expect("the offset is stored")
        .position
}

async fn outbox(served: &Served, key: &str, op: MutationOutboxOp) -> Response {
    served
        .call(key, Method::MutationOutbox { op: Box::new(op) })
        .await
}

fn target() -> OutboxTarget {
    OutboxTarget::NativeStore {
        store: NativeOutboxStore::AgentLibrary,
        tenant_id: TENANT.to_string(),
        scope: NativeOutboxScope::Tenant,
    }
}

/// `(delivered, pending, dead-lettered)` of the entry stream. The first is a running total, which
/// a rewind does not reset.
async fn standing(served: &Served, key: &str) -> (u64, u64, u64) {
    consumer_standing(served, key, CONSUMER).await
}

pub(super) async fn consumer_standing(
    served: &Served,
    key: &str,
    consumer: &str,
) -> (u64, u64, u64) {
    let op = MutationOutboxOp::Status {
        target: target(),
        consumer: consumer.to_string(),
    };
    let status: MutationOutboxStatusView = ok("Status", outbox(served, key, op).await);
    let standing = status.standing;
    (standing.delivered, standing.pending, standing.dead_lettered)
}

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
// spec: MEDULLA-PLACEMENT-R790.3
#[tokio::test]
async fn a_members_entry_projects_updates_retires_and_replays() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    create_tenant_graph(&served).await;
    register(&served, MEMBER, vec![member_role()]).await;
    let subscribed = AtomicBool::new(false);
    let agent = "projection-agent";
    let mut draft = entry(&served, agent, 50).await;

    let first = publish(&served, MEMBER, &draft, 0).await;
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    let (published, _) = triples(&served, &tenant_graph(), agent).await;
    assert!(!published.is_empty(), "the entry's triples are committed");
    assert_eq!(
        projected_revision(&served, "cursor:1", agent).await,
        CursorPosition::Sequence(first.entry_revision)
    );

    draft.version = "1.1.0".to_string();
    let second = publish(&served, MEMBER, &draft, first.entry_revision).await;
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    let (updated, _) = triples(&served, &tenant_graph(), agent).await;
    assert_eq!(updated, published, "an update replaces, it does not add");
    assert_eq!(
        projected_revision(&served, "cursor:2", agent).await,
        CursorPosition::Sequence(second.entry_revision)
    );

    retire(&served, MEMBER, agent, second.entry_revision).await;
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    let (retired, settled_version) = triples(&served, &tenant_graph(), agent).await;
    assert_eq!(retired, Vec::<String>::new());
    let last = projected_revision(&served, "cursor:3", agent).await;
    assert_eq!(standing(&served, "status:settled").await, (3, 0, 0));

    // Every row delivered again is acknowledged and writes nothing.
    let rewind = MutationOutboxOp::Rewind {
        target: target(),
        consumer: CONSUMER.to_string(),
        to: RewindTarget::Start,
    };
    let rewound: OutboxRewindReceipt = ok("Rewind", outbox(&served, "rewind", rewind).await);
    assert!(rewound.completed);
    assert_eq!(standing(&served, "status:rewound").await, (3, 3, 0));
    while sweep(&served.state, &subscribed).await.unwrap() {}
    assert_eq!(
        triples(&served, &tenant_graph(), agent).await,
        (Vec::new(), settled_version)
    );
    assert_eq!(projected_revision(&served, "cursor:4", agent).await, last);
    assert_eq!(standing(&served, "status:replayed").await, (6, 0, 0));
}

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
// spec: MEDULLA-PLACEMENT-R790.3
#[tokio::test]
async fn an_originator_without_a_role_ends_as_one_rejected_row() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    create_tenant_graph(&served).await;
    register(&served, MEMBER, vec![member_role()]).await;
    register(&served, STRANGER, Vec::new()).await;
    let subscribed = AtomicBool::new(false);
    let refused_entry = entry(&served, "stranger-agent", 50).await;
    let member_entry = entry(&served, "member-agent", 60).await;
    // Who has no right to the graph publishes nothing in it. The rows are those of a principal
    // that lost its role after it had published.
    let refusal = refused(
        "a publish without a role",
        try_publish(&served, STRANGER, &refused_entry, 0).await,
    );
    assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    register(&served, STRANGER, vec![member_role()]).await;
    publish(&served, STRANGER, &refused_entry, 0).await;
    register(&served, STRANGER, Vec::new()).await;
    let projected = publish(&served, MEMBER, &member_entry, 0).await;

    // One sweep resolves both rows: the refused one is not redelivered and holds nothing up.
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    assert!(!sweep(&served.state, &subscribed).await.unwrap());
    let (delivered, pending, dead_lettered) = standing(&served, "status:refused").await;
    assert_eq!((pending, dead_lettered), (0, 1), "delivered {delivered}");
    let letters = MutationOutboxOp::DeadLetters {
        target: target(),
        consumer: CONSUMER.to_string(),
        after: None,
        limit: 4,
    };
    let letters: OutboxDeadLetterPage =
        ok("DeadLetters", outbox(&served, "letters", letters).await);
    assert_eq!(letters.items.len(), 1, "{letters:?}");

    let (refused_triples, _) = triples(&served, &tenant_graph(), "stranger-agent").await;
    assert_eq!(refused_triples, Vec::<String>::new());
    assert_eq!(
        projected_revision(&served, "cursor:member", "member-agent").await,
        CursorPosition::Sequence(projected.entry_revision)
    );
}

async fn publish_component(served: &Served, component: AgentComponentDraft) {
    let key = format!("publish:{}", component.component_id);
    let mut context = context(&key);
    context.principal = super::persistence_id(MEMBER);
    context.caller_principal = super::persistence_id(MEMBER);
    context.expected_revision = Some(0);
    let op = AgentComponentOp::Publish {
        request: Box::new(AgentComponentPublishRequest {
            context,
            component,
            evaluation_receipt_digest: None,
            body: None,
        }),
    };
    let response = served
        .call_as(MEMBER, SCOPES, &key, Method::AgentComponent { op })
        .await;
    assert!(response.error.is_none(), "{key}: {response:?}");
}

/// The log records of the tenant graph, as `(focus node, message)`.
async fn warnings(served: &Served, key: &str) -> Vec<(String, String)> {
    let response = served
        .call_as_on(
            &tenant_graph(),
            MEMBER,
            SCOPES,
            key,
            Method::IcvViolations { limit: 16 },
        )
        .await;
    let page: medulla_query_types::rdf_report::IcvViolationsView = ok("IcvViolations", response);
    page.violations
        .into_iter()
        .map(|record| (record.focus_node, record.message))
        .collect()
}

// spec: MEDULLA-ORCH-VOCAB-R005.5
// spec: MEDULLA-ORCH-VOCAB-R004.4
// spec: MEDULLA-ORCH-VOCAB-R003.5
/// Published components of every projected kind settle, and what a shape only warns about is
/// read back from the violation log.
#[tokio::test]
async fn published_components_project_and_their_warnings_are_reported() {
    use medulla_persistence_records::agent_component::test_component_draft;
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;

    let mut profile = test_component_draft(TENANT, "projected-profile");
    profile.kind = AgentComponentKind::ModelProfile;
    profile.facts = AgentComponentFacts::ModelProfile {
        provider: "vendor".into(),
        model_identity: "model-a".into(),
        context_window_tokens: 200_000,
        max_output_tokens: 8_192,
        supports_tools: true,
        supports_structured_output: true,
        supports_vision: false,
        input_capabilities: None,
        reasoning_controls: None,
        modalities: Default::default(),
        cost: None,
        latency_declared: None,
        latency_observed_ref: None,
        shell_proficiency: None,
        stopping_behaviour: None,
    };
    let mut rule = test_component_draft(TENANT, "projected-rule");
    rule.kind = AgentComponentKind::GuardrailRule;
    rule.facts = AgentComponentFacts::Opaque;
    rule.attributes = [
        ("applies_to_class", "urn:task-class:refactor"),
        ("source_generation", "gen-1"),
    ]
    .map(|(name, value)| (name.to_string(), value.to_string()))
    .into();
    let mut card = test_component_draft(TENANT, "projected-card");
    card.kind = AgentComponentKind::A2aAgentCard;
    card.facts = AgentComponentFacts::Opaque;
    card.declared_capabilities = vec!["urn:vendor:summarize".to_string()];
    for component in [profile, rule, card] {
        publish_component(&served, component).await;
    }

    let subscribed = AtomicBool::new(false);
    while sweep_components(&served.state, &subscribed).await.unwrap() {}
    assert_eq!(
        consumer_standing(&served, "status:components", COMPONENT_CONSUMER).await,
        (3, 0, 0)
    );
    let graph = tenant_graph();
    let (window, _) = triples(&served, &graph, "contextWindowTokens").await;
    assert_eq!(window.len(), 1, "{window:?}");
    assert!(window[0].contains("200000"), "{window:?}");
    let reported = warnings(&served, "warnings").await;
    let about = |id: &str| {
        reported
            .iter()
            .filter(|(node, _)| node.contains(id))
            .count()
    };
    // No capability, no measured shell proficiency, no measured stopping behaviour.
    assert_eq!(about("projected-profile"), 3, "{reported:?}");
    assert_eq!(about("projected-rule"), 1, "{reported:?}");
    assert_eq!(about("projected-card"), 0, "{reported:?}");
}

/// The first revision of a component, as an event names it.
pub(super) fn named(id: &str, kind: AgentComponentKind, digest: &str) -> AgentComponentRevisionRef {
    AgentComponentRevisionRef {
        change: AgentComponentMutationKind::Publish,
        component_id: id.to_string(),
        kind,
        entry_revision: 1,
        definition_digest: digest.to_string(),
    }
}

// spec: MEDULLA-DECISION-ENGINE-R073.1
/// A revision that is gone ends its event as one named rejection. Those before and after it in
/// the event are projected, once, also when the event is delivered again.
#[tokio::test]
async fn a_revision_that_is_gone_holds_none_of_its_event_back() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let kind = AgentComponentKind::ModelProfile;
    // Nobody the engine knows seeded these two, so their own events project nothing.
    let revisions = ["event-first", "event-last"].map(|id| {
        let pin = seed_component_for_test(&store, TENANT, id, kind, id.len() as u8);
        named(id, kind, &pin.definition_digest)
    });
    let [first, last] = revisions;
    let gone = named("event-gone", kind, &digest('4'));
    let other = named("event-first", kind, &digest('5'));
    store.emit_component_event_for_test(
        TENANT,
        &super::persistence_id(MEMBER),
        77,
        vec![first, gone, other, last],
    );

    let subscribed = AtomicBool::new(false);
    while sweep_components(&served.state, &subscribed).await.unwrap() {}
    let (_, pending, dead) = consumer_standing(&served, "gone:1", COMPONENT_CONSUMER).await;
    assert_eq!((pending, dead), (0, 3), "two events of nobody and this one");
    let held = triples(&served, &tenant_graph(), "contextWindowTokens").await;
    assert_eq!(held.0.len(), 2, "{held:?}");

    let rewind = MutationOutboxOp::Rewind {
        target: target(),
        consumer: COMPONENT_CONSUMER.to_string(),
        to: RewindTarget::Start,
    };
    let rewound: OutboxRewindReceipt = ok("Rewind", outbox(&served, "gone:2", rewind).await);
    assert!(rewound.completed);
    // A worker that starts anew subscribes again.
    let subscribed = AtomicBool::new(false);
    while sweep_components(&served.state, &subscribed).await.unwrap() {}
    let again = triples(&served, &tenant_graph(), "contextWindowTokens").await;
    assert_eq!(again, held, "no second write");
}

/// The stored properties of the node of `agent_id` in the tenant graph.
async fn node(served: &Served, agent_id: &str) -> serde_json::Map<String, serde_json::Value> {
    let state = served.state.read().await;
    let core = &state.registry.get(&tenant_graph()).expect("the graph").core;
    let iri = medulla_agent_types::agent_library::iri::agent_iri(TENANT, agent_id);
    let blob = core
        .get_node_properties(&format!("<{iri}>"))
        .expect("the projected node");
    medulla_types::msgpack::decode_property_object(&blob)
        .unwrap()
        .into_iter()
        .collect()
}

/// What `principal` reads of the projected node of `agent_id`.
async fn read_node(served: &Served, principal: &str, key: &str, agent_id: &str) -> Response {
    let iri = medulla_agent_types::agent_library::iri::agent_iri(TENANT, agent_id);
    let method = Method::GetNodeProperties {
        node_id: format!("<{iri}>"),
    };
    served
        .call_as_on(&tenant_graph(), principal, SCOPES, key, method)
        .await
}

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
// spec: MEDULLA-PLACEMENT-R790.3
/// The projection writes as the member that published the entry, and it opens the entry to no
/// one the library itself refuses: a member of the tenant reads both, a principal without a role
/// in the tenant does not read the projected node. A second member's update commits as that
/// member and leaves the node with its first owner.
#[tokio::test]
async fn a_projection_is_owned_by_its_member_and_read_by_the_tenant_only() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    create_tenant_graph(&served).await;
    register(&served, MEMBER, vec![member_role()]).await;
    register(&served, SECOND_MEMBER, vec![member_role()]).await;
    register(&served, STRANGER, Vec::new()).await;
    let subscribed = AtomicBool::new(false);
    let agent = "owned-agent";
    let mut draft = entry(&served, agent, 50).await;
    let first = publish(&served, MEMBER, &draft, 0).await;
    assert!(sweep(&served.state, &subscribed).await.unwrap());

    let owner = serde_json::json!(MEMBER);
    assert_eq!(node(&served, agent).await.get("_owner_id"), Some(&owner));
    let peer = read_node(&served, SECOND_MEMBER, "read:peer", agent).await;
    assert!(peer.error.is_none(), "{peer:?}");
    let stranger = refused(
        "a read without a role",
        read_node(&served, STRANGER, "read:stranger", agent).await,
    );
    assert!(stranger.starts_with("ACCESS_DENIED"), "{stranger}");

    draft.version = "1.1.0".to_string();
    let second = publish(&served, SECOND_MEMBER, &draft, first.entry_revision).await;
    assert!(sweep(&served.state, &subscribed).await.unwrap());
    assert_eq!(standing(&served, "status:owned").await, (2, 0, 0));
    assert_eq!(
        projected_revision(&served, "cursor:owned", agent).await,
        CursorPosition::Sequence(second.entry_revision)
    );
    assert_eq!(node(&served, agent).await.get("_owner_id"), Some(&owner));
}

const FEED: &str = "feed";
const ALICE_OLD: &str =
    "<http://example.org/alice> <http://example.org/knows> <http://example.org/bob> .\n";
const ALICE_NEW: &str =
    "<http://example.org/alice> <http://example.org/knows> <http://example.org/carol> .\n";

/// Revision `revision` of one RDF object, as an ordinary caller drafts it.
fn rdf_draft(revision: u64, remove: &str, add: &str) -> ChangeEnvelopeDraft {
    use medulla_mutation_types::mutation_scope::DurabilityDomain;
    let mut methods = Vec::new();
    if !remove.is_empty() {
        methods.push(Method::RemoveTriples {
            turtle: String::new(),
            ntriples: remove.to_string(),
        });
    }
    methods.push(Method::AddTriples {
        turtle: String::new(),
        ntriples: add.to_string(),
        nquads: String::new(),
        trig: String::new(),
        replace_named: false,
    });
    draft_of(revision, DurabilityDomain::RdfDataset, methods)
}

/// Revision `revision` of the feed with these operations, as an ordinary caller drafts it.
fn draft_of(
    revision: u64,
    domain: medulla_mutation_types::mutation_scope::DurabilityDomain,
    methods: Vec<Method>,
) -> ChangeEnvelopeDraft {
    use medulla_mutation_types::mutation_scope::MutationSurface;
    let previous = revision.checked_sub(1).filter(|previous| *previous > 0);
    let version_digest = |revision: u64| format!("{revision:064x}");
    let envelope_id = format!("{FEED}:{revision}");
    ChangeEnvelopeDraft {
        schema_version: CHANGE_ENVELOPE_VERSION,
        envelope_id: envelope_id.clone(),
        mutation: ChangeMutationDraft {
            batch_id: envelope_id,
            placement_epoch: 0,
            expected_graph_version: None,
            fencing_token: None,
            operations: methods
                .into_iter()
                .enumerate()
                .map(|(ordinal, method)| MutationOperation {
                    ordinal: ordinal as u32,
                    surface: MutationSurface::Graph,
                    domain,
                    method,
                })
                .collect(),
            outbox: Vec::new(),
        },
        privacy: PrivacyAttestation {
            policy_version: "policy-1".to_string(),
            sanitizer_version: "none".to_string(),
            sanitized_payload_digest: version_digest(revision),
        },
        material_class: MaterialClass::Attested,
        content_version: ContentVersion {
            object_id: FEED.to_string(),
            digest_algorithm: "sha256".to_string(),
            digest: version_digest(revision),
            previous_digest: previous.map(version_digest),
            source_version: ContentVersionPosition::Sequence(revision),
        },
        cursor: Some(ChangeCursor {
            source: FEED.to_string(),
            partition: "p".to_string(),
            position: CursorPosition::Sequence(revision),
            expected_previous: previous.map(CursorPosition::Sequence),
        }),
        lineage: Vec::new(),
        policies: vec![PolicyRecord {
            policy_id: "policy:feed".to_string(),
            operation: MaterialOperation::Upsert,
            object_id: FEED.to_string(),
            tenant: TENANT.to_string(),
            classification: "internal".to_string(),
            policy_version: "policy-1".to_string(),
            subject_set_digest: "0".repeat(64),
            retention_policy: "default".to_string(),
            legal_hold: false,
        }],
        evidence: Vec::new(),
        features: Vec::new(),
        blobs: Vec::new(),
    }
}

async fn apply(served: &Served, key: &str, draft: ChangeEnvelopeDraft) -> Response {
    let method = Method::ApplyChangeEnvelopeDraft {
        draft: Box::new(draft),
    };
    served
        .call_as_on(&tenant_graph(), MEMBER, SCOPES, key, method)
        .await
}

// spec: MEDULLA-IDENTITY-R760.6
/// The node an ordinary agent creates through a drafted envelope is that agent's own: it reads
/// and replaces its private node, and another member of the tenant does not see it.
#[tokio::test]
async fn a_node_of_a_callers_envelope_belongs_to_the_caller() {
    own_node_of_an_envelope(None).await;
}

// spec: MEDULLA-IDENTITY-R760.6
/// The same holds for the service identity that imports the pack of a connector.
#[tokio::test]
async fn a_node_of_a_connectors_envelope_belongs_to_its_service_identity() {
    own_node_of_an_envelope(Some("demo-connector")).await;
}

async fn own_node_of_an_envelope(connector: Option<&str>) {
    use medulla_mutation_types::mutation_scope::DurabilityDomain;
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;
    if let Some(connector) = connector {
        super::bind(&served, connector, MEMBER).await;
    }
    register(&served, SECOND_MEMBER, vec![member_role()]).await;
    create_tenant_graph(&served).await;

    for revision in [1, 2] {
        let row = serde_json::json!({
            "type": "Note", "_shared_scope": "private", "revision": revision,
        });
        let add = Method::AddNode {
            node_id: "note:1".to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
        };
        let draft = draft_of(revision, DurabilityDomain::GraphRows, vec![add]);
        let applied = apply(&served, &format!("apply:rows:{revision}"), draft).await;
        assert!(applied.error.is_none(), "{applied:?}");
        for (reader, sees) in [(MEMBER, true), (SECOND_MEMBER, false)] {
            let method = Method::GetNodeProperties {
                node_id: "note:1".to_string(),
            };
            let key = format!("read:{reader}:{revision}");
            let read = served
                .call_as_on(&tenant_graph(), reader, SCOPES, &key, method)
                .await;
            let shown = match &read.result {
                Some(medulla_protocol_types_result_contract::support_04::ResultPayload::Raw(
                    row,
                )) => row.windows(4).any(|part| part == b"Note"),
                _ => false,
            };
            assert_eq!(shown, sees, "{reader}: {read:?}");
        }
    }
    let core = {
        let state = served.state.read().await;
        let entry = state.registry.get(&tenant_graph()).expect("the graph");
        entry.core.clone()
    };
    let stored = core.get_node_properties("note:1").expect("the node");
    let stored = medulla_types::msgpack::decode_property_value(&stored).unwrap();
    assert_eq!(stored["_owner_id"], MEMBER);
    assert_eq!(stored["revision"], 2);

    // The agent still owns the row that its draft replaced: it may change and remove it.
    let row = serde_json::json!({
        "type": "Note", "_owner_id": MEMBER, "_shared_scope": "private", "revision": 3,
    });
    let change = Method::AddNode {
        node_id: "note:1".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
    };
    let remove = Method::RemoveNode {
        node_id: "note:1".to_string(),
    };
    for (key, method) in [("change:own", change), ("remove:own", remove)] {
        let written = served
            .call_as_on(&tenant_graph(), MEMBER, SCOPES, key, method)
            .await;
        assert!(written.error.is_none(), "{key}: {written:?}");
    }
    assert!(!core.has_node("note:1"));
}

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
/// A caller's envelope commits its triples and its cursor together, a retry of it writes
/// nothing, and the same envelope id with other triples is refused.
#[tokio::test]
async fn a_callers_envelope_commits_triples_with_its_cursor() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;
    create_tenant_graph(&served).await;
    let graph = tenant_graph();

    let first = apply(&served, "apply:1", rdf_draft(1, "", ALICE_OLD)).await;
    assert!(first.error.is_none(), "{first:?}");
    let committed = triples(&served, &graph, "alice").await;
    assert_eq!(committed.0.len(), 1);
    let stored = cursor(&served, "feed:1", FEED, "p").await.unwrap();
    assert_eq!(stored.position, CursorPosition::Sequence(1));

    let retry = apply(&served, "apply:1", rdf_draft(1, "", ALICE_OLD)).await;
    assert!(retry.error.is_none(), "{retry:?}");
    assert_eq!(triples(&served, &graph, "alice").await, committed);

    let changed = apply(&served, "apply:1", rdf_draft(1, "", ALICE_NEW)).await;
    refused("a changed envelope under a used id", changed);
    assert_eq!(triples(&served, &graph, "alice").await, committed);

    let second = apply(&served, "apply:2", rdf_draft(2, ALICE_OLD, ALICE_NEW)).await;
    assert!(second.error.is_none(), "{second:?}");
    let (held, _) = triples(&served, &graph, "alice").await;
    assert_eq!(held.len(), 1, "{held:?}");
    assert!(held[0].contains("carol"), "{held:?}");
    let stored = cursor(&served, "feed:2", FEED, "p").await.unwrap();
    assert_eq!(stored.position, CursorPosition::Sequence(2));
}
