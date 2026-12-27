//! The stored state of a record moves through its machine only
//! (MEDULLA-IDENTITY-R760.24, organization constitution Article XXXI).
//!
//! An operation applies an event to the machine of its record and writes the state the edge enters.
//! Every other write of that field is refused, whoever sends it: a
//! `System` identity and a caller without sign-in are refused too. A new record starts in the first
//! state. A removal and the image of a restored graph are not judged here.

use crate::protocol::Method;
use crate::sealed_guard::{
    created_row, decode_row, node_writes, row_after, NodeWrite, StoredNodeRows,
};

use medulla_mutation_types::governance_record::{RecordWrites, StateWrites};
use medulla_source_types::stateful_records::{stateful_records, StatefulRecord};

/// The stored properties of a row.
type Row = serde_json::Map<String, serde_json::Value>;

/// Whether the row is a record of `kind`.
fn is_a(kind: &StatefulRecord, node_id: &str, row: &Row) -> bool {
    let by_id = kind
        .id_prefix
        .is_some_and(|prefix| crate::authority_guard::starts_with_any(node_id, &[prefix]));
    let labelled = crate::authority_guard::is_any(row, &[kind.label]);
    let marked = || kind.marks.iter().all(|key| row.contains_key(*key));
    (by_id && (kind.id_alone || labelled)) || (labelled && marked())
}

/// Judge the row `node_id` before and after a write by the machine of `kind`.
fn refuse_moved(
    kind: &StatefulRecord,
    node_id: &str,
    current: Option<&Row>,
    after: &Row,
) -> Result<(), String> {
    if !is_a(kind, node_id, after) {
        return Ok(());
    }
    let stands = match current.filter(|row| is_a(kind, node_id, row)) {
        Some(row) => row.get(kind.field) == after.get(kind.field),
        // A new record, or a row that becomes one.
        None => after
            .get(kind.field)
            .is_none_or(|state| state.as_str() == Some(kind.initial)),
    };
    stands.then_some(()).ok_or_else(|| {
        format!(
            "ACCESS_DENIED: only an event of {} moves the '{}' of a {}; a new one starts as '{}'",
            kind.machine, kind.field, kind.label, kind.initial
        )
    })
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

/// The stored rows, and over them the rows the writes judged so far leave behind.
struct RowsSoFar<'a> {
    stored: &'a dyn StoredNodeRows,
    filters: WrittenFilters,
    written: std::collections::HashMap<String, Option<Vec<u8>>>,
}

impl StoredNodeRows for RowsSoFar<'_> {
    fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
        match self.written.get(node_id) {
            Some(row) => Ok(row.clone()),
            None => self.stored.stored(node_id),
        }
    }
}

/// The row filters some writes leave behind: the condition of each by the id of its query policy.
pub type WrittenFilters = std::collections::BTreeMap<String, String>;

impl RowsSoFar<'_> {
    /// Note the row filter that `write` leaves as `after`. A write that says nothing about a
    /// filter leaves what is noted, so an older policy is judged only when somebody changes it.
    fn note_filter(&mut self, write: &NodeWrite<'_>, after: Option<&Row>) {
        let names = |part: &str| {
            let blob = write.incoming().unwrap_or_default();
            blob.windows(part.len()).any(|at| at == part.as_bytes())
        };
        if after.is_some()
            && !["QueryPolicy", "row_filter", "predicate"]
                .into_iter()
                .any(names)
        {
            return;
        }
        let text = |row: &Row, key: &str| {
            let text = row.get(key).and_then(serde_json::Value::as_str);
            text.unwrap_or_default().to_owned()
        };
        let policy = after.filter(|row| {
            text(row, "kind") == "row_filter"
                && medulla_graph_core::graph::props_carry_label(row, "QueryPolicy")
        });
        let id = write.node_id().to_string();
        match policy {
            Some(row) => _ = self.filters.insert(id, text(row, "predicate")),
            None => _ = self.filters.remove(&id),
        }
    }
}

/// Refuse node writes of `methods`, one commit in order, that change who wrote a memory or move the
/// state of a record past its machine, unless `records` says who answers for it. Each is judged on the rows the ones before
/// it leave. The answer is the row filters they leave, which their caller judges.
pub fn refuse_moved_state<'a>(
    methods: impl IntoIterator<Item = &'a Method>,
    stored: &dyn StoredNodeRows,
    records: RecordWrites,
) -> Result<WrittenFilters, String> {
    if records.states() == StateWrites::AsStored {
        return Ok(WrittenFilters::new());
    }
    let mut rows = RowsSoFar {
        stored,
        written: Default::default(),
        filters: Default::default(),
    };
    methods.into_iter().try_for_each(|method| match method {
        Method::Batch { operations } => operations
            .iter()
            .try_for_each(|operation| judge(&Method::from(operation), &mut rows, records)),
        method => judge(method, &mut rows, records),
    })?;
    Ok(rows.filters)
}

/// The properties a caller gives a row that the engine makes of other rows, or under an id of its
/// own.
fn made_of_other_rows(method: &Method) -> Option<&[u8]> {
    match method {
        Method::CreateSummaryNode { props_msgpack, .. }
        | Method::StartTrajectory { props_msgpack }
        | Method::Consolidate {
            semantic_props_msgpack: props_msgpack,
            ..
        } => Some(props_msgpack),
        _ => None,
    }
}

fn judge(method: &Method, rows: &mut RowsSoFar<'_>, records: RecordWrites) -> Result<(), String> {
    let by_machine = records.states() == StateWrites::ByMachine;
    if let (Some(props), false) = (made_of_other_rows(method), records.authors()) {
        crate::authority_guard::refuse_changed_author(None, decode_row(props).as_ref())?;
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
        if !records.authors() {
            crate::authority_guard::refuse_changed_author(current.as_ref(), after.as_ref())?;
        }
        if let Some(after) = &after {
            medulla_graph_core::rls::refuse_unreadable_rights(after)?;
        }
        if let (Some(after), false) = (&after, by_machine) {
            for kind in stateful_records() {
                refuse_moved(&kind, write.node_id(), current.as_ref(), after)?;
            }
        }
        rows.note_filter(&write, after.as_ref());
        let left = after.as_ref().map(rmp_serde::to_vec_named).transpose();
        let left = left.map_err(|error| error.to_string())?;
        rows.written.insert(write.node_id().to_string(), left);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::dispatch_support::{record_writes, with_marked_row_work, MarkedRowWork};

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
        refuse_moved_state([method], &One(stored.map(blob)), record_writes()).map(drop)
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

    /// A commit of many rows whose stored rows are read at once refuses what single reads refuse,
    /// wherever the forbidden write stands.
    // spec: MEDULLA-IDENTITY-R760.24, MEDULLA-FEDERATED-QUERY-R747.6
    #[test]
    fn rows_read_at_once_refuse_what_single_reads_refuse() {
        use crate::governance_guard::refuse_governance_segment;
        use crate::sealed_guard::RowsOfWrites;

        /// `proposal:held` and `free` are stored, and nothing else is.
        struct Stored;
        impl StoredNodeRows for Stored {
            fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
                Ok(match node_id {
                    "proposal:held" => Some(blob(row("proposed"))),
                    "free" => Some(blob(serde_json::json!({"node_type": "WorkItem"}))),
                    "record" => Some(blob(serde_json::json!({"type": "ApprovalReceipt"}))),
                    _ => None,
                })
            }
        }
        let put = |id: &str, row: serde_json::Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        let note = || serde_json::json!({"type": "Note"});
        let cases = [
            // Forbidden by the stored row alone, by the new row alone, and by both.
            (
                put("free", note()),
                Err("only the operations on work items"),
            ),
            (put("proposal:new", row("approved")), Err("ProposalMachine")),
            (
                put("proposal:held", row("approved")),
                Err("ProposalMachine"),
            ),
            (put("record", note()), Err("ApprovalReceipt")),
            (put("proposal:held", row("proposed")), Ok(())),
        ];
        let judge = |methods: &[Method], rows: &dyn StoredNodeRows| {
            refuse_moved_state(methods, rows, record_writes())?;
            refuse_governance_segment(methods, rows, false)
        };
        const ROWS: usize = 41;
        for (write, wanted) in cases {
            for at in [0, ROWS / 2, ROWS - 1] {
                let mut segment: Vec<Method> = (0..ROWS)
                    .map(|index| put(&format!("note:{index}"), note()))
                    .collect();
                segment[at] = write.clone();
                let at_once = RowsOfWrites::read(&Stored, &segment).unwrap();
                let answer = judge(&segment, &at_once);
                assert_eq!(answer, judge(&segment, &Stored), "at {at}");
                match (&answer, wanted) {
                    (Ok(()), Ok(())) => {}
                    (Err(refusal), Err(named)) => assert!(refusal.contains(named), "{refusal}"),
                    _ => panic!("at {at}: {answer:?}, wanted {wanted:?}"),
                }
            }
        }
    }

    // spec: MEDULLA-DECISION-ENGINE-R651.14
    #[test]
    fn a_row_made_of_other_rows_names_no_author() {
        let made = |props: serde_json::Value| {
            [
                Method::Consolidate {
                    episodic_ids: vec!["memory:1".into()],
                    semantic_props_msgpack: blob(props.clone()),
                    admit_receipt_digests: vec!["0".repeat(64)],
                },
                Method::CreateSummaryNode {
                    level: 1,
                    child_ids: vec!["memory:1".into()],
                    props_msgpack: blob(props.clone()),
                },
                Method::StartTrajectory {
                    props_msgpack: blob(props),
                },
            ]
        };
        for method in made(serde_json::json!({"text": "tea", "_author_kind": "person"})) {
            let refused = judged(None, &method).unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED: who wrote a memory"));
        }
        for method in made(serde_json::json!({"text": "tea"})) {
            assert!(judged(None, &method).is_ok());
        }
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
        // The label is enough under the id of a proposal; other trades use such ids too.
        let half = serde_json::json!({"type": "Proposal", "project": "p", "status": "approved"});
        assert!(judged(None, &add(half)).is_err());
        let half = serde_json::json!({"type": "Card", "status": "approved"});
        assert!(judged(None, &add(half.clone())).is_ok());
        // A row that becomes the record by its second write is a new one.
        assert!(judged(Some(half), &add(row("approved"))).is_err());
        // The second write of one commit is judged on the row the first one leaves.
        let both = [add(row("proposed")), approve.clone()];
        assert!(refuse_moved_state(&both, &One(None), record_writes()).is_err());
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
