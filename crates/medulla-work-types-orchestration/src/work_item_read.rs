//! Typed, tenant-bound reads of native WorkItem rows: `GetWorkItem` and
//! `ListWorkItems` (EH-219).
//!
//! A WorkItem row carries two kinds of state. The CALLER's view -- what was
//! submitted, where it is in its lifecycle, which revision of the row this is
//! -- is what these reads answer. The WORKER's authority -- the lease owner,
//! lease epoch and fencing token a worker presents to prove it still holds a
//! lease -- is never part of the view: handing it to a reader would let any
//! reader impersonate the lease holder on the next fenced transition.
//!
//! Both reads are bound to the verified request tenant by the server; a row of
//! another tenant is simply not visible, never an error that names it.
//!
//! # Paging
//!
//! A page of `ListWorkItems` is filled with items that match, or it is the last
//! one: it closes at the caller's limit or at a bound on its bytes, and carries
//! an opaque tenant-bound cursor exactly when more items of the listing follow
//! (MEDULLA-DURABLE-KERNEL-R028.10).

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::native_control::MAX_SUBMIT_REF_BYTES;
use medulla_result_types::epistemic_operations::WorkItemSubmitter;
use medulla_types::tenant_cursor::CursorFamily;
use medulla_types::{
    keyset_page::matches_pairs, keyset_page::validate_pair_filter, keyset_page::KeysetListing,
    keyset_page::KeysetPage, keyset_page::ListScope,
};

/// Most WorkItems one `ListWorkItems` page may return.
pub const MAX_WORK_ITEM_LIST_LIMIT: u32 = 100;
/// Longest opaque cursor a caller may hand back.
pub const MAX_WORK_ITEM_LIST_CURSOR_BYTES: usize = 16 * 1024;
/// The row property the native WorkItem writer bumps on every row write. The
/// read side projects it as [`WorkItemView::version`].
pub const WORK_ITEM_ROW_REVISION: &str = "row_revision";

/// The WorkItem-row properties a terminal commit with a `TerminalOutcomeExtension`
/// binds its provenance under (graph-os MEDULLA-3). Written only by the native
/// commit, refused to generic writers, and read by `GetWorkItemOutcome`.
pub const WORK_ITEM_OUTCOME_REF: &str = "outcome_ref";
pub const WORK_ITEM_OUTCOME_DIGEST: &str = "outcome_digest";
pub const WORK_ITEM_TRACE_REF: &str = "trace_ref";
pub const WORK_ITEM_TOOL_CALL_REFS: &str = "tool_call_refs";
/// Every WorkItem-row property only the native kernel may write.
pub const WORK_ITEM_EVENT_BATCH: &str = "terminal_event_batch";
pub const WORK_ITEM_EVENT_DIGEST: &str = "terminal_event_digest";
pub const RUN_ADMISSION_REQUEST: &str = "run_admission_request";
pub const WORK_ITEM_CHECKPOINT_REF: &str = "run_checkpoint_ref";
pub const WORK_ITEM_CHECKPOINT_REVISION: &str = "run_checkpoint_revision";
pub const WORK_ITEM_CHECKPOINT_DIGEST: &str = "run_checkpoint_digest";
/// The references of the retained checkpoint revisions, oldest first; the head is the last
/// entry (MEDULLA-DURABLE-KERNEL-R028.1.2.1).
pub const WORK_ITEM_CHECKPOINT_HISTORY: &str = "run_checkpoint_history";
/// The WorkItem-row property that records where the item's external effect
/// stands (MEDULLA-DURABLE-KERNEL-R820.1).
pub const WORK_ITEM_EFFECT_PHASE: &str = "effect_phase";
/// The WorkItem-row property that records the registered workflow definition the item was
/// submitted for (MEDULLA-TYPED-PACKS-R108.6): a [`WorkflowIdentity`](crate::orchestration::workflows::WorkflowIdentity)
/// object, written by the native submit and read by the terminal commit's run-trace stamp.
pub const WORK_ITEM_ROW_WORKFLOW: &str = "workflow";
/// The WorkItem-row property that holds the verified submitter (MEDULLA-IDENTITY-R763.2).
pub const WORK_ITEM_SUBMITTER: &str = "work_item_submitter";
/// The WorkItem-row property that names the conversation of the item
/// (MEDULLA-DURABLE-KERNEL-R028.12).
pub const WORK_ITEM_CONVERSATION: &str = "conversation_id";
pub const NATIVE_WORK_ITEM_ROW_KEYS: [&str; 21] = [
    crate::native_control::WORK_ITEM_LIFECYCLE_REVISION,
    RUN_ADMISSION_REQUEST,
    WORK_ITEM_CHECKPOINT_REF,
    WORK_ITEM_CHECKPOINT_REVISION,
    WORK_ITEM_CHECKPOINT_DIGEST,
    WORK_ITEM_CHECKPOINT_HISTORY,
    crate::run_completion::RUN_COMPLETION_BATCH,
    crate::run_completion::RUN_COMPLETION_DIGEST,
    "run_owner_binding",
    WORK_ITEM_ROW_REVISION,
    WORK_ITEM_EVENT_BATCH,
    WORK_ITEM_EVENT_DIGEST,
    "pending_call_lease_ref",
    WORK_ITEM_OUTCOME_REF,
    WORK_ITEM_OUTCOME_DIGEST,
    WORK_ITEM_TRACE_REF,
    WORK_ITEM_TOOL_CALL_REFS,
    WORK_ITEM_EFFECT_PHASE,
    WORK_ITEM_ROW_WORKFLOW,
    WORK_ITEM_SUBMITTER,
    WORK_ITEM_CONVERSATION,
];

/// The verified submitter a row records; `None` when it records none or an unreadable one.
pub fn submitter_of_row(row: &Map<String, Value>) -> Option<WorkItemSubmitter> {
    row.get(WORK_ITEM_SUBMITTER)
        .and_then(|value| serde_json::from_value(value.clone()).ok())
}

/// `SubmitWorkItem`'s own bound on a WorkItem id, reused for the tenant.
const MAX_WORK_ITEM_ID_BYTES: usize = 512;

/// The `ListWorkItems` cursor family.
pub const WORK_ITEM_LIST_CURSOR: CursorFamily = CursorFamily {
    domain: b"eg/work-item-list-cursor/v1",
    max_bytes: MAX_WORK_ITEM_LIST_CURSOR_BYTES,
    noun: "WorkItem list",
};

/// Where a WorkItem is in its lifecycle.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WorkItemStatus {
    /// Admitted, waiting on dependencies.
    Submitted,
    /// Claimable.
    Ready,
    /// Claimed under a live lease, not yet started.
    Leased,
    /// Executing under a live lease.
    Running,
    Succeeded,
    Failed,
    Cancelled,
    /// A retryable failure that exhausted its attempts.
    DeadLetter,
}

/// The stored `status` text of each lifecycle state. A table rather than a
/// match so the wire enum and the row vocabulary are read off one list.
const STORED_STATUS: [(&str, WorkItemStatus); 8] = [
    ("submitted", WorkItemStatus::Submitted),
    ("ready", WorkItemStatus::Ready),
    ("leased", WorkItemStatus::Leased),
    ("running", WorkItemStatus::Running),
    ("succeeded", WorkItemStatus::Succeeded),
    ("failed", WorkItemStatus::Failed),
    ("cancelled", WorkItemStatus::Cancelled),
    ("dead_letter", WorkItemStatus::DeadLetter),
];

impl WorkItemStatus {
    /// The stored `status` text of this lifecycle state.
    pub fn as_stored(self) -> &'static str {
        STORED_STATUS
            .iter()
            .find(|(_, status)| *status == self)
            .map_or("", |(text, _)| text)
    }

    /// The lifecycle state a stored row's `status` names, if it names one.
    pub fn from_stored(stored: &str) -> Option<Self> {
        stored_value(&STORED_STATUS, stored)
    }
}

/// The value a stored-text table maps `stored` to: the one lookup every
/// `(text, variant)` table of a stored row's closed vocabulary shares.
pub(crate) fn stored_value<T: Copy>(table: &[(&str, T)], stored: &str) -> Option<T> {
    table
        .iter()
        .find(|(text, _)| *text == stored)
        .map(|(_, value)| *value)
}

/// Owner-only historical admission evidence and the current caller-safe view.
/// The original context is provenance, not a credential or execution grant.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RunWorkItemView {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub run_completion: Option<crate::run_completion::CommittedRunCompletion>,
    pub work_item: WorkItemView,
    pub admission: crate::native_control::SubmitWorkItemRequest,
}

/// Where a WorkItem's external effect stands. `Started` means an effect may
/// have happened: the item is never dead-lettered and a reclaim keeps its
/// attempt until a receipt resolves it.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EffectPhase {
    #[default]
    Unstarted,
    Started,
    Resolved,
}

const STORED_EFFECT_PHASE: [(&str, EffectPhase); 3] = [
    ("unstarted", EffectPhase::Unstarted),
    ("started", EffectPhase::Started),
    ("resolved", EffectPhase::Resolved),
];

impl EffectPhase {
    /// The stored `effect_phase` text of this phase.
    pub fn as_stored(self) -> &'static str {
        STORED_EFFECT_PHASE
            .iter()
            .find(|(_, phase)| *phase == self)
            .map_or("", |(text, _)| text)
    }

    /// The phase a stored row records; an absent key is `Unstarted`.
    pub fn from_row(row: &Map<String, Value>) -> Result<Self, String> {
        match row.get(WORK_ITEM_EFFECT_PHASE).and_then(Value::as_str) {
            None => Ok(Self::Unstarted),
            Some(stored) => stored_value(&STORED_EFFECT_PHASE, stored)
                .ok_or_else(|| format!("WorkItem carries an unrecognized effect_phase '{stored}'")),
        }
    }
}

/// The identity of one effect receipt: `sha256:` plus 64 lowercase hex characters of the
/// SHA-256 of the canonical receipt (MEDULLA-DURABLE-KERNEL-R820.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "String", into = "String")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ReceiptId(String);

impl ReceiptId {
    /// The id of `text`, refused unless it has the `sha256:` form.
    pub fn parse(text: &str) -> Result<Self, String> {
        let id = Self(text.to_string());
        if id.is_digest() {
            Ok(id)
        } else {
            Err("a receipt id is sha256: plus 64 lowercase hex characters".to_string())
        }
    }

    /// Whether the id has the `sha256:` form every new receipt needs.
    pub fn is_digest(&self) -> bool {
        self.0.strip_prefix("sha256:").is_some_and(|hex| {
            hex.len() == 64 && hex.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
        })
    }

    /// The id as text.
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A recorded id is taken as it is: earlier releases stored the text the worker gave. A new
/// receipt needs [`ReceiptId::is_digest`], which the write checks.
impl From<String> for ReceiptId {
    fn from(text: String) -> Self {
        Self(text)
    }
}

impl From<ReceiptId> for String {
    fn from(id: ReceiptId) -> String {
        id.0
    }
}

/// The closed outcome set of one effect receipt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EffectOutcome {
    Applied,
    NotApplied,
    Compensated,
}

impl EffectOutcome {
    /// The closed label of this outcome, as it is stored and as metrics and
    /// audit rows spell it.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Applied => "applied",
            Self::NotApplied => "not_applied",
            Self::Compensated => "compensated",
        }
    }
}

/// The one receipt that resolves a job's external effect. One per job ID.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EffectReceipt {
    pub job_id: String,
    pub request_ref: String,
    pub principal_ref: String,
    pub outcome: EffectOutcome,
    pub receipt_ref: ReceiptId,
    pub committed_at: u64,
}

/// Largest admitted request, a fixed limit.
pub const MAX_ADMITTED_REQUEST_BYTES: usize = 1024 * 1024;

/// One admitted request, stored once under its `request_ref` and never changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AdmittedRequest {
    pub request_ref: String,
    pub tenant: String,
    pub session_ref: String,
    pub payload_digest: String,
    pub bytes: Vec<u8>,
}

impl AdmittedRequest {
    /// `sha256:` plus the 64 lowercase hex characters of the SHA-256 of the
    /// canonical request bytes.
    pub fn request_ref_of(canonical: &[u8]) -> String {
        use sha2::{Digest, Sha256};
        let digest = Sha256::digest(canonical);
        let mut out = String::with_capacity(7 + 64);
        out.push_str("sha256:");
        for byte in digest {
            out.push_str(&format!("{byte:02x}"));
        }
        out
    }
}

/// `MarkWorkItemEffectStarted`: the live-claim fence and the row revision the
/// worker read (MEDULLA-DURABLE-KERNEL-R820.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct MarkWorkItemEffectStartedRequest {
    pub tenant: String,
    pub work_item_id: String,
    pub worker_id: String,
    pub lease_epoch: u64,
    pub fencing_token: u64,
    pub expected_revision: u64,
}

/// `RecordEffectReceipt`: the one receipt of `(work_item_id, attempt)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RecordEffectReceiptRequest {
    pub tenant: String,
    pub work_item_id: String,
    pub attempt: u64,
    pub expected_revision: u64,
    pub receipt: EffectReceipt,
}

/// `SubmitAdmittedRequest`: the admitted request of `(work_item_id, attempt)`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SubmitAdmittedRequestRequest {
    pub work_item_id: String,
    pub attempt: u64,
    pub expected_revision: u64,
    pub request: AdmittedRequest,
}

/// The key of one effect record read: `(work_item_id, attempt)` in a tenant.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EffectRecordKey {
    pub tenant: String,
    /// Only `GetAdmittedRequest` reads within a session; receipts ignore it.
    #[serde(default)]
    pub session_ref: Option<String>,
    pub work_item_id: String,
    pub attempt: u64,
}

/// What an effect write committed: the item's new row revision, and whether
/// the call replayed an identical earlier write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct EffectWriteResult {
    pub changed_work_item_ids: Vec<String>,
    pub work_item_id: String,
    pub attempt: u64,
    pub revision: u64,
    pub replayed: bool,
    /// The stored receipt, for `RecordEffectReceipt`.
    #[serde(default)]
    pub receipt: Option<EffectReceipt>,
}

impl EffectWriteResult {
    /// `started` for a start mark, the receipt's outcome label for a receipt.
    pub fn outcome_label(&self) -> &'static str {
        self.receipt
            .as_ref()
            .map_or("started", |receipt| receipt.outcome.label())
    }
}

/// The stored form of one admitted request: its digest and the payload ref,
/// never the bytes (MEDULLA-DURABLE-KERNEL-R820.1).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AdmittedRequestRecord {
    pub request_ref: String,
    pub tenant: String,
    pub session_ref: String,
    pub payload_ref: String,
}

impl AdmittedRequest {
    /// Check the fixed size limit and that `request_ref` is the digest of the
    /// bytes, then project the stored record.
    pub fn admit(&self) -> Result<AdmittedRequestRecord, String> {
        use medulla_types_contract::contract::ServerErrorCode;
        if self.bytes.len() > MAX_ADMITTED_REQUEST_BYTES {
            return Err(format!(
                "{}: admitted request is {} bytes, above {MAX_ADMITTED_REQUEST_BYTES}",
                ServerErrorCode::AdmittedRequestTooLarge,
                self.bytes.len()
            ));
        }
        if Self::request_ref_of(&self.bytes) != self.request_ref {
            return Err(format!(
                "{}: request bytes do not match request_ref",
                ServerErrorCode::AdmittedRequestDigestMismatch
            ));
        }
        Ok(AdmittedRequestRecord {
            request_ref: self.request_ref.clone(),
            tenant: self.tenant.clone(),
            session_ref: self.session_ref.clone(),
            payload_ref: self.payload_digest.clone(),
        })
    }
}

/// The caller's view of one WorkItem row.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemView {
    pub work_item_id: String,
    pub kind: String,
    pub status: WorkItemStatus,
    /// The `input_ref` the item was submitted with.
    pub input_ref: String,
    /// The caller-owned scheduling metadata, as last written.
    pub metadata: Map<String, Value>,
    /// Row revision: 1 at submission, bumped by every native write of the row.
    /// A reader compares two views of the same item by it.
    pub version: u64,
    pub updated_at_ms: u64,
    /// Where the item's external effect stands.
    #[serde(default)]
    pub effect_phase: EffectPhase,
    /// The receipt of the current attempt, `None` until one exists.
    #[serde(default)]
    pub effect_receipt: Option<ReceiptId>,
    /// The registered workflow definition the item was submitted for, as its row records it
    /// (MEDULLA-TYPED-PACKS-R108.6); `None` for an item of no workflow.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub workflow: Option<crate::orchestration::workflows::WorkflowIdentity>,
    /// The verified submitter, only when the read asks for it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub submitter: Option<WorkItemSubmitter>,
    /// When the lease of a held item ends, only when a reader of all items asks for it. It stays
    /// after the lease has run out, until the item is claimed again or ends.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lease_expires_at_ms: Option<u64>,
}

/// Who reads WorkItems, and whether every item of the tenant is open to that reader
/// (MEDULLA-IDENTITY-R763.4).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WorkItemReader {
    pub submitter: WorkItemSubmitter,
    /// The reader holds a standing right on the graph that holds the items.
    pub all_items: bool,
}

impl WorkItemReader {
    /// Whether the reader sees an item `submitter` submitted with its content.
    pub fn sees_content(&self, submitter: Option<&WorkItemSubmitter>) -> bool {
        self.all_items || submitter == Some(&self.submitter)
    }

    /// What the reader sees of one item of its tenant: all of it, that it is there and how it
    /// stands, or nothing for an item that records no submitter.
    pub fn sight(&self, view: WorkItemView) -> Option<WorkItemView> {
        if self.sees_content(view.submitter.as_ref()) {
            let lease_expires_at_ms = view.lease_expires_at_ms.filter(|_| self.all_items);
            return Some(WorkItemView {
                lease_expires_at_ms,
                ..view
            });
        }
        view.submitter.as_ref()?;
        Some(WorkItemView {
            work_item_id: view.work_item_id,
            kind: view.kind,
            status: view.status,
            version: view.version,
            updated_at_ms: view.updated_at_ms,
            // A released client requires these fields, so they stay and say nothing.
            input_ref: String::new(),
            metadata: Map::new(),
            effect_phase: EffectPhase::default(),
            effect_receipt: None,
            workflow: None,
            submitter: None,
            lease_expires_at_ms: None,
        })
    }
}

/// The view fields a read returns only on request, because a released client refuses a field
/// it does not know.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct WorkItemExtras {
    pub submitter: bool,
    pub lease_expiry: bool,
}

impl WorkItemView {
    /// Project one stored node row to the caller's view -- `None` when the
    /// row is not a WorkItem of `tenant`, which is how another tenant's item
    /// stays invisible rather than refused by name.
    pub fn from_tenant_row(
        work_item_id: &str,
        row: &Map<String, Value>,
        tenant: &str,
    ) -> Result<Option<Self>, String> {
        if text(row, "node_type") != "WorkItem"
            || text(row, medulla_types::tenant_identity::NODE_TENANT_PROPERTY) != tenant
        {
            return Ok(None);
        }
        let stored = text(row, "status");
        let status = WorkItemStatus::from_stored(stored).ok_or_else(|| {
            format!("WorkItem '{work_item_id}' carries an unrecognized status '{stored}'")
        })?;
        Ok(Some(Self {
            work_item_id: work_item_id.to_string(),
            kind: text(row, "kind").to_string(),
            status,
            input_ref: text(row, "payload_ref").to_string(),
            metadata: row
                .get("metadata")
                .and_then(Value::as_object)
                .cloned()
                .unwrap_or_default(),
            // A row written before the revision counter existed is revision 1.
            version: row
                .get(WORK_ITEM_ROW_REVISION)
                .and_then(Value::as_u64)
                .unwrap_or(0)
                .max(1),
            updated_at_ms: seconds_to_ms(row.get("updated_at").and_then(Value::as_f64)),
            effect_phase: EffectPhase::from_row(row)
                .map_err(|error| format!("WorkItem '{work_item_id}': {error}"))?,
            // The receipt lives in its own table; the store reader fills it in.
            effect_receipt: None,
            workflow: row
                .get(WORK_ITEM_ROW_WORKFLOW)
                .and_then(|value| serde_json::from_value(value.clone()).ok()),
            submitter: submitter_of_row(row),
            lease_expires_at_ms: lease_end_ms(row).filter(|_| status.holds_lease()),
        }))
    }

    /// The view as the wire carries it, with the asked `extras` only.
    pub fn disclosed(mut self, extras: WorkItemExtras) -> Self {
        self.submitter = self.submitter.filter(|_| extras.submitter);
        self.lease_expires_at_ms = self.lease_expires_at_ms.filter(|_| extras.lease_expiry);
        self
    }
}

/// The conversation of a stored row and when it ended, for an item that did.
pub fn ended_in_conversation(row: &Map<String, Value>) -> Option<(&str, u64)> {
    let status = WorkItemStatus::from_stored(text(row, "status"))?;
    let conversation = text(row, WORK_ITEM_CONVERSATION);
    let ended = status.is_terminal() && !conversation.is_empty();
    let end = seconds_to_ms(row.get("completed_at").and_then(Value::as_f64));
    ended.then_some((conversation, end))
}

/// The end of the lease that a stored row names.
pub fn lease_end_ms(row: &Map<String, Value>) -> Option<u64> {
    let seconds = row.get("lease_expires_at").and_then(Value::as_f64)?;
    Some(seconds_to_ms(Some(seconds)))
}

fn text<'a>(row: &'a Map<String, Value>, key: &str) -> &'a str {
    row.get(key).and_then(Value::as_str).unwrap_or("")
}

/// Stored timestamps are float seconds; the view answers integer milliseconds.
fn seconds_to_ms(seconds: Option<f64>) -> u64 {
    // `as` saturates: a missing, negative or NaN timestamp reads as 0.
    (seconds.unwrap_or(0.0) * 1000.0).round() as u64
}

/// One page of `ListWorkItems`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemPage {
    pub items: Vec<WorkItemView>,
    /// `Some` exactly when more items of this listing follow; hand it back
    /// unmodified to continue.
    pub next_cursor: Option<String>,
}

/// `GetWorkItemOutcome`: a terminal WorkItem and the provenance its commit
/// bound (graph-os MEDULLA-3). `outcome` is the OutcomeEvaluation receipt's stored
/// properties, verified against the digest the commit recorded -- `None` when
/// the bundle committed without one (a `degraded` outcome).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemOutcomeView {
    pub work_item: WorkItemView,
    pub trace_ref: String,
    pub tool_call_refs: Vec<String>,
    pub outcome_ref: String,
    pub outcome: Option<Map<String, Value>>,
    #[serde(default)]
    pub terminal_event: TerminalEventRead,
}

/// Safe readback of one committed terminal event, never worker authority. The tag
/// `availability` says whether the event can be read back; a read never changes it, so
/// it is not a lifecycle (MEDULLA-DURABLE-KERNEL-R875.3).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "availability", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TerminalEventRead {
    Unavailable { reason: TerminalEventUnavailable },
    Available(Box<CommittedTerminalEvent>),
}

/// Durable terminal event identity projected without worker authority.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CommittedTerminalEvent {
    pub tenant: String,
    pub scope: medulla_mutation_types::mutation_scope::MutationScopeIdentity,
    pub batch_id: String,
    pub commit_sequence: u64,
    pub ordinal: u32,
    pub run_id: String,
    pub kind: String,
    pub outcome: String,
    pub result_ref: Option<String>,
    pub payload_digest: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum TerminalEventUnavailable {
    LegacyUnbound,
}

impl Default for TerminalEventRead {
    fn default() -> Self {
        Self::Unavailable {
            reason: TerminalEventUnavailable::LegacyUnbound,
        }
    }
}

/// The provenance references a native terminal commit bound to a WorkItem row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommittedOutcomeRefs {
    pub trace_ref: String,
    pub tool_call_refs: Vec<String>,
    pub outcome_ref: String,
    /// SHA-256 of the OutcomeEvaluation receipt's stored properties, when the
    /// bundle carried that receipt.
    pub outcome_digest: Option<String>,
}

impl CommittedOutcomeRefs {
    /// The references on `row`, `None` when it carries no committed bundle.
    pub fn from_row(row: &Map<String, Value>) -> Option<Self> {
        let outcome_ref = row.get(WORK_ITEM_OUTCOME_REF)?.as_str()?.to_string();
        let tool_call_refs = row
            .get(WORK_ITEM_TOOL_CALL_REFS)
            .and_then(Value::as_array)
            .map(|refs| {
                refs.iter()
                    .filter_map(Value::as_str)
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        Some(Self {
            trace_ref: text(row, WORK_ITEM_TRACE_REF).to_string(),
            tool_call_refs,
            outcome_ref,
            outcome_digest: row
                .get(WORK_ITEM_OUTCOME_DIGEST)
                .and_then(Value::as_str)
                .map(str::to_string),
        })
    }
}

/// Default page size of `ListWorkItemTransitions` (MEDULLA-DURABLE-KERNEL-R028.2.1).
pub const DEFAULT_TRANSITION_PAGE: u32 = 100;
/// Most entries one `ListWorkItemTransitions` page may return.
pub const MAX_TRANSITION_PAGE: u32 = 200;

/// One state transition of a WorkItem, as the transition ledger stores it
/// (MEDULLA-DURABLE-KERNEL-R028.2.1). `state` is the row's status after the write, `at_ms` the
/// row's `updated_at` seconds times 1 000, `revision` the row's `row_revision` after the write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemTransitionEntry {
    pub state: WorkItemStatus,
    pub at_ms: u64,
    pub revision: u64,
}

/// One page of a WorkItem's transition ledger, in ascending `lifecycle_revision` (commit order).
/// `next_cursor` is the decimal `lifecycle_revision` of the last entry when more exist.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WorkItemTransitionPage {
    pub entries: Vec<WorkItemTransitionEntry>,
    pub next_cursor: Option<String>,
}

/// Validate a `ListWorkItemTransitions` request's own fields and decode its cursor: the
/// `lifecycle_revision` the page starts strictly after (`None` starts at the first entry).
pub fn validate_work_item_transitions(
    tenant: &str,
    work_item_id: &str,
    cursor: Option<&str>,
    limit: u32,
) -> Result<Option<u64>, String> {
    validate_work_item_get(tenant, work_item_id)?;
    if limit == 0 || limit > MAX_TRANSITION_PAGE {
        return Err(format!(
            "INVALID_PARAMS: ListWorkItemTransitions limit must be 1..={MAX_TRANSITION_PAGE}"
        ));
    }
    cursor
        .map(|text| {
            text.parse::<u64>().map_err(|_| {
                "INVALID_PARAMS: ListWorkItemTransitions cursor is malformed".to_string()
            })
        })
        .transpose()
}

/// Validate a `GetWorkItem` request's own fields.
pub fn validate_work_item_get(tenant: &str, work_item_id: &str) -> Result<(), String> {
    bounded("tenant", tenant, MAX_WORK_ITEM_ID_BYTES)?;
    bounded("work_item_id", work_item_id, MAX_WORK_ITEM_ID_BYTES)
}

/// A `ListWorkItems` request, assembled from the method's wire fields.
#[derive(Debug, Clone, PartialEq)]
pub struct WorkItemListRequest {
    pub tenant: String,
    pub cursor: Option<String>,
    pub limit: u32,
    pub kind: Option<String>,
    pub metadata_match: Option<Map<String, Value>>,
    /// Keep only the items this principal submitted.
    pub submitter: Option<String>,
    /// Keep only the items in one of these states; empty is every state.
    pub states: Vec<String>,
    /// Keep only the items whose lease ended before this time.
    pub lease_ended_before_ms: Option<u64>,
    /// The ended items of this conversation, newest first.
    pub conversation_id: Option<String>,
    pub extras: WorkItemExtras,
    pub reader: WorkItemReader,
}

impl WorkItemListRequest {
    pub fn validate(&self) -> Result<(), String> {
        bounded("tenant", &self.tenant, MAX_WORK_ITEM_ID_BYTES)?;
        if let Some(kind) = &self.kind {
            bounded("kind", kind, MAX_SUBMIT_REF_BYTES)?;
        }
        if let Some(submitter) = &self.submitter {
            bounded("submitter", submitter, MAX_SUBMIT_REF_BYTES)?;
        }
        let named = |state: &String| WorkItemStatus::from_stored(state).is_some();
        if self.states.len() > STORED_STATUS.len() || !self.states.iter().all(named) {
            return Err(
                "INVALID_ARGUMENT: ListWorkItems states holds a name of no state, or too many"
                    .to_string(),
            );
        }
        self.validate_conversation()?;
        validate_pair_filter("ListWorkItems metadata_match", self.metadata_match.as_ref())?;
        if self.limit == 0 || self.limit > MAX_WORK_ITEM_LIST_LIMIT {
            return Err(format!(
                "ListWorkItems limit must be 1..={MAX_WORK_ITEM_LIST_LIMIT}"
            ));
        }
        Ok(())
    }

    /// A page of a conversation has the ended items, so nothing that only an open one has goes
    /// with it.
    fn validate_conversation(&self) -> Result<(), String> {
        let Some(id) = &self.conversation_id else {
            return Ok(());
        };
        let ended = |state: &String| {
            WorkItemStatus::from_stored(state).is_some_and(WorkItemStatus::is_terminal)
        };
        if !crate::native_control::is_conversation_id(id) {
            return Err("INVALID_ARGUMENT: ListWorkItems conversation_id is no id".to_string());
        }
        if self.lease_ended_before_ms.is_some() || !self.states.iter().all(ended) {
            return Err(
                "INVALID_ARGUMENT: ListWorkItems lists the ended items of a conversation, and \
                 the request names a lease or an open state"
                    .to_string(),
            );
        }
        Ok(())
    }

    /// Whether one item, as the reader sees it, passes the kind, submitter and metadata
    /// filters. A filter on a field the reader does not see never matches.
    pub fn admits(&self, view: &WorkItemView) -> bool {
        let kind_ok = self.kind.as_deref().is_none_or(|kind| view.kind == kind);
        let submitter_ok = self.submitter.as_deref().is_none_or(|principal| {
            view.submitter
                .as_ref()
                .is_some_and(|submitter| submitter.principal == principal)
        });
        let state_ok =
            self.states.is_empty() || self.states.iter().any(|s| s == view.status.as_stored());
        let lease_ok = self
            .lease_ended_before_ms
            .is_none_or(|before| view.lease_expires_at_ms.is_some_and(|end| end < before));
        kind_ok
            && submitter_ok
            && state_ok
            && lease_ok
            && matches_pairs(self.metadata_match.as_ref(), &view.metadata)
    }

    /// The row key a cursor resumes strictly after, refused by name when it
    /// was minted for another tenant or is malformed.
    pub fn resume_after(&self) -> Result<Option<String>, String> {
        self.cursor
            .as_deref()
            .map(|cursor| {
                let is_position = match self.conversation_id {
                    Some(_) => is_ended_position,
                    None => is_row_key,
                };
                WORK_ITEM_LIST_CURSOR.decode(&self.tenant, cursor, is_position)
            })
            .transpose()
    }
}

/// A place in the ended items of a conversation: the time of the end and the id.
fn is_ended_position(position: &str) -> bool {
    position.split_once('\0').is_some_and(|(end, id)| {
        end.len() == 16 && end.bytes().all(|b| b.is_ascii_hexdigit()) && !id.is_empty()
    })
}

fn is_row_key(key: &str) -> bool {
    !key.is_empty()
}

fn bounded(field: &str, value: &str, max_bytes: usize) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > max_bytes {
        return Err(format!("WorkItem read {field} is outside native bounds"));
    }
    Ok(())
}

impl KeysetListing for WorkItemListRequest {
    type Item = WorkItemView;
    const CURSOR: CursorFamily = WORK_ITEM_LIST_CURSOR;

    medulla_types::keyset_tenant_limit_methods!(self);

    /// A filter on a field that only the content of an item shows can match only the items whose
    /// content the reader sees, so a person's own items are the scope of it.
    fn scope(&self) -> ListScope<'_> {
        let by_content = self.submitter.is_some()
            || self.metadata_match.is_some()
            || self.conversation_id.is_some();
        let own = (by_content && !self.reader.all_items)
            .then_some(self.reader.submitter.principal.as_str());
        ListScope {
            node_type: "WorkItem",
            tenant: &self.tenant,
            kind: self.kind.as_deref(),
            state_words: self.states.clone(),
            lease_ended_before_ms: self.lease_ended_before_ms,
            conversation: self.conversation_id.as_deref(),
            owner: own.or(self.submitter.as_deref()),
        }
    }

    fn select(
        &self,
        row_id: &str,
        row: &Map<String, Value>,
    ) -> Result<Option<WorkItemView>, String> {
        let view = WorkItemView::from_tenant_row(row_id, row, &self.tenant)?;
        // What conversation an item belongs to is its content.
        let of_conversation = |view: &WorkItemView| {
            self.conversation_id.as_deref().is_none_or(|id| {
                text(row, WORK_ITEM_CONVERSATION) == id
                    && self.reader.sees_content(view.submitter.as_ref())
            })
        };
        Ok(view
            .filter(of_conversation)
            .and_then(|view| self.reader.sight(view))
            .filter(|view| self.admits(view))
            .map(|view| view.disclosed(self.extras)))
    }
}

impl From<KeysetPage<WorkItemView>> for WorkItemPage {
    fn from(page: KeysetPage<WorkItemView>) -> Self {
        Self {
            items: page.items,
            next_cursor: page.next_cursor,
        }
    }
}

#[cfg(test)]
mod tests;
