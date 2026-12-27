//! MEDULLA-DECISION-ENGINE-R134.110.3, R134.110.4, R134.110.7, R134.751: the
//! `ToolRelevance` family ranks the tenant's published tools through the tool
//! index and selects a covering subset inside the token budget. `Decide` writes
//! nothing; every refusal returns its code and no tools; another tenant's
//! tools and roles never take part.

use super::*;
use medulla_agent_types::agent_component::{AgentComponentDraft, AgentComponentFacts, ToolEffect};
use medulla_decision_types::decision::tool_relevance::ToolAssignmentRequest;
use medulla_h_decide_base::decide::tool_index::ToolIndexCache;
use medulla_persistence_records::agent_component::test_component_draft;
use {
    medulla_decision_statistical_types::decision::record::premise::PremiseClass,
    medulla_decision_types::decision::record::AbstainReason,
    medulla_decision_types::decision::record::ResolutionKind,
};

const FOREIGN: &str = "tenant-foreign";
const TASK: &str = "export the quarterly report";

fn tool_draft(
    tenant: &str,
    id: &str,
    name: &str,
    summary: &str,
    tokens: u32,
    capabilities: &[&str],
) -> AgentComponentDraft {
    let mut draft = test_component_draft(tenant, id);
    draft.summary = summary.to_string();
    draft.facts = AgentComponentFacts::Tool {
        effect: ToolEffect::Read,
        required_scopes: Vec::new(),
        input_schema_digest: None,
        output_schema_digest: None,
        read_only_hint: None,
        destructive_hint: None,
        idempotent_hint: None,
        open_world_hint: None,
        modalities: Default::default(),
        cost: None,
        latency_declared: None,
        side_effects: None,
        declared_by: None,
        schema_tokens: Some(tokens),
        read_only_unproven: false,
    };
    draft.declared_capabilities = capabilities.iter().map(|cap| cap.to_string()).collect();
    draft
        .attributes
        .insert("name".to_string(), name.to_string());
    draft
}

fn publish_tool(
    h: &Harness,
    tenant: &str,
    id: &str,
    name: &str,
    summary: &str,
) -> ComponentDependency {
    h.commit_in(
        tenant,
        tool_draft(tenant, id, name, summary, 100, &[]),
        None,
    )
    .unwrap()
}

/// Six tools of which one answers `TASK`.
fn publish_catalog(h: &Harness, tenant: &str) {
    for (id, name, summary) in [
        (
            "tool-export",
            "export report",
            "export the quarterly sales report to a file",
        ),
        (
            "tool-mail",
            "send email",
            "send an email message to a recipient",
        ),
        ("tool-weather", "weather lookup", "forecast for a city"),
        (
            "tool-calendar",
            "calendar entry",
            "create a meeting invitation",
        ),
        (
            "tool-translate",
            "translate text",
            "convert prose between languages",
        ),
        (
            "tool-resize",
            "resize image",
            "scale a picture to a new size",
        ),
    ] {
        publish_tool(h, tenant, id, name, summary);
    }
}

fn assignment(
    role: &str,
    top_k: u32,
    budget: u32,
    capabilities: &[&str],
    embedding: Option<Vec<i64>>,
) -> TypedParam {
    TypedParam {
        name: "tool_assignment".to_string(),
        value: TypedValue::ToolAssignment(Box::new(ToolAssignmentRequest {
            schema_version: 1,
            task_text: TASK.to_string(),
            task_embedding: embedding.map(|values| BoundedVec::new(values).unwrap()),
            agent_role_iri: role.to_string(),
            top_k,
            context_budget_tokens: budget,
            required_capabilities: BoundedVec::new(
                capabilities.iter().map(|cap| cap.to_string()).collect(),
            )
            .unwrap(),
            servers: None,
            tools: None,
        })),
    }
}

fn relevance_request(
    h: &Harness,
    tenant: &str,
    policy: DecisionPolicyRef,
    param: TypedParam,
) -> DecideRequest {
    let schema = publish_route_schema_in(h, tenant);
    let mut request = request(&schema, None, policy, QuestionSafety::Ordinary);
    request.tenant_id = tenant.to_string();
    request.question.kind = QuestionKind::ToolRelevance;
    request.params = BoundedVec::new(vec![param]).unwrap();
    request
}

fn ask_in(
    h: &Harness,
    tenant: &str,
    request: DecideRequest,
) -> Result<StatisticalDecisionRecord, String> {
    let ctx = medulla_h_decide_base::decide::stat_executor::ExecutionContext {
        store: h.store.as_ref(),
        tenant_id: tenant,
        now_ms: 1_000,
        server_secret: b"decide-stat-test-secret",
        matched: &[],
        designation: None,
        reader: None,
        assistant_profile: None,
        observation_windows: None,
        type_digest: None,
        recommend_catalog: None,
        defect_triage: None,
    };
    medulla_h_decide::decide::stat_decide::decide_blocking(
        &ctx,
        &request,
        None,
        0,
        "decider".to_string(),
        std::time::Instant::now(),
    )
    .map(|batch| batch.records.as_slice()[0].clone())
}

fn ranked(record: &StatisticalDecisionRecord) -> Vec<String> {
    match &record.outcome {
        StatisticalOutcome::Advisory { scores, .. } => scores
            .iter()
            .map(|option| option.option_id.clone())
            .collect(),
        other => panic!("expected a ranking, got {other:?}"),
    }
}

fn abstain_codes(record: &StatisticalDecisionRecord) -> Vec<String> {
    match &record.outcome {
        StatisticalOutcome::Abstained { reasons } => reasons
            .iter()
            .map(|reason| match reason {
                AbstainReason::Family { code, .. } => code.as_str().to_string(),
                other => panic!("unexpected abstain reason {other:?}"),
            })
            .collect(),
        other => panic!("expected an abstention, got {other:?}"),
    }
}

// spec: MEDULLA-DECISION-ENGINE-R134.110.3
// spec: MEDULLA-DECISION-ENGINE-R134.110.6
#[tokio::test]
async fn catalog_change_reorders_the_ranking() {
    let h = Harness::new().await;
    publish_catalog(&h, TENANT);
    // Another tenant's better match never appears in this tenant's ranking.
    publish_tool(
        &h,
        FOREIGN,
        "tool-foreign",
        "quarterly report export",
        "export the quarterly report export report",
    );
    let ask = |h: &Harness| {
        ask_in(
            h,
            TENANT,
            relevance_request(
                h,
                TENANT,
                DecisionPolicyRef::Default,
                assignment("", 10, 1000, &[], None),
            ),
        )
        .unwrap()
    };
    let before = ask(&h);
    assert_eq!(ranked(&before), vec!["tool-export".to_string()]);
    assert_eq!(before.resolution_kind, ResolutionKind::Statistical);
    assert_eq!(before.evidence_class, EvidenceClass::Claim);
    let cache = ToolIndexCache::of(&h.store);
    assert_eq!(cache.rebuilds(), 1);
    // The same generation reuses the cached index.
    assert_eq!(ranked(&ask(&h)), vec!["tool-export".to_string()]);
    assert_eq!(cache.rebuilds(), 1);

    // A better match published after the first answer reorders the ranking.
    publish_tool(
        &h,
        TENANT,
        "tool-quarterly",
        "quarterly report export",
        "export the quarterly report export report",
    );
    let after = ask(&h);
    assert_eq!(
        ranked(&after),
        vec!["tool-quarterly".to_string(), "tool-export".to_string()]
    );
    assert_eq!(after.evidence_class, EvidenceClass::Claim);
    assert_eq!(cache.rebuilds(), 2);
    // Each returned tool carries its Claim premise and the catalog digest is
    // a Definition premise (R134.110.5 evidence the family seals).
    let facts: Vec<&str> = after
        .premises
        .iter()
        .map(|premise| premise.fact.as_str())
        .collect();
    assert!(facts
        .iter()
        .any(|fact| fact.starts_with("tool_rank:tool=tool-quarterly;")
            && fact.contains("fused_rank=1")));
    assert!(after.premises.iter().any(|premise| {
        premise.class == PremiseClass::Definition && premise.fact.starts_with("catalog_digest=")
    }));
}

// spec: MEDULLA-DECISION-ENGINE-R134.2
#[tokio::test]
async fn served_ranking_selects_covering_subset() {
    let h = Harness::new().await;
    publish_catalog(&h, TENANT);
    // A revision of the matching tool that declares the capability a request
    // may require.
    h.commit_in(
        TENANT,
        tool_draft(
            TENANT,
            "tool-export",
            "export report",
            "export the quarterly sales report to a file",
            100,
            &["cap:export"],
        ),
        None,
    )
    .unwrap();
    let ask = |h: &Harness, capabilities: &[&str]| {
        ask_in(
            h,
            TENANT,
            relevance_request(
                h,
                TENANT,
                DecisionPolicyRef::Default,
                assignment("", 10, 1000, capabilities, None),
            ),
        )
        .unwrap()
    };

    // The relevant tool that declares the required capability is selected.
    let covered = ask(&h, &["cap:export"]);
    assert_eq!(ranked(&covered), vec!["tool-export".to_string()]);
    assert_eq!(covered.resolution_kind, ResolutionKind::Statistical);

    // No relevant tool declares this capability, so the family abstains with
    // the stable code and returns no tool.
    let uncovered = ask(&h, &["cap:absent"]);
    assert_eq!(
        abstain_codes(&uncovered),
        vec!["TOOL_SUBSET_CAPABILITY_UNCOVERABLE".to_string()]
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.110.5
#[tokio::test]
async fn record_lists_scores_rank_and_revision() {
    let h = Harness::new().await;
    publish_catalog(&h, TENANT);
    let record = ask_in(
        &h,
        TENANT,
        relevance_request(
            &h,
            TENANT,
            DecisionPolicyRef::Default,
            assignment("", 10, 1000, &[], None),
        ),
    )
    .unwrap();
    assert_eq!(record.evidence_class, EvidenceClass::Claim);

    // The record lists each returned tool with its score.
    let StatisticalOutcome::Advisory { scores, .. } = &record.outcome else {
        panic!("expected a ranking, got {:?}", record.outcome);
    };
    assert_eq!(scores.as_slice().len(), 1);
    assert_eq!(scores.as_slice()[0].option_id, "tool-export");
    assert!(scores.as_slice()[0].score.value > 0);

    // One Claim premise per returned tool names its ranks and the index
    // revision, which is the library generation.
    let index = ToolIndexCache::of(&h.store).get(&h.store, TENANT).unwrap();
    let rank_premises: Vec<_> = record
        .premises
        .iter()
        .filter(|premise| premise.fact.starts_with("tool_rank:"))
        .collect();
    assert_eq!(rank_premises.len(), 1);
    assert_eq!(rank_premises[0].class, PremiseClass::Claim);
    let fields: std::collections::BTreeMap<&str, &str> = rank_premises[0]
        .fact
        .trim_start_matches("tool_rank:")
        .split(';')
        .filter_map(|field| field.split_once('='))
        .collect();
    assert_eq!(fields["tool"], "tool-export");
    assert_eq!(fields["fused_rank"], "1");
    assert_eq!(fields["embedding"], "none");
    assert_ne!(fields["lexical"], "none");
    assert_eq!(fields["index_revision"], index.generation.to_string());

    // The catalog digest is a Definition premise of 64 lowercase hex digits.
    let digest = record
        .premises
        .iter()
        .find(|premise| premise.fact.starts_with("catalog_digest="))
        .expect("catalog digest premise");
    assert_eq!(digest.class, PremiseClass::Definition);
    let hex = digest.fact.trim_start_matches("catalog_digest=");
    assert_eq!(hex, index.catalog_digest);
    assert_eq!(hex.len(), 64);
    assert!(hex
        .chars()
        .all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()));

    // The sealed record digest recomputes from the record.
    assert_eq!(
        record.record_digest,
        medulla_decision_types::decision::digest::statistical_record_digest(&record)
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.110.4
#[tokio::test]
async fn each_refusal_returns_its_code_and_no_tools() {
    let h = Harness::new().await;
    let default = || DecisionPolicyRef::Default;
    let ask = |h: &Harness, tenant: &str, policy: DecisionPolicyRef, param: TypedParam| {
        ask_in(h, tenant, relevance_request(h, tenant, policy, param))
    };

    // EMPTY_CATALOG: the tenant holds no tool.
    let record = ask(&h, TENANT, default(), assignment("", 10, 1000, &[], None)).unwrap();
    assert_eq!(abstain_codes(&record), vec!["EMPTY_CATALOG".to_string()]);

    publish_catalog(&h, TENANT);
    // BUDGET_BELOW_MINIMUM: every tool costs 100 tokens.
    let record = ask(&h, TENANT, default(), assignment("", 10, 99, &[], None)).unwrap();
    assert_eq!(
        abstain_codes(&record),
        vec!["BUDGET_BELOW_MINIMUM".to_string()]
    );

    // UNKNOWN_ROLE: a toolset of another tenant is no role here.
    h.commit_in(
        FOREIGN,
        {
            let mut draft = test_component_draft(FOREIGN, "role-foreign");
            draft.kind = AgentComponentKind::Toolset;
            draft.facts = AgentComponentFacts::Toolset {
                transport: medulla_agent_types::agent_component::ToolsetTransport::Function,
            };
            draft
        },
        None,
    )
    .unwrap();
    for role in ["role-foreign", "role-nobody"] {
        let error = ask(&h, TENANT, default(), assignment(role, 10, 1000, &[], None)).unwrap_err();
        assert!(error.contains("UNKNOWN_ROLE"), "{error}");
    }

    // EMBEDDING_DIMENSION_MISMATCH: a tool embedding of 2 components against a
    // task embedding of 3.
    let mut draft = tool_draft(
        TENANT,
        "tool-embedded",
        "embedded export",
        "export report",
        100,
        &[],
    );
    draft
        .attributes
        .insert("embedding_q32".to_string(), "4294967296,0".to_string());
    h.commit(draft, None).unwrap();
    let error = ask(
        &h,
        TENANT,
        default(),
        assignment("", 10, 1000, &[], Some(vec![1 << 32, 0, 0])),
    )
    .unwrap_err();
    assert!(error.contains("EMBEDDING_DIMENSION_MISMATCH"), "{error}");

    // The refusals wrote nothing: no decision-log row of any kind exists.
    assert_eq!(
        h.store
            .decision_rows(TENANT, "run_record/")
            .collect::<Result<Vec<_>, String>>()
            .unwrap()
            .len(),
        0
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.751
#[tokio::test]
async fn a_question_gets_the_best_tools_of_the_servers_it_names() {
    let h = Harness::new().await;
    publish_catalog(&h, TENANT);
    let on = |server: &str, id: &str, summary: &str| {
        let mut draft = tool_draft(TENANT, id, "report tool", summary, 9_000, &[]);
        draft
            .attributes
            .insert("pack.connector".to_string(), server.to_string());
        h.commit_in(TENANT, draft, None).unwrap();
    };
    // Sixty better matches on a server that the asker may not use.
    for index in 0..60 {
        on("closed", &format!("mcp-closed-{index:02}"), TASK);
    }
    for index in 0..55 {
        on(
            "open",
            &format!("mcp-open-{index:02}"),
            "export of one report among several other things",
        );
    }
    let ask = |servers: Option<&[&str]>| {
        let mut param = assignment("", 50, u32::MAX, &[], None);
        let TypedValue::ToolAssignment(asked) = &mut param.value else {
            unreachable!()
        };
        asked.servers = servers
            .map(|names| BoundedVec::new(names.iter().map(|n| n.to_string()).collect()).unwrap());
        ask_in(
            &h,
            TENANT,
            relevance_request(&h, TENANT, DecisionPolicyRef::Default, param),
        )
        .unwrap()
    };
    let everywhere = ranked(&ask(None));
    assert_eq!(everywhere.len(), 50, "the request decides how many");
    assert!(everywhere.iter().all(|id| id.starts_with("mcp-closed-")));
    let within = ranked(&ask(Some(&["open"])));
    assert_eq!(within.len(), 50);
    assert!(within.iter().all(|id| id.starts_with("mcp-open-")));
    // Naming no server is not naming all of them.
    assert_eq!(
        abstain_codes(&ask(Some(&[]))),
        vec!["EMPTY_CATALOG".to_string()]
    );
}

/// A tool that states no schema size can not be counted against a budget. It is not ranked, and
/// the answer says so for the tools the question may see.
// spec: MEDULLA-DECISION-ENGINE-R134.110.5
#[tokio::test]
async fn an_answer_names_the_tools_it_could_not_rank() {
    let h = Harness::new().await;
    let unpriced = |id: &str, connector: &str| {
        let mut draft = tool_draft(TENANT, id, "export report", "export the report", 1, &[]);
        let AgentComponentFacts::Tool { schema_tokens, .. } = &mut draft.facts else {
            panic!("a tool")
        };
        *schema_tokens = None;
        draft
            .attributes
            .insert("pack.connector".into(), connector.into());
        h.commit_in(TENANT, draft, None).unwrap();
    };
    unpriced("tool-unpriced-a", "open");
    let ask = |servers: Option<&[&str]>, role: &str| {
        let mut param = assignment(role, 10, 1000, &[], None);
        if let TypedValue::ToolAssignment(asked) = &mut param.value {
            asked.servers = servers.map(|names| {
                BoundedVec::new(names.iter().map(|n| n.to_string()).collect()).unwrap()
            });
        }
        ask_in(
            &h,
            TENANT,
            relevance_request(&h, TENANT, DecisionPolicyRef::Default, param),
        )
        .unwrap()
    };
    let said = |record: &StatisticalDecisionRecord| {
        let fact = record
            .premises
            .iter()
            .map(|premise| premise.fact.as_str())
            .find(|fact| fact.starts_with("tools_considered="));
        fact.unwrap().to_string()
    };
    // No tool can be ranked at all, and a role that nobody published sees none.
    let nothing = ask(None, "");
    assert_eq!(abstain_codes(&nothing), vec!["EMPTY_CATALOG".to_string()]);
    assert_eq!(
        said(&nothing),
        "tools_considered=0;unknown_cost=1;first=tool-unpriced-a"
    );
    assert_eq!(
        said(&ask(None, "nobody")),
        "tools_considered=0;unknown_cost=0;first="
    );

    publish_catalog(&h, TENANT);
    unpriced("tool-unpriced-b", "closed");
    let all = ask(None, "");
    assert_eq!(ranked(&all), vec!["tool-export".to_string()]);
    assert_eq!(
        said(&all),
        "tools_considered=6;unknown_cost=2;first=tool-unpriced-a,tool-unpriced-b"
    );
    // A question for one server hears nothing of another one.
    assert_eq!(
        said(&ask(Some(&["open"]), "")),
        "tools_considered=0;unknown_cost=1;first=tool-unpriced-a"
    );
}

// Covers the retired and republished cases of R134.110.7; the connector-pack
// `Withdrawn` case is proved by `withdrawn_pack_tool_leaves_the_tool_index`.
// spec: MEDULLA-DECISION-ENGINE-R134.110.7
#[tokio::test]
async fn index_follows_library_generation_and_hides_invisible_tools() {
    let h = Harness::new().await;
    let ask = |h: &Harness| {
        ask_in(
            h,
            TENANT,
            relevance_request(
                h,
                TENANT,
                DecisionPolicyRef::Default,
                assignment("", 10, 1000, &[], None),
            ),
        )
        .unwrap()
    };
    let generation = |h: &Harness| -> u64 {
        let index = ToolIndexCache::of(&h.store).get(&h.store, TENANT).unwrap();
        index.generation
    };
    publish_catalog(&h, TENANT);
    // Another tenant's tool changes neither this tenant's generation nor result.
    publish_tool(
        &h,
        FOREIGN,
        "tool-foreign",
        "quarterly report export",
        "export the quarterly report export report",
    );
    let first = generation(&h);
    assert_eq!(first, 6, "six tools at revision 1");
    assert_eq!(ranked(&ask(&h)), vec!["tool-export".to_string()]);

    // A retired tool leaves the ranking and the catalog digest; the generation
    // still grows because the tombstone is a new revision.
    let digest_before = ToolIndexCache::of(&h.store)
        .get(&h.store, TENANT)
        .unwrap()
        .catalog_digest
        .clone();
    h.retire_in(TENANT, "tool-export", 1).unwrap();
    let retired = generation(&h);
    assert!(retired > first);
    let record = ask(&h);
    assert_eq!(abstain_codes(&record), vec!["NO_RELEVANT_TOOL".to_string()]);
    let digest_after = ToolIndexCache::of(&h.store)
        .get(&h.store, TENANT)
        .unwrap()
        .catalog_digest
        .clone();
    assert_ne!(digest_before, digest_after);

    // Republishing the capability under a new id raises the generation again
    // and the tool ranks.
    publish_tool(
        &h,
        TENANT,
        "tool-export-v2",
        "export report",
        "export the quarterly sales report to a file",
    );
    assert!(generation(&h) > retired);
    assert_eq!(ranked(&ask(&h)), vec!["tool-export-v2".to_string()]);
    let rebuilds = ToolIndexCache::of(&h.store).rebuilds();
    let _ = ask(&h);
    assert_eq!(
        ToolIndexCache::of(&h.store).rebuilds(),
        rebuilds,
        "no rebuild at an unchanged generation"
    );
}

/// A question that names no set is about the whole tenant, which only the System identity may ask.
// spec: MEDULLA-DECISION-ENGINE-R134.110.8
#[tokio::test]
async fn only_the_system_identity_asks_without_a_tool_set() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    for (role, answered) in [(AgentRole::System, true), (AgentRole::Agent, false)] {
        let mut isolation = ServerState::test_isolation("root");
        isolation.register_agent(AgentIdentity {
            agent_id: "decider".to_string(),
            role,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let h = Harness::with_isolation(isolation).await;
        publish_catalog(&h, TENANT);
        let ask = |servers: Option<Vec<String>>| {
            let mut param = assignment("", 10, u32::MAX, &[], None);
            if let TypedValue::ToolAssignment(asked) = &mut param.value {
                asked.servers = servers.map(|names| BoundedVec::new(names).unwrap());
            }
            relevance_request(&h, TENANT, DecisionPolicyRef::Default, param)
        };
        let whole = decide(&h, ask(None)).await;
        assert_eq!(whole.is_ok(), answered, "{whole:?}");
        if let Err(refused) = whole {
            assert!(refused.contains("TOOL_SET_REQUIRED"), "{refused}");
        }
        assert!(decide(&h, ask(Some(Vec::new()))).await.is_ok());
    }
}

/// An instance without sign-in admits a program of its own name into a tenant. That program is not
/// the owner of the instance, so it names its tools as everybody else does.
// spec: MEDULLA-DECISION-ENGINE-R134.110.8
#[tokio::test]
async fn a_named_program_of_an_instance_without_sign_in_names_its_tools() {
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    let mut isolation = ServerState::test_isolation("anonymous");
    isolation.register_agent(AgentIdentity {
        agent_id: "outside".to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: Vec::new(),
    });
    let h = Harness::with_isolation(isolation).await;
    h.state.write().await.local_anonymous = true;
    publish_catalog(&h, TENANT);
    let param = assignment("", 10, u32::MAX, &[], None);
    let asked = relevance_request(&h, TENANT, DecisionPolicyRef::Default, param);
    let program =
        medulla_server_api_knob_config::authority_context::VerifiedRequestContext::sandbox_tenant(
            "outside",
            TENANT,
            vec!["kg:read".to_string()],
            "outside:1".to_string(),
        );
    let answer = medulla_h_decide::decide::statistical::handle_decide(&h.state, 1, &program, asked);
    let refused = decode::<DecisionBatch>(answer.await).unwrap_err();
    assert!(refused.contains("TOOL_SET_REQUIRED"), "{refused}");
}

/// The guard and the ranking read the same parameter. A second one, with an empty set, does not
/// open the tenant: not before the assignment, not behind it, not for a person and not for a run.
// spec: MEDULLA-DECISION-ENGINE-R134.110.8
#[tokio::test]
async fn a_second_parameter_never_stands_for_the_set_of_the_assignment() {
    use medulla_decision_statistical_types::decision::tool_set::{AskedTools, TOOL_SET_PARAM};
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;

    let mut isolation = ServerState::test_isolation("root");
    for agent_id in ["alice", "host"] {
        isolation.register_agent(AgentIdentity {
            agent_id: agent_id.to_string(),
            role: AgentRole::Agent,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    }
    let h = Harness::with_isolation(isolation).await;
    publish_catalog(&h, TENANT);
    let person = VerifiedRequestContext::verified_for_test_in_tenant("alice", TENANT);
    let run = VerifiedRequestContext::verified_for_test_in_tenant("host", TENANT)
        .acting_under_delegation("alice", Vec::new(), vec!["kg:read".to_string()], None, None)
        .unwrap();
    assert!(run.acting_host().is_some());

    let whole = || assignment("", 10, u32::MAX, &[], None);
    let mut renamed = whole();
    renamed.name = "other".to_string();
    if let TypedValue::ToolAssignment(asked) = &mut renamed.value {
        asked.servers = Some(BoundedVec::default());
    }
    let empty = TypedParam {
        name: TOOL_SET_PARAM.to_string(),
        value: TypedValue::ToolSet(Box::new(AskedTools {
            servers: Some(BoundedVec::default()),
            tools: None,
        })),
    };
    for asker in [&person, &run] {
        for second in [&renamed, &empty] {
            for params in [vec![whole(), second.clone()], vec![second.clone(), whole()]] {
                let mut asked = relevance_request(&h, TENANT, DecisionPolicyRef::Default, whole());
                asked.params = BoundedVec::new(params).unwrap();
                let answer =
                    medulla_h_decide::decide::statistical::handle_decide(&h.state, 1, asker, asked);
                let refused = decode::<DecisionBatch>(answer.await).unwrap_err();
                assert!(refused.contains("PARAMETER_INVALID"), "{refused}");
                assert!(!refused.contains("report"), "{refused}");
            }
        }
    }
}

/// Any question can take its candidates from the library. Without a set it would list the tools of
/// the tenant, whatever its kind is called.
// spec: MEDULLA-DECISION-ENGINE-R134.110.8
#[tokio::test]
async fn a_question_of_another_kind_lists_only_the_tools_it_names() {
    use medulla_decision_statistical_types::decision::tool_set::{AskedTools, TOOL_SET_PARAM};
    use medulla_decision_types::decision::request::LibraryCandidateScope;
    let h = Harness::with_isolation(ServerState::test_isolation("root")).await;
    publish_catalog(&h, TENANT);
    let scope = LibraryCandidateScope {
        kinds: BoundedVec::new(vec![AgentComponentKind::Tool]).unwrap(),
        classification_under: None,
    };
    let schema = publish_route_schema_in(&h, TENANT);
    let ask = |params: Vec<TypedParam>| {
        let mut asked = request(
            &schema,
            None,
            DecisionPolicyRef::Default,
            QuestionSafety::Ordinary,
        );
        asked.candidates = CandidateSource::AgentLibrary {
            scope: scope.clone(),
        };
        asked.params = BoundedVec::new(params).unwrap();
        asked
    };
    let refused = decide(&h, ask(Vec::new())).await.unwrap_err();
    assert!(refused.contains("TOOL_SET_REQUIRED"), "{refused}");

    let none = TypedParam {
        name: TOOL_SET_PARAM.to_string(),
        value: TypedValue::ToolSet(Box::new(AskedTools {
            servers: Some(BoundedVec::default()),
            tools: None,
        })),
    };
    // Nothing is named, so the answer or its refusal shows no tool of the tenant.
    let answer = format!("{:?}", decide(&h, ask(vec![none])).await);
    assert!(!answer.contains("TOOL_SET_REQUIRED"), "{answer}");
    assert!(!answer.contains("tool-"), "{answer}");
}

// spec: MEDULLA-DECISION-ENGINE-R134.110.10
#[tokio::test]
async fn the_numbers_of_an_answer_are_of_its_own_tools() {
    use medulla_decision_statistical_types::decision::tool_set::ToolSet;
    let h = Harness::new().await;
    let publish = |server: &str, id: &str| {
        let mut draft = tool_draft(TENANT, id, "report tool", TASK, 10, &[]);
        draft
            .attributes
            .insert("pack.connector".to_string(), server.to_string());
        h.commit_in(TENANT, draft, None).unwrap();
    };
    publish("one", "tool-one");
    publish("two", "tool-two");
    let numbers = |server: &str| {
        let index = ToolIndexCache::of(&h.store).get(&h.store, TENANT).unwrap();
        index.numbers(&ToolSet::new(Some(&[server.to_string()]), None))
    };
    let (one, two) = (numbers("one"), numbers("two"));
    assert_ne!(one.digest, two.digest);
    // The second question reads what the first one counted.
    assert!(std::sync::Arc::ptr_eq(&one, &numbers("one")));
    publish("two", "tool-two-b");
    assert_eq!(numbers("one"), one);
    let grown = numbers("two");
    assert!(grown.revision > two.revision);
    assert_ne!(grown.digest, two.digest);
    // A set of nothing tells nothing of what the tenant has.
    assert_eq!(numbers("nobody").revision, 0);
}
