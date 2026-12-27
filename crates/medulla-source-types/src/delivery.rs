//! Delivery records (MEDULLA-SDLC-R019.2).
//!
//! A delivery is one governed attempt to land a slice of requirement rows. It
//! carries its mandate, the runs assigned to it, the proposals it opened or
//! follows and how it ended. Every closed set is a serde enum, so an unknown
//! value never decodes; [`decode_delivery`] maps that to the stable refusal
//! `DELIVERY_RECORD_INVALID`. Every record carries `schema_version`.

use medulla_types_contract::refusal_code::RefusalCode;
use medulla_types_contract::transition_refused::{
    transition, Edge, MachineDef, MachineEvent, MachineState, TransitionRefused,
};
use serde::{Deserialize, Serialize};

/// The schema version every delivery record carries.
pub const DELIVERY_SCHEMA_VERSION: u32 = 1;

/// The refusal code for a delivery record that does not decode.
pub const DELIVERY_RECORD_INVALID: &str = "DELIVERY_RECORD_INVALID";

/// The refusal code for a report naming an assignment the delivery does not hold (R019.7).
pub const ASSIGNMENT_UNKNOWN: &str = "ASSIGNMENT_UNKNOWN";

/// The refusal code for a report on an assignment that already ended (R019.7).
pub const ASSIGNMENT_ENDED: &str = "ASSIGNMENT_ENDED";

/// The refusal code for a `ready` report without evidence a verdict backs (R019.7).
pub const REPORT_EVIDENCE_MISSING: &str = "REPORT_EVIDENCE_MISSING";

/// The refusal code for a question longer than [`QUESTION_MAX_CHARS`] (R019.8).
pub const QUESTION_TOO_LONG: &str = "QUESTION_TOO_LONG";

/// The longest question a delivery holds, in characters.
pub const QUESTION_MAX_CHARS: usize = 600;

/// No registered connector provides the feedback event (R019.5).
pub const FEEDBACK_SOURCE_UNKNOWN: &str = "FEEDBACK_SOURCE_UNKNOWN";

/// The feedback event names a proposal the engine does not hold (R019.5).
pub const FEEDBACK_PROPOSAL_UNKNOWN: &str = "FEEDBACK_PROPOSAL_UNKNOWN";

/// The feedback event is blank in a required field (R019.5).
pub const FEEDBACK_EVENT_INVALID: &str = "FEEDBACK_EVENT_INVALID";

/// A resume of an ended delivery failed a fact of its mandate (R019.6).
pub const MANDATE_REVOKED: &str = "MANDATE_REVOKED";

/// Arming needs an owner approval record and there is none (R019.10).
pub const ARMING_APPROVAL_MISSING: &str = "ARMING_APPROVAL_MISSING";

/// The owner approval names another commit than the head (R019.10).
pub const ARMING_HEAD_MISMATCH: &str = "ARMING_HEAD_MISMATCH";

/// A delivery id names no delivery of the caller's tenant (R019.14). Non-disclosing: another
/// tenant's delivery refuses the same way.
pub const DELIVERY_NOT_FOUND: &str = "DELIVERY_NOT_FOUND";

/// A person's answer is blank, over [`ANSWER_MAX_CHARS`] or names a delivery that is not waiting.
pub const ANSWER_INVALID: &str = "ANSWER_INVALID";

/// The delivery has no open question to answer (R019.17).
pub const DELIVERY_NO_QUESTION: &str = "DELIVERY_NO_QUESTION";

/// The longest answer a person may give to a delivery question, in characters.
pub const ANSWER_MAX_CHARS: usize = 2000;

/// Every refusal code of the delivery records.
pub const REFUSALS: &[RefusalCode] = &[
    RefusalCode::new(DELIVERY_NOT_FOUND),
    RefusalCode::new(MANDATE_REVOKED),
    RefusalCode::new(ARMING_APPROVAL_MISSING),
    RefusalCode::new(ARMING_HEAD_MISMATCH),
    RefusalCode::new(FEEDBACK_SOURCE_UNKNOWN),
    RefusalCode::new(FEEDBACK_PROPOSAL_UNKNOWN),
    RefusalCode::new(FEEDBACK_EVENT_INVALID),
    RefusalCode::new(DELIVERY_RECORD_INVALID),
    RefusalCode::new(ASSIGNMENT_UNKNOWN),
    RefusalCode::new(ASSIGNMENT_ENDED),
    RefusalCode::new(REPORT_EVIDENCE_MISSING),
    RefusalCode::new(QUESTION_TOO_LONG),
    RefusalCode::new(ANSWER_INVALID),
    RefusalCode::new(DELIVERY_NO_QUESTION),
];

/// How strongly the delivery was mandated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum MandateStrength {
    Explicit,
    Inferred,
}

/// Lifecycle state of one assignment: pending -> running -> ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum AssignmentState {
    Pending,
    Running,
    Ended,
}

/// An event of `DeliveryAssignmentMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum AssignmentEvent {
    /// The run of the assignment sent its first report.
    Start,
    /// The delivery ended, or the lease of the run expired.
    End,
}

impl MachineState for AssignmentState {
    fn stored(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Running => "running",
            Self::Ended => "ended",
        }
    }
}

impl MachineEvent for AssignmentEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Start => "Start",
            Self::End => "End",
        }
    }
}

/// `DeliveryAssignmentMachine`: the closed edge table. Every other pair is refused.
pub static DELIVERY_ASSIGNMENT_MACHINE: MachineDef<AssignmentState, AssignmentEvent, &'static str> =
    MachineDef {
        name: "DeliveryAssignmentMachine",
        states: &[
            AssignmentState::Pending,
            AssignmentState::Running,
            AssignmentState::Ended,
        ],
        initial: AssignmentState::Pending,
        terminals: &[AssignmentState::Ended],
        events: &[AssignmentEvent::Start, AssignmentEvent::End],
        guards: &[],
        edges: &[
            Edge {
                id: "DA01",
                from: AssignmentState::Pending,
                event: AssignmentEvent::Start,
                guard: None,
                to: AssignmentState::Running,
            },
            Edge {
                id: "DA02",
                from: AssignmentState::Pending,
                event: AssignmentEvent::End,
                guard: None,
                to: AssignmentState::Ended,
            },
            Edge {
                id: "DA03",
                from: AssignmentState::Running,
                event: AssignmentEvent::End,
                guard: None,
                to: AssignmentState::Ended,
            },
        ],
    };

impl AssignmentState {
    /// The one transition function of `DeliveryAssignmentMachine`.
    pub fn apply(self, event: AssignmentEvent) -> Result<Self, TransitionRefused> {
        transition(&DELIVERY_ASSIGNMENT_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }
}

/// The last report state an assignment declared.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeliveryReportState {
    Progress,
    Waiting,
    Ready,
    Blocked,
    Failed,
    Dropped,
}

/// The latest report of one assignment (R019.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct AssignmentReport {
    pub state: DeliveryReportState,
    pub summary: String,
    pub proposal: Option<String>,
    pub evidence: Vec<String>,
    pub seq: u64,
}

/// Who produced a delivery input.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum InputSource {
    Person,
    Automation,
}

/// One feedback input a delivery received (R019.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryInput {
    pub event_id: String,
    pub kind: FeedbackKind,
    pub source: InputSource,
    pub seq: u64,
    /// What the input names, when the kind needs it (`policy-changed`: the changed fact).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

/// The one open question of a delivery (R019.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryQuestion {
    pub text: String,
    /// The `event_id` of the input that raised the question, when one did.
    pub raised_by: Option<String>,
    pub seq: u64,
}

/// The state of one proposal a delivery opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Open,
    Merged,
    Closed,
}

/// An event of `DeliveryProposalMachine`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ProposalEvent {
    Merged,
    Closed,
    Reopened,
}

impl MachineState for ProposalState {
    fn stored(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Merged => "merged",
            Self::Closed => "closed",
        }
    }
}

impl MachineEvent for ProposalEvent {
    fn name(self) -> &'static str {
        match self {
            Self::Merged => "Merged",
            Self::Closed => "Closed",
            Self::Reopened => "Reopened",
        }
    }
}

/// `DeliveryProposalMachine`: the closed edge table. Every other pair is refused.
pub static DELIVERY_PROPOSAL_MACHINE: MachineDef<ProposalState, ProposalEvent, &'static str> =
    MachineDef {
        name: "DeliveryProposalMachine",
        states: &[
            ProposalState::Open,
            ProposalState::Merged,
            ProposalState::Closed,
        ],
        initial: ProposalState::Open,
        terminals: &[ProposalState::Merged],
        events: &[
            ProposalEvent::Merged,
            ProposalEvent::Closed,
            ProposalEvent::Reopened,
        ],
        guards: &[],
        edges: &[
            Edge {
                id: "DP01",
                from: ProposalState::Open,
                event: ProposalEvent::Merged,
                guard: None,
                to: ProposalState::Merged,
            },
            Edge {
                id: "DP02",
                from: ProposalState::Open,
                event: ProposalEvent::Closed,
                guard: None,
                to: ProposalState::Closed,
            },
            Edge {
                id: "DP03",
                from: ProposalState::Closed,
                event: ProposalEvent::Reopened,
                guard: None,
                to: ProposalState::Open,
            },
        ],
    };

impl ProposalState {
    /// The one transition function of `DeliveryProposalMachine`.
    pub fn apply(self, event: ProposalEvent) -> Result<Self, TransitionRefused> {
        transition(&DELIVERY_PROPOSAL_MACHINE, self, event, |_| false).map(|edge| edge.to)
    }
}

/// One proposal a delivery opened and its state.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryProposal {
    pub id: String,
    pub state: ProposalState,
}

/// The stage of a delivery, derived on each read and never stored (R019.7).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DeliveryStage {
    #[serde(rename = "ended")]
    Ended,
    #[serde(rename = "person/answer")]
    PersonAnswer,
    #[serde(rename = "person/review")]
    PersonReview,
    #[serde(rename = "person/blocked")]
    PersonBlocked,
    #[serde(rename = "person/failed")]
    PersonFailed,
    #[serde(rename = "working/queued")]
    WorkingQueued,
    #[serde(rename = "idle")]
    Idle,
    #[serde(rename = "working")]
    Working,
}

impl DeliveryStage {
    /// The wire name of the stage.
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Ended => "ended",
            Self::PersonAnswer => "person/answer",
            Self::PersonReview => "person/review",
            Self::PersonBlocked => "person/blocked",
            Self::PersonFailed => "person/failed",
            Self::WorkingQueued => "working/queued",
            Self::Idle => "idle",
            Self::Working => "working",
        }
    }
}

/// One report an agent writes to a delivery through `DeliveryReport` (R019.7).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryReportWrite {
    pub delivery_id: String,
    pub assignment_id: String,
    pub state: DeliveryReportState,
    pub summary: String,
    pub proposal: Option<String>,
    pub question: Option<String>,
    pub evidence: Vec<String>,
}

/// A refused report write.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum DeliveryReportRefusal {
    /// The assignment ID names no assignment of the delivery.
    #[error("ASSIGNMENT_UNKNOWN: {0}")]
    AssignmentUnknown(String),
    /// The assignment already ended.
    #[error("ASSIGNMENT_ENDED: {0}")]
    AssignmentEnded(String),
    /// A `ready` report without evidence a known verdict backs.
    #[error("REPORT_EVIDENCE_MISSING: {0}")]
    EvidenceMissing(String),
    /// The question is longer than [`QUESTION_MAX_CHARS`] characters.
    #[error("QUESTION_TOO_LONG: {0} characters")]
    QuestionTooLong(usize),
}

impl DeliveryReportRefusal {
    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::AssignmentUnknown(_) => ASSIGNMENT_UNKNOWN,
            Self::AssignmentEnded(_) => ASSIGNMENT_ENDED,
            Self::EvidenceMissing(_) => REPORT_EVIDENCE_MISSING,
            Self::QuestionTooLong(_) => QUESTION_TOO_LONG,
        }
    }
}

impl Delivery {
    /// Take the next sequence number: add one to `seq` and return the new value.
    pub fn next_seq(&mut self) -> u64 {
        self.seq += 1;
        self.seq
    }
}

/// How a delivery ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum DeliveryOutcome {
    Completed,
    Merged,
    Closed,
    Dropped,
    Stopped,
}

/// Feedback event kinds; mirrors `ScmFeedbackEvent.kind` of SCION-SCM-R003.1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum FeedbackKind {
    CheckChanged,
    ReviewSubmitted,
    ReviewComment,
    ConversationComment,
    ProposalMerged,
    ProposalClosed,
    ProposalReopened,
    HeadPushed,
    /// A fact of the mandate changed under a live delivery (R019.6); the input's `detail`
    /// names the fact.
    PolicyChanged,
}

/// One source-control feedback event as the delivery feedback route reads it (R019.5): the
/// provider event id the engine dedups by, the connector that provided it, what happened, who
/// caused it, the proposal it concerns and whether a check it reports failed.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ScmFeedbackEvent {
    pub event_id: String,
    pub connector: String,
    pub kind: FeedbackKind,
    pub source: InputSource,
    pub proposal_id: String,
    /// True for a `check_changed` event whose check failed.
    #[serde(default)]
    pub failed: bool,
    pub summary: String,
    pub observed_at: i64,
    /// The principal arbora mapped the code-host actor to, set only when that principal holds
    /// `source:write` on the repository (MEDULLA-SDLC-R019.6); absent otherwise. A resume of an
    /// ended delivery reads it as the actor's write admission.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub admitted_principal: Option<String>,
}

/// A refused feedback event.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum FeedbackRefusal {
    /// No registered connector provides the event.
    #[error("FEEDBACK_SOURCE_UNKNOWN: {0}")]
    SourceUnknown(String),
    /// The proposal is not one the engine holds.
    #[error("FEEDBACK_PROPOSAL_UNKNOWN: {0}")]
    ProposalUnknown(String),
    /// A required field is blank.
    #[error("FEEDBACK_EVENT_INVALID: {0}")]
    EventInvalid(String),
}

impl FeedbackRefusal {
    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::SourceUnknown(_) => FEEDBACK_SOURCE_UNKNOWN,
            Self::ProposalUnknown(_) => FEEDBACK_PROPOSAL_UNKNOWN,
            Self::EventInvalid(_) => FEEDBACK_EVENT_INVALID,
        }
    }
}

/// The merge-arming verdict for a proposal.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ArmingVerdict {
    Arm,
    Disarm,
    Hold,
}

/// Who mandated the delivery, on what basis, and over which rows.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryMandate {
    pub schema_version: u32,
    pub strength: MandateStrength,
    pub basis: String,
    pub policy_version: String,
    pub actor: String,
    pub scope_rows: Vec<String>,
    /// The project mode the delivery was opened under (MEDULLA-SDLC-R012.8, R019.3).
    pub project_mode: crate::lifecycle::ProjectMode,
}

/// One run assigned to a delivery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryAssignment {
    pub schema_version: u32,
    pub id: String,
    pub run_trace_id: String,
    pub state: AssignmentState,
    pub report: Option<AssignmentReport>,
    pub started_at: Option<i64>,
    pub ended_at: Option<i64>,
    pub ended_reason: Option<String>,
    /// Set on an assignment that replaces one a restart ended (R019.13).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recovery: Option<RecoveryNote>,
}

/// Whether an outside effect a lost assignment recorded has a receipt (R019.13).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReceiptState {
    Confirmed,
    /// No receipt: the new assignment must reconcile it before a retry.
    Uncertain,
}

/// One outside effect named in a recovery note.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecoveredEffect {
    pub description: String,
    pub receipt: ReceiptState,
}

/// What a new assignment inherits from the one a restart ended (R019.13).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct RecoveryNote {
    /// The id of the assignment this one replaces.
    pub replaces: String,
    /// The outside effects the old assignment recorded.
    pub effects: Vec<RecoveredEffect>,
    /// The sequence numbers of the inputs the old assignment had not read.
    pub moved_inputs: Vec<u64>,
}

/// The delivery record.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct Delivery {
    pub schema_version: u32,
    pub id: String,
    pub tenant: String,
    pub repo: String,
    pub slice_root: String,
    pub scope_rows: Vec<String>,
    pub mandate: DeliveryMandate,
    /// The last sequence number the delivery issued.
    pub seq: u64,
    pub proposals: Vec<DeliveryProposal>,
    pub follows: Vec<String>,
    pub assignments: Vec<DeliveryAssignment>,
    pub inputs: Vec<DeliveryInput>,
    pub attention: Option<DeliveryQuestion>,
    pub ended: Option<DeliveryOutcome>,
    pub created_at: i64,
}

/// A delivery record that does not decode.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("DELIVERY_RECORD_INVALID: {0}")]
pub struct DeliveryRecordInvalid(pub String);

impl DeliveryRecordInvalid {
    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        DELIVERY_RECORD_INVALID
    }
}

/// Decode a delivery record, refusing an unknown value or a wrong schema version.
pub fn decode_delivery(value: serde_json::Value) -> Result<Delivery, DeliveryRecordInvalid> {
    let delivery: Delivery =
        serde_json::from_value(value).map_err(|e| DeliveryRecordInvalid(e.to_string()))?;
    let versions = std::iter::once(delivery.schema_version)
        .chain(std::iter::once(delivery.mandate.schema_version))
        .chain(delivery.assignments.iter().map(|a| a.schema_version));
    for version in versions {
        if version != DELIVERY_SCHEMA_VERSION {
            return Err(DeliveryRecordInvalid(format!("schema_version {version}")));
        }
    }
    Ok(delivery)
}

/// The facts a resume of an ended delivery is checked against (R019.6).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MandateFacts {
    /// The mode of the codebase now.
    pub mode: crate::lifecycle::ProjectMode,
    /// Whether every scope row is still open (none is verified).
    pub rows_open: bool,
    /// Whether the actor still holds `source:write` on the repository, as the admission
    /// stamped on the event.
    pub actor_can_write: bool,
    /// The policy version now.
    pub policy_version: String,
}

/// A refused resume.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
#[error("MANDATE_REVOKED: {0}")]
pub struct MandateRevoked(pub String);

impl MandateRevoked {
    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        MANDATE_REVOKED
    }
}

/// Who produced a review (R019.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum ReviewerKind {
    Automated,
    Person,
}

/// One stored `:Review` record as the round budget reads it (R019.9).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ReviewRecord {
    pub proposal_id: String,
    pub reviewer: String,
    pub reviewer_kind: ReviewerKind,
    /// The distinct automated review run that produced the review.
    pub run_key: String,
}

/// Whether an automated review is still addressed (R019.9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(rename_all = "snake_case")]
pub enum RoundVerdict {
    Address,
    StopAddressing,
}

/// The facts a merge-arming verdict reads (R019.10).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct ArmingFacts {
    /// The delivery opened the proposal.
    pub delivery_opened_proposal: bool,
    /// Every required gate verdict (MEDULLA-SCM-R008) passed for the head changeset.
    pub gates_passed: bool,
    /// The required check passed on the head commit.
    pub check_passed: bool,
    /// The head commit digest now.
    pub head_commit: String,
    /// The head commit digest the last review and gate verdicts saw; a different value means
    /// the head moved.
    pub reviewed_head: String,
    /// The agent whose ingest brings the approvals, as the landing policy names it.
    pub approval_source: Option<String>,
    /// The head commit digest the owner approval record names, when one exists.
    pub approval_commit: Option<String>,
    /// A review requests changes.
    pub changes_requested: bool,
    /// The changed lines of the proposal.
    pub changed_lines: u64,
    /// The knob `sdlc.delivery.arm_max_changed_lines`.
    pub max_changed_lines: u64,
}

/// A refused arming verdict.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ArmingRefusal {
    /// No owner approval record exists.
    #[error("ARMING_APPROVAL_MISSING: {0}")]
    ApprovalMissing(String),
    /// The approval names another commit than the head.
    #[error("ARMING_HEAD_MISMATCH: {0}")]
    HeadMismatch(String),
}

impl ArmingRefusal {
    /// The stable refusal code.
    pub fn code(&self) -> &'static str {
        match self {
            Self::ApprovalMissing(_) => ARMING_APPROVAL_MISSING,
            Self::HeadMismatch(_) => ARMING_HEAD_MISMATCH,
        }
    }
}

/// The node type of a stored delivery (R019.14).
pub const DELIVERY_TYPE: &str = "Delivery";

/// The property of a delivery node that holds the canonical JSON of the record.
pub const DELIVERY_RECORD_PROPERTY: &str = "delivery_record";

/// What an unprompted slice recorded in place of a run (R019.4).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct WouldDispatch {
    pub slice_root: String,
    pub rows: Vec<String>,
    pub evidence_digests: Vec<String>,
    pub dispatch_decision_id: String,
    pub mode: crate::lifecycle::ProjectMode,
}

/// `DeliveryOpen`: the slice a dispatch opens one delivery for (R019.3, R019.4). The actor,
/// the project mode, the tenant and the clock come from the engine, never the request.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryOpenRequest {
    pub repo: String,
    pub slice_root: String,
    pub scope_rows: Vec<String>,
    pub dispatch_decision_id: String,
    pub policy_version: String,
    pub origin: crate::lifecycle::ProposalOrigin,
    /// The run trace id arbora minted for the first assignment.
    pub run_trace_id: String,
    #[serde(default)]
    pub evidence_digests: Vec<String>,
}

/// The answer of `DeliveryOpen`: the delivery, or the recorded `would_dispatch`.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryOpenAnswer {
    pub delivery: Option<Delivery>,
    pub would_dispatch: Option<WouldDispatch>,
    /// The key was seen before and the first delivery is returned unchanged.
    pub reopened: bool,
}

/// The receipt of `DeliveryFeedback` (R019.5).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryFeedbackReceipt {
    pub duplicate: bool,
    pub delivered_to: Vec<String>,
    pub resumed: Vec<String>,
    pub defect_filed: bool,
}

/// A delivery with its derived stage (R019.7); the stage is computed on each read.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryAnswer {
    pub delivery: Delivery,
    pub stage: DeliveryStage,
}

/// `DeliveryStatus` and `DeliveryStop` name one delivery.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryRef {
    pub delivery_id: String,
}

/// `DeliveryRespond` (R019.17): a person's answer to the one open question of a delivery. The
/// answering principal is the verified caller, never a request field.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryRespondRequest {
    pub delivery_id: String,
    pub answer: String,
}

/// `DeliveryRetry`: a new pending assignment on a live delivery whose assignments all ended.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryRetryRequest {
    pub delivery_id: String,
    pub run_trace_id: String,
}

/// `DeliveryList`: the deliveries of the tenant, optionally of one repository.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryListRequest {
    #[serde(default)]
    pub repo: Option<String>,
    /// The `next_cursor` of the previous page.
    #[serde(default)]
    pub cursor: Option<String>,
    /// How many entries the page holds, at most and without a word 500.
    #[serde(default)]
    pub limit: Option<u32>,
}

/// One row of the delivery list.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryListEntry {
    pub id: String,
    pub repo: String,
    pub slice_root: String,
    pub stage: DeliveryStage,
    pub ended: Option<DeliveryOutcome>,
}

/// The answer of `DeliveryList`, ordered by delivery id.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
#[serde(deny_unknown_fields)]
pub struct DeliveryListAnswer {
    pub deliveries: Vec<DeliveryListEntry>,
    /// The cursor of the next page; there exactly when another entry follows.
    #[serde(default)]
    pub next_cursor: Option<String>,
}
