//! The agents offered to a tenant: the published agents of its library and the published templates
//! of its installation and its connector packs, each with why it takes no step, if so
//! (MEDULLA-DECISION-ENGINE-R134.111.30, R134.111.33).
//!
//! What names an agent for a step reads it here, by [`NewWork::named`] or by
//! [`AgentLibraryStore::offered_agents`]: a plan, a workflow and the start of a step. A template is
//! no second agent: its pin is its own id with the version and the digest of its present revision,
//! and nothing of it is copied into the library.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::sync::Arc;

use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::agent_template::{AgentTemplateEntry, TemplateOrigin};
use medulla_catalog_types::connector_pack::ids::pack_projection_graph_name;
use medulla_types_contract::contract::ResourceId;
use medulla_types_contract::plan_step::StepAgent;
use sha2::{Digest, Sha256};

use super::super::agent_component::{component_tables, scan_tenant_heads, ComponentLayer};
use super::super::agent_template::{template_tables, TemplateLayer};
use super::framing::NewWork;
use super::*;

/// The store slot that keeps what was read for each tenant.
const SLOT: &str = "agent_library.offered";

/// An agent that can take a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedAgent {
    pub agent: StepAgent,
    /// Its id and role, what its system prompt and its skills say of themselves, and the ids of
    /// its tools.
    pub text: String,
    /// The graph of the connector pack that brings it. Who may not read that graph is not offered
    /// the agent.
    pub pack_graph: Option<String>,
}

impl OfferedAgent {
    /// Whether a reader that `may_read` the graphs of packs is offered this agent.
    pub fn shown_to(&self, may_read: impl Fn(&str) -> bool) -> bool {
        self.pack_graph.as_deref().is_none_or(may_read)
    }
}

/// A published agent or template that a step can name.
pub(super) struct Named {
    pub(super) agent: StepAgent,
    /// Why it takes no step, if so.
    pub(super) stop: Option<String>,
    /// The graph of the pack that brings it.
    pub(super) pack_graph: Option<String>,
    role: String,
    /// The system prompt, then the skills.
    parts: Vec<ComponentDependency>,
    tools: Vec<ComponentDependency>,
}

/// What was read for one tenant, and what it was read from.
struct Kept {
    /// The commits of the store before the read.
    commits: u64,
    /// The heads the answer is made of.
    heads: [u8; 32],
    agents: Arc<Vec<OfferedAgent>>,
}

#[derive(Default)]
struct KeptOffers(Mutex<BTreeMap<String, Kept>>);

/// Why no step can start `template`, if so. A step brings no bindings.
fn stop_of_template(
    work: &NewWork<'_>,
    template: &AgentTemplateEntry,
) -> Result<Option<String>, String> {
    if let Err(blocked) = template.refuse_blocked() {
        return Ok(Some(blocked));
    }
    if let Some(open) = template.params.iter().find(|param| param.required) {
        return Ok(Some(format!(
            "agent template '{}' starts only with a value for its parameter '{}', and a step \
             gives none",
            template.template_id, open.name
        )));
    }
    let stop = work.stop_of_template(template, &BTreeMap::new())?;
    Ok(stop.map(|stop| stop.refusal()))
}

impl NewWork<'_> {
    fn library_agent(&self, id: &str) -> Result<Option<Named>, String> {
        let Some(entry) = self
            .agent(id, |_| true)?
            .filter(|entry| entry.lifecycle == AgentLibraryLifecycle::Published)
        else {
            return Ok(None);
        };
        let stop = self.stop_of(&entry)?.map(|stop| stop.refusal());
        Ok(Some(Named {
            stop,
            pack_graph: None,
            agent: StepAgent {
                agent_id: entry.agent_id,
                version: entry.version,
                definition_digest: entry.definition_digest,
            },
            role: entry.role,
            parts: std::iter::once(entry.system_prompt)
                .chain(entry.skills)
                .collect(),
            tools: entry.tools,
        }))
    }

    /// The published template of that id. That of a pack is there while the pack is.
    fn template(&self, id: &str) -> Result<Option<Named>, String> {
        let Some(entry) = self
            .revision::<TemplateLayer>(template_tables(), id, |_| true)?
            .filter(|entry| entry.lifecycle == AgentLibraryLifecycle::Published)
        else {
            return Ok(None);
        };
        let mut pack_graph = None;
        if let TemplateOrigin::PackPrompt { connector, .. } = &entry.origin {
            if !self.pack_shown(connector)? {
                return Ok(None);
            }
            let connector =
                ResourceId::new(connector.as_str()).map_err(|error| error.to_string())?;
            pack_graph = Some(pack_projection_graph_name(self.tenant_id(), &connector)?);
        }
        let stop = stop_of_template(self, &entry)?;
        Ok(Some(Named {
            stop,
            pack_graph,
            agent: StepAgent {
                agent_id: entry.template_id,
                version: entry.version,
                definition_digest: entry.definition_digest,
            },
            role: entry.base.role,
            parts: std::iter::once(entry.base.system_prompt)
                .chain(entry.base.skills)
                .collect(),
            tools: entry.base.tools,
        }))
    }

    /// Everything published under `id`: the agent of the library and the template.
    pub(super) fn named(&self, id: &str) -> Result<Vec<Named>, String> {
        let found = [self.library_agent(id)?, self.template(id)?];
        Ok(found.into_iter().flatten().collect())
    }

    /// Visit the head of every library agent, template, component and pack of the tenant: all
    /// that decides which agents are offered and what they say of themselves.
    fn heads_digest(&self) -> Result<[u8; 32], String> {
        let mut digest = Sha256::new();
        for heads in [
            medulla_storage::AGENT_LIBRARY_HEADS,
            template_tables().heads,
            component_tables().heads,
        ] {
            let heads = self.rows().open_owner_table(heads)?;
            scan_tenant_heads(&heads, self.tenant_id(), "", |id, revision| {
                digest.update((id.len() as u64).to_le_bytes());
                digest.update(id.as_bytes());
                digest.update(revision.to_le_bytes());
                Ok(ControlFlow::Continue(()))
            })?;
            digest.update(u64::MAX.to_le_bytes());
        }
        for (connector, shown) in self.packs()? {
            digest.update((connector.len() as u64).to_le_bytes());
            digest.update(connector.as_bytes());
            digest.update([u8::from(shown)]);
        }
        Ok(digest.finalize().into())
    }

    /// Every id that the library or the templates have, each once.
    fn names(&self) -> Result<BTreeSet<String>, String> {
        let mut names = BTreeSet::new();
        for heads in [
            medulla_storage::AGENT_LIBRARY_HEADS,
            template_tables().heads,
        ] {
            let heads = self.rows().open_owner_table(heads)?;
            scan_tenant_heads(&heads, self.tenant_id(), "", |id, _| {
                names.insert(id.to_string());
                Ok(ControlFlow::Continue(()))
            })?;
        }
        Ok(names)
    }

    fn offered(&self) -> Result<Vec<OfferedAgent>, String> {
        let mut summaries: BTreeMap<String, String> = BTreeMap::new();
        let mut offered = Vec::new();
        for id in self.names()? {
            for named in self.named(&id)? {
                if named.stop.is_some() {
                    continue;
                }
                let mut words = vec![id.clone(), named.role];
                for part in named.parts {
                    let id = part.component_id;
                    if !summaries.contains_key(&id) {
                        let head =
                            self.revision::<ComponentLayer>(component_tables(), &id, |_| true)?;
                        let summary = head.map(|head| head.summary).unwrap_or_default();
                        summaries.insert(id.clone(), summary);
                    }
                    let summary = summaries[&id].clone();
                    words.extend([id, summary]);
                }
                words.extend(named.tools.into_iter().map(|tool| tool.component_id));
                offered.push(OfferedAgent {
                    agent: named.agent,
                    text: words.join(" "),
                    pack_graph: named.pack_graph,
                });
            }
        }
        Ok(offered)
    }
}

impl AgentLibraryStore {
    /// Every published agent and template of the tenant that takes a step, by id. A name that both
    /// have is there twice, and [`Self::check_step_agents`] refuses it.
    ///
    /// What a connector pack brings is there for everybody: a reader is offered those that
    /// [`OfferedAgent::shown_to`] says.
    ///
    /// The same answer is handed out until a head it is made of changes: a question reads one
    /// counter, and after another commit the heads.
    pub fn offered_agents(&self, tenant_id: &str) -> Result<Arc<Vec<OfferedAgent>>, String> {
        let slot = self.derived_slot::<KeptOffers>(SLOT);
        let commits = self.commits();
        if let Some(kept) = slot.0.lock().get(tenant_id) {
            if kept.commits == commits {
                return Ok(Arc::clone(&kept.agents));
            }
        }
        let work = NewWork::new(self, tenant_id, false)?;
        let heads = work.heads_digest()?;
        if let Some(kept) = slot.0.lock().get_mut(tenant_id) {
            if kept.heads == heads {
                kept.commits = commits;
                return Ok(Arc::clone(&kept.agents));
            }
        }
        let agents = Arc::new(work.offered()?);
        let kept = Kept {
            commits,
            heads,
            agents: Arc::clone(&agents),
        };
        slot.0.lock().insert(tenant_id.to_string(), kept);
        Ok(agents)
    }
}

#[cfg(test)]
#[path = "offered/tests.rs"]
mod tests;
