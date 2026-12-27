//! The Agent Library side of the Decide layer: the tenant-bound candidate
//! read `AgentAssemble` decides over, and the snapshot-checked commit that
//! makes a record durable (DECIDE-LAYER-DESIGN §4.2, §4.3; EH-013, EH-019,
//! EH-053).
//!
//! # One write authority
//!
//! A library-sourced decision record is committed only here, in ONE Agent
//! Library transaction: the `DecisionRecord` component revision (id
//! `decision:<hex>`, content digest = record digest) and the record's
//! verbatim bytes in `decision_records`. The component publish path refuses
//! the kind by name, so there is no second way in.
//!
//! # Snapshot check, inside the write
//!
//! The catalog is re-read INSIDE the admitting write, so nothing can publish
//! between the check and the commit: every stored candidate must equal the
//! facts of the revision it names, and the scope's current catalog digest must
//! equal the one the caller evaluated against. Unrelated publishes outside
//! the scope do not move that digest, so they refuse nothing.
//!
//! # Visibility (step 1a)
//!
//! Agent Library rows carry no row-level security: the tenant key prefix plus
//! the handler's tenant check IS the visibility boundary, narrowed by the set of
//! servers and tools the request names for its asker
//! (MEDULLA-DECISION-ENGINE-R134.110.8). A record is visible tenant-wide.

use std::collections::BTreeMap;

use medulla_agent_types::agent_ontology::satisfies;
use medulla_agent_types::{
    agent_component::AgentComponentDraft, agent_component::AgentComponentEntry,
    agent_component::AgentComponentKind, agent_component::AgentComponentMutationKind,
    agent_component::DraftPublication, agent_component::DraftSubject,
    agent_component::COMPONENT_MEDIA_TYPE_ATTRIBUTE,
};
use medulla_agent_types::{
    agent_library::AgentLibraryLifecycle, agent_library::AgentLibraryMutationContext,
};
use {
    medulla_decision_policy_types::decision::approval::RecordedApproval,
    medulla_decision_statistical_types::decision::tool_set::{AskedTools, ToolSet},
    medulla_decision_statistical_types::decision::DecisionErrorCode,
    medulla_decision_types::decision::digest,
    medulla_decision_types::decision::record::CandidateFacts,
    medulla_decision_types::decision::record::DecisionRecord,
    medulla_decision_types::decision::record::NarrowedScope,
    medulla_decision_types::decision::request::LibraryCandidateScope,
};

use medulla_persistence_records::agent_component::{
    component_tables, AgentComponentWriteResult, ComponentLayer,
};
use medulla_persistence_records::agent_library::{validate_context, AgentLibraryStore};
use medulla_persistence_records::agent_revision::{
    decode_revision, revision_scope, write_revision_with_rows, RevisionWrite,
};
use medulla_persistence_records::connector_pack_rows::pack_connector;

/// Media type a committed record's body is served under.
pub const DECISION_RECORD_MEDIA_TYPE: &str = "application/vnd.medulla.decision-record+json";
/// Prefix of a decision record's engine-owned body reference.
pub const DECISION_BODY_REF_PREFIX: &str = "eg-decision:";
/// The component attribute a committed record keeps its approval receipt in
/// (MEDULLA-DECISION-ENGINE-R019.100.2): the canonical JSON of the receipt.
pub const APPROVAL_ATTRIBUTE: &str = "approval";

/// Who commits a record: the receipt of the approval, if any, and which connectors are shown to
/// the committer. The candidates are read again with the same eyes as at the decision.
pub type Committer<'a> = (Option<&'a RecordedApproval>, &'a dyn Fn(&str) -> bool);

type KindRange<'a> = redb::Range<'a, (&'static str, &'static str, &'static str), u64>;

fn refuse(code: DecisionErrorCode, detail: impl std::fmt::Display) -> String {
    format!("{}: {detail}", code.as_str())
}

/// Whether a component of `kind` is a part of a connector or names one.
pub fn is_connector_kind(kind: AgentComponentKind) -> bool {
    matches!(
        kind,
        AgentComponentKind::Tool
            | AgentComponentKind::Toolset
            | AgentComponentKind::McpServer
            | AgentComponentKind::McpPrompt
            | AgentComponentKind::McpResource
            | AgentComponentKind::SystemPrompt
            | AgentComponentKind::Skill
    )
}

/// Whether `set` lets the asker see a component of the library. A part of a connector is seen when
/// the set names the connector or the part. A prompt or a skill that no connector brought is not a
/// tool, so every set lets it through; a tool, a toolset or a server is seen only when named.
pub fn within(set: &ToolSet, component_id: &str, kind: AgentComponentKind) -> bool {
    match pack_connector(component_id) {
        Some(connector) => set.holds(component_id, connector),
        None => {
            let usable = matches!(
                kind,
                AgentComponentKind::Tool
                    | AgentComponentKind::Toolset
                    | AgentComponentKind::McpServer
            );
            !usable || set.holds(component_id, component_id)
        }
    }
}

/// Whether `entry` is inside the request's candidate scope.
fn in_scope(entry: &AgentComponentEntry, scope: &LibraryCandidateScope) -> bool {
    let kind = scope.kinds.iter().any(|kind| *kind == entry.kind);
    let under = scope.classification_under.as_deref().is_none_or(|under| {
        entry
            .classification
            .iter()
            .any(|term| satisfies(term, under))
    });
    kind && under
}

/// Every current head of `tenant_id` inside `scope` that `set` lets the asker see, sorted by id.
/// `heads` answers the heads of one kind, so nothing outside the kinds of the scope is read. The
/// part of a connector outside the set is left by its id, before its row is read.
fn scan_scope<'a>(
    heads: impl Fn(AgentComponentKind) -> Result<KindRange<'a>, String>,
    tenant_id: &str,
    scope: &LibraryCandidateScope,
    set: &ToolSet,
    revision: impl Fn(&str, u64) -> Result<AgentComponentEntry, String>,
) -> Result<Vec<AgentComponentEntry>, String> {
    let mut found = Vec::new();
    let kinds: std::collections::BTreeSet<&str> =
        scope.kinds.iter().map(|kind| kind.as_str()).collect();
    for kind in scope.kinds.iter().copied() {
        for row in heads(kind)? {
            let (key, head) = row.map_err(|error| error.to_string())?;
            let (row_tenant, row_kind, component_id) = key.value();
            if row_tenant != tenant_id || row_kind != kind.as_str() {
                break;
            }
            if pack_connector(component_id)
                .is_some_and(|connector| !set.holds(component_id, connector))
            {
                continue;
            }
            let entry = revision(component_id, head.value())?;
            if in_scope(&entry, scope) && within(set, &entry.component_id, entry.kind) {
                found.push(entry);
            }
        }
    }
    found.sort_by(|a, b| a.component_id.cmp(&b.component_id));
    if kinds.len() < scope.kinds.len() {
        // A kind the scope names twice is one kind.
        found.dedup_by(|a, b| a.component_id == b.component_id);
    }
    Ok(found)
}

/// The whole scope of a question, as the read of the assembly and the check of the commit name it.
pub fn whole_scope(entries: &[AgentComponentEntry]) -> NarrowedScope {
    let members: Vec<_> = entries
        .iter()
        .map(|entry| {
            let (id, digest) = (&entry.component_id, &entry.definition_digest);
            (id.as_str(), digest.as_str(), entry.lifecycle)
        })
        .collect();
    NarrowedScope {
        matched: entries.len() as u64,
        catalog_digest: digest::catalog_digest(&members),
    }
}

/// The candidate facts of a scope read, sorted by component id.
pub fn candidate_facts(entries: &[AgentComponentEntry]) -> Result<Vec<CandidateFacts>, String> {
    entries
        .iter()
        .map(|entry| {
            CandidateFacts::from_entry(entry).map_err(|code| refuse(code, "candidate facts"))
        })
        .collect()
}

/// The draft of the component a committed record is stored as.
fn record_component(
    context: &AgentLibraryMutationContext,
    record: &DecisionRecord,
    approval: Option<&RecordedApproval>,
) -> AgentComponentDraft {
    let hex = record
        .record_digest
        .strip_prefix(medulla_query_types::solve_scalar::DIGEST_TEXT_PREFIX)
        .unwrap_or(&record.record_digest);
    let subject = DraftSubject {
        component_id: &record.record_id,
        kind: AgentComponentKind::DecisionRecord,
        version: &format!("v{}", record.schema_version),
        content_digest: &record.record_digest,
        summary: "decision record",
    };
    let publication = DraftPublication {
        tenant_id: &context.tenant_id,
        actor_scope: &context.actor_scope,
        purpose_id: &context.purpose_id,
        policy_digest: &context.policy_digest,
        source_revision: "decision-inputs",
        source_revision_digest: &record.inputs_digest,
    };
    let mut attributes = BTreeMap::from([(
        COMPONENT_MEDIA_TYPE_ATTRIBUTE.to_string(),
        DECISION_RECORD_MEDIA_TYPE.to_string(),
    )]);
    // MEDULLA-DECISION-ENGINE-R019.100.2: a committed record keeps the approval
    // receipt it was committed under, as canonical JSON.
    if let Some(approval) = approval {
        if let Ok(receipt) = serde_json::to_string(approval) {
            attributes.insert(APPROVAL_ATTRIBUTE.to_string(), receipt);
        }
    }
    AgentComponentDraft {
        content_ref: Some(format!("{DECISION_BODY_REF_PREFIX}{hex}")),
        attributes,
        ..AgentComponentDraft::bare(subject, publication)
    }
}

/// Assembly candidates and committed decision records, over the Agent Library store.
pub trait DecisionRecordExt {
    /// Step 1a for library candidates: the tenant's current components in
    /// `scope` and within `set`, read from one snapshot.
    fn assembly_candidates(
        &self,
        tenant_id: &str,
        scope: &LibraryCandidateScope,
        set: &ToolSet,
    ) -> Result<Vec<AgentComponentEntry>, String>;

    /// The verbatim body of one committed record, if it exists.
    fn decision_record_body(
        &self,
        tenant_id: &str,
        record_id: &str,
    ) -> Result<Option<Vec<u8>>, String>;

    /// At most `limit` committed record bodies of `tenant_id` after record id `after`
    /// (exclusive), ordered by record id.
    fn decision_record_page(
        &self,
        tenant_id: &str,
        after: &str,
        limit: usize,
    ) -> Result<Vec<(String, Vec<u8>)>, String>;

    /// `AgentComponent.content` for a committed decision record: the verbatim
    /// body, re-hashed against the component's content digest before it is
    /// served, so the reader never has to trust the row it came out of.
    fn decision_record_content(
        &self,
        tenant_id: &str,
        component_id: &str,
    ) -> Result<medulla_agent_types::agent_component::AgentComponentContentResult, String>;

    /// Commit `record` as a durable `DecisionRecord` component, snapshot
    /// checked against the catalog it was decided over, storing the approval
    /// receipt the commit carried (if any) as the component's `approval`
    /// attribute (MEDULLA-DECISION-ENGINE-R019.100.2). The record itself must
    /// already have passed the engine's re-derivation.
    fn commit_decision_record(
        &self,
        context: AgentLibraryMutationContext,
        record: &DecisionRecord,
        expected_catalog_digest: &str,
        committer: Committer<'_>,
    ) -> Result<AgentComponentWriteResult, String>;
}

impl DecisionRecordExt for AgentLibraryStore {
    fn assembly_candidates(
        &self,
        tenant_id: &str,
        scope: &LibraryCandidateScope,
        set: &ToolSet,
    ) -> Result<Vec<AgentComponentEntry>, String> {
        let read = self.read()?;
        let kinds = read.open_owner_table(medulla_storage::AGENT_COMPONENT_KINDS)?;
        let revisions = read.open_owner_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
        let heads = |kind: AgentComponentKind| {
            kinds
                .range((tenant_id, kind.as_str(), "")..)
                .map_err(|error| error.to_string())
        };
        scan_scope(heads, tenant_id, scope, set, |component_id, revision| {
            let row = revisions
                .get((tenant_id, component_id, revision))
                .map_err(|error| error.to_string())?
                .ok_or_else(|| "agent component head points to a missing revision".to_string())?;
            decode_revision::<ComponentLayer>(row.value())
        })
    }

    fn decision_record_body(
        &self,
        tenant_id: &str,
        record_id: &str,
    ) -> Result<Option<Vec<u8>>, String> {
        let read = self.read()?;
        let table = read.open_owner_table(medulla_storage::DECISION_RECORDS)?;
        Ok(table
            .get((tenant_id, record_id))
            .map_err(|error| error.to_string())?
            .map(|row| row.value().to_vec()))
    }

    fn decision_record_page(
        &self,
        tenant_id: &str,
        after: &str,
        limit: usize,
    ) -> Result<Vec<(String, Vec<u8>)>, String> {
        let read = self.read()?;
        let table = read.open_owner_table(medulla_storage::DECISION_RECORDS)?;
        let mut out = Vec::new();
        for row in table
            .range((tenant_id, after)..)
            .map_err(|error| error.to_string())?
        {
            let (key, value) = row.map_err(|error| error.to_string())?;
            let (row_tenant, record_id) = key.value();
            if row_tenant != tenant_id || out.len() >= limit {
                break;
            }
            if record_id != after {
                out.push((record_id.to_string(), value.value().to_vec()));
            }
        }
        Ok(out)
    }

    fn decision_record_content(
        &self,
        tenant_id: &str,
        component_id: &str,
    ) -> Result<medulla_agent_types::agent_component::AgentComponentContentResult, String> {
        let entry = self
            .current_component(tenant_id, component_id)?
            .ok_or_else(|| "agent component does not exist".to_string())?;
        let body = self
            .decision_record_body(tenant_id, component_id)?
            .ok_or_else(|| "COMPONENT_BODY_UNAVAILABLE: the record body is missing".to_string())?;
        let record: DecisionRecord =
            medulla_persistence_records::previous_decision_form::decode_decision_body(&body)
                .map_err(|error| format!("COMPONENT_BODY_UNAVAILABLE: {error}"))?;
        if digest::record_digest(&record) != entry.content_digest {
            if digest::sealed_under_retired_domain(&record, &entry.content_digest) {
                return Err(format!(
                    "DECISION_RECORD_RETIRED_DIGEST: the record was sealed under the digest domain {} that this engine no longer verifies; the store predates it",
                    digest::RETIRED_DECISION_RECORD_DIGEST_DOMAIN
                ));
            }
            return Err(
                "COMPONENT_BODY_UNAVAILABLE: the record body does not match its digest".into(),
            );
        }
        Ok(
            medulla_agent_types::agent_component::AgentComponentContentResult {
                schema_version:
                    medulla_agent_types::agent_component::COMPONENT_CONTENT_SCHEMA_VERSION,
                component_id: entry.component_id,
                entry_revision: entry.entry_revision,
                definition_digest: entry.definition_digest,
                content_digest: entry.content_digest,
                media_type: DECISION_RECORD_MEDIA_TYPE.to_string(),
                body,
            },
        )
    }

    fn commit_decision_record(
        &self,
        mut context: AgentLibraryMutationContext,
        record: &DecisionRecord,
        expected_catalog_digest: &str,
        committer: Committer<'_>,
    ) -> Result<AgentComponentWriteResult, String> {
        validate_context(self, &context)?;
        if record.tenant_id != context.tenant_id {
            return Err("ACCESS_DENIED: the record belongs to another tenant".to_string());
        }
        if expected_catalog_digest != record.inputs.catalog_digest {
            return Err(refuse(
                DecisionErrorCode::StaleCatalog,
                "the expected catalog is not the record's",
            ));
        }
        let (approval, shows) = committer;
        if let Some(existing) = self.current_component(&context.tenant_id, &record.record_id)? {
            return committed_replay(existing, record);
        }
        context.expected_revision = Some(0);
        let body = serde_json::to_vec(record).map_err(|error| error.to_string())?;
        let draft = record_component(&context, record, approval);
        let (expected_revision, owner) = revision_scope(self, &context, "decision record")?;
        let txn = self.open_owner_write(&owner)?;
        let tenant = context.tenant_id.clone();
        let record_id = record.record_id.clone();
        write_revision_with_rows::<ComponentLayer>(
            self,
            txn,
            &owner,
            (
                component_tables(),
                RevisionWrite {
                    context: &context,
                    kind: AgentComponentMutationKind::Publish,
                    record_id: &record.record_id,
                    expected_revision,
                    definition_digest: Some(&record.record_digest),
                },
            ),
            |txn, next_revision, replay_context| {
                snapshot_check(txn, record, shows)?;
                sources::check_sources(txn, record)?;
                AgentComponentEntry::create(
                    draft,
                    next_revision,
                    AgentLibraryLifecycle::Published,
                    replay_context.created_at_ms,
                    replay_context.created_at_ms,
                )
            },
            |rows| {
                let mut table = rows.open_table(medulla_storage::DECISION_RECORDS)?;
                table
                    .insert((tenant.as_str(), record_id.as_str()), body.as_slice())
                    .map_err(|error| error.to_string())?;
                Ok(())
            },
        )
    }
}

/// A repeat commit of the same record is an idempotent replay; a different
/// record under the same id cannot exist (the id is the digest).
fn committed_replay(
    existing: AgentComponentEntry,
    record: &DecisionRecord,
) -> Result<AgentComponentWriteResult, String> {
    if existing.content_digest != record.record_digest {
        return Err(
            "CORRUPT_DECISION_RECORD: the committed id names a different record".to_string(),
        );
    }
    Ok(AgentComponentWriteResult {
        result: medulla_agent_types::agent_component::AgentComponentCommittedResult {
            schema_version: medulla_agent_types::agent_component::AGENT_COMPONENT_SCHEMA_VERSION,
            component: existing,
            batch_id: String::new(),
            committed_version: 0,
            prompt_identity: None,
        },
        replayed: true,
    })
}

/// Steps 3 and 4 of §4.2, inside the admitting write.
fn snapshot_check(
    txn: &medulla_transaction::AdmittedMutation<'_, medulla_storage::AgentLibraryOwner>,
    record: &DecisionRecord,
    shows: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    let tenant_id = record.tenant_id.as_str();
    let kinds = txn.open_read_table(medulla_storage::AGENT_COMPONENT_KINDS)?;
    let revisions = txn.open_read_table(medulla_storage::AGENT_COMPONENT_REVISIONS)?;
    let revision = |component_id: &str, revision: u64| {
        let row = revisions
            .get((tenant_id, component_id, revision))?
            .ok_or_else(|| {
                refuse(
                    DecisionErrorCode::CandidateFactsChanged,
                    format!("'{component_id}' revision {revision} does not exist"),
                )
            })?;
        decode_revision::<ComponentLayer>(row.value())
    };
    for stored in &record.inputs.candidates {
        let published =
            CandidateFacts::from_entry(&revision(&stored.component_id, stored.entry_revision)?)
                .map_err(|code| refuse(code, "candidate facts"))?;
        if &published != stored {
            return Err(refuse(
                DecisionErrorCode::CandidateFactsChanged,
                format!(
                    "'{}' differs from its published revision",
                    stored.component_id
                ),
            ));
        }
    }
    let scope = LibraryCandidateScope {
        kinds: record.inputs.request.candidates.kinds.clone(),
        classification_under: record
            .inputs
            .request
            .candidates
            .classification_under
            .clone(),
    };
    let asked = record.inputs.request.tool_set.as_ref();
    let set = asked.map(AskedTools::tool_set).unwrap_or_default();
    let set = set.seen_by(shows);
    let current = scan_scope(
        |kind: AgentComponentKind| kinds.range_from((tenant_id, kind.as_str(), "")),
        tenant_id,
        &scope,
        &set,
        revision,
    )?;
    let unchanged = match &record.inputs.narrowed_from {
        // The same components, narrowed by what the record says, give the same; and each it
        // decided over is one of them.
        Some(read) => {
            let ids: std::collections::BTreeSet<&str> = current
                .iter()
                .map(|entry| entry.component_id.as_str())
                .collect();
            let mut decided = record.inputs.candidates.iter();
            whole_scope(&current) == *read
                && decided.all(|candidate| ids.contains(candidate.component_id.as_str()))
        }
        None => {
            let (current, _) = ranking::best_candidates(current, &record.inputs.request)?;
            digest::candidates_catalog_digest(&candidate_facts(&current)?)
                == record.inputs.catalog_digest
        }
    };
    if !unchanged {
        return Err(refuse(
            DecisionErrorCode::StaleCatalog,
            "the candidate scope changed since the record was decided; re-evaluate",
        ));
    }
    Ok(())
}

#[cfg(all(test, feature = "decide"))]
mod admission_tests;
pub mod ranking;
pub mod retry_allowance;
pub mod shared_commit;
pub mod sources;

#[cfg(all(any(test, feature = "test-support"), feature = "decide"))]
pub mod tests;
