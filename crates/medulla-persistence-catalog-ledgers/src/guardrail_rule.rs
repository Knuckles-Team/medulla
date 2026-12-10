//! The tenant's published `GuardrailRule` set (MEDULLA-DECISION-ENGINE-R127.2.1).
//!
//! A guardrail rule is an Agent Library component of kind
//! [`AgentComponentKind::GuardrailRule`], published through the ordinary
//! component publish path: the component id is the rule id and the governed
//! task class and source generation travel as attributes, which the draft
//! validator refuses at publish when missing or malformed. This module is the
//! read half: one snapshot of the tenant's current, published rule heads,
//! decoded back into [`GuardrailRule`]s for guardrail entailment
//! (MEDULLA-DECISION-ENGINE-R127) to reason over. It adds no served query.

use medulla_agent_types::agent_component::AgentComponentKind;
use medulla_agent_types::agent_guardrail::{is_revision_retired, GuardrailRule, RuleInvariant};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;

use medulla_persistence_records::agent_component::ComponentLayer;
use medulla_persistence_records::agent_library::AgentLibraryStore;
use medulla_persistence_records::agent_revision::decode_revision;

/// Head rows one rule-set read may examine. A tenant larger than this is
/// refused by name rather than answered over a silently partial rule set.
const MAX_GUARDRAIL_SCAN: usize = 4_096;

/// The published guardrail rules and rule invariants of a tenant, over the Agent Library store.
pub trait GuardrailRuleExt {
    /// Every current, published `GuardrailRule` of `tenant_id`, sorted by
    /// rule id, read from one snapshot. Retired and withdrawn rules, and a revision
    /// marked retired, are not in force and are left out.
    fn published_guardrail_rules(&self, tenant_id: &str) -> Result<Vec<GuardrailRule>, String>;

    /// Every current, published `RuleInvariant` of `tenant_id`, in component
    /// (invariant IRI) order, read from one snapshot
    /// (MEDULLA-DECISION-ENGINE-R129.1). Another tenant's invariants are never
    /// read.
    fn published_rule_invariants(&self, tenant_id: &str) -> Result<Vec<RuleInvariant>, String>;
}

impl GuardrailRuleExt for AgentLibraryStore {
    fn published_guardrail_rules(&self, tenant_id: &str) -> Result<Vec<GuardrailRule>, String> {
        published_of_kind(
            self,
            tenant_id,
            AgentComponentKind::GuardrailRule,
            |entry| GuardrailRule::from_attributes(&entry.component_id, &entry.attributes),
        )
    }

    fn published_rule_invariants(&self, tenant_id: &str) -> Result<Vec<RuleInvariant>, String> {
        published_of_kind(
            self,
            tenant_id,
            AgentComponentKind::RuleInvariant,
            |entry| RuleInvariant::from_attributes(&entry.component_id, &entry.attributes),
        )
    }
}

fn published_of_kind<T>(
    store: &AgentLibraryStore,
    tenant_id: &str,
    kind: AgentComponentKind,
    decode: impl Fn(&medulla_agent_types::agent_component::AgentComponentEntry) -> Result<T, String>,
) -> Result<Vec<T>, String> {
    let read = store.read()?;
    let heads = read.open_owner_table(medulla_storage::AGENT_COMPONENT_HEADS)?;
    let revisions = read.open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
    let range = heads
        .range((tenant_id, "")..)
        .map_err(|error| error.to_string())?;
    let mut found = Vec::new();
    for (scanned, row) in range.enumerate() {
        let (key, head) = row.map_err(|error| error.to_string())?;
        let (row_tenant, component_id) = key.value();
        if row_tenant != tenant_id {
            break;
        }
        if scanned >= MAX_GUARDRAIL_SCAN {
            return Err(format!(
                "GUARDRAIL_SCOPE_TOO_LARGE: the tenant holds more than \
                 {MAX_GUARDRAIL_SCAN} components"
            ));
        }
        let stored = revisions
            .get((tenant_id, component_id, head.value()))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "agent component head points to a missing revision".to_string())?;
        let entry = decode_revision::<ComponentLayer>(stored.value())?;
        if entry.kind != kind
            || entry.lifecycle != AgentLibraryLifecycle::Published
            || is_revision_retired(&entry.attributes)
        {
            continue;
        }
        found.push(decode(&entry)?);
    }
    Ok(found)
}

#[cfg(test)]
pub mod tests;
