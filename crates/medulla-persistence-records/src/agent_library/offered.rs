//! The agents of a tenant that take new work, each with the words it is found by
//! (MEDULLA-DECISION-ENGINE-R134.111.30).

use std::collections::BTreeMap;

use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_types_contract::plan_step::StepAgent;

use super::super::agent_component::{component_tables, ComponentLayer};
use super::framing::NewWork;
use super::*;

/// An agent that can take a step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OfferedAgent {
    pub agent: StepAgent,
    /// Its id and role, what its system prompt and its skills say of themselves, and the ids of
    /// its tools.
    pub text: String,
}

impl AgentLibraryStore {
    /// Every published agent of the tenant that takes new work, by agent id.
    pub fn offered_agents(&self, tenant_id: &str) -> Result<Vec<OfferedAgent>, String> {
        let fault = |error: redb::StorageError| error.to_string();
        let work = NewWork::new(self, tenant_id, false)?;
        let heads = work
            .rows()
            .open_owner_table(medulla_storage::AGENT_LIBRARY_HEADS)?;
        let mut summaries: BTreeMap<String, String> = BTreeMap::new();
        let mut offered = Vec::new();
        for row in heads.range((tenant_id, "")..).map_err(fault)? {
            let (key, _) = row.map_err(fault)?;
            let (row_tenant, agent_id) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            let Some(entry) = work.agent(agent_id, |_| true)? else {
                continue;
            };
            if entry.lifecycle != AgentLibraryLifecycle::Published
                || work.stop_of(&entry)?.is_some()
            {
                continue;
            }
            let mut words = vec![entry.agent_id.clone(), entry.role.clone()];
            for part in std::iter::once(&entry.system_prompt).chain(&entry.skills) {
                let id = &part.component_id;
                if !summaries.contains_key(id) {
                    let head = work.revision::<ComponentLayer>(component_tables(), id, |_| true)?;
                    let summary = head.map(|head| head.summary).unwrap_or_default();
                    summaries.insert(id.clone(), summary);
                }
                words.extend([id.clone(), summaries[id].clone()]);
            }
            words.extend(entry.tools.iter().map(|tool| tool.component_id.clone()));
            offered.push(OfferedAgent {
                agent: StepAgent {
                    agent_id: entry.agent_id,
                    version: entry.version,
                    definition_digest: entry.definition_digest,
                },
                text: words.join(" "),
            });
        }
        Ok(offered)
    }
}
