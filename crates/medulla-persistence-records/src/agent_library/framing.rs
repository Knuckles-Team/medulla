//! Which agents take no new work any more (MEDULLA-TYPED-PACKS-R106.14).
//!
//! A withdrawn prompt is gone from the pack of its connector, and agents that pin it keep
//! running. A retired one was taken away for good: no new work starts under it, and whoever
//! retires it hears which agents that stops. An agent made of the template of a pack takes no new
//! work either once a newer pack gives that template more limits than the agent has.

use std::collections::{BTreeMap, BTreeSet};

use medulla_agent_graph_types::agent_graph::{AgentGraphNodeKind, AgentGraphShape};
use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_component::{AGENT_LIMITS_TIGHTENED, AGENT_PROMPT_RETIRED};
use medulla_agent_types::agent_library::conduct::AgentConduct;
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::agent_template::AgentTemplateEntry;

use super::super::agent_component::{component_tables, ComponentLayer};
use super::super::agent_graph::{graph_tables, GraphLayer};
use super::super::agent_revision::{
    decode_revision, require_physical_key, RevisionLayer, RevisionTables,
};
use super::super::agent_template::{template_tables, TemplateLayer};
use super::*;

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

/// The rows a delegation reads to decide whether its target takes new work.
struct NewWork<'a> {
    read: ScopedRead<'a, medulla_storage::AgentLibraryOwner>,
    tenant_id: &'a str,
}

/// What of a graph was looked at: agents, graphs, and templates with what the node binds.
type Looked = BTreeSet<(
    &'static str,
    String,
    String,
    BTreeMap<String, ComponentDependency>,
)>;

impl NewWork<'_> {
    /// The revision of one record that `wanted` accepts, its head first. The rows after it are
    /// not read.
    fn revision<L: RevisionLayer>(
        &self,
        tables: RevisionTables,
        id: &str,
        wanted: impl Fn(&L::Entry) -> bool,
    ) -> Result<Option<L::Entry>, String> {
        self.revision_with(tables, id, wanted, |bytes, revision| {
            let entry = decode_revision::<L>(bytes)?;
            require_physical_key::<L>(&entry, self.tenant_id, id, revision)?;
            Ok(entry)
        })
    }

    fn agent(
        &self,
        id: &str,
        wanted: impl Fn(&AgentLibraryEntry) -> bool,
    ) -> Result<Option<AgentLibraryEntry>, String> {
        let tables = RevisionTables {
            heads: medulla_storage::AGENT_LIBRARY_HEADS,
            revisions: medulla_storage::AGENT_LIBRARY_REVISIONS,
        };
        self.revision_with(tables, id, wanted, |bytes, revision| {
            let entry = decode_entry(bytes)?;
            validate_entry_key(&entry, self.tenant_id, id, revision)?;
            Ok(entry)
        })
    }

    fn revision_with<T>(
        &self,
        tables: RevisionTables,
        id: &str,
        wanted: impl Fn(&T) -> bool,
        decode: impl Fn(&[u8], u64) -> Result<T, String>,
    ) -> Result<Option<T>, String> {
        let fault = |error: redb::StorageError| error.to_string();
        let heads = self.read.open_owner_table(tables.heads)?;
        let head = heads.get((self.tenant_id, id)).map_err(fault)?;
        let Some(head) = head.map(|row| row.value()) else {
            return Ok(None);
        };
        let revisions = self.read.open_owner_table(tables.revisions)?;
        let row = revisions.get((self.tenant_id, id, head)).map_err(fault)?;
        let row = row.ok_or_else(|| format!("the head of '{id}' points to a missing revision"))?;
        let entry = decode(row.value(), head)?;
        if wanted(&entry) {
            return Ok(Some(entry));
        }
        let earlier = (self.tenant_id, id, 0)..(self.tenant_id, id, head);
        for row in revisions.range(earlier).map_err(fault)? {
            let (key, value) = row.map_err(fault)?;
            let entry = decode(value.value(), key.value().2)?;
            if wanted(&entry) {
                return Ok(Some(entry));
            }
        }
        Ok(None)
    }

    /// Refuse when the head of the system prompt is retired.
    fn refuse_retired(&self, agent_id: &str, prompt: &ComponentDependency) -> Result<(), String> {
        let id = &prompt.component_id;
        let head = self.revision::<ComponentLayer>(component_tables(), id, |_| true)?;
        if head.is_some_and(|head| head.lifecycle == AgentLibraryLifecycle::Retired) {
            return Err(format!(
                "{AGENT_PROMPT_RETIRED}: the system prompt '{id}' of agent '{agent_id}' was \
                 retired, so the agent takes no new work"
            ));
        }
        Ok(())
    }

    /// Refuse when the template the agent is of belongs to a pack and says more limits today.
    fn refuse_looser(
        &self,
        agent_id: &str,
        template_id: &str,
        tools: &[ComponentDependency],
        conduct: &AgentConduct,
    ) -> Result<(), String> {
        let head = self.revision::<TemplateLayer>(template_tables(), template_id, |_| true)?;
        let Some(looser) = head.and_then(|head| head.looser_than_head(tools, conduct)) else {
            return Ok(());
        };
        Err(format!(
            "{AGENT_LIMITS_TIGHTENED}: agent '{agent_id}' was made of template '{template_id}' \
             before a new pack tightened it, so it takes no new work ({looser}); make it of its \
             template again"
        ))
    }

    fn refuse_agent(&self, agent: &AgentLibraryEntry) -> Result<(), String> {
        self.refuse_retired(&agent.agent_id, &agent.system_prompt)?;
        let Some(of) = &agent.instantiated_from else {
            return Ok(());
        };
        let (tools, conduct) = (&agent.tools, &agent.runtime.conduct);
        self.refuse_looser(&agent.agent_id, &of.template_id, tools, conduct)
    }

    fn refuse_template(
        &self,
        template: &AgentTemplateEntry,
        bindings: &BTreeMap<String, ComponentDependency>,
    ) -> Result<(), String> {
        let (id, own) = (&template.template_id, &template.base.system_prompt);
        let bound = template
            .params
            .iter()
            .find(|param| param.replaces == own.component_id && param.kind == own.kind)
            .and_then(|param| bindings.get(&param.name));
        self.refuse_retired(id, bound.unwrap_or(own))?;
        let base = &template.base;
        self.refuse_looser(id, id, &base.tools, &base.runtime.conduct)
    }

    fn refuse_graph(&self, shape: &AgentGraphShape) -> Result<(), String> {
        let mut looked = Looked::new();
        let mut open = vec![shape.clone()];
        let mut graphs = 0;
        while let Some(shape) = open.pop() {
            for node in &shape.nodes {
                let (kind, id, digest, bindings) = match &node.kind {
                    AgentGraphNodeKind::Agent {
                        agent_id,
                        definition_digest,
                    } => ("agent", agent_id, definition_digest, BTreeMap::new()),
                    AgentGraphNodeKind::Template {
                        template_id,
                        definition_digest,
                        bindings,
                    } => ("template", template_id, definition_digest, bindings.clone()),
                    AgentGraphNodeKind::Graph {
                        graph_id,
                        shape_digest,
                    } => ("graph", graph_id, shape_digest, BTreeMap::new()),
                    _ => continue,
                };
                if !looked.insert((kind, id.clone(), digest.clone(), bindings.clone())) {
                    continue;
                }
                match kind {
                    "agent" => {
                        let agent = self.agent(id, |entry| &entry.definition_digest == digest)?;
                        agent.map_or(Ok(()), |agent| self.refuse_agent(&agent))?;
                    }
                    "template" => {
                        let of = |entry: &AgentTemplateEntry| &entry.definition_digest == digest;
                        let found = self.revision::<TemplateLayer>(template_tables(), id, of)?;
                        found.map_or(Ok(()), |found| self.refuse_template(&found, &bindings))?;
                    }
                    _ => {
                        graphs += 1;
                        if graphs > MAX_CHILD_GRAPHS {
                            return Err(format!(
                                "agent graph runs more than {MAX_CHILD_GRAPHS} other graphs"
                            ));
                        }
                        let child = self.revision::<GraphLayer>(graph_tables(), id, |entry| {
                            &entry.shape_digest == digest
                        })?;
                        open.extend(child.map(|child| child.shape));
                    }
                }
            }
        }
        Ok(())
    }
}

impl AgentLibraryStore {
    /// Refuse new work for `agent` when its system prompt was retired, or when the template of a
    /// pack it was made of has become tighter since.
    pub fn refuse_new_work(&self, agent: &AgentLibraryEntry) -> Result<(), String> {
        let tenant_id = agent.tenant_id.as_str();
        let read = self.read()?;
        NewWork { read, tenant_id }.refuse_agent(agent)
    }

    /// [`Self::refuse_new_work`] for every agent a graph runs, also in the graphs inside it. Each
    /// is looked at once.
    pub fn refuse_new_work_in_graph(
        &self,
        tenant_id: &str,
        shape: &AgentGraphShape,
    ) -> Result<(), String> {
        let read = self.read()?;
        NewWork { read, tenant_id }.refuse_graph(shape)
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::agent_fixtures::{mutation_context, open_agent_store};
    use medulla_agent_types::agent_component::{AgentComponentKind, AgentComponentRetireRequest};

    /// The head is looked at first, and nothing after the revision that is wanted.
    // spec: MEDULLA-TYPED-PACKS-R106.14
    #[test]
    fn a_revision_is_found_without_reading_the_ones_after_it() {
        let (_dir, store) = open_agent_store();
        let kind = AgentComponentKind::Tool;
        crate::agent_component::seed_component_for_test(&store, "tenant-a", "tool:one", kind, 1);
        let purpose = "agent-component:retire";
        let context = mutation_context(&store, "tenant-a", "retire", 9, 1, purpose);
        let component_id = "tool:one".to_string();
        let request = AgentComponentRetireRequest {
            context,
            component_id,
        };
        store.retire_component(request).unwrap();
        let read = store.read().unwrap();
        let work = NewWork {
            read,
            tenant_id: "tenant-a",
        };
        for (wanted, looks) in [(2, 1), (1, 2), (7, 2)] {
            let looked = std::cell::Cell::new(0);
            let found = work.revision::<ComponentLayer>(component_tables(), "tool:one", |entry| {
                looked.set(looked.get() + 1);
                entry.entry_revision == wanted
            });
            assert_eq!(found.unwrap().is_some(), wanted < 7);
            assert_eq!(looked.get(), looks, "revision {wanted}");
        }
    }
}
