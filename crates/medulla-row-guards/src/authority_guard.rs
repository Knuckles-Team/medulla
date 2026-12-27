//! Generic writers may not forge a node that confers authority (MEDULLA-IDENTITY-R760.4).
//!
//! Four kinds of stored row are read as access: a `cat:StewardshipAssignment` node (the
//! stewardship row rule turns it into read access to the asset it names), a `TenantParent` node
//! (it lets one tenant read the shared rows of another), a `Schedule` node (its jobs run as the
//! agent it names) and the five row keys [`ACCESS_KEYS`] of any node. A write that creates, changes or
//! removes an assignment, or changes those keys on a stored row, is judged here against the
//! CURRENT stored rows, at the same chokepoint and in the same places as the sealed-row guard.
//! It is allowed only for the owner of the asset the assignment names, for the owner of the row
//! whose keys change (its stored `_owner_id`, else its stored `_owner`), and for a caller
//! that holds the governance admin capability or is `System`. A tenant link has no such owner:
//! only an administrator or `System` writes one. A promoted classification claim binds a query
//! policy to a column: beside those two only the review of the claim writes one. The records a
//! landing is decided from are written by the operation that keeps them, an approval and a review
//! by the ingest of their source. The owner of a row neither gives it away nor
//! removes its own name from it: a row without an owner counts as one of the engine, and a row
//! under another name as made by that person. The registration of a server is written by the
//! server registry alone, a new one included (MEDULLA-TYPED-PACKS-R072.103). Creating any other
//! new row is not a change to an existing one, so a new row may carry any keys.

use std::borrow::Cow;
use std::collections::BTreeSet;

use medulla_catalog_source_types::stewardship::{
    ASSIGNMENT_LABEL, DATA_ASSET_LABELS, PACK_TARGET_PREFIX,
};
use medulla_catalog_types::fleet_catalog::{
    registry_record_fields, REGISTRATION_ID_PREFIX, REGISTRATION_NODE_TYPE,
};
use medulla_graph_core::graph::{props_carry_label, NODE_LABEL_KEYS};
use medulla_graph_core::rls::ACCESS_KEYS;
use medulla_types_contract::transition_refused::MachineState;

use crate::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use crate::protocol::Method;
use crate::sealed_guard::{
    created_row, decode_row, node_writes, row_after, NodeWrite, StoredNodeRows,
};

/// The keys that name the owner of a row, in the order the owner is read here. The row rule
/// reads `_owner` first. Here `_owner_id` decides, because it was guarded in every release and
/// `_owner` was not: where an older row names two people, the guarded name may change who
/// reads it.
const OWNER_KEYS: [&str; 2] = ["_owner_id", "_owner"];

/// The labels of the rows the system acts from in the name of their owner: runs and what they
/// did, work items, schedules and triggers, grants and shares, approvals, sessions, memories and
/// messages. The records of `GOVERNANCE_RECORD_KINDS` and the native-only rows are not repeated
/// here: no generic write makes one, whoever sends it. The messages of a queue or a stream are
/// known by the start of their label. A label that a caller chooses for its own `ClaimNext` is not
/// known here.
const ACTED_FROM_LABELS: [&str; 39] = [
    "RunEvent",
    "RunTrace",
    "ToolCall",
    "ActionRun",
    "AdmissionRun",
    "WorkflowRun",
    "ScheduleRun",
    "WorkItem",
    SCHEDULE_LABEL,
    "Trigger",
    "AccessGrant",
    "Grant",
    "Share",
    "ApprovalRequest",
    "OwnerApproval",
    "Session",
    "ClientSession",
    "HarnessSession",
    "SessionNote",
    "Memory",
    "WorkingMemory",
    "EpisodicMemory",
    "ProceduralMemory",
    "SemanticMemory",
    "Episode",
    "MemorySnapshot",
    "MemoryRevision",
    "Message",
    "InboundMessage",
    "BrokerMessage",
    "AgentGoal",
    "AgentGoalIteration",
    "AttendedArmReceipt",
    "BrowserControlLease",
    "BrowserControlRegistration",
    "BrowserControlDocument",
    "HeldItem",
    "HeldOutputRefs",
    IMPACT_WATCH_LABEL,
];

/// The label of a standing impact watch. The engine runs it for its owner.
pub const IMPACT_WATCH_LABEL: &str = "ImpactWatch";

/// The label of a stored schedule, and the property that holds its record.
const SCHEDULE_LABEL: &str = "Schedule";
const SCHEDULE_BODY: &str = "schedule_body";

use medulla_graph_core::rls::{BROUGHT_IN_BY_KEY, ENGINE_RECORD_KEY};

/// The first key of `row` that decides who sees or owns a row: its owner, sharing, tenant of
/// the owner, markings and source access, and the notices the read rules themselves write. A
/// row whose content a worker supplies carries none of them (MEDULLA-IDENTITY-R763.2).
pub fn row_rule_key(row: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    use medulla_graph_core::rls;
    const SHARING: &[&str] = &ACCESS_KEYS;
    const OTHERS: &[&str] = &[
        "owner",
        "owner_tenant",
        "share_scope",
        BROUGHT_IN_BY_KEY,
        ENGINE_RECORD_KEY,
        rls::AUTHOR_KIND_KEY,
        rls::AUTHOR_AGENT_KEY,
        rls::AUTHOR_RUN_KEY,
        rls::AUTHOR_STATED_KEY,
        rls::KEPT_FOR_KEY,
        rls::RLS_SCHEMA_KEY,
        rls::MARKINGS_KEY,
        rls::SOURCE_ACCESS_MARKINGS_KEY,
        rls::SOURCE_ACCESS_PUBLIC_KEY,
        rls::SOURCE_ACCESS_READ_ROLES_KEY,
        rls::SOURCE_CLASSIFICATION_KEY,
        rls::SOURCE_ACL_SYNCED_KEY,
        rls::REDACTED_KEY,
        rls::MISSING_MARKINGS_KEY,
        rls::MARKINGS_UNREADABLE_KEY,
    ];
    row.keys()
        .map(String::as_str)
        .find(|key| SHARING.contains(key) || OTHERS.contains(key))
}

/// The label of a link between two tenants, which widens what the first one reads.
pub const TENANT_PARENT_LABEL: &str = "TenantParent";

/// `method` as the rules here judge it: a create that leaves a stored row alone is the write of
/// its row when the graph holds none, and no write otherwise.
pub(crate) fn as_written<'a>(
    method: &'a Method,
    rows: &dyn StoredNodeRows,
) -> Result<Option<Cow<'a, Method>>, String> {
    let Method::CreateNodeIfAbsent {
        node_id,
        properties_msgpack,
    } = method
    else {
        return Ok(Some(Cow::Borrowed(method)));
    };
    Ok(rows.stored(node_id)?.is_none().then(|| {
        Cow::Owned(Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: properties_msgpack.clone(),
        })
    }))
}

/// Who is writing, as the commit chokepoint knows it.
#[derive(Clone, Copy)]
pub struct WriteCaller<'a> {
    /// The verified agent id.
    pub agent_id: &'a str,
    /// The persistence id of the principal the caller acts for.
    pub principal: Option<&'a str>,
    /// The caller is `System` or holds the governance admin capability.
    pub privileged: bool,
    /// Whether the caller stewards the node and the changed access keys are only the fields
    /// an approval sets (MEDULLA-IDENTITY-R760.2). Consulted only when the owner rule refuses.
    pub steward_may_change: &'a dyn Fn(&str, &[&str]) -> bool,
    /// Whether a record of principal metadata, as the write leaves it, is one of the caller: it
    /// names the caller, or the admission of typed records still stamps it.
    pub own_metadata: &'a dyn Fn(&Row) -> bool,
}

/// The labels of principal metadata (MEDULLA-IDENTITY-R023.7).
const METADATA_LABELS: [&str; 3] = ["Preference", "ClientMetadata", "InteractionNetwork"];

/// The keys that say whose record of principal metadata a row is and who made it.
const METADATA_KEYS: [&str; 8] = [
    "owner",
    "owner_tenant",
    "actor",
    "subject",
    "revision",
    "parent_revision",
    "schema_digest",
    "schema_version",
];

/// Whether a write makes a row a record of principal metadata, ends that, or changes whose record
/// it is. A person reads a record that names it as its own (MEDULLA-IDENTITY-R023.18).
fn changes_metadata(current: Option<&Row>, after: &Row) -> bool {
    let labels = |row: Option<&Row>| {
        METADATA_LABELS.map(|label| row.is_some_and(|row| props_carry_label(row, label)))
    };
    let (before, now) = (labels(current), labels(Some(after)));
    if before == now && !now.contains(&true) {
        return false;
    }
    before != now
        || METADATA_KEYS
            .iter()
            .any(|key| current.and_then(|row| row.get(*key)) != after.get(*key))
}

/// Whether `after` makes a row a record of a person or changes whose record it is, compared with
/// the stored row `current` (MEDULLA-IDENTITY-R023.18).
pub fn changes_person_record(current: Option<&[u8]>, after: &[u8]) -> bool {
    decode_row(after)
        .is_some_and(|after| changes_metadata(current.and_then(decode_row).as_ref(), &after))
}

/// Refuse a generic node write that forges an authority-conferring row.
pub fn refuse_authority_forgery(
    method: &Method,
    rows: &dyn StoredNodeRows,
    caller: WriteCaller<'_>,
) -> Result<(), String> {
    if caller.privileged {
        return Ok(());
    }
    if let Method::Batch { operations } = method {
        return operations.iter().try_for_each(|operation| {
            refuse_authority_forgery(&Method::from(operation), rows, caller)
        });
    }
    let Some(method) = as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        let stored = rows.stored(write.node_id())?;
        let current = stored.as_deref().and_then(decode_row);
        let after = match stored.as_deref() {
            Some(stored) => row_after(stored, current.clone(), &write),
            None => created_row(&write),
        };
        let denied = |why: &str| {
            Err(format!(
                "ACCESS_DENIED: node '{}' confers authority: {why}",
                write.node_id()
            ))
        };
        // Judged first, so no other kind the row also claims to be takes it past this rule.
        judge_registration(&write, current.as_ref(), after.as_ref(), caller.agent_id)?;
        if after.as_ref().is_some_and(|row| {
            changes_metadata(current.as_ref(), row) && !(caller.own_metadata)(row)
        }) {
            return denied(
                "a record of a person is written only as a node write with a typed body",
            );
        }
        if [&current, &after]
            .into_iter()
            .flatten()
            .any(|row| props_carry_label(row, TENANT_PARENT_LABEL))
        {
            return denied("only an administrator writes a link between tenants");
        }
        // The members of a source group read what a source closed to the group.
        if write
            .node_id()
            .starts_with(medulla_graph_core::rls::SOURCE_GROUP_NODE_PREFIX)
            && marked_row_work() != Some(MarkedRowWork::SourceSync)
        {
            return denied("only the ingest of a source writes a source group");
        }
        if names_another_bringer(current.as_ref(), after.as_ref(), caller.agent_id) {
            return denied("only the ingest of a source names who brought a record in");
        }
        if current != after
            && [&current, &after]
                .into_iter()
                .flatten()
                .any(is_promoted_claim)
            && marked_row_work() != Some(MarkedRowWork::ClaimStamp)
        {
            return denied("only the review of a classification claim writes a promoted one");
        }
        if current != after
            && is_a_stored_query(write.node_id())
            && marked_row_work() != Some(MarkedRowWork::StoredQuery)
        {
            return denied("only the engine writes a stored query, its head and its kept results");
        }
        if let Some(why) = landing_refusal(write.node_id(), current.as_ref(), after.as_ref()) {
            return denied(why);
        }
        if changes_a_review(current.as_ref(), after.as_ref()) {
            return denied("what a review decides on is written by the review alone");
        }
        if changes_what_was_given(current.as_ref(), after.as_ref()) {
            return denied("only the ingest that brings it in or computes it writes it");
        }
        if claims_an_approval(current.as_ref(), after.as_ref()) {
            return denied("only the review of a description approves one");
        }
        if lifts_a_legal_hold(current.as_ref(), after.as_ref()) {
            return denied("it is under a legal hold, which only an administrator lifts");
        }
        if let Some(why) = settings_refusal(
            write.node_id(),
            current.as_ref(),
            after.as_ref(),
            caller.principal,
        ) {
            return denied(why);
        }
        if changes_the_engine_mark(current.as_ref(), after.as_ref()) {
            return denied("only the operation that keeps a record marks it as the engine's");
        }
        let assets = assignment_assets([current.as_ref(), after.as_ref()]);
        if !assets.is_empty() {
            for asset in assets {
                // A pack belongs to its tenant. Whoever makes a row under its name governs that
                // row, not the pack.
                if asset.starts_with(PACK_TARGET_PREFIX) {
                    return denied("only an administrator names the stewards of a connector pack");
                }
                if !owns(rows, &asset, caller.agent_id)? {
                    return denied("only the owner of the named asset may write it");
                }
            }
            continue;
        }
        if stored.is_none() {
            continue;
        }
        if owner_of(current.as_ref()).is_some()
            && !owned_by(current.as_ref(), caller.agent_id)
            && adds_an_acted_from_label(current.as_ref(), after.as_ref())
        {
            return denied("only its owner makes it a row the system acts from");
        }
        if current != after
            && !owned_by(current.as_ref(), caller.agent_id)
            && current
                .as_ref()
                .is_some_and(|row| props_carry_label(row, IMPACT_WATCH_LABEL))
        {
            return denied("only its owner changes a watch, which the system runs for its owner");
        }
        let changed: Vec<&str> = ACCESS_KEYS
            .iter()
            .copied()
            .filter(|key| {
                current.as_ref().and_then(|row| row.get(*key))
                    != after.as_ref().and_then(|row| row.get(*key))
            })
            .collect();
        if !changed.is_empty()
            && !owned_by(current.as_ref(), caller.agent_id)
            && !(caller.steward_may_change)(write.node_id(), &changed)
        {
            return denied("only its owner may change its access keys");
        }
        if changes_the_owner(&changed, current.as_ref(), after.as_ref(), caller.agent_id) {
            return denied("only an administrator changes its owner");
        }
    }
    Ok(())
}

/// The records that hold a decision or what it was taken from: the label, the key every one of
/// them holds, and the keys that say what is decided. A term that came from a source holds no
/// `record` and has no review here, and a revision without `held_out` is evidence of nothing.
const REVIEWED_RECORDS: [(&str, &str, &[&str]); 12] = [
    (
        "CatalogChangeRequest",
        "request_id",
        &[
            "target",
            "state",
            "proposed_digest",
            "opened_by",
            "reviewers",
            "scopes",
            "verdicts",
            "digest_before",
        ],
    ),
    (
        "CatalogGlossaryTerm",
        "record",
        &[
            "status",
            "content_digest",
            "revisions",
            "status_move",
            "status_actor",
            "status_change_request",
            "scheme",
            "pref_label",
            "alt_labels",
            "definition",
            "broader",
            "related",
            "replaced_by",
        ],
    ),
    (
        "GlossaryStatusMove",
        "subject",
        &[
            "subject_kind",
            "from",
            "to",
            "actor",
            "change_request",
            "supersedes",
        ],
    ),
    (
        "DescriptionProposal",
        "target",
        &[
            "text",
            "text_digest",
            "state",
            "proposed_by",
            "reviewed_by",
            "change_request",
        ],
    ),
    ("Certification", "asset", &["level", "by", "expires_at"]),
    ("TrustFlag", "asset", &["principal", "flag", "reason"]),
    ("CriticalElement", "element", &["marked_by", "gaps"]),
    (
        "QualityRule",
        "rule",
        &["state", "rule_id", "consecutive_failures"],
    ),
    (
        "PolicySourceBinding",
        "policy_iri",
        &[
            "source_ref",
            "source_revision",
            "source_digest",
            "component_version",
            "approver",
        ],
    ),
    (
        "ProgramRevision",
        "held_out",
        &["program_ref", "revision_ref", "content_digest", "policy"],
    ),
    // Names a credential and where it is used, so a reader acts on it.
    (
        "SourceConnection",
        "connection_id",
        &["provider", "settings", "credential_ref", "state"],
    ),
    (
        "SourceMapping",
        "connection_id",
        &["mapping", "digest", "state"],
    ),
];

/// Whether a write makes a row a record of a review or changes what one says, outside the
/// operation that judged who may (MEDULLA-TYPED-PACKS-R802.10, R802.12, R801.9). A record that is
/// removed decides nothing, and neither does a new quality rule that is only proposed.
fn changes_a_review(current: Option<&Row>, after: Option<&Row>) -> bool {
    let Some(now) = after else {
        return false;
    };
    let proposed = |row: &Row| {
        is_any(row, &["QualityRule"])
            && row.get("state").and_then(|state| state.get("state"))
                == Some(&serde_json::Value::from("proposed"))
    };
    if proposed(now) && current.is_none_or(proposed) {
        return false;
    }
    changes_a_record(&REVIEWED_RECORDS, current, now)
        && marked_row_work() != Some(MarkedRowWork::ReviewRecord)
}

/// Whether a write makes a row one of `records` or changes a key that says what one decides.
fn changes_a_record(records: &[(&str, &str, &[&str])], current: Option<&Row>, now: &Row) -> bool {
    let differs = |key: &str| current.and_then(|row| row.get(key)) != now.get(key);
    records.iter().any(|(label, marker, keys)| {
        let is_one = |row: &Row| row.contains_key(*marker) && is_any(row, &[*label]);
        (is_one(now) || current.is_some_and(is_one))
            && ([*marker, "tenant_id", "type"]
                .iter()
                .any(|key| differs(key))
                || keys.iter().any(|key| differs(key)))
    })
}

/// The records of a decision that no operation takes: a source tells of them, or the ingest
/// computes them. The label, the key every one of them holds, and the keys that say what is
/// decided.
const GIVEN_RECORDS: [(&str, &str, &[&str]); 5] = [
    (
        "OntologyProposal",
        "proposal_id",
        &[
            "state",
            "failing_check",
            "coverage",
            "redundancy",
            "proposal",
            "observed_terms",
        ],
    ),
    (
        "PolicyCandidate",
        "candidate_set_digest",
        &[
            "repo",
            "path",
            "status",
            "clause_digest",
            "commit",
            "blob_digest",
            "start_line",
            "end_line",
            "grammar_revision",
            "rule_id",
            "scope",
            "severity",
        ],
    ),
    (
        "ApprovalRequest",
        "requestStatus",
        &[
            "requestActionKind",
            "requestSubject",
            "requestAmountMinor",
            "requestPrincipal",
            "requestRequiredRole",
        ],
    ),
    (
        "GateDecision",
        "gateOutcome",
        &[
            "decisionRequest",
            "gateApprover",
            "gateSignedAt",
            "gateReason",
        ],
    ),
    (
        "ActionRecord",
        "idempotencyKey",
        &[
            "actionKind",
            "actor",
            "content_digest",
            "actionOutcome",
            "noInputs",
        ],
    ),
];

/// Whether a write outside the ingest makes a row one of [`GIVEN_RECORDS`] or changes what one
/// says (MEDULLA-IDENTITY-R760.32). A request that waits for its decision is anybody's to make.
fn changes_what_was_given(current: Option<&Row>, after: Option<&Row>) -> bool {
    use medulla_core_vocabulary::approval_machine::ApprovalStatus;
    let Some(now) = after else {
        return false;
    };
    let waits = |row: &Row| {
        is_any(row, &["ApprovalRequest"])
            && row.get("requestStatus").and_then(serde_json::Value::as_str)
                == Some(ApprovalStatus::Pending.stored())
    };
    if waits(now) && current.is_none_or(waits) {
        return false;
    }
    changes_a_record(&GIVEN_RECORDS, current, now)
        && !matches!(
            marked_row_work(),
            Some(MarkedRowWork::SourceSync | MarkedRowWork::ReviewRecord)
        )
}

/// Whether a write outside a review gives a row an approved description, which a synchronisation
/// keeps (MEDULLA-TYPED-PACKS-R801.7).
fn claims_an_approval(current: Option<&Row>, after: Option<&Row>) -> bool {
    let approved = |row: Option<&Row>| {
        row.and_then(|row| row.get(crate::ingest_rows::APPROVED_DESCRIPTION))
            .cloned()
    };
    approved(after).is_some_and(|now| approved(current) != Some(now))
        && !matches!(
            marked_row_work(),
            Some(MarkedRowWork::ReviewRecord | MarkedRowWork::SourceSync)
        )
}

/// Whether a write ends the legal hold of a row or removes a row that is under one
/// (MEDULLA-IDENTITY-R760.32). The source that placed a hold may end it.
fn lifts_a_legal_hold(current: Option<&Row>, after: Option<&Row>) -> bool {
    let set = |value: Option<&serde_json::Value>| {
        value.and_then(serde_json::Value::as_bool) == Some(true)
    };
    // The retention of memories reads the first place, the one of documents the second.
    let places = |row: Option<&Row>| {
        [
            set(row.and_then(|row| row.get("legal_hold"))),
            set(row
                .and_then(|row| row.get("metadata"))
                .and_then(|metadata| metadata.get("legal_hold"))),
        ]
    };
    places(current)
        .into_iter()
        .zip(places(after))
        .any(|(before, now)| before && !now)
        && marked_row_work() != Some(MarkedRowWork::SourceSync)
}

/// The ids of the batch `operations` of a merge that would change the record of a decision or lift
/// a legal hold, over the rows `stored` answers. An administrator merges them
/// (MEDULLA-IDENTITY-R760.32).
pub fn decisions_changed(
    operations: &[serde_json::Value],
    stored: impl Fn(&str) -> Option<Vec<u8>>,
) -> Vec<&str> {
    let changes = |id: &str, after: Option<&Row>| {
        let current = stored(id).as_deref().and_then(decode_row);
        let current = current.as_ref();
        changes_a_review(current, after)
            || changes_what_was_given(current, after)
            || lifts_a_legal_hold(current, after)
            || landing_refusal(id, current, after).is_some()
            || (current != after && is_a_stored_query(id))
    };
    operations
        .iter()
        .filter_map(|operation| {
            let id = operation.get("id")?.as_str()?;
            let after = match operation.get("op")?.as_str()? {
                "add_node" => Some(operation.get("properties")?.as_object()?),
                "remove_node" => None,
                _ => return None,
            };
            changes(id, after).then_some(id)
        })
        .collect()
}

/// Whether `row` is a promoted classification claim, which says that a query policy holds for a
/// column (MEDULLA-FEDERATED-QUERY-R706.7). A proposed claim says nothing yet.
fn is_promoted_claim(row: &Row) -> bool {
    use medulla_identity_types::classification::{ClaimState, CLASSIFICATION_CLAIM_LABEL};
    use medulla_mutation_types::governance_record::label_names;
    row.get("state").and_then(serde_json::Value::as_str) == Some(ClaimState::Promoted.as_str())
        && labels_of(row).any(|label| label_names(label, CLASSIFICATION_CLAIM_LABEL))
}

/// The ids of the landing policy of a branch, of the verdict of a gate and of the mode of a
/// project. All are read by id.
const LANDING_PREFIXES: [&str; 3] = ["landing_policy:", "gate_verdict:", "projectmode:"];

/// Whether `node_id` is the id of a stored query, of the head of its name or of a kept result.
/// All three are read by id, and a call answers from them for others (MEDULLA-IDENTITY-R760.47).
fn is_a_stored_query(node_id: &str) -> bool {
    starts_with_any(
        node_id,
        &[
            "stored_query:",
            "stored_query_head:",
            "stored_query_result:",
        ],
    )
}

/// Whether `node_id` starts with one of `prefixes`, in the form of an IRI too.
pub(crate) fn starts_with_any(node_id: &str, prefixes: &[&str]) -> bool {
    let bare = node_id.trim().trim_start_matches('<').trim_start();
    prefixes.iter().any(|prefix| {
        bare.get(..prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
    })
}

/// Whether `row` names one of `labels` under any key a reader could take its label from.
pub(crate) fn is_any(row: &Row, labels: &[&str]) -> bool {
    use medulla_mutation_types::governance_record::label_names;
    labels_of(row).any(|label| labels.iter().any(|name| label_names(label, name)))
}

/// Why this write may not change a layer of settings or a detector of sensitive data
/// (MEDULLA-IDENTITY-R760.25): the layer of a company or a team steers others, and a detector says
/// what is protected, so an administrator writes them. A person writes the own layer: the one that
/// names `principal` in its scope and in its id.
fn settings_refusal(
    node_id: &str,
    current: Option<&Row>,
    after: Option<&Row>,
    principal: Option<&str>,
) -> Option<&'static str> {
    if current == after {
        return None;
    }
    let rows = || [current, after].into_iter().flatten();
    if rows().any(|row| is_any(row, &["SensitiveDetector"])) {
        return Some("only an administrator writes a detector of sensitive data");
    }
    if !starts_with_any(node_id, &["config-layer:"])
        && !rows().any(|row| is_any(row, &["ConfigLayer"]))
    {
        return None;
    }
    let own = principal.is_some_and(|principal| {
        let text = |row: &Row, key: &str| {
            row.get(key).and_then(serde_json::Value::as_str) == Some(principal)
        };
        node_id.ends_with(&format!(":user:{principal}"))
            && rows().all(|row| {
                row.get("layer").and_then(serde_json::Value::as_str) == Some("user")
                    && text(row, "scope")
            })
    });
    (!own).then_some("only an administrator writes a layer of settings that is not the caller's")
}

/// Why this write may not change a record a landing is decided from (MEDULLA-IDENTITY-R760.24):
/// without its policy a branch takes every change, a verdict, a delivery, an approval of the owner
/// and a review arm a merge, and an evolving project takes proposals nobody asked for. The
/// operations of the development lifecycle keep the first ones under their own right; an approval
/// and a review come from the source they were given in.
fn landing_refusal(
    node_id: &str,
    current: Option<&Row>,
    after: Option<&Row>,
) -> Option<&'static str> {
    if current == after {
        return None;
    }
    let any = |holds: &dyn Fn(&Row) -> bool| [current, after].into_iter().flatten().any(holds);
    // A delivery and a review of another trade are ordinary rows.
    let kept = starts_with_any(node_id, &LANDING_PREFIXES)
        || any(&|row| {
            is_any(row, &["LandingPolicy", "GateVerdict", "ProjectMode"])
                || (is_any(row, &["Delivery"]) && row.contains_key("delivery_record"))
                // What a source says of a release or a rollout holds no seal of the engine.
                || (is_any(row, &["Release"]) && row.contains_key("release_seal"))
                || (is_any(row, &["DeployRecord"]) && row.contains_key("deploy_seal"))
                || (is_any(row, &["Proposal"]) && row.contains_key("evidence"))
                // The lease of an assignment and what it did outside say whether it runs again.
                || (is_any(row, &["AssignmentLease", "AssignmentEffect"])
                    && row.contains_key("assignment_id"))
        });
    if kept && marked_row_work() != Some(MarkedRowWork::LandingRecord) {
        return Some("only its operation of the development lifecycle writes it");
    }
    // A changeset of a proposal can end it as superseded, and a connector is the one whose events
    // a delivery takes.
    let given = any(&|row| {
        is_any(row, &["Connector"])
            || (is_any(row, &["OwnerApproval", "Review", "Changeset"])
                && row.contains_key("proposal_id"))
    });
    (given && marked_row_work() != Some(MarkedRowWork::SourceSync))
        .then_some("only the ingest of its source writes what a source says of a change")
}

/// Whether a row under `node_id` can be the registration of a server
/// (MEDULLA-TYPED-PACKS-R072.103). The list of servers reads the id the row is stored under,
/// exactly. This is wider: the id also in another case, with spaces around it or as an IRI. A
/// server row under any other id is a host some source reported, and no registration.
fn names_a_registration(node_id: &str) -> bool {
    let bare = node_id.trim().trim_start_matches('<').trim_start();
    bare.get(..REGISTRATION_ID_PREFIX.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(REGISTRATION_ID_PREFIX))
}

/// Whether `row` says that it is a server, under any label key. The list reads `node_type` alone.
fn is_a_server(row: Option<&Row>) -> bool {
    use medulla_mutation_types::governance_record::label_names;
    row.is_some_and(|row| labels_of(row).any(|label| label_names(label, REGISTRATION_NODE_TYPE)))
}

/// Refuse a write that makes, changes or removes the registration of a server and is not the
/// registry's own. For a write whose new rows no other rule here judges.
pub fn refuse_server_registration(
    method: &Method,
    rows: &dyn StoredNodeRows,
    agent_id: &str,
) -> Result<(), String> {
    for write in node_writes(method)? {
        if !names_a_registration(write.node_id()) {
            continue;
        }
        let stored = rows.stored(write.node_id())?;
        let current = stored.as_deref().and_then(decode_row);
        let after = match stored.as_deref() {
            Some(stored) => row_after(stored, current.clone(), &write),
            None => created_row(&write),
        };
        judge_registration(&write, current.as_ref(), after.as_ref(), agent_id)?;
    }
    Ok(())
}

/// The rule of [`refuse_server_registration`] for one write. The list of servers leads its readers
/// to the address a registration names.
fn judge_registration(
    write: &NodeWrite<'_>,
    current: Option<&Row>,
    after: Option<&Row>,
    agent_id: &str,
) -> Result<(), String> {
    let id = write.node_id();
    if !names_a_registration(id)
        || current == after
        || !(is_a_server(current) || is_a_server(after))
        || may_write_registration(write, current, after, agent_id)
    {
        return Ok(());
    }
    Err(format!(
        "ACCESS_DENIED: node '{id}' is the registration of a server: only RegisterServer writes \
         it, and only its owner removes it"
    ))
}

/// Whether this write of a server registration is one the registry makes, or its removal by its
/// owner. The registry makes a first registration, replaces one of its caller, and of somebody
/// else's changes only the fields of a renewal: what that person may change, it has judged itself.
fn may_write_registration(
    write: &NodeWrite<'_>,
    current: Option<&Row>,
    after: Option<&Row>,
    agent_id: &str,
) -> bool {
    let owned = owned_by(current, agent_id);
    if marked_row_work() != Some(MarkedRowWork::RegistryRecord) {
        return owned && matches!(write, NodeWrite::Remove(_));
    }
    let (Some(before), Some(after)) = (current, after) else {
        return current.is_none() || owned;
    };
    let own = registry_record_fields(write.node_id(), REGISTRATION_NODE_TYPE).unwrap_or_default();
    owned
        || before
            .keys()
            .chain(after.keys())
            .all(|key| before.get(key) == after.get(key) || own.contains(&key.as_str()))
}

/// Every label of `row`, under each key the engine reads one from.
fn labels_of(row: &Row) -> impl Iterator<Item = &str> {
    NODE_LABEL_KEYS
        .into_iter()
        .chain(["labels"])
        .filter_map(|key| row.get(key))
        .flat_map(|value| match value {
            serde_json::Value::Array(labels) => labels.as_slice(),
            one => std::slice::from_ref(one),
        })
        .filter_map(|label| label.as_str())
}

/// Whether a write gives a stored row one of [`ACTED_FROM_LABELS`], or the label of a queue or a
/// stream, that it did not have. By this
/// nobody turns the row of somebody else into a run or a message of that person.
fn adds_an_acted_from_label(current: Option<&Row>, after: Option<&Row>) -> bool {
    use medulla_graph_core::broker_keys::{QUEUE_MSG_LABEL_PREFIX, STREAM_MSG_LABEL_PREFIX};
    use medulla_mutation_types::governance_record::label_names;
    let Some(after) = after else {
        return false;
    };
    let message = labels_of(after)
        .filter(|label| {
            label.starts_with(QUEUE_MSG_LABEL_PREFIX) || label.starts_with(STREAM_MSG_LABEL_PREFIX)
        })
        .any(|label| !current.is_some_and(|row| labels_of(row).any(|stored| stored == label)));
    if message {
        return true;
    }
    let has = |row: &Row, label: &str| labels_of(row).any(|value| label_names(value, label));
    ACTED_FROM_LABELS
        .iter()
        .any(|label| has(after, label) && !current.is_some_and(|row| has(row, label)))
}

/// Whether `row` is a governed data asset: it has a label, and every label it has is one of
/// [`DATA_ASSET_LABELS`]. One such label beside another does not make a run or a schedule one.
pub fn is_data_asset(row: &Row) -> bool {
    let mut labels = NODE_LABEL_KEYS
        .iter()
        .filter_map(|key| row.get(*key))
        .chain(
            row.get("labels")
                .and_then(|v| v.as_array())
                .into_iter()
                .flatten(),
        )
        .peekable();
    labels.peek().is_some()
        && labels.all(|label| {
            label
                .as_str()
                .is_some_and(|label| DATA_ASSET_LABELS.contains(&label))
        })
}

/// Whether a write that `changed` these access keys of a row its owner `agent_id` holds leaves
/// the row with another owner or with none. A removal of the whole row changes no owner, and one
/// of the two owner keys may go as long as the other one still names the owner.
/// The recorded assignment of the owner role names a new owner on a data asset only.
fn changes_the_owner(
    changed: &[&str],
    current: Option<&Row>,
    after: Option<&Row>,
    agent_id: &str,
) -> bool {
    let Some(after) = after else {
        return false;
    };
    let written: Vec<&str> = OWNER_KEYS
        .into_iter()
        .filter(|key| changed.contains(key))
        .collect();
    if written.is_empty() {
        return false;
    }
    let names_another = |key: &&str| {
        after.get(*key).is_some_and(|value| {
            !value.is_null()
                && !value
                    .as_str()
                    .is_some_and(|name| names_agent(name, agent_id))
        })
    };
    let assigned = marked_row_work() == Some(MarkedRowWork::OwnerAssignment)
        && written == ["_owner_id"]
        && current.is_some_and(is_data_asset)
        && owner_of(Some(after)).is_some_and(|name| !name.trim().is_empty());
    !assigned && (!owned_by(Some(after), agent_id) || written.iter().any(names_another))
}

/// Refuse a create that names an owner or a tenant other than its writer's
/// (MEDULLA-IDENTITY-R760.6). The engine stamps both on create, so a value the caller supplied
/// that differs from the verified writer's would plant a node under someone else's ownership
/// or in another tenant. The writer's owner is the verified agent id; the tenant compares by
/// canonical identity, so the raw tenant id and its opaque scope are one tenant. A privileged
/// caller (`System` or holding the admin capability) is not judged.
pub fn refuse_forged_stamps(
    method: &Method,
    rows: &dyn StoredNodeRows,
    agent_id: &str,
    tenant_scope: &str,
    privileged: bool,
) -> Result<(), String> {
    if privileged {
        return Ok(());
    }
    let Some(method) = as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        if rows.stored(write.node_id())?.is_some() {
            continue;
        }
        let Some(row) = created_row(&write) else {
            continue;
        };
        let forged = |what: &str| {
            Err(format!(
                "ACCESS_DENIED: node '{}' names {what} other than its writer's",
                write.node_id()
            ))
        };
        let foreign = |key: &&str| {
            row.get(*key).is_some_and(|value| {
                !value.is_null()
                    && !value
                        .as_str()
                        .is_some_and(|owner| names_agent(owner, agent_id))
            })
        };
        if OWNER_KEYS.iter().any(foreign) {
            return forged("an owner");
        }
        if row
            .get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
            .and_then(|value| value.as_str())
            .is_some_and(|tenant| {
                !medulla_types::tenant_identity::same_tenant(tenant, tenant_scope)
            })
        {
            return forged("a tenant");
        }
    }
    Ok(())
}

/// Refuse a write of a stored schedule by anyone but its owner, and a schedule that names another
/// agent or tenant than its writer's (MEDULLA-IDENTITY-R760.4). The jobs of a schedule run as the
/// agent its record names, so its content is authority like the access keys of a row. A record
/// that names no agent runs nothing; it is the record of an agent that acts for `principal`, the
/// persistence id of the writer's principal. A privileged caller is not judged.
pub fn refuse_forged_schedule(
    method: &Method,
    rows: &dyn StoredNodeRows,
    agent_id: &str,
    principal: Option<&str>,
    tenant_scope: &str,
) -> Result<(), String> {
    let Some(method) = as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        let stored = rows.stored(write.node_id())?;
        let current = stored.as_deref().and_then(decode_row);
        let after = match stored.as_deref() {
            Some(stored) => row_after(stored, current.clone(), &write),
            None => created_row(&write),
        };
        if current == after || ![&current, &after].into_iter().flatten().any(is_schedule) {
            continue;
        }
        let denied = |why: &str| {
            Err(format!(
                "ACCESS_DENIED: node '{}' runs jobs: {why}",
                write.node_id()
            ))
        };
        if stored.is_some() && !owned_by(current.as_ref(), agent_id) {
            return denied("only its owner may change it");
        }
        let names_another = |authority: ScheduleAuthority| {
            let own = if authority.originator.is_empty() {
                Some(authority.owner.as_str()) == principal
            } else {
                authority.originator == agent_id && names_agent(&authority.owner, agent_id)
            };
            !own || !medulla_types::tenant_identity::same_tenant(&authority.tenant, tenant_scope)
        };
        if after
            .as_ref()
            .and_then(schedule_authority)
            .is_some_and(names_another)
        {
            return denied("it names another agent or tenant than its writer's");
        }
    }
    Ok(())
}

/// Who a stored schedule runs its jobs for.
#[derive(serde::Deserialize)]
struct ScheduleAuthority {
    tenant: String,
    #[serde(default)]
    owner: String,
    #[serde(default)]
    originator: String,
}

fn is_schedule(row: &Row) -> bool {
    row.contains_key(SCHEDULE_BODY)
        && row.get("type").and_then(|v| v.as_str()) == Some(SCHEDULE_LABEL)
}

/// The authority of a schedule row; `None` for any other row and for a record that does not
/// decode, which the tick does not run.
fn schedule_authority(row: &Row) -> Option<ScheduleAuthority> {
    is_schedule(row)
        .then(|| serde_json::from_str(row.get(SCHEDULE_BODY)?.as_str()?).ok())
        .flatten()
}

/// The properties of a node row.
pub type Row = serde_json::Map<String, serde_json::Value>;

/// Whether a write changes who brought a record in. The ingest alone names it, itself and only
/// on a record that names nobody yet. A removal of the row changes nothing here.
fn names_another_bringer(current: Option<&Row>, after: Option<&Row>, agent_id: &str) -> bool {
    let Some(after) = after else {
        return false;
    };
    let named = current.and_then(|row| row.get(BROUGHT_IN_BY_KEY));
    let written = after.get(BROUGHT_IN_BY_KEY);
    let ingest = marked_row_work() == Some(MarkedRowWork::SourceSync)
        && named.is_none()
        && written.and_then(|by| by.as_str()) == Some(agent_id);
    named != written && !ingest
}

/// Whether a write gives a row the mark of a record of the engine, changes it or takes it away
/// (MEDULLA-IDENTITY-R760.18). A removal of the whole row changes nothing here.
fn changes_the_engine_mark(current: Option<&Row>, after: Option<&Row>) -> bool {
    after.is_some_and(|after| {
        current.and_then(|row| row.get(ENGINE_RECORD_KEY)) != after.get(ENGINE_RECORD_KEY)
    }) && marked_row_work() != Some(MarkedRowWork::ParticipantRecord)
}

/// How the ids of the records start that the engine keeps for conversations, beside the threads.
const CONVERSATION_ID_PREFIXES: [&str; 5] = [
    "urn:medulla:participant:",
    "memory_scope:",
    "observation_config:",
    "derive_payload:",
    "derive_checkpoint:",
];

/// The id prefix of the thread of a conversation, which the ingest of its transcript writes.
pub const THREAD_ID_PREFIX: &str = "transcript-thread:";

/// Whether `node_id` is the id of a conversation or of a record the engine keeps for one, and the
/// current work is not the one that writes it (MEDULLA-IDENTITY-R760.18).
pub fn is_conversation_of_others(node_id: &str) -> bool {
    let work = marked_row_work();
    if node_id.starts_with(THREAD_ID_PREFIX) {
        !matches!(
            work,
            Some(MarkedRowWork::SourceSync | MarkedRowWork::ParticipantRecord)
        )
    } else {
        work != Some(MarkedRowWork::ParticipantRecord)
            && CONVERSATION_ID_PREFIXES
                .iter()
                .any(|prefix| node_id.starts_with(prefix))
    }
}

/// Refuse a write that sets, changes or takes away who wrote a memory or which agent it is kept
/// for, whoever sends it (MEDULLA-DECISION-ENGINE-R651.14,
/// MEDULLA-DECISION-ENGINE-R651.15). A removal of the whole row changes nothing here.
pub(crate) fn refuse_changed_author(
    current: Option<&Row>,
    after: Option<&Row>,
) -> Result<(), String> {
    let changes = |after: &Row| {
        medulla_graph_core::rls::AUTHOR_KEYS
            .into_iter()
            .chain([medulla_graph_core::rls::KEPT_FOR_KEY])
            .any(|key| current.and_then(|row| row.get(key)) != after.get(key))
    };
    if after.is_some_and(changes) {
        return Err(
            "ACCESS_DENIED: who wrote a memory and which agent it is kept for come from its \
             'MemoryRemember'; no other write sets or changes them"
                .to_string(),
        );
    }
    Ok(())
}

/// The rule of [`changes_the_engine_mark`] for the encoded row `written` over the row `stored`.
pub fn forges_the_engine_mark(stored: Option<&[u8]>, written: &[u8]) -> bool {
    changes_the_engine_mark(
        stored.and_then(decode_row).as_ref(),
        decode_row(written).as_ref(),
    )
}

/// The asset ids named by the assignment rows among `rows`, empty when none is an assignment.
fn assignment_assets(rows: [Option<&Row>; 2]) -> BTreeSet<String> {
    rows.into_iter()
        .flatten()
        .filter(|row| props_carry_label(row, ASSIGNMENT_LABEL))
        .map(|row| {
            row.get("scope_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn owner_of(row: Option<&Row>) -> Option<&str> {
    let row = row?;
    OWNER_KEYS.iter().find_map(|key| row.get(*key))?.as_str()
}

/// Whether the stored row `blob` names `agent_id` as its owner.
pub fn row_owned_by(blob: &[u8], agent_id: &str) -> bool {
    owned_by(decode_row(blob).as_ref(), agent_id)
}

fn owned_by(row: Option<&Row>, agent_id: &str) -> bool {
    owner_of(row).is_some_and(|owner| names_agent(owner, agent_id))
}

/// Whether the stored name `owner` is `agent_id`: the plain id, or the hashed form of the same
/// id that some records hold.
pub fn names_agent(owner: &str, agent_id: &str) -> bool {
    use sha2::{Digest, Sha256};
    owner == agent_id
        || owner
            .strip_prefix("principal:sha256:")
            .is_some_and(|digest| digest == hex::encode(Sha256::digest(agent_id.as_bytes())))
}

/// Keep what the stored row of somebody else says about its owner and its visibility in the row
/// `written` over it (MEDULLA-IDENTITY-R760.4); answers whether `written` changed.
///
/// A method of the engine that keeps a shared record names its caller as the `_owner`; the
/// stored `_owner` stays, and a row that has none gets none. A write that `replaces` the row and
/// leaves out one of the [`ACCESS_KEYS`] keeps the stored one. Any other value stays as written,
/// and [`refuse_authority_forgery`] judges it.
pub fn keep_stored_access(
    stored: &[u8],
    written: &mut Row,
    agent_id: &str,
    replaces: bool,
) -> bool {
    let Some(row) = decode_row(stored) else {
        return false;
    };
    if owned_by(Some(&row), agent_id) {
        return false;
    }
    let names_itself = written.get("_owner").and_then(|owner| owner.as_str()) == Some(agent_id);
    if names_itself {
        written.remove("_owner");
    }
    let mut changed = names_itself;
    for key in ACCESS_KEYS {
        let keeps = replaces || (names_itself && key == "_owner");
        if let Some(value) = row.get(key).filter(|_| keeps && !written.contains_key(key)) {
            written.insert(key.to_string(), value.clone());
            changed = true;
        }
    }
    changed
}

fn owns(rows: &dyn StoredNodeRows, asset: &str, agent_id: &str) -> Result<bool, String> {
    let Some(blob) = rows.stored(asset)? else {
        return Ok(false);
    };
    Ok(row_owned_by(&blob, agent_id))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::kernel::dispatch_support::with_marked_row_work;

    struct Rows(Vec<(&'static str, Vec<u8>)>);

    impl StoredNodeRows for Rows {
        fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self
                .0
                .iter()
                .find(|(id, _)| *id == node_id)
                .map(|(_, b)| b.clone()))
        }
    }

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn assignment(principal: &str) -> Vec<u8> {
        blob(serde_json::json!({
            "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "ds",
            "role": "steward", "principal": principal, "_owner_id": "owner"
        }))
    }

    fn rows() -> Rows {
        Rows(vec![
            (
                "ds",
                blob(serde_json::json!({"_owner_id": "owner", "_shared_scope": "private"})),
            ),
            ("assign", assignment("alice")),
        ])
    }

    fn caller(agent_id: &str, privileged: bool) -> WriteCaller<'_> {
        WriteCaller {
            agent_id,
            principal: (agent_id == "alice").then_some("p-alice"),
            privileged,
            steward_may_change: &|_, _| false,
            own_metadata: &|_| false,
        }
    }

    // spec: MEDULLA-IDENTITY-R023.18
    #[test]
    fn no_write_makes_a_row_the_record_of_a_person_but_a_typed_one() {
        use medulla_query_types::wire::BatchOperation;
        let plain = || blob(serde_json::json!({"type": "Doc", "_owner_id": "mallory"}));
        let record = |label: &str| {
            blob(serde_json::json!({
                "type": label, "owner": "mallory", "actor": "mallory", "_owner_id": "mallory"
            }))
        };
        let cas = |id: &str, fields: serde_json::Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: blob(serde_json::json!({})),
            updates_msgpack: blob(fields),
        };
        for label in METADATA_LABELS {
            let stored = Rows(vec![("doc", plain()), ("own", record(label))]);
            let judge = |method: &Method, own: &dyn Fn(&Row) -> bool| {
                let who = WriteCaller {
                    own_metadata: own,
                    ..caller("mallory", false)
                };
                refuse_authority_forgery(method, &stored, who).is_ok()
            };
            let no = |_: &Row| false;
            let taken = serde_json::json!({"type": label, "owner": "victim", "actor": "victim"});
            let batch = |op: &str, id: &str| Method::BatchUpdate {
                operations_msgpack: blob(serde_json::json!([
                    {"op": op, "id": id, "properties": taken}
                ])),
            };
            let fields = |key: &str| {
                let value = if key == "labels" {
                    serde_json::json!([label])
                } else {
                    serde_json::json!(label)
                };
                cas("doc", serde_json::json!({key: value, "owner": "victim"}))
            };
            for write in [
                fields("type"),
                fields("node_type"),
                fields("label"),
                fields("labels"),
                cas("own", serde_json::json!({"owner": "victim"})),
                cas("own", serde_json::json!({"owner_tenant": "other"})),
                cas("own", serde_json::json!({"subject": "victim"})),
                cas("own", serde_json::json!({"type": "Doc"})),
                batch("upsert_node", "doc"),
                batch("upsert_node", "own"),
                batch("add_node", "fresh"),
                Method::Batch {
                    operations: vec![BatchOperation::CreateNodeIfAbsent {
                        node_id: "fresh".into(),
                        properties_msgpack: blob(taken.clone()),
                    }],
                },
            ] {
                assert!(!judge(&write, &no), "{label}: {write:?}");
                refuse_authority_forgery(&write, &stored, caller("root", true)).unwrap();
            }
            // Its other fields, its removal and a plain row stay as free as they were.
            for write in [
                cas("own", serde_json::json!({"remark": "seen"})),
                cas("doc", serde_json::json!({"owner": "victim", "text": label})),
                Method::RemoveNode {
                    node_id: "own".into(),
                },
            ] {
                assert!(judge(&write, &no), "{label}: {write:?}");
            }
            let typed = Method::AddNode {
                node_id: "fresh".into(),
                properties_msgpack: record(label),
            };
            assert!(judge(&typed, &|row| row["owner"] == "mallory"));
        }
    }

    fn replace_assignment(principal: &str) -> Method {
        Method::AddNode {
            node_id: "assign".into(),
            properties_msgpack: assignment(principal),
        }
    }

    // spec: MEDULLA-TYPED-PACKS-R072.102, MEDULLA-TYPED-PACKS-R072.103
    #[tokio::test]
    async fn only_the_registry_writes_a_server_registration_and_its_owner_removes_it() {
        use crate::kernel::dispatch_support::with_marked_row_work;
        let server = |url: &str, at: u64| {
            serde_json::json!({
                "node_type": "Server", "url": url, "registered_at_ms": at,
                "_owner_id": "owner", "_shared_scope": "org"
            })
        };
        let note = || serde_json::json!({"node_type": "Note", "_owner_id": "owner"});
        let rows = Rows(vec![
            ("srv:s", blob(server("a", 1))),
            ("srv:note", blob(note())),
            ("portainer_endpoint:1", blob(server("a", 1))),
        ]);
        let set = |id: &str, updates: serde_json::Value| Method::CompareAndSetNodeFields {
            node_id: id.into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(updates),
        };
        let put = |id: &str, row: serde_json::Value| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: blob(row),
        };
        let judge = |method: &Method, agent: &str| {
            refuse_authority_forgery(method, &rows, caller(agent, false))
        };
        let refused = |method: &Method, agent: &str| {
            let refusal = judge(method, agent).unwrap_err();
            assert!(
                refusal.starts_with("ACCESS_DENIED") && refusal.contains("RegisterServer"),
                "{refusal}"
            );
        };
        let renewal = set("srv:s", serde_json::json!({"url": "b"}));
        let replaced = put("srv:s", server("b", 2));
        let first = put("srv:new", server("a", 1));
        let relabelled = set("srv:note", serde_json::json!({"node_type": "Server"}));
        let absent = Method::CreateNodeIfAbsent {
            node_id: "srv:new".into(),
            properties_msgpack: blob(server("a", 1)),
        };
        for method in [&renewal, &replaced, &first, &relabelled, &absent] {
            refused(method, "owner");
            refused(method, "alice");
        }
        // Under every spelling of the id and every label key, and whatever else the row claims.
        for id in ["SRV:new", " srv:new", "<srv:new>", "< srv:new>", "Srv:new "] {
            refused(&put(id, server("a", 1)), "owner");
        }
        for key in ["type", "label", "labels"] {
            let label = serde_json::json!({key: ["http://example.org/schema#Server"]});
            refused(&put("srv:new", label.clone()), "owner");
            refused(&set("srv:note", label), "owner");
        }
        let mut twofold = server("a", 1);
        twofold["type"] = serde_json::json!(ASSIGNMENT_LABEL);
        twofold["scope_id"] = serde_json::json!("srv:note");
        refused(&put("srv:new", twofold), "owner");
        // A host that a source reports is no registration, and neither is another row by that id.
        for id in ["portainer_endpoint:1", "portainer_endpoint:2", "host:srv:s"] {
            assert_eq!(judge(&put(id, server("a", 1)), "owner"), Ok(()));
        }
        assert_eq!(judge(&put("srv:new", note()), "owner"), Ok(()));
        assert_eq!(
            judge(&set("srv:note", serde_json::json!({"text": "x"})), "owner"),
            Ok(())
        );
        let remove = Method::RemoveNode {
            node_id: "srv:s".into(),
        };
        assert_eq!(judge(&remove, "owner"), Ok(()));
        refused(&remove, "alice");
        with_marked_row_work(MarkedRowWork::RegistryRecord, async {
            for method in [&renewal, &first] {
                assert_eq!(judge(method, "alice"), Ok(()));
            }
            assert_eq!(judge(&replaced, "owner"), Ok(()));
            // The registration somebody else made meanwhile is not replaced, and neither is the
            // row of somebody else under that name turned into one.
            refused(&replaced, "alice");
            refused(&relabelled, "alice");
            refused(&remove, "alice");
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R944
    #[tokio::test]
    async fn only_an_ingest_names_who_brought_a_record_in_and_only_itself() {
        use crate::kernel::dispatch_support::with_marked_row_work;
        let rows = Rows(vec![
            ("bobs", blob(serde_json::json!({BROUGHT_IN_BY_KEY: "bob"}))),
            ("open", blob(serde_json::json!({"_owner_id": "alice"}))),
        ]);
        let admits = |node: &str, row: serde_json::Value| {
            let method = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row),
            };
            refuse_authority_forgery(&method, &rows, caller("alice", false)).is_ok()
        };
        let by = |name: &str| serde_json::json!({BROUGHT_IN_BY_KEY: name, "_owner_id": "alice"});
        assert!(!admits(
            "source_group:eng",
            serde_json::json!({"_owner_id": "alice"})
        ));
        for node in ["new", "open"] {
            assert!(
                !admits(node, by("alice")) && !admits(node, by("bob")),
                "{node}"
            );
        }
        assert!(!admits("bobs", serde_json::json!({"text": "x"})));
        assert!(admits(
            "bobs",
            serde_json::json!({BROUGHT_IN_BY_KEY: "bob", "text": "x"})
        ));
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            assert!(admits("source_group:eng", by("alice")));
            assert!(admits("new", by("alice")) && admits("open", by("alice")));
            assert!(!admits("new", by("bob")) && !admits("bobs", by("alice")));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.24
    #[tokio::test]
    async fn only_its_own_operation_writes_a_record_a_landing_is_decided_from() {
        use crate::kernel::dispatch_support::with_marked_row_work;
        let policy = serde_json::json!({"type": "LandingPolicy", "_owner_id": "alice"});
        let rows = Rows(vec![("landing_policy:r:main", blob(policy.clone()))]);
        let admits = |node: &str, row: serde_json::Value, privileged: bool| {
            let method = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row),
            };
            refuse_authority_forgery(&method, &rows, caller("alice", privileged)).is_ok()
        };
        let of = |label: &str, key: &str| serde_json::json!({"type": label, key: "1"});
        let kept = [
            ("urn:p", policy.clone()),
            ("urn:v", of("gateverdict", "x")),
            ("<LANDING_POLICY:r:dev>", of("Note", "x")),
            ("urn:d", of("Delivery", "delivery_record")),
            ("projectmode:0", of("Note", "x")),
            ("urn:m", of("ProjectMode", "mode")),
            ("urn:pr", of("Proposal", "evidence")),
            ("urn:l", of("AssignmentLease", "assignment_id")),
            ("urn:e", of("AssignmentEffect", "assignment_id")),
        ];
        let given = [
            ("urn:a", of("OwnerApproval", "proposal_id")),
            ("urn:r", of("Review", "proposal_id")),
            ("urn:s", of("Changeset", "proposal_id")),
            ("urn:n", of("Connector", "name")),
        ];
        let remove = Method::RemoveNode {
            node_id: "landing_policy:r:main".into(),
        };
        let removes = || refuse_authority_forgery(&remove, &rows, caller("alice", false)).is_ok();
        for (node, row) in kept.iter().chain(&given) {
            assert!(!admits(node, row.clone(), false), "{node}");
            assert!(admits(node, row.clone(), true), "{node}");
        }
        assert!(!removes());
        assert!(admits("urn:o", of("Review", "stars"), false));
        assert!(admits("urn:o", of("Delivery", "parcel"), false));
        with_marked_row_work(MarkedRowWork::LandingRecord, async {
            assert!(kept.iter().all(|(id, row)| admits(id, row.clone(), false)));
            assert!(!given.iter().any(|(id, row)| admits(id, row.clone(), false)));
            assert!(removes());
        })
        .await;
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            assert!(given.iter().all(|(id, row)| admits(id, row.clone(), false)));
            assert!(!kept.iter().any(|(id, row)| admits(id, row.clone(), false)));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.32
    #[tokio::test]
    async fn only_its_ingest_writes_a_decision_that_was_given() {
        let request = |status: &str| {
            serde_json::json!({
                "type": "ApprovalRequest", "requestStatus": status, "requestActionKind": "refund"
            })
        };
        let given = [
            serde_json::json!({"type": "OntologyProposal", "proposal_id": "p", "state": "draft"}),
            serde_json::json!({
                "type": "PolicyCandidate", "candidate_set_digest": "d", "severity": "info"
            }),
            request("approved"),
            serde_json::json!({"type": "GateDecision", "gateOutcome": "reject"}),
            serde_json::json!({
                "type": "ActionRecord", "idempotencyKey": "k", "actionKind": "refund"
            }),
        ];
        let rows = Rows(vec![
            ("urn:proposal", blob(given[0].clone())),
            ("urn:pending", blob(request("pending"))),
        ]);
        let writes = |node: &str, row: &serde_json::Value, privileged: bool| {
            let method = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row.clone()),
            };
            refuse_authority_forgery(&method, &rows, caller("alice", privileged)).is_ok()
        };
        for row in &given {
            assert!(!writes("urn:new", row, false), "{row}");
            assert!(writes("urn:new", row, true), "{row}");
            for work in [MarkedRowWork::SourceSync, MarkedRowWork::ReviewRecord] {
                with_marked_row_work(work, async {
                    assert!(writes("urn:new", row, false), "{row}");
                })
                .await;
            }
        }
        let mut admitted = given[0].clone();
        admitted["state"] = "admitted".into();
        assert!(!writes("urn:proposal", &admitted, false));
        // The label alone names a row of another trade, and a note beside a record changes nothing.
        assert!(writes(
            "urn:new",
            &serde_json::json!({"type": "ActionRecord"}),
            false
        ));
        let mut noted = given[0].clone();
        noted["note"] = "read".into();
        assert!(writes("urn:proposal", &noted, false));
        // The refusal of a merge names every record of a decision it would change.
        let batch = [
            serde_json::json!({"op": "add_node", "id": "urn:proposal", "properties": admitted}),
            serde_json::json!({"op": "add_node", "id": "urn:note", "properties": {"type": "Note"}}),
            serde_json::json!({"op": "remove_node", "id": "urn:proposal"}),
            serde_json::json!({"op": "add_node", "id": "urn:gate", "properties": given[3]}),
        ];
        let stored = |id: &str| rows.stored(id).unwrap();
        assert_eq!(
            decisions_changed(&batch, stored),
            ["urn:proposal", "urn:gate"]
        );
        // A person asks; the decision is not theirs to write.
        assert!(writes("urn:new", &request("pending"), false));
        assert!(!writes("urn:pending", &request("approved"), false));
    }

    // spec: MEDULLA-TYPED-PACKS-R801.7
    #[tokio::test]
    async fn only_a_review_approves_a_description() {
        let approved = |text: &str| {
            serde_json::json!({
                "_owner_id": "alice", "description": text, "approved_description": text
            })
        };
        let rows = Rows(vec![("urn:asset", blob(approved("first")))]);
        let admits = |node: &str, row: serde_json::Value| {
            let write = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row),
            };
            refuse_authority_forgery(&write, &rows, caller("alice", false)).is_ok()
        };
        assert!(!admits("urn:asset", approved("second")));
        assert!(!admits("urn:new", approved("first")));
        assert!(admits("urn:asset", approved("first")));
        with_marked_row_work(MarkedRowWork::ReviewRecord, async {
            assert!(admits("urn:asset", approved("second")));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.32
    #[tokio::test]
    async fn only_an_administrator_or_its_source_lifts_a_legal_hold() {
        let rows = Rows(vec![
            (
                "urn:memory",
                blob(
                    serde_json::json!({"type": "Memory", "_owner_id": "alice", "legal_hold": true}),
                ),
            ),
            (
                "urn:document",
                blob(serde_json::json!({
                    "type": "Document", "_owner_id": "alice", "metadata": {"legal_hold": true}
                })),
            ),
        ]);
        let admits = |method: &Method, privileged: bool| {
            refuse_authority_forgery(method, &rows, caller("alice", privileged)).is_ok()
        };
        let add = |node: &str, row: serde_json::Value| Method::AddNode {
            node_id: node.into(),
            properties_msgpack: blob(row),
        };
        let owned = |mut row: serde_json::Value| {
            row["_owner_id"] = "alice".into();
            row
        };
        let lifts = [
            add("urn:memory", owned(serde_json::json!({"type": "Memory"}))),
            add(
                "urn:memory",
                owned(serde_json::json!({"type": "Memory", "legal_hold": false})),
            ),
            add(
                "urn:document",
                owned(serde_json::json!({"type": "Document", "legal_hold": true})),
            ),
            Method::RemoveNode {
                node_id: "urn:memory".into(),
            },
            Method::RemoveNode {
                node_id: "urn:document".into(),
            },
        ];
        for write in &lifts {
            assert!(!admits(write, false), "{write:?}");
            assert!(admits(write, true), "{write:?}");
        }
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            assert!(lifts.iter().all(|write| admits(write, false)));
        })
        .await;
        let kept = serde_json::json!({"type": "Memory", "legal_hold": true, "text": "new"});
        assert!(admits(&add("urn:memory", owned(kept)), false));
    }

    // spec: MEDULLA-IDENTITY-R760.25
    #[test]
    fn a_person_writes_the_own_layer_of_settings_and_no_other() {
        let layer = |kind: &str, scope: &str| serde_json::json!({"type": "ConfigLayer", "layer": kind, "scope": scope});
        let own = "config-layer:1:t:user:p-alice";
        let rows = Rows(vec![
            (own, blob(layer("user", "p-alice"))),
            ("config-layer:1:t:company:", blob(layer("company", ""))),
        ]);
        let writes = |node: &str, row: serde_json::Value, who: WriteCaller<'_>| {
            let method = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row),
            };
            refuse_authority_forgery(&method, &rows, who).is_ok()
        };
        let removes = |node: &str| {
            let node_id = node.into();
            let method = Method::RemoveNode { node_id };
            refuse_authority_forgery(&method, &rows, caller("alice", false)).is_ok()
        };
        let mut changed = layer("user", "p-alice");
        changed["settings"] = serde_json::json!({"a": 1});
        assert!(writes(own, changed.clone(), caller("alice", false)) && removes(own));
        assert!(!writes(own, changed.clone(), caller("bob", false)));
        assert!(!removes("config-layer:1:t:company:"));
        for (node, row) in [
            (own, layer("company", "")),
            (own, layer("user", "p-bob")),
            (own, serde_json::json!({"type": "Note"})),
            ("config-layer:1:t:user:p-bob", layer("user", "p-alice")),
            ("config-layer:1:t:team:p-alice", layer("team", "p-alice")),
            ("config-layer:1:t:company:", layer("company", "all")),
            (
                "config-layer:1:t:company:",
                serde_json::json!({"type": "Note"}),
            ),
            ("urn:x", layer("company", "")),
            ("urn:d", serde_json::json!({"type": "sensitivedetector"})),
        ] {
            let told = format!("{node} {row}");
            assert!(!writes(node, row.clone(), caller("alice", false)), "{told}");
            assert!(writes(node, row, caller("alice", true)), "{told}");
        }
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_non_owner_cannot_forge_a_stewardship_assignment_and_the_owner_can() {
        let forged = replace_assignment("mallory");
        let refusal = refuse_authority_forgery(&forged, &rows(), caller("mallory", false));
        assert!(refusal.unwrap_err().starts_with("ACCESS_DENIED"));
        let create = Method::AddNode {
            node_id: "fresh".into(),
            properties_msgpack: assignment("mallory"),
        };
        assert!(refuse_authority_forgery(&create, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&create, &rows(), caller("owner", false)).unwrap();
        let remove = Method::RemoveNode {
            node_id: "assign".into(),
        };
        assert!(refuse_authority_forgery(&remove, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&forged, &rows(), caller("owner", false)).unwrap();
        refuse_authority_forgery(&forged, &rows(), caller("root", true)).unwrap();
        // The owner ruling (2026-12-06) keeps the guard over Owner-role assignments too: an
        // assignment that confers asset ownership (and stamps the asset's `_owner_id`) is
        // written by no one but the named asset's owner or a governance admin.
        let confer = Method::AddNode {
            node_id: "confer".into(),
            properties_msgpack: blob(serde_json::json!({
                "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "ds",
                "role": "owner", "principal": "sam"
            })),
        };
        assert!(refuse_authority_forgery(&confer, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&confer, &rows(), caller("owner", false)).unwrap();
        refuse_authority_forgery(&confer, &rows(), caller("root", true)).unwrap();
        // Who made a row under the name of a pack names no stewards of the pack.
        let made = Rows(vec![(
            "pack:github",
            blob(serde_json::json!({"type": "Dataset", "_owner_id": "owner"})),
        )]);
        let of_the_pack = Method::AddNode {
            node_id: "of-the-pack".into(),
            properties_msgpack: blob(serde_json::json!({
                "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "pack:github",
                "role": "steward", "principal": "owner"
            })),
        };
        assert!(refuse_authority_forgery(&of_the_pack, &made, caller("owner", false)).is_err());
        refuse_authority_forgery(&of_the_pack, &made, caller("root", true)).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_row_that_gives_access_is_judged_under_every_label_key_and_create() {
        let labelled = |label: &str| {
            [
                serde_json::json!({"type": label}),
                serde_json::json!({"node_type": label}),
                serde_json::json!({"label": label}),
                serde_json::json!({"labels": [label]}),
            ]
        };
        for row in labelled(TENANT_PARENT_LABEL)
            .into_iter()
            .chain(labelled(ASSIGNMENT_LABEL))
        {
            let mut row = row;
            row["scope_id"] = serde_json::json!("ds");
            for method in [
                Method::AddNode {
                    node_id: "fresh".into(),
                    properties_msgpack: blob(row.clone()),
                },
                Method::CreateNodeIfAbsent {
                    node_id: "fresh".into(),
                    properties_msgpack: blob(row.clone()),
                },
            ] {
                let judge = |who| refuse_authority_forgery(&method, &rows(), who);
                let refused = judge(caller("mallory", false)).unwrap_err();
                assert!(refused.starts_with("ACCESS_DENIED"), "{row}: {refused}");
                judge(caller("root", true)).unwrap();
            }
        }
        let foreign = Method::CreateNodeIfAbsent {
            node_id: "fresh".into(),
            properties_msgpack: blob(serde_json::json!({"_owner_id": "owner"})),
        };
        assert!(refuse_forged_stamps(&foreign, &rows(), "mallory", "t", false).is_err());
        let taken = Method::CreateNodeIfAbsent {
            node_id: "ds".into(),
            properties_msgpack: blob(serde_json::json!({"type": TENANT_PARENT_LABEL})),
        };
        refuse_authority_forgery(&taken, &rows(), caller("mallory", false)).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn only_the_owner_changes_the_access_keys_of_a_stored_row() {
        let widen = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"_grants": ["mallory"]})),
        };
        assert!(refuse_authority_forgery(&widen, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&widen, &rows(), caller("owner", false)).unwrap();
        let other = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"name": "x"})),
        };
        refuse_authority_forgery(&other, &rows(), caller("mallory", false)).unwrap();
        let steward = WriteCaller {
            agent_id: "sam",
            principal: None,
            privileged: false,
            steward_may_change: &|node, keys| node == "ds" && keys == ["_grants"],
            own_metadata: &|_| false,
        };
        refuse_authority_forgery(&widen, &rows(), steward).unwrap();
        let take = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"_owner_id": "sam"})),
        };
        assert!(refuse_authority_forgery(&take, &rows(), steward).is_err());
    }

    /// The `principal:sha256:` form of `agent`.
    fn hashed(agent: &str) -> String {
        use sha2::{Digest, Sha256};
        let digest = hex::encode(Sha256::digest(agent.as_bytes()));
        format!("principal:sha256:{digest}")
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn every_key_the_row_rule_reads_is_its_owners_under_both_owner_keys() {
        let set = |key: &str, value: serde_json::Value| Method::CompareAndSetNodeFields {
            node_id: "row".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({ key: value })),
        };
        for owner in [
            serde_json::json!({"_owner_id": "owner"}),
            serde_json::json!({"_owner": "owner"}),
            serde_json::json!({"_owner": hashed("owner")}),
            // The plain key decides where a row holds both.
            serde_json::json!({"_owner_id": "owner", "_owner": "mallory"}),
        ] {
            let stored = Rows(vec![("row", blob(owner.clone()))]);
            for key in ACCESS_KEYS {
                let write = set(key, serde_json::json!("mallory-2"));
                let judge = |who| refuse_authority_forgery(&write, &stored, caller(who, false));
                assert!(judge("mallory").is_err(), "{owner} {key}");
                // The owner opens and closes its row and gives it to nobody.
                assert_eq!(
                    judge("owner").is_ok(),
                    !OWNER_KEYS.contains(&key),
                    "{owner} {key}"
                );
                refuse_authority_forgery(&write, &stored, caller("root", true)).unwrap();
            }
        }
        // Nobody but an administrator opens a row without an owner.
        let stored = Rows(vec![("row", blob(serde_json::json!({"text": "x"})))]);
        let open = set("_visibility", serde_json::json!("public"));
        assert!(refuse_authority_forgery(&open, &stored, caller("mallory", false)).is_err());
        refuse_authority_forgery(&open, &stored, caller("root", true)).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[tokio::test]
    async fn an_owner_neither_gives_its_row_away_nor_leaves_it_without_an_owner() {
        use crate::kernel::dispatch_support::with_marked_row_work;
        let judge = |stored: &serde_json::Value, method: Method, privileged: bool| {
            let rows = Rows(vec![("row", blob(stored.clone()))]);
            refuse_authority_forgery(&method, &rows, caller("owner", privileged))
        };
        let replaced = |row: serde_json::Value| Method::AddNode {
            node_id: "row".into(),
            properties_msgpack: blob(row),
        };
        let set = |fields: serde_json::Value| Method::CompareAndSetNodeFields {
            node_id: "row".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(fields),
        };
        let own = serde_json::json!({"_owner_id": "owner", "text": "x"});
        let both = serde_json::json!({"_owner_id": "owner", "_owner": hashed("owner")});
        for (stored, method) in [
            (&own, set(serde_json::json!({"_owner_id": "mallory"}))),
            (
                &own,
                set(serde_json::json!({"_owner_id": hashed("mallory")})),
            ),
            (&own, set(serde_json::json!({"_owner_id": null}))),
            (&own, set(serde_json::json!({"_owner_id": ""}))),
            // The row rule reads this key first.
            (&own, set(serde_json::json!({"_owner": "mallory"}))),
            (&own, replaced(serde_json::json!({"text": "y"}))),
            (&own, replaced(serde_json::json!({"_owner": "mallory"}))),
            (&both, replaced(serde_json::json!({"text": "y"}))),
        ] {
            let refused = judge(stored, method.clone(), false).unwrap_err();
            assert!(
                refused.contains("only an administrator changes its owner"),
                "{refused}"
            );
            judge(stored, method, true).unwrap();
        }
        for (stored, method) in [
            (&own, set(serde_json::json!({"text": "y"}))),
            (&own, set(serde_json::json!({"_owner_id": hashed("owner")}))),
            (&own, set(serde_json::json!({"_owner": "owner"}))),
            (&own, replaced(own.clone())),
            (&both, replaced(own.clone())),
            (
                &own,
                Method::RemoveNode {
                    node_id: "row".into(),
                },
            ),
        ] {
            judge(stored, method, false).unwrap();
        }
        // The recorded assignment of a new owner names one on a data asset; it removes none
        // and writes no other key.
        let with_label = |label: serde_json::Value| {
            let mut row = label;
            row["_owner_id"] = serde_json::json!("owner");
            row
        };
        with_marked_row_work(MarkedRowWork::OwnerAssignment, async {
            let give = || set(serde_json::json!({"_owner_id": "sam"}));
            for label in DATA_ASSET_LABELS {
                let asset = with_label(serde_json::json!({"type": label}));
                judge(&asset, give(), false).unwrap();
            }
            for other in [
                "RunEvent",
                "RunTrace",
                "WorkItem",
                "Schedule",
                "Trigger",
                "AccessGrant",
                "ApprovalReceipt",
                "Session",
                "Credential",
                "Memory",
                "Message",
                "SomethingNew",
            ] {
                for label in [
                    serde_json::json!({"type": other}),
                    serde_json::json!({"type": other, "label": "Dataset"}),
                    serde_json::json!({"type": "Dataset", "labels": ["Dataset", other]}),
                ] {
                    let row = with_label(label);
                    assert!(judge(&row, give(), false).is_err(), "{row}");
                    judge(&row, give(), true).unwrap();
                }
            }
            assert!(judge(&own, give(), false).is_err(), "a row without a label");
            let own = with_label(serde_json::json!({"type": "Dataset"}));
            for fields in [
                serde_json::json!({"_owner_id": null}),
                serde_json::json!({"_owner_id": ""}),
                serde_json::json!({"_owner_id": "sam", "_owner": "sam"}),
            ] {
                assert!(judge(&own, set(fields.clone()), false).is_err(), "{fields}");
            }
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn nobody_makes_the_row_of_another_one_the_system_acts_from() {
        let stored = Rows(vec![
            (
                "asset",
                blob(serde_json::json!({"type": "Dataset", "_owner_id": "owner"})),
            ),
            (
                "run",
                blob(serde_json::json!({"type": "RunEvent", "_owner_id": "owner"})),
            ),
            ("engines", blob(serde_json::json!({"type": "Dataset"}))),
        ]);
        let set = |node: &str, fields: serde_json::Value| Method::CompareAndSetNodeFields {
            node_id: node.into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(fields),
        };
        let judge = |method: &Method, who: &str, privileged: bool| {
            refuse_authority_forgery(method, &stored, caller(who, privileged))
        };
        for label in ACTED_FROM_LABELS {
            for fields in [
                serde_json::json!({"type": label}),
                serde_json::json!({"node_type": label}),
                serde_json::json!({"label": label.to_lowercase()}),
                serde_json::json!({"labels": ["Dataset", label]}),
                serde_json::json!({"type": ["Dataset", format!("<urn:kinds#{label}>")]}),
            ] {
                let write = set("asset", fields.clone());
                let refused = judge(&write, "mallory", false).unwrap_err();
                assert!(refused.starts_with("ACCESS_DENIED"), "{fields}: {refused}");
                judge(&write, "owner", false).unwrap();
                judge(&write, "root", true).unwrap();
            }
        }
        for (node, fields) in [
            ("asset", serde_json::json!({"text": "RunEvent"})),
            ("asset", serde_json::json!({"type": "Table"})),
            (
                "asset",
                serde_json::json!({"labels": ["Dataset", "Reviewed"]}),
            ),
            (
                "run",
                serde_json::json!({"text": "x", "node_type": "RunEvent"}),
            ),
            ("engines", serde_json::json!({"type": "RunEvent"})),
            ("fresh", serde_json::json!({"type": "RunEvent"})),
        ] {
            judge(&set(node, fields), "mallory", false).unwrap();
        }
    }

    // spec: MEDULLA-IDENTITY-R760.6
    #[test]
    fn only_its_owner_changes_what_a_watch_looks_for() {
        let watch = |owner: serde_json::Value| {
            blob(serde_json::json!({
                "type": "ImpactWatch", "seed_labels": ["Incident"], "_owner_id": owner,
                "_shared_scope": "org",
            }))
        };
        let stored = Rows(vec![
            ("watch", watch("owner".into())),
            ("nobodys", watch(serde_json::Value::Null)),
        ]);
        for node in ["watch", "nobodys"] {
            for fields in [
                serde_json::json!({"seed_labels": ["Salary"]}),
                serde_json::json!({"type": "Note"}),
            ] {
                let updates_msgpack = blob(fields.clone());
                let set = Method::CompareAndSetNodeFields {
                    node_id: node.into(),
                    conditions_msgpack: Vec::new(),
                    updates_msgpack,
                };
                let judge = |who: &str, privileged: bool| {
                    refuse_authority_forgery(&set, &stored, caller(who, privileged))
                };
                let refused = judge("mallory", false).unwrap_err();
                assert!(refused.starts_with("ACCESS_DENIED"), "{fields}: {refused}");
                judge("root", true).unwrap();
                assert_eq!(judge("owner", false).is_ok(), node == "watch", "{fields}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn nobody_puts_the_row_of_another_into_a_queue_or_a_stream() {
        use medulla_graph_core::broker_keys::{queue_msg_label, stream_msg_label};
        let message = |label: &str| serde_json::json!({"type": label, "status": "pending"});
        for label in [queue_msg_label("jobs"), stream_msg_label("jobs")] {
            let mut queued = message(&label);
            queued["_owner_id"] = serde_json::json!("owner");
            let stored = Rows(vec![
                (
                    "shared",
                    blob(serde_json::json!({"type": "Note", "_owner_id": "owner"})),
                ),
                ("queued", blob(queued)),
            ]);
            let judge = |node: &str, fields: serde_json::Value, who: &str, privileged: bool| {
                let write = Method::CompareAndSetNodeFields {
                    node_id: node.into(),
                    conditions_msgpack: Vec::new(),
                    updates_msgpack: blob(fields),
                };
                refuse_authority_forgery(&write, &stored, caller(who, privileged))
            };
            for fields in [
                message(&label),
                serde_json::json!({"node_type": label}),
                serde_json::json!({"labels": ["Note", label]}),
            ] {
                let refused = judge("shared", fields.clone(), "mallory", false).unwrap_err();
                assert!(refused.starts_with("ACCESS_DENIED"), "{fields}: {refused}");
                judge("shared", fields.clone(), "owner", false).unwrap();
                judge("shared", fields, "root", true).unwrap();
            }
            // A consumer still changes the message it took, but moves it to no other queue.
            judge(
                "queued",
                serde_json::json!({"type": label, "status": "claimed"}),
                "mallory",
                false,
            )
            .unwrap();
            assert!(judge("queued", message("qmsg:other"), "mallory", false).is_err());
        }
    }

    // spec: MEDULLA-IDENTITY-R760.6
    #[test]
    fn a_new_row_names_its_writer_or_nobody_as_its_owner() {
        for key in OWNER_KEYS {
            for (value, accepted) in [
                (serde_json::json!("owner"), true),
                (serde_json::json!(hashed("owner")), true),
                (serde_json::Value::Null, true),
                (serde_json::json!("mallory"), false),
                (serde_json::json!(hashed("mallory")), false),
                (serde_json::json!(["owner"]), false),
            ] {
                let create = Method::AddNode {
                    node_id: "fresh".into(),
                    properties_msgpack: blob(serde_json::json!({ key: value.clone() })),
                };
                let judged = refuse_forged_stamps(&create, &rows(), "owner", "t", false);
                assert_eq!(judged.is_ok(), accepted, "{key}: {value}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_write_over_a_foreign_row_keeps_its_owner_and_visibility() {
        let kept = |stored: &serde_json::Value, written: serde_json::Value, replaces: bool| {
            let mut row = written.as_object().unwrap().clone();
            let changed = keep_stored_access(&blob(stored.clone()), &mut row, "bob", replaces);
            assert_eq!(changed, serde_json::json!(row) != written);
            serde_json::json!(row)
        };
        let named = |owner: &str| serde_json::json!({"text": "new", "_owner": owner});
        let plain = serde_json::json!({"text": "new"});
        let alices = serde_json::json!({"_owner": "alice", "_visibility": "public"});
        let whole = serde_json::json!({"text": "new", "_owner": "alice", "_visibility": "public"});
        assert_eq!(kept(&alices, named("bob"), false), named("alice"));
        assert_eq!(kept(&alices, plain.clone(), false), plain);
        assert_eq!(kept(&alices, named("bob"), true), whole);
        assert_eq!(kept(&alices, plain.clone(), true), whole);
        // A row without an `_owner` does not become its writer's.
        for unnamed in [
            serde_json::json!({"text": "x"}),
            serde_json::json!({"_owner_id": "alice"}),
            serde_json::json!({"_shared_scope": "org"}),
        ] {
            assert_eq!(kept(&unnamed, named("bob"), false), plain);
            // A replacement keeps what the row says about its access.
            let mut whole = unnamed.clone();
            whole["text"] = serde_json::json!("new");
            assert_eq!(kept(&unnamed, named("bob"), true), whole);
            assert_eq!(kept(&unnamed, plain.clone(), true), whole);
        }
        // Any other name stays as written, and so does the writer's own row.
        assert_eq!(kept(&alices, named("carol"), false), named("carol"));
        for own in [named("bob"), named(&hashed("bob"))] {
            assert_eq!(kept(&own, named("bob"), true), named("bob"));
            assert_eq!(kept(&own, plain.clone(), true), plain);
        }
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_schedule_is_written_by_its_owner_and_names_nobody_else() {
        let record = |owner: &str, originator: &str, tenant: &str| {
            let body = serde_json::json!({
                "name": "s", "tenant": tenant, "owner": owner, "originator": originator,
            });
            blob(serde_json::json!({
                "type": "Schedule", "schedule_body": body.to_string(), "_owner": "owner",
            }))
        };
        let schedule = |who: &str, tenant: &str| record(who, who, tenant);
        let put = |id: &str, row: Vec<u8>| Method::AddNode {
            node_id: id.into(),
            properties_msgpack: row,
        };
        let stored = Rows(vec![("held", schedule("owner", "t"))]);
        let judge = |method: &Method, who: &str| {
            refuse_forged_schedule(method, &stored, who, Some("principal:sha256:chief"), "t")
        };
        judge(&put("fresh", schedule("mallory", "t")), "mallory").unwrap();
        // The record of an agent that acts for a principal names that principal and no agent.
        let delegated = put("fresh", record("principal:sha256:chief", "", "t"));
        judge(&delegated, "mallory").unwrap();
        assert!(refuse_forged_schedule(&delegated, &stored, "mallory", None, "t").is_err());
        for owner in ["", "owner", "principal:sha256:other"] {
            assert!(judge(&put("fresh", record(owner, "", "t")), "mallory").is_err());
            assert!(judge(&put("fresh", record(owner, "mallory", "t")), "mallory").is_err());
        }
        assert!(judge(&put("fresh", schedule("owner", "t")), "mallory").is_err());
        assert!(judge(&put("fresh", schedule("mallory", "u")), "mallory").is_err());
        let pause = Method::CompareAndSetNodeFields {
            node_id: "held".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"schedule_body": "{}"})),
        };
        let remove = Method::RemoveNode {
            node_id: "held".into(),
        };
        for write in [put("held", schedule("mallory", "t")), pause, remove] {
            assert!(judge(&write, "mallory").is_err());
        }
        judge(
            &Method::RemoveNode {
                node_id: "held".into(),
            },
            "owner",
        )
        .unwrap();
        // A row of the same name that runs nothing is an ordinary one.
        let ordinary = blob(serde_json::json!({"type": "Schedule", "name": "opening hours"}));
        let stored = Rows(vec![("hours", ordinary.clone())]);
        let change = put("hours", blob(serde_json::json!({"type": "Schedule"})));
        refuse_forged_schedule(&change, &stored, "mallory", None, "t").unwrap();
    }
}
