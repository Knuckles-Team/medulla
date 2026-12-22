//! The rows a write statement sees and changes (MEDULLA-IDENTITY-R760.9).
//!
//! A write statement, in any language, reads before it writes: a `WHERE`, a `MATCH`, a constraint
//! check, a count. [`CallerRows`] is the one place that decides what it reads and what of its
//! result reaches the graph. The statement runs on a detached copy that holds only the rows its
//! verified caller could read, and the row difference it leaves there is judged by the row rule
//! of a direct node write ([`RowWriter`]) before it is applied to the complete image.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use crate::violation_rows::{is_record, ViolationLog};
use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_graph_core::graph::{edge_endpoint_not_found, GraphCore, GraphSnapshot};
use medulla_isolation::isolation::row_write::WriteShape;
use medulla_isolation::isolation::steward_rows::{stewarded_assets, writes_only_approval_fields};
use medulla_isolation::isolation::IsolationLayer;
use medulla_kernel::authority_guard::{
    refuse_authority_forgery, refuse_forged_stamps, WriteCaller,
};
use medulla_kernel::graph_delta::GraphRowDelta;
use medulla_kernel::sealed_guard::{written_nodes, StoredNodeRows};
use medulla_protocol_types::protocol::Method;
use medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
use parking_lot::Mutex;
use serde_json::{Map, Value};

use crate::carrier::GraphReadAuthority;

const ASSIGNMENT_PAGE: usize = 100_000;

/// The id prefix of the marker node every RDF load writes; the graph name follows it.
const GRAPH_MARKER_PREFIX: &str = "__named_graph__:";

/// The keys of a stored row that say whose it is and who may read it. A statement in a language
/// that has no word for them leaves them as they are.
const HELD_KEYS: [&str; 6] = [
    "_owner_id",
    "_owner",
    "_shared_scope",
    "_grants",
    "_visibility",
    NODE_TENANT_PROPERTY,
];

/// The verified writer of node rows, and the rule every row it writes is judged by
/// (MEDULLA-IDENTITY-R760.4, R760.5, R760.6).
#[derive(Clone, Copy)]
pub struct RowWriter<'a> {
    /// The isolation state that holds the identities, roles and groups.
    pub isolation: &'a IsolationLayer,
    /// The verified agent id.
    pub agent: &'a str,
    /// The verified tenant, raw or as its opaque scope.
    pub tenant: &'a str,
}

impl RowWriter<'_> {
    /// Whether the writer is `System` or holds the governance admin capability.
    pub fn privileged(&self) -> bool {
        self.isolation.is_system(self.agent) || self.isolation.has_admin_capability(self.agent)
    }

    /// Refuse a node write that forges authority or changes a node the writer cannot see. A
    /// hidden node answers exactly as an absent one.
    pub fn refuse(&self, core: &GraphCore, method: &Method) -> Result<(), String> {
        if self.privileged() {
            return Ok(());
        }
        self.refuse_unprivileged(core, method)
    }

    fn refuse_unprivileged(&self, core: &GraphCore, method: &Method) -> Result<(), String> {
        let caller = self.agent;
        let assignments = || {
            core.get_nodes_by_label_page(ASSIGNMENT_LABEL, None, ASSIGNMENT_PAGE)
                .into_iter()
                .map(|(_, blob)| blob)
                .collect::<Vec<_>>()
        };
        let steward_may_change = |node_id: &str, keys: &[&str]| {
            writes_only_approval_fields(keys.iter().copied())
                && stewarded_assets(caller, assignments().iter().map(Vec::as_slice))
                    .contains(node_id)
        };
        if let Some(id) = self.edge_ends(core, method)?.first() {
            return Err(absent(id));
        }
        for (node_id, fields) in written_nodes(method)? {
            // The engine alone writes its violation log.
            if crate::violation_rows::is_record(&node_id) {
                return Err(absent(&node_id));
            }
            let Some(stored) = core.get_node_properties(&node_id) else {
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
            if !sees || !self.tenant_admits(core, &stored) {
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
        // A create names no owner or tenant but its writer's (MEDULLA-IDENTITY-R760.6).
        refuse_forged_stamps(
            method,
            core as &dyn StoredNodeRows,
            caller,
            self.tenant,
            false,
        )?;
        // Judged after the hidden-node rule, so a node the caller cannot see answers as absent.
        refuse_authority_forgery(
            method,
            core as &dyn StoredNodeRows,
            WriteCaller {
                agent_id: caller,
                privileged: false,
                steward_may_change: &steward_may_change,
            },
        )
    }

    /// `method` with every end of an edge that the writer cannot read replaced by an id the graph
    /// does not hold, so the write answers and does exactly what it does for a missing end.
    pub fn with_readable_ends(&self, core: &GraphCore, method: Method) -> Result<Method, String> {
        if self.privileged() {
            return Ok(method);
        }
        let unseen = self.edge_ends(core, &method)?;
        replace_ends(method, |id| {
            if unseen.contains(&id) {
                missing_id(core, &id)
            } else {
                id
            }
        })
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
        replace_ends(method, |id| {
            if core.has_node(&id) && !self.reads(core, &id) {
                let missing = missing_id(core, &id);
                ends.0.insert(missing.clone(), id);
                missing
            } else {
                id
            }
        })
    }

    /// The ends of the edges `method` writes that the graph holds and the writer cannot read. A
    /// write that refuses a missing end is refused here with the same answer.
    fn edge_ends(&self, core: &GraphCore, method: &Method) -> Result<Vec<String>, String> {
        let unseen = |id: &str| core.has_node(id) && !self.reads(core, id);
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

    /// Whether the writer may read the stored row `id`.
    fn reads(&self, core: &GraphCore, id: &str) -> bool {
        let stored = core.get_node_properties(id).unwrap_or_default();
        let assignments = || {
            core.get_nodes_by_label_page(ASSIGNMENT_LABEL, None, ASSIGNMENT_PAGE)
                .into_iter()
                .map(|(_, blob)| blob)
                .collect::<Vec<_>>()
        };
        self.isolation.writer_sees_row(
            self.agent,
            id,
            &stored,
            WriteShape::Fields(&[]),
            assignments,
        ) && self.tenant_admits(core, &stored)
    }

    /// A row stamped with another tenant is hidden unless the caller's tenant tree reaches it.
    fn tenant_admits(&self, core: &GraphCore, stored: &[u8]) -> bool {
        let stamp = medulla_types::msgpack::decode_property_value(stored)
            .ok()
            .and_then(|row| {
                row.get(NODE_TENANT_PROPERTY)
                    .and_then(Value::as_str)
                    .map(str::to_owned)
            });
        let Some(stamp) = stamp else {
            return true;
        };
        if medulla_types::tenant_identity::same_tenant(&stamp, self.tenant) {
            return true;
        }
        let reach = crate::read_scope::tenant_reach(&core.analysis_snapshot(), self.tenant);
        crate::read_scope::tenant_admits(&stamp, self.tenant, &reach)
    }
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

/// The ids that stand for the ends a writer cannot read, with the ids it sent.
#[derive(Debug, Default)]
pub struct ReplacedEnds(HashMap<String, String>);

impl ReplacedEnds {
    /// Whether no end was replaced.
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Add the ids `other` replaced.
    pub fn extend(&mut self, other: Self) {
        self.0.extend(other.0);
    }

    /// `text` with the ids the caller sent.
    pub fn restore(&self, text: &str) -> String {
        self.0
            .iter()
            .fold(text.to_string(), |text, (missing, sent)| {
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

/// An id made from `id` that names no node of `core`. It is no longer than `id` where `id` has
/// the room, and it holds no control character, so every rule for ids that admits `id` admits it.
fn missing_id(core: &GraphCore, id: &str) -> String {
    let mut number = 0_u64;
    loop {
        let tail = format!("~{number}");
        let mut head = id.to_string();
        for _ in 0..tail.len() {
            head.pop();
        }
        let missing = head + &tail;
        if !core.has_node(&missing) {
            return missing;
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
    /// The caller behind `authority`. A statement with no verified caller is refused.
    pub fn of(
        authority: Option<&'a GraphReadAuthority>,
        graph: &'a str,
        graph_owner: Option<&'a str>,
    ) -> Result<Self, String> {
        let authority = authority.ok_or_else(|| {
            "ACCESS_DENIED: a write statement requires a verified caller".to_string()
        })?;
        if !authority.row_level_security_active() {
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
    /// Whether the writer is the engine itself: a `System` identity or the owner of an
    /// anonymous local store. It sees every row.
    pub system: bool,
}

impl StatementWriter {
    /// The caller of a statement over `graph`, whose recorded owner is `graph_owner`.
    pub fn caller<'a>(
        &'a self,
        graph: &'a str,
        graph_owner: Option<&'a str>,
    ) -> Result<StatementCaller<'a>, String> {
        if self.system {
            return Ok(StatementCaller::System);
        }
        StatementCaller::of(Some(&self.authority), graph, graph_owner)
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
    cleared: AtomicBool,
    refuses_unseen: AtomicBool,
    /// The records the integrity guard wrote for this statement outside its rows.
    log: Mutex<Vec<Vec<u8>>>,
}

impl<'a> CallerRows<'a> {
    /// Start a statement of `caller` over `image`. `graph` is the complete graph the visibility
    /// of a row is decided against; it is `image` itself unless the image holds only a part.
    pub fn open(
        caller: StatementCaller<'a>,
        keys: AccessKeys,
        graph: &GraphCore,
        image: Arc<GraphCore>,
    ) -> Result<Self, String> {
        let (seen, before) = match caller {
            StatementCaller::System => (Arc::clone(&image), None),
            StatementCaller::Verified {
                authority,
                graph: name,
                ..
            } => {
                let hidden = authority.hidden_rows(graph, name);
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
            cleared: AtomicBool::new(false),
            refuses_unseen: AtomicBool::new(false),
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

    /// The statement creates by id (a Cypher `CREATE` or `MERGE`): a writer whom the row rule
    /// lets pass still does not write over a row the statement could not see
    /// (MEDULLA-UNIFIED-DATA-PLANE-R941).
    pub fn refuse_unseen_rows(&self) {
        self.refuses_unseen.store(true, Ordering::Release);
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
            let agent = authority.verified_actor()?;
            let may_clear = graph_owner == Some(agent)
                || authority
                    .row_writer()
                    .is_some_and(|writer| writer.privileged());
            if !may_clear && self.holds_rows_of_others(agent, graph) {
                return Err(format!(
                    "ACCESS_DENIED: graph '{graph}' holds rows of others; only its owner or an administrator may clear it"
                ));
            }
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

    fn holds_rows_of_others(&self, agent: &str, graph: &str) -> bool {
        self.image.node_ids().iter().any(|id| {
            !is_marker(id, graph)
                && self
                    .image
                    .get_node_properties(id)
                    .is_none_or(|row| !crate::mutation_batch::node_stamp::row_owned_by(&row, agent))
        })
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
            writer,
            privileged: writer.privileged(),
            graph,
            keys: self.keys,
            image: &self.image,
            seen_before: before.nodes.iter().map(|(id, _)| id.as_str()).collect(),
            cleared,
            refuses_unseen: self.refuses_unseen.load(Ordering::Acquire),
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
fn hide(seen: &GraphCore, hidden: &HashSet<String>) -> Result<(), String> {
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

/// The judgement of one statement's row difference.
struct RowJudge<'a> {
    writer: RowWriter<'a>,
    privileged: bool,
    graph: &'a str,
    keys: AccessKeys,
    image: &'a GraphCore,
    seen_before: HashSet<&'a str>,
    cleared: bool,
    refuses_unseen: bool,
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
                    if self.collides(node_id) && !self.privileged {
                        return Err(absent(node_id));
                    }
                    admitted.push(operation.clone());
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
        if self.privileged {
            return Ok(());
        }
        self.writer.refuse_unprivileged(self.image, method)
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

    /// The row to write under `id`, or `None` when the statement writes nothing to it.
    fn node(&self, id: &str, blob: &[u8]) -> Result<Option<Vec<u8>>, String> {
        let stored = self.image.get_node_properties(id).unwrap_or_default();
        let blob = if self.collides(id) {
            let row = decode(blob).unwrap_or_default();
            // A link names its target without writing it, and the marker of the graph is the
            // engine's own row.
            if row.is_empty() || is_marker(id, self.graph) {
                return Ok(None);
            }
            // An ordinary writer may hold a share that the row rule admits for a row the
            // statement could not see, so no writer creates over one.
            if self.refuses_unseen {
                return Err(if self.privileged {
                    format!("NODE_ID_EXISTS: node `{id}` already exists")
                } else {
                    absent(id)
                });
            }
            // The row as the rule admits it: the statement's values over the stored ones.
            let mut merged = decode(&stored).unwrap_or_default();
            merged.extend(row);
            self.keep_keys(&stored, encode(merged)?)?
        } else if self.image.has_node(id) {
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
        if !self.privileged {
            let method = Method::AddNode {
                node_id: id.to_string(),
                properties_msgpack: blob.to_vec(),
            };
            self.writer.refuse_unprivileged(&self.empty, &method)?;
        }
        match self.image.get_node_properties(id) {
            Some(stored) => self.keep_keys(&stored, blob.to_vec()),
            None => Ok(blob.to_vec()),
        }
    }

    /// `blob` with the ownership and access keys of the stored row it replaces.
    fn keep_keys(&self, stored: &[u8], blob: Vec<u8>) -> Result<Vec<u8>, String> {
        if self.keys == AccessKeys::Judged && !self.cleared {
            return Ok(blob);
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
        let caller = StatementCaller::of(Some(authority), "g", owner).unwrap();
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
        let refusal = StatementCaller::of(None, "g", None).err().unwrap();
        assert!(refusal.starts_with("ACCESS_DENIED"), "{refusal}");
    }

    // spec: MEDULLA-IDENTITY-R760.9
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
}
