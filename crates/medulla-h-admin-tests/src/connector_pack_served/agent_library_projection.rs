//! The Agent Library projection on a secured engine: a member's rows settle, and a row of an
//! originator without a role in the tenant ends as one rejection.

use std::sync::atomic::AtomicBool;

use medulla_agent_types::agent_component::{AgentComponentKind, ComponentDependency};
use medulla_agent_types::agent_library::{
    AgentLibraryEntry, AgentLibraryEntryDraft, AgentLibraryOp, AgentLibraryPublishRequest,
    AgentLibraryRetireRequest, AgentLibraryWriteResult,
};
use medulla_h_admin_content::agent_library_projection::worker::{sweep, CONSUMER};
use medulla_h_admin_content::agent_library_projection::{cursor_partition, CURSOR_SOURCE};
use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
use medulla_mutation_types::mutation_outbox::{
    MutationOutboxOp, MutationOutboxStatusView, NativeOutboxScope, NativeOutboxStore,
    OutboxDeadLetterPage, OutboxRewindReceipt, OutboxTarget, RewindTarget,
};
use medulla_persistence_records::agent_component::seed_draft_components_for_test;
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
const MEMBER: &str = "projection-served-member";
/// A registered principal without any role.
const STRANGER: &str = "projection-served-stranger";
const SCOPES: &[&str] = &["*"];

async fn register(served: &Served, agent_id: &str, roles: Vec<String>) {
    let identity = AgentIdentity {
        agent_id: agent_id.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles,
    };
    let mut state = served.state.write().await;
    state.isolation.try_register_agent(identity).unwrap();
}

fn member_role() -> String {
    format!(
        "tenant:{}",
        medulla_types::tenant_identity::tenant_scope_of(TENANT)
    )
}

fn tenant_graph() -> String {
    format!("tenant__{TENANT}")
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

async fn publish(
    served: &Served,
    principal: &str,
    draft: &AgentLibraryEntryDraft,
    expected_revision: u64,
) -> AgentLibraryEntry {
    let key = format!("publish:{}:{expected_revision}", draft.agent_id);
    let mut context = context(&key);
    context.expected_revision = Some(expected_revision);
    let op = AgentLibraryOp::Publish {
        request: Box::new(AgentLibraryPublishRequest {
            context,
            entry: draft.clone(),
        }),
    };
    let response = served
        .call_as(principal, SCOPES, &key, Method::AgentLibrary { op })
        .await;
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

/// The triples of `graph` that name `needle`, and the graph version they were read at.
async fn triples(served: &Served, graph: &str, needle: &str) -> (Vec<String>, u64) {
    let state = served.state.read().await;
    let core = &state.registry.get(graph).expect("the graph exists").core;
    let mut held: Vec<String> = medulla_rdf::mapping::export_triples(core, graph)
        .unwrap()
        .iter()
        .map(ToString::to_string)
        .filter(|triple| triple.contains(needle))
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

/// `(delivered, pending, dead-lettered)` of the entry stream.
async fn standing(served: &Served, key: &str) -> (u64, u64, u64) {
    let op = MutationOutboxOp::Status {
        target: target(),
        consumer: CONSUMER.to_string(),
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
    assert_eq!(rewound.deleted_deliveries, 3);
    while sweep(&served.state, &subscribed).await.unwrap() {}
    assert_eq!(
        triples(&served, &tenant_graph(), agent).await,
        (Vec::new(), settled_version)
    );
    assert_eq!(projected_revision(&served, "cursor:4", agent).await, last);
    assert_eq!(standing(&served, "status:replayed").await, (3, 0, 0));
}

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
// spec: MEDULLA-PLACEMENT-R790.3
#[tokio::test]
async fn an_originator_without_a_role_ends_as_one_rejected_row() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;
    register(&served, STRANGER, Vec::new()).await;
    let subscribed = AtomicBool::new(false);
    let refused_entry = entry(&served, "stranger-agent", 50).await;
    let member_entry = entry(&served, "member-agent", 60).await;
    publish(&served, STRANGER, &refused_entry, 0).await;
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

const FEED: &str = "feed";
const ALICE_OLD: &str =
    "<http://example.org/alice> <http://example.org/knows> <http://example.org/bob> .\n";
const ALICE_NEW: &str =
    "<http://example.org/alice> <http://example.org/knows> <http://example.org/carol> .\n";

/// Revision `revision` of one RDF object, as an ordinary caller drafts it.
fn rdf_draft(revision: u64, remove: &str, add: &str) -> ChangeEnvelopeDraft {
    use medulla_mutation_types::mutation_scope::{DurabilityDomain, MutationSurface};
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
    });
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
                    domain: DurabilityDomain::RdfDataset,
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

// spec: MEDULLA-ORCH-VOCAB-R003.6.1
/// A caller's envelope commits its triples and its cursor together, a retry of it writes
/// nothing, and the same envelope id with other triples is refused.
#[tokio::test]
async fn a_callers_envelope_commits_triples_with_its_cursor() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    register(&served, MEMBER, vec![member_role()]).await;
    let create = Method::CreateGraph {
        graph_name: tenant_graph(),
        graph_type: GraphType::Tenant,
    };
    let created = served.call("create", create).await;
    assert!(created.error.is_none(), "{created:?}");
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
