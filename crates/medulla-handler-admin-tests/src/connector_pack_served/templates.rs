//! The agent templates an import makes of the prompts of its pack, from the first import to the
//! agent that is made of one (MEDULLA-TYPED-PACKS-R106.14).

use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_agent_graph_types::agent_graph::{
    AgentGraphDraft, AgentGraphEdge, AgentGraphEdgeKind, AgentGraphNode, AgentGraphNodeKind,
    AgentGraphOp, AgentGraphPublishRequest, AgentGraphShape,
};
use medulla_agent_types::agent_component::AgentComponentKind;
use medulla_agent_types::agent_library::{
    AgentLibraryCurrentEntry, AgentLibraryEntry, AgentLibraryEntryDraft, AgentLibraryKind,
    AgentLibraryLifecycle, AgentLibraryListEntry, AgentLibraryOp, AgentLibraryPage,
    AgentLibraryPublishRequest, AgentLibraryWriteResult, AgentStop,
};
use medulla_agent_types::agent_template::{
    AgentTemplateEntry, AgentTemplateInstantiateRequest, TemplateBlock, TemplateDefaults,
    TemplateModelPin,
};
use medulla_catalog_types::connector_pack::{
    paginate, ConnectorPackIndex, ConnectorPackOp, ConnectorPackRetireRequest, PackAnnotations,
    PackEntryKind, PackEntryOrigin, PackImportReceipt, PackRetireResult, PackWarningCode,
};
use medulla_method_contract::contract::ResourceId;
use medulla_persistence_records::agent_component::seed_component_for_test;
use medulla_persistence_records::agent_library::{
    current_agent_library_policy_digest, AgentLibraryStateExt, AgentLibraryStore,
};
use medulla_protocol_types::protocol::Method;

use super::catalog::{describe, served, statement, stored, work};
use super::contract::ontology;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, context, head_of, imported, ok, skill, tool,
};
use medulla_handler_admin_test_harness::connector_pack_served::{Content, Served, ADMIN, TENANT};

const CLASS: &str = "ex:Order a owl:Class ; rdfs:subClassOf kg:Agreement .\n";

/// A prompt whose agent uses `tools` and the skill of [`parts`].
pub(super) fn prompt(connector: &str, name: &str, tools: &[&str]) -> Content {
    let body = serde_json::json!({
        "schema_version": "1.0",
        "task": name,
        "type": "prompt",
        "source": connector,
        "instructions": {"core_directive": "Look after the orders."},
        "name": name,
        "title": "Orders",
        "description": "Looks after orders.",
        "identity": {"role": "Order clerk", "goal": "Every order\nis right"},
        "agent": {
            "kind": "worker",
            "tools": tools,
            "skills": [format!("{connector}-how")],
            "data": {"reads": ["orders"], "writes": []},
            "guardrails": {"approval_required": ["call remove"], "never": ["Send mail."]},
            "outputs": ["A list of the orders it changed."]
        }
    });
    Content {
        kind: PackEntryKind::Prompt,
        uri: format!("prompt://{connector}/{name}"),
        name: name.to_string(),
        media_type: "application/json",
        body: serde_json::to_vec(&body).unwrap(),
        input_schema: None,
        annotations: PackAnnotations::default(),
        references: Vec::new(),
    }
}

/// `prompts` with the tools `tools`, one skill and one ontology.
fn parts(connector: &str, tools: &[&str], prompts: Vec<Content>) -> Vec<Content> {
    let mut all: Vec<Content> = tools
        .iter()
        .map(|name| tool(connector, name, "Does one thing."))
        .collect();
    all.push(skill(connector, &format!("{connector}-how"), &[]));
    all.push(ontology(connector, CLASS));
    all.extend(prompts);
    all
}

async fn library(served: &Served) -> Arc<AgentLibraryStore> {
    served.state.write().await.ensure_agent_library().unwrap()
}

async fn template(served: &Served, id: &str) -> AgentTemplateEntry {
    let store = library(served).await;
    let found = store.current_template(TENANT, id).unwrap();
    found.unwrap_or_else(|| panic!("no template {id}"))
}

fn names(template: &AgentTemplateEntry) -> Vec<&str> {
    let tools = template.base.tools.iter();
    tools
        .map(|pin| pin.component_id.rsplit('/').next().unwrap())
        .collect()
}

type Pack = (ConnectorPackIndex, Vec<u8>);

/// Import `pack` over `before` and give the receipt.
async fn next(served: &Served, pack: &Pack, before: &PackImportReceipt) -> PackImportReceipt {
    imported(served, pack, Some(head_of(before))).await
}

// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_prompt_makes_a_template_and_a_new_pack_changes_only_what_it_touches() {
    let (served, _guard) = served().await;
    let name = "pack-templates";
    bind(&served, name, ADMIN).await;
    let both = || {
        let first = prompt(name, "clerk", &["list", "remove", "later"]);
        vec![first, prompt(name, "reader", &["list"])]
    };
    let (clerk, reader) = (format!("{name}/clerk"), format!("{name}/reader"));

    let one = build_pack(name, &parts(name, &["list", "remove"], both()));
    let first = imported(&served, &one, None).await;
    let made = template(&served, &clerk).await;
    assert_eq!((names(&made), made.blocked), (vec!["list", "remove"], None));
    assert_eq!(made.missing_tools, ["later"]);
    assert!(made.missing_skills.is_empty());
    assert_eq!(made.base.role, "Order clerk");
    assert_eq!(made.title.as_deref(), Some("Orders"));
    assert_eq!(made.goal.as_deref(), Some("Every order is right"));
    assert_eq!(made.base.system_prompt.kind, AgentComponentKind::McpPrompt);
    let written = &made.base.runtime.conduct;
    assert_eq!(written.guardrails.never, ["Send mail."]);
    assert_eq!(written.guardrails.approval_required, ["call remove"]);
    assert_eq!(written.data.reads, ["orders"]);
    let named: Vec<_> = first
        .warnings
        .iter()
        .filter(|warning| warning.code == PackWarningCode::PromptNameMissing)
        .collect();
    assert_eq!(named.len(), 1, "{:?}", first.warnings);
    let said = &named[0].detail;
    assert!(
        said.contains("'clerk'") && said.contains("tool 'later'"),
        "{said}"
    );

    // A tool nobody names leaves both; the one that was missing gives one a new revision.
    let two = build_pack(name, &parts(name, &["list", "remove", "other"], both()));
    let second = next(&served, &two, &first).await;
    assert_eq!(template(&served, &clerk).await, made);
    let three = parts(name, &["list", "remove", "other", "later"], both());
    let third = next(&served, &build_pack(name, &three), &second).await;
    let now = template(&served, &clerk).await;
    assert_eq!(now.entry_revision, 2);
    assert_eq!(names(&now), ["later", "list", "remove"]);
    assert!(now.missing_tools.is_empty());
    assert_eq!(template(&served, &reader).await.entry_revision, 1);

    // The template goes with its prompt and comes back with it.
    let mut fewer = three.clone();
    fewer.retain(|part| part.name != "clerk");
    let fourth = next(&served, &build_pack(name, &fewer), &third).await;
    let gone = template(&served, &clerk).await;
    assert_eq!(
        (gone.lifecycle, gone.entry_revision),
        (AgentLibraryLifecycle::Withdrawn, 3)
    );
    let fifth = next(&served, &build_pack(name, &three), &fourth).await;
    let back = template(&served, &clerk).await;
    assert_eq!(
        (back.lifecycle, back.entry_revision),
        (AgentLibraryLifecycle::Published, 4)
    );
    assert_eq!(back.definition_digest, now.definition_digest);

    // A prompt an administrator retires takes its template with it for good.
    let key = "retire:clerk";
    let request = ConnectorPackRetireRequest {
        context: context(key),
        connector: ResourceId::new(name).unwrap(),
        uri_pages: paginate(vec![format!("prompt://{name}/clerk")]).unwrap(),
    };
    let _: serde_json::Value = ok(
        "Retire",
        served.pack(key, ConnectorPackOp::Retire { request }).await,
    );
    let retired = template(&served, &clerk).await;
    assert_eq!(retired.lifecycle, AgentLibraryLifecycle::Retired);
    assert_eq!(template(&served, &reader).await.entry_revision, 1);

    // The pack that brings the retired prompt again is refused, one without it is not, and the
    // template stays retired.
    let mut again = three.clone();
    again.push(tool(name, "again", "Does one thing."));
    let answer = medulla_handler_admin_test_harness::connector_pack_served::import(
        &served,
        &build_pack(name, &again),
        Some(head_of(&fifth)),
    )
    .await;
    let answer: serde_json::Value = ok("Import", answer);
    assert!(
        answer.to_string().contains("RETIRED_ENTRY_RETURNED"),
        "{answer}"
    );
    assert_eq!(template(&served, &clerk).await, retired);
    fewer.push(tool(name, "newest", "Does one thing."));
    next(&served, &build_pack(name, &fewer), &fifth).await;
    assert_eq!(template(&served, &clerk).await, retired);
}

// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_agent_is_made_of_the_template_of_a_pack() {
    let (served, _guard) = served().await;
    let name = "pack-starts";
    bind(&served, name, ADMIN).await;
    let mut asked = prompt(name, "asks", &["list"]);
    let mut body: serde_json::Value = serde_json::from_slice(&asked.body).unwrap();
    body["arguments"] = serde_json::json!([{"name": "order", "required": true}]);
    asked.body = serde_json::to_vec(&body).unwrap();
    let prompts = vec![
        prompt(name, "clerk", &["list"]),
        prompt(name, "alone", &["gone"]),
        asked,
    ];
    let pack = build_pack(name, &parts(name, &["list"], prompts));
    imported(&served, &pack, None).await;
    describe(&served, "describe:1", vec![statement(&pack.0)]).await;
    work(&served).await;
    let store = library(&served).await;
    let start = |prompt: &str, defaults: Option<TemplateDefaults>| {
        store.instantiate_template(&AgentTemplateInstantiateRequest {
            tenant_id: TENANT.to_string(),
            template_id: format!("{name}/{prompt}"),
            entry_revision: None,
            agent_id: format!("agent:{prompt}"),
            bindings: BTreeMap::new(),
            defaults,
        })
    };
    let defaults = defaults_of(&store);
    for (prompt, why) in [
        ("alone", TemplateBlock::NoTool),
        ("asks", TemplateBlock::PromptArguments),
    ] {
        let error = start(prompt, Some(defaults.clone())).unwrap_err();
        assert!(
            error.starts_with("TEMPLATE_NOT_STARTABLE") && error.ends_with(why.as_str()),
            "{error}"
        );
    }
    let error = start("clerk", None).unwrap_err();
    assert!(error.starts_with("TEMPLATE_DEFAULT_UNRESOLVED"), "{error}");
    let mut stale = defaults.clone();
    stale.policy_digest = format!("sha256:{}", "7".repeat(64));
    let error = start("clerk", Some(stale)).unwrap_err();
    assert!(error.starts_with("TEMPLATE_DEFAULT_STALE"), "{error}");

    let publish = |key: &'static str, draft| {
        let served = &served;
        async move {
            let mut context = context(key);
            context.expected_revision = Some(0);
            let request = Box::new(AgentLibraryPublishRequest {
                context,
                entry: draft,
            });
            let op = AgentLibraryOp::Publish { request };
            served.call(key, Method::AgentLibrary { op }).await
        }
    };
    let agent = start("clerk", Some(defaults)).unwrap();
    // The prompt that asks for something frames no agent, however it is pinned.
    let mut wrong = agent.clone();
    wrong.agent_id = "agent:wrong".to_string();
    wrong.instantiated_from = None;
    let asks = template(&served, &format!("{name}/asks")).await;
    wrong.system_prompt = asks.base.system_prompt;
    let answer = publish("agent:wrong", wrong).await;
    let error = answer.refusal_text().unwrap_or_default();
    assert!(error.contains("without arguments"), "{error}");

    // An agent that takes out a limit is its publisher's own, not one of the template.
    let mut looser = agent.clone();
    looser.agent_id = "agent:looser".to_string();
    looser.runtime.conduct.guardrails.never.clear();
    let answer = publish("agent:looser", looser.clone()).await;
    let error = answer.refusal_text().unwrap_or_default();
    assert!(error.contains("INSTANCE_DIFFERS_FROM_TEMPLATE"), "{error}");
    looser.instantiated_from = None;
    let own: AgentLibraryWriteResult = ok("Publish", publish("agent:own", looser).await);
    assert_eq!(own.entry.instantiated_from, None);

    let made: AgentLibraryWriteResult = ok("Publish", publish("agent:clerk", agent).await);
    let noted = made.entry.instantiated_from.unwrap().resolved;
    // The profile says how the model is called, not the request.
    assert_eq!(noted.model.unwrap().model_identity, "model:seed");
    assert_eq!(made.entry.runtime.conduct.guardrails.never, ["Send mail."]);

    // The catalog leads from the template to the prompt and on to its tools.
    let held = stored(&served).await;
    let has = |from: &str, to: &str| {
        held.iter().any(|triple| {
            triple.starts_with(&format!("<urn:arbora:asset:{name}:{from}>"))
                && triple.contains("#usesAsset>")
                && triple.contains(&format!("<urn:arbora:asset:{name}:{to}>"))
        })
    };
    assert!(has("template:clerk", "prompt:clerk"), "{held:?}");
    assert!(has("prompt:clerk", "tool:list"));
    assert!(!has("prompt:alone", "tool:gone"));

    // The prompt that goes for good takes its agents out of work, and the answer names them.
    let clerk = store.current(TENANT, "agent:clerk").unwrap().unwrap();
    let framed = |agent: &AgentLibraryEntry| store.refuse_new_work(agent, true);
    framed(&clerk).unwrap();
    let key = "retire:clerk-agents";
    let request = ConnectorPackRetireRequest {
        context: context(key),
        connector: ResourceId::new(name).unwrap(),
        uri_pages: paginate(vec![format!("prompt://{name}/clerk")]).unwrap(),
    };
    let retired: PackRetireResult = ok(
        "Retire",
        served.pack(key, ConnectorPackOp::Retire { request }).await,
    );
    let agents = retired.agents.unwrap();
    let named: Vec<&str> = agents
        .first
        .iter()
        .map(|one| one.agent_id.as_str())
        .collect();
    assert_eq!(
        (agents.count, named),
        (2, vec!["agent:clerk", "agent:looser"])
    );
    let error = framed(&clerk).unwrap_err();
    assert!(error.starts_with("AGENT_PROMPT_RETIRED"), "{error}");
}

/// A template never stays startable with less than its prompt says now.
// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_tighter_prompt_never_leaves_the_looser_template() {
    let (served, _guard) = served().await;
    let name = "pack-tightens";
    bind(&served, name, ADMIN).await;
    let id = format!("{name}/clerk");
    let with = |change: &dyn Fn(&mut serde_json::Value)| {
        let mut clerk = prompt(name, "clerk", &["list"]);
        let mut body: serde_json::Value = serde_json::from_slice(&clerk.body).unwrap();
        change(&mut body);
        clerk.body = serde_json::to_vec(&body).unwrap();
        build_pack(name, &parts(name, &["list"], vec![clerk]))
    };
    let tighter = |body: &mut serde_json::Value| {
        let never = serde_json::json!(["Send mail.", "Delete an order."]);
        body["agent"]["guardrails"]["never"] = never;
    };
    let first = imported(&served, &with(&|_| {}), None).await;

    // A role over two lines is one line in the template.
    let two = with(&|body| {
        tighter(body);
        body["identity"]["role"] = "Order\nclerk".into();
    });
    let second = next(&served, &two, &first).await;
    let now = template(&served, &id).await;
    assert_eq!(now.base.role, "Order clerk");
    let never = &now.base.runtime.conduct.guardrails.never;
    assert_eq!(never, &["Delete an order.", "Send mail."]);

    // A prompt no template can be made of withdraws the one there is, and says why.
    let three = with(&|body| {
        tighter(body);
        body["agent"]["tools"] = serde_json::json!(["list", "bad\nname"]);
    });
    let third = next(&served, &three, &second).await;
    let gone = template(&served, &id).await;
    assert_eq!(gone.lifecycle, AgentLibraryLifecycle::Withdrawn);
    let why = gone.withdrawn_because.unwrap();
    assert!(why.contains("missing_tools"), "{why}");
    let warned = third.warnings.iter();
    let warned = warned.filter(|warning| warning.code == PackWarningCode::TemplateNotDerived);
    assert_eq!(warned.count(), 1, "{:?}", third.warnings);

    // The next readable one brings it back.
    let fourth = next(&served, &two, &third).await;
    let back = template(&served, &id).await;
    assert_eq!(back.lifecycle, AgentLibraryLifecycle::Published);
    assert_eq!(back.withdrawn_because, None);

    // A prompt whose template is withdrawn can still be retired.
    next(&served, &three, &fourth).await;
    let key = "retire:clerk";
    let request = ConnectorPackRetireRequest {
        context: context(key),
        connector: ResourceId::new(name).unwrap(),
        uri_pages: paginate(vec![format!("prompt://{name}/clerk")]).unwrap(),
    };
    let _: PackRetireResult = ok(
        "Retire",
        served.pack(key, ConnectorPackOp::Retire { request }).await,
    );
    let gone = template(&served, &id).await;
    assert_eq!(gone.lifecycle, AgentLibraryLifecycle::Withdrawn);
}

/// The values an installation gives to a start.
fn defaults_of(store: &AgentLibraryStore) -> TemplateDefaults {
    let model = AgentComponentKind::ModelProfile;
    TemplateDefaults {
        model: TemplateModelPin {
            model_profile: seed_component_for_test(store, TENANT, "model:local", model, 90),
            model_identity: "local".to_string(),
        },
        policy_digest: current_agent_library_policy_digest().unwrap(),
    }
}

/// The context of a first revision that the administrator publishes.
fn first_of(key: &str) -> medulla_agent_types::agent_library::AgentLibraryMutationContext {
    let mut context = context(key);
    context.principal =
        medulla_handler_admin_test_harness::connector_pack_served::persistence_id(ADMIN);
    context.caller_principal =
        medulla_handler_admin_test_harness::connector_pack_served::persistence_id(ADMIN);
    context.expected_revision = Some(0);
    context
}

async fn publish_agent(
    served: &Served,
    key: &str,
    entry: AgentLibraryEntryDraft,
) -> Result<AgentLibraryEntry, String> {
    let context = first_of(key);
    let request = Box::new(AgentLibraryPublishRequest { context, entry });
    let op = AgentLibraryOp::Publish { request };
    let answer = served.call(key, Method::AgentLibrary { op }).await;
    match answer.refusal_text() {
        Some(refused) => Err(refused),
        None => Ok(ok::<AgentLibraryWriteResult>("Publish", answer).entry),
    }
}

/// Why the agent takes no new work, as the list, the entry and its head say alike.
async fn stop_of(served: &Served, agent_id: &str, scopes: &[&str]) -> Option<AgentStop> {
    static ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let ask = |op| {
        let number = ASKED.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let key = format!("stop:{number}");
        async move {
            let method = Method::AgentLibrary { op };
            served.call_as(ADMIN, scopes, &key, method).await
        }
    };
    let tenant_id = TENANT.to_string();
    let current = AgentLibraryOp::Current {
        tenant_id: tenant_id.clone(),
        agent_id: agent_id.to_string(),
    };
    let current: Option<AgentLibraryCurrentEntry> = ok("Current", ask(current).await);
    let get = AgentLibraryOp::Get {
        tenant_id: tenant_id.clone(),
        kind: AgentLibraryKind::Agent,
        id: agent_id.to_string(),
    };
    let got: Option<AgentLibraryListEntry> = ok("Get", ask(get).await);
    let list = AgentLibraryOp::List {
        tenant_id,
        kind: None,
        lifecycle: None,
        limit: None,
        cursor: None,
    };
    let page: AgentLibraryPage = ok("List", ask(list).await);
    let listed = page
        .entries
        .into_iter()
        .find(|one| one.agent_id == agent_id);
    let current = current.unwrap().takes_no_new_work;
    assert_eq!(listed.unwrap().takes_no_new_work, current);
    assert_eq!(got.unwrap().takes_no_new_work, current);
    current
}

/// Publish a graph of one step that starts `template` at the definition `digest`.
async fn publish_graph_of(
    served: &Served,
    key: &str,
    template: &str,
    digest: &str,
) -> Result<AgentGraphShape, String> {
    let node = |node_id: &str, kind| AgentGraphNode {
        node_id: node_id.into(),
        kind,
        deps_contract: None,
        output_contract: None,
    };
    let start = AgentGraphNodeKind::Template {
        template_id: template.into(),
        definition_digest: digest.into(),
        bindings: BTreeMap::new(),
    };
    let shape = AgentGraphShape {
        entry_node: "start".into(),
        nodes: vec![node("start", start), node("done", AgentGraphNodeKind::End)],
        edges: vec![AgentGraphEdge {
            from: "start".into(),
            to: "done".into(),
            condition: None,
            kind: AgentGraphEdgeKind::Feeds,
        }],
        max_iterations: 2,
    };
    let context = first_of(key);
    let graph = AgentGraphDraft {
        graph_id: format!("graph:{key}"),
        version: "1.0.0".into(),
        shape: shape.clone(),
        tenant_id: TENANT.into(),
        actor_scope: "action-scope:a".into(),
        purpose_id: "agent-graph:publish".into(),
        policy_digest: current_agent_library_policy_digest().unwrap(),
        synthesis_evidence: None,
        topology: None,
    };
    let request = Box::new(AgentGraphPublishRequest { context, graph });
    let op = AgentGraphOp::Publish { request };
    let answer = served.call(key, Method::AgentGraph { op }).await;
    match answer.refusal_text() {
        Some(refused) => Err(refused),
        None => Ok(shape),
    }
}

/// Once a pack tightens a prompt, nothing starts from the looser revision, wherever it is named,
/// and the agent that was made of it takes no new work.
// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn nothing_starts_from_the_looser_revision_of_a_tightened_prompt() {
    let (served, _guard) = served().await;
    let store = library(&served).await;
    let defaults = defaults_of(&store);
    type Change = fn(&mut serde_json::Value);
    let unknown: Change =
        |body| body["agent"]["guardrail"] = serde_json::json!({"never": ["Pay."]});
    let clean: Change = |body| {
        body["agent"]["guardrails"]["never"] = serde_json::json!(["Send mail.", "Pay."]);
    };
    for (name, change, startable) in [
        ("pack-tight-unknown", unknown, false),
        ("pack-tight-clean", clean, true),
    ] {
        bind(&served, name, ADMIN).await;
        let id = format!("{name}/clerk");
        let key = |what: &str| format!("{name}:{what}");
        let with = |change: Option<Change>| {
            let mut clerk = prompt(name, "clerk", &["list"]);
            let mut body: serde_json::Value = serde_json::from_slice(&clerk.body).unwrap();
            if let Some(change) = change {
                change(&mut body);
            }
            clerk.body = serde_json::to_vec(&body).unwrap();
            build_pack(name, &parts(name, &["list"], vec![clerk]))
        };
        let first = imported(&served, &with(None), None).await;
        describe(&served, &key("describe:1"), vec![statement(&with(None).0)]).await;
        work(&served).await;
        let start = |entry_revision, agent: &str| {
            store.instantiate_template(&AgentTemplateInstantiateRequest {
                tenant_id: TENANT.to_string(),
                template_id: id.clone(),
                entry_revision,
                agent_id: format!("agent:{name}-{agent}"),
                bindings: BTreeMap::new(),
                defaults: Some(defaults.clone()),
            })
        };
        let loose = template(&served, &id).await;
        let running = start(None, "running").unwrap();
        let running = publish_agent(&served, &key("running"), running)
            .await
            .unwrap();
        store.refuse_new_work(&running, true).unwrap();
        let drafted = start(Some(1), "drafted").unwrap();
        let old = loose.definition_digest.as_str();
        let shape = publish_graph_of(&served, &key("early"), &id, old)
            .await
            .unwrap();
        store
            .refuse_new_work_in_graph(TENANT, &shape, true)
            .unwrap();

        let second = next(&served, &with(Some(change)), &first).await;
        describe(
            &served,
            &key("describe:2"),
            vec![statement(&with(Some(change)).0)],
        )
        .await;
        work(&served).await;
        let tight = template(&served, &id).await;
        assert_eq!(
            (tight.entry_revision, tight.blocked.is_none()),
            (2, startable)
        );
        let tightened = second.warnings.iter();
        let tightened = tightened.filter(|one| one.code == PackWarningCode::TemplateTightened);
        assert_eq!(tightened.count(), 1, "{:?}", second.warnings);

        let refused = [
            start(Some(1), "late").map(drop),
            publish_agent(&served, &key("drafted"), drafted)
                .await
                .map(drop),
            publish_graph_of(&served, &key("late"), &id, old)
                .await
                .map(drop),
        ];
        for refused in refused {
            let refused = refused.unwrap_err();
            assert!(refused.contains("TEMPLATE_NOT_STARTABLE"), "{refused}");
        }
        // Refused work says what the template asks for only to those who may read templates.
        for names_it in [false, true] {
            for blocked in [
                store.refuse_new_work(&running, names_it),
                store.refuse_new_work_in_graph(TENANT, &shape, names_it),
            ] {
                let blocked = blocked.unwrap_err();
                assert!(blocked.starts_with("AGENT_LIMITS_TIGHTENED"), "{blocked}");
                let named = blocked.contains("so it takes no new work (");
                assert_eq!(named, names_it, "{blocked}");
            }
        }

        // Whoever reads the agent is told, and hears what the template says only if they may
        // read templates. A pack makes templates without parameters, so nothing is bound that
        // the comparison would have to know of.
        assert!(tight.params.is_empty());
        for (scopes, names_it) in [
            (&["agent:library-read"][..], false),
            (&["agent:library-read", "agent:template-read"], true),
        ] {
            let stop = stop_of(&served, &running.agent_id, scopes).await.unwrap();
            assert_eq!(stop.code, "AGENT_LIMITS_TIGHTENED");
            assert_eq!(stop.reason.contains("so it takes no new work ("), names_it);
        }

        // The present revision starts an agent exactly when it is not blocked itself.
        let now = start(None, "now");
        let present = tight.definition_digest.as_str();
        let graph = publish_graph_of(&served, &key("now"), &id, present).await;
        assert_eq!((now.is_ok(), graph.is_ok()), (startable, startable));
        if let Ok(now) = now {
            let now = publish_agent(&served, &key("now-agent"), now)
                .await
                .unwrap();
            store.refuse_new_work(&now, true).unwrap();
            assert_eq!(stop_of(&served, &now.agent_id, &["*"]).await, None);
        }
    }
}

/// The written limits are never dropped: a word the engine does not know blocks its template, and
/// the rest of the pack is there.
// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_word_the_engine_does_not_know_blocks_the_one_template() {
    let served = Served::new();
    let name = "pack-limits";
    bind(&served, name, ADMIN).await;
    let mut clerk = prompt(name, "clerk", &["list"]);
    let mut body: serde_json::Value = serde_json::from_slice(&clerk.body).unwrap();
    body["agent"]["guardrails"]["only_on_weekdays"] = serde_json::json!(["remove"]);
    body["agent"]["guardrail"] = serde_json::json!({"never": ["Send mail."]});
    clerk.body = serde_json::to_vec(&body).unwrap();
    let prompts = vec![clerk, prompt(name, "reader", &["list"])];
    let receipt = imported(
        &served,
        &build_pack(name, &parts(name, &["list"], prompts)),
        None,
    )
    .await;
    let clerk = template(&served, &format!("{name}/clerk")).await;
    assert_eq!(clerk.blocked, Some(TemplateBlock::UnknownWord));
    let words = ["'guardrail'", "guardrails.'only_on_weekdays'"];
    assert_eq!(clerk.unknown_words, words);
    let said: Vec<_> = receipt
        .warnings
        .iter()
        .filter(|warning| warning.code == PackWarningCode::TemplateBlocked)
        .collect();
    assert_eq!(said.len(), 1, "{:?}", receipt.warnings);
    let uri = format!("prompt://{name}/clerk");
    assert_eq!(said[0].uri.as_deref(), Some(uri.as_str()));
    assert!(words.iter().all(|word| said[0].detail.contains(word)));
    assert_eq!(
        template(&served, &format!("{name}/reader")).await.blocked,
        None
    );
}

/// Fifty tools that a running release lists later are fifty new components, and the 270 the pack
/// had stay as they are.
// spec: MEDULLA-TYPED-PACKS-R106.14
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tools_that_arrive_later_cost_what_they_are() {
    let served = Served::new();
    let name = "pack-grows";
    bind(&served, name, ADMIN).await;
    let own: Vec<String> = (0..270).map(|n| format!("own-{n}")).collect();
    let own: Vec<&str> = own.iter().map(String::as_str).collect();
    let mut all = parts(
        name,
        &own,
        vec![prompt(name, "clerk", &["own-1", "late-1"])],
    );
    let first = imported(&served, &build_pack(name, &all), None).await;
    for n in 0..50 {
        let mut late = tool(name, &format!("late-{n}"), "Listed by the running release.");
        late.annotations.origin = Some(PackEntryOrigin::ListedByRelease);
        all.push(late);
    }
    let began = std::time::Instant::now();
    let second = next(&served, &build_pack(name, &all), &first).await;
    println!("50 beside 270 took {:?}", began.elapsed());
    let counts = &second.counts;
    assert_eq!(
        (counts.published, counts.revised, counts.unchanged),
        (50, 0, first.counts.published)
    );
    let store = library(&served).await;
    let clerk = template(&served, &format!("{name}/clerk")).await;
    assert_eq!(
        (names(&clerk), clerk.entry_revision),
        (vec!["late-1", "own-1"], 2)
    );
    let pin = clerk.base.tools[0].component_id.clone();
    let late = store.current_component(TENANT, &pin).unwrap().unwrap();
    assert_eq!(late.attributes["pack.origin"], "listed_by_release");
}
