//! Memory snapshot rows on the request graph (MEDULLA-DURABLE-KERNEL-R085.3,
//! R085.4, R085.6): the node layout and the reads of it.
//!
//! Layout: head `memsnap:<doc>`, revision `memrev:<doc>@<revision>`,
//! retained candidate `memcand:<doc>@<n>` and acknowledgment `memack:<doc>`, where `<doc>` is the
//! digest of the owner and the `doc_id` ([`DocKey::row_part`]). This is the lowest crate the graph handler and the decide
//! handler both depend on, so both read the rows through one set of helpers.
//! Writes are planned by the graph handler as a
//! [`SnapshotPlan`](medulla_mutation_types::memory_sync::SnapshotPlan) and
//! applied by [`apply_plan`], which the commit and durable replay share.

use medulla_graph_core::graph::GraphCore;
use medulla_graph_core::rls::HELD_KEYS;
use medulla_mutation_types::memory_sync::{
    revision_node_id, DocKey, MemorySnapshotHead, MemorySnapshotRead, SnapshotPlan,
    SnapshotRowWrite,
};
use medulla_types_contract::contract::Digest256;
use serde::{Deserialize, Serialize};

/// The node label of a memory snapshot head row.
pub const HEAD_LABEL: &str = "MemorySnapshot";
/// The node label of a memory snapshot revision row.
pub const REVISION_LABEL: &str = "MemoryRevision";
/// The node label of a retained candidate row.
pub const CANDIDATE_LABEL: &str = "MemoryCandidate";
/// The node label of an acknowledgment row.
pub const ACK_LABEL: &str = "MemoryAck";

/// A head or revision row: the head record and the bytes it stands for.
#[derive(Serialize, Deserialize)]
pub struct RevisionRow {
    /// The row label, [`HEAD_LABEL`] or [`REVISION_LABEL`].
    pub label: String,
    /// The head record this row stands for.
    pub head: MemorySnapshotHead,
    /// The document content at this revision.
    pub content: String,
    /// The engine clock at the commit that wrote this revision. The revision
    /// before it was superseded at this time (MEDULLA-DURABLE-KERNEL-R085.7).
    /// `None` in a row of an earlier version, which did not store the time.
    #[serde(default)]
    pub committed_at_ms: Option<u64>,
}

/// A retained candidate row.
#[derive(Serialize, Deserialize)]
pub struct CandidateRow {
    /// The row label, [`CANDIDATE_LABEL`].
    pub label: String,
    /// The revision the candidate was written against.
    pub base_revision: u64,
    /// The candidate content.
    pub content: String,
    /// The digest of the candidate content.
    pub content_digest: Digest256,
    /// Whether the conflict this candidate holds is resolved.
    pub resolved: bool,
    /// The commit time of the resolution; `None` while the conflict is open.
    #[serde(default)]
    pub resolved_at_ms: Option<u64>,
    /// The agent whose save was retained; `None` in a row of an earlier version
    /// (MEDULLA-DURABLE-KERNEL-R085.12).
    #[serde(default)]
    pub author: Option<String>,
}

/// An acknowledgment row.
#[derive(Serialize, Deserialize)]
pub struct AckRow {
    /// The row label, [`ACK_LABEL`].
    pub label: String,
    /// The revision the holder acknowledged.
    pub revision: u64,
    /// The digest of the acknowledged content.
    pub content_digest: Digest256,
    /// The observation generation the acknowledgment was made at.
    pub observation_generation: u64,
}

/// The canonical property bytes of one row.
pub fn encode_row<T: Serialize>(row: &T) -> Vec<u8> {
    let value = serde_json::to_value(row).unwrap_or(serde_json::Value::Null);
    rmp_serde::to_vec_named(&value).unwrap_or_default()
}

/// One typed row decoded from the property bytes a plan write carries.
pub fn decode_row<T: for<'de> Deserialize<'de>>(bytes: &[u8]) -> Option<T> {
    let value: serde_json::Value = rmp_serde::from_slice(bytes).ok()?;
    serde_json::from_value(value).ok()
}

/// The node id of a document's head.
pub fn head_node_id(doc: &DocKey) -> String {
    format!("memsnap:{}", doc.row_part())
}

/// The id prefix of a document's retained candidates.
pub fn candidate_prefix(doc: &DocKey) -> String {
    format!("memcand:{}@", doc.row_part())
}

/// The node id of a document's acknowledgment.
pub fn ack_node_id(doc: &DocKey) -> String {
    format!("memack:{}", doc.row_part())
}

/// One typed row of `id`, if it exists and decodes.
pub fn load_row<T: for<'de> Deserialize<'de>>(core: &GraphCore, id: &str) -> Option<T> {
    core.get_node_properties(id)
        .and_then(|bytes| decode_row(&bytes))
}

/// The accepted head of `doc`, if any.
pub fn load_head(core: &GraphCore, doc: &DocKey) -> Option<MemorySnapshotHead> {
    load_row::<RevisionRow>(core, &head_node_id(doc)).map(|row| row.head)
}

/// The head (`revision` `None`) or a retained revision, with its bytes.
pub fn read(core: &GraphCore, doc: &DocKey, revision: Option<u64>) -> Option<MemorySnapshotRead> {
    let id = match revision {
        None => head_node_id(doc),
        Some(revision) => revision_node_id(doc, revision),
    };
    core.get_node_properties(&id)
        .and_then(|bytes| read_of(&bytes))
}

/// The answer of one head or revision row.
pub fn read_of(row: &[u8]) -> Option<MemorySnapshotRead> {
    decode_row::<RevisionRow>(row).map(|row| MemorySnapshotRead {
        head: row.head,
        content: row.content,
        search_state: None,
    })
}

/// The place of a head in a list: `doc_id`, then owner. A `doc_id` holds no space.
pub fn list_position(head: &MemorySnapshotHead) -> String {
    format!("{} {}", head.doc_id.as_str(), head.owner)
}

/// Every head whose `doc_id` starts with `prefix`, in the order of [`list_position`].
pub fn list_heads(core: &GraphCore, prefix: &str) -> Vec<MemorySnapshotHead> {
    let mut heads: Vec<MemorySnapshotHead> = core
        .get_nodes_by_label(HEAD_LABEL, usize::MAX)
        .into_iter()
        .filter_map(|(_, bytes)| decode_row::<RevisionRow>(&bytes))
        .map(|row| row.head)
        .filter(|head| head.doc_id.as_str().starts_with(prefix))
        .collect();
    heads.sort_by_cached_key(list_position);
    heads
}

/// The retained candidates of `doc`, with their numbers.
pub fn candidates(core: &GraphCore, doc: &DocKey) -> Vec<(u64, CandidateRow)> {
    let prefix = candidate_prefix(doc);
    core.get_nodes_by_label(CANDIDATE_LABEL, usize::MAX)
        .into_iter()
        .filter_map(|(id, bytes)| {
            let n = id.strip_prefix(&prefix)?.parse::<u64>().ok()?;
            Some((n, decode_row::<CandidateRow>(&bytes)?))
        })
        .collect()
}

/// Which blobs of one document stay held and which release.
pub struct RetentionPlan {
    /// `(slot, content)` to keep held.
    pub held: Vec<(SnapshotSlot, String)>,
    /// `(slot, content digest hex)` to release.
    pub released: Vec<(SnapshotSlot, String)>,
}

/// Which stored content of a document a blob holder names: a numbered revision
/// or a numbered retained candidate (MEDULLA-DURABLE-KERNEL-R085.4). Revision
/// and candidate numbers are separate sequences, so the holder id says which.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SnapshotSlot {
    /// A numbered revision.
    Revision(u64),
    /// A numbered retained candidate.
    Candidate(u64),
}

impl SnapshotSlot {
    /// The blob holder id: `memory_snapshot:<doc>@<n>` for revision `n`,
    /// `memory_snapshot:<doc>@c<n>` for candidate `n`.
    pub fn holder_id(&self, doc: &DocKey) -> String {
        match self {
            Self::Revision(n) => format!("memory_snapshot:{}@{n}", doc.row_part()),
            Self::Candidate(n) => format!("memory_snapshot:{}@c{n}", doc.row_part()),
        }
    }
}

/// The retention split of `doc` at `now_ms` (MEDULLA-DURABLE-KERNEL-R085.7). A
/// superseded revision releases once `history_retention_s` has passed since the
/// commit of the revision that superseded it (never when that time is not known),
/// or when it is older than the newest `max_revisions` revisions (oldest first). The head is always held. A
/// resolved candidate releases once `history_retention_s` has passed since its
/// resolution; an unresolved conflict candidate is never released.
pub fn retention_plan(
    core: &GraphCore,
    doc: &DocKey,
    now_ms: u64,
    history_retention_s: u64,
    max_revisions: u64,
) -> RetentionPlan {
    let retention_ms = history_retention_s.saturating_mul(1000);
    let mut plan = RetentionPlan {
        held: Vec::new(),
        released: Vec::new(),
    };
    if let Some(head) = load_head(core, doc) {
        let first_kept = head.revision.saturating_sub(max_revisions) + 1;
        for revision in 1..=head.revision {
            let Some(row) = load_row::<RevisionRow>(core, &revision_node_id(doc, revision)) else {
                continue;
            };
            let superseded_at = if revision < head.revision {
                load_row::<RevisionRow>(core, &revision_node_id(doc, revision + 1))
                    .and_then(|next| next.committed_at_ms)
            } else {
                None
            };
            let past_deadline =
                superseded_at.is_some_and(|at| now_ms >= at.saturating_add(retention_ms));
            if revision < first_kept || past_deadline {
                plan.released.push((
                    SnapshotSlot::Revision(revision),
                    row.head.content_digest.to_hex(),
                ));
            } else {
                plan.held
                    .push((SnapshotSlot::Revision(revision), row.content));
            }
        }
    }
    for (number, row) in candidates(core, doc) {
        let past_deadline = row.resolved
            && row
                .resolved_at_ms
                .is_some_and(|at| now_ms >= at.saturating_add(retention_ms));
        if past_deadline {
            plan.released
                .push((SnapshotSlot::Candidate(number), row.content_digest.to_hex()));
        } else {
            plan.held
                .push((SnapshotSlot::Candidate(number), row.content));
        }
    }
    plan
}

/// The bytes of content the graph holds for memory snapshots: every document's
/// head plus every retained candidate (MEDULLA-DURABLE-KERNEL-R085.7). A head
/// is the document's current bytes; earlier revisions release on the retention
/// rules and do not count against the tenant's capacity.
pub fn held_bytes(core: &GraphCore) -> u64 {
    let heads: u64 = core
        .get_nodes_by_label(HEAD_LABEL, usize::MAX)
        .into_iter()
        .filter_map(|(_, bytes)| decode_row::<RevisionRow>(&bytes))
        .map(|row| u64::from(row.head.content_len))
        .sum();
    let candidates: u64 = core
        .get_nodes_by_label(CANDIDATE_LABEL, usize::MAX)
        .into_iter()
        .filter_map(|(_, bytes)| decode_row::<CandidateRow>(&bytes))
        .filter(|row| !row.resolved)
        .map(|row| row.content.len() as u64)
        .sum();
    heads + candidates
}

/// Whether holding `incoming` more bytes would pass `capacity_bytes`.
pub fn exceeds_capacity(held: u64, incoming: u64, capacity_bytes: u64) -> bool {
    held.saturating_add(incoming) > capacity_bytes
}

/// The owner, sharing and markings the stored head `blob` gives its document. A head without an
/// owner, written by an earlier version, belongs to the agent stamped as its writer, and is
/// private unless it says otherwise (MEDULLA-DURABLE-KERNEL-R085.12).
fn access_of(blob: &[u8]) -> serde_json::Map<String, serde_json::Value> {
    let row = medulla_types::msgpack::decode_property_object(blob).unwrap_or_default();
    let mut access: serde_json::Map<String, serde_json::Value> = HELD_KEYS
        .iter()
        .filter_map(|key| Some(((*key).to_string(), row.get(*key)?.clone())))
        .collect();
    let owned = access.contains_key("_owner_id") || access.contains_key("_owner");
    let writer = row
        .get("head")
        .and_then(|head| head.pointer("/provenance/actor"))
        .filter(|_| !owned);
    if let Some(writer) = writer {
        access.insert("_owner_id".into(), writer.clone());
        if !["_shared_scope", "_grants", "_visibility"]
            .iter()
            .any(|key| access.contains_key(*key))
        {
            access.insert("_shared_scope".into(), "private".into());
        }
    }
    access
}

/// The access of the row `id` of `doc`, whose head has `access`. Only the head is shared: every
/// other row is private to the owner, so a withdrawn share closes the whole document at once
/// (MEDULLA-DURABLE-KERNEL-R085.12).
fn row_access(
    doc: &DocKey,
    id: &str,
    access: &serde_json::Map<String, serde_json::Value>,
) -> serde_json::Map<String, serde_json::Value> {
    let mut access = access.clone();
    if id != head_node_id(doc) {
        access.remove("_grants");
        access.remove("_grant_rights");
        access.insert("_shared_scope".into(), "private".into());
        access.insert("_visibility".into(), "private".into());
    }
    access
}

/// The revision row `blob` of `doc` with the sharing of the stored `head`. A row that names no
/// owner, written by an earlier version, stays as it is.
pub fn shared_as_head(blob: &[u8], head: &[u8]) -> Vec<u8> {
    let decoded = medulla_types::msgpack::decode_property_object;
    let (Ok(mut row), Ok(head)) = (decoded(blob), decoded(head)) else {
        return blob.to_vec();
    };
    if !row.contains_key("_owner_id") && !row.contains_key("_owner") {
        return blob.to_vec();
    }
    for key in [
        "_owner_id",
        "_owner",
        "_shared_scope",
        "_grants",
        "_grant_rights",
        "_visibility",
        medulla_graph_core::rls::KEPT_FOR_KEY,
    ] {
        row.remove(key);
        if let Some(value) = head.get(key) {
            row.insert(key.into(), value.clone());
        }
    }
    encode_row(&row)
}

/// `writes` with the access of the stored head of `doc`, if there is one: a save never changes
/// the owner, the sharing or the markings of a document (MEDULLA-DURABLE-KERNEL-R085.12).
pub fn with_stored_access(
    core: &GraphCore,
    doc: &DocKey,
    mut writes: Vec<SnapshotRowWrite>,
) -> Vec<SnapshotRowWrite> {
    let Some(head) = core.get_node_properties(&head_node_id(doc)) else {
        return writes;
    };
    let access = access_of(&head);
    for write in &mut writes {
        if let Ok(mut row) =
            medulla_types::msgpack::decode_property_object(&write.properties_msgpack)
        {
            row.extend(row_access(doc, &write.node_id, &access));
            write.properties_msgpack = encode_row(&row);
        }
    }
    writes
}

/// Whether every row `plan` writes still has the access of the stored head.
fn keeps_stored_access(core: &GraphCore, doc: &DocKey, plan: &SnapshotPlan) -> bool {
    let Some(head) = core.get_node_properties(&head_node_id(doc)) else {
        return true;
    };
    let access = access_of(&head);
    plan.writes.iter().all(|write| {
        let access = row_access(doc, &write.node_id, &access);
        medulla_types::msgpack::decode_property_object(&write.properties_msgpack).is_ok_and(|row| {
            HELD_KEYS
                .iter()
                .all(|key| row.get(*key) == access.get(*key))
        })
    })
}

/// Whether `core` still holds the pre-image `plan` was decided against: the same
/// head revision, the same owner, sharing and markings, and the same number of retained
/// candidates of `doc`.
pub fn plan_is_current(core: &GraphCore, doc: &DocKey, plan: &SnapshotPlan) -> bool {
    load_head(core, doc).map(|head| head.revision) == plan.base_revision
        && candidates(core, doc).len() as u64 == plan.base_candidates
        && keeps_stored_access(core, doc, plan)
}

/// Write the rows of `plan`. The commit and durable replay both call this, so
/// both reach byte-identical rows.
pub fn apply_plan(core: &GraphCore, plan: &SnapshotPlan) {
    for write in &plan.writes {
        core.add_node(write.node_id.clone(), write.properties_msgpack.clone());
    }
}
