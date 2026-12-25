//! Agent template publish and retire.
//!
//! The template parent owns reads and instantiation, and the shared
//! [`super::super::agent_revision`] protocol owns replay admission, owner rows,
//! the typed receipt and the native commit. What is template-specific is the
//! entry a publish admits: its base agent's references resolved inside the
//! admitting write.

use super::super::agent_component::pins::{self, SeenPins};
use super::super::agent_library::validate_context;
use super::super::agent_revision::{
    require_context_tenant, retire_revision, revision_scope, write_revision, RevisionWrite,
};
use super::*;

/// How a refused pin of a template is named.
const BASE: &str = "agent template base";

fn prepare_template_entry(
    store: &AgentLibraryStore,
    txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    request: &AgentTemplatePublishRequest,
    next_revision: u64,
    replay_context: &AgentLibraryMutationContext,
    seen: &SeenPins,
) -> Result<AgentTemplateEntry, String> {
    let (tenant, base) = (&request.context.tenant_id, &request.template.base);
    refuse_a_pack_template(txn, tenant, &request.template.template_id)?;
    pins::require_framing_prompt(txn, tenant, BASE, &base.system_prompt)?;
    store.resolve_component_pins_in_write(txn, tenant, BASE, &base.dependencies(), seen)?;
    AgentTemplateEntry::create(
        request.template.clone(),
        next_revision,
        AgentLibraryLifecycle::Published,
        replay_context.created_at_ms,
        replay_context.created_at_ms,
    )
}

/// Refuse a request for a template that an import of a connector pack holds.
fn refuse_a_pack_template(
    txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    tenant_id: &str,
    template_id: &str,
) -> Result<(), String> {
    let heads = txn.open_read_table(medulla_storage::AGENT_TEMPLATE_HEADS)?;
    let Some(head) = heads.get((tenant_id, template_id))?.map(|row| row.value()) else {
        return Ok(());
    };
    let revisions = txn.open_read_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?;
    let row = revisions
        .get((tenant_id, template_id, head))?
        .ok_or_else(|| "agent template head points to a missing revision".to_string())?;
    let entry = decode_template(row.value())?;
    medulla_agent_types::agent_template::refuse_pack_owned(template_id, &entry.origin)
}

/// Refuse an agent that names a template and is not what the template gives, in the write that
/// publishes it. That the template exists and is published is asked with the other pins.
pub(crate) fn require_instance(
    txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    tenant_id: &str,
    agent: &medulla_agent_types::agent_library::AgentLibraryEntryDraft,
) -> Result<(), String> {
    let Some(noted) = &agent.instantiated_from else {
        return Ok(());
    };
    medulla_agent_types::agent_template::refuse_stale_policy(
        noted.resolved.policy_digest.as_deref(),
        &super::super::agent_library::current_agent_library_policy_digest()?,
    )?;
    let template = {
        let heads = txn.open_read_table(medulla_storage::AGENT_TEMPLATE_HEADS)?;
        let revisions = txn.open_read_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?;
        let id = noted.template_id.as_str();
        let at = |revision| match revisions.get((tenant_id, id, revision))? {
            Some(row) => decode_template(row.value()),
            None => Err("no such retained revision of that agent template".to_string()),
        };
        let head = heads.get((tenant_id, id))?.map(|row| row.value());
        let head = at(head.ok_or("no such agent template in this tenant")?)?;
        let template = at(noted.entry_revision)?;
        head.refuse_other_than_head(&template.definition_digest)?;
        template
    };
    template.require_instance(agent, |pin| pins::name_model(txn, tenant_id, pin))
}

impl AgentLibraryStore {
    /// Publish the next template revision.
    pub fn publish_template(
        &self,
        request: AgentTemplatePublishRequest,
    ) -> Result<AgentTemplateWriteResult, String> {
        validate_context(self, &request.context)?;
        medulla_agent_types::agent_template::refuse_pack_form(
            &request.template.template_id,
            &request.template.origin,
        )?;
        request.template.validate()?;
        require_context_tenant::<TemplateLayer>(&request.context, &request.template.tenant_id)?;
        let (expected_revision, owner) =
            revision_scope(self, &request.context, TemplateLayer::NOUN)?;
        let pins = request.template.base.dependencies();
        let seen = SeenPins::of(self, &request.context.tenant_id, BASE, &pins)?;
        let txn = self.mutations.open_write(&owner)?;
        let definition_digest =
            medulla_agent_types::agent_template::draft_definition_digest(&request.template);
        write_revision::<TemplateLayer>(
            self,
            txn,
            &owner,
            template_tables(),
            RevisionWrite {
                context: &request.context,
                kind: AgentTemplateMutationKind::Publish,
                record_id: &request.template.template_id,
                expected_revision,
                definition_digest: Some(&definition_digest),
            },
            |txn, next_revision, replay_context| {
                prepare_template_entry(self, txn, &request, next_revision, replay_context, &seen)
            },
        )
    }

    /// Retain the current template revision as a durable tombstone.
    pub fn retire_template(
        &self,
        request: AgentTemplateRetireRequest,
    ) -> Result<AgentTemplateWriteResult, String> {
        validate_context(self, &request.context)?;
        let (expected_revision, owner) =
            revision_scope(self, &request.context, TemplateLayer::NOUN)?;
        let txn = self.mutations.open_write(&owner)?;
        refuse_a_pack_template(&txn, &request.context.tenant_id, &request.template_id)?;
        retire_revision::<TemplateLayer>(
            self,
            txn,
            &owner,
            template_tables(),
            &request.context,
            &request.template_id,
            expected_revision,
        )
    }
}
