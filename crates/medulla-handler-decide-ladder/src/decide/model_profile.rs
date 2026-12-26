//! The model profiles of a tenant as a decision reads them
//! (MEDULLA-DECISION-ENGINE-R815.1).

use medulla_agent_types::agent_component::{AgentComponentEntry, AgentComponentFacts};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_method_contract::reasoning::ReasoningControls;

use super::family::support::invalid;
use super::stat_executor::ExecutionContext;

/// The published model profile `id` of the tenant, if it is one.
pub fn model_profile(
    ctx: &ExecutionContext,
    id: &str,
) -> Result<Option<AgentComponentEntry>, String> {
    Ok(ctx
        .store
        .current_component(ctx.tenant_id, id)
        .map_err(invalid)?
        .filter(|entry| {
            entry.lifecycle == AgentLibraryLifecycle::Published
                && matches!(entry.facts, AgentComponentFacts::ModelProfile { .. })
        }))
}

/// The reasoning controls the profile states; `None` when they are not known.
pub fn controls_of(entry: &AgentComponentEntry) -> Option<&ReasoningControls> {
    match &entry.facts {
        AgentComponentFacts::ModelProfile {
            reasoning_controls, ..
        } => reasoning_controls.as_deref(),
        _ => None,
    }
}
