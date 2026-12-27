//! Whether what somebody may read of a graph can have changed since an answer was made
//! (MEDULLA-FEDERATED-QUERY-R770.9).
//!
//! An answer that is kept over later writes carries the mark of its graph. The mark becomes
//! another one with every write that can take a right away: a changed access key, marking or
//! label of a row, a removed row, a row the rules read themselves, and every write that does not
//! say which rows it changed. It is never the same in two processes or for two loads of a graph,
//! so an answer from before a start is made again.

use std::sync::atomic::{AtomicU64, Ordering};

use serde_json::Value;

use super::GraphCore;
use crate::index::ChangeSet;

/// The keys without a leading underscore that say who reads a row, whose it is or what it is.
const DECIDING_KEYS: [&str; 9] = [
    "type",
    "node_type",
    "labels",
    "owner",
    "owner_tenant",
    "tenant_id",
    "author_tenant",
    "share_scope",
    crate::rls::SOURCE_ACL_SYNCED_KEY,
];

/// The start of every key by which a source says who reads its records.
const SOURCE_KEYS: &str = "source_";

/// The labels of the rows that the row rules read to judge other rows.
const RULE_LABELS: [&str; 3] = ["SourceGroup", "TenantParent", "cat:StewardshipAssignment"];

#[derive(Debug)]
pub(super) struct RightsMark {
    /// Another one for every image of a graph: when and in which process it was made, and its
    /// number there.
    image: String,
    changes: AtomicU64,
    /// The highest version whose writes were looked at.
    judged: AtomicU64,
}

impl Default for RightsMark {
    fn default() -> Self {
        static IMAGES: AtomicU64 = AtomicU64::new(0);
        let made = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
        let made = made.map_or(0, |since| since.as_nanos());
        let number = IMAGES.fetch_add(1, Ordering::Relaxed);
        Self {
            image: format!("{made:x}-{:x}-{number:x}", std::process::id()),
            changes: AtomicU64::new(0),
            judged: AtomicU64::new(0),
        }
    }
}

impl RightsMark {
    pub(super) fn changed(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    /// The graph has the version `version` now; nobody looked at the writes of one that was not
    /// named before.
    pub(super) fn published(&self, version: u64) {
        if version > self.judged.load(Ordering::Acquire) {
            self.changed();
        }
    }
}

fn decides(key: &str) -> bool {
    key.starts_with('_') || key.starts_with(SOURCE_KEYS) || DECIDING_KEYS.contains(&key)
}

fn is_a_rule(row: &Value) -> bool {
    let labels = ["type", "node_type"].map(|key| row.get(key).and_then(Value::as_str));
    labels
        .iter()
        .flatten()
        .any(|label| RULE_LABELS.contains(label))
}

/// Whether the rights in `before` are those in `after`.
fn same_rights(before: &Value, after: &Value) -> bool {
    let (Some(before), Some(after)) = (before.as_object(), after.as_object()) else {
        return false;
    };
    let keys = before.keys().chain(after.keys());
    let mut deciding = keys.filter(|key| decides(key));
    deciding.all(|key| before.get(key) == after.get(key))
}

impl GraphCore {
    /// Name the write that made the present declaration of the vectors: who wrote and when. A
    /// declaration that has its name keeps it.
    pub fn name_vector_declaration(&self, by: &str, at_ms: u64) {
        let writer = medulla_semantic_index::declaration::VectorWriter { by, at_ms };
        self.semantic_store.write().name_declaration(writer);
    }

    /// The mark an answer is kept with. `None` when a policy of the graph decides who reads a
    /// row: it can depend on more than the rows.
    pub fn rights_mark(&self) -> Option<String> {
        let image = self.image();
        if let Some(carried) = self.carried_rights.get() {
            return carried.clone();
        }
        let mark = &image.rights_mark;
        let changes = mark.changes.load(Ordering::Acquire);
        // An answer over an image the graph shows no more is not kept, and none is taken.
        (!self.names_policy() && !self.is_superseded()).then(|| format!("{}:{changes}", mark.image))
    }

    /// This image is a working copy: what is kept while a request uses it is kept under `mark`,
    /// the mark its graph had before the copy was read.
    pub fn carry_rights_mark(&self, mark: Option<String>) {
        let _ = self.carried_rights.set(mark);
    }

    /// Look at the rows a writer names for `version` before they are published.
    pub(super) fn judge_rights(&self, change: &ChangeSet, version: u64) {
        let image = self.live();
        let stored = |id: &str| self.node_props_value(id, None);
        let decode = |blob: &Vec<u8>| medulla_types::msgpack::decode_property_value(blob).ok();
        let added = change.added_nodes.iter().all(|node| {
            let Some(row) = stored(&node.id).filter(|row| !is_a_rule(row)) else {
                return false;
            };
            match change.replaced_node_props.get(&node.id).map(decode) {
                None => true,
                Some(before) => before.is_some_and(|before| same_rights(&before, &row)),
            }
        });
        let harmless = change.removed_nodes.is_empty()
            && added
            && change.updated_nodes.iter().all(|node| {
                let fields = node.changed_fields.as_ref();
                fields.is_some_and(|fields| !fields.iter().any(|field| decides(field)))
                    && stored(&node.id).is_some_and(|row| !is_a_rule(&row))
            });
        if !harmless {
            image.rights_mark.changed();
        }
        image
            .rights_mark
            .judged
            .fetch_max(version, Ordering::AcqRel);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write(core: &GraphCore, id: &str, row: Value) {
        let mut change = ChangeSet::new();
        let before = core.get_node_properties(id);
        if let Some(before) = before {
            change
                .replaced_node_props
                .insert(id.into(), before.to_vec());
        }
        core.add_node_no_ledger(id.into(), rmp_serde::to_vec_named(&row).unwrap());
        change.record_add_node(id.into());
        core.maintain_indexes(&change);
        core.mark_dirty();
    }

    // spec: MEDULLA-FEDERATED-QUERY-R770.9
    #[test]
    fn the_mark_stays_for_new_content_and_ends_with_a_right() {
        let core = GraphCore::new();
        write(&core, "a", json!({"type": "T", "_grants": ["b"], "n": 1}));
        let mark = core.rights_mark();
        write(&core, "a", json!({"type": "T", "_grants": ["b"], "n": 2}));
        write(&core, "new", json!({"type": "T"}));
        assert_eq!(core.rights_mark(), mark);

        let mut last = mark;
        let mut ends = |core: &GraphCore, why: &str| {
            let now = core.rights_mark();
            assert_ne!(now, last, "{why}");
            last = now;
        };
        write(&core, "a", json!({"type": "T", "n": 2}));
        ends(&core, "a share that was withdrawn");
        write(&core, "a", json!({"type": "T", "n": 2, "_markings": ["m"]}));
        ends(&core, "a marking");
        write(&core, "a", json!({"type": "U", "n": 2, "_markings": ["m"]}));
        ends(&core, "another label");
        write(&core, "g", json!({"type": "SourceGroup", "members": []}));
        ends(&core, "a row the rules read");
        let mut change = ChangeSet::new();
        change.record_remove_node("a".into());
        core.maintain_indexes(&change);
        core.mark_dirty();
        ends(&core, "a row that is gone");
        core.mark_dirty();
        ends(&core, "a write that names no rows");
        core.invalidate_indexes();
        ends(&core, "another content");
        assert_ne!(
            GraphCore::new().rights_mark(),
            GraphCore::new().rights_mark()
        );
    }
}
