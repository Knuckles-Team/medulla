//! Durable revisions for agent TEMPLATES -- RF-ADR-008 item C.
//!
//! A template is a published agent plus declared axes of variation: the same
//! role on a cheaper model, the same research agent against a different search
//! tool. See [`medulla_agent_types::agent_template`] for why it is a complete base plus
//! substitutions rather than a partially-specified agent.
//!
//! Published into the SAME owner file as [`super::agent_component`],
//! [`super::agent_library`] and [`super::agent_graph`]. A template is a
//! GENERATOR of ordinary library entries, not a separate entity family, so a
//! fourth physical store would split one authority in two (RF-RULING-004) --
//! and "which agents came from this template?" would have to be answered by
//! reconciling two files.
//!
//! The one operation this layer adds over the three beside it is
//! [`AgentLibraryStore::instantiate_template`]: it binds parameters and returns
//! an ordinary `AgentLibraryEntryDraft`. It is a READ -- nothing is committed
//! until the caller publishes that draft through the agent library -- and that
//! is exactly what keeps admission and delegation free of a template-aware
//! branch.
//!
//! The revision protocol is the one [`super::agent_revision`] writes once for
//! components, graphs and templates; [`TemplateLayer`] is what this layer
//! supplies to it.

use std::sync::Arc;

use medulla_agent_types::{
    agent_library::AgentLibraryLifecycle, agent_library::AgentLibraryMutationContext,
};
use medulla_agent_types::{
    agent_template::AgentTemplateCommittedResult, agent_template::AgentTemplateEntry,
    agent_template::AgentTemplateMutationKind, agent_template::AgentTemplateOutboxEvent,
    agent_template::AgentTemplatePublishRequest, agent_template::AgentTemplateRetireRequest,
    agent_template::AgentTemplateStatusRequest, agent_template::ResolvedDefaults,
    agent_template::AGENT_TEMPLATE_SCHEMA_VERSION,
};

use super::agent_library::AgentLibraryStore;
use super::agent_revision::{
    decode_revision, require_physical_key, RevisionDefinition, RevisionLayer, RevisionTables,
    RevisionVerb,
};

mod write;

pub(crate) use write::require_instance;

const AGENT_TEMPLATE_OUTBOX_TOPIC: &str = "medulla.agent-template.revision.v1";
const AGENT_TEMPLATE_RESULT_SCHEMA_ID: &str = "agent-template-result.v1";
/// `pub(super)` for [`super::agent_pin_resolution`]: the bound on how deep one
/// pin lookup may scan this layer's history is this layer's own.
pub(super) const MAX_AGENT_TEMPLATE_REVISIONS: usize = 16_384;
const MAX_AGENT_TEMPLATE_HISTORY_BYTES: usize = 256 * 1024 * 1024;

/// What a committed template write returns to the caller.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentTemplateWriteResult {
    pub result: AgentTemplateCommittedResult,
    pub replayed: bool,
}

/// The template layer of the shared revision protocol.
pub struct TemplateLayer;

/// The template layer's head and revision tables.
pub fn template_tables() -> RevisionTables {
    RevisionTables {
        heads: medulla_storage::AGENT_TEMPLATE_HEADS,
        revisions: medulla_storage::AGENT_TEMPLATE_REVISIONS,
    }
}

/// The words for a template that is not there.
pub const TEMPLATE_UNKNOWN: &str = "no such agent template in this tenant";

impl RevisionLayer for TemplateLayer {
    type Entry = AgentTemplateEntry;
    type Kind = AgentTemplateMutationKind;
    type Committed = AgentTemplateCommittedResult;
    type WriteResult = AgentTemplateWriteResult;

    const NOUN: &'static str = "agent template";
    const RECORD: &'static str = "template";
    const SLUG: &'static str = "agent-template";
    const OPERATION: &'static str = "template";
    const TOPIC: &'static str = AGENT_TEMPLATE_OUTBOX_TOPIC;
    const RESULT_SCHEMA_ID: &'static str = AGENT_TEMPLATE_RESULT_SCHEMA_ID;
    const SCHEMA_VERSION: u16 = AGENT_TEMPLATE_SCHEMA_VERSION;
    const ID_HEADER: &'static str = "template_id";
    const RETIRE: AgentTemplateMutationKind = AgentTemplateMutationKind::Retire;
    const MAX_REVISIONS: usize = MAX_AGENT_TEMPLATE_REVISIONS;
    const MAX_HISTORY_BYTES: usize = MAX_AGENT_TEMPLATE_HISTORY_BYTES;

    fn revision_definition(template: &AgentTemplateEntry) -> RevisionDefinition<'_> {
        RevisionDefinition {
            tenant_id: &template.tenant_id,
            record_id: &template.template_id,
            entry_revision: template.entry_revision,
            lifecycle: template.lifecycle,
            definition_digest: &template.definition_digest,
            actor_scope: &template.actor_scope,
            purpose_id: &template.purpose_id,
            policy_digest: &template.policy_digest,
        }
    }

    fn validate_entry(template: &AgentTemplateEntry) -> Result<(), String> {
        template.validate()
    }

    fn verb(kind: AgentTemplateMutationKind) -> RevisionVerb {
        match kind {
            AgentTemplateMutationKind::Publish => RevisionVerb::Publish,
            AgentTemplateMutationKind::Retire => RevisionVerb::Retire,
            AgentTemplateMutationKind::Withdraw => RevisionVerb::Withdraw,
            AgentTemplateMutationKind::Republish => RevisionVerb::Republish,
        }
    }

    fn encode_outbox_event(
        kind: AgentTemplateMutationKind,
        template: &AgentTemplateEntry,
        context: &AgentLibraryMutationContext,
    ) -> Result<Vec<u8>, String> {
        let event = AgentTemplateOutboxEvent {
            schema_version: AGENT_TEMPLATE_SCHEMA_VERSION,
            kind,
            template: template.clone(),
            performing_actor: context.caller_principal.clone(),
            action_actor_scope: context.actor_scope.clone(),
        };
        event.validate()?;
        medulla_storage_recovery::codec::encode_bounded(&event, "agent template outbox event")
    }

    fn retired_revision(
        template: &AgentTemplateEntry,
        entry_revision: u64,
        retired_at_ms: u64,
    ) -> Result<AgentTemplateEntry, String> {
        template.retire(entry_revision, retired_at_ms)
    }

    fn committed(
        template: AgentTemplateEntry,
        batch_id: String,
        committed_version: u64,
    ) -> AgentTemplateCommittedResult {
        AgentTemplateCommittedResult {
            schema_version: AGENT_TEMPLATE_SCHEMA_VERSION,
            template,
            batch_id,
            committed_version,
        }
    }

    fn committed_entry(result: &AgentTemplateCommittedResult) -> &AgentTemplateEntry {
        &result.template
    }

    fn committed_binding(result: &AgentTemplateCommittedResult) -> (&str, u64) {
        (&result.batch_id, result.committed_version)
    }

    fn write_result(
        result: AgentTemplateCommittedResult,
        replayed: bool,
    ) -> AgentTemplateWriteResult {
        AgentTemplateWriteResult { result, replayed }
    }
}

impl AgentLibraryStore {
    /// The head revision of one template, or `None` if it was never published.
    pub fn current_template(
        &self,
        tenant_id: &str,
        template_id: &str,
    ) -> Result<Option<AgentTemplateEntry>, String> {
        Ok(self
            .template_revisions(tenant_id, template_id)?
            .into_iter()
            .last())
    }

    /// Every retained revision of one template, oldest first.
    pub fn template_revisions(
        &self,
        tenant_id: &str,
        template_id: &str,
    ) -> Result<Vec<AgentTemplateEntry>, String> {
        super::agent_revision::revision_history::<TemplateLayer>(
            self,
            template_tables(),
            tenant_id,
            template_id,
        )
    }

    /// The head revision of every template whose id is under `connector`, whoever published it
    /// and whatever its state, by template id. One pack holds a bounded number of prompts.
    pub fn templates_of_connector(
        &self,
        tenant_id: &str,
        connector: &str,
    ) -> Result<std::collections::BTreeMap<String, AgentTemplateEntry>, String> {
        let prefix = format!("{connector}/");
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_HEADS)?;
        let revisions = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?;
        let mut found = std::collections::BTreeMap::new();
        for row in heads
            .range((tenant_id, prefix.as_str())..)
            .map_err(|error| error.to_string())?
        {
            let (key, revision) = row.map_err(|error| error.to_string())?;
            let (row_tenant, template_id) = key.value();
            if row_tenant != tenant_id || !template_id.starts_with(&prefix) {
                break;
            }
            let value = revisions
                .get((tenant_id, template_id, revision.value()))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "agent template head points to a missing revision".to_string())?;
            let entry = decode_revision::<TemplateLayer>(value.value())?;
            require_physical_key::<TemplateLayer>(
                &entry,
                tenant_id,
                template_id,
                revision.value(),
            )?;
            found.insert(template_id.to_string(), entry);
        }
        Ok(found)
    }

    /// One page of the tenant's templates, in template id order, each as its
    /// head revision. The scan is keyed by the request's tenant, so a cursor
    /// never leaves the tenant prefix. A page stops at the caller's limit or
    /// at the scan bound, and returns a cursor that resumes strictly after the
    /// last head it consumed.
    pub fn list_templates(
        &self,
        request: &medulla_agent_types::agent_template::AgentTemplateListRequest,
    ) -> Result<medulla_agent_types::agent_template::AgentTemplateListPage, String> {
        self.list_templates_for(request, |_| true)
    }

    /// [`Self::list_templates`] for a reader: the templates of a connector of which `shows` is
    /// false are in no page (MEDULLA-DECISION-ENGINE-R134.110.10).
    pub fn list_templates_for(
        &self,
        request: &medulla_agent_types::agent_template::AgentTemplateListRequest,
        shows: impl Fn(&str) -> bool,
    ) -> Result<medulla_agent_types::agent_template::AgentTemplateListPage, String> {
        use medulla_agent_types::agent_template::{
            decode_template_list_cursor, encode_template_list_cursor, AgentTemplateListPage,
        };

        /// Most heads one page may examine, whatever the limit.
        const MAX_TEMPLATE_LIST_SCAN: usize = 4_096;
        /// A page ends once its templates reach this many stored bytes. The first one always
        /// fits: a template may name thousands of tools.
        const TEMPLATE_PAGE_BYTES: usize = 4 * 1024 * 1024;
        request.validate()?;
        let tenant_id = request.tenant_id.as_str();
        let resume_after = request
            .cursor
            .as_deref()
            .map(|cursor| decode_template_list_cursor(tenant_id, cursor))
            .transpose()?;
        let limit = request.page_limit();
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_HEADS)?;
        let revisions = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?;
        let mut templates = Vec::new();
        let (mut scanned, mut bytes) = (0usize, 0usize);
        let mut last_consumed: Option<String> = None;
        let mut truncated = false;
        for row in heads
            .range((tenant_id, resume_after.as_deref().unwrap_or(""))..)
            .map_err(|error| error.to_string())?
        {
            let (key, head_revision) = row.map_err(|error| error.to_string())?;
            let (row_tenant, template_id) = key.value();
            if row_tenant != tenant_id {
                break;
            }
            // The cursor is exclusive; the range start is inclusive.
            if resume_after.as_deref() == Some(template_id) {
                continue;
            }
            if templates.len() >= limit || scanned >= MAX_TEMPLATE_LIST_SCAN {
                truncated = true;
                break;
            }
            scanned += 1;
            let head_revision = head_revision.value();
            let value = revisions
                .get((tenant_id, template_id, head_revision))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "agent template head points to a missing revision".to_string())?;
            let entry = decode_revision::<TemplateLayer>(value.value())?;
            if !entry.origin.connector().is_none_or(&shows) {
                last_consumed = Some(template_id.to_string());
                continue;
            }
            bytes += value.value().len();
            if bytes > TEMPLATE_PAGE_BYTES && !templates.is_empty() {
                truncated = true;
                break;
            }
            require_physical_key::<TemplateLayer>(&entry, tenant_id, template_id, head_revision)?;
            templates.push(entry);
            last_consumed = Some(template_id.to_string());
        }
        let next_cursor = match (truncated, last_consumed) {
            (true, Some(template_id)) => Some(encode_template_list_cursor(tenant_id, &template_id)),
            _ => None,
        };
        Ok(AgentTemplateListPage {
            templates,
            next_cursor,
        })
    }

    /// Resolve a prior attempt's durable outcome without re-committing it.
    pub fn template_status(
        &self,
        request: AgentTemplateStatusRequest,
    ) -> Result<Option<AgentTemplateWriteResult>, String> {
        super::agent_revision::committed_status::<TemplateLayer>(
            self,
            &request.context,
            &request.template_id,
            request.kind,
        )
    }

    /// Bind a template's parameters and return an ordinary agent draft.
    ///
    /// The query this layer exists for, and a READ: it resolves durable state
    /// and computes, but commits nothing. The caller publishes the returned
    /// draft through the agent library exactly as it would a hand-authored
    /// one, which is what keeps admission and delegation free of any
    /// template-aware branch.
    ///
    /// `entry_revision` pins which revision to bind; `None` means the head.
    ///
    /// The LIFECYCLE consulted is always the HEAD's, never the pinned
    /// revision's. A tombstone is a separate LATER revision, so a pinned
    /// revision stays `Published` in its own row forever -- checking it would
    /// let a withdrawn template keep minting agents indefinitely, which is
    /// precisely what retiring it was meant to stop. `AgentTemplateEntry::
    /// instantiate` also refuses a retired entry, but that check can only see
    /// the row it was called on; this one is the gate that matters. A template of a pack starts
    /// nothing but its head, because an earlier pack may have been looser.
    pub fn instantiate_template(
        &self,
        request: &medulla_agent_types::agent_template::AgentTemplateInstantiateRequest,
    ) -> Result<medulla_agent_types::agent_library::AgentLibraryEntryDraft, String> {
        request.validate()?;
        medulla_agent_types::agent_library::validate_key(&request.tenant_id, &request.template_id)?;
        let read = self.read()?;
        let heads = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_HEADS)?;
        let head_revision = heads
            .get((request.tenant_id.as_str(), request.template_id.as_str()))
            .map_err(|error| error.to_string())?
            .map(|value| value.value())
            .ok_or_else(|| TEMPLATE_UNKNOWN.to_string())?;
        let revisions = read.open_owner_table(medulla_storage::AGENT_TEMPLATE_REVISIONS)?;
        let head = revisions
            .get((
                request.tenant_id.as_str(),
                request.template_id.as_str(),
                head_revision,
            ))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "agent template head points to a missing revision".to_string())?;
        let head = decode_revision::<TemplateLayer>(head.value())?;
        medulla_agent_types::agent_template::refuse_not_published(head.lifecycle)?;
        let revision = request.entry_revision.unwrap_or(head_revision);
        let pinned = revisions
            .get((
                request.tenant_id.as_str(),
                request.template_id.as_str(),
                revision,
            ))
            .map_err(|error| error.to_string())?
            .ok_or_else(|| "no such retained revision of that agent template".to_string())?;
        let entry = decode_revision::<TemplateLayer>(pinned.value())?;
        require_physical_key::<TemplateLayer>(
            &entry,
            &request.tenant_id,
            &request.template_id,
            revision,
        )?;
        head.refuse_other_than_head(&entry.definition_digest)?;
        let mut given = ResolvedDefaults::from(request.defaults.as_ref());
        let named = |pin: &mut _| {
            super::agent_component::pins::name_model_now(self, &request.tenant_id, pin)
        };
        if entry.base.model_profile().is_none() {
            given.model.as_mut().map_or(Ok(()), named)?;
        }
        let mut agent = entry.instantiate(&request.agent_id, &request.bindings, &given)?;
        let noted = agent.instantiated_from.as_ref();
        medulla_agent_types::agent_template::refuse_stale_policy(
            noted.and_then(|noted| noted.resolved.policy_digest.as_deref()),
            &super::agent_library::current_agent_library_policy_digest()?,
        )?;
        entry.name_bound_model(&mut agent, named)?;
        Ok(agent)
    }
}

/// `pub(super)` for [`super::agent_pin_resolution`], which resolves a pin
/// against this layer and therefore has to read this layer's rows.
pub(super) fn decode_template(bytes: &[u8]) -> Result<AgentTemplateEntry, String> {
    decode_revision::<TemplateLayer>(bytes)
}

/// The shared `Arc` type the server state holds. Re-exported so the handler does
/// not have to name the library store to reach the template surface.
pub type AgentTemplateStoreRef = Arc<AgentLibraryStore>;

#[cfg(test)]
pub mod tests;
