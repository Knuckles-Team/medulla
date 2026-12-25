//! The stored state of a record moves through its machine only
//! (MEDULLA-IDENTITY-R760.24, organization constitution Article XXXI).
//!
//! An operation applies an event to the machine of its record and writes the state the edge enters.
//! Every other write of that field is refused, whoever sends it: a
//! `System` identity and a caller without sign-in are refused too. A new record starts in the first
//! state. A removal and the image of a restored graph are not judged here.

use crate::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use crate::protocol::Method;
use crate::sealed_guard::{created_row, decode_row, node_writes, row_after, StoredNodeRows};

/// The stored properties of a row.
type Row = serde_json::Map<String, serde_json::Value>;

/// A kind of record whose state is one stored field.
#[derive(Clone, Copy, Debug)]
pub struct StatefulRecord {
    /// The name of its machine.
    pub machine: &'static str,
    /// The label of the record.
    pub label: &'static str,
    /// The start of its id, when an operation reads it by id.
    pub id_prefix: Option<&'static str>,
    /// The keys that tell the record from a row of another trade with the same label.
    pub marks: &'static [&'static str],
    /// The field that holds the state.
    pub field: &'static str,
    /// The stored text of the state a new record starts in.
    pub initial: &'static str,
    /// The operations that apply its events.
    pub work: MarkedRowWork,
}

impl StatefulRecord {
    fn is(&self, node_id: &str, row: &Row) -> bool {
        self.id_prefix
            .is_some_and(|prefix| crate::authority_guard::starts_with_any(node_id, &[prefix]))
            || (crate::authority_guard::is_any(row, &[self.label])
                && self.marks.iter().all(|key| row.contains_key(*key)))
    }

    /// Judge the row `node_id` before and after a write.
    fn judge(&self, node_id: &str, current: Option<&Row>, after: &Row) -> Result<(), String> {
        if !self.is(node_id, after) || marked_row_work() == Some(self.work) {
            return Ok(());
        }
        let stands = match current.filter(|row| self.is(node_id, row)) {
            Some(row) => row.get(self.field) == after.get(self.field),
            // A new record, or a row that becomes one.
            None => after
                .get(self.field)
                .is_none_or(|state| state.as_str() == Some(self.initial)),
        };
        stands.then_some(()).ok_or_else(|| {
            format!(
                "ACCESS_DENIED: only an event of {} moves the '{}' of a {}; a new one starts as '{}'",
                self.machine, self.field, self.label, self.initial
            )
        })
    }
}

/// The start of the id the engine gives a work item. An item may also have an id of its submitter,
/// so its label counts too.
const WORK_ITEM_PREFIX: &str = "work-item:";

/// What the sweeps of the engine write on every row they pass: how old and how much used it is.
const AGE_KEYS: [&str; 7] = [
    "confidence",
    "last_access",
    "importance",
    "access_count",
    "last_access_ms",
    "last_decay_ms",
    "forgotten",
];

/// Refuse a plain write that makes a work item, takes the id of one or changes one: its row is one
/// part of a record whose other parts only the operations on work items keep. The keys of the row
/// rules and the age of the row may change, and a removal is not judged here.
fn refuse_work_item(
    node_id: &str,
    current: Option<&Row>,
    after: Option<&Row>,
) -> Result<(), String> {
    // The engine reads this label key only; a source may name a record of its own `WorkItem`.
    let is_item =
        |row: &&Row| row.get("node_type").and_then(serde_json::Value::as_str) == Some("WorkItem");
    let Some(after) = after else { return Ok(()) };
    let ours = crate::authority_guard::starts_with_any(node_id, &[WORK_ITEM_PREFIX])
        || [current, Some(after)]
            .into_iter()
            .flatten()
            .any(|row| is_item(&row));
    let own = |row: &Row| -> Row {
        let kept = |key: &str| !key.starts_with('_') && !AGE_KEYS.contains(&key);
        let keys = row.iter().filter(|(key, _)| kept(key));
        keys.map(|(key, value)| (key.clone(), value.clone()))
            .collect()
    };
    if ours && current.map(own) != Some(own(after)) {
        return Err(
            "ACCESS_DENIED: only the operations on work items write a work item".to_string(),
        );
    }
    Ok(())
}

/// Refuse a node write of `method` that moves the state of one of `records` past its machine.
pub fn refuse_moved_state(
    method: &Method,
    rows: &dyn StoredNodeRows,
    records: &[StatefulRecord],
) -> Result<(), String> {
    if let Method::Batch { operations } = method {
        return operations
            .iter()
            .try_for_each(|operation| refuse_moved_state(&Method::from(operation), rows, records));
    }
    let Some(method) = crate::authority_guard::as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        let stored = rows.stored(write.node_id())?;
        let current = stored.as_deref().and_then(decode_row);
        let after = match stored.as_deref() {
            Some(stored) => row_after(stored, current.clone(), &write),
            None => created_row(&write),
        };
        refuse_work_item(write.node_id(), current.as_ref(), after.as_ref())?;
        let Some(after) = after else { continue };
        for record in records {
            record.judge(write.node_id(), current.as_ref(), &after)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::dispatch_support::with_marked_row_work;

    const RECORD: StatefulRecord = StatefulRecord {
        machine: "ProposalMachine",
        label: "Proposal",
        id_prefix: None,
        marks: &["evidence", "project"],
        field: "status",
        initial: "proposed",
        work: MarkedRowWork::LandingRecord,
    };

    struct One(Option<Vec<u8>>);
    impl StoredNodeRows for One {
        fn stored(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self.0.clone())
        }
    }

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn row(status: &str) -> serde_json::Value {
        serde_json::json!({"type": "Proposal", "evidence": "[]", "project": "p", "status": status})
    }

    fn judged(stored: Option<serde_json::Value>, method: &Method) -> Result<(), String> {
        refuse_moved_state(method, &One(stored.map(blob)), &[RECORD])
    }

    fn add(row: serde_json::Value) -> Method {
        Method::AddNode {
            node_id: "proposal:1".into(),
            properties_msgpack: blob(row),
        }
    }

    // spec: MEDULLA-IDENTITY-R760.24
    #[test]
    fn no_plain_write_makes_or_changes_a_work_item() {
        let item = |status: &str| serde_json::json!({"node_type": "WorkItem", "status": status});
        let under = |id: &str, row: serde_json::Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        let note = || serde_json::json!({"type": "Note"});
        assert!(judged(None, &under("free", item("ready"))).is_err());
        assert!(judged(None, &under("work-item:1", note())).is_err());
        assert!(judged(Some(item("ready")), &under("free", item("failed"))).is_err());
        assert!(judged(Some(item("ready")), &under("free", note())).is_err());
        // The owner of a row is a matter of the row rules, and a source has work items too.
        let mut owned = item("ready");
        owned["_owner"] = "agent".into();
        owned["last_access"] = 5.into();
        assert!(judged(Some(item("ready")), &under("free", owned)).is_ok());
        let of_a_source = serde_json::json!({"type": "WorkItem", "title": "fix"});
        assert!(judged(None, &under("issue:1", of_a_source)).is_ok());
        let remove = Method::RemoveNode {
            node_id: "work-item:1".into(),
        };
        assert!(judged(Some(item("ready")), &remove).is_ok());
    }

    // spec: MEDULLA-IDENTITY-R760.24
    #[tokio::test]
    async fn the_state_of_a_record_moves_through_its_machine_only() {
        let approve = Method::CompareAndSetNodeFields {
            node_id: "proposal:1".into(),
            conditions_msgpack: blob(serde_json::json!({})),
            updates_msgpack: blob(serde_json::json!({"status": "approved"})),
        };
        assert_eq!(
            judged(Some(row("proposed")), &approve).unwrap_err(),
            "ACCESS_DENIED: only an event of ProposalMachine moves the 'status' of a Proposal; \
             a new one starts as 'proposed'"
        );
        assert!(judged(None, &add(row("approved"))).is_err());
        assert!(judged(None, &add(row("proposed"))).is_ok());
        // A row that becomes the record by its second write is a new one.
        let half = serde_json::json!({"type": "Proposal", "project": "p", "status": "approved"});
        assert!(judged(None, &add(half.clone())).is_ok());
        assert!(judged(Some(half), &add(row("approved"))).is_err());
        // Another field moves nothing, and a removal ends the record.
        let mut noted = row("approved");
        noted["note"] = "seen".into();
        assert!(judged(Some(row("approved")), &add(noted)).is_ok());
        let remove = Method::RemoveNode {
            node_id: "proposal:1".into(),
        };
        assert!(judged(Some(row("approved")), &remove).is_ok());
        with_marked_row_work(MarkedRowWork::LandingRecord, async {
            assert!(judged(Some(row("proposed")), &approve).is_ok());
        })
        .await;
    }
}
