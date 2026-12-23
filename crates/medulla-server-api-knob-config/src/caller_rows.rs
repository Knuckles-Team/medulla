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
use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_catalog_types::fleet_catalog::registry_record_fields;
use medulla_graph_core::graph::{edge_endpoint_not_found, GraphCore, GraphSnapshot};
use medulla_graph_core::rls::{
    markings_of_scopes, required_markings, source_access, RequiredMarkings, HELD_KEYS,
    MARKINGS_KEY, SOURCE_ACCESS_MARKINGS_KEY,
};
use medulla_graph_core::row_markings::{missing_markings, piece_of};
use medulla_isolation::isolation::row_write::WriteShape;
use medulla_isolation::isolation::steward_rows::{stewarded_assets, writes_only_approval_fields};
use medulla_isolation::isolation::IsolationLayer;
use medulla_kernel::authority_guard::{
    carry_access, forges_the_engine_mark, is_conversation_of_others, keep_stored_access,
    refuse_authority_forgery, refuse_forged_schedule, refuse_forged_stamps,
    refuse_server_registration, WriteCaller, ACCESS_KEYS, ENGINE_RECORD_KEY, THREAD_ID_PREFIX,
};
use medulla_kernel::governance_guard::{refuse_changed_markings, refuse_unregistered_markings};
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_kernel::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use medulla_kernel::sealed_guard::{written_nodes, StoredNodeRows};
use medulla_protocol_types::protocol::{Method, RowsOf};
use medulla_query_types::wire::BatchOperation;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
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
}

impl RowWriter<'_> {
    /// Whether this write is the synchronization of a source over a record it brought in itself:
    /// `System`, or the identity the record or its owner names. Whoever else ingests is judged
    /// like any writer.
    fn follows_the_source(&self, stored: &[u8]) -> bool {
        marked_row_work() == Some(MarkedRowWork::SourceSync)
            && (self.isolation.is_system(self.agent)
                || crate::mutation_batch::node_stamp::row_owned_by(stored, self.agent)
                || medulla_kernel::ingest_rows::brought_in_by(stored).as_deref()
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
        let reader = RowReader::keeping(self, core, kept);
        if !reader.privileged {
            refuse_engine_ids(method, kept)?;
            self.refuse_unprivileged(&reader, method, admission_follows)?;
        } else if let Some(id) = edge_ends(&reader, method)?.first() {
            return Err(absent(id));
        }
        self.refuse_marked(&reader, method)?;
        self.refuse_unregistered(&reader, method, &|node| core.has_node(node))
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
        if let RowsOf::Known(rows) = method.rows()? {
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
        if let Some(id) = edge_ends(reader, method)?.first() {
            return Err(absent(id));
        }
        refuse_marked_edge(method)?;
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
                None => WriteShape::Whole,
            };
            // The supplier captures only the shared core reference, so it is Copy:
            // passing it by value copies it, and the steward rule's capture plus
            // the next iteration still see `assignments`.
            let sees =
                self.isolation
                    .writer_sees_row(caller, &node_id, &stored, shape, assignments);
            // Judged here too, before a later rule can tell what the row holds.
            let sees = sees
                || reader.synchronizes(&node_id, &stored)
                || reader.counts(&node_id, &stored)
                || reader.keeps_tenant_record(&stored)
                || reader.keeps_participants(&stored);
            // The review of a claim is the work of the asset's steward, whoever owns the asset.
            let stamps = stamps_a_claim(method);
            let sees = sees || (stamps && reader.stewards(&node_id));
            // The registry has judged the caller itself; its tenant and markings are judged here.
            let sees = sees
                || fields
                    .as_ref()
                    .is_some_and(|fields| is_a_registry_write(&node_id, &stored, fields));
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
        }
        if let Method::Batch { operations } = method {
            for operation in operations {
                self.refuse_unprivileged(reader, &Method::from(operation), false)?;
            }
        }
        match method.rows()? {
            RowsOf::Known(rows) => {
                if let Some(id) = rows.embeddings.iter().find(|id| reader.hides(id)) {
                    return Err(absent(id));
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
                privileged: false,
                steward_may_change: &steward_may_change,
                own_metadata,
            },
        )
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

    /// `method` with every row it names that the writer cannot read, an end of an edge included,
    /// replaced by an id the graph does not hold, so the write answers and does exactly what it
    /// does for a missing row.
    pub fn with_readable_ends(&self, core: &GraphCore, method: Method) -> Result<Method, String> {
        let reader = RowReader::new(self, core);
        let method = if reader.privileged {
            method
        } else {
            self.with_stored_access(core, method)?
        };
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

    /// The pending rows of `label` a claim of this writer passes over. `first` ends the search at
    /// the row a single claim takes; a batch may take more than one.
    pub fn unclaimable(&self, core: &GraphCore, label: &str, first: bool) -> Vec<String> {
        let mut hidden = Vec::new();
        let reader = RowReader::new(self, core);
        for id in core.pending_rows(label) {
            if reader.hides(&id) {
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
        let reader = RowReader::keeping(self, stored, kept);
        if !reader.privileged {
            refuse_log_changes(stored, operations)?;
        }
        for operation in operations {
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
            if before.is_some_and(|before| {
                !keeps(&before) && !self.changes(&reader, id, &before, written)
            }) {
                return Err(absent(id));
            }
            self.refuse_forged_access(stored, operation, &|row| self.owns_record(row))?;
        }
        Ok(())
    }

    /// Whether the writer may turn the stored row `before` into `written`, or remove it.
    fn changes(
        &self,
        reader: &RowReader<'_>,
        id: &str,
        before: &[u8],
        written: Option<&[u8]>,
    ) -> bool {
        let names = written.map(|written| changed_fields(before, written));
        let names: Option<Vec<&str>> = names
            .as_ref()
            .map(|names| names.iter().map(String::as_str).collect());
        let shape = match &names {
            Some(names) => WriteShape::Fields(names),
            None => WriteShape::Whole,
        };
        let sees = self
            .isolation
            .writer_sees_row(self.agent, id, before, shape, || {
                stored_assignments(reader.core)
            })
            || (is_a_claim_stamp(before, written) && reader.stewards(id))
            || written
                .is_some_and(|row| is_a_registry_write(id, before, &changed_fields(before, row)));
        sees && reader.source_verdict(before) != Some(false) && reader.tenant_admits(before)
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

    /// Admit the deletion of the graph `core`. Only `System` and an administrator delete a graph
    /// that holds a row whose marking they lack, so that a graph nobody can read any more can
    /// still be removed (MEDULLA-IDENTITY-R944).
    pub fn admit_delete(&self, core: &GraphCore) -> Result<(), String> {
        if self.privileged() {
            return Ok(());
        }
        self.refuse_marked_removal(&RowReader::new(self, core))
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
        if graph_owner == Some(self.agent) || self.privileged() {
            return Ok(());
        }
        let holds_rows_of_others = core.node_ids().iter().any(|id| {
            !is_marker(id, graph)
                && core.get_node_properties(id).is_none_or(|row| {
                    !crate::mutation_batch::node_stamp::row_owned_by(&row, self.agent)
                })
        });
        if holds_rows_of_others {
            return Err(format!(
                "ACCESS_DENIED: graph '{graph}' holds rows of others; only its owner or an administrator may clear it"
            ));
        }
        Ok(())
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
            Ok(None) => self.core.has_node(id) && !self.reads(id, &[]),
            Err(_) => true,
        }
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
        // An edge of an ingest may end at any row the engine keeps; the row stays as it is.
        let engine =
            marked_row_work() == Some(MarkedRowWork::SourceSync) && self.is_of_the_engine(stored);
        if self.privileged
            || engine
            || self.synchronizes(id, stored)
            || self.counts(id, stored)
            || self.links_to_tenant_record(stored)
            || self.keeps_participants(stored)
            || self.joins_a_thread(id, stored)
        {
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
        let document =
            piece_of(stored).and_then(|piece| self.core.get_node_properties(piece.document_id()?));
        let judged = document.as_deref().unwrap_or(stored);
        missing_markings(judged, held).is_some() && !self.writer.follows_the_source(judged)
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
                && medulla_kernel::ingest_rows::is_shared_by_ingests(id, stored))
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

/// Refuse a row under an id that only the queue, the finance or the conversation operations write,
/// unless `kept` says the judged operation is one (MEDULLA-IDENTITY-R760.17).
fn refuse_reserved_id(id: &str, kept: EngineRows) -> Result<(), String> {
    let writer = if medulla_graph_core::broker_keys::is_queue_row(id) {
        (kept != EngineRows::QueueRows).then_some("queue and stream")
    } else if medulla_finance_types::wire_finance::is_finance_record_id(id) {
        (kept != EngineRows::FinanceRecords).then_some("finance")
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
    if let RowsOf::Known(rows) = method.rows()? {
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

fn batch_operations(operations_msgpack: &[u8]) -> Result<Vec<Value>, String> {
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
        let judge = RowJudge {
            writer: &writer,
            reader: RowReader::new(&writer, &self.image),
            privileged: writer.privileged(),
            graph,
            keys: self.keys,
            image: &self.image,
            seen: &self.seen,
            seen_before: before.nodes.iter().map(|(id, _)| id.as_str()).collect(),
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

/// Take the rows `hidden` out of `seen`. The mutation ledger stays the one of the image, so the
/// statement's own entries are the only ones it adds.
pub(crate) fn hide(seen: &GraphCore, hidden: &HashSet<String>) -> Result<(), String> {
    if hidden.is_empty() {
        return Ok(());
    }
    let ledger = seen.ledger_len();
    let mut transaction = seen.txn();
    for id in hidden {
        transaction.remove_node(id.clone());
    }
    drop(transaction);
    let mut semantic = seen.semantic_store.write();
    for id in hidden {
        semantic.remove_embedding(id);
    }
    drop(semantic);
    seen.replace_ledger_suffix(ledger, &[])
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
    if !anew || !medulla_kernel::authority_guard::row_owned_by(stored, agent) {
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
    /// The rows as the statement left them.
    seen: &'a GraphCore,
    seen_before: HashSet<&'a str>,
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
        for operation in operations {
            if !self.privileged {
                refuse_marked_edge(operation)?;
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
                self.seen.has_node(node) || (!self.cleared && self.image.has_node(node))
            })
    }

    /// Whether the image holds a row under `id` whose markings the writer lacks.
    fn withholds(&self, id: &str) -> bool {
        self.image
            .get_node_properties(id)
            .is_some_and(|stored| self.reader.withholds(&stored))
    }

    /// Whether the image holds a row under `id` that the statement did not see.
    fn collides(&self, id: &str) -> bool {
        !self.seen_before.contains(id) && self.image.has_node(id)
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
        if self.collides(id) {
            // A link names its target without writing it, and the marker of the graph is the
            // engine's own row.
            if decode(blob).unwrap_or_default().is_empty() || is_marker(id, self.graph) {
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

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;
    use crate::authority_context::VerifiedRequestContext;
    use medulla_identity_core_types::acl::{AgentIdentity, AgentRole};
    use serde_json::json;

    fn blob(row: Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&row).unwrap()
    }

    /// An owner that writes its row anew stays its owner. Whoever else writes it, and whoever
    /// takes only the owner away, gets the row as written, and the row rule judges that.
    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_row_written_anew_by_its_owner_keeps_its_owner_and_its_readers() {
        let stored = blob(
            json!({"_owner_id": "alice", "tenant": "acme", "text": "old",
            "_shared_scope": "private"}),
        );
        let written = |row: Value, agent: &str| {
            let kept = keep_own_stamps(&stored, blob(row), agent).unwrap();
            Value::Object(decode(&kept).unwrap())
        };
        assert_eq!(
            written(json!({"text": "new"}), "alice"),
            json!({"_owner_id": "alice", "tenant": "acme", "text": "new",
                "_shared_scope": "private"})
        );
        // What the owner says about the readers counts as it says it.
        assert_eq!(
            written(json!({"text": "new", "_shared_scope": "commons"}), "alice"),
            json!({"_owner_id": "alice", "tenant": "acme", "text": "new",
                "_shared_scope": "commons"})
        );
        for (row, agent) in [
            (json!({"text": "new"}), "bob"),
            (json!({"text": "new", "tenant": "acme"}), "alice"),
            (json!({"text": "new", "_owner_id": "bob"}), "alice"),
            (json!({"text": "new", "_owner": "bob"}), "alice"),
        ] {
            assert_eq!(written(row.clone(), agent), row, "{agent}");
        }
        let without_tenant = blob(json!({"_owner_id": "alice", "text": "old"}));
        let row = blob(json!({"text": "new"}));
        assert_eq!(
            keep_own_stamps(&without_tenant, row.clone(), "alice"),
            Ok(row)
        );
    }

    fn row(core: &GraphCore, id: &str) -> Value {
        medulla_types::msgpack::decode_property_value(&core.get_node_properties(id).unwrap())
            .unwrap()
    }

    fn authority(agent: &str) -> GraphReadAuthority {
        let mut isolation = IsolationLayer::new();
        for agent_id in ["alice", "bob"] {
            isolation.register_agent(AgentIdentity {
                agent_id: agent_id.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: Vec::new(),
            });
        }
        GraphReadAuthority::from_verified(
            &VerifiedRequestContext::verified_for_test(agent),
            &isolation,
        )
        .unwrap()
    }

    /// `private` is read by alice only, `shared` by every reader; alice owns both.
    fn image() -> Arc<GraphCore> {
        let core = GraphCore::new();
        core.add_node(
            "private".into(),
            blob(json!({"_owner_id": "alice", "_shared_scope": "private", "text": "one"})),
        );
        core.add_node(
            "shared".into(),
            blob(json!({"_owner_id": "alice", "text": "two"})),
        );
        Arc::new(core)
    }

    fn open<'a>(
        authority: &'a GraphReadAuthority,
        owner: Option<&'a str>,
        core: &Arc<GraphCore>,
    ) -> CallerRows<'a> {
        let caller = StatementCaller::of(Some(authority), core, "g", owner).unwrap();
        CallerRows::open(caller, AccessKeys::Held, core, Arc::clone(core)).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_statement_runs_on_the_rows_its_caller_may_read() {
        let (alice, bob, core) = (authority("alice"), authority("bob"), image());
        assert!(open(&alice, None, &core).core().has_node("private"));
        let rows = open(&bob, None, &core);
        assert!(!rows.core().has_node("private"));
        assert!(rows.core().has_node("shared"));
        // Settling a statement that changed nothing leaves every row in place.
        assert!(rows.settle().unwrap().has_node("private"));
        let refusal = StatementCaller::of(None, &core, "g", None).err().unwrap();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[cfg(feature = "security")]
    #[test]
    fn a_stored_query_call_holds_the_results_kept_for_its_reader_only() {
        let bob = authority("bob");
        let reader = bob.result_reader();
        let own = format!("{RESULT_ID_PREFIX}q:1:{reader}:args");
        let other = format!(
            "{RESULT_ID_PREFIX}q:1:{}:args",
            authority("eve").result_reader()
        );
        let planted = format!("{RESULT_ID_PREFIX}q:2:{reader}:args");
        let image = image();
        image.add_node(own.clone(), blob(json!({"tenant": "acme", "n": 1})));
        image.add_node(other.clone(), blob(json!({"tenant": "acme", "n": 1})));
        image.add_node(
            planted.clone(),
            blob(json!({"tenant": "acme", "_owner_id": "eve"})),
        );
        let open = |results_of: Option<String>| {
            CallerRows::open_with_results(
                StatementCaller::Verified {
                    authority: &bob,
                    graph: "g",
                    graph_owner: None,
                },
                AccessKeys::Judged,
                &image,
                Arc::new(GraphCore::from_snapshot(image.snapshot(), image.version()).unwrap()),
                results_of,
            )
            .unwrap()
        };
        assert!(!open(None).core().has_node(&own));
        let call = open(Some(reader));
        assert!(call.core().has_node(&own));
        assert!(!call.core().has_node(&other) && !call.core().has_node(&planted));
        call.core()
            .add_node(own.clone(), blob(json!({"tenant": "acme", "n": 2})));
        assert_eq!(row(&call.settle().unwrap(), &own)["n"], 2);
    }

    #[test]
    fn a_change_of_an_unreadable_row_answers_like_an_absent_one() {
        let (bob, core) = (authority("bob"), image());
        let rows = open(&bob, None, &core);
        rows.core()
            .add_node("private".into(), blob(json!({"text": "changed"})));
        assert_eq!(rows.settle().err().unwrap(), absent("private"));
        assert_eq!(row(&core, "private")["text"], "one");
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R794.1
    #[test]
    fn a_guard_record_joins_the_log_the_statement_does_not_see() {
        use crate::violation_rows::{records, LABEL};
        let (bob, core) = (authority("bob"), image());
        let record = |text: &str| blob(json!({"type": LABEL, "message": text}));
        ViolationLog::append(&[&*core], vec![record("old")]).apply(&core);
        let id = records(&core)[0].0.clone();

        // The guard numbers its record on the rows the statement sees, which hold no log.
        let rows = open(&bob, None, &core);
        assert!(!rows.core().has_node(&id));
        ViolationLog::append(&[&**rows.core()], vec![record("new")]).apply(rows.core());
        let settled = rows.settle().unwrap();
        let log = records(&settled);
        assert_eq!(log.len(), 2);
        assert_eq!(row(&settled, &log[0].0)["message"], "old");
        assert_eq!(row(&settled, &log[1].0)["message"], "new");

        // A caller writes no such row itself.
        let forged = Method::AddNode {
            node_id: "__icv_violation__:00000000000000000009".into(),
            properties_msgpack: record("forged"),
        };
        let writer = bob.row_writer().unwrap();
        assert!(writer.refuse(&core, &forged).is_err());
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn an_edge_needs_the_right_to_read_both_ends() {
        let (bob, core) = (authority("bob"), image());
        core.add_edge("shared".into(), "private".into(), blob(json!({})))
            .unwrap();
        let writer = bob.row_writer().unwrap();
        let add = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({})),
        };
        assert_eq!(
            writer.refuse(&core, &add("shared", "private")).unwrap_err(),
            edge_endpoint_not_found("Target", "private")
        );
        // A missing end is refused by the write itself.
        writer.refuse(&core, &add("shared", "none")).unwrap();
        let remove = Method::RemoveEdge {
            source_id: "shared".into(),
            target_id: "private".into(),
            relationship: None,
        };
        let Method::RemoveEdge { target_id, .. } =
            writer.with_readable_ends(&core, remove.clone()).unwrap()
        else {
            panic!("a removal stays a removal");
        };
        assert!(!core.has_node(&target_id));
        let alice = authority("alice");
        let kept = alice.row_writer().unwrap();
        assert!(matches!(
            kept.with_readable_ends(&core, remove).unwrap(),
            Method::RemoveEdge { target_id, .. } if target_id == "private"
        ));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_missing_id_passes_the_rules_of_the_id_it_stands_for() {
        let core = GraphCore::new();
        for id in ["n", "node", "a-longer-id", "\u{e9}\u{e9}\u{e9}"] {
            core.add_node(id.into(), Vec::new());
            let first = missing_id(&core, id);
            core.add_node(first.clone(), Vec::new());
            let second = missing_id(&core, id);
            assert!(!core.has_node(&second) && first != second);
            assert!(second.len() <= id.len().max(2), "{second}");
            assert!(!second.chars().any(char::is_control));
        }
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn an_envelope_edge_with_an_unreadable_end_names_the_id_the_caller_sent() {
        let (bob, core) = (authority("bob"), image());
        let mut ends = ReplacedEnds::default();
        let add = Method::AddEdge {
            source_id: "shared".into(),
            target_id: "private".into(),
            properties_msgpack: Vec::new(),
        };
        let writer = bob.row_writer().unwrap();
        let Method::AddEdge {
            source_id,
            target_id,
            ..
        } = writer
            .with_readable_envelope_ends(&core, add, &mut ends)
            .unwrap()
        else {
            panic!("a new edge stays a new edge");
        };
        assert_eq!(source_id, "shared");
        assert!(!core.has_node(&target_id));
        assert_eq!(ends.restore(&format!("'{target_id}' x")), "'private' x");
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn every_replaced_id_is_named_again_as_it_was_sent() {
        let core = GraphCore::new();
        let mut ends = ReplacedEnds::default();
        let sent: Vec<String> = (0..12).map(|number| format!("row-{number:02}")).collect();
        let missing: Vec<String> = sent
            .iter()
            .map(|id| ends.stand_in(&core, id.clone()))
            .collect();
        assert_eq!(missing.iter().collect::<HashSet<_>>().len(), sent.len());
        assert_eq!(ends.stand_in(&core, sent[3].clone()), missing[3]);
        assert_eq!(
            ends.sent().collect::<Vec<_>>(),
            sent.iter().collect::<Vec<_>>()
        );
        assert_eq!(ends.restore(&missing.join(" ")), sent.join(" "));
        // Another graph of the transaction holds a node under the first id.
        let other = GraphCore::new();
        other.add_node(missing[3].clone(), Vec::new());
        let second = ends.stand_in(&other, sent[3].clone());
        assert!(!other.has_node(&second) && !missing.contains(&second));
        let both = format!("{} {second}", missing[3]);
        assert_eq!(ends.restore(&both), format!("{0} {0}", sent[3]));
        let stored = rmp_serde::to_vec_named(&ends).unwrap();
        let read: ReplacedEnds = rmp_serde::from_slice(&stored).unwrap();
        assert_eq!(read.restore(&missing[11]), sent[11]);
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_link_to_an_unreadable_row_leaves_that_row_as_it_is() {
        let (bob, core) = (authority("bob"), image());
        let before = row(&core, "private");
        let link = open(&bob, None, &core);
        link.core().add_node("private".into(), Vec::new());
        link.core()
            .add_edge("shared".into(), "private".into(), blob(json!({})))
            .unwrap();
        assert_eq!(link.settle().err().unwrap(), absent("private"));
        let rows = open(&bob, None, &core);
        rows.core().add_node("private".into(), Vec::new());
        rows.core()
            .add_node("mine".into(), blob(json!({"text": "b"})));
        let settled = rows.settle().unwrap();
        assert_eq!(row(&settled, "private"), before);
        assert!(settled.has_node("mine"));
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_statement_without_words_for_the_access_keys_keeps_them() {
        let (alice, core) = (authority("alice"), image());
        let rows = open(&alice, None, &core);
        rows.core()
            .add_node("private".into(), blob(json!({"text": "changed"})));
        assert_eq!(
            row(&rows.settle().unwrap(), "private"),
            json!({"_owner_id": "alice", "_shared_scope": "private", "text": "changed"})
        );
    }

    // spec: MEDULLA-IDENTITY-R760.9
    #[test]
    fn a_clear_takes_the_owner_of_the_graph_when_others_hold_rows() {
        let (bob, core) = (authority("bob"), image());
        let refusal = open(&bob, None, &core).clear().unwrap_err();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        assert!(core.has_node("private") && core.has_node("shared"));

        let rows = open(&bob, Some("bob"), &core);
        rows.clear().unwrap();
        rows.core()
            .add_node("private".into(), blob(json!({"text": "new"})));
        let settled = rows.settle().unwrap();
        assert!(!settled.has_node("shared"));
        // The id keeps its ownership and access keys, and none of its content.
        assert_eq!(
            row(&settled, "private"),
            json!({"_owner_id": "alice", "_shared_scope": "private", "text": "new"})
        );
    }

    /// A served media row holds sealed bytes, which say nothing about whose they are.
    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_clear_counts_a_row_it_can_not_decode_as_a_row_of_others() {
        let bob = authority("bob");
        let core = Arc::new(GraphCore::new());
        core.add_node("own".into(), blob(json!({"_owner_id": "bob"})));
        assert!(open(&bob, None, &core).admit_clear().is_ok());
        core.add_node(
            "__eg_internal_served_media_1".into(),
            vec![0xc1, 0x00, 0xff, 0x7f],
        );
        let refusal = open(&bob, None, &core).admit_clear().unwrap_err();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn nobody_stores_a_row_that_is_no_property_map() {
        let mut layer = IsolationLayer::new();
        layer.register_agent(AgentIdentity {
            agent_id: "root".into(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let root = RowWriter {
            isolation: &layer,
            agent: "root",
            principal: None,
            tenant: "t",
            scopes: &[],
        };
        let bob = authority("bob");
        for writer in [root, bob.row_writer().unwrap()] {
            for id in ["new", "shared"] {
                let put = |properties_msgpack: Vec<u8>| {
                    let row = Method::AddNode {
                        node_id: id.into(),
                        properties_msgpack,
                    };
                    writer.refuse_changed_rows(&image(), &[row], EngineRows::Nothing)
                };
                let refused = put(vec![0xc1, 0x00]).unwrap_err();
                assert!(refused.ends_with("are not a property map"), "{refused}");
                assert_eq!(put(blob(json!({"_owner_id": "alice"}))).is_ok(), {
                    writer.agent == "root" || id == "shared"
                });
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn nobody_clears_a_graph_with_a_marking_the_writer_lacks() {
        let alice = authority("alice");
        let writer = alice.row_writer().unwrap();
        let holder = RowWriter {
            scopes: &["marking:secret".to_string()],
            ..writer
        };
        let core = image();
        let judge = |writer: &RowWriter<'_>| {
            [
                writer.admit_clear(&core, "g", Some("alice")),
                writer.refuse(&core, &Method::ClearGraph),
            ]
        };
        assert_eq!(judge(&writer), [Ok(()), Ok(())]);
        core.add_node(
            "marked".into(),
            blob(json!({"_owner_id": "alice", "_markings": ["secret"]})),
        );
        for refused in judge(&writer) {
            let refused = refused.unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
            assert!(!refused.contains("marked'") && !refused.contains("secret"));
            assert_eq!(writer.admit_delete(&core), Err(refused));
        }
        assert_eq!(judge(&holder), [Ok(()), Ok(())]);
        assert_eq!(holder.admit_delete(&core), Ok(()));
        let mut layer = IsolationLayer::new();
        layer.register_agent(AgentIdentity {
            agent_id: "root".into(),
            role: AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
        let root = RowWriter {
            isolation: &layer,
            agent: "root",
            principal: None,
            tenant: "t",
            scopes: &[],
        };
        assert!(root.admit_clear(&core, "g", None).is_err());
        assert_eq!(root.admit_delete(&core), Ok(()));
    }

    // spec: MEDULLA-IDENTITY-R944
    #[tokio::test]
    async fn the_stamp_of_a_promoted_claim_adds_markings_and_changes_nothing_else() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let stored = json!({
            "_owner_id": "alice", "_shared_scope": "private", "text": "one", "_markings": ["a"],
        });
        core.add_node("private".into(), blob(stored.clone()));
        core.add_node(
            "assignment".into(),
            blob(json!({
                "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "private",
                "role": "steward", "principal": "bob",
            })),
        );
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let judge = |id: &str, stored: &Value, changes: Value| {
            let mut row = stored.clone();
            for (key, value) in changes.as_object().unwrap() {
                row[key] = value.clone();
            }
            let staged = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(row),
            };
            bob.refuse_changed_rows(&core, &[staged], EngineRows::Nothing)
        };
        let marked = json!({"_markings": ["a", "b"]});
        let stamp = || Method::Batch {
            operations: vec![BatchOperation::CompareAndSetNodeFields {
                node_id: "private".into(),
                conditions_msgpack: blob(json!({"_markings": ["a"]})),
                updates_msgpack: blob(marked.clone()),
            }],
        };
        with_marked_row_work(MarkedRowWork::ClaimStamp, async {
            assert_eq!(judge("private", &stored, marked.clone()), Ok(()));
            assert_eq!(bob.refuse(&core, &stamp()), Ok(()));
            let named = bob.with_readable_ends(&core, stamp()).unwrap();
            assert_eq!(format!("{named:?}"), format!("{:?}", stamp()));
            for more in [
                json!({"_markings": ["a", "b"], "text": "changed"}),
                json!({"_markings": ["a", "b"], "_owner_id": "bob"}),
                json!({"_markings": ["a", "b"], "_shared_scope": "org"}),
                json!({"_markings": ["b"]}),
                json!({"_markings": []}),
                json!({"_markings": null}),
                json!({"text": "changed"}),
            ] {
                assert!(judge("private", &stored, more.clone()).is_err(), "{more}");
            }
            // Of an asset it is no steward of and does not see, not even the markings.
            let other = json!({"_owner_id": "alice", "_shared_scope": "private"});
            core.add_node("other".into(), blob(other.clone()));
            assert!(judge("other", &other, json!({"_markings": ["b"]})).is_err());
        })
        .await;
        for work in [MarkedRowWork::SourceSync, MarkedRowWork::OwnerAssignment] {
            with_marked_row_work(work, async {
                assert!(judge("private", &stored, marked.clone()).is_err());
            })
            .await;
        }
        assert!(judge("private", &stored, marked.clone()).is_err());
        assert!(bob.refuse(&core, &stamp()).is_err());
    }

    // spec: MEDULLA-DECISION-ENGINE-R617.10
    #[tokio::test]
    async fn an_operation_on_participants_writes_the_rows_of_the_engine_and_no_other() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let (participant, thread) = ("urn:medulla:participant:ws:ada", "transcript-thread:t");
        let row = json!({"type": "Participant", "tenant_scope": "t", "json": "{}"});
        core.add_node(participant.into(), blob(row.clone()));
        let mut planted = row.clone();
        planted["_owner_id"] = json!("alice");
        core.add_node("urn:medulla:participant:ws:planted".into(), blob(planted));
        let restricted = json!({"type": "Transcript", "source_access_public": false,
            "source_access_read_roles": ["source:transcript:read"],
            "source_classification": "restricted"});
        core.add_node(thread.into(), blob(restricted.clone()));
        core.add_node("transcript-message:m".into(), blob(restricted));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let edge = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({"relationship": "hasParticipant"})),
        };
        let replace = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row.clone()),
        };
        let admits = |method: Method| {
            let Ok(named) = bob.with_readable_ends(&core, method.clone()) else {
                return false;
            };
            format!("{named:?}") == format!("{method:?}") && bob.refuse(&core, &named).is_ok()
        };
        let own = [edge(thread, participant), replace(participant)];
        for method in own.clone() {
            assert!(!admits(method.clone()), "unmarked {method:?}");
        }
        with_marked_row_work(MarkedRowWork::ParticipantRecord, async {
            for method in own {
                assert!(admits(method.clone()), "{method:?}");
            }
            for method in [
                edge(thread, "urn:medulla:participant:ws:planted"),
                edge("transcript-message:m", participant),
                edge(thread, "private"),
                replace("urn:medulla:participant:ws:planted"),
                replace(thread),
                replace("private"),
            ] {
                assert!(!admits(method.clone()), "{method:?}");
            }
        })
        .await;
    }

    // spec: MEDULLA-TYPED-PACKS-R072.102
    #[tokio::test]
    async fn an_operation_of_the_registry_writes_the_fields_of_its_record_and_nothing_else() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        let private = |node_type: &str| json!({"node_type": node_type, "_owner": "alice", "_visibility": "private"});
        core.add_node(
            "fleetobs:t:s:tenant".into(),
            blob(private("ServerDiscovery")),
        );
        core.add_node("srv:s".into(), blob(json!({"node_type": "Server"})));
        core.add_node("srv:note".into(), blob(private("Note")));
        core.add_node("note".into(), blob(private("Server")));
        let mut elsewhere = private("ServerDiscovery");
        elsewhere[NODE_TENANT_PROPERTY] = json!("another");
        core.add_node("fleetobs:other:s:tenant".into(), blob(elsewhere));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let write = |id: &str, updates: Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: blob(json!({})),
            updates_msgpack: blob(updates),
        };
        let admits = |id: &str, updates: Value| {
            let method = write(id, updates);
            let named = bob.with_readable_ends(&core, method.clone()).unwrap();
            let kept = format!("{named:?}") == format!("{method:?}");
            kept && bob.refuse(&core, &named).is_ok()
        };
        let revision = || json!({"revision": 2, "body": {}});
        let renewal = || json!({"last_heartbeat_ms": 2, "lease_expires_at_ms": 3});
        with_marked_row_work(MarkedRowWork::RegistryRecord, async {
            assert!(admits("fleetobs:t:s:tenant", revision()));
            assert!(admits("srv:s", renewal()));
            for (id, updates) in [
                (
                    "fleetobs:t:s:tenant",
                    json!({"revision": 2, "_owner": "bob"}),
                ),
                ("fleetobs:t:s:tenant", json!({"_visibility": "public"})),
                ("fleetobs:t:s:tenant", json!({"node_type": "Note"})),
                ("fleetobs:other:s:tenant", revision()),
                ("srv:s", json!({"url": "x", "_owner_id": "bob"})),
                ("srv:s", revision()),
                ("srv:s", json!({})),
                ("srv:note", renewal()),
                ("note", renewal()),
                ("private", json!({"text": "changed"})),
            ] {
                assert!(!admits(id, updates.clone()), "{id} {updates}");
            }
            let remove = Method::RemoveNode {
                node_id: "srv:s".into(),
            };
            assert!(bob.refuse(&core, &remove).is_err());
        })
        .await;
        // A method that keeps records of the engine makes no registration either.
        let planted = Method::AddNode {
            node_id: "srv:new".into(),
            properties_msgpack: blob(json!({"node_type": "Server"})),
        };
        let judged = bob.refuse_changed_rows(&core, &[planted], EngineRows::Records);
        assert!(judged.unwrap_err().starts_with("ACCESS_DENIED"));
        for work in [
            MarkedRowWork::ClaimStamp,
            MarkedRowWork::SourceSync,
            MarkedRowWork::OwnerAssignment,
        ] {
            with_marked_row_work(work, async {
                assert!(!admits("fleetobs:t:s:tenant", revision()));
                assert!(!admits("srv:s", renewal()));
            })
            .await;
        }
        assert!(!admits("fleetobs:t:s:tenant", revision()));
        assert!(!admits("srv:s", renewal()));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_batch_answers_for_a_hidden_row_as_for_a_missing_one() {
        let core = image();
        let batch = |id: &str| Method::Batch {
            operations: vec![
                BatchOperation::GetNodeProperties { node_id: id.into() },
                BatchOperation::Reinforce {
                    node_id: id.into(),
                    now_ms: 1,
                    weight: 1.0,
                },
            ],
        };
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        for (id, seen) in [("private", false), ("shared", true)] {
            let Ok(Method::Batch { operations }) = bob.with_readable_ends(&core, batch(id)) else {
                panic!("a batch stays a batch");
            };
            for operation in &operations {
                let (BatchOperation::GetNodeProperties { node_id }
                | BatchOperation::Reinforce { node_id, .. }) = operation
                else {
                    panic!("{operation:?}");
                };
                assert_eq!(node_id == id, seen, "{operation:?}");
                assert_eq!(core.has_node(node_id), seen, "{operation:?}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_claim_passes_over_the_rows_of_others() {
        let core = GraphCore::new();
        for (id, owner, seq) in [("first", "alice", 1), ("second", "bob", 2)] {
            core.add_node(
                id.into(),
                blob(json!({
                    "type": "Job", "status": "pending", "seq": seq,
                    "_owner_id": owner, "_shared_scope": "private",
                })),
            );
        }
        let bob = authority("bob");
        let hidden = bob.row_writer().unwrap().unclaimable(&core, "Job", true);
        assert_eq!(hidden, ["first"]);
        core.withhold_from_claims(hidden);
        let claimed = json!({"status": "claimed"});
        let claim = || core.claim_next_fields("Job", claimed.as_object().unwrap());
        assert_eq!(claim().unwrap().0, "second");
        assert!(claim().is_none());
        assert_eq!(row(&core, "first")["status"], "pending");
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_staged_difference_changes_no_row_its_writer_cannot_read() {
        let core = image();
        core.add_node("engine".into(), blob(json!({"type": "Queue", "next": 1})));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(json!({"text": "taken"})),
        };
        let embed = Method::AddEmbedding {
            node_id: "private".into(),
            embedding: vec![0.5],
        };
        let remove = Method::RemoveNode {
            node_id: "private".into(),
        };
        let refused = Err(absent("private"));
        for change in [put("private"), remove, embed.clone()] {
            for kept in [EngineRows::Nothing, EngineRows::Records] {
                let judged = bob.refuse_changed_rows(&core, &[change.clone()], kept);
                assert_eq!(judged, refused, "{change:?}");
            }
        }
        assert_eq!(bob.refuse(&core, &embed), refused);
        let shared = |changes: Value| {
            let mut after = row(&core, "shared");
            let changes = changes.as_object().unwrap().clone();
            after.as_object_mut().unwrap().extend(changes);
            Method::AddNode {
                node_id: "shared".into(),
                properties_msgpack: blob(after),
            }
        };
        let taken = shared(json!({"text": "taken"}));
        assert_eq!(
            bob.refuse_changed_rows(&core, &[taken, put("new")], EngineRows::Nothing),
            Ok(())
        );
        // To read a row gives no say in who else may: its owner alone removes it or its keys.
        let removed = Method::RemoveNode {
            node_id: "shared".into(),
        };
        for access in [
            shared(json!({"_owner_id": "bob"})),
            shared(json!({"_grants": "bob"})),
            put("shared"),
            removed,
        ] {
            let judged = bob.refuse_changed_rows(&core, &[access], EngineRows::Nothing);
            assert!(judged.unwrap_err().contains("only its owner"));
        }
        let planted = Method::AddNode {
            node_id: "planted".into(),
            properties_msgpack: blob(json!({"_owner_id": "alice"})),
        };
        assert!(bob
            .refuse_changed_rows(&core, &[planted], EngineRows::Nothing)
            .is_err());
        // A record of the engine names no owner: only the method that keeps it may change it.
        assert!(bob
            .refuse_changed_rows(&core, &[put("engine")], EngineRows::Nothing)
            .is_err());
        assert_eq!(
            bob.refuse_changed_rows(&core, &[put("engine")], EngineRows::Records),
            Ok(())
        );
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_method_whose_rows_nobody_stated_is_refused() {
        let bob = authority("bob");
        let refused = bob.row_writer().unwrap().refuse(&image(), &Method::Ping);
        assert!(refused.unwrap_err().starts_with("ACCESS_DENIED"));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn nobody_names_a_row_only_the_engine_writes() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let own = format!("memory-quota:{}", bob.tenant);
        for id in [own.as_str(), "__icv_violation__:00000000000000000001"] {
            let props = || blob(json!({"id": id, "bytes": 0}));
            let named = [
                Method::StartTrajectory {
                    props_msgpack: props(),
                },
                Method::CreateSummaryNode {
                    level: 1,
                    child_ids: Vec::new(),
                    props_msgpack: props(),
                },
                Method::AddNode {
                    node_id: id.into(),
                    properties_msgpack: props(),
                },
                Method::CreateNodeIfAbsent {
                    node_id: id.into(),
                    properties_msgpack: props(),
                },
            ];
            // The same answer before the row exists and after.
            for stored in [false, true] {
                if stored {
                    core.add_node(id.into(), blob(json!({"bytes": 5})));
                }
                for method in &named {
                    assert_eq!(bob.refuse(&core, method), Err(absent(id)), "{method:?}");
                }
            }
        }
        let counter = &Method::AddNode {
            node_id: own.clone(),
            properties_msgpack: blob(json!({"bytes": 5})),
        };
        assert_eq!(
            bob.refuse_before_admission(&core, counter, EngineRows::UsageCounter),
            Ok(())
        );
    }

    // spec: MEDULLA-IDENTITY-R023.18
    #[test]
    fn a_record_of_a_person_is_written_for_its_writer_only() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let add = |row: Value| Method::AddNode {
            node_id: "fresh".into(),
            properties_msgpack: blob(row),
        };
        let stamped = |who: &str| {
            let who = identity_metadata::principal_persistence_id(who);
            json!({
                "type": "Preference", "owner": who, "actor": who, "owner_tenant": bob.tenant,
                "schema_digest": identity_metadata::schema_digest()
            })
        };
        let written =
            |row: Value| bob.refuse_before_admission(&core, &add(row), EngineRows::Nothing);
        let staged = |row: Value| bob.refuse_changed_rows(&core, &[add(row)], EngineRows::Nothing);
        let sent = |row: Value| bob.refuse(&core, &add(row));
        let bob_reads = authority("bob");
        let copied = |clear: bool, row: Value| {
            let core = image();
            let rows = open(&bob_reads, Some("bob"), &core);
            if clear {
                rows.core().clear();
                rows.cleared.store(true, Ordering::Release);
            }
            let Method::AddNode {
                node_id,
                properties_msgpack,
            } = add(row)
            else {
                unreachable!("add makes a node write");
            };
            rows.core().add_node(node_id, properties_msgpack);
            rows.settle().map(|_| ())
        };
        let changed = |row: Value| copied(false, row);
        let after_clear = |row: Value| copied(true, row);
        let finished: [&dyn Fn(Value) -> Result<(), String>; 4] =
            [&staged, &sent, &changed, &after_clear];
        // A record without its stamps passes only where the admission follows and stamps it.
        let body = json!({"type": "Preference", "key": "theme", "owner": "alice"});
        assert_eq!(written(body.clone()), Ok(()));
        for judge in finished {
            let refusal = judge(body.clone()).unwrap_err();
            assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        }
        for judge in finished
            .into_iter()
            .chain([&written as &dyn Fn(Value) -> Result<(), String>])
        {
            assert_eq!(judge(stamped("bob")), Ok(()));
            let refusal = judge(stamped("alice")).unwrap_err();
            assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R154.1
    #[test]
    fn a_remember_writes_the_counter_of_its_tenant_and_no_other_row_without_an_owner() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let refused = |id: &str, kept| {
            let write = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(json!({"bytes": 2})),
            };
            bob.refuse_before_admission(&core, &write, kept).is_err()
        };
        let counter = format!("memory-quota:{}", bob.tenant);
        let others = [
            format!("memory-quota:{}-other", bob.tenant),
            format!("memory:{}:1", bob.tenant),
            "engine".to_string(),
        ];
        for id in others.iter().chain([&counter]) {
            core.add_node(id.clone(), blob(json!({"bytes": 1})));
            assert!(refused(id, EngineRows::Nothing), "{id}");
            assert_eq!(
                refused(id, EngineRows::UsageCounter),
                *id != counter,
                "{id}"
            );
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_usage_counter_changes_only_with_a_memory_row_of_its_tenant() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str, value: Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(value),
        };
        let (own, id) = (bob.tenant, format!("memory-quota:{}", bob.tenant));
        let counter = |bytes: u64| put(&id, json!({"bytes": bytes}));
        let memory = |tenant: &str| put(&format!("memory:{tenant}:1"), json!({"text": "m"}));
        let judge =
            |changes: &[Method], kept| bob.refuse_changed_rows(&core, changes, kept).is_ok();
        // Its first value comes from the write that counts, never from another one.
        assert!(!judge(&[memory(own), counter(1)], EngineRows::Nothing));
        assert!(judge(&[memory(own), counter(1)], EngineRows::UsageCounter));
        core.add_node(id.clone(), blob(json!({"bytes": 1})));
        assert!(judge(&[memory(own), counter(2)], EngineRows::Nothing));
        let gone = Method::RemoveNode {
            node_id: id.clone(),
        };
        for alone in [
            vec![counter(0)],
            vec![memory("other"), counter(0)],
            vec![memory(own), put(&id, json!({"bytes": 2, "text": "x"}))],
            vec![memory(own), gone],
        ] {
            for kept in [EngineRows::Nothing, EngineRows::Records] {
                assert!(!judge(&alone, kept), "{alone:?}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn the_violation_log_changes_only_as_the_engine_changes_it() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        // The log numbers its records from 0 and finds them by their label.
        let record = || blob(json!({"type": crate::violation_rows::LABEL, "message": "one"}));
        ViolationLog::append(&[&*core], vec![record(), record()]).apply(&core);
        let id = |number: u64| format!("{}{number:020}", crate::violation_rows::ID_PREFIX);
        let put = |number| Method::AddNode {
            node_id: id(number),
            properties_msgpack: blob(json!({"message": "x"})),
        };
        let gone = Method::RemoveNode { node_id: id(1) };
        let judge = |changes: &[Method]| {
            bob.refuse_changed_rows(&core, changes, EngineRows::Records)
                .is_ok()
        };
        assert!(judge(&[put(2), put(3)]));
        for forged in [
            vec![put(1)],
            vec![put(3)],
            vec![gone.clone()],
            vec![put(2), gone],
        ] {
            assert!(!judge(&forged), "{forged:?}");
        }
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn a_marking_is_registered_before_a_row_carries_it() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let marked = |id: &str| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(json!({"_markings": ["pii"]})),
        };
        let refusal = bob.refuse(&core, &marked("new")).unwrap_err();
        assert!(refusal.contains("marking:pii"), "{refusal}");
        core.add_node(
            "marking:pii".into(),
            blob(json!({"type": "Marking", "_shared_scope": "org"})),
        );
        bob.refuse(&core, &marked("new")).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[test]
    fn a_method_keeps_only_the_records_that_say_nothing_about_who_may_read_them() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        for (id, stored, kept) in [
            ("plain", json!({"next": 1}), true),
            ("marked", json!({"next": 1, "_markings": ["pii"]}), false),
            (
                "marked by its source",
                json!({"next": 1, "source_access_markings": ["pii"]}),
                false,
            ),
            (
                "governed by its source",
                json!({"next": 1, "source_access_public": false}),
                false,
            ),
            (
                "foreign",
                json!({"next": 1, NODE_TENANT_PROPERTY: "elsewhere"}),
                false,
            ),
        ] {
            core.add_node(id.into(), blob(stored.clone()));
            let mut after = stored;
            after["next"] = json!(2);
            let change = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(after),
            };
            let judged = bob.refuse_changed_rows(&core, &[change], EngineRows::Records);
            assert_eq!(judged.is_ok(), kept, "{id}: {judged:?}");
        }
    }

    // spec: MEDULLA-IDENTITY-R760.17
    #[test]
    fn a_reserved_id_is_written_only_by_the_operations_that_keep_it() {
        use medulla_graph_core::broker_keys as keys;
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let queue = [
            keys::queue_policy_node_id("q"),
            keys::queue_seq_node_id("q"),
            keys::message_node_id("q", 0),
            keys::stream_offset_node_id("s"),
            keys::stream_msg_node_id("s", 0),
            keys::dtag_seq_node_id(),
            keys::dtag_lookup_node_id(1),
        ]
        .map(|id| (id, EngineRows::QueueRows));
        let finance = ["TradingPolicy:p", "OrderAdmissionReceipt:o:1", "Account:a"]
            .map(|id| (format!("finance:{id}"), EngineRows::FinanceRecords));
        for (id, keeper) in queue.into_iter().chain(finance) {
            let put = Method::AddNode {
                node_id: id.clone(),
                properties_msgpack: blob(json!({"type": "Row"})),
            };
            assert!(bob
                .refuse(&core, &put)
                .unwrap_err()
                .starts_with("ACCESS_DENIED"));
            for kept in [
                EngineRows::Nothing,
                EngineRows::Records,
                EngineRows::UsageCounter,
                EngineRows::TenantRecords,
                EngineRows::PackRecords,
                EngineRows::FinanceRecords,
                EngineRows::QueueRows,
            ] {
                let judged = bob.refuse_changed_rows(&core, std::slice::from_ref(&put), kept);
                assert_eq!(judged.is_ok(), kept == keeper, "{id} {kept:?}: {judged:?}");
            }
        }
        // An id of a caller that only looks similar is an ordinary one.
        for id in ["broker:interactive", "finance:report", "finance:Note:n"] {
            let put = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(json!({"type": "Row"})),
            };
            bob.refuse(&core, &put).unwrap();
        }
    }

    // spec: MEDULLA-IDENTITY-R760.18
    #[tokio::test]
    async fn only_the_operations_on_conversations_write_their_ids_and_their_mark() {
        use medulla_kernel::kernel::dispatch_support::with_marked_row_work;
        let core = image();
        core.add_node("bobs".into(), blob(json!({"_owner_id": "bob"})));
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let put = |id: &str, row: Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        // A row is judged as it is sent, and again as it is staged.
        let admits = |method: &Method| {
            let staged = std::slice::from_ref(method);
            let judged = [
                bob.refuse(&core, method),
                bob.refuse_changed_rows(&core, staged, EngineRows::Nothing),
                bob.refuse_changed_rows(&core, staged, EngineRows::Records),
            ];
            for refused in judged.iter().filter_map(|judged| judged.as_ref().err()) {
                assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
            }
            judged.iter().all(Result::is_ok)
        };
        let ids = [
            "transcript-thread:t",
            "urn:medulla:participant:ws:ada",
            "memory_scope:t:s",
            "observation_config:t:s:ada",
            "derive_payload:t:d",
            "derive_checkpoint:t:d",
        ];
        let plain = |id: &str| put(id, json!({"type": "Row"}));
        let marked = [
            put("new", json!({"_engine_record": true})),
            put("bobs", json!({"_owner_id": "bob", "_engine_record": true})),
        ];
        let edge = json!({"relationship": "hasParticipant", "_engine_record": true});
        let edges = [
            Method::AddEdge {
                source_id: "bobs".into(),
                target_id: "bobs".into(),
                properties_msgpack: blob(edge.clone()),
            },
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&json!([{
                    "op": "upsert_edge", "source": "bobs", "target": "bobs", "properties": edge,
                }]))
                .unwrap(),
            },
        ];
        for method in ids.map(plain).iter().chain(&marked) {
            assert!(!admits(method), "{method:?}");
        }
        for method in &edges {
            assert!(bob.refuse(&core, method).is_err(), "{method:?}");
        }
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            for id in ids {
                assert_eq!(admits(&plain(id)), id == ids[0], "{id}");
            }
            assert!(marked.iter().all(|method| !admits(method)));
            assert!(edges.iter().all(|edge| bob.refuse(&core, edge).is_err()));
        })
        .await;
        with_marked_row_work(MarkedRowWork::ParticipantRecord, async {
            assert!(ids.iter().all(|id| admits(&plain(id))));
            assert!(marked.iter().all(&admits));
            assert!(edges.iter().all(|edge| bob.refuse(&core, edge).is_ok()));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.18
    #[test]
    fn a_pack_changes_its_own_rows_and_links_to_rows_of_packs_only() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let row = |more: Value| {
            let mut row = json!({"tenant": bob.tenant});
            for (key, value) in more.as_object().unwrap() {
                row[key] = value.clone();
            }
            row
        };
        let pack = |name: &str| row(json!({"type": "Person", "domain_pack": name}));
        for (id, stored) in [
            ("hr:1", pack("hr")),
            ("it:1", pack("it")),
            ("workflow:1", row(json!({"type": "WorkflowRegistration"}))),
            ("edit:1", row(json!({"_harness_edit": true}))),
        ] {
            core.add_node(id.into(), blob(stored));
        }
        let judge = |id: &str, written: Value, kept: EngineRows| {
            let put = Method::AddNode {
                node_id: id.into(),
                properties_msgpack: blob(written),
            };
            bob.refuse_changed_rows(&core, &[put], kept).is_ok()
        };
        assert!(judge("hr:1", pack("hr"), EngineRows::PackRecords));
        for id in ["it:1", "workflow:1", "edit:1"] {
            assert!(!judge(id, pack("hr"), EngineRows::PackRecords), "{id}");
        }
        assert!(judge(
            "edit:1",
            row(json!({"_harness_edit": true, "editStatus": "shipped"})),
            EngineRows::TenantRecords
        ));
        let ends = |target: &str, kept: EngineRows| {
            let link = Method::AddEdge {
                source_id: "hr:1".into(),
                target_id: target.into(),
                properties_msgpack: blob(json!({"relationship": "knows"})),
            };
            bob.refuse_keeping(&core, &link, kept).is_ok()
        };
        assert!(ends("it:1", EngineRows::PackRecords));
        for target in ["workflow:1", "edit:1", "private"] {
            assert!(!ends(target, EngineRows::PackRecords), "{target}");
        }
        assert!(!ends("it:1", EngineRows::TenantRecords));
    }

    // spec: MEDULLA-IDENTITY-R760.5
    #[cfg(feature = "broker")]
    #[test]
    fn a_reject_reaches_only_a_message_of_its_queue() {
        let core = image();
        let bob = authority("bob");
        let bob = bob.row_writer().unwrap();
        let label = medulla_graph_core::broker_keys::queue_msg_label("jobs");
        let message = medulla_graph_core::broker_keys::message_node_id("jobs", 0);
        // The label alone makes no message: anybody may give it to a row of its own.
        for id in [message.as_str(), "planted"] {
            core.add_node(id.into(), blob(json!({"type": label, "status": "claimed"})));
        }
        core.add_node(
            "other".into(),
            blob(json!({"type": "Job", "status": "claimed"})),
        );
        for (id, queue, reached) in [
            (message.as_str(), "jobs", true),
            (message.as_str(), "elsewhere", false),
            ("planted", "jobs", false),
            ("other", "jobs", false),
        ] {
            let reject = Method::BrokerReject {
                queue: queue.into(),
                node_id: id.into(),
                requeue: true,
                now_ms: 1,
            };
            let Ok(Method::BrokerReject { node_id, .. }) = bob.with_readable_ends(&core, reject)
            else {
                panic!("a reject stays a reject");
            };
            assert_eq!(node_id == id, reached, "{queue}/{id}");
        }
    }
}
