//! Which agents take no new work any more (MEDULLA-TYPED-PACKS-R106.14).
//!
//! A withdrawn prompt is gone from the pack of its connector, and agents that pin it keep
//! running. A retired one was taken away for good: no new work starts under it, and whoever
//! retires it hears which agents that stops. An agent made of the template of a pack takes no new
//! work either once a newer pack gives that template more limits than the agent has.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use medulla_agent_graph_types::agent_graph::{AgentGraphNodeKind, AgentGraphShape};
use medulla_agent_types::agent_component::ComponentDependency;
use medulla_agent_types::agent_component::{AGENT_LIMITS_TIGHTENED, AGENT_PROMPT_RETIRED};
use medulla_agent_types::agent_library::conduct::AgentConduct;
use medulla_agent_types::agent_library::{
    AgentLibraryCurrentEntry, AgentLibraryLifecycle, AgentStop,
};
use medulla_agent_types::agent_template::AgentTemplateEntry;
use medulla_catalog_types::connector_pack::PACK_COMPONENT_ID_PREFIX;
use medulla_types_contract::plan_step::{
    StepAgent, AGENT_AMBIGUOUS, AGENT_DIGEST_CHANGED, AGENT_TAKES_NO_NEW_WORK, AGENT_UNKNOWN,
};

use super::super::agent_component::{component_tables, ComponentLayer};
use super::super::agent_graph::{graph_tables, GraphLayer};
use super::super::agent_revision::{
    decode_revision, require_physical_key, RevisionLayer, RevisionTables,
};
use super::super::agent_template::{template_tables, TemplateLayer};
use super::super::connector_pack_rows::visibility::PackVisibility;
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

/// The rows that decide whether an agent takes new work, from one state of the library. The head
/// of a prompt or of a template is read once, however many agents have it.
pub(super) struct NewWork<'a> {
    read: ScopedRead<'a, medulla_storage::AgentLibraryOwner>,
    tenant_id: &'a str,
    /// Whether a reason says what the template asks for today.
    names_limits: bool,
    retired_prompts: RefCell<BTreeMap<String, bool>>,
    templates: RefCell<BTreeMap<String, Option<Arc<AgentTemplateEntry>>>>,
    packs: RefCell<PackVisibility>,
}

/// A stop as the refusal of a delegation.
fn refused(stop: Option<AgentStop>) -> Result<(), String> {
    stop.map_or(Ok(()), |stop| Err(stop.refusal()))
}

/// What of a graph was looked at: agents, graphs, and templates with what the node binds.
type Looked = BTreeSet<(
    &'static str,
    String,
    String,
    BTreeMap<String, ComponentDependency>,
)>;

impl<'a> NewWork<'a> {
    pub(super) fn new(
        store: &'a AgentLibraryStore,
        tenant_id: &'a str,
        names_limits: bool,
    ) -> Result<Self, String> {
        Ok(Self {
            read: store.read()?,
            tenant_id,
            names_limits,
            retired_prompts: RefCell::default(),
            templates: RefCell::default(),
            packs: RefCell::default(),
        })
    }

    pub(super) fn rows(&self) -> &ScopedRead<'a, medulla_storage::AgentLibraryOwner> {
        &self.read
    }

    pub(super) fn tenant_id(&self) -> &str {
        self.tenant_id
    }

    /// Whether the members of the pack of `connector` are shown.
    pub(super) fn pack_shown(&self, connector: &str) -> Result<bool, String> {
        let packs = self
            .read
            .open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let member = format!("{PACK_COMPONENT_ID_PREFIX}{connector}/");
        self.packs.borrow_mut().visible(&member, |connector| {
            let head = packs.get((self.tenant_id, connector));
            let head = head.map_err(|error| error.to_string())?;
            Ok(head.map(|row| row.value().to_vec()))
        })
    }

    /// The connectors of the tenant that have a pack, each with whether its members are shown.
    pub(super) fn packs(&self) -> Result<Vec<(String, bool)>, String> {
        let fault = |error: redb::StorageError| error.to_string();
        let packs = self
            .read
            .open_owner_table(medulla_storage::CONNECTOR_PACK_HEADS)?;
        let mut found = Vec::new();
        for row in packs.range((self.tenant_id, "")..).map_err(fault)? {
            let (key, _) = row.map_err(fault)?;
            let (tenant, connector) = key.value();
            if tenant != self.tenant_id {
                break;
            }
            found.push((connector.to_string(), self.pack_shown(connector)?));
        }
        Ok(found)
    }

    /// The revision of one record that `wanted` accepts, its head first. The rows after it are
    /// not read.
    pub(super) fn revision<L: RevisionLayer>(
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

    pub(super) fn agent(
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

    /// The stop of an agent whose system prompt is `prompt`, when the head of that is retired.
    fn retired(
        &self,
        agent_id: &str,
        prompt: &ComponentDependency,
    ) -> Result<Option<AgentStop>, String> {
        let id = &prompt.component_id;
        let known = self.retired_prompts.borrow().get(id).copied();
        let retired = match known {
            Some(retired) => retired,
            None => {
                let head = self.revision::<ComponentLayer>(component_tables(), id, |_| true)?;
                let retired =
                    head.is_some_and(|head| head.lifecycle == AgentLibraryLifecycle::Retired);
                let mut known = self.retired_prompts.borrow_mut();
                known.insert(id.clone(), retired);
                retired
            }
        };
        Ok(retired.then(|| AgentStop {
            code: AGENT_PROMPT_RETIRED.to_string(),
            reason: format!(
                "the system prompt '{id}' of agent '{agent_id}' was retired, so the agent takes \
                 no new work"
            ),
        }))
    }

    /// The stop of an agent of a template that belongs to a pack and says more limits today.
    fn looser(
        &self,
        agent_id: &str,
        template_id: &str,
        base: (
            &[ComponentDependency],
            &[ComponentDependency],
            &AgentConduct,
        ),
    ) -> Result<Option<AgentStop>, String> {
        let known = self.templates.borrow().get(template_id).cloned();
        let head = match known {
            Some(head) => head,
            None => {
                let head =
                    self.revision::<TemplateLayer>(template_tables(), template_id, |_| true)?;
                let head = head.map(Arc::new);
                let mut known = self.templates.borrow_mut();
                known.insert(template_id.to_string(), head.clone());
                head
            }
        };
        let (tools, skills, conduct) = base;
        let looser = head.and_then(|head| head.looser_than_head(tools, skills, conduct));
        Ok(looser.map(|looser| {
            let said = if self.names_limits {
                format!(" ({looser})")
            } else {
                String::new()
            };
            AgentStop {
                code: AGENT_LIMITS_TIGHTENED.to_string(),
                reason: format!(
                    "agent '{agent_id}' was made of template '{template_id}' before a new pack \
                     tightened it, so it takes no new work{said}; make it of its template again"
                ),
            }
        }))
    }

    /// Why `agent` takes no new work, if so.
    pub(super) fn stop_of(&self, agent: &AgentLibraryEntry) -> Result<Option<AgentStop>, String> {
        let retired = self.retired(&agent.agent_id, &agent.system_prompt)?;
        let (None, Some(of)) = (&retired, &agent.instantiated_from) else {
            return Ok(retired);
        };
        let base = (&agent.tools[..], &agent.skills[..], &agent.runtime.conduct);
        self.looser(&agent.agent_id, &of.template_id, base)
    }

    pub(super) fn stop_of_template(
        &self,
        template: &AgentTemplateEntry,
        bindings: &BTreeMap<String, ComponentDependency>,
    ) -> Result<Option<AgentStop>, String> {
        let (id, own) = (&template.template_id, &template.base.system_prompt);
        let bound = template
            .params
            .iter()
            .find(|param| param.replaces == own.component_id && param.kind == own.kind)
            .and_then(|param| bindings.get(&param.name));
        let retired = self.retired(id, bound.unwrap_or(own))?;
        if retired.is_some() {
            return Ok(retired);
        }
        let base = &template.base;
        let base = (&base.tools[..], &base.skills[..], &base.runtime.conduct);
        self.looser(id, id, base)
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
                        if let Some(agent) = agent {
                            refused(self.stop_of(&agent)?)?;
                        }
                    }
                    "template" => {
                        let of = |entry: &AgentTemplateEntry| &entry.definition_digest == digest;
                        let found = self.revision::<TemplateLayer>(template_tables(), id, of)?;
                        if let Some(found) = found {
                            refused(self.stop_of_template(&found, &bindings)?)?;
                        }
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
    /// pack it was made of has become tighter since. The refusal says what the template asks for
    /// today when `names_limits`.
    pub fn refuse_new_work(
        &self,
        agent: &AgentLibraryEntry,
        names_limits: bool,
    ) -> Result<(), String> {
        let tenant_id = agent.tenant_id.as_str();
        refused(NewWork::new(self, tenant_id, names_limits)?.stop_of(agent)?)
    }

    /// [`Self::refuse_new_work`] for every agent a graph runs, also in the graphs inside it. Each
    /// is looked at once.
    pub fn refuse_new_work_in_graph(
        &self,
        tenant_id: &str,
        shape: &AgentGraphShape,
        names_limits: bool,
    ) -> Result<(), String> {
        NewWork::new(self, tenant_id, names_limits)?.refuse_graph(shape)
    }

    /// The head of one agent, with the reason why it takes no new work, if so. The reason says
    /// what the template asks for today when `names_limits`.
    pub fn current_with_stop(
        &self,
        tenant_id: &str,
        agent_id: &str,
        names_limits: bool,
    ) -> Result<Option<AgentLibraryCurrentEntry>, String> {
        let work = NewWork::new(self, tenant_id, names_limits)?;
        let Some(entry) = work.agent(agent_id, |_| true)? else {
            return Ok(None);
        };
        let takes_no_new_work = if entry.is_retired() {
            None
        } else {
            work.stop_of(&entry)?
        };
        Ok(Some(AgentLibraryCurrentEntry {
            entry,
            takes_no_new_work,
        }))
    }

    /// Refuse a step whose agent is not published any more, has another version or definition than
    /// the step names, or takes no new work (MEDULLA-DECISION-ENGINE-R134.111.26). A template is
    /// an agent under its own id, and an id that both take steps under names none of them
    /// (R134.111.33). The refusal names the version the tenant has now, which every reader of it
    /// may see. The agent of a connector pack is not there for who may not read the graph of the
    /// pack, which `may_read` answers.
    pub fn check_step_agents(
        &self,
        tenant_id: &str,
        agents: &BTreeSet<StepAgent>,
        may_read: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        if agents.is_empty() {
            return Ok(());
        }
        let work = NewWork::new(self, tenant_id, false)?;
        for asked in agents {
            let id = &asked.agent_id;
            let mut named = work.named(id)?;
            named.retain(|named| named.pack_graph.as_deref().is_none_or(may_read));
            if named.iter().filter(|named| named.stop.is_none()).count() > 1 {
                return Err(format!(
                    "{AGENT_AMBIGUOUS}: '{id}' is a published agent and a published template"
                ));
            }
            let held = named
                .iter()
                .find(|named| named.agent == *asked)
                .or_else(|| named.iter().find(|named| named.stop.is_none()))
                .or(named.first())
                .ok_or_else(|| format!("{AGENT_UNKNOWN}: no agent '{id}' is published"))?;
            if held.agent != *asked {
                return Err(format!(
                    "{AGENT_DIGEST_CHANGED}: agent '{id}' has version {} with definition {}, and \
                     the step names version {} with {}",
                    held.agent.version,
                    held.agent.definition_digest,
                    asked.version,
                    asked.definition_digest
                ));
            }
            if let Some(stop) = &held.stop {
                return Err(format!("{AGENT_TAKES_NO_NEW_WORK}: {stop}"));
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
        let work = NewWork::new(&store, "tenant-a", true).unwrap();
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
