use crate::agent_template::tests::{publish, template};
use medulla_agent_types::agent_template::AgentTemplateEntry;
use medulla_agent_types::agent_template::{AgentTemplateRetireRequest, TemplateBlock};
use medulla_method_contract::plan_step::StepAgent;
use medulla_method_contract::plan_step::{
    AGENT_AMBIGUOUS, AGENT_DIGEST_CHANGED, AGENT_TAKES_NO_NEW_WORK, AGENT_UNKNOWN,
};
use medulla_persistence_records::agent_fixtures::{mutation_context, open_agent_store};
use medulla_persistence_records::agent_library::seed_agent_for_test;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use std::{collections::BTreeSet, sync::Arc};

fn pin(agent: &AgentTemplateEntry) -> StepAgent {
    StepAgent {
        agent_id: agent.template_id.clone(),
        version: agent.version.clone(),
        definition_digest: agent.definition_digest.clone(),
    }
}

fn code(told: Result<(), String>) -> String {
    let told = told.unwrap_err();
    told.split(':').next().unwrap().to_string()
}

fn checked(store: &AgentLibraryStore, tenant: &str, agent: &StepAgent) -> Result<(), String> {
    store.check_step_agents(tenant, &BTreeSet::from([agent.clone()]))
}

fn names(store: &AgentLibraryStore, tenant: &str) -> Vec<String> {
    let offered = store.offered_agents(tenant).unwrap();
    offered.iter().map(|o| o.agent.agent_id.clone()).collect()
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.33
#[test]
fn a_template_takes_steps_under_its_own_id_while_it_can_be_started() {
    let (_dir, store) = open_agent_store();
    let mine = "tenant-a";
    seed_agent_for_test(&store, mine, "writer", 1);
    let free = publish(&store, "free", 1, 0, template(mine, "clerk")).result;
    let mut shut = template(mine, "shut");
    shut.blocked = Some(TemplateBlock::NoTool);
    let shut = publish(&store, "shut", 2, 0, shut).result.template;
    let mut open = template(mine, "open");
    open.params[0].required = true;
    let open = publish(&store, "open", 3, 0, open).result.template;

    assert_eq!(names(&store, mine), ["clerk", "writer"]);
    let clerk = pin(&free.template);
    checked(&store, mine, &clerk).unwrap();
    let offered = store.offered_agents(mine).unwrap();
    assert_eq!(offered[0].agent, clerk);
    for tool in &free.template.base.tools {
        assert!(offered[0].text.contains(&tool.component_id));
    }
    for (stopped, why) in [(&shut, "no_tool"), (&open, "'model'")] {
        let told = checked(&store, mine, &pin(stopped)).unwrap_err();
        assert!(told.starts_with(AGENT_TAKES_NO_NEW_WORK), "{told}");
        assert!(
            told.contains(why) && told.contains(&stopped.template_id),
            "{told}"
        );
    }

    // Another tenant has neither the template nor a word of it.
    assert!(names(&store, "tenant-b").is_empty());
    let told = checked(&store, "tenant-b", &clerk);
    assert_eq!(code(told), AGENT_UNKNOWN);

    // The next revision stops the pin of the one before, and a retired one offers nothing.
    let mut next = template(mine, "clerk");
    next.version = "2.0.0".into();
    let next = publish(&store, "next", 4, 1, next).result.template;
    assert_eq!(code(checked(&store, mine, &clerk)), AGENT_DIGEST_CHANGED);
    checked(&store, mine, &pin(&next)).unwrap();
    let offered = store.offered_agents(mine).unwrap();
    assert_eq!(offered[0].agent, pin(&next));
    let retire = "agent-template:retire";
    store
        .retire_template(AgentTemplateRetireRequest {
            context: mutation_context(&store, mine, "gone", 5, 2, retire),
            template_id: "clerk".into(),
        })
        .unwrap();
    assert_eq!(names(&store, mine), ["writer"]);
    assert_eq!(code(checked(&store, mine, &pin(&next))), AGENT_UNKNOWN);
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.33
#[test]
fn a_name_of_an_agent_and_a_template_starts_neither() {
    let (_dir, store) = open_agent_store();
    let mine = "tenant-a";
    let digest = seed_agent_for_test(&store, mine, "clerk", 1);
    let agent = StepAgent {
        definition_digest: digest,
        version: store.current(mine, "clerk").unwrap().unwrap().version,
        agent_id: "clerk".into(),
    };
    checked(&store, mine, &agent).unwrap();
    let twin = publish(&store, "twin", 1, 0, template(mine, "clerk")).result;
    let twin = pin(&twin.template);
    for either in [&agent, &twin] {
        assert_eq!(code(checked(&store, mine, either)), AGENT_AMBIGUOUS);
    }
    let retire = "agent-template:retire";
    store
        .retire_template(AgentTemplateRetireRequest {
            context: mutation_context(&store, mine, "gone", 2, 1, retire),
            template_id: "clerk".into(),
        })
        .unwrap();
    checked(&store, mine, &agent).unwrap();
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.33
#[test]
fn the_offer_is_read_again_only_when_a_head_changed() {
    let (_dir, store) = open_agent_store();
    let mine = "tenant-a";
    publish(&store, "free", 1, 0, template(mine, "clerk"));
    let first = store.offered_agents(mine).unwrap();
    assert!(Arc::ptr_eq(&first, &store.offered_agents(mine).unwrap()));
    // The commit of another tenant changes no head of this one.
    publish(&store, "other", 2, 0, template("tenant-b", "clerk"));
    assert!(Arc::ptr_eq(&first, &store.offered_agents(mine).unwrap()));
    publish(&store, "second", 3, 0, template(mine, "reader"));
    assert_eq!(names(&store, mine), ["clerk", "reader"]);
}
