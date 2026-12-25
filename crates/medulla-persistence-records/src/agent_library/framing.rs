//! The prompt that frames an agent, once an administrator has retired it
//! (MEDULLA-TYPED-PACKS-R106.14).
//!
//! A withdrawn prompt is gone from the pack of its connector, and agents that pin it keep
//! running. A retired one was taken away for good: no new work starts under it, and whoever
//! retires it hears which agents that stops.

use std::collections::BTreeSet;

use medulla_agent_graph_types::agent_graph::{AgentGraphNodeKind, AgentGraphShape};
use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;

use super::*;

pub use medulla_agent_types::agent_component::AGENT_PROMPT_RETIRED;

/// Most agents a retirement names; the count is of all of them.
const MAX_NAMED_AGENTS: usize = 100;
/// Most graphs that run inside of one graph and are looked at.
const MAX_CHILD_GRAPHS: usize = 1_024;

/// The agents a retired prompt framed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FramedAgents {
    pub count: u64,
    /// The first of them by id, each with the revision of its head.
    pub first: Vec<(String, u64)>,
}

impl AgentLibraryStore {
    /// Refuse new work for `agent` when the head of its system prompt is retired.
    pub fn refuse_retired_prompt(
        &self,
        tenant_id: &str,
        agent_id: &str,
        prompt: &ComponentDependency,
    ) -> Result<(), String> {
        let head = self.current_component(tenant_id, &prompt.component_id)?;
        if head.is_some_and(|head| head.lifecycle == AgentLibraryLifecycle::Retired) {
            return Err(format!(
                "{AGENT_PROMPT_RETIRED}: the system prompt '{}' of agent '{agent_id}' was \
                 retired, so the agent takes no new work",
                prompt.component_id
            ));
        }
        Ok(())
    }

    /// [`Self::refuse_retired_prompt`] for every agent a graph runs, also in the graphs inside it.
    pub fn refuse_retired_prompts_of_graph(
        &self,
        tenant_id: &str,
        shape: &AgentGraphShape,
    ) -> Result<(), String> {
        let mut seen = BTreeSet::new();
        let mut open = vec![shape.clone()];
        while let Some(shape) = open.pop() {
            for node in &shape.nodes {
                match &node.kind {
                    AgentGraphNodeKind::Agent {
                        agent_id,
                        definition_digest,
                    } => {
                        let entries = self.revisions(tenant_id, agent_id)?;
                        for entry in entries
                            .iter()
                            .filter(|entry| &entry.definition_digest == definition_digest)
                        {
                            self.refuse_retired_prompt(tenant_id, agent_id, &entry.system_prompt)?;
                        }
                    }
                    AgentGraphNodeKind::Template {
                        template_id,
                        definition_digest,
                        bindings,
                    } => {
                        let entries = self.template_revisions(tenant_id, template_id)?;
                        for entry in entries
                            .iter()
                            .filter(|entry| &entry.definition_digest == definition_digest)
                        {
                            let own = &entry.base.system_prompt;
                            let bound = entry
                                .params
                                .iter()
                                .find(|param| {
                                    param.replaces == own.component_id && param.kind == own.kind
                                })
                                .and_then(|param| bindings.get(&param.name));
                            let prompt = bound.unwrap_or(own);
                            self.refuse_retired_prompt(tenant_id, template_id, prompt)?;
                        }
                    }
                    AgentGraphNodeKind::Graph {
                        graph_id,
                        shape_digest,
                    } => {
                        if !seen.insert((graph_id.clone(), shape_digest.clone())) {
                            continue;
                        }
                        if seen.len() > MAX_CHILD_GRAPHS {
                            return Err(format!(
                                "agent graph runs more than {MAX_CHILD_GRAPHS} other graphs"
                            ));
                        }
                        let child = self.graph_revisions(tenant_id, graph_id)?;
                        let child = child
                            .into_iter()
                            .find(|child| &child.shape_digest == shape_digest);
                        open.extend(child.map(|child| child.shape));
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }

    /// The published agents whose system prompt is one of `prompts`.
    pub fn agents_framed_by(
        &self,
        tenant_id: &str,
        prompts: &BTreeSet<&str>,
    ) -> Result<FramedAgents, String> {
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::AGENT_LIBRARY_HEADS)?;
        let revisions = read.open_owner_table(medulla_storage::AGENT_LIBRARY_REVISIONS)?;
        let mut framed = FramedAgents::default();
        for row in heads
            .range((tenant_id, "")..)
            .map_err(|error| error.to_string())?
        {
            let (key, revision) = row.map_err(|error| error.to_string())?;
            let (row_tenant, agent_id) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            let revision = revision.value();
            let value = revisions
                .get((tenant_id, agent_id, revision))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "agent library head points to a missing revision".to_string())?;
            let entry = decode_entry(value.value())?;
            if entry.is_retired() || !prompts.contains(entry.system_prompt.component_id.as_str()) {
                continue;
            }
            framed.count += 1;
            if framed.first.len() < MAX_NAMED_AGENTS {
                framed.first.push((agent_id.to_string(), revision));
            }
        }
        Ok(framed)
    }
}
