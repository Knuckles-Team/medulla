//! ConnectorPack component and atomic commit planning.

use std::collections::{BTreeMap, BTreeSet};

use medulla_agent_types::agent_library::agent_library_machine::{
    lifecycle_refusal_text, AgentLibraryEvent, LifecycleFacts,
};
use medulla_agent_types::agent_library::AgentLibraryLifecycle;
use medulla_agent_types::{
    agent_component::AgentComponentEntry, agent_component::AgentComponentMutationKind,
    agent_component::ComponentDependency,
};
use medulla_catalog_types::{
    connector_pack::ConnectorPackImportRequest, connector_pack::PackArchiveFacts,
    connector_pack::PackDisposition, connector_pack::PackEntry, connector_pack::PackEntryKind,
    connector_pack::PackEntryRecord, connector_pack::PackImportRecord,
    connector_pack::PackImportResult, connector_pack::PackProjectionState,
    connector_pack::PackServerRecord, connector_pack::PackViolation,
    connector_pack::PackViolationCode, connector_pack::PackWarning,
    connector_pack::PACK_IMPORT_RECORD_SCHEMA_VERSION,
};
use medulla_method_contract::contract::{BoundedVec, Digest256};

use medulla_connector_pack_records::connector_pack_rows::ConnectorPackBodyHolderRow;
use medulla_connector_pack_records::connector_pack_rows::ConnectorPackHolderCommit;
use medulla_connector_pack_records::connector_pack_rows::ConnectorPackMemberRow;
use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackCommitPlan;
use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackComponentCommit;
use medulla_persistence_catalog_ledgers::connector_pack::commit::ConnectorPackTemplateCommit;
use medulla_persistence_catalog_ledgers::connector_pack::decode_relationship_mappings;
use medulla_persistence_catalog_ledgers::connector_pack::decode_schema_mappings;
use medulla_persistence_catalog_ledgers::connector_pack::CONNECTOR_DECLARATION_URI;
use medulla_persistence_records::agent_library::AgentLibraryStore;

use super::desired::{build_all_desired, Desired};
use medulla_handler_admin_pack_validation::admin::connector_pack::import::validation::{
    validate_index, violation,
};
use medulla_persistence_catalog_ledgers::connector_pack::undecodable::ConnectorPackUndecodableExt;

pub enum Prepared {
    Rejected(PackImportResult),
    Ready(Box<ReadyPlan>),
}

pub struct ReadyPlan {
    expected_head: Option<medulla_catalog_types::connector_pack::PackHeadRef>,
    record: PackImportRecord,
    components: Vec<ConnectorPackComponentCommit>,
    templates: Vec<ConnectorPackTemplateCommit>,
    members: Vec<ConnectorPackMemberRow>,
    holder_specs: Vec<(Digest256, String, u64)>,
    pub body_inputs: Vec<(Digest256, Vec<u8>)>,
    conformance: Option<medulla_catalog_types::connector_pack::skill_graph::ConformanceReport>,
    /// The proof payloads whose digests verified against the registered prover
    /// backend at import; the receipt carries them (MEDULLA-LEAN-
    /// JUSTIFICATION-R005).
    proof_justifications: Vec<medulla_catalog_types::connector_pack::PackProofJustification>,
}

impl ReadyPlan {
    /// The members this import would leave the head with.
    pub fn members(&self) -> &[ConnectorPackMemberRow] {
        &self.members
    }

    /// The id the import record, and so the release it activates, carries.
    pub fn record_id(&self) -> &str {
        &self.record.record_id
    }

    pub fn finish(
        mut self,
        request: ConnectorPackImportRequest,
        stored: Vec<medulla_server_blob::blob::engine_bodies::StoredEngineBody>,
        applied: super::release::AppliedRelease,
    ) -> Result<ConnectorPackCommitPlan, String> {
        let by_digest: BTreeMap<_, _> = stored
            .into_iter()
            .map(|body| (body.sha256.to_hex(), body))
            .collect();
        let mut holders = Vec::with_capacity(self.holder_specs.len());
        let mut member_of: BTreeMap<(String, u64), usize> = BTreeMap::new();
        for (at, member) in self.members.iter().enumerate() {
            let revision = (member.component_id.clone(), member.entry_revision);
            member_of.entry(revision).or_insert(at);
        }
        for (sha256, component_id, entry_revision) in self.holder_specs {
            let body = by_digest.get(&sha256.to_hex()).ok_or_else(|| {
                "BODY_MISSING: engine body batch omitted a planned body".to_string()
            })?;
            holders.push(ConnectorPackHolderCommit {
                body_sha256: sha256,
                component_id: component_id.clone(),
                entry_revision,
                row: ConnectorPackBodyHolderRow {
                    engine_manifest_digest: body.manifest_digest.clone(),
                    length: body.length,
                },
            });
            let member = member_of
                .get(&(component_id, entry_revision))
                .and_then(|at| self.members.get_mut(*at))
                .ok_or_else(|| {
                    "CORRUPT_CONNECTOR_PACK: connector body has no planned member".to_string()
                })?;
            member.engine_manifest_digest = body.manifest_digest.clone();
            member.body_length = body.length;
        }
        Ok(ConnectorPackCommitPlan {
            context: request.context,
            expected_head: self.expected_head,
            record: self.record,
            components: self.components,
            templates: self.templates,
            members: self.members,
            holders,
            evidence_ttl_ms: medulla_server_request_context::knob_config::knobs()
                .conformance_evidence_ttl_ms,
            release: Some(applied.release),
            release_evidence: Some(applied.evidence),
            conformance: self.conformance,
            proof_justifications: self.proof_justifications,
        })
    }
}

/// What the checks of a pack found that read its index and its archive and nothing stored.
///
/// A caller can run them before it takes the lock of the tenant (MEDULLA-TYPED-PACKS-R041.5).
/// They hold for exactly this index, archive and tenant. One of them asks something outside: a
/// proof payload goes to the configured prover. Its verdict is bound to the digests of the
/// theorem and of the toolchain, and without a verdict the justification is left out.
pub struct CheckedPack {
    /// The violations of the index and of the vocabulary entries.
    violations: Vec<PackViolation>,
    warnings: Vec<PackWarning>,
    shape_digest: Option<Digest256>,
    proof_justifications: Vec<medulla_catalog_types::connector_pack::PackProofJustification>,
    conformance: Option<medulla_catalog_types::connector_pack::skill_graph::ConformanceReport>,
    /// The violations of the skill graphs, reported after those of the seed entries.
    graph_violations: Vec<PackViolation>,
    /// The schema the seed parts are judged against, when the pack has some.
    seed_schema: Option<Result<super::seed_entries::SeedSchema, String>>,
}

/// Run the checks of [`CheckedPack`].
pub fn check_pack(request: &ConnectorPackImportRequest, archive: &[u8]) -> CheckedPack {
    let mut checked = CheckedPack {
        violations: Vec::new(),
        warnings: Vec::new(),
        shape_digest: None,
        proof_justifications: Vec::new(),
        conformance: None,
        graph_violations: Vec::new(),
        seed_schema: None,
    };
    let all = pack_entries(request);
    checked.shape_digest = validate_index(
        request,
        archive,
        &all,
        &mut checked.violations,
        &mut checked.warnings,
        &mut checked.proof_justifications,
    );
    if !checked.violations.is_empty() {
        return checked;
    }
    validate_vocabulary_entries(
        request,
        archive,
        &all,
        &mut checked.violations,
        &mut checked.warnings,
    );
    if !checked.violations.is_empty() {
        return checked;
    }
    checked.conformance =
        super::skill_graph::validate_graph_bundles(archive, &all, &mut checked.graph_violations);
    // The concept layer of a graph skill binds after the pack ontologies validated and
    // before shapes compile (MEDULLA-TYPED-PACKS-R701.3).
    #[cfg(feature = "rdf")]
    if let Err(layer_violation) = super::skill_graph::bind_layers(archive, &all) {
        checked.graph_violations.push(layer_violation);
    }
    checked.seed_schema = super::seed_entries::seed_schema(request, archive, &all);
    checked
}

/// Plan one import. `importer` is the verified agent id the import record names: the
/// projection commits as that agent (MEDULLA-TYPED-PACKS-R074.2). `checked` is the result of
/// [`check_pack`] for this request and archive.
pub fn prepare(
    store: &AgentLibraryStore,
    blob: &dyn medulla_server_blob::blob::ChunkStore,
    request: &ConnectorPackImportRequest,
    importer: &str,
    archive: &[u8],
    prior: Vec<ConnectorPackMemberRow>,
    checked: CheckedPack,
) -> Result<Prepared, String> {
    let CheckedPack {
        mut violations,
        mut warnings,
        shape_digest,
        proof_justifications,
        conformance,
        graph_violations,
        seed_schema,
    } = checked;
    if !violations.is_empty() {
        return rejected(request, violations);
    }
    let all = pack_entries(request);
    let seed_receipt = super::seed_entries::validate_seed_entries(
        request,
        archive,
        &all,
        &prior,
        blob,
        seed_schema,
        &mut violations,
    );
    if !violations.is_empty() {
        return rejected(request, violations);
    }
    if !graph_violations.is_empty() {
        return rejected(request, graph_violations);
    }

    let prior_by_uri = members_by_uri(&prior);
    let entries_by_uri = entries_by_uri(&all);
    let mut desired = build_all_desired(
        store,
        request,
        archive,
        &all,
        &entries_by_uri,
        &prior_by_uri,
        &mut violations,
    )?;
    if !violations.is_empty() {
        return rejected(request, violations);
    }
    let mut plan = PlanCollector::new(store, blob, request, importer)?;
    plan.relations = declared_relations(&all, &desired);
    for entry in &all {
        let wanted = desired
            .remove(&entry.uri)
            .ok_or_else(|| "MALFORMED_INDEX: validated entry has no draft".to_string())?;
        plan.add_entry(entry, wanted, prior_by_uri.get(&entry.uri), &mut violations)?;
    }
    if !violations.is_empty() {
        return rejected(request, violations);
    }
    if let Some(violation) = mass_withdrawal_violation(request, &all, &prior) {
        return rejected(request, vec![violation]);
    }
    // Before the withdrawn entries join the records: a template pins what the pack still holds.
    let derived = super::templates::derive(
        store,
        request,
        archive,
        &all,
        &plan.records,
        &mut violations,
    )?;
    if !violations.is_empty() {
        return rejected(request, violations);
    }
    plan.templates = derived.commits;
    warnings.extend(derived.warnings);
    plan.withdraw_absent(prior, &all)?;
    plan.finish(
        warnings,
        shape_digest,
        seed_receipt,
        conformance,
        proof_justifications,
    )
}

/// `crosswalk` and `concept_path` entries resolve against the pinned vocabulary
/// (MEDULLA-TYPED-PACKS-R071.1.3, R071.1.4, R071.100); a pack without them
/// never composes a schema.
fn validate_vocabulary_entries(
    request: &ConnectorPackImportRequest,
    archive: &[u8],
    all: &[&PackEntry],
    violations: &mut Vec<PackViolation>,
    warnings: &mut Vec<PackWarning>,
) {
    if !super::vocabulary::needs_vocabulary(all) {
        return;
    }
    match super::vocabulary::pin(request, archive, all) {
        Ok(vocabulary) => {
            super::crosswalk::validate_crosswalk_entries(archive, all, &vocabulary, violations);
            super::concept_path::validate_concept_paths(archive, all, &vocabulary, violations);
            super::external_schema::validate_external_schemas(
                request,
                archive,
                all,
                &vocabulary,
                violations,
                warnings,
            );
        }
        Err(error) => violations.push(violation(
            PackViolationCode::OntologyInvalid,
            None,
            &format!("the pack's vocabulary does not compose: {error}"),
        )),
    }
}

fn pack_entries(request: &ConnectorPackImportRequest) -> Vec<&PackEntry> {
    let mut entries = Vec::with_capacity(request.index.entry_count() + 1);
    entries.push(&request.index.server);
    entries.extend(request.index.all_entries());
    entries
}

fn members_by_uri(members: &[ConnectorPackMemberRow]) -> BTreeMap<String, ConnectorPackMemberRow> {
    members
        .iter()
        .map(|member| (member.uri.clone(), member.clone()))
        .collect()
}

fn entries_by_uri<'a>(entries: &[&'a PackEntry]) -> BTreeMap<String, &'a PackEntry> {
    entries
        .iter()
        .map(|entry| (entry.uri.clone(), *entry))
        .collect()
}

fn mass_withdrawal_violation(
    request: &ConnectorPackImportRequest,
    all: &[&PackEntry],
    prior: &[ConnectorPackMemberRow],
) -> Option<PackViolation> {
    let current_uris: BTreeSet<_> = all.iter().map(|entry| entry.uri.as_str()).collect();
    let newly_withdrawn = prior
        .iter()
        .filter(|member| {
            member.lifecycle == AgentLibraryLifecycle::Published
                && !current_uris.contains(member.uri.as_str())
        })
        .count();
    let published_before = prior
        .iter()
        .filter(|member| member.lifecycle == AgentLibraryLifecycle::Published)
        .count();
    let mass = newly_withdrawn > 0
        && (newly_withdrawn * 2 > published_before || all.is_empty())
        && !request.allow_mass_withdrawal;
    mass.then(|| {
        violation(
            PackViolationCode::PackMassWithdrawal,
            None,
            "import withdraws more than half of the published pack surface",
        )
    })
}

struct PlanCollector<'a> {
    store: &'a AgentLibraryStore,
    blob: &'a dyn medulla_server_blob::blob::ChunkStore,
    request: &'a ConnectorPackImportRequest,
    /// The verified agent id the import record names.
    importer: &'a str,
    /// The binding revision this import commits at.
    revision: u64,
    record_id: String,
    components: Vec<ConnectorPackComponentCommit>,
    templates: Vec<ConnectorPackTemplateCommit>,
    members: Vec<ConnectorPackMemberRow>,
    holder_specs: Vec<(Digest256, String, u64)>,
    body_inputs: Vec<(Digest256, Vec<u8>)>,
    records: Vec<PackEntryRecord>,
    server_pin: Option<ComponentDependency>,
    /// Relations the pack ontologies declare, attached to the declaration member.
    relations:
        BTreeMap<String, medulla_catalog_types::connector_pack::ConnectorRelationshipMapping>,
}

impl<'a> PlanCollector<'a> {
    fn new(
        store: &'a AgentLibraryStore,
        blob: &'a dyn medulla_server_blob::blob::ChunkStore,
        request: &'a ConnectorPackImportRequest,
        importer: &'a str,
    ) -> Result<Self, String> {
        let revision = store.connector_pack_next_import_revision(
            &request.context.tenant_id,
            &request.index.connector,
            request
                .expected_head
                .as_ref()
                .map(|head| head.binding_revision),
        )?;
        Ok(Self {
            store,
            blob,
            request,
            importer,
            revision,
            record_id: pack_record_id(request, revision),
            components: Vec::new(),
            templates: Vec::new(),
            members: Vec::new(),
            holder_specs: Vec::new(),
            body_inputs: Vec::new(),
            records: Vec::new(),
            server_pin: None,
            relations: BTreeMap::new(),
        })
    }

    fn add_entry(
        &mut self,
        entry: &PackEntry,
        wanted: Desired,
        prior: Option<&ConnectorPackMemberRow>,
        violations: &mut Vec<PackViolation>,
    ) -> Result<(), String> {
        if prior.is_some_and(|member| member.lifecycle == AgentLibraryLifecycle::Retired) {
            violations.push(violation(
                PackViolationCode::RetiredEntryReturned,
                Some(&entry.uri),
                "an administratively retired pack entry cannot return",
            ));
            return Ok(());
        }
        let digest = medulla_catalog_types::connector_pack::digest::entry_digest(entry)?;
        // The engine CAS stores the section's raw bytes and verifies their SHA-256,
        // so the body identity every CAS-side join carries is the raw digest: for an
        // unchunked section it equals the section digest (validation proves that),
        // and for a chunked section (MEDULLA-TYPED-PACKS-R023.2) the section digest
        // is a framed digest of the chunk digests — not the hash of any stored byte
        // string. Comparing the framed digest against sha256(bytes) refused every
        // chunked section as BODY_DIGEST_MISMATCH.
        let body_digest = Digest256::sha256(&wanted.body);
        let (component, disposition) =
            self.resolve_component(&wanted, prior, &digest, body_digest)?;
        self.pin_server(entry, &component);
        self.add_member(entry, &wanted, prior, &component, &digest, body_digest)?;
        self.records.push(PackEntryRecord {
            uri: entry.uri.clone(),
            kind: entry.kind,
            entry_digest: digest,
            disposition,
            component_id: component.component_id,
            entry_revision: component.entry_revision,
            definition_digest: component.definition_digest,
        });
        Ok(())
    }

    fn resolve_component(
        &mut self,
        wanted: &Desired,
        prior: Option<&ConnectorPackMemberRow>,
        digest: &Digest256,
        body_digest: Digest256,
    ) -> Result<(AgentComponentEntry, PackDisposition), String> {
        let current = self
            .store
            .current_component(&self.request.context.tenant_id, &wanted.component_id)?;
        let unchanged = prior.is_some_and(|member| {
            member.entry_digest == *digest && member.lifecycle == AgentLibraryLifecycle::Published
        });
        if unchanged {
            let current = current.as_ref().ok_or_else(|| {
                "CORRUPT_CONNECTOR_PACK: member has no component revision".to_string()
            })?;
            if wanted.pins_match(current) {
                return Ok((current.clone(), PackDisposition::Unchanged));
            }
        }
        let revision = current.as_ref().map_or(1, |value| value.entry_revision + 1);
        let mutation = mutation_for(prior);
        let disposition = disposition_for(current.as_ref(), mutation);
        let component = AgentComponentEntry::create(
            wanted.draft.clone(),
            revision,
            AgentLibraryLifecycle::Published,
            current
                .as_ref()
                .map_or(self.request.context.created_at_ms, |value| {
                    value.created_at_ms
                }),
            self.request.context.created_at_ms,
        )?;
        self.components.push(ConnectorPackComponentCommit {
            expected_revision: current.as_ref().map_or(0, |value| value.entry_revision),
            kind: mutation,
            entry: component.clone(),
        });
        self.holder_specs
            .push((body_digest, component.component_id.clone(), revision));
        self.body_inputs.push((body_digest, wanted.body.clone()));
        Ok((component, disposition))
    }

    fn pin_server(&mut self, entry: &PackEntry, component: &AgentComponentEntry) {
        if entry.uri == self.request.index.server.uri {
            self.server_pin = Some(ComponentDependency {
                component_id: component.component_id.clone(),
                kind: component.kind,
                definition_digest: component.definition_digest.clone(),
            });
        }
    }

    fn add_member(
        &mut self,
        entry: &PackEntry,
        wanted: &Desired,
        prior: Option<&ConnectorPackMemberRow>,
        component: &AgentComponentEntry,
        digest: &Digest256,
        body_digest: Digest256,
    ) -> Result<(), String> {
        let prior_holder =
            prior.map(|member| (member.engine_manifest_digest.clone(), member.body_length));
        let (schema_mappings, relationship_mappings) =
            declaration_projections(entry, &wanted.body, &self.relations)?;
        let mut source_registrations =
            declared_sources(entry, &wanted.body, &self.request.index.connector)?;
        preserve_source_approvals(&mut source_registrations, prior, body_digest);
        self.members.push(ConnectorPackMemberRow {
            uri: entry.uri.clone(),
            kind: entry.kind,
            entry_digest: *digest,
            component_id: component.component_id.clone(),
            entry_revision: component.entry_revision,
            definition_digest: component.definition_digest.clone(),
            lifecycle: component.lifecycle,
            body_sha256: body_digest,
            engine_manifest_digest: prior_holder
                .as_ref()
                .map_or_else(String::new, |value| value.0.clone()),
            body_length: prior_holder.map_or(0, |value| value.1),
            last_record_id: self.record_id.clone(),
            schema_mappings,
            relationship_mappings,
            source_registrations,
        });
        Ok(())
    }

    fn withdraw_absent(
        &mut self,
        prior: Vec<ConnectorPackMemberRow>,
        current: &[&PackEntry],
    ) -> Result<(), String> {
        let current_uris: BTreeSet<_> = current.iter().map(|entry| entry.uri.as_str()).collect();
        // A component this import already republishes under a new URI moved:
        // withdrawing it too would plan a second revision of the same component.
        let republished: BTreeSet<String> = self
            .components
            .iter()
            .map(|component| component.entry.component_id.clone())
            .collect();
        for old in prior {
            if current_uris.contains(old.uri.as_str()) {
                continue;
            }
            if old.lifecycle == AgentLibraryLifecycle::Published
                && republished.contains(&old.component_id)
            {
                self.add_moved_member(old)?;
            } else if old.lifecycle == AgentLibraryLifecycle::Published {
                self.withdraw_one(old)?;
            } else {
                let mut carried = old;
                carried.last_record_id = self.record_id.clone();
                self.members.push(carried);
            }
        }
        Ok(())
    }

    /// The old URI of a component this import republishes under a new URI. The
    /// URI is withdrawn; the component keeps the one revision the new URI plans,
    /// and the old row keeps the revision it last served.
    fn add_moved_member(&mut self, old: ConnectorPackMemberRow) -> Result<(), String> {
        let mut member = old.clone();
        member.lifecycle = old
            .lifecycle
            .apply(
                AgentLibraryEvent::Withdraw,
                &LifecycleFacts::of_component(&old.component_id),
            )
            .map_err(|refused| lifecycle_refusal_text(&refused))?;
        member.last_record_id = self.record_id.clone();
        self.members.push(member);
        self.records.push(PackEntryRecord {
            uri: old.uri,
            kind: old.kind,
            entry_digest: old.entry_digest,
            disposition: PackDisposition::Withdrawn,
            component_id: old.component_id,
            entry_revision: old.entry_revision,
            definition_digest: old.definition_digest,
        });
        Ok(())
    }

    fn withdraw_one(&mut self, old: ConnectorPackMemberRow) -> Result<(), String> {
        let current = self
            .store
            .current_component(&self.request.context.tenant_id, &old.component_id)?
            .ok_or_else(|| {
                "CORRUPT_CONNECTOR_PACK: member has no component revision".to_string()
            })?;
        let revision = current.entry_revision + 1;
        let lifecycle = current
            .lifecycle
            .apply(
                AgentLibraryEvent::Withdraw,
                &LifecycleFacts::of_component(&current.component_id),
            )
            .map_err(|refused| lifecycle_refusal_text(&refused))?;
        let withdrawn = AgentComponentEntry::create(
            current.as_draft(),
            revision,
            lifecycle,
            current.created_at_ms,
            self.request.context.created_at_ms,
        )?;
        self.components.push(ConnectorPackComponentCommit {
            expected_revision: current.entry_revision,
            kind: AgentComponentMutationKind::Withdraw,
            entry: withdrawn.clone(),
        });
        self.copy_withdrawn_body(&old, revision)?;
        self.add_withdrawn_member(old, withdrawn, revision);
        Ok(())
    }

    fn copy_withdrawn_body(
        &mut self,
        old: &ConnectorPackMemberRow,
        revision: u64,
    ) -> Result<(), String> {
        self.holder_specs
            .push((old.body_sha256, old.component_id.clone(), revision));
        let body = medulla_server_blob::blob::engine_bodies::read_engine_body(
            self.blob,
            &self.request.context.tenant_id,
            &old.engine_manifest_digest,
            old.body_sha256,
            old.body_length,
        )?;
        self.body_inputs.push((old.body_sha256, body));
        Ok(())
    }

    fn add_withdrawn_member(
        &mut self,
        old: ConnectorPackMemberRow,
        withdrawn: AgentComponentEntry,
        revision: u64,
    ) {
        let mut member = old.clone();
        member.entry_revision = revision;
        member.definition_digest = withdrawn.definition_digest.clone();
        member.lifecycle = withdrawn.lifecycle;
        member.last_record_id = self.record_id.clone();
        self.members.push(member);
        self.records.push(PackEntryRecord {
            uri: old.uri,
            kind: old.kind,
            entry_digest: old.entry_digest,
            disposition: PackDisposition::Withdrawn,
            component_id: old.component_id,
            entry_revision: revision,
            definition_digest: withdrawn.definition_digest,
        });
    }

    fn finish(
        mut self,
        mut warnings: Vec<PackWarning>,
        object_model_shape_digest: Option<Digest256>,
        seed: Option<medulla_catalog_types::connector_pack::SeedImportReceipt>,
        conformance: Option<medulla_catalog_types::connector_pack::skill_graph::ConformanceReport>,
        mut proof_justifications: Vec<
            medulla_catalog_types::connector_pack::PackProofJustification,
        >,
    ) -> Result<Prepared, String> {
        self.members.sort_by(|a, b| a.uri.cmp(&b.uri));
        self.records.sort_by(|a, b| a.uri.cmp(&b.uri));
        warnings.sort_by(|a, b| (a.uri.as_deref(), a.code).cmp(&(b.uri.as_deref(), b.code)));
        warnings.truncate(medulla_catalog_types::connector_pack::MAX_PACK_VIOLATIONS);
        // The receipt's bound, the same one the warnings carry (MEDULLA-
        // LEAN-JUSTIFICATION-R005): a pack larger than the bound cannot grow
        // the served receipt without bound.
        proof_justifications.truncate(medulla_catalog_types::connector_pack::MAX_PACK_VIOLATIONS);
        let record = import_record(
            self.request,
            self.importer,
            self.revision,
            self.record_id,
            ImportRecordParts {
                entries: self.records,
                warnings,
                server: self
                    .server_pin
                    .ok_or_else(|| "MALFORMED_INDEX: pack has no server".to_string())?,
                object_model_shape_digest,
                seed,
            },
        )?;
        let record_bytes =
            medulla_storage_layout::codec::encode_bounded(&record, "connector pack import record")?;
        if let Some(detail) = medulla_catalog_types::connector_pack::too_large(
            &self.request.index.connector,
            "import record",
            record_bytes.len() as u64,
            medulla_catalog_types::connector_pack::MAX_PACK_RECORD_BYTES as u64,
        ) {
            return rejected(
                self.request,
                vec![violation(PackViolationCode::PackTooLarge, None, &detail)],
            );
        }
        Ok(Prepared::Ready(Box::new(ReadyPlan {
            expected_head: self.request.expected_head.clone(),
            record,
            components: self.components,
            templates: self.templates,
            members: self.members,
            holder_specs: self.holder_specs,
            body_inputs: self.body_inputs,
            conformance,
            proof_justifications,
        })))
    }
}

/// Carry approval across a new pack head only when the source contract itself
/// is unchanged. Unrelated member updates must not silently suspend a live
/// source; changed body bytes or any source-contract field return it to held.
fn preserve_source_approvals(
    current: &mut [medulla_catalog_types::connector_pack::PackSourceRegistration],
    prior: Option<&ConnectorPackMemberRow>,
    body_sha256: Digest256,
) {
    let Some(prior) = prior else { return };
    if prior.lifecycle != medulla_agent_types::agent_library::AgentLibraryLifecycle::Published
        || prior.body_sha256 != body_sha256
    {
        return;
    }
    for registration in current {
        if let Some(previous) = prior
            .source_registrations
            .iter()
            .find(|previous| same_source_contract(previous, registration))
        {
            registration.approval = previous.approval;
        }
    }
}

fn same_source_contract(
    left: &medulla_catalog_types::connector_pack::PackSourceRegistration,
    right: &medulla_catalog_types::connector_pack::PackSourceRegistration,
) -> bool {
    left.connector == right.connector
        && left.contract_iri == right.contract_iri
        && left.resource_uri == right.resource_uri
        && left.source_kind == right.source_kind
        && left.class_iri == right.class_iri
        && left.source_id == right.source_id
        && left.operation == right.operation
        && left.entity == right.entity
        && left.key_field == right.key_field
}

fn pack_record_id(request: &ConnectorPackImportRequest, revision: u64) -> String {
    format!(
        "pack:{}:{}:{}",
        request.index.connector.as_str(),
        revision,
        &request.index.pack_digest.to_hex()[..16]
    )
}

fn mutation_for(prior: Option<&ConnectorPackMemberRow>) -> AgentComponentMutationKind {
    if prior.is_some_and(|member| member.lifecycle == AgentLibraryLifecycle::Withdrawn) {
        AgentComponentMutationKind::Republish
    } else {
        AgentComponentMutationKind::Publish
    }
}

fn disposition_for(
    current: Option<&AgentComponentEntry>,
    mutation: AgentComponentMutationKind,
) -> PackDisposition {
    match (current, mutation) {
        (_, AgentComponentMutationKind::Republish) => PackDisposition::Republished,
        (Some(_), _) => PackDisposition::Revised,
        (None, _) => PackDisposition::Published,
    }
}

type DeclarationProjections = (
    Option<BTreeMap<String, medulla_catalog_types::connector_pack::ConnectorSchemaMapping>>,
    Option<BTreeMap<String, medulla_catalog_types::connector_pack::ConnectorRelationshipMapping>>,
);

fn declaration_projections(
    entry: &PackEntry,
    body: &[u8],
    relations: &BTreeMap<
        String,
        medulla_catalog_types::connector_pack::ConnectorRelationshipMapping,
    >,
) -> Result<DeclarationProjections, String> {
    if entry.kind != PackEntryKind::Resource || entry.uri != CONNECTOR_DECLARATION_URI {
        return Ok((None, None));
    }
    let schemas = decode_schema_mappings(body)
        .map_err(|error| format!("MALFORMED_BODY: declaration {}: {error}", entry.uri))?;
    Ok((Some(schemas), Some(relations.clone())))
}

/// The relations the pack's live ontology entries declare as object properties.
fn declared_relations(
    all: &[&PackEntry],
    desired: &BTreeMap<String, Desired>,
) -> BTreeMap<String, medulla_catalog_types::connector_pack::ConnectorRelationshipMapping> {
    let documents: Vec<&str> = all
        .iter()
        .filter(|entry| entry.kind == PackEntryKind::Ontology)
        .filter_map(|entry| desired.get(&entry.uri))
        .filter_map(|wanted| std::str::from_utf8(&wanted.body).ok())
        .collect();
    decode_relationship_mappings(&documents)
}

/// What one pack import record carries beyond its request, revision and id.
struct ImportRecordParts {
    entries: Vec<PackEntryRecord>,
    warnings: Vec<PackWarning>,
    server: ComponentDependency,
    object_model_shape_digest: Option<Digest256>,
    seed: Option<medulla_catalog_types::connector_pack::SeedImportReceipt>,
}

fn import_record(
    request: &ConnectorPackImportRequest,
    importer: &str,
    revision: u64,
    record_id: String,
    parts: ImportRecordParts,
) -> Result<PackImportRecord, String> {
    let ImportRecordParts {
        entries,
        warnings,
        server,
        object_model_shape_digest,
        seed,
    } = parts;
    Ok(PackImportRecord {
        schema_version: PACK_IMPORT_RECORD_SCHEMA_VERSION,
        tenant_id: request.context.tenant_id.clone(),
        connector: request.index.connector.clone(),
        binding_revision: revision,
        record_id,
        pack_digest: request.index.pack_digest,
        content_digest: medulla_catalog_types::connector_pack::digest::pack_content_digest(
            &request.index,
        )?,
        catalog: request.index.catalog.clone(),
        previous_pack_digest: request.expected_head.as_ref().map(|head| head.pack_digest),
        server: PackServerRecord {
            name: request.index.server.name.clone(),
            contract_version: request.index.server.annotations.contract_version.clone(),
            package_version: request.index.server_package_version.clone(),
            component: server,
        },
        producer: request.index.producer.clone(),
        archive: PackArchiveFacts {
            length: request.index.archive.length,
            sha256: request.index.archive.sha256,
        },
        importer: importer.to_string(),
        committed_at_ms: request.context.created_at_ms,
        projection: projection_for(&entries),
        pages: medulla_catalog_types::connector_pack::paginate(entries)?,
        warnings: BoundedVec::new(warnings)?,
        object_model_shape_digest,
        seed,
    })
}

/// A pack projects into its graph only when it publishes schema: with no live
/// ontology or shapes entry there is nothing to project, and the head is
/// visible as soon as it commits.
fn projection_for(entries: &[PackEntryRecord]) -> PackProjectionState {
    let projects = entries.iter().any(|entry| {
        matches!(
            entry.kind,
            PackEntryKind::Ontology
                | PackEntryKind::Shapes
                | PackEntryKind::Crosswalk
                | PackEntryKind::SeedPart
                | PackEntryKind::ExternalSchema
        ) && entry.disposition != PackDisposition::Withdrawn
    });
    if projects {
        PackProjectionState::Pending
    } else {
        PackProjectionState::None
    }
}

fn rejected(
    request: &ConnectorPackImportRequest,
    mut violations: Vec<PackViolation>,
) -> Result<Prepared, String> {
    violations.sort_by(|a, b| (a.uri.as_deref(), a.code).cmp(&(b.uri.as_deref(), b.code)));
    let exhausted = violations.len() > medulla_catalog_types::connector_pack::MAX_PACK_VIOLATIONS;
    violations.truncate(medulla_catalog_types::connector_pack::MAX_PACK_VIOLATIONS);
    Ok(Prepared::Rejected(PackImportResult::Rejected {
        pack_digest: Some(request.index.pack_digest),
        violations: BoundedVec::new(violations)?,
        budget_exhausted: exhausted,
        held: None,
    }))
}

/// The same admitted ontology bytes already validated by the pack pipeline.
fn declared_sources(
    entry: &PackEntry,
    body: &[u8],
    connector: &medulla_method_contract::contract::ResourceId,
) -> Result<Vec<medulla_catalog_types::connector_pack::PackSourceRegistration>, String> {
    if entry.kind == PackEntryKind::Resource && entry.uri.starts_with("contract://") {
        if entry.uri != format!("contract://{}", connector.as_str())
            || entry.media_type != "text/turtle"
        {
            return Err("MALFORMED_BODY: connector contract identity or media type differs".into());
        }
    } else if entry.kind != PackEntryKind::Ontology {
        return Ok(Vec::new());
    }
    #[cfg(feature = "rdf")]
    {
        let text = std::str::from_utf8(body)
            .map_err(|_| "MALFORMED_BODY: ontology is not UTF-8".to_string())?;
        medulla_rdf_update::pack::sources::declared_sources(connector, &entry.uri, text)
    }
    #[cfg(not(feature = "rdf"))]
    {
        let _ = (body, connector);
        Ok(Vec::new())
    }
}
