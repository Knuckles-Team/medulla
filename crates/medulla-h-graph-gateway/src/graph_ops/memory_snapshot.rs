//! Served memory snapshot reads, listing and sync (MEDULLA-DURABLE-KERNEL-R085.2,
//! R085.3, R085.4, R085.5).
//!
//! The scope check (`memory:read` / `memory:write`) runs at the request
//! boundary before this module is reached and refuses with
//! `MEMSYNC_NOT_AVAILABLE`. Every refusal here is decided before the commit
//! and writes nothing. A sync is planned, then applied: [`decide_sync`] decides
//! against the stored rows and returns the outcome with the rows it writes;
//! the router arm gates it and hands the plan back on the method, and
//! [`sync`] commits it through the gateway only over the pre-image it was
//! decided against. The row layout and reads live in
//! `medulla_core::memory_snapshot`, shared with the decide handler.

use std::collections::BTreeSet;

use super::memory_cursor;
use medulla_core::memory_snapshot as store;
use medulla_core::memory_snapshot::{AckRow, CandidateRow, RevisionRow, SnapshotSlot};
use medulla_graph_core::graph::GraphCore;
use medulla_mutation_types::memory_sync::{
    decide, revision_node_id, Decision, DocId, DocKey, ListCursor, MemoryDocKind,
    MemorySnapshotHead, MemorySnapshotList, MemorySnapshotRead, MemorySyncError, MemorySyncRefusal,
    Resolution, SearchStateEvidence, SnapshotPlan, SnapshotProvenance, SnapshotRowWrite,
    SyncAction, SyncOutcome, SyncReceipt, SyncRequest, SyncStamp, SyncStanding,
};
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::result_contract::graph as results;
use medulla_protocol_types_result_contract::support_04::{Response, ResultPayload};
use medulla_server_api_knob_config::carrier::GraphReadAuthority;
use medulla_server_mutation::mutation::{MutationCtx, MutationPlan};
use medulla_server_ops::api::ingest::graph::commit_gateway;
use medulla_types_contract::contract::Digest256;
use medulla_work_types::memory::{validate_search_state, MemoryError, SearchStateEnvelope};

/// `limit` default and maximum of `ListMemorySnapshots`.
const DEFAULT_LIMIT: u32 = 50;
const MAX_LIMIT: u32 = 200;

/// The answer to a save of a document its caller may only read.
const READ_ONLY: &str = "ACCESS_DENIED: the document may be read but not saved: only its owner \
                         and the team it is shared with save it";

fn refuse(req_id: u64, code: MemorySyncRefusal) -> Response {
    Response::err(req_id, code.as_str())
}

fn payload(req_id: u64, body: Result<ResultPayload, String>) -> Response {
    match body {
        Ok(payload) => Response::ok(req_id, payload),
        Err(error) => Response::err(req_id, error),
    }
}

/// Whose names the caller uses: its own. An engine without sign-in has one name space.
pub fn name_space(authority: &GraphReadAuthority) -> &str {
    authority.actor().unwrap_or("anonymous")
}

/// The document a caller names: `doc_id` of `owner`, or its own.
fn parse_doc(
    req_id: u64,
    authority: &GraphReadAuthority,
    doc_id: &str,
    owner: Option<&str>,
) -> Result<DocKey, Box<Response>> {
    DocId::new(doc_id)
        .map(|doc| DocKey::new(owner.unwrap_or(name_space(authority)), &doc))
        .map_err(|MemorySyncError { code, .. }| Box::new(refuse(req_id, code)))
}

/// The retained `revision` of a document whose head the caller reads in full in `core`. The
/// sharing of the head decides, and the markings of the revision row itself
/// (MEDULLA-DURABLE-KERNEL-R085.12).
fn read_revision(
    core: &GraphCore,
    raw_core: &GraphCore,
    authority: &GraphReadAuthority,
    doc: &DocKey,
    revision: u64,
) -> Option<MemorySnapshotRead> {
    use medulla_server_api_knob_config::row_sight::RowSight;
    store::load_head(core, doc)?;
    let head = raw_core.get_node_properties(&store::head_node_id(doc))?;
    let id = revision_node_id(doc, revision);
    let row = store::shared_as_head(&raw_core.get_node_properties(&id)?, &head);
    (authority.row_sight(raw_core, &id, &row) == RowSight::Full)
        .then(|| store::read_of(&row))
        .flatten()
}

/// `ReadMemorySnapshot`: the head or a retained revision with its bytes. `core` holds the rows
/// the caller reads, `raw_core` every row.
pub fn read(
    req_id: u64,
    core: &GraphCore,
    raw_core: &GraphCore,
    authority: &GraphReadAuthority,
    (doc_id, owner): (&str, Option<&str>),
    revision: Option<u64>,
) -> Response {
    let doc = match parse_doc(req_id, authority, doc_id, owner) {
        Ok(doc) => doc,
        Err(response) => return *response,
    };
    let found = match revision {
        None => store::read(core, &doc, None),
        Some(revision) => read_revision(core, raw_core, authority, &doc, revision),
    };
    match found.map(with_search_state) {
        Some(found) => payload(
            req_id,
            ResultPayload::of::<results::ReadMemorySnapshot>(found),
        ),
        None => refuse(req_id, MemorySyncRefusal::NotAvailable),
    }
}

/// Attach the derived evidence of a saved search state to its read
/// (MEDULLA-DECISION-ENGINE-R149.5). A body that no longer parses as a search
/// state carries no evidence; nothing is invented.
fn with_search_state(mut read: MemorySnapshotRead) -> MemorySnapshotRead {
    if read.head.doc_kind != MemoryDocKind::SearchState {
        return read;
    }
    let Ok(envelope) = serde_json::from_str::<SearchStateEnvelope>(&read.content) else {
        return read;
    };
    let hex = [
        envelope.transcript_digest().to_hex(),
        envelope.evidence_digest().to_hex(),
        envelope.constraints_digest().to_hex(),
        envelope.open_claims_digest().to_hex(),
    ];
    let premises = vec![
        format!("search:run={}", envelope.search_run_id),
        format!("search:revision={}", envelope.state_revision),
        format!("search:transcript={}", hex[0]),
        format!("search:evidence={}", hex[1]),
        format!("search:constraints={}", hex[2]),
        format!("search:open_claims={}", hex[3]),
    ];
    let [transcript_digest, evidence_digest, constraints_digest, open_claims_digest] = hex;
    read.search_state = Some(SearchStateEvidence {
        search_run_id: envelope.search_run_id,
        state_revision: envelope.state_revision,
        transcript_digest,
        evidence_digest,
        constraints_digest,
        open_claims_digest,
        recovered_at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
        premises,
    });
    read
}

/// Refuse a `SearchState` submission or merge whose body is above
/// `knob memory.search_state_max_bytes`. This runs before the general content
/// ceiling of `SyncRequest::validate`, so a search state that breaks both limits
/// reports the one its own row names (MEDULLA-DECISION-ENGINE-R149.4).
pub fn check_search_state_size(request: &SyncRequest) -> Result<(), String> {
    use medulla_mutation_types::memory_sync::{Resolution, SyncAction};
    if request.doc_kind != MemoryDocKind::SearchState {
        return Ok(());
    }
    let content = match &request.action {
        SyncAction::Submit { content, .. } => content,
        SyncAction::Resolve {
            resolution: Resolution::Merged { content, .. },
            ..
        } => content,
        _ => return Ok(()),
    };
    let max = super::memory_surface::search_state_max_bytes();
    if content.len() as u64 > max {
        return Err(MemoryError::SearchStateTooLarge(format!(
            "body is {} bytes, above knob memory.search_state_max_bytes ({max})",
            content.len()
        ))
        .to_string());
    }
    Ok(())
}

/// Refuse a `SearchState` document whose planned revision is not a valid
/// search state (MEDULLA-DECISION-ENGINE-R149.3, R149.4). Only an outcome that
/// writes a new revision is checked: a conflict keeps the head and returns the
/// R085 outcome, and every refusal here is decided before the commit, so the
/// head is unchanged.
pub fn check_doc_kind(
    request: &SyncRequest,
    outcome: &SyncOutcome,
    plan: &SnapshotPlan,
) -> Result<(), String> {
    if request.doc_kind != MemoryDocKind::SearchState {
        return Ok(());
    }
    let (SyncOutcome::Accepted { head } | SyncOutcome::Resolved { head }) = outcome else {
        return Ok(());
    };
    let Some((_, content)) = planned_content(plan, &head.key(), outcome) else {
        return Ok(());
    };
    let max = super::memory_surface::search_state_max_bytes();
    if content.len() as u64 > max {
        return Err(MemoryError::SearchStateTooLarge(format!(
            "body is {} bytes, above knob memory.search_state_max_bytes ({max})",
            content.len()
        ))
        .to_string());
    }
    validate_search_state(
        content.as_bytes(),
        head.revision,
        head.parent_revision.unwrap_or(0),
    )
    .map(|_| ())
    .map_err(|error| error.to_string())
}

/// Whether `authority` may read the stored head `blob` of a document. A head without an owner
/// key is judged as a row of the agent the engine stamped as its writer.
fn head_readable(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    head_id: &str,
    blob: &[u8],
) -> bool {
    use medulla_server_api_knob_config::row_sight::RowSight;
    authority.row_readable(core, head_id)
        || owned_by_its_writer(authority, blob)
            .is_some_and(|owned| authority.row_sight(core, head_id, &owned) == RowSight::Full)
}

/// The bytes of the unowned head `blob` with the caller as its owner, when the caller wrote it.
#[cfg(feature = "security")]
fn owned_by_its_writer(authority: &GraphReadAuthority, blob: &[u8]) -> Option<Vec<u8>> {
    use medulla_graph_core::rls;
    if rls::row_visibility(blob).owner.is_some() {
        return None;
    }
    let mut row = medulla_types::msgpack::decode_property_value(blob).ok()?;
    let writer = row.pointer("/head/provenance/actor")?.as_str()?.to_owned();
    if Some(writer.as_str()) != authority.actor() {
        return None;
    }
    row.as_object_mut()?
        .insert(rls::RLS_OWNER_ID_KEY.to_string(), writer.into());
    Some(store::encode_row(&row))
}

/// Without `security` every row is readable as it is.
#[cfg(not(feature = "security"))]
fn owned_by_its_writer(_authority: &GraphReadAuthority, _blob: &[u8]) -> Option<Vec<u8>> {
    None
}

/// Refuse a sync of a document the caller may not read, and every sync but an observation of one
/// the caller may read and not save, before anything is compared or stored
/// (MEDULLA-DURABLE-KERNEL-R085.12). A document of another owner that is absent and one the caller
/// may not read answer alike, and nobody makes a document in the names of another owner
/// (MEDULLA-DURABLE-KERNEL-R085.13). A stored head that does not decode is not an absent
/// one: a caller who may read it gets a refusal that names the document.
pub fn check_document_rights(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    request: &SyncRequest,
) -> Result<(), String> {
    let coded = |refusal: MemorySyncRefusal| Err(refusal.as_str().to_string());
    let caller = name_space(authority);
    let head_id = store::head_node_id(&request.key(caller));
    let Ok(stored) = core.get_node_properties_checked(&head_id) else {
        return coded(MemorySyncRefusal::StorageUnavailable);
    };
    let Some(blob) = stored else {
        return match request.owner.as_deref() {
            Some(owner) if owner != caller => coded(MemorySyncRefusal::NotAvailable),
            _ => Ok(()),
        };
    };
    if !head_readable(core, authority, &head_id, &blob) {
        return coded(MemorySyncRefusal::NotAvailable);
    }
    let saves =
        authority.may_save_document(&blob) || owned_by_its_writer(authority, &blob).is_some();
    if !saves && !matches!(request.action, SyncAction::ObserveFile { .. }) {
        return Err(READ_ONLY.to_string());
    }
    require_decodable(&blob, request)
}

/// Refuse a stored head that does not decode, with the name of the document.
fn require_decodable(blob: &[u8], request: &SyncRequest) -> Result<(), String> {
    if store::decode_row::<RevisionRow>(blob).is_none() {
        return Err(format!(
            "{}: the stored document {:?} is not readable",
            MemorySyncRefusal::StorageUnavailable.as_str(),
            request.doc_id.as_str()
        ));
    }
    Ok(())
}

/// The retained candidates of `doc` that count as absent for the caller: the caller may not
/// read the row, and its author is unknown or may not read the document. Without a stored head
/// nobody is known to read the document, and every candidate counts as absent
/// (MEDULLA-DURABLE-KERNEL-R085.12).
pub fn withheld_candidates(
    core: &GraphCore,
    authority: &GraphReadAuthority,
    doc: &DocKey,
) -> BTreeSet<u64> {
    let head = core.get_node_properties(&store::head_node_id(doc));
    store::candidates(core, doc)
        .into_iter()
        .filter(|(number, row)| {
            let id = format!("{}{number}", store::candidate_prefix(doc));
            let Some(head) = &head else {
                return true;
            };
            !authority.row_readable(core, &id)
                && !row
                    .author
                    .as_deref()
                    .is_some_and(|author| authority.agent_reads(author, head))
        })
        .map(|(number, _)| number)
        .collect()
}

/// Wall-clock seconds, the clock cursor expiry is judged on.
pub fn now_s() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or(0)
}

/// The caller and filter one `ListMemorySnapshots` page is bound to.
pub struct ListScope<'a> {
    pub secret: &'a str,
    pub authority: &'a medulla_server_api_knob_config::carrier::GraphReadAuthority,
    pub graph_name: &'a str,
    pub now_s: u64,
}

/// `ListMemorySnapshots`: heads in `doc_id` order, at most `limit`, resumed
/// after the signed cursor's `doc_id` (R085.2). The page reads the caller's
/// visible view only, so it carries no hidden count, id or digest.
pub fn list(
    req_id: u64,
    core: &GraphCore,
    scope: &ListScope<'_>,
    prefix: &str,
    limit: Option<u32>,
    cursor: Option<&str>,
) -> Response {
    let limit = limit.unwrap_or(DEFAULT_LIMIT).clamp(1, MAX_LIMIT);
    match list_page(core, scope, prefix, limit, cursor) {
        Ok(page) => payload(
            req_id,
            ResultPayload::of::<results::ListMemorySnapshots>(page),
        ),
        Err(code) => refuse(req_id, code),
    }
}

fn list_page(
    core: &GraphCore,
    scope: &ListScope<'_>,
    prefix: &str,
    limit: u32,
    cursor: Option<&str>,
) -> Result<MemorySnapshotList, MemorySyncRefusal> {
    let carrier = scope
        .authority
        .carrier()
        .ok_or(MemorySyncRefusal::NotAvailable)?;
    let binding = memory_cursor::CursorBinding {
        tenant: carrier.tenant_scope(),
        graph_incarnation: scope.graph_name,
        principal: carrier.agent_id(),
        policy_digest: carrier.authority_digest(),
        prefix,
        limit,
    };
    let ttl_s = medulla_server_api_knob_config::knob_config::knobs().memory_sync_cursor_ttl_s;
    let after = cursor
        .map(|token| memory_cursor::decode(scope.secret, &binding, token, scope.now_s, ttl_s))
        .transpose()?;
    let mut heads: Vec<_> = store::list_heads(core, prefix)
        .into_iter()
        .filter(|head| {
            after
                .as_deref()
                .is_none_or(|last| store::list_position(head).as_str() > last)
        })
        .take(limit as usize + 1)
        .collect();
    let more = heads.len() > limit as usize;
    heads.truncate(limit as usize);
    let next_cursor = match (more, heads.last()) {
        (true, Some(last)) => Some(
            ListCursor::new(memory_cursor::encode(
                scope.secret,
                &binding,
                &store::list_position(last),
                scope.now_s,
            ))
            .map_err(|error| error.code)?,
        ),
        _ => None,
    };
    Ok(MemorySnapshotList { heads, next_cursor })
}

pub fn outcome_response(req_id: u64, outcome: SyncOutcome, warnings: Vec<String>) -> Response {
    match outcome {
        SyncOutcome::Refused { code } => refuse(req_id, code),
        other => payload(
            req_id,
            ResultPayload::of::<results::SyncMemorySnapshot>(SyncReceipt {
                outcome: other,
                warnings,
            }),
        ),
    }
}

/// The engine stamp of a sync made by `caller` on `graph_name` of `tenant_scope`.
pub fn stamp_for(caller: Option<&str>, tenant_scope: &str, graph_name: &str) -> SyncStamp {
    let policy = format!("{tenant_scope}|{graph_name}|memory:write");
    SyncStamp {
        actor: caller.unwrap_or("anonymous").to_string(),
        policy_digest: Digest256::sha256(policy.as_bytes()),
        graph_incarnation: graph_name.to_string(),
        committed_at_ms: medulla_kernel::kernel::dispatch_support::authoritative_now_ms(),
    }
}

fn write_of<T: serde::Serialize>(node_id: String, row: &T) -> SnapshotRowWrite {
    SnapshotRowWrite {
        node_id,
        properties_msgpack: store::encode_row(row),
    }
}

/// The revision row and the head row of one accepted or resolved revision.
fn revision_writes(
    (request, owner): (&SyncRequest, &str),
    stamp: &SyncStamp,
    revision: u64,
    parent_revision: Option<u64>,
    content: String,
    content_digest: Digest256,
) -> (MemorySnapshotHead, Vec<SnapshotRowWrite>) {
    let head = MemorySnapshotHead {
        owner: owner.to_string(),
        doc_id: request.doc_id.clone(),
        revision,
        parent_revision,
        content_digest,
        content_len: u32::try_from(content.len()).unwrap_or(u32::MAX),
        graph_incarnation: stamp.graph_incarnation.clone(),
        provenance: SnapshotProvenance {
            actor: stamp.actor.clone(),
            policy_digest: stamp.policy_digest,
            request_id: request.request_id.clone(),
        },
        retain_until_ms: None,
        doc_kind: request.doc_kind,
    };
    let row = RevisionRow {
        label: store::REVISION_LABEL.to_string(),
        head: head.clone(),
        content,
        committed_at_ms: Some(stamp.committed_at_ms),
    };
    let revision_write = write_of(revision_node_id(&head.key(), revision), &row);
    let head_write = write_of(
        store::head_node_id(&head.key()),
        &RevisionRow {
            label: store::HEAD_LABEL.to_string(),
            ..row
        },
    );
    (head, vec![revision_write, head_write])
}

fn refused(code: MemorySyncRefusal) -> SyncOutcome {
    SyncOutcome::Refused { code }
}

fn plan_resolve(
    core: &GraphCore,
    (request, owner): (&SyncRequest, &str),
    stamp: &SyncStamp,
    candidate_revision: u64,
    resolution: Resolution,
    new_revision: u64,
    withheld: &BTreeSet<u64>,
) -> (SyncOutcome, Vec<SnapshotRowWrite>) {
    if withheld.contains(&candidate_revision) {
        return (refused(MemorySyncRefusal::NotAvailable), Vec::new());
    }
    let doc = &request.key(owner);
    let candidate_id = format!("{}{candidate_revision}", store::candidate_prefix(doc));
    let Some(mut candidate) =
        store::load_row::<CandidateRow>(core, &candidate_id).filter(|c| !c.resolved)
    else {
        return (refused(MemorySyncRefusal::NotAvailable), Vec::new());
    };
    let Some(head) = store::load_head(core, doc) else {
        return (refused(MemorySyncRefusal::NotAvailable), Vec::new());
    };
    candidate.resolved = true;
    candidate.resolved_at_ms = Some(stamp.committed_at_ms);
    let mut writes = vec![write_of(candidate_id, &candidate)];
    let (content, digest) = match resolution {
        Resolution::KeepHead => return (SyncOutcome::Resolved { head }, writes),
        Resolution::TakeCandidate => (candidate.content, candidate.content_digest),
        Resolution::Merged {
            content,
            content_digest,
        } => (content, content_digest),
    };
    let (head, rows) = revision_writes(
        (request, owner),
        stamp,
        new_revision,
        Some(head.revision),
        content,
        digest,
    );
    writes.extend(rows);
    (SyncOutcome::Resolved { head }, writes)
}

fn plan_acknowledge(
    core: &GraphCore,
    (request, owner): (&SyncRequest, &str),
    standing: SyncStanding,
    withheld: &BTreeSet<u64>,
) -> (SyncOutcome, Vec<SnapshotRowWrite>) {
    let SyncAction::Acknowledge {
        revision,
        content_digest,
        observation_generation,
    } = &request.action
    else {
        return (refused(MemorySyncRefusal::VersionMalformed), Vec::new());
    };
    let doc = &request.key(owner);
    let unresolved = store::candidates(core, doc)
        .iter()
        .any(|(number, c)| !c.resolved && !withheld.contains(number));
    let stale = store::load_row::<AckRow>(core, &store::ack_node_id(doc))
        .is_some_and(|held| held.observation_generation > *observation_generation);
    let standing = match (unresolved, stale, standing) {
        (true, _, _) => SyncStanding::Conflict,
        (false, _, SyncStanding::Unavailable) => SyncStanding::Unavailable,
        (false, true, _) => SyncStanding::Pending,
        (false, false, standing) => standing,
    };
    let row = AckRow {
        label: store::ACK_LABEL.to_string(),
        revision: *revision,
        content_digest: *content_digest,
        observation_generation: *observation_generation,
    };
    (
        SyncOutcome::Acknowledged { standing },
        vec![write_of(store::ack_node_id(doc), &row)],
    )
}

/// Decide `request` against the stored rows and return the outcome with the rows
/// it writes, bound to the pre-image it was decided against. A reply or refusal
/// plans no row. The rows of a stored document keep its owner, sharing and markings.
/// `head_content_held` is the router's pre-commit CAS answer for the head's
/// content: when it is false a standing reading is `Unavailable`
/// (MEDULLA-DURABLE-KERNEL-R085.4, R875.1). `withheld` names the candidates that
/// count as absent for the caller ([`withheld_candidates`]).
pub fn decide_sync(
    core: &GraphCore,
    (request, caller): (&SyncRequest, &str),
    stamp: &SyncStamp,
    head_content_held: bool,
    withheld: &BTreeSet<u64>,
) -> (SyncOutcome, SnapshotPlan) {
    let owner = request.owner.as_deref().unwrap_or(caller);
    let doc = request.key(caller);
    let head = store::load_head(core, &doc);
    let candidate_rows = store::candidates(core, &doc);
    let (outcome, writes) = match decide(head.as_ref(), request) {
        Decision::Reply(SyncOutcome::Observed {
            head_revision,
            head_digest,
            standing,
        }) => (
            SyncOutcome::Observed {
                head_revision,
                head_digest,
                standing: if head_content_held {
                    standing
                } else {
                    SyncStanding::Unavailable
                },
            },
            Vec::new(),
        ),
        Decision::Reply(outcome) => (outcome, Vec::new()),
        Decision::Accept {
            revision,
            parent_revision,
            content,
            content_digest,
        } => {
            let (head, writes) = revision_writes(
                (request, owner),
                stamp,
                revision,
                parent_revision,
                content,
                content_digest,
            );
            (SyncOutcome::Accepted { head }, writes)
        }
        Decision::RetainCandidate {
            content,
            content_digest,
            head_revision,
        } => match head.clone() {
            None => (refused(MemorySyncRefusal::NotAvailable), Vec::new()),
            Some(head) => {
                let candidate_revision =
                    candidate_rows.iter().map(|(n, _)| *n).max().unwrap_or(0) + 1;
                let row = CandidateRow {
                    label: store::CANDIDATE_LABEL.to_string(),
                    base_revision: head_revision,
                    content,
                    content_digest,
                    resolved: false,
                    resolved_at_ms: None,
                    author: Some(stamp.actor.clone()),
                };
                let id = format!("{}{candidate_revision}", store::candidate_prefix(&doc));
                (
                    SyncOutcome::ConflictRetained {
                        head,
                        candidate_revision,
                    },
                    vec![write_of(id, &row)],
                )
            }
        },
        Decision::Resolve {
            candidate_revision,
            resolution,
            new_revision,
        } => plan_resolve(
            core,
            (request, owner),
            stamp,
            candidate_revision,
            resolution,
            new_revision,
            withheld,
        ),
        Decision::Acknowledge { standing } => plan_acknowledge(
            core,
            (request, owner),
            if head_content_held {
                standing
            } else {
                SyncStanding::Unavailable
            },
            withheld,
        ),
    };
    let writes = store::with_stored_access(core, &doc, writes);
    (
        outcome,
        SnapshotPlan {
            base_revision: head.map(|head| head.revision),
            base_candidates: candidate_rows.len() as u64,
            writes,
        },
    )
}

/// The hex digest of the accepted head's content, the CAS key the router checks
/// before it decides a standing reading. `None` for an absent document.
pub fn head_content_digest(core: &GraphCore, doc: &DocKey) -> Option<String> {
    store::load_head(core, doc).map(|head| head.content_digest.to_hex())
}

/// The change a planned sync makes to existing content, as the admission gate
/// names it: the new content digest and the head revision it replaces. A submit
/// over a head is a rewrite and a resolution that writes a revision is a
/// consolidation; every other sync changes no existing content and needs no
/// receipt (MEDULLA-DURABLE-KERNEL-R863).
pub fn content_change(
    request: &SyncRequest,
    outcome: &SyncOutcome,
    plan: &SnapshotPlan,
) -> Option<(ContentChange, Digest256, u64)> {
    let head_revision = plan.base_revision?;
    match (&request.action, outcome) {
        (SyncAction::Submit { .. }, SyncOutcome::Accepted { head }) => {
            Some((ContentChange::Rewrite, head.content_digest, head_revision))
        }
        (SyncAction::Resolve { .. }, SyncOutcome::Resolved { head })
            if head.revision > head_revision =>
        {
            Some((
                ContentChange::Consolidate,
                head.content_digest,
                head_revision,
            ))
        }
        _ => None,
    }
}

/// The slot (revision or candidate) and bytes a planned sync will store in the graph and that
/// the blob holder must keep (MEDULLA-DURABLE-KERNEL-R085.7): the new head or
/// retained revision after `Accepted` or `Resolved`, the retained candidate
/// after `ConflictRetained`. `None` for an outcome that stores no content. It
/// reads the plan, so the content can reach the CAS before the graph commit.
pub fn planned_content(
    plan: &SnapshotPlan,
    doc: &DocKey,
    outcome: &SyncOutcome,
) -> Option<(SnapshotSlot, String)> {
    let written = |node_id: String| {
        plan.writes
            .iter()
            .find(|write| write.node_id == node_id)
            .map(|write| write.properties_msgpack.as_slice())
    };
    match outcome {
        SyncOutcome::Accepted { head } | SyncOutcome::Resolved { head } => {
            let bytes = written(revision_node_id(doc, head.revision))?;
            store::decode_row::<RevisionRow>(bytes)
                .map(|row| (SnapshotSlot::Revision(head.revision), row.content))
        }
        SyncOutcome::ConflictRetained {
            candidate_revision, ..
        } => {
            let bytes = written(format!(
                "{}{candidate_revision}",
                store::candidate_prefix(doc)
            ))?;
            store::decode_row::<CandidateRow>(bytes)
                .map(|row| (SnapshotSlot::Candidate(*candidate_revision), row.content))
        }
        _ => None,
    }
}

/// Whether storing what `plan` writes would hold more than the tenant's
/// `capacity_bytes` of memory snapshot content (MEDULLA-DURABLE-KERNEL-R085.7).
/// A new head replaces the head it supersedes; a retained candidate adds to it.
/// The router refuses `MEMSYNC_RETENTION_EXHAUSTED` before any effect.
pub fn exceeds_capacity(
    core: &GraphCore,
    doc: &DocKey,
    outcome: &SyncOutcome,
    plan: &SnapshotPlan,
    capacity_bytes: u64,
) -> bool {
    let Some((_, content)) = planned_content(plan, doc, outcome) else {
        return false;
    };
    let incoming = content.len() as u64;
    let replaced = match outcome {
        SyncOutcome::Accepted { .. } | SyncOutcome::Resolved { .. } => {
            store::load_head(core, doc).map_or(0, |head| u64::from(head.content_len))
        }
        _ => 0,
    };
    store::exceeds_capacity(
        store::held_bytes(core).saturating_sub(replaced),
        incoming,
        capacity_bytes,
    )
}

/// Which gate kind a content change maps to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ContentChange {
    Rewrite,
    Consolidate,
}

/// Commit a planned sync through the gateway. The router planned the rows and
/// ran the receipt gate before it named `SyncMemorySnapshotStore`. The plan
/// applies only over the pre-image it was decided against, so a head that moved
/// between plan and commit answers `BUSY` and the router plans again. So does a
/// document whose sharing changed, or that the caller may no longer read or save
/// (MEDULLA-DURABLE-KERNEL-R085.12).
pub async fn sync(ctx: &MutationCtx<'_>, plan: &MutationPlan, method: &Method) -> Response {
    let Method::SyncMemorySnapshotStore {
        request,
        plan: snapshot,
    } = method
    else {
        return Response::err(
            ctx.req_id,
            "INTERNAL: a memory sync reached the graph route without its plan".to_string(),
        );
    };
    let caller = ctx.read_authority.map_or("anonymous", name_space);
    let doc = request.key(caller);
    let snapshot = (**snapshot).clone();
    commit_gateway(ctx, plan, method, |core| {
        let permitted = match ctx.read_authority {
            Some(authority) => check_document_rights(core, authority, request),
            None => core
                .get_node_properties(&store::head_node_id(&doc))
                .map_or(Ok(()), |blob| require_decodable(&blob, request)),
        }
        .is_ok();
        if !permitted || !store::plan_is_current(core, &doc, &snapshot) {
            return Err("BUSY: the memory snapshot moved between plan and commit".to_string());
        }
        store::apply_plan(core, &snapshot);
        Ok(ResultPayload::Bool(true))
    })
    .await
}
