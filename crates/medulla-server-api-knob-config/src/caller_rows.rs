//! The rows a write statement sees and changes (MEDULLA-IDENTITY-R760.9).
//!
//! A write statement, in any language, reads before it writes: a `WHERE`, a `MATCH`, a constraint
//! check, a count. [`CallerRows`] is the one place that decides what it reads and what of its
//! result reaches the graph. The statement runs on a detached copy that holds only the rows its
//! verified caller could read, and the row difference it leaves there is judged by the row rule
//! of a direct node write ([`RowWriter`]) before it is applied to the complete image.

use std::cell::OnceCell;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::mutation_batch::identity_metadata;
use crate::violation_rows::{is_record, ViolationLog};
use medulla_capabilities::rows::{method_rows, RowsOf};
use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_catalog_types::fleet_catalog::registry_record_fields;
use medulla_graph_core::graph::{edge_endpoint_not_found, GraphCore, GraphSnapshot, StoredRow};
use medulla_graph_core::rls::{carry_access, Reader, ACCESS_KEYS};
use medulla_graph_core::rls::{
    markings_of_scopes, required_markings, source_access, RequiredMarkings, HELD_KEYS,
    MARKINGS_KEY, SOURCE_ACCESS_MARKINGS_KEY,
};
use medulla_graph_core::rls::{AUTHOR_KIND_KEY, ENGINE_RECORD_KEY};
use medulla_graph_core::row_markings::{missing_markings, piece_of};
use medulla_isolation::isolation::row_write::{RowRight, WriteShape};
use medulla_isolation::isolation::steward_rows::{stewarded_assets, writes_only_approval_fields};
use medulla_isolation::isolation::IsolationLayer;
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_kernel::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use medulla_protocol_types::protocol::Method;
use medulla_query_types::wire::BatchOperation;
use medulla_row_guards::authority_guard::{
    forges_the_engine_mark, is_conversation_of_others, keep_stored_access,
    refuse_authority_forgery, refuse_forged_schedule, refuse_forged_stamps,
    refuse_server_registration, WriteCaller, THREAD_ID_PREFIX,
};
use medulla_row_guards::governance_guard::{refuse_changed_markings, refuse_unregistered_markings};
use medulla_row_guards::sealed_guard::{written_nodes, StoredNodeRows};
use medulla_types::msgpack::decode_edge_relationship;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use medulla_work_types::memory::{MemoryAuthorKind, MemoryRelation};
use parking_lot::Mutex;
use serde_json::{Map, Value};

use crate::carrier::GraphReadAuthority;

/// The id prefix of the row that counts the memory a tenant uses.
pub(crate) const USAGE_COUNTER_PREFIX: &str = "memory-quota:";

/// The id prefix of the marker node every RDF load writes; the graph name follows it.
const GRAPH_MARKER_PREFIX: &str = "__named_graph__:";

/// The rows of the engine itself a write may touch.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EngineRows {
    /// None: every row is judged.
    Nothing,
    /// The records the method keeps, which name no owner, no marking and no other tenant.
    Records,
    /// The row that counts the memory the writer's tenant uses.
    UsageCounter,
    /// The records of the writer's tenant that name no owner.
    TenantRecords,
    /// The rows of the domain packs of the writer's tenant.
    PackRecords,
    /// As [`Self::TenantRecords`], and those under a reserved finance id.
    FinanceRecords,
    /// As [`Self::Records`], and the rows of the queues and streams.
    QueueRows,
}

/// The stewardship assignments of the graph, as stored.
pub(crate) fn stored_assignments(core: &GraphCore) -> Vec<Vec<u8>> {
    crate::rights_rows::rows_of_label(core, ASSIGNMENT_LABEL)
        .into_iter()
        .map(|(_, blob)| blob)
        .collect()
}

/// The verified writer of node rows, and the rule every row it writes is judged by
/// (MEDULLA-IDENTITY-R760.4, R760.5, R760.6).
#[derive(Clone, Copy)]
pub struct RowWriter<'a> {
    /// The isolation state that holds the identities, roles and groups.
    pub isolation: &'a IsolationLayer,
    /// The verified agent id.
    pub agent: &'a str,
    /// The persistence id of the principal the agent acts for; `None` where it is not in hand.
    pub principal: Option<&'a str>,
    /// The verified tenant, raw or as its opaque scope.
    pub tenant: &'a str,
    /// The verified scopes, which name the markings the writer holds. Empty holds none.
    pub scopes: &'a [String],
    /// Whether the request belongs to a run of an agent that acts for the principal.
    pub in_agent_run: bool,
    /// Who writes, for the rows kept for one agent. An unknown writer finds none of them.
    pub reader: &'a Reader,
}

impl RowWriter<'_> {
    /// Whether this write is the synchronization of a source over a record it brought in itself:
    /// `System`, or the identity the record or its owner names. Whoever else ingests is judged
    /// like any writer.
    fn follows_the_source(&self, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::SourceSync)
            && (self.isolation.is_system(self.agent)
                || crate::mutation_batch::node_stamp::row_owned_by(stored, self.agent)
                || medulla_row_guards::ingest_rows::brought_in_by(stored).as_deref()
                    == Some(self.agent))
    }

    /// Whether the writer is `System` or holds the governance admin capability.
    pub fn privileged(&self) -> bool {
        self.isolation.is_system(self.agent) || self.isolation.has_admin_capability(self.agent)
    }

    /// Refuse a node write that forges authority or changes a node the writer cannot see. A
    /// hidden node answers exactly as an absent one.
    pub fn refuse(&self, core: &GraphCore, method: &Method) -> Result<(), String> {
        self.refuse_keeping(core, method, EngineRows::Nothing)
    }

    /// [`refuse`](Self::refuse) for a method that keeps `kept`.
    pub fn refuse_keeping(
        &self,
        core: &GraphCore,
        method: &Method,
        kept: EngineRows,
    ) -> Result<(), String> {
        self.refuse_with(core, method, kept, false)
    }

    /// [`refuse_keeping`](Self::refuse_keeping) for a method that is admitted after this
    /// judgement: a typed record of principal metadata may still lack its stamps
    /// (MEDULLA-IDENTITY-R023.18). Every other way must bring the finished record.
    pub fn refuse_before_admission(
        &self,
        core: &GraphCore,
        method: &Method,
        kept: EngineRows,
    ) -> Result<(), String> {
        self.refuse_with(core, method, kept, true)
    }

    fn refuse_with(
        &self,
        core: &GraphCore,
        method: &Method,
        kept: EngineRows,
        admission_follows: bool,
    ) -> Result<(), String> {
        crate::media_rows::refuse_named_media_rows(method)?;
        self.refuse_replaced_vectors(method)?;
        let mut reader = RowReader::keeping(self, core, kept);
        reader.privileged |= crate::judged_dashboard::is_its_write(core, method);
        if !reader.privileged {
            refuse_engine_ids(method, kept)?;
            self.refuse_unprivileged(&reader, method, admission_follows)?;
        } else if let Some(id) = edge_ends(&reader, method)?.first() {
            return Err(absent(id));
        }
        self.refuse_marked(&reader, method)?;
        self.refuse_unregistered(&reader, method, &|node| core.has_node(node))?;
        // Judged last, so it tells nothing of a row the writer cannot see.
        self.refuse_work_of_the_person(core, method)
    }

    /// Only an administrator takes the vectors of a graph out to declare another space
    /// (MEDULLA-FEDERATED-QUERY-R039.1.9).
    fn refuse_replaced_vectors(&self, method: &Method) -> Result<(), String> {
        let replaces = matches!(
            method,
            Method::DeclareEmbeddingSpace {
                replace_vectors: true,
                ..
            }
        );
        if replaces
            && !(self.privileged()
                && crate::authority_context::scopes_of_administrator(self.scopes))
        {
            return Err(
                "ACCESS_DENIED: only an administrator replaces the embedding space of a graph \
                 that holds vectors"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Refuse the write of a run that changes, removes or embeds a memory its person wrote or
    /// supports with one, or a link of it (MEDULLA-DECISION-ENGINE-R651.14). The two methods that
    /// age and strengthen a memory compute its new values themselves.
    fn refuse_work_of_the_person(&self, core: &GraphCore, method: &Method) -> Result<(), String> {
        if !self.in_agent_run || ages_memories(method) {
            return Ok(());
        }
        if let Method::Batch { operations } = method {
            for operation in operations {
                self.refuse_work_of_the_person(core, &Method::from(operation))?;
            }
        }
        let written = written_nodes(method)?.into_iter().map(|(id, _)| id);
        let embedded = match method_rows(method)? {
            RowsOf::Known(rows) => rows.embeddings,
            _ => BTreeSet::new(),
        };
        for id in written.chain(embedded).chain(edge_sources(method)?) {
            self.refuse_change_of_the_person(core, &id)?;
        }
        Ok(())
    }

    /// Refuse the change of the stored row `id` by a run when its person answers for it.
    fn refuse_change_of_the_person(&self, core: &GraphCore, id: &str) -> Result<(), String> {
        if self.in_agent_run && person_answers_for(core, id) {
            return Err(format!(
                "ACCESS_DENIED: the person wrote or supports the memory '{id}'; a run of an agent \
                 does not change it"
            ));
        }
        Ok(())
    }

    /// Refuse the removal of all rows of a graph by a run while it holds a memory of its person.
    fn refuse_removal_of_the_person(&self, core: &GraphCore) -> Result<(), String> {
        if self.in_agent_run && core.node_ids().iter().any(|id| person_wrote(core, id)) {
            return Err(
                "ACCESS_DENIED: the graph holds memories a person wrote; a run of an agent does \
                 not remove them"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Refuse a marking nobody registered, by `registered` or by a row the writer cannot read.
    fn refuse_unregistered(
        &self,
        reader: &RowReader<'_>,
        method: &Method,
        registered: &dyn Fn(&str) -> bool,
    ) -> Result<(), String> {
        if stamps_a_claim(method) {
            return Ok(());
        }
        if let Method::Batch { operations } = method {
            for operation in operations {
                self.refuse_unregistered(reader, &Method::from(operation), registered)?;
            }
        }
        let rows = reader.core as &dyn StoredNodeRows;
        refuse_unregistered_markings(method, rows, &|node| {
            registered(node) && !reader.hides(node)
        })
    }

    /// Refuse a write to a row whose markings the writer lacks, and a change of the markings of a
    /// stored row (MEDULLA-IDENTITY-R944). It holds for every writer, `System` and an
    /// administrator included; such a row answers as an absent one.
    fn refuse_marked(&self, reader: &RowReader<'_>, method: &Method) -> Result<(), String> {
        let core = reader.core;
        if let Method::Batch { operations } = method {
            for operation in operations {
                self.refuse_marked(reader, &Method::from(operation))?;
            }
        }
        if stamps_a_claim(method) {
            return Ok(());
        }
        if matches!(method, Method::ClearGraph) {
            return self.refuse_marked_removal(reader);
        }
        let withheld = |id: &str| -> Result<bool, String> {
            Ok(core
                .stored(id)?
                .is_some_and(|stored| reader.withholds(&stored)))
        };
        for (id, _) in written_nodes(method)? {
            if withheld(&id)? {
                return Err(absent(&id));
            }
        }
        if let RowsOf::Known(rows) = method_rows(method)? {
            for id in &rows.embeddings {
                if withheld(id)? {
                    return Err(absent(id));
                }
            }
        }
        let keys = |stored: &[u8]| guarded_keys(self.follows_the_source(stored));
        // A row without an owner is the engine's, so `System` marks it.
        refuse_changed_markings(method, core as &dyn StoredNodeRows, &keys, &|stored| {
            crate::mutation_batch::node_stamp::row_owned_by(stored, self.agent)
                || (self.isolation.is_system(self.agent) && !names_an_owner(stored))
        })
    }

    fn refuse_unprivileged(
        &self,
        reader: &RowReader<'_>,
        method: &Method,
        admission_follows: bool,
    ) -> Result<(), String> {
        let (core, caller) = (reader.core, self.agent);
        let assignments = || stored_assignments(core);
        reader.refuse_links_of_read_rows(method)?;
        if let Some(id) = edge_ends(reader, method)?.first() {
            return Err(absent(id));
        }
        refuse_marked_edge(method)?;
        let rows = method_rows(method)?;
        let removes =
            |id: &String| matches!(&rows, RowsOf::Known(rows) if rows.deletes.contains(id));
        // `written_nodes` leaves out a create that replaces no stored row.
        if let Method::CreateNodeIfAbsent { node_id, .. } = method {
            refuse_reserved_id(node_id, reader.kept)?;
        }
        for (node_id, fields) in written_nodes(method)? {
            refuse_reserved_id(&node_id, reader.kept)?;
            let Some(stored) = core.stored(&node_id)? else {
                continue;
            };
            let names: Vec<&str> = fields.iter().flatten().map(String::as_str).collect();
            let shape = match &fields {
                Some(_) => WriteShape::Fields(&names),
                None if removes(&node_id) => WriteShape::Removal,
                None => WriteShape::Whole,
            };
            // The supplier captures only the shared core reference, so it is Copy:
            // passing it by value copies it, and the steward rule's capture plus
            // the next iteration still see `assignments`.
            let right = self
                .isolation
                .row_right(caller, &node_id, &stored, shape, assignments);
            // Judged here too, before a later rule can tell what the row holds.
            let keeps = reader.synchronizes(&node_id, &stored)
                || reader.counts(&node_id, &stored)
                || reader.keeps_tenant_record(&stored)
                || reader.keeps_participants(&stored);
            // The review of a claim is the work of the asset's steward, whoever owns the asset.
            let stamps = stamps_a_claim(method);
            let keeps = keeps || (stamps && reader.stewards(&node_id));
            // The registry has judged the caller itself; its tenant and markings are judged here.
            let keeps = keeps
                || fields
                    .as_ref()
                    .is_some_and(|fields| is_a_registry_write(&node_id, &stored, fields));
            let sees = keeps || right != RowRight::Hidden;
            let withheld = reader.withholds(&stored) && !stamps;
            let refused_by_source = reader.source_verdict(&stored) == Some(false);
            if !sees || withheld || refused_by_source || !reader.tenant_admits(&stored) {
                // MEDULLA-IDENTITY-R760.3: the maintenance principal's writes outside its own
                // rows are refused ACCESS_DENIED, not as hidden nodes: housekeeping never
                // writes a user row, and the refusal says so.
                if medulla_isolation::isolation::maintenance::is_maintenance(caller) {
                    return Err(format!(
                        "ACCESS_DENIED: engine:maintenance may not write the row '{node_id}'"
                    ));
                }
                return Err(absent(&node_id));
            }
            let keeps = keeps
                || if matches!(shape, WriteShape::Removal) {
                    ends_a_wait(&node_id)
                } else {
                    changes_a_judged_record(&node_id)
                };
            if !keeps && right == RowRight::Reads {
                return Err(shared_for_reading(&node_id));
            }
        }
        self.refuse_domain_of_others(reader, method)?;
        if let Method::Batch { operations } = method {
            for operation in operations {
                self.refuse_unprivileged(reader, &Method::from(operation), false)?;
            }
        }
        match rows {
            RowsOf::Known(rows) => {
                for id in &rows.embeddings {
                    if reader.hides(id) {
                        return Err(absent(id));
                    }
                    reader.refuse_reading_only(id)?;
                }
            }
            RowsOf::NotKnownBeforehand | RowsOf::EngineRecords => {}
            RowsOf::Unclassified => {
                return Err(format!(
                    "ACCESS_DENIED: the rows '{}' writes are not stated",
                    method.tag_name()
                ));
            }
        }
        // Judged after the hidden-node rule, so a node the caller cannot see answers as absent.
        // The operations of a batch are judged one by one above, each by its own kind.
        let typed = matches!(
            method,
            Method::AddNode { .. }
                | Method::CreateNodeIfAbsent { .. }
                | Method::TxnAddNode { .. }
                | Method::Batch { .. }
        );
        self.refuse_forged_access(core, method, &|row| {
            typed
                && (self.owns_record(row)
                    || (admission_follows && identity_metadata::is_unadmitted(row)))
        })
    }

    /// Refuse a node write that names an owner or a tenant other than the writer's on a new row
    /// (MEDULLA-IDENTITY-R760.6), or changes what gives access to a stored one (R760.4).
    /// `own_metadata` says which record of principal metadata is one of the writer.
    fn refuse_forged_access(
        &self,
        core: &GraphCore,
        method: &Method,
        own_metadata: &dyn Fn(&Map<String, Value>) -> bool,
    ) -> Result<(), String> {
        let rows = core as &dyn StoredNodeRows;
        let steward_may_change = |node_id: &str, keys: &[&str]| {
            writes_only_approval_fields(keys.iter().copied())
                && stewarded_assets(
                    self.agent,
                    stored_assignments(core).iter().map(Vec::as_slice),
                )
                .contains(node_id)
        };
        refuse_forged_stamps(method, rows, self.agent, self.tenant, false)?;
        refuse_forged_schedule(method, rows, self.agent, self.principal, self.tenant)?;
        refuse_authority_forgery(
            method,
            rows,
            WriteCaller {
                agent_id: self.agent,
                principal: self.principal,
                privileged: false,
                steward_may_change: &steward_may_change,
                own_metadata,
            },
        )
    }

    /// Refuse a write that puts a row of somebody else into a business domain, or takes it out of
    /// one (MEDULLA-TYPED-PACKS-R802.11): the domain names who reviews the row. Its owner writes
    /// the edge, and the synchronization of a source for a row it brought in.
    fn refuse_domain_of_others(
        &self,
        reader: &RowReader<'_>,
        method: &Method,
    ) -> Result<(), String> {
        // A domain the writer cannot read is refused as an absent row.
        if matches!(method, Method::RemoveNode { node_id } if reader.hides(node_id)) {
            return Ok(());
        }
        for source in medulla_row_guards::domain_guard::sources_judged(reader.core, method)? {
            let Some(stored) = reader.core.stored(&source)? else {
                continue;
            };
            if medulla_row_guards::authority_guard::row_owned_by(&stored, self.agent)
                || self.follows_the_source(&stored)
            {
                continue;
            }
            // Who removes a domain is not told of a member it cannot read.
            if reader.hides(&source) && !matches!(method, Method::RemoveNode { .. }) {
                return Err(absent(&source));
            }
            return Err(
                "ACCESS_DENIED: the business domain of a row names who reviews it: only the owner \
                 of the row or an administrator changes it"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Whether `row` is a record of principal metadata as the admission stamps it for the writer.
    fn owns_record(&self, row: &Map<String, Value>) -> bool {
        self.principal
            .into_iter()
            .chain([self.agent])
            .any(|who| identity_metadata::is_record_of(row, who, self.tenant))
    }

    /// Whether the writer may read the row `id`; an absent row hides nothing.
    pub fn reads_row(&self, core: &GraphCore, id: &str) -> bool {
        !RowReader::new(self, core).hides(id)
    }

    /// Whether an answer to the writer may tell of the row `id`: it reads the row as a person, or
    /// brought it in itself. No exception for the work of an operation counts, neither for the
    /// records the engine keeps nor for a row every ingest may replace. An absent row tells
    /// nothing. A `privileged` writer is told of every row but one whose markings it lacks.
    pub fn may_be_told_of(&self, core: &GraphCore, id: &str) -> bool {
        let reader = RowReader::new(self, core);
        core.get_node_properties(id).is_some_and(|stored| {
            !reader.withholds(&stored)
                && (reader.privileged
                    || (reader.tenant_admits(&stored)
                        && (self.follows_the_source(&stored)
                            || reader.source_verdict(&stored).unwrap_or_else(|| {
                                self.isolation.writer_sees_row(
                                    self.agent,
                                    id,
                                    &stored,
                                    WriteShape::Fields(&[]),
                                    Vec::<Vec<u8>>::new,
                                ) || reader.stewards(id)
                            }))))
        })
    }

    /// `method` with every row it names that the writer cannot read, an end of an edge included,
    /// replaced by an id the graph does not hold, so the write answers and does exactly what it
    /// does for a missing row.
    pub fn with_readable_ends(&self, core: &GraphCore, method: Method) -> Result<Method, String> {
        let mut reader = RowReader::new(self, core);
        reader.privileged |= crate::judged_dashboard::is_its_write(core, &method);
        let method = if reader.privileged {
            method
        } else {
            self.with_stored_access(core, method)?
        };
        reader.refuse_links_of_read_rows(&method)?;
        let unseen = edge_ends(&reader, &method)?;
        let method = replace_ends(method, |id| {
            if unseen.contains(&id) {
                missing_id(core, &id)
            } else {
                id
            }
        })?;
        // A steward decides about markings it may not hold, so the asset it stamps stays named.
        // So does the record an operation of the server registry writes.
        let named = stamped_asset(&method).or_else(|| registry_record(core, &method));
        let method = replace_rows(method, |id| {
            if named.as_ref() != Some(&id) && reader.hides(&id) {
                missing_id(core, &id)
            } else {
                id
            }
        });
        Ok(replace_message(method, |queue, id| {
            if core.has_node(&id) && !reader.admits_message(queue, &id) {
                missing_id(core, &id)
            } else {
                id
            }
        }))
    }

    /// `method` with the stored owner and visibility of every row of somebody else it writes
    /// ([`keep_stored_access`]). The row rules judge the result against the rows as they stand at
    /// the commit, so a key that changed since is refused.
    fn with_stored_access(&self, core: &GraphCore, mut method: Method) -> Result<Method, String> {
        let keep = |id: &str, row: &mut Row, replaces: bool| -> Result<bool, String> {
            Ok(core
                .stored(id)?
                .is_some_and(|stored| keep_stored_access(&stored, row, self.agent, replaces)))
        };
        match &mut method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => {
                if let Some(mut row) = decode(properties_msgpack) {
                    if keep(node_id, &mut row, true)? {
                        *properties_msgpack = encode(row)?;
                    }
                }
            }
            Method::BatchUpdate { operations_msgpack } => {
                let Ok(mut operations) = batch_operations(operations_msgpack) else {
                    // The apply refuses a batch that does not decode.
                    return Ok(method);
                };
                let mut changed = false;
                for operation in &mut operations {
                    let replaces = match operation.get("op").and_then(Value::as_str) {
                        Some("add_node") => true,
                        Some("upsert_node") => false,
                        _ => continue,
                    };
                    let Some(id) = operation.get("id").and_then(Value::as_str) else {
                        continue;
                    };
                    let id = id.to_owned();
                    if let Some(Value::Object(row)) = operation.get_mut("properties") {
                        changed |= keep(&id, row, replaces)?;
                    }
                }
                if changed {
                    *operations_msgpack =
                        rmp_serde::to_vec_named(&operations).map_err(|error| error.to_string())?;
                }
            }
            _ => {}
        }
        Ok(method)
    }

    /// The pending rows of `label` a claim of this writer passes over: the ones it does not see
    /// or only reads. `first` ends the search at
    /// the row a single claim takes; a batch may take more than one.
    pub fn unclaimable(&self, core: &GraphCore, label: &str, first: bool) -> Vec<String> {
        let mut hidden = Vec::new();
        let reader = RowReader::new(self, core);
        for id in core.pending_rows(label) {
            if reader.hides(&id) || reader.only_reads(&id) {
                hidden.push(id);
            } else if first {
                break;
            }
        }
        hidden
    }

    /// Refuse the row difference `operations` of a write when it changes or removes a row of
    /// `stored` the writer cannot read. `kept` admits the rows of the engine the method keeps.
    /// This is the second judgement of a staged write; it holds for every method, whatever its
    /// rows are stated to be.
    pub fn refuse_changed_rows(
        &self,
        stored: &GraphCore,
        operations: &[Method],
        kept: EngineRows,
    ) -> Result<(), String> {
        let mut reader = RowReader::keeping(self, stored, kept);
        reader.privileged |= !operations.is_empty()
            && operations
                .iter()
                .all(|operation| crate::judged_dashboard::is_its_write(stored, operation));
        if !reader.privileged {
            refuse_log_changes(stored, operations)?;
        }
        let removed: BTreeSet<&String> = operations
            .iter()
            .filter_map(|operation| match operation {
                Method::RemoveNode { node_id } => Some(node_id),
                _ => None,
            })
            .collect();
        for operation in operations {
            if !reader.privileged {
                self.refuse_domain_of_others(&reader, operation)?;
            }
            for (source, target) in edges_of(operation)? {
                self.refuse_change_of_the_person(stored, &source)?;
                // The links to a row end with it, whoever wrote them.
                if !reader.privileged && !removed.contains(&target) {
                    reader.refuse_reading_only(&source)?;
                }
            }
            let (id, written) = match operation {
                Method::AddNode {
                    node_id,
                    properties_msgpack,
                } => (node_id, Some(properties_msgpack.as_slice())),
                Method::RemoveNode { node_id } | Method::AddEmbedding { node_id, .. } => {
                    (node_id, None)
                }
                _ => continue,
            };
            // Of a row that is no property map nobody can say whose it is or which markings it has.
            // Only the media runtime stores such rows, and it alone writes them.
            if !crate::media_rows::is_media_row(id)
                && written.is_some_and(|row| decode(row).is_none())
            {
                return Err(format!(
                    "INVALID_ARGUMENT: the properties of node '{id}' are not a property map"
                ));
            }
            let before = stored.stored(id)?;
            // The stamp of a promoted claim arrives here as the whole row.
            let stamp = |before: &Vec<u8>| is_a_claim_stamp(before, written);
            if before.is_some() && !before.as_ref().is_some_and(stamp) {
                self.refuse_marked(&reader, operation)?;
            }
            // A record is judged above, as one change of the log.
            if reader.privileged || is_record(id) {
                self.refuse_change_of_the_person(stored, id)?;
                continue;
            }
            refuse_reserved_id(id, kept)?;
            if written.is_some_and(|row| forges_the_engine_mark(before.as_deref(), row)) {
                return Err(format!(
                    "ACCESS_DENIED: only the operation that keeps the row '{id}' marks it as a \
                     record of the engine"
                ));
            }
            if let Some(tenant) = id.strip_prefix(USAGE_COUNTER_PREFIX) {
                let counted = moves_memory_of(tenant, operations)
                    && match (&before, written) {
                        _ if kept == EngineRows::UsageCounter => {
                            tenant == self.tenant && written.is_some()
                        }
                        (Some(before), Some(written)) => {
                            changed_fields(before, written) == ["bytes"]
                        }
                        _ => false,
                    };
                if !counted {
                    return Err(absent(id));
                }
                continue;
            }
            if matches!(kept, EngineRows::Records | EngineRows::QueueRows)
                && before
                    .as_deref()
                    .is_none_or(|row| reader.is_of_the_engine(row))
            {
                // No record of the engine is the registration of a server, whoever chose its id.
                refuse_server_registration(operation, stored, self.agent)?;
                continue;
            }
            // An operation that keeps the records of a tenant changes one into one of its kind: a
            // pack a row of the same pack, the edit machine an edit.
            let keeps = |before: &[u8]| {
                let kind = |row: &[u8]| {
                    let row = decode(row)?;
                    let kind = KIND_KEYS.map(|key| row.get(key).cloned());
                    kind.iter().any(Option::is_some).then_some(kind)
                };
                reader.keeps_tenant_record(before)
                    && written.is_some_and(|row| kind(row).is_some() && kind(row) == kind(before))
            };
            if let Some(before) = before.as_deref().filter(|before| !keeps(before)) {
                let removes = matches!(operation, Method::RemoveNode { .. });
                match self.right_to_change(&reader, id, before, written, removes) {
                    RowRight::Writes => {}
                    RowRight::Reads => return Err(shared_for_reading(id)),
                    RowRight::Hidden => return Err(absent(id)),
                }
                if written.is_some_and(|row| self.gives_a_right_to_write(before, row)) {
                    return Err(
                        "ACCESS_DENIED: only the owner of a row or an administrator shares it \
                         for writing"
                            .to_string(),
                    );
                }
            }
            self.refuse_forged_access(stored, operation, &|row| self.owns_record(row))?;
            self.refuse_change_of_the_person(stored, id)?;
        }
        Ok(())
    }

    /// Whether `written` gives a name a right to change the row that `before` does not give it,
    /// though the row is not the writer's.
    fn gives_a_right_to_write(&self, before: &[u8], written: &[u8]) -> bool {
        use medulla_graph_core::rls::{named_readers, GrantRight, EVERY_READER, RLS_GRANTS_KEY};
        if crate::mutation_batch::node_stamp::row_owned_by(before, self.agent) {
            return false;
        }
        let (Some(before), Some(written)) = (decode(before), decode(written)) else {
            return false;
        };
        named_readers(written.get(RLS_GRANTS_KEY))
            .unwrap_or_else(|| vec![EVERY_READER.to_string()])
            .iter()
            .any(|name| GrantRight::of(&written, name) > GrantRight::of(&before, name))
    }

    /// What the writer may do with the stored row `before`: turn it into `written`, write its
    /// vector, or remove it.
    fn right_to_change(
        &self,
        reader: &RowReader<'_>,
        id: &str,
        before: &[u8],
        written: Option<&[u8]>,
        removes: bool,
    ) -> RowRight {
        let names = written.map(|written| changed_fields(before, written));
        let names: Option<Vec<&str>> = names
            .as_ref()
            .map(|names| names.iter().map(String::as_str).collect());
        let shape = match &names {
            Some(names) => WriteShape::Fields(names),
            None if removes => WriteShape::Removal,
            None => WriteShape::Whole,
        };
        let right = self.isolation.row_right(self.agent, id, before, shape, || {
            stored_assignments(reader.core)
        });
        let keeps = (is_a_claim_stamp(before, written) && reader.stewards(id))
            || written
                .is_some_and(|row| is_a_registry_write(id, before, &changed_fields(before, row)));
        if reader.source_verdict(before) == Some(false) || !reader.tenant_admits(before) {
            return RowRight::Hidden;
        }
        let judged = right == RowRight::Reads
            && if removes {
                ends_a_wait(id)
            } else {
                changes_a_judged_record(id)
            };
        if keeps || judged {
            RowRight::Writes
        } else {
            right
        }
    }

    /// Refuse the removal of the whole content of a graph that holds a row whose markings the
    /// writer lacks (MEDULLA-IDENTITY-R944). It holds for every writer. The refusal tells neither
    /// the rows nor their number.
    fn refuse_marked_removal(&self, reader: &RowReader<'_>) -> Result<(), String> {
        let rows = reader.core as &dyn StoredNodeRows;
        for id in reader.core.node_ids() {
            if rows
                .stored(&id)?
                .is_some_and(|stored| reader.withholds(&stored))
            {
                return Err(
                    "ACCESS_DENIED: the graph holds rows whose markings the writer does \
                            not hold, so it is neither cleared nor deleted"
                        .to_string(),
                );
            }
        }
        Ok(())
    }

    /// Admit the deletion of `graph`. As for [`Self::admit_clear`], a graph with rows of others is
    /// deleted by its owner or an administrator only (MEDULLA-IDENTITY-R760.46). Only `System` and
    /// an administrator delete a graph that holds a row whose marking they lack, so that a graph
    /// nobody can read any more can still be removed (MEDULLA-IDENTITY-R944).
    pub fn admit_delete(
        &self,
        core: &GraphCore,
        graph: &str,
        graph_owner: Option<&str>,
    ) -> Result<(), String> {
        self.refuse_removal_of_the_person(core)?;
        if self.privileged() {
            return Ok(());
        }
        self.refuse_marked_removal(&RowReader::new(self, core))?;
        self.refuse_removal_of_others(core, graph, graph_owner, "delete")
    }

    /// Refuse to `removal` all rows of `graph` while one is of somebody else, unless the writer
    /// owns the graph or administers it.
    fn refuse_removal_of_others(
        &self,
        core: &GraphCore,
        graph: &str,
        graph_owner: Option<&str>,
        removal: &str,
    ) -> Result<(), String> {
        if graph_owner == Some(self.agent) || self.privileged() {
            return Ok(());
        }
        let of_others = |id: &String| {
            !is_marker(id, graph)
                && core.get_node_properties(id).is_none_or(|row| {
                    !crate::mutation_batch::node_stamp::row_owned_by(&row, self.agent)
                })
        };
        if core.node_ids().iter().any(of_others) {
            return Err(format!(
                "ACCESS_DENIED: graph '{graph}' holds rows of others; only its owner or an \
                 administrator may {removal} it"
            ));
        }
        Ok(())
    }

    /// Admit the removal of the whole content of `graph`. A writer who is neither its owner nor an
    /// administrator may do that only while every row is its own, and nobody while a row carries a
    /// marking the writer lacks.
    pub fn admit_clear(
        &self,
        core: &GraphCore,
        graph: &str,
        graph_owner: Option<&str>,
    ) -> Result<(), String> {
        self.refuse_marked_removal(&RowReader::new(self, core))?;
        self.refuse_removal_of_the_person(core)?;
        self.refuse_removal_of_others(core, graph, graph_owner, "clear")
    }

    /// The same for an operation of a change envelope, whose commit refuses a missing end of a
    /// new edge itself. `ends` keeps the replaced ids, so the refusal names what the caller sent.
    pub fn with_readable_envelope_ends(
        &self,
        core: &GraphCore,
        method: Method,
        ends: &mut ReplacedEnds,
    ) -> Result<Method, String> {
        if self.privileged() {
            return Ok(method);
        }
        let reader = RowReader::new(self, core);
        replace_ends(method, |id| {
            if reader.hides(&id) {
                ends.stand_in(core, id)
            } else {
                id
            }
        })
    }
}

/// The answer to a change of a row that the writer reads by a share.
fn shared_for_reading(id: &str) -> String {
    format!("ACCESS_DENIED: the row '{id}' is shared with you for reading")
}

/// Whether `method` ages or strengthens memories with values it computes itself.
pub fn ages_memories(method: &Method) -> bool {
    matches!(
        method,
        Method::Reinforce { .. } | Method::DecayMemories { .. }
    )
}

/// Whether a person wrote the stored memory `id`.
fn person_wrote(core: &GraphCore, id: &str) -> bool {
    core.get_node_properties(id)
        .and_then(|row| decode(&row))
        .is_some_and(|row| {
            row.get(AUTHOR_KIND_KEY).and_then(Value::as_str)
                == Some(MemoryAuthorKind::Person.stored())
        })
}

/// Whether a person wrote the stored memory `id`, or a memory that supports it.
pub fn person_answers_for(core: &GraphCore, id: &str) -> bool {
    let supports = |source: &String| {
        let relation = MemoryRelation::Supports.relationship();
        core.get_edge_properties(source, id)
            .iter()
            .any(|edge| decode_edge_relationship(edge).as_deref() == Some(relation))
    };
    person_wrote(core, id)
        || core
            .get_predecessors(id)
            .unwrap_or_default()
            .iter()
            .any(|source| supports(source) && person_wrote(core, source))
}

/// The rows whose links `method` adds, changes or ends: a link belongs to the row it starts at.
fn edge_sources(method: &Method) -> Result<Vec<String>, String> {
    let edges = edges_of(method)?.into_iter();
    Ok(edges.map(|(source, _)| source).collect())
}

/// The source and the target of each link `method` adds, changes or ends.
fn edges_of(method: &Method) -> Result<Vec<(String, String)>, String> {
    Ok(match method {
        Method::AddEdge {
            source_id,
            target_id,
            ..
        }
        | Method::RemoveEdge {
            source_id,
            target_id,
            ..
        }
        | Method::InvalidateEdge {
            source_id,
            target_id,
            ..
        } => vec![(source_id.clone(), target_id.clone())],
        Method::SupersedeEdge {
            source_id,
            target_id,
            prior_source,
            prior_target,
            ..
        } => vec![
            (source_id.clone(), target_id.clone()),
            (prior_source.clone(), prior_target.clone()),
        ],
        Method::BatchUpdate { operations_msgpack } => batch_operations(operations_msgpack)
            // The apply refuses a batch that does not decode.
            .unwrap_or_default()
            .iter()
            .filter(|row| is_edge_operation(row))
            .filter_map(|row| {
                let end = |key: &str| Some(row.get(key)?.as_str()?.to_owned());
                Some((end("source")?, end("target")?))
            })
            .collect(),
        _ => Vec::new(),
    })
}

/// The ends of the edges `method` writes that the graph holds and the writer cannot read. A
/// write that refuses a missing end is refused here with the same answer.
fn edge_ends(reader: &RowReader<'_>, method: &Method) -> Result<Vec<String>, String> {
    let core = reader.core;
    let unseen = |id: &str| reader.hides(id);
    let of = |ends: [&String; 2]| {
        ends.into_iter()
            .filter(|id| unseen(id))
            .cloned()
            .collect::<Vec<_>>()
    };
    match method {
        Method::AddEdge {
            source_id,
            target_id,
            ..
        } => refuse_unseen_ends(core, source_id, target_id, unseen).map(|_| Vec::new()),
        Method::SupersedeEdge {
            source_id,
            target_id,
            prior_source,
            prior_target,
            prior_relationship,
            ..
        } => {
            let both = refuse_unseen_ends(core, source_id, target_id, unseen)?;
            if both && (unseen(prior_source) || unseen(prior_target)) {
                return Err(format!(
                    "{}: prior edge {prior_source} -> {prior_target} ({prior_relationship}) is missing",
                    medulla_types_contract::contract::ServerErrorCode::EdgeNotFound
                ));
            }
            Ok(Vec::new())
        }
        Method::RemoveEdge {
            source_id,
            target_id,
            ..
        }
        | Method::InvalidateEdge {
            source_id,
            target_id,
            ..
        } => Ok(of([source_id, target_id])),
        Method::BatchUpdate { operations_msgpack } => {
            let Ok(operations) = batch_operations(operations_msgpack) else {
                // The apply refuses a batch that does not decode.
                return Ok(Vec::new());
            };
            let mut ends: Vec<&str> = operations
                .iter()
                .filter(|row| is_edge_operation(row))
                .flat_map(|row| ["source", "target"].map(|key| row.get(key)))
                .filter_map(|id| id.and_then(Value::as_str))
                .collect();
            ends.sort_unstable();
            ends.dedup();
            Ok(ends
                .into_iter()
                .filter(|id| unseen(id))
                .map(str::to_owned)
                .collect())
        }
        _ => Ok(Vec::new()),
    }
}

/// The read rule of one writer over one graph. What the rule takes from the whole graph, the
/// stewardships of the writer and the reach of its tenant, is read once and only when a row
/// asks for it.
struct RowReader<'a> {
    writer: &'a RowWriter<'a>,
    core: &'a GraphCore,
    privileged: bool,
    /// The rows of the engine the judged method keeps.
    kept: EngineRows,
    held: OnceCell<BTreeSet<String>>,
    stewarded: OnceCell<BTreeSet<String>>,
    reach: OnceCell<BTreeSet<String>>,
    #[cfg(feature = "security")]
    groups: OnceCell<Arc<medulla_graph_core::rls::SourceGroups>>,
}

impl<'a> RowReader<'a> {
    fn new(writer: &'a RowWriter<'a>, core: &'a GraphCore) -> Self {
        Self::keeping(writer, core, EngineRows::Nothing)
    }

    fn keeping(writer: &'a RowWriter<'a>, core: &'a GraphCore, kept: EngineRows) -> Self {
        Self {
            writer,
            core,
            privileged: writer.privileged(),
            kept,
            held: OnceCell::new(),
            stewarded: OnceCell::new(),
            reach: OnceCell::new(),
            #[cfg(feature = "security")]
            groups: OnceCell::new(),
        }
    }

    /// Whether the graph holds a row `id` the writer cannot read. A row whose stored content can
    /// not be read counts as hidden.
    fn hides(&self, id: &str) -> bool {
        match self.core.get_node_properties_checked(id) {
            Ok(Some(stored)) => !self.reads(id, &stored),
            Ok(None) => self.core.has_node(id),
            Err(_) => true,
        }
    }

    /// Whether the writer reads the stored row `id` and may not change it or its links: the row is
    /// shared with it for reading, by a name, by the source of the row or by a stewardship. A row
    /// it does not see is no such row; [`Self::hides`] tells of that one.
    fn only_reads(&self, id: &str) -> bool {
        let Ok(Some(stored)) = self.core.get_node_properties_checked(id) else {
            return false;
        };
        !self.works_on(id, &stored)
            && !links_from_others()
            && self.reads(id, &stored)
            && !self.owns(&stored)
            && !self.writer.follows_the_source(&stored)
            && self.writer.isolation.row_right(
                self.writer.agent,
                id,
                &stored,
                WriteShape::Whole,
                Vec::<Vec<u8>>::new,
            ) != RowRight::Writes
    }

    /// Refuse a change to a link of a row the writer only reads. Judged before the other end, so
    /// a link to a row the writer can not see answers as one to a row that is not there.
    fn refuse_links_of_read_rows(&self, method: &Method) -> Result<(), String> {
        if self.privileged {
            return Ok(());
        }
        edge_sources(method)?
            .iter()
            .try_for_each(|source| self.refuse_reading_only(source))
    }

    fn refuse_reading_only(&self, id: &str) -> Result<(), String> {
        if self.only_reads(id) {
            return Err(shared_for_reading(id));
        }
        Ok(())
    }

    /// Whether the writer, or the operation it calls, works on the stored row whatever the row
    /// rules say.
    fn works_on(&self, id: &str, stored: &[u8]) -> bool {
        // An edge of an ingest may end at any row the engine keeps; the row stays as it is.
        let engine =
            marked_row_work() == Some(MarkedRowWork::SourceSync) && self.is_of_the_engine(stored);
        self.privileged
            || engine
            || self.synchronizes(id, stored)
            || self.counts(id, stored)
            || self.links_to_tenant_record(stored)
            || self.keeps_participants(stored)
            || self.joins_a_thread(id, stored)
    }

    /// Whether the writer may read the content `stored` of the row `id`. Of a `privileged` writer
    /// only the markings are asked; they are asked first here, since the answer tells no reason.
    fn reads(&self, id: &str, stored: &[u8]) -> bool {
        if self.withholds(stored) {
            return false;
        }
        if self.names_a_planted_participant(id, stored) {
            return false;
        }
        if self.works_on(id, stored) {
            return true;
        }
        let admitted = self.source_verdict(stored).unwrap_or_else(|| {
            self.writer.isolation.writer_sees_row(
                self.writer.agent,
                id,
                stored,
                WriteShape::Fields(&[]),
                Vec::<Vec<u8>>::new,
            ) || self.stewards(id)
        });
        admitted && self.tenant_admits(stored)
    }

    /// Whether the content of the stored row is withheld from the writer by its markings. The
    /// synchronization of a source writes the rows it owns without reading them, also the ones
    /// the source marked.
    fn withholds(&self, stored: &[u8]) -> bool {
        let held = self
            .held
            .get_or_init(|| markings_of_scopes(self.writer.scopes));
        // A text piece has the markings of its document.
        let document = piece_of(stored).and_then(|piece| piece.document_id().map(str::to_string));
        let document = match document.map(|document| self.core.stored_row(&document)) {
            Some(StoredRow::Row(row)) => Some(row),
            Some(StoredRow::Unreadable) => return true,
            Some(StoredRow::Absent) | None => None,
        };
        let judged = document.as_deref().unwrap_or(stored);
        !self.writer.reader.sees_blob(judged)
            || (missing_markings(judged, held).is_some() && !self.writer.follows_the_source(judged))
    }

    /// What the source of the row says about the writer; `None` for a row no source governs. The
    /// writer that brought the row in keeps it, though the source need not name it as a reader.
    #[cfg(feature = "security")]
    fn source_verdict(&self, stored: &[u8]) -> Option<bool> {
        let verdict =
            self.writer
                .isolation
                .source_gate_for_blob(self.writer.agent, stored, &mut || {
                    Arc::clone(self.groups.get_or_init(|| {
                        Arc::new(crate::rights_rows::source_groups(self.core, &|agent| {
                            self.writer.isolation.is_system(agent)
                        }))
                    }))
                })?;
        Some(verdict || self.owns(stored) || self.writer.follows_the_source(stored))
    }

    /// Without `security` no source governs a row.
    #[cfg(not(feature = "security"))]
    fn source_verdict(&self, _stored: &[u8]) -> Option<bool> {
        None
    }

    /// Whether the synchronization of a source writes the stored row `id`: one it brought in, or
    /// one every ingest may replace, as the position of a stream.
    fn synchronizes(&self, id: &str, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::SourceSync)
            && ((self.is_of_the_engine(stored)
                && medulla_row_guards::ingest_rows::is_shared_by_ingests(id, stored))
                || (self.writer.follows_the_source(stored) && self.tenant_admits(stored)))
    }

    /// Whether an admitted operation on participants writes or names the stored row, which the
    /// engine keeps for the graph (MEDULLA-DECISION-ENGINE-R617.10).
    fn keeps_participants(&self, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::ParticipantRecord) && self.is_of_the_engine(stored)
    }

    /// Whether an operation on participants names a row under the id of a participant that somebody
    /// else wrote. The engine keeps no such row, so the operation neither changes it nor links to it,
    /// also when anybody may read it (MEDULLA-DECISION-ENGINE-R617.10).
    fn names_a_planted_participant(&self, id: &str, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::ParticipantRecord)
            && id.starts_with(medulla_work_types::participant::PARTICIPANT_IRI_PREFIX)
            && !self.privileged
            && !self.is_of_the_engine(stored)
            && !self.owns(stored)
    }

    /// Whether `id` is the thread an admitted operation adds a participant to. Its content stays
    /// closed: the thread is an end of the edge and is not written.
    fn joins_a_thread(&self, id: &str, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::ParticipantRecord)
            && id.starts_with(THREAD_ID_PREFIX)
            && !names_an_owner(stored)
            && self.tenant_admits(stored)
    }

    /// Whether `id` is the usage counter of the writer's tenant and the judged method counts. It
    /// names no owner, so the read rule shows it to `System` alone.
    fn counts(&self, id: &str, stored: &[u8]) -> bool {
        self.kept == EngineRows::UsageCounter
            && id.strip_prefix(USAGE_COUNTER_PREFIX) == Some(self.writer.tenant)
            && self.is_of_the_engine(stored)
    }

    /// Whether the judged operation keeps the records of the writer's tenant and `stored` is one:
    /// it names that tenant and no owner (MEDULLA-IDENTITY-R760.17).
    fn keeps_tenant_record(&self, stored: &[u8]) -> bool {
        matches!(
            self.kept,
            EngineRows::TenantRecords | EngineRows::FinanceRecords | EngineRows::PackRecords
        ) && self.is_of_the_engine(stored)
            && decode(stored).is_some_and(|row| {
                (self.kept != EngineRows::PackRecords || row.contains_key(PACK_KEY))
                    && row
                        .get(NODE_TENANT_PROPERTY)
                        .and_then(Value::as_str)
                        .is_some_and(|stamp| {
                            medulla_types::tenant_identity::same_tenant(stamp, self.writer.tenant)
                        })
            })
    }

    /// Whether an edge of the judged operation may end at the tenant record `stored`: a finance
    /// record at a finance record, a row of a pack at a row of a pack. The caller of any other
    /// operation names only ends it can read.
    fn links_to_tenant_record(&self, stored: &[u8]) -> bool {
        matches!(
            self.kept,
            EngineRows::FinanceRecords | EngineRows::PackRecords
        ) && self.keeps_tenant_record(stored)
    }

    fn owns(&self, stored: &[u8]) -> bool {
        crate::mutation_batch::node_stamp::row_owned_by(stored, self.writer.agent)
    }

    fn stewards(&self, id: &str) -> bool {
        self.stewarded
            .get_or_init(|| {
                let rows = stored_assignments(self.core);
                stewarded_assets(self.writer.agent, rows.iter().map(Vec::as_slice))
            })
            .contains(id)
    }

    fn tenant_admits(&self, stored: &[u8]) -> bool {
        let row = decode(stored).unwrap_or_default();
        let Some(stamp) = row.get(NODE_TENANT_PROPERTY).and_then(Value::as_str) else {
            return true;
        };
        let tenant = self.writer.tenant;
        if medulla_types::tenant_identity::same_tenant(stamp, tenant) {
            return true;
        }
        let reach = self
            .reach
            .get_or_init(|| crate::read_scope::tenant_reach_of(self.core, tenant));
        crate::read_scope::tenant_admits(stamp, tenant, reach)
    }

    /// Whether the stored row is a record the engine keeps for the graph: it says neither whose
    /// it is nor who may read it, by markings or by its source, and it is of no other tenant.
    fn is_of_the_engine(&self, stored: &[u8]) -> bool {
        !names_an_owner(stored)
            && matches!(required_markings(stored), RequiredMarkings::Names(names) if names.is_empty())
            && source_access(stored).is_none()
            && self.tenant_admits(stored)
    }

    /// Whether the caller reads the row `id` of a queue or a stream through the operation that
    /// serves it. These rows name no owner, so no person reads them as rows of the graph.
    fn admits_queue_row(&self, id: &str) -> bool {
        if self.privileged {
            return !self.hides(id);
        }
        let stored = self.core.get_node_properties(id);
        medulla_graph_core::broker_keys::is_queue_row(id)
            && stored.is_some_and(|row| self.is_of_the_engine(&row) || self.reads(id, &row))
    }

    /// Whether `id` is a message of `queue` the writer may settle. A queue keeps its messages
    /// without an owner; a message of somebody is judged by the read rule.
    fn admits_message(&self, queue: &str, id: &str) -> bool {
        let stored = self.core.get_node_properties(id).unwrap_or_default();
        if self.privileged {
            return !self.hides(id);
        }
        use medulla_graph_core::broker_keys::{is_queue_row, queue_msg_label};
        let of_the_queue = is_queue_row(id)
            && decode(&stored).is_some_and(|row| {
                row.get("type").and_then(Value::as_str) == Some(queue_msg_label(queue).as_str())
            });
        of_the_queue && (self.is_of_the_engine(&stored) || self.reads(id, &stored))
    }
}

/// Run `read` with the rule for the queue and stream rows of `core`, the complete graph: a read of
/// a stream answers with the rows of the engine in the tenant of the caller and with no planted one
/// (MEDULLA-IDENTITY-R760.17). A read without a verified caller is refused.
pub fn with_queue_rows<T>(
    authority: &GraphReadAuthority,
    core: &GraphCore,
    read: impl FnOnce(&dyn Fn(&str) -> bool) -> T,
) -> Result<T, String> {
    let writer = authority.row_writer().ok_or_else(|| {
        "ACCESS_DENIED: a read of a stream requires a verified caller".to_string()
    })?;
    let reader = RowReader::new(&writer, core);
    Ok(read(&|id| reader.admits_queue_row(id)))
}

/// The property of a row of a domain pack that names the pack.
const PACK_KEY: &str = "domain_pack";

/// The properties that say of which kind a tenant record is: its type, the mark of a harness edit
/// and the pack it comes from.
const KIND_KEYS: [&str; 3] = ["type", "_harness_edit", PACK_KEY];

/// Refuse a row under an id that only the queue, the finance, the fleet catalog or the conversation operations write,
/// unless `kept` says the judged operation is one (MEDULLA-IDENTITY-R760.17).
fn refuse_reserved_id(id: &str, kept: EngineRows) -> Result<(), String> {
    let writer = if medulla_graph_core::broker_keys::is_queue_row(id) {
        (kept != EngineRows::QueueRows).then_some("queue and stream")
    } else if medulla_finance_types::wire_finance::is_finance_record_id(id) {
        (kept != EngineRows::FinanceRecords).then_some("finance")
    } else if medulla_catalog_types::fleet_catalog::is_catalog_record_id(id) {
        (!matches!(
            marked_row_work(),
            Some(MarkedRowWork::RegistryRecord | MarkedRowWork::CatalogRecord)
        ))
        .then_some("fleet catalog")
    } else {
        is_conversation_of_others(id).then_some("participant and ingest")
    };
    match writer {
        Some(writer) => Err(format!(
            "ACCESS_DENIED: only the {writer} operations write the row '{id}'"
        )),
        None => Ok(()),
    }
}

/// Refuse an edge that carries the mark of a membership, which only the operations on participants
/// write (MEDULLA-IDENTITY-R760.18). The edges of a `Batch` are judged one by one.
fn refuse_marked_edge(method: &Method) -> Result<(), String> {
    if marked_row_work() == Some(MarkedRowWork::ParticipantRecord) {
        return Ok(());
    }
    let marked = match method {
        Method::AddEdge {
            properties_msgpack, ..
        }
        | Method::SupersedeEdge {
            properties_msgpack, ..
        } => decode(properties_msgpack).is_some_and(|row| row.contains_key(ENGINE_RECORD_KEY)),
        // The apply refuses a batch that does not decode.
        Method::BatchUpdate { operations_msgpack } => batch_operations(operations_msgpack)
            .unwrap_or_default()
            .iter()
            .filter(|row| is_edge_operation(row))
            .any(|row| {
                row.get("properties")
                    .is_some_and(|properties| properties.get(ENGINE_RECORD_KEY).is_some())
            }),
        _ => false,
    };
    if marked {
        return Err(
            "ACCESS_DENIED: only the participant operations mark an edge as a membership"
                .to_string(),
        );
    }
    Ok(())
}

/// Refuse a write that names a row only the engine writes: a record of the violation log, or the
/// usage counter of a tenant. The refusal is that of a missing row, stored or not.
fn refuse_engine_ids(method: &Method, kept: EngineRows) -> Result<(), String> {
    let mut named: Vec<String> = written_nodes(method)?
        .into_iter()
        .map(|(id, _)| id)
        .collect();
    if let RowsOf::Known(rows) = method_rows(method)? {
        named.extend(rows.creates);
    }
    match method {
        Method::StartTrajectory { props_msgpack }
        | Method::CreateSummaryNode { props_msgpack, .. }
        | Method::Consolidate {
            semantic_props_msgpack: props_msgpack,
            ..
        } => {
            let id = decode(props_msgpack).and_then(|mut row| row.remove("id"));
            named.extend(id.as_ref().and_then(Value::as_str).map(str::to_owned));
        }
        Method::Batch { operations } => {
            for operation in operations {
                refuse_engine_ids(&Method::from(operation), kept)?;
            }
        }
        _ => {}
    }
    let engine_row = |id: &&String| {
        is_record(id)
            || crate::media_rows::is_media_row(id)
            || (kept != EngineRows::UsageCounter && id.starts_with(USAGE_COUNTER_PREFIX))
    };
    match named.iter().find(engine_row) {
        Some(id) => Err(absent(id)),
        None => Ok(()),
    }
}

/// Refuse a change of the violation log that is not the one the engine makes: new records under
/// the next numbers, and the oldest ones gone beyond the bound of the log.
fn refuse_log_changes(stored: &GraphCore, operations: &[Method]) -> Result<(), String> {
    let (mut added, mut dropped) = (BTreeSet::new(), BTreeSet::new());
    for operation in operations {
        match operation {
            Method::AddNode { node_id, .. } if is_record(node_id) => added.insert(node_id.as_str()),
            Method::RemoveNode { node_id } if is_record(node_id) => {
                dropped.insert(node_id.as_str())
            }
            _ => continue,
        };
    }
    let Some(first) = added.first().or(dropped.first()) else {
        return Ok(());
    };
    let expected = ViolationLog::append(&[stored], vec![Vec::new(); added.len()]);
    let ids = expected.added.iter().map(|(id, _)| id.as_str());
    if ids.eq(added.iter().copied())
        && expected
            .dropped
            .iter()
            .map(String::as_str)
            .eq(dropped.iter().copied())
    {
        Ok(())
    } else {
        Err(absent(first))
    }
}

/// Whether `operations` write or remove a memory row of `tenant`.
fn moves_memory_of(tenant: &str, operations: &[Method]) -> bool {
    operations.iter().any(|operation| match operation {
        Method::AddNode { node_id, .. } | Method::RemoveNode { node_id } => node_id
            .strip_prefix("memory:")
            .and_then(|rest| rest.strip_prefix(tenant))
            .is_some_and(|rest| rest.starts_with(':')),
        _ => false,
    })
}

/// Whether `method` is the one write of a promoted classification claim: the markings of its
/// asset and no other field. The store admits only an addition.
fn stamps_a_claim(method: &Method) -> bool {
    marked_row_work() == Some(MarkedRowWork::ClaimStamp)
        && matches!(method, Method::CompareAndSetNodeFields { updates_msgpack, .. }
            if decode(updates_msgpack)
                .is_some_and(|row| row.len() == 1 && row.contains_key(MARKINGS_KEY)))
}

/// The asset the promotion of a classification claim stamps, if `method` is one.
fn stamped_asset(method: &Method) -> Option<String> {
    let Method::Batch { operations } = method else {
        return None;
    };
    operations.iter().find_map(|operation| match operation {
        BatchOperation::CompareAndSetNodeFields { node_id, .. }
            if stamps_a_claim(&Method::from(operation)) =>
        {
            Some(node_id.clone())
        }
        _ => None,
    })
}

/// Whether the stored row `before` becomes `written` by the stamp of a promoted claim alone: its
/// markings and no other field change, and it keeps every marking it has.
fn is_a_claim_stamp(before: &[u8], written: Option<&[u8]>) -> bool {
    let Some(written) = written else {
        return false;
    };
    if marked_row_work() != Some(MarkedRowWork::ClaimStamp)
        || changed_fields(before, written) != [MARKINGS_KEY]
    {
        return false;
    }
    let markings = |row: &[u8]| decode(row).and_then(|mut row| row.remove(MARKINGS_KEY));
    let stored = match markings(before) {
        None | Some(Value::Null) => Vec::new(),
        Some(Value::Array(names)) => names,
        Some(_) => return false,
    };
    matches!(markings(written), Some(Value::Array(names))
        if stored.iter().all(|name| names.contains(name)))
}

/// The records several persons keep, which an operation changes after its own check of the caller.
const JUDGED_PREFIXES: [&str; 2] = ["dashboard:", "classification_claim:"];

/// Whether the operation being served has judged its caller for the row `id`, so a row that is
/// open for reading is changed by it (MEDULLA-IDENTITY-R760.45). The row stays hidden from whoever may not read it, and nobody removes it
/// or changes who reads it by this.
fn changes_a_judged_record(id: &str) -> bool {
    match marked_row_work() {
        Some(MarkedRowWork::ReviewDecision) => true,
        Some(MarkedRowWork::JudgedRecord | MarkedRowWork::ClaimStamp) => {
            JUDGED_PREFIXES.iter().any(|prefix| id.starts_with(prefix))
        }
        // The filing changes nothing but the symptoms of the defect.
        Some(MarkedRowWork::FailedRun | MarkedRowWork::FailedGate) => id.starts_with("defect:"),
        _ => false,
    }
}

/// Whether the operation being served sets links that start at open rows of somebody else: from
/// the evidence of a proposal, or from a changeset that waited, whose submitter it judged.
fn links_from_others() -> bool {
    matches!(
        marked_row_work(),
        Some(MarkedRowWork::CitedEvidence | MarkedRowWork::ReleasedChangeset)
    )
}

/// Whether the operation being served removes the row `id` in which nothing waits any more.
fn ends_a_wait(id: &str) -> bool {
    marked_row_work() == Some(MarkedRowWork::ReleasedChangeset) && id.starts_with("unresolved:")
}

/// Whether a write of `fields` on the stored row `id` is one an operation of the server registry
/// makes on its own record: a discovery or a registration, and none of the keys that say whose the
/// row is or who reads it.
fn is_a_registry_write(id: &str, stored: &[u8], fields: &[String]) -> bool {
    if marked_row_work() != Some(MarkedRowWork::RegistryRecord) || fields.is_empty() {
        return false;
    }
    let row = decode(stored).unwrap_or_default();
    row.get("node_type")
        .and_then(Value::as_str)
        .and_then(|node_type| registry_record_fields(id, node_type))
        .is_some_and(|own| fields.iter().all(|field| own.contains(&field.as_str())))
}

/// The stored record `method` writes for an operation of the server registry, if it is such a
/// write.
fn registry_record(core: &GraphCore, method: &Method) -> Option<String> {
    let Method::CompareAndSetNodeFields {
        node_id,
        updates_msgpack,
        ..
    } = method
    else {
        return None;
    };
    let stored = core.get_node_properties(node_id)?;
    let fields: Vec<String> = decode(updates_msgpack)?
        .into_iter()
        .map(|(name, _)| name)
        .collect();
    is_a_registry_write(node_id, &stored, &fields).then(|| node_id.clone())
}

/// The markings keys a write keeps. One that `follows_the_source` may take back a marking the
/// source sent.
fn guarded_keys(follows_the_source: bool) -> &'static [&'static str] {
    if follows_the_source {
        &[MARKINGS_KEY]
    } else {
        &[MARKINGS_KEY, SOURCE_ACCESS_MARKINGS_KEY]
    }
}

/// `method` with the markings of a stored row it replaces, where it names none: like the owner
/// of a row they stay with it (MEDULLA-IDENTITY-R944). Without a `writer` the engine writes, or
/// a writer whose rows were judged before.
pub fn keep_markings(
    core: &GraphCore,
    writer: Option<&RowWriter<'_>>,
    mut method: Method,
) -> Method {
    let stored_markings = |id: &str| {
        stored_markings(core, id, |stored| match writer {
            Some(writer) => writer.follows_the_source(stored),
            None => marked_row_work() == Some(MarkedRowWork::SourceSync),
        })
    };
    match &mut method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        } => {
            let kept = stored_markings(node_id);
            if kept.is_empty() {
                return method;
            }
            if let Some(mut row) = decode(properties_msgpack) {
                if fill(&mut row, kept) {
                    if let Ok(blob) = encode(row) {
                        *properties_msgpack = blob;
                    }
                }
            }
        }
        Method::BatchUpdate { operations_msgpack } => {
            let Ok(mut operations) = batch_operations(operations_msgpack) else {
                // The apply refuses a batch that does not decode.
                return method;
            };
            let mut changed = false;
            for operation in &mut operations {
                if operation.get("op").and_then(Value::as_str) != Some("add_node") {
                    continue;
                }
                let kept = operation
                    .get("id")
                    .and_then(Value::as_str)
                    .map(&stored_markings)
                    .unwrap_or_default();
                if let Some(Value::Object(row)) = operation.get_mut("properties") {
                    changed |= fill(row, kept);
                }
            }
            if changed {
                if let Ok(encoded) = rmp_serde::to_vec_named(&operations) {
                    *operations_msgpack = encoded;
                }
            }
        }
        _ => {}
    }
    method
}

/// The markings keys of the stored row `id` with their values. Few rows are marked, so a row is
/// decoded only when it names a key.
fn stored_markings(
    core: &GraphCore,
    id: &str,
    follows_the_source: impl Fn(&[u8]) -> bool,
) -> Vec<(&'static str, Value)> {
    let names = |blob: &[u8], key: &str| blob.windows(key.len()).any(|part| part == key.as_bytes());
    let Some(stored) = core.get_node_properties(id) else {
        return Vec::new();
    };
    if !guarded_keys(false).iter().any(|key| names(&stored, key)) {
        return Vec::new();
    }
    let keys = guarded_keys(follows_the_source(&stored));
    let mut row = decode(&stored).unwrap_or_default();
    keys.iter()
        .filter_map(|key| row.remove(*key).map(|value| (*key, value)))
        .collect()
}

/// Put each of `kept` into `row` where it names none.
fn fill(row: &mut serde_json::Map<String, Value>, kept: Vec<(&'static str, Value)>) -> bool {
    let mut changed = false;
    for (key, value) in kept {
        if !row.contains_key(key) {
            row.insert(key.to_string(), value);
            changed = true;
        }
    }
    changed
}
/// Refuse a new edge with an unseen end as one whose end is missing. `Ok(false)` leaves an end
/// that is missing to the write, which refuses it itself.
fn refuse_unseen_ends(
    core: &GraphCore,
    source: &str,
    target: &str,
    unseen: impl Fn(&str) -> bool,
) -> Result<bool, String> {
    for (role, id) in [("Source", source), ("Target", target)] {
        if !core.has_node(id) {
            return Ok(false);
        }
        if unseen(id) {
            return Err(edge_endpoint_not_found(role, id));
        }
    }
    Ok(true)
}

/// The ids that stand for the rows a writer cannot read, with the ids it sent. No two rows share
/// one.
#[derive(Debug, Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct ReplacedEnds {
    /// The ids that stand for a row, by the id the writer sent. A row has a second one when a
    /// graph of the same transaction holds a node under the first.
    stand_ins: BTreeMap<String, Vec<String>>,
    /// The number the next id is made with.
    next: u64,
}

impl ReplacedEnds {
    /// Whether no end was replaced.
    pub fn is_empty(&self) -> bool {
        self.stand_ins.is_empty()
    }

    /// The ids the writer sent that were replaced.
    pub fn sent(&self) -> impl Iterator<Item = &String> {
        self.stand_ins.keys()
    }

    /// The id no node of `core` has that stands for `sent`.
    pub fn stand_in(&mut self, core: &GraphCore, sent: String) -> String {
        let known = self.stand_ins.entry(sent.clone()).or_default();
        if let Some(missing) = known.iter().find(|id| !core.has_node(id)) {
            return missing.clone();
        }
        let (missing, number) = missing_id_from(core, &sent, self.next);
        self.next = number + 1;
        known.push(missing.clone());
        missing
    }

    /// `text` with the ids the caller sent.
    pub fn restore(&self, text: &str) -> String {
        let mut stand_ins: Vec<_> = self
            .stand_ins
            .iter()
            .flat_map(|(sent, ids)| ids.iter().map(move |missing| (sent, missing)))
            .collect();
        // One id may begin with another one: `a~1` and `a~10`.
        stand_ins.sort_by_key(|(_, missing)| std::cmp::Reverse(missing.len()));
        stand_ins
            .into_iter()
            .fold(text.to_string(), |text, (sent, missing)| {
                text.replace(missing.as_str(), sent)
            })
    }
}

/// `method` with `end` applied to the ends of the edges it adds, removes or invalidates.
fn replace_ends(method: Method, mut end: impl FnMut(String) -> String) -> Result<Method, String> {
    Ok(match method {
        Method::AddEdge {
            source_id,
            target_id,
            properties_msgpack,
        } => Method::AddEdge {
            source_id: end(source_id),
            target_id: end(target_id),
            properties_msgpack,
        },
        Method::RemoveEdge {
            source_id,
            target_id,
            relationship,
        } => Method::RemoveEdge {
            source_id: end(source_id),
            target_id: end(target_id),
            relationship,
        },
        Method::InvalidateEdge {
            source_id,
            target_id,
            relationship,
            invalid_at,
            tx_now,
        } => Method::InvalidateEdge {
            source_id: end(source_id),
            target_id: end(target_id),
            relationship,
            invalid_at,
            tx_now,
        },
        Method::BatchUpdate { operations_msgpack } => {
            let Ok(mut operations) = batch_operations(&operations_msgpack) else {
                // The apply refuses a batch that does not decode.
                return Ok(Method::BatchUpdate { operations_msgpack });
            };
            let mut changed = false;
            for operation in operations.iter_mut().filter(|row| is_edge_operation(row)) {
                for key in ["source", "target"] {
                    let Some(id) = operation.get(key).and_then(Value::as_str) else {
                        continue;
                    };
                    let written = end(id.to_owned());
                    if written != id {
                        operation[key] = written.into();
                        changed = true;
                    }
                }
            }
            if !changed {
                return Ok(Method::BatchUpdate { operations_msgpack });
            }
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations)
                    .map_err(|error| format!("encode batch: {error}"))?,
            }
        }
        other => other,
    })
}

/// `method` with `row` applied to the rows it reads or changes by id and leaves alone when the
/// graph does not hold them.
fn replace_rows(mut method: Method, mut row: impl FnMut(String) -> String) -> Method {
    match &mut method {
        Method::Reinforce { node_id, .. }
        | Method::DecayNode { node_id, .. }
        | Method::SetPose { node_id, .. }
        | Method::AppendStep {
            traj_id: node_id, ..
        } => *node_id = row(std::mem::take(node_id)),
        Method::Reparent {
            node_id,
            new_parent,
        } => {
            *node_id = row(std::mem::take(node_id));
            *new_parent = new_parent.take().map(row);
        }
        Method::AddSceneObject { parent, .. } => *parent = parent.take().map(row),
        Method::DecayMemories { ids, .. }
        | Method::EvictBelow { ids, .. }
        | Method::Maintain { ids, .. }
        | Method::TouchNodes { node_ids: ids } => {
            *ids = std::mem::take(ids).into_iter().map(row).collect();
        }
        Method::Batch { operations } => {
            for operation in operations {
                match operation {
                    BatchOperation::GetNodeProperties { node_id }
                    | BatchOperation::CompareAndSetNodeFields { node_id, .. }
                    | BatchOperation::Reinforce { node_id, .. } => {
                        *node_id = row(std::mem::take(node_id));
                    }
                    // A create leaves a stored row as it is, and a claim picks its own.
                    BatchOperation::CreateNodeIfAbsent { .. }
                    | BatchOperation::ClaimNext { .. } => {}
                }
            }
        }
        _ => {}
    }
    method
}

/// `method` with `row` applied to the message it names by id, and the queue it names it in.
#[cfg(feature = "broker")]
fn replace_message(mut method: Method, row: impl FnOnce(&str, String) -> String) -> Method {
    if let Method::BrokerAck { queue, node_id, .. } | Method::BrokerReject { queue, node_id, .. } =
        &mut method
    {
        *node_id = row(queue, std::mem::take(node_id));
    }
    method
}

/// No method names a message without the broker.
#[cfg(not(feature = "broker"))]
fn replace_message(method: Method, _row: impl FnOnce(&str, String) -> String) -> Method {
    method
}

/// Whether the stored row says whose it is.
fn names_an_owner(stored: &[u8]) -> bool {
    decode(stored).is_none_or(|row| row.get("_owner_id").or(row.get("_owner")).is_some())
}

/// The names of the fields that differ between two images of one row.
fn changed_fields(before: &[u8], after: &[u8]) -> Vec<String> {
    let (before, after) = (
        decode(before).unwrap_or_default(),
        decode(after).unwrap_or_default(),
    );
    let mut names: Vec<String> = after
        .iter()
        .filter(|(name, value)| before.get(*name) != Some(value))
        .map(|(name, _)| name.clone())
        .collect();
    names.extend(
        before
            .keys()
            .filter(|name| !after.contains_key(*name))
            .cloned(),
    );
    names
}

/// An id made from `id` that names no node of `core`. It is no longer than `id` where `id` has
/// the room, and it holds no control character, so every rule for ids that admits `id` admits it.
fn missing_id(core: &GraphCore, id: &str) -> String {
    missing_id_from(core, id, 0).0
}

/// [`missing_id`] made with the first number from `number` on that gives one, and that number.
fn missing_id_from(core: &GraphCore, id: &str, mut number: u64) -> (String, u64) {
    loop {
        let tail = format!("~{number}");
        let mut head = id.to_string();
        for _ in 0..tail.len() {
            head.pop();
        }
        let missing = head + &tail;
        if !core.has_node(&missing) {
            return (missing, number);
        }
        number += 1;
    }
}

pub(crate) fn batch_operations(operations_msgpack: &[u8]) -> Result<Vec<Value>, String> {
    medulla_types::msgpack::decode_bounded(
        operations_msgpack,
        medulla_types::msgpack::MsgpackLimits::new(
            medulla_types::msgpack::MAX_PROPERTY_BYTES,
            medulla_types::msgpack::MAX_PROPERTY_ITEMS,
            medulla_types::msgpack::DEFAULT_MAX_DEPTH,
        ),
    )
    .map_err(|_| "INVALID_ARGUMENT: the batch operations do not decode".to_string())
}

fn is_edge_operation(operation: &Value) -> bool {
    matches!(
        operation.get("op").and_then(Value::as_str),
        Some("add_edge" | "upsert_edge" | "remove_edge")
    )
}

fn absent(node_id: &str) -> String {
    // The batch names the stream itself, so the refusal tells it nothing (MEDULLA-INGEST-WORKER-R936).
    if marked_row_work() == Some(MarkedRowWork::SourceSync)
        && node_id.starts_with("source-live-set:")
    {
        return "ACCESS_DENIED: only the identity that first moved the position of this stream, \
                or an administrator, moves it"
            .to_string();
    }
    format!("INVALID_ARGUMENT: node '{node_id}' does not exist")
}

/// Who a write statement is run for.
#[derive(Clone, Copy)]
pub enum StatementCaller<'a> {
    /// The engine itself: a `System` identity, the owner of an anonymous local store, or a
    /// replicated apply the leader has judged. It sees and changes every row.
    System,
    /// A verified caller.
    Verified {
        /// The verified read authority of the request.
        authority: &'a GraphReadAuthority,
        /// The logical name of the graph the statement writes.
        graph: &'a str,
        /// The recorded owner of the graph.
        graph_owner: Option<&'a str>,
    },
}

impl<'a> StatementCaller<'a> {
    /// The authority of a statement; one without a verified caller is refused.
    pub(crate) fn verified(
        authority: Option<&'a GraphReadAuthority>,
    ) -> Result<&'a GraphReadAuthority, String> {
        authority.ok_or_else(|| {
            "ACCESS_DENIED: a write statement requires a verified caller".to_string()
        })
    }

    /// The caller behind `authority` for a statement over `core`. A statement with no verified
    /// caller is refused. A `System` identity runs as the engine unless `core` holds a row whose
    /// markings the request lacks (MEDULLA-IDENTITY-R944).
    pub fn of(
        authority: Option<&'a GraphReadAuthority>,
        core: &GraphCore,
        graph: &'a str,
        graph_owner: Option<&'a str>,
    ) -> Result<Self, String> {
        let authority = Self::verified(authority)?;
        if !authority.row_level_security_active() && !authority.lacks_a_marking_of(core) {
            return Ok(Self::System);
        }
        Ok(Self::Verified {
            authority,
            graph,
            graph_owner,
        })
    }
}

/// The verified writer of a statement that is planned away from its request.
#[derive(Clone)]
pub struct StatementWriter {
    /// The verified read authority of the request, which decides the rows the statement sees.
    pub authority: GraphReadAuthority,
    /// Whether the writer is a `System` identity or the owner of an anonymous local store. It
    /// sees every row but one whose markings it lacks.
    pub system: bool,
}

impl StatementWriter {
    /// The caller of a statement over `graph`, whose recorded owner is `graph_owner`.
    pub fn caller<'a>(
        &'a self,
        core: &GraphCore,
        graph: &'a str,
        graph_owner: Option<&'a str>,
    ) -> Result<StatementCaller<'a>, String> {
        if self.system && !self.authority.lacks_a_marking_of(core) {
            return Ok(StatementCaller::System);
        }
        StatementCaller::of(Some(&self.authority), core, graph, graph_owner)
    }
}

/// The rows of `core` a statement of `caller` sees; `core` itself when nothing is hidden.
pub fn seen_rows(
    caller: StatementCaller<'_>,
    core: &Arc<GraphCore>,
) -> Result<Arc<GraphCore>, String> {
    let StatementCaller::Verified {
        authority, graph, ..
    } = caller
    else {
        return Ok(Arc::clone(core));
    };
    let hidden = authority.hidden_rows(core, graph);
    if hidden.is_empty() {
        return Ok(Arc::clone(core));
    }
    let seen = GraphCore::from_snapshot(core.snapshot(), core.version())?;
    hide(&seen, &hidden)?;
    Ok(Arc::new(seen))
}

/// Whether the language of a statement can name the access keys of a row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AccessKeys {
    /// It cannot: a stored row keeps its keys.
    Held,
    /// It can: a change of them is judged by the row rule.
    Judged,
}

/// One write statement between its start and its commit.
pub struct CallerRows<'a> {
    caller: StatementCaller<'a>,
    keys: AccessKeys,
    /// The complete staged image the statement's rows are applied to.
    image: Arc<GraphCore>,
    /// The copy the statement runs on; the image itself for `System`.
    seen: Arc<GraphCore>,
    before: Option<GraphSnapshot>,
    /// The reader whose kept stored-query results the statement answers from and replaces.
    results_of: Option<String>,
    cleared: AtomicBool,
    /// The records the integrity guard wrote for this statement outside its rows.
    log: Mutex<Vec<Vec<u8>>>,
}

impl<'a> CallerRows<'a> {
    /// Start a statement of `caller` over `image`. `graph` is the complete graph the visibility
    /// of a row is decided against; it is `image` itself unless the image holds only a part.
    pub fn open(
        caller: StatementCaller<'a>,
        keys: AccessKeys,
        graph: &Arc<GraphCore>,
        image: Arc<GraphCore>,
    ) -> Result<Self, String> {
        Self::open_with_results(caller, keys, graph, image, None)
    }

    /// [`Self::open`] for the call of a stored query: it also holds the results kept for
    /// `results_of`, which no read shows, not even one of that reader.
    pub fn open_with_results(
        caller: StatementCaller<'a>,
        keys: AccessKeys,
        graph: &Arc<GraphCore>,
        image: Arc<GraphCore>,
        results_of: Option<String>,
    ) -> Result<Self, String> {
        let (seen, before) = match caller {
            StatementCaller::System => (Arc::clone(&image), None),
            StatementCaller::Verified {
                authority,
                graph: name,
                ..
            } => {
                let mut hidden = if Arc::ptr_eq(graph, &image) {
                    authority.hidden_rows(graph, name)
                } else {
                    authority.hidden_among(graph, name, image.node_ids())?
                };
                if let Some(reader) = &results_of {
                    hidden.retain(|id| {
                        let stored = image.get_node_properties(id).unwrap_or_default();
                        !is_result_of(reader, id, &stored)
                    });
                }
                let seen = Arc::new(GraphCore::from_snapshot(image.snapshot(), image.version())?);
                hide(&seen, &hidden)?;
                let before = seen.snapshot();
                (seen, Some(before))
            }
        };
        Ok(Self {
            caller,
            keys,
            image,
            seen,
            before,
            results_of,
            cleared: AtomicBool::new(false),
            log: Mutex::new(Vec::new()),
        })
    }

    /// The rows the statement runs on.
    pub fn core(&self) -> &Arc<GraphCore> {
        &self.seen
    }

    /// The rows as they stood before the statement; `live` stands for them when it sees all.
    pub fn before<'c>(
        &self,
        live: &'c Arc<GraphCore>,
    ) -> Result<std::borrow::Cow<'c, Arc<GraphCore>>, String> {
        match self.before.as_ref() {
            None => Ok(std::borrow::Cow::Borrowed(live)),
            Some(before) => GraphCore::from_snapshot(before.clone(), self.image.version())
                .map(|core| std::borrow::Cow::Owned(Arc::new(core))),
        }
    }

    /// Admit the removal of the whole content of the graph. A caller who is neither the owner of
    /// the graph nor an administrator may do that only while every row is its own; otherwise the
    /// statement is refused as a whole.
    pub fn admit_clear(&self) -> Result<(), String> {
        if let StatementCaller::Verified {
            authority,
            graph,
            graph_owner,
        } = self.caller
        {
            authority
                .row_writer()
                .ok_or_else(|| {
                    "ACCESS_DENIED: a write statement requires a verified caller".to_string()
                })?
                .admit_clear(&self.image, graph, graph_owner)?;
        }
        self.cleared.store(true, Ordering::Release);
        Ok(())
    }

    /// Remove the whole content of the graph, when [`Self::admit_clear`] admits it.
    pub fn clear(&self) -> Result<(), String> {
        self.admit_clear()?;
        // What the guard recorded about the new content outlives the old content.
        self.keep_log(&self.seen);
        self.seen.clear();
        Ok(())
    }

    /// Keep the records the integrity guard wrote to `judged`, a copy the commit does not read.
    pub fn keep_log(&self, judged: &GraphCore) {
        let Some(before) = self.before.as_ref() else {
            return;
        };
        let held: HashSet<&str> = before.nodes.iter().map(|(id, _)| id.as_str()).collect();
        self.log.lock().extend(
            crate::violation_rows::records(judged)
                .into_iter()
                .filter(|(id, _)| !held.contains(id.as_str()))
                .map(|(_, record)| record),
        );
    }

    /// Judge the rows the statement changed and apply them to the image. Nothing is applied when
    /// one of them is refused.
    pub fn settle(self) -> Result<Arc<GraphCore>, String> {
        let (
            StatementCaller::Verified {
                authority, graph, ..
            },
            Some(before),
        ) = (self.caller, self.before.as_ref())
        else {
            return Ok(self.image);
        };
        let writer = authority.row_writer().ok_or_else(|| {
            "ACCESS_DENIED: a write statement requires a verified caller".to_string()
        })?;
        let cleared = self.cleared.load(Ordering::Acquire);
        let seen_before: HashSet<&str> = before.nodes.iter().map(|(id, _)| id.as_str()).collect();
        let judge = RowJudge {
            writer: &writer,
            reader: RowReader::new(&writer, &self.image),
            privileged: writer.privileged(),
            graph,
            keys: self.keys,
            image: &self.image,
            holds_now: &|id| self.seen.has_node(id),
            saw: &|id| seen_before.contains(id),
            results_of: self.results_of.as_deref(),
            cleared,
            empty: GraphCore::new(),
        };
        let mut log = std::mem::take(&mut *self.log.lock());
        if cleared {
            // Every row is new: the graph takes them as they stand, without a row difference.
            let rows = judge.snapshot_after_clear(self.seen.snapshot(), &mut log)?;
            self.image.replace_snapshot(rows)?;
            ViolationLog::append(&[&*self.image], log).apply(&self.image);
            return Ok(self.image);
        }
        let delta = GraphRowDelta::between(before, &self.seen.snapshot())?;
        let (records, operations) = judge.split_log(delta.operations());
        log.extend(records);
        let operations = judge.judge(&operations)?;
        delta.with_operations(operations)?.apply_to(&self.image)?;
        // The numbers of the records follow the log of the graph, which the statement does not see.
        ViolationLog::append(&[&*self.image], log).apply(&self.image);
        Ok(self.image)
    }
}

/// The rows of an import that is too large to be held whole: it is judged and joined to the graph
/// in parts, each of which holds every triple of its subjects (MEDULLA-FEDERATED-QUERY-R747.6).
///
/// A part is judged as the whole is. Whatever a rule reads of the graph it reads from the
/// complete stored rows, and whether a row of another part exists it asks `holds_now`.
pub struct CallerParts<'a> {
    caller: StatementCaller<'a>,
    /// Every stored row of the graph; no part changes it.
    image: Arc<GraphCore>,
    /// The stored rows the caller does not see.
    hidden: HashSet<String>,
    cleared: bool,
}

/// The rows one part leaves, beside those the graph held under the same ids.
pub struct PartRows {
    /// What the graph held under the ids of the part.
    pub before: GraphSnapshot,
    /// What the part leaves under them.
    pub after: GraphSnapshot,
}

impl<'a> CallerParts<'a> {
    /// Start an import of `caller` into the graph with the stored rows `image`. With `replace`
    /// the import takes the place of all of them, when the caller may remove them.
    pub fn open(
        caller: StatementCaller<'a>,
        image: Arc<GraphCore>,
        replace: bool,
    ) -> Result<Self, String> {
        let hidden = match caller {
            StatementCaller::System => HashSet::new(),
            StatementCaller::Verified {
                authority,
                graph,
                graph_owner,
            } => {
                if replace {
                    row_writer_of(authority)?.admit_clear(&image, graph, graph_owner)?;
                }
                authority.hidden_rows(&image, graph)
            }
        };
        Ok(Self {
            caller,
            image,
            hidden,
            cleared: replace,
        })
    }

    /// The stored rows the caller sees, for the integrity guard of the graph. It is a copy, so
    /// what the guard records there is not in the graph yet; see [`Self::records`].
    pub fn seen(&self) -> Result<Arc<GraphCore>, String> {
        let seen = GraphCore::from_snapshot(self.image.snapshot(), self.image.version())?;
        hide(&seen, &self.hidden)?;
        seen.keep_no_records();
        Ok(Arc::new(seen))
    }

    /// The rows of the violation log after the records the guard wrote to `judged`.
    pub fn records(&self, judged: &GraphCore) -> Result<PartRows, String> {
        let new = crate::violation_rows::records(judged)
            .into_iter()
            .filter(|(id, _)| !self.image.has_node(id) || self.hidden.contains(id))
            .map(|(_, record)| record)
            .collect();
        let held = GraphCore::new();
        held.keep_no_records();
        if !self.cleared {
            for (id, record) in crate::violation_rows::records(&self.image) {
                held.add_node(id, record);
            }
        }
        let before = held.snapshot();
        if !(self.cleared && matches!(self.caller, StatementCaller::System)) {
            ViolationLog::append(&[&held], new).apply(&held);
        }
        Ok(PartRows {
            before,
            after: held.snapshot(),
        })
    }

    /// Load one part and judge the rows it changes. `ids` names every row the part writes or
    /// links, `links` the ends of its edges, and `owns` says which rows are the part's own; a row
    /// of another part is only the end of an edge here. `finish` completes the new rows before
    /// they are answered.
    pub fn settle_part(
        &self,
        ids: &BTreeSet<String>,
        links: &BTreeSet<(String, String)>,
        owns: &dyn Fn(&str) -> bool,
        holds_now: &dyn Fn(&str) -> bool,
        load: impl FnOnce(&GraphCore) -> Result<(), String>,
        finish: impl FnOnce(&GraphCore) -> Result<(), String>,
    ) -> Result<PartRows, String> {
        let stored = self.stored_part(ids, links, &|_| true)?;
        let before = if self.cleared {
            GraphCore::new().snapshot()
        } else {
            stored.snapshot()
        };
        let seen = match self.cleared {
            true => self.stored_part(&BTreeSet::new(), &BTreeSet::new(), &|_| false)?,
            false => self.stored_part(ids, links, &|id| !self.hidden.contains(id))?,
        };
        let seen_before = seen.snapshot();
        load(&seen)?;
        let left = match self.caller {
            StatementCaller::System => seen,
            StatementCaller::Verified {
                authority, graph, ..
            } => {
                let writer = row_writer_of(authority)?;
                let judge = RowJudge {
                    writer: &writer,
                    reader: RowReader::new(&writer, &self.image),
                    privileged: writer.privileged(),
                    graph,
                    keys: AccessKeys::Held,
                    image: &self.image,
                    holds_now,
                    saw: &|id| self.image.has_node(id) && !self.hidden.contains(id),
                    results_of: None,
                    cleared: self.cleared,
                    empty: GraphCore::new(),
                };
                self.judged_part(&judge, &seen_before, seen, stored, owns)?
            }
        };
        finish(&left)?;
        let own = |mut rows: GraphSnapshot| {
            rows.nodes.retain(|(id, _)| owns(id));
            rows
        };
        Ok(PartRows {
            before: own(before),
            after: own(left.snapshot()),
        })
    }

    fn judged_part(
        &self,
        judge: &RowJudge<'_>,
        seen_before: &GraphSnapshot,
        seen: GraphCore,
        stored: GraphCore,
        owns: &dyn Fn(&str) -> bool,
    ) -> Result<GraphCore, String> {
        // An id of a record has no word in RDF, so a part holds none.
        if self.cleared {
            let mut rows = seen.snapshot();
            for (id, blob) in rows.nodes.iter_mut().filter(|(id, _)| owns(id)) {
                *blob = Arc::new(judge.node_after_clear(id, blob)?);
            }
            return GraphCore::from_snapshot(rows, self.image.version());
        }
        let delta = GraphRowDelta::between(seen_before, &seen.snapshot())?;
        let mut own = Vec::with_capacity(delta.operations().len());
        for operation in delta.operations() {
            match operation {
                Method::AddNode { node_id, .. } if !owns(node_id) => {
                    // The end of an edge; its own part judges and writes it.
                    if !stored.has_node(node_id) {
                        stored.add_node(node_id.clone(), empty_row());
                    }
                }
                other => own.push(other.clone()),
            }
        }
        let judged = judge.judge(&own)?;
        delta.with_operations(judged)?.apply_to(&stored)?;
        Ok(stored)
    }

    /// The stored rows `ids` that `sees` admits, and the stored edges of `links` between them.
    fn stored_part(
        &self,
        ids: &BTreeSet<String>,
        links: &BTreeSet<(String, String)>,
        sees: &dyn Fn(&str) -> bool,
    ) -> Result<GraphCore, String> {
        let part = GraphCore::new();
        part.keep_no_records();
        let mut transaction = part.txn();
        let held = |id: &str| self.image.has_node(id) && sees(id);
        for id in ids.iter().filter(|id| held(id)) {
            let row = self
                .image
                .get_node_properties_checked(id)
                .map_err(|error| error.to_string())?;
            transaction.add_node(id.clone(), row.unwrap_or_default());
        }
        for (source, target) in links.iter().filter(|(s, t)| held(s) && held(t)) {
            for row in self.image.get_edge_properties(source, target) {
                transaction.add_edge(source.clone(), target.clone(), row)?;
            }
        }
        drop(transaction);
        Ok(part)
    }
}

/// The row of a node that a link names and nobody describes.
fn empty_row() -> Vec<u8> {
    vec![0x80]
}

fn row_writer_of(authority: &GraphReadAuthority) -> Result<RowWriter<'_>, String> {
    authority
        .row_writer()
        .ok_or_else(|| "ACCESS_DENIED: a write statement requires a verified caller".to_string())
}

/// Take the rows `hidden` out of `seen`.
pub(crate) fn hide(seen: &GraphCore, hidden: &HashSet<String>) -> Result<(), String> {
    if hidden.is_empty() {
        return Ok(());
    }
    let mut transaction = seen.txn();
    for id in hidden {
        transaction.remove_node(id.clone());
    }
    drop(transaction);
    let mut semantic = seen.semantic_store.write();
    for id in hidden {
        semantic.remove_embedding(id);
    }
    Ok(())
}

/// The start of the id of every kept stored-query result; the rest is
/// `<name>:<version>:<reader>:<arguments>`.
pub const RESULT_ID_PREFIX: &str = "stored_query_result:";

/// Whether the row is a result the engine keeps for `reader`. Whoever else writes a row is named
/// in it as its owner, so a row with an owner is none, whatever its id says.
pub(crate) fn is_result_of(reader: &str, id: &str, stored: &[u8]) -> bool {
    id.starts_with(RESULT_ID_PREFIX)
        && id.rsplit(':').nth(1) == Some(reader)
        && !names_an_owner(stored)
}

fn is_marker(id: &str, graph: &str) -> bool {
    id.strip_prefix(GRAPH_MARKER_PREFIX) == Some(graph)
}

type Row = Map<String, Value>;

fn decode(blob: &[u8]) -> Option<Row> {
    if blob.is_empty() {
        return Some(Row::new());
    }
    match medulla_types::msgpack::decode_property_value(blob) {
        Ok(Value::Object(row)) => Some(row),
        _ => None,
    }
}

fn encode(row: Row) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(&Value::Object(row)).map_err(|error| format!("encode node: {error}"))
}

/// The stamps of the engine that say whose row it is.
const OWN_STAMPS: [&str; 3] = [
    medulla_graph_core::rls::RLS_OWNER_ID_KEY,
    medulla_graph_core::rls::RLS_OWNER_KEY,
    NODE_TENANT_PROPERTY,
];

/// `blob` with the owner and the tenant of the `stored` row, when `agent` owns that row and wrote
/// it anew, as an insert does: such a row carries none of the stamps. When it says nothing about
/// its readers either, it keeps the stored ones, so a private row is not opened by leaving that
/// out. A statement that takes the owner away from the stored row leaves its tenant there; it
/// stays as written and is refused.
fn keep_own_stamps(stored: &[u8], blob: Vec<u8>, agent: &str) -> Result<Vec<u8>, String> {
    let (Some(held), Some(mut row)) = (decode(stored), decode(&blob)) else {
        return Ok(blob);
    };
    let anew = held.contains_key(OWN_STAMPS[2])
        && OWN_STAMPS.iter().all(|stamp| !row.contains_key(*stamp));
    if !anew || !medulla_row_guards::authority_guard::row_owned_by(stored, agent) {
        return Ok(blob);
    }
    if ACCESS_KEYS.iter().all(|key| !row.contains_key(*key)) {
        carry_access(Some(stored), &mut row);
    }
    for stamp in OWN_STAMPS {
        if let Some(value) = held.get(stamp) {
            row.insert(stamp.to_string(), value.clone());
        }
    }
    encode(row)
}

/// The judgement of one statement's row difference.
struct RowJudge<'a> {
    writer: &'a RowWriter<'a>,
    /// The read rule over the image.
    reader: RowReader<'a>,
    privileged: bool,
    graph: &'a str,
    keys: AccessKeys,
    image: &'a GraphCore,
    /// Whether the statement left a row under an id.
    holds_now: &'a dyn Fn(&str) -> bool,
    /// Whether the statement could see the row an id had before it.
    saw: &'a dyn Fn(&str) -> bool,
    results_of: Option<&'a str>,
    cleared: bool,
    /// The graph after a clear: a new row is judged against it.
    empty: GraphCore,
}

impl RowJudge<'_> {
    /// The records of the integrity guard among `operations`, and the other operations. RDF has
    /// no word for the id of a record, so only the guard writes one there; in any other language
    /// the row may come from the statement, and it is judged.
    fn split_log(&self, operations: &[Method]) -> (Vec<Vec<u8>>, Vec<Method>) {
        let mut records = Vec::new();
        let mut rows = Vec::with_capacity(operations.len());
        for operation in operations {
            match operation {
                Method::AddNode {
                    node_id,
                    properties_msgpack,
                } if self.keys == AccessKeys::Held && is_record(node_id) => {
                    records.push(properties_msgpack.clone());
                }
                Method::RemoveNode { node_id }
                    if self.keys == AccessKeys::Held && is_record(node_id) => {}
                other => rows.push(other.clone()),
            }
        }
        (records, rows)
    }

    fn judge(&self, operations: &[Method]) -> Result<Vec<Method>, String> {
        let mut admitted = Vec::with_capacity(operations.len());
        let mut unseen_edges: HashMap<(&str, &str), Vec<Vec<u8>>> = HashMap::new();
        let removed: BTreeSet<&str> = operations
            .iter()
            .filter_map(|operation| match operation {
                Method::RemoveNode { node_id } => Some(node_id.as_str()),
                _ => None,
            })
            .collect();
        for operation in operations {
            if !self.privileged {
                refuse_marked_edge(operation)?;
                // A link is a part of the row it starts at (MEDULLA-IDENTITY-R760.35). The links
                // of a removed row end with it, whoever wrote them.
                for (source, target) in edges_of(operation)? {
                    if ![&source, &target]
                        .iter()
                        .any(|end| removed.contains(end.as_str()))
                    {
                        self.reader.refuse_reading_only(&source)?;
                    }
                }
                self.writer
                    .refuse_domain_of_others(&self.reader, operation)?;
            }
            match operation {
                Method::AddNode {
                    node_id,
                    properties_msgpack,
                } => {
                    if let Some(properties_msgpack) = self.node(node_id, properties_msgpack)? {
                        admitted.push(Method::AddNode {
                            node_id: node_id.clone(),
                            properties_msgpack,
                        });
                    }
                }
                Method::RemoveNode { .. } => {
                    self.refuse(operation)?;
                    admitted.push(operation.clone());
                }
                Method::AddEmbedding { node_id, .. } => {
                    if self.reader.hides(node_id) {
                        return Err(absent(node_id));
                    }
                    admitted.push(operation.clone());
                }
                // The edges of a withheld row tell their relation only, so a statement would
                // write them back without what it could not read.
                Method::AddEdge {
                    source_id,
                    target_id,
                    ..
                }
                | Method::RemoveEdge {
                    source_id,
                    target_id,
                    ..
                } if self.withholds(source_id) || self.withholds(target_id) => {
                    let end = if self.withholds(source_id) {
                        source_id
                    } else {
                        target_id
                    };
                    return Err(absent(end));
                }
                Method::AddEdge {
                    source_id,
                    target_id,
                    properties_msgpack,
                } if self.collides(source_id) || self.collides(target_id) => {
                    for id in [source_id, target_id] {
                        if !self.privileged && self.collides(id) && self.holds_content(id) {
                            return Err(absent(id));
                        }
                    }
                    // The statement could not see that the link already stands.
                    let held = unseen_edges
                        .entry((source_id, target_id))
                        .or_insert_with(|| self.image.get_edge_properties(source_id, target_id));
                    if !held.contains(properties_msgpack) {
                        held.push(properties_msgpack.clone());
                        admitted.push(operation.clone());
                    }
                }
                _ => admitted.push(operation.clone()),
            }
        }
        Ok(admitted)
    }

    fn refuse(&self, method: &Method) -> Result<(), String> {
        if !self.privileged {
            refuse_engine_ids(method, EngineRows::Nothing)?;
            self.writer
                .refuse_unprivileged(&self.reader, method, false)?;
        }
        self.writer.refuse_marked(&self.reader, method)?;
        self.refuse_unregistered(method)
    }

    /// Refuse a marking nobody registered. The statement may register it itself.
    fn refuse_unregistered(&self, method: &Method) -> Result<(), String> {
        self.writer
            .refuse_unregistered(&self.reader, method, &|node| {
                (self.holds_now)(node) || (!self.cleared && self.image.has_node(node))
            })
    }

    /// Whether the image holds a row under `id` whose markings the writer lacks.
    fn withholds(&self, id: &str) -> bool {
        match self.image.stored_row(id) {
            StoredRow::Absent => false,
            StoredRow::Unreadable => true,
            StoredRow::Row(stored) => self.reader.withholds(&stored),
        }
    }

    /// Whether the image holds a row under `id` that the statement did not see.
    fn collides(&self, id: &str) -> bool {
        !(self.saw)(id) && self.image.has_node(id)
    }

    /// Whether the image holds more than a name under `id`: a row a link once named and nobody
    /// described, and the marker of the graph, tell nothing.
    fn holds_content(&self, id: &str) -> bool {
        !is_marker(id, self.graph)
            && self
                .image
                .get_node_properties(id)
                .and_then(|blob| decode(&blob))
                .is_none_or(|row| row.keys().any(|key| !HELD_KEYS.contains(&key.as_str())))
    }

    /// The row to write under `id`, or `None` when the statement writes nothing to it. A
    /// statement writes no content to a row it could not see, whatever its writer may do: the
    /// merge would drop the values it never read (MEDULLA-IDENTITY-R760.9).
    fn node(&self, id: &str, blob: &[u8]) -> Result<Option<Vec<u8>>, String> {
        // The marker of the graph is the engine's own row, and it never changes.
        if is_marker(id, self.graph) && self.image.has_node(id) {
            return Ok(None);
        }
        if self.collides(id) {
            // A link names its target without writing it.
            if decode(blob).unwrap_or_default().is_empty() {
                return Ok(None);
            }
            return Err(absent(id));
        }
        if self.results_of.is_some_and(|reader| {
            let stored = self.image.get_node_properties(id);
            is_result_of(reader, id, blob)
                && stored.is_none_or(|stored| is_result_of(reader, id, &stored))
        }) {
            return Ok(Some(blob.to_vec()));
        }
        let blob = if self.image.has_node(id) {
            let stored = self.image.get_node_properties(id).unwrap_or_default();
            self.keep_keys(&stored, blob.to_vec())?
        } else {
            blob.to_vec()
        };
        self.refuse(&Method::AddNode {
            node_id: id.to_string(),
            properties_msgpack: blob.clone(),
        })?;
        Ok(Some(blob))
    }

    /// The rows a statement wrote after it cleared the graph, each judged as a creation. The
    /// records of the integrity guard among them go to `log`.
    fn snapshot_after_clear(
        &self,
        mut rows: GraphSnapshot,
        log: &mut Vec<Vec<u8>>,
    ) -> Result<GraphSnapshot, String> {
        let written = std::mem::take(&mut rows.nodes);
        rows.nodes.reserve(written.len());
        for (id, blob) in written {
            if self.keys == AccessKeys::Held && is_record(&id) {
                log.push(blob.to_vec());
                continue;
            }
            let row = self.node_after_clear(&id, &blob)?;
            let blob = if row == *blob { blob } else { Arc::new(row) };
            rows.nodes.push((id, blob));
        }
        Ok(rows)
    }

    /// A row written after the statement cleared the graph: a creation, judged as one. An id the
    /// graph held before keeps its ownership and access keys.
    fn node_after_clear(&self, id: &str, blob: &[u8]) -> Result<Vec<u8>, String> {
        let method = Method::AddNode {
            node_id: id.to_string(),
            properties_msgpack: blob.to_vec(),
        };
        if !self.privileged {
            refuse_engine_ids(&method, EngineRows::Nothing)?;
            let empty = RowReader::new(self.writer, &self.empty);
            self.writer.refuse_unprivileged(&empty, &method, false)?;
        }
        self.refuse_unregistered(&method)?;
        match self.image.get_node_properties(id) {
            Some(stored) => self.keep_keys(&stored, blob.to_vec()),
            None => Ok(blob.to_vec()),
        }
    }

    /// `blob` with the ownership and access keys of the stored row it replaces.
    fn keep_keys(&self, stored: &[u8], blob: Vec<u8>) -> Result<Vec<u8>, String> {
        if self.keys == AccessKeys::Judged && !self.cleared {
            return keep_own_stamps(stored, blob, self.writer.agent);
        }
        let held = decode(stored).unwrap_or_default();
        let Some(mut row) = decode(&blob) else {
            return Ok(blob);
        };
        let mut changed = false;
        for key in HELD_KEYS {
            if row.get(key) == held.get(key) {
                continue;
            }
            changed = true;
            match held.get(key) {
                Some(value) => row.insert(key.to_string(), value.clone()),
                None => row.remove(key),
            };
        }
        if changed {
            encode(row)
        } else {
            Ok(blob)
        }
    }
}

/// The private rules the white-box tests in `medulla-server-api-knob-config-tests` read.
#[cfg(any(test, feature = "test-support"))]
pub mod test_access {
    use super::*;

    /// [`super::missing_id`].
    pub fn missing_id(core: &GraphCore, id: &str) -> String {
        super::missing_id(core, id)
    }

    /// [`super::absent`].
    pub fn absent(node_id: &str) -> String {
        super::absent(node_id)
    }

    /// [`super::decode`].
    pub fn decode(blob: &[u8]) -> Option<Map<String, Value>> {
        super::decode(blob)
    }

    /// [`super::keep_own_stamps`].
    pub fn keep_own_stamps(stored: &[u8], blob: Vec<u8>, agent: &str) -> Result<Vec<u8>, String> {
        super::keep_own_stamps(stored, blob, agent)
    }

    impl CallerRows<'_> {
        /// Say that the statement cleared the graph.
        pub fn mark_cleared_for_test(&self) {
            self.cleared.store(true, Ordering::Release);
        }
    }
}
