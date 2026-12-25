//! Generic writers may not create, change or remove a governance record
//! (MEDULLA-IDENTITY-R760.8).
//!
//! The kinds are the closed list of
//! [`medulla_mutation_types::governance_record`]. A write is judged first by the node id and
//! the label it names, before any stored row is read, so the answer does not tell whether the
//! record exists. Then it is judged by the label of the stored row, so a relabel, a property
//! update and a removal of a record are caught as well. Only a registered System identity
//! writes one: a person, an agent or a delegated call is refused `POLICY_DENIED` naming the
//! kind.
//!
//! The rule runs twice. The request boundary and the commit gateway judge early, against the
//! resident rows, so a refusal comes before any work. The row applier judges again inside the
//! owner transaction, against the stored rows ([`refuse_generic_row_write`]), and that
//! judgement decides: every commit of a graph row passes it, whatever way it came in, and a
//! commit that does not carry [`RecordWrites::ADMITTED`] writes no record.

use medulla_graph_core::rls::MARKINGS_KEY;
use medulla_mutation_types::governance_record::{
    governance_kind_of_id, governance_kind_of_row, governance_refusal, GovernanceKind, RecordWrites,
};

use crate::protocol::Method;
use crate::sealed_guard::{
    check_node_write, decode_row, node_writes, row_limits, NodeWrite, StoredNodeRows,
};

/// Refuse a generic node write that touches a governance record, unless `system` writes it.
pub fn refuse_governance_write(
    method: &Method,
    rows: &dyn StoredNodeRows,
    system: bool,
) -> Result<(), String> {
    if system {
        return Ok(());
    }
    let writes = touches(method)?;
    let ends = edge_endpoints(method)?;
    writes.iter().try_for_each(judge_names)?;
    ends.iter().try_for_each(|id| judge_id(id))?;
    for write in &writes {
        // A create that finds a stored row leaves it as it is.
        if matches!(method, Method::CreateNodeIfAbsent { .. }) {
            break;
        }
        refuse_governance_row(write.node_id(), rows.stored(write.node_id())?.as_deref())?;
    }
    for id in &ends {
        // A stored row that cannot be read is not proof that it is no record: the write fails.
        refuse_governance_row(id, rows.stored(id)?.as_deref())?;
    }
    Ok(())
}

/// Judge one generic row write inside the transaction that commits it: the sealed-record rule
/// and, unless `records` admits them, the governance-record rule and the rule on the state of a
/// record (MEDULLA-IDENTITY-R760.24), each against the row stored
/// now. The row applier calls this for every row method, so one read of the stored row serves
/// both rules. The ends of an edge are judged where the applier reads them.
pub fn refuse_generic_row_write(
    method: &Method,
    rows: &dyn StoredNodeRows,
    records: RecordWrites,
) -> Result<(), String> {
    for write in node_writes(method)? {
        let stored = rows.stored(write.node_id())?;
        check_node_write(stored.as_deref(), &write)?;
        // The leader judged a replicated entry; a replica applies it as it was admitted.
        if !crate::kernel::dispatch_support::is_replicated_apply() {
            // A connector takes back a marking it sent, so its key is judged at the request only.
            refuse_lost_markings(&write, stored.as_deref(), MARKINGS_KEY)?;
        }
        if !records.admitted() {
            judge_names(&write)?;
            refuse_governance_row(write.node_id(), stored.as_deref())?;
        }
    }
    crate::state_guard::refuse_moved_state([method], rows, records)
}

/// The conditions of the row filters `method` writes, as they stand after it, each with the id of
/// its policy.
pub fn written_row_filters(
    method: &Method,
    rows: &dyn StoredNodeRows,
) -> Result<Vec<(String, String)>, String> {
    const UNREADABLE: &str = "INVALID_ARGUMENT: a node row does not decode";
    let read = |blob: &[u8]| {
        medulla_types::msgpack::decode_property_object(blob).map_err(|_| UNREADABLE.to_string())
    };
    let mut found = Vec::new();
    for write in node_writes(method)? {
        let names = |blob: &[u8]| {
            let mut keys = ["QueryPolicy", "predicate"].into_iter();
            keys.any(|key| blob.windows(key.len()).any(|part| part == key.as_bytes()))
        };
        let Some(incoming) = write.incoming().filter(|blob| names(blob)) else {
            continue;
        };
        let stored = match &write {
            NodeWrite::Replace(..) => None,
            _ => rows.stored(write.node_id())?,
        };
        let mut row = stored.as_deref().map(read).transpose()?.unwrap_or_default();
        row.extend(read(incoming)?);
        let row = serde_json::Value::Object(row);
        let text = |key: &str| row.get(key).and_then(serde_json::Value::as_str);
        if medulla_graph_core::graph::node_carries_label(&row, "QueryPolicy")
            && text("kind") == Some("row_filter")
        {
            let condition = text("predicate").unwrap_or_default().to_owned();
            found.push((write.node_id().to_owned(), condition));
        }
    }
    Ok(found)
}

/// The value `write` leaves under the markings `key` of a row stored as `stored`, and the stored
/// one; `None` when the write removes the row or leaves the key alone.
fn markings_change(
    write: &NodeWrite<'_>,
    stored: Option<&[u8]>,
    key: &str,
) -> Result<Option<(serde_json::Value, serde_json::Value)>, String> {
    use serde_json::Value;
    let of = |blob: &[u8]| -> Result<Option<Value>, String> {
        // Most rows have no markings, and most writes name none.
        if !blob.windows(key.len()).any(|part| part == key.as_bytes()) {
            return Ok(None);
        }
        medulla_types::msgpack::decode_property_object(blob)
            .map(|mut row| row.remove(key))
            .map_err(|_| "INVALID_ARGUMENT: a node row does not decode".to_string())
    };
    let empty = |value: Option<Value>| match value {
        None | Some(Value::Null) => Value::Array(Vec::new()),
        Some(value) => value,
    };
    let (Some(stored), Some(incoming)) = (stored, write.incoming()) else {
        return Ok(None);
    };
    let written = of(incoming)?;
    if written.is_none() && !matches!(write, NodeWrite::Replace(..)) {
        return Ok(None);
    }
    let (stored, written) = (empty(of(stored)?), empty(written));
    Ok((stored != written).then_some((stored, written)))
}

/// Refuse a write that takes a marking off a stored row, whoever writes it
/// (MEDULLA-IDENTITY-R944). Markings that are no list of names stay as they are.
fn refuse_lost_markings(
    write: &NodeWrite<'_>,
    stored: Option<&[u8]>,
    key: &str,
) -> Result<(), String> {
    match markings_change(write, stored, key)? {
        Some((stored, written)) if !only_adds(&stored, &written) => Err(format!(
            "ACCESS_DENIED: node '{}' keeps its markings; its source takes back a marking by \
             sending the record again without it; to take off any other, delete the row and \
             create it again without the marking",
            write.node_id()
        )),
        _ => Ok(()),
    }
}

/// Whether `written` holds every marking of `stored`.
fn only_adds(stored: &serde_json::Value, written: &serde_json::Value) -> bool {
    match (stored.as_array(), written.as_array()) {
        (Some(stored), Some(written)) => stored.iter().all(|name| written.contains(name)),
        _ => false,
    }
}

/// Refuse a write that takes a marking off a stored row, and one that adds a marking to a row
/// that is not the writer's by `owns`. Another writer proposes a classification claim, whose
/// promotion adds it (MEDULLA-IDENTITY-R944). `keys` are the markings keys to judge of a stored
/// row.
pub fn refuse_changed_markings(
    method: &Method,
    rows: &dyn StoredNodeRows,
    keys: &dyn Fn(&[u8]) -> &'static [&'static str],
    owns: &dyn Fn(&[u8]) -> bool,
) -> Result<(), String> {
    for write in node_writes(method)? {
        let stored = rows.stored(write.node_id())?;
        let Some(stored) = stored.as_deref() else {
            continue;
        };
        for key in keys(stored) {
            refuse_lost_markings(&write, Some(stored), key)?;
            if markings_change(&write, Some(stored), key)?.is_some() && !owns(stored) {
                return Err(format!(
                    "ACCESS_DENIED: only its owner marks node '{}'; propose a claim with \
                     'ClassificationClaim' and have a steward promote it",
                    write.node_id()
                ));
            }
        }
    }
    Ok(())
}

/// Refuse a write that puts a marking on a row which nobody registered: such a marking closes the
/// row to everybody, its writer included (MEDULLA-IDENTITY-R944). `registered` answers for the
/// graph; a write that also registers the marking names it. The markings a source sends are
/// taken as they are, since a restriction must not be lost.
pub fn refuse_unregistered_markings(
    method: &Method,
    rows: &dyn StoredNodeRows,
    registered: &dyn Fn(&str) -> bool,
) -> Result<(), String> {
    use medulla_identity_types::classification::MARKING_NODE_PREFIX;
    let named = |blob: &[u8]| {
        blob.windows(MARKINGS_KEY.len())
            .any(|part| part == MARKINGS_KEY.as_bytes())
    };
    let markings = |blob: &[u8]| -> Result<Option<serde_json::Value>, String> {
        medulla_types::msgpack::decode_property_object(blob)
            .map(|mut row| row.remove(MARKINGS_KEY))
            .map_err(|_| "INVALID_ARGUMENT: a node row does not decode".to_string())
    };
    let writes = node_writes(method)?;
    for write in &writes {
        let Some(incoming) = write.incoming().filter(|blob| named(blob)) else {
            continue;
        };
        let Some(written) = markings(incoming)? else {
            continue;
        };
        let stored = match rows.stored(write.node_id())? {
            Some(stored) if named(&stored) => markings(&stored)?,
            _ => None,
        };
        if stored.as_ref() == Some(&written) {
            continue;
        }
        let names: Option<Vec<&str>> = written
            .as_array()
            .and_then(|names| names.iter().map(serde_json::Value::as_str).collect());
        let Some(names) = names else {
            return Err(format!(
                "INVALID_ARGUMENT: '{MARKINGS_KEY}' is a list of marking names"
            ));
        };
        for name in names {
            let node = format!("{MARKING_NODE_PREFIX}{name}");
            let held = stored
                .as_ref()
                .and_then(serde_json::Value::as_array)
                .is_some_and(|held| held.iter().any(|held| held.as_str() == Some(name)));
            // The last write of the same batch to that node decides, before the stored graph.
            let known = || {
                let last = writes.iter().rev().find(|other| other.node_id() == node);
                last.map_or_else(|| registered(&node), |last| last.incoming().is_some())
            };
            if !held && !known() {
                return Err(format!(
                    "INVALID_ARGUMENT: the marking '{name}' is not registered; register it as \
                     the node '{node}' of this graph first"
                ));
            }
        }
    }
    Ok(())
}

/// Refuse a write that names a governance record by its node id or by the label it carries,
/// without reading a stored row.
pub fn refuse_governance_names(method: &Method) -> Result<(), String> {
    touches(method)?.iter().try_for_each(judge_names)?;
    refuse_reserved_ends(method)
}

/// Refuse to touch the row `node_id` when it is a governance record by its id or by the label
/// of its `stored` content.
pub fn refuse_governance_row(node_id: &str, stored: Option<&[u8]>) -> Result<(), String> {
    judge_id(node_id)?;
    refuse_kind(stored.and_then(governance_kind_of_blob), node_id)
}

/// Refuse an edge write that names a governance record by its reserved id. The id alone decides,
/// so the answer is the same whether or not the graph holds the record.
pub fn refuse_reserved_ends(method: &Method) -> Result<(), String> {
    edge_endpoints(method)?
        .iter()
        .try_for_each(|id| judge_id(id))
}

/// Refuse `ClearGraph` of a graph that holds a governance record, unless `system` clears it.
///
/// Clearing removes every row, so it removes every receipt, spent mark and rule in one call:
/// the removal of a record, by a writer that never names it. Every row of the graph is read
/// (a clear is rare and destructive), so a record by id, by label or by any label form the
/// guard recognises stops it.
pub fn refuse_governance_clear(
    method: &Method,
    core: &crate::graph::GraphCore,
    system: bool,
) -> Result<(), String> {
    if system || !matches!(method, Method::ClearGraph) {
        return Ok(());
    }
    refuse_governance_records(core)
}

/// Refuse to remove every row of a graph that holds a governance record, as a clear and the
/// deletion of the graph do.
pub fn refuse_governance_records(core: &crate::graph::GraphCore) -> Result<(), String> {
    for (node_id, blob) in core.get_nodes_by_label_page("", None, 0) {
        refuse_governance_removal(&node_id, &blob, false)?;
    }
    Ok(())
}

/// Refuse one segment of a staged delta committed in ordered pieces (a large RDF load),
/// judged against the stored rows, unless `system` commits it. What the row delta of the segment
/// writes is judged exactly as a routed row method is.
pub fn refuse_governance_segment(
    operations: &[Method],
    rows: &dyn StoredNodeRows,
    system: bool,
) -> Result<(), String> {
    for operation in operations.iter().filter(|_| !system) {
        refuse_governance_write(operation, rows, false)?;
    }
    Ok(())
}

/// Refuse the removal of a stored governance row (a staged replace removes every stored
/// row, so each one it removes is judged), unless `system` commits it.
pub fn refuse_governance_removal(node_id: &str, stored: &[u8], system: bool) -> Result<(), String> {
    if system {
        return Ok(());
    }
    refuse_governance_row(node_id, Some(stored))
}

/// The node ids an edge write names. A node an edge points to is part of what a governance
/// record means (who approved, which step ran), so an edge that attaches to, redirects
/// from or removes from a governance record is judged like a write of the record.
pub(crate) fn edge_endpoints(method: &Method) -> Result<Vec<String>, String> {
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
        } => vec![source_id.clone(), target_id.clone()],
        Method::SupersedeEdge {
            source_id,
            target_id,
            prior_source,
            prior_target,
            ..
        } => vec![
            source_id.clone(),
            target_id.clone(),
            prior_source.clone(),
            prior_target.clone(),
        ],
        Method::BatchUpdate { operations_msgpack } => {
            use crate::algorithms::BatchOperation;
            crate::algorithms::decode_batch_operations(operations_msgpack)?
                .into_iter()
                .filter_map(|operation| match operation {
                    BatchOperation::AddEdge { source, target, .. }
                    | BatchOperation::RemoveEdge { source, target, .. } => {
                        Some(vec![source, target])
                    }
                    _ => None,
                })
                .flatten()
                .collect()
        }
        _ => Vec::new(),
    })
}

/// The base snapshot's rows for the ids a staged delta touches.
struct BaseRows<'a>(std::collections::HashMap<&'a str, &'a [u8]>);

impl StoredNodeRows for BaseRows<'_> {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        Ok(self.0.get(node_id).map(|blob| blob.to_vec()))
    }
}

/// Refuse a staged row delta (the operations between `base` and a staged image) that creates,
/// changes or removes a governance record, unless `system` commits it.
///
/// A query or SPARQL update, an RDF load, an ingest and a graph import do not arrive as
/// routed row methods: they commit as this delta. Judging it judges what is written,
/// whatever syntax produced it.
pub fn refuse_governance_delta(
    base: &crate::graph::GraphSnapshot,
    operations: &[Method],
    system: bool,
) -> Result<(), String> {
    if system {
        return Ok(());
    }
    let touched: std::collections::HashSet<&str> = operations
        .iter()
        .filter_map(|operation| match operation {
            Method::AddNode { node_id, .. } | Method::RemoveNode { node_id } => {
                Some(vec![node_id.as_str()])
            }
            Method::AddEdge {
                source_id,
                target_id,
                ..
            }
            | Method::RemoveEdge {
                source_id,
                target_id,
                ..
            } => Some(vec![source_id.as_str(), target_id.as_str()]),
            _ => None,
        })
        .flatten()
        .collect();
    let rows = BaseRows(
        base.nodes
            .iter()
            .filter(|(id, _)| touched.contains(id.as_str()))
            .map(|(id, blob)| (id.as_str(), blob.as_slice()))
            .collect(),
    );
    for operation in operations {
        refuse_governance_write(operation, &rows, false)?;
    }
    Ok(())
}

/// Refuse a whole staged image that creates, changes or removes a governance record of
/// `base`, unless `system` commits it. A coordinated update carries the image it planned
/// instead of the rows it changed.
pub fn refuse_governance_image(
    base: &crate::graph::GraphCore,
    image: &[u8],
    system: bool,
) -> Result<(), String> {
    if system {
        return Ok(());
    }
    let after = crate::graph::GraphCore::new();
    after.from_msgpack(image)?;
    let base = base.snapshot();
    let delta = crate::graph_delta::GraphRowDelta::between(&base, &after.snapshot())?;
    refuse_governance_delta(&base, delta.operations(), false)
}

/// Every node write of `method`, with a create-if-absent as the row it would create.
fn touches(method: &Method) -> Result<Vec<NodeWrite<'_>>, String> {
    if let Method::CreateNodeIfAbsent {
        node_id,
        properties_msgpack,
    } = method
    {
        return Ok(vec![NodeWrite::Replace(
            node_id.into(),
            properties_msgpack.into(),
        )]);
    }
    node_writes(method)
}

fn judge_id(node_id: &str) -> Result<(), String> {
    refuse_kind(governance_kind_of_id(node_id), node_id)
}

/// Judge a write by the id and the label it names, and by nothing else.
fn judge_names(write: &NodeWrite<'_>) -> Result<(), String> {
    judge_id(write.node_id())?;
    refuse_kind(
        write.incoming().and_then(governance_kind_of_blob),
        write.node_id(),
    )
}

fn refuse_kind(kind: Option<&GovernanceKind>, node_id: &str) -> Result<(), String> {
    match kind {
        Some(kind) => Err(governance_refusal(kind, node_id)),
        None => Ok(()),
    }
}

/// The fields a row is labelled by. Only they are decoded: every generic write pays this.
#[derive(serde::Deserialize)]
struct RowLabels {
    #[serde(rename = "type", default)]
    class: Option<serde_json::Value>,
    #[serde(default)]
    node_type: Option<serde_json::Value>,
    #[serde(default)]
    label: Option<serde_json::Value>,
    #[serde(default)]
    labels: Option<serde_json::Value>,
}

/// The governance kind an encoded row is labelled with. A row the small decoder does not read
/// is decoded whole.
fn governance_kind_of_blob(blob: &[u8]) -> Option<&'static GovernanceKind> {
    let Ok(row) = medulla_types::msgpack::decode_bounded::<RowLabels>(blob, row_limits()) else {
        return decode_row(blob).as_ref().and_then(governance_kind_of_row);
    };
    let fields = [
        ("type", row.class),
        ("node_type", row.node_type),
        ("label", row.label),
        ("labels", row.labels),
    ];
    let labels: serde_json::Map<String, serde_json::Value> = fields
        .into_iter()
        .filter_map(|(name, value)| Some((name.to_string(), value?)))
        .collect();
    governance_kind_of_row(&labels)
}

#[cfg(test)]
mod tests;
