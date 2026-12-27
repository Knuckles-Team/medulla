//! `Method::DecisionLog`: the engine's own statistical decision log (EH-060,
//! EH-061, EH-012).
//!
//! `Decide` is evaluate-only. A caller that ACTS on a statistical record makes
//! it durable here: the commit re-derives the outcome from the record's stored
//! inputs (verify-replay) and reveals the exploration seed the record committed
//! to. Independent outcome evaluations then join the record by id, and the
//! outcome aggregate -- per option and question, and across questions -- is
//! read from the joined log with k-anonymous support gating. Fitting and
//! evaluation can read their labels from this log instead of a submitted
//! dataset.
//!
//! Visibility: a library-sourced record is visible tenant-wide (its inputs
//! are); a graph-sourced record is visible only to the principal that
//! committed it, the conservative end of "caller scope ∩ referenced-row
//! visibility" (§4.3), and every read filters by it.

use serde::{Deserialize, Serialize};

use super::super::jobs::RecordWindow;
use medulla_agent_types::agent_component::DecisionPolicyRef;
use medulla_agent_types::agent_guardrail::{GuardrailRule, RulePromotionVerdict};
use medulla_decision_policy_types::decision::statistical::dataset::OutcomeFidelity;
use medulla_decision_statistical_types::decision::numeric::QuantisedValue;
use medulla_decision_types::decision::statistical::StatisticalDecisionRecord;
use medulla_types::evidence_class::EvidenceClass;
use medulla_types_contract::contract::BoundedVec;

/// Format identity of a decision-log body.
pub const DECISION_LOG_SCHEMA_VERSION: u16 = 1;
/// Most joined rows one aggregate answers.
pub const MAX_AGGREGATE_ROWS: usize = 1_024;

/// Who may read a committed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "visibility", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RecordVisibility {
    /// Library-sourced: every principal of the tenant.
    Tenant,
    /// Graph-sourced: only the committing principal.
    Principal { principal: String },
}

/// One independent evaluation of a committed record's executed option.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionOutcomeEvaluation {
    pub record_id: String,
    pub evaluation_id: String,
    pub class: EvidenceClass,
    /// The agent the executed option ran as; the evaluator must not be it.
    pub selected_agent: String,
    pub lease_holder: String,
    pub fidelity: OutcomeFidelity,
    /// `None`: censored, neither success nor failure.
    #[serde(default)]
    pub success: Option<bool>,
    /// The model backbone and skill the evaluation ran under (R059.1.1). Absent
    /// evaluations never enter a transfer estimate; the field is omitted from
    /// the stored row when absent, so existing rows keep their bytes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub backbone: Option<medulla_decision_policy_types::decision::transfer::BackboneBinding>,
}

/// Who a committer names to evaluate its record (EH-395): ONE principal, or
/// the holders of ONE declared policy role.
///
/// A record visible only to its committer (a graph-sourced or declared one)
/// could otherwise never be judged independently. Naming an evaluator issues
/// a control lease of kind [`medulla_work_types_orchestration::control_lease::DECISION_EVALUATION_LEASE_KIND`]
/// that lets exactly that principal -- or any verified principal whose signed
/// request context carries `role`, other than the committer -- join
/// evaluations to exactly this record until it expires: it cannot read, list
/// or count the record, and nothing else widens. The evaluator is never the
/// committer. Exactly one of `principal` and `role` is set.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct NamedEvaluator {
    /// The evaluator's persistence id (`principal:sha256:<hex>` of its
    /// verified principal).
    #[serde(default)]
    pub principal: Option<String>,
    /// The declared policy role whose holders may evaluate (a role name of the
    /// signed request context, e.g. `decide-evaluator`).
    #[serde(default)]
    pub role: Option<String>,
    /// When the grant lapses; at most the control-lease span after commit.
    pub expires_at_ms: u64,
}

/// Where a compacted record's feature matrix lives: one engine-owned Blob
/// CAS body, pinned by its content digest.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct InputsBlob {
    /// `sha256:<hex>` of the canonical JSON of the original inline matrix.
    pub sha256: String,
    pub manifest_digest: String,
    pub holder_id: String,
    pub length: u64,
}

/// Where a logged record's bulky inputs are (EH-060). The record digest is
/// never recomputed: a compacted record's matrix is replaced by a blob pin,
/// and verification restores it from CAS before checking the digest.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(tag = "inputs", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum EntryInputs {
    /// The record carries its inputs inline.
    #[default]
    Inline,
    /// The matrix moved to Blob CAS; the entry pins it.
    Compacted {
        blob: InputsBlob,
        compacted_at_ms: u64,
    },
    /// The blob was released under the policy's `drop_blob_after`; the record
    /// digest stays attested, its inputs are gone.
    Retired {
        blob: InputsBlob,
        compacted_at_ms: u64,
        retired_at_ms: u64,
    },
}

/// A committed record with its log metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionLogEntry {
    pub schema_version: u16,
    pub record: Box<StatisticalDecisionRecord>,
    pub committed_by: String,
    pub committed_at_ms: u64,
    pub visibility: RecordVisibility,
    #[serde(default)]
    pub inputs: EntryInputs,
    /// The approval receipt the commit carried, when its policy required one
    /// (MEDULLA-DECISION-ENGINE-R019.100.2).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub approval: Option<medulla_decision_policy_types::decision::approval::RecordedApproval>,
}

/// Most entries one compaction call touches.
pub const MAX_COMPACT_PER_CALL: u32 = 256;

/// What one compaction call did.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionLogCompacted {
    pub compacted: u32,
    pub retired: u32,
    /// Graph-sourced entries deleted, with their joined evaluations, once
    /// their retirement age reached `retention.graph_summary_expire_after`
    /// (R066.4). Counted for the calling tenant only.
    #[serde(default)]
    pub expired: u32,
    /// Kept counts of outcomes that differed from the log and were corrected.
    #[serde(default)]
    pub recounted: u64,
    /// True when the per-call bound stopped the pass; call again.
    pub more: bool,
}

/// The outcome of verifying one logged record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "verification", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionLogVerification {
    /// The inputs (restored from CAS when compacted) reproduce the record
    /// digest and the decision replays.
    Verified { record_digest: String },
    /// `INPUTS_RETIRED`: the inputs were dropped under retention. The digest is
    /// still the attested one; nothing can be re-derived.
    InputsRetired {
        record_digest: String,
        blob_sha256: String,
    },
}

/// A stored evaluation and who recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StoredEvaluation {
    pub evaluation: DecisionOutcomeEvaluation,
    /// The verified principal that recorded it: the evaluator.
    pub producer: String,
    pub recorded_at_ms: u64,
}

/// Who resolved an abstention (EH-037, §6.4 "abstentions as labels").
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "resolver", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AbstentionResolver {
    /// The verified caller, a human, resolved it: a gold-label candidate
    /// (observation class).
    Human,
    /// A model proposed the option: a CLAIM with unknown propensity, never a
    /// calibration or off-policy label; at most a candidate for human review.
    Model {
        producer: String,
        #[serde(default)]
        prompt_digest: Option<String>,
    },
}

/// One resolution of a logged abstention: the option the escalation chose.
/// The option must be one the abstained record already held, so a
/// resolution can never introduce an option the decision did not have.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct AbstentionResolution {
    pub record_id: String,
    pub resolution_id: String,
    pub option_id: String,
    pub resolver: AbstentionResolver,
}

/// A stored resolution, its evidence class and who recorded it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct StoredResolution {
    pub resolution: AbstentionResolution,
    /// `Observation` for a human resolver, `Claim` for a model.
    pub class: EvidenceClass,
    /// The verified principal that recorded it.
    pub producer: String,
    pub recorded_at_ms: u64,
}

/// How a slate's outcome is split across its components (EH-523).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum SlateAttributionMethod {
    /// Exact Shapley values over the LOGGED sub-slates: every non-empty sub-slate of
    /// the target must itself have been assembled and evaluated at `min_support`, or the
    /// report is refused with `UNSUPPORTED_COALITION` (it is never interpolated).
    Shapley,
    /// The least-squares additive split over the logged sub-slates: this request IS the
    /// declared additive-reward assumption (DECIDE-LAYER §6.4), so the report is advisory.
    Additive,
}

/// Ask for the per-component split of one assembled slate's outcome (EH-523).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SlateAttributionRequest {
    /// The solved assembly's graph digest (`slate:<digest>` in the aggregate rows).
    pub graph_digest: String,
    pub method: SlateAttributionMethod,
}

/// Ask for the outcome aggregate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OutcomeAggregateRequest {
    pub tenant_id: String,
    /// `None` aggregates every question; rows then also carry the
    /// cross-question total per option.
    #[serde(default)]
    pub question_id: Option<String>,
    pub window: RecordWindow,
    /// Also split one slate's outcome across its components (EH-523).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution: Option<SlateAttributionRequest>,
    /// Also join the independent correction outcomes of one graph (R059, R702.8).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub corrections: Option<CorrectionLabelRequest>,
    /// Also report the robust transfer estimate of one skill (R059.1.1).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<medulla_decision_policy_types::decision::transfer::TransferRequest>,
}

/// Which correction outcomes an aggregate joins (MEDULLA-DECISION-ENGINE-R059). The labels are
/// read by the one read of `CorrectionOp::Outcomes` (R702.8) from `graph`, as the caller sees it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CorrectionLabelRequest {
    /// The graph holding the `CorrectionOutcome` nodes.
    pub graph: String,
    /// Narrow the join to one rule candidate.
    #[serde(default)]
    pub rule_id: Option<String>,
}

/// The independent correction outcomes of one rule candidate, as an aggregate reports them
/// (MEDULLA-DECISION-ENGINE-R059). `mean_value_micros` is the mean outcome value in millionths.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct CorrectionLabel {
    pub rule_id: String,
    pub task_class: String,
    /// Corrections tagged `independent` that yielded this candidate.
    pub independent: u64,
    pub mean_value_micros: u64,
}

/// One component's share of a slate's success rate.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ComponentContribution {
    pub slot: String,
    pub component_id: String,
    pub contribution: QuantisedValue,
}

/// The per-component split of one slate's success rate (EH-523). Evidence class is
/// always `claim`: an outcome is OBSERVED for the whole slate (EH-012); its split across
/// components is computed under an assumption and is advisory, never a label.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct SlateAttribution {
    pub graph_digest: String,
    pub method: SlateAttributionMethod,
    pub evidence_class: EvidenceClass,
    /// One per slot of the slate, in slot order; they sum to `grand`.
    pub components: BoundedVec<ComponentContribution, 64>,
    /// The whole slate's observed success rate.
    pub grand: QuantisedValue,
    /// Distinct sub-slates (at `min_support`) the split was computed from.
    pub observed_coalitions: u64,
    /// `sha256:` over the request, the observed coalition values and the kernel.
    pub digest: String,
}

/// Outcome counts per trace fidelity.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct FidelityCounts {
    pub full_step: u64,
    pub tool_calls: u64,
    pub final_output: u64,
    pub censored: u64,
}

/// One aggregate row: an option (or a whole assembly slate) under one
/// question and policy, or across every question when `question_id` is `None`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OptionAggregate {
    pub option_id: String,
    #[serde(default)]
    pub question_id: Option<String>,
    #[serde(default)]
    pub policy_digest: Option<String>,
    /// Independently evaluated, uncensored, at or above the fidelity floor.
    pub trials: u64,
    pub successes: u64,
    /// Evaluations refused as labels (self-reported, claims, below floor).
    pub refused: u64,
    pub by_fidelity: FidelityCounts,
    /// Pooled (Beta-Binomial, question -> option) success rate; present only
    /// at or above `min_support`.
    #[serde(default)]
    pub pooled_rate: Option<QuantisedValue>,
}

/// The joined outcome aggregate. Rows below `min_support` report no rate;
/// counts are k-anonymised by the same floor (reported as zero below it).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct OutcomeAggregate {
    pub schema_version: u16,
    pub min_support: u64,
    pub rows: BoundedVec<OptionAggregate, 1024>,
    /// The requested slate split (EH-523); absent when none was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub attribution: Option<SlateAttribution>,
    /// The requested robust transfer estimate (R059.1.1); absent when none was asked for.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub transfer: Option<medulla_decision_policy_types::decision::transfer::TransferEstimate>,
    /// Options with enough independent successes to become a skill (R059.2).
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub skill_candidates:
        BoundedVec<medulla_decision_policy_types::decision::transfer::SkillCandidateRow, 1024>,
    /// The independent correction outcomes per rule candidate, when the request asked for them
    /// (R059, R702.8); absent otherwise.
    #[serde(default, skip_serializing_if = "BoundedVec::is_empty")]
    pub correction_labels: BoundedVec<CorrectionLabel, 1024>,
}

/// The durable identity of a committed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionLogCommitted {
    pub schema_version: u16,
    pub record_id: String,
    /// The committed record's digest, after the seed reveal.
    pub record_digest: String,
    pub replayed: bool,
}

/// One decision-log operation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum DecisionLogOp {
    /// Make one statistical record durable, after verify-replay. The
    /// committer may name the one principal allowed to evaluate it
    /// ([`NamedEvaluator`]).
    Commit {
        record: Box<StatisticalDecisionRecord>,
        #[serde(default)]
        evaluator: Option<NamedEvaluator>,
        /// The approval the commit refers to, as `approve` answered it. Read when the
        /// record's pinned policy sets `approval_required` (MEDULLA-DECISION-ENGINE-R019.100.2).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        approval: Option<String>,
    },
    /// Approve one record or one tiered promotion, as the verified caller
    /// (MEDULLA-IDENTITY-R760.39). A person approves in a session of their own; the answer is
    /// the approval a later commit refers to.
    Approve {
        tenant_id: String,
        subject: medulla_decision_policy_types::decision::approval::ApprovalSubject,
    },
    /// Join one independent evaluation to a committed record.
    Evaluate {
        tenant_id: String,
        evaluation: DecisionOutcomeEvaluation,
    },
    /// Read one committed record.
    Get {
        tenant_id: String,
        record_id: String,
    },
    /// Read the outcome aggregate.
    Aggregate { request: OutcomeAggregateRequest },
    /// Apply the policy's retention to at most `limit` entries: compact the
    /// ones older than `compact_after_ms`, retire blobs older than
    /// `drop_blob_after_ms`. Idempotent.
    Compact {
        tenant_id: String,
        policy: DecisionPolicyRef,
        limit: u32,
        /// Also build the kept counts of outcomes again from the log.
        #[serde(default)]
        recount: bool,
    },
    /// Re-verify one logged record against its (possibly compacted) inputs.
    Verify {
        tenant_id: String,
        record_id: String,
    },
    /// Record how an escalation resolved one logged abstention (EH-037).
    Resolve {
        tenant_id: String,
        resolution: AbstentionResolution,
    },
    /// Record retrieval-learning evidence (EH-394..EH-397,
    /// [`super::retrieval::LearningWrite`]).
    Learn {
        tenant_id: String,
        write: super::retrieval::LearningWrite,
    },
    /// Promote a guardrail rule backed by stored abstention resolutions
    /// (MEDULLA-DECISION-ENGINE-R129.1): the rule is checked against the
    /// tenant's published invariants, then published as a `GuardrailRule`.
    PromoteRule {
        tenant_id: String,
        rule: GuardrailRule,
        resolution_ids: BoundedVec<String, 64>,
    },
    /// Propose a new version of a rule bound to the run output its correction came from
    /// (MEDULLA-DECISION-ENGINE-R129.100). The version stays `Proposed` until two distinct
    /// approvers approved it and the invariant gate passed.
    ProposeRule {
        tenant_id: String,
        rule: GuardrailRule,
        scope: String,
        source_output_digest: String,
        #[serde(default)]
        predecessor: Option<u64>,
    },
    /// One approval of a proposed version (MEDULLA-DECISION-ENGINE-R129.100). The caller is the
    /// approver; the second distinct approver activates the version.
    ApproveRule {
        tenant_id: String,
        rule_id: String,
        version: u64,
        source_output_digest: String,
    },
    /// Revoke the named active version of a rule, keeping its history
    /// (MEDULLA-DECISION-ENGINE-R129.100).
    RevokeRule {
        tenant_id: String,
        rule_id: String,
        version: u64,
    },
    /// Activate, replace or retire the policy of one repository behind a recorded review
    /// (MEDULLA-ORCH-VOCAB-R806). `source` is the repository and `receipt_digest` the review
    /// receipt recorded by `learn` `record_policy_review`.
    PolicyActivation {
        tenant_id: String,
        change: medulla_types::policy_document::PolicyChange,
        source: String,
        receipt_digest: String,
    },
    /// A write-back operation (MEDULLA-DECISION-ENGINE-R615.2, R615.3).
    /// Preflight and proposals compute only; queue, approve and release store
    /// the approval queue, so the class follows the computation.
    Writeback {
        tenant_id: String,
        computation: medulla_decision_program_types::decision::statistical::writeback::WritebackOp,
    },
    /// Commit one run record (MEDULLA-DECISION-ENGINE-R135.3): the engine
    /// compiles a successful run into a stored program keyed by task signature.
    RunRecord {
        tenant_id: String,
        record: medulla_decision_program_types::decision::program_store::RunRecord,
    },
    /// Record what one run observed of a designated entity and update its
    /// learned reward (MEDULLA-DECISION-ENGINE-R172.7.1). Exactly one of
    /// `success` and `reward_q32` is set; `policy` names the knob values the
    /// update reads.
    CapabilityOutcome {
        tenant_id: String,
        entity_id: String,
        #[serde(default)]
        success: Option<bool>,
        #[serde(default)]
        reward_q32: Option<i64>,
        decision_id: String,
        #[serde(default)]
        source_ids: BoundedVec<String, 64>,
        policy: DecisionPolicyRef,
    },
    /// Read the embedding space of the generation a logical graph resolves to,
    /// and the space a cycle of `model` would declare
    /// (MEDULLA-DECISION-ENGINE-R172.12.6). Reads the generation pointer; commits nothing.
    GenerationSpace {
        tenant_id: String,
        logical: String,
        #[serde(default)]
        model: Option<medulla_decision_types::decision::statistical::retrieval_generation::ModelRef>,
    },
    /// Read the caller's own write-back audit rows of one change set, in
    /// commit order (MEDULLA-DECISION-ENGINE-R615.5). Rows another owner
    /// wrote read as absent.
    WritebackAudit {
        tenant_id: String,
        change_set_id: String,
    },
    /// Read the latest committed continuation of one feedback loop the caller
    /// can see (MEDULLA-DECISION-ENGINE-R169.7). Reads the record index `Get`
    /// reads; writes nothing. A loop the caller sees no round of, whether it is
    /// unknown or another principal's, answers an absent continuation.
    FeedbackContinuation { tenant_id: String, loop_id: String },
    /// Store one harness adoption with its contrast and lesson
    /// (MEDULLA-DECISION-ENGINE-R803.8): the one write authority for
    /// `AdoptedHarness`, `HarnessContrast` and `HarnessLesson`.
    HarnessAdoption {
        tenant_id: String,
        write: HarnessAdoptionWrite,
    },
    /// Read the tenant's stored harness lessons that apply to a task class,
    /// deficiency and trajectory features, current as of a time
    /// (MEDULLA-DECISION-ENGINE-R803.8): the served form of the improvement
    /// library's lesson retrieval, ranked by confidence.
    HarnessLessons {
        tenant_id: String,
        query: HarnessLessonQuery,
    },
    /// Read one champion pointer (MEDULLA-DECISION-ENGINE-R805.13): the active
    /// revision of the subject `pointer_key` (`champion:<kind>:<ref>`) names,
    /// its parent and the decision that promoted it. A key with no active
    /// revision refuses `POINTER_NOT_FOUND`; the read writes nothing and
    /// stays inside the caller's tenant.
    Pointer {
        tenant_id: String,
        pointer_key: String,
    },
    /// An operator reviews a revision proposal (MEDULLA-DECISION-ENGINE-R805.15): `approve`
    /// publishes an `evaluated` revision and `veto` retires it, each through the revision
    /// machine, and one receipt keyed `review:<revision_id>:<digest>` is stored in the same
    /// write. The reviewer is the verified principal; the request carries none.
    Review {
        tenant_id: String,
        review: RevisionReview,
    },
    /// Commit one lifecycle record (MEDULLA-SDLC-R013, R019.4): a `would_dispatch` decision of
    /// the delivery loop or a `ScenarioRun` of a delivery phase. The one write authority of
    /// both; a repeat of an identical record is a replay.
    LifecycleRecord {
        tenant_id: String,
        record: medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordWrite,
    },
    /// List the stored lifecycle records of one kind, newest first (MEDULLA-SDLC-R013).
    /// Reads the index `LifecycleRecord` writes; commits nothing.
    LifecycleRecords {
        tenant_id: String,
        query: medulla_decision_policy_types::decision::statistical::lifecycle_record::LifecycleRecordQuery,
    },
    /// List the tenant's committed records, newest first, one page at a time
    /// (MEDULLA-DECISION-ENGINE-R870.1). Reads the record index `Get` reads;
    /// writes nothing.
    List {
        tenant_id: String,
        #[serde(default)]
        question_kind: Option<medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind>,
        #[serde(default)]
        resolution_kind: Option<medulla_decision_types::decision::record::ResolutionKind>,
        #[serde(default)]
        from_ms: Option<u64>,
        #[serde(default)]
        to_ms: Option<u64>,
        /// Records per page; defaults to [`DEFAULT_LIST_LIMIT`] and is at most
        /// the knob `decision.list_page_max`.
        #[serde(default = "default_list_limit")]
        limit: u32,
        #[serde(default)]
        cursor: Option<String>,
    },
    /// Read what one committed record rested on: premises, the facts and
    /// rules it used, and its approver (MEDULLA-DECISION-ENGINE-R870.2).
    Provenance {
        tenant_id: String,
        record_id: String,
    },
    /// Re-solve why one option was not chosen by a committed assembly record,
    /// within a bounded budget (MEDULLA-DECISION-ENGINE-R870.3). Replays the
    /// record's stored inputs; changes nothing.
    WhyNot {
        tenant_id: String,
        record_id: String,
        option_id: String,
        /// Wall-clock budget in milliseconds; the smaller of this and the knob
        /// `decision.why_not_budget_ms` applies.
        #[serde(default)]
        budget_ms: Option<u32>,
    },
}

/// Records per `List` page when the request names no limit.
pub const DEFAULT_LIST_LIMIT: u32 = 50;

fn default_list_limit() -> u32 {
    DEFAULT_LIST_LIMIT
}

/// Where a listed record's inputs stand.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum InputsState {
    Inline,
    Compacted,
    Retired,
}

impl From<&EntryInputs> for InputsState {
    fn from(inputs: &EntryInputs) -> Self {
        match inputs {
            EntryInputs::Inline => Self::Inline,
            EntryInputs::Compacted { .. } => Self::Compacted,
            EntryInputs::Retired { .. } => Self::Retired,
        }
    }
}

/// The committed record family a log item belongs to: the decision log holds
/// statistical records and assembly records together.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum RecordKind {
    Statistical,
    Assembly,
}

/// How a committed assembly record ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum AssemblyOutcomeState {
    Solved,
    Abstained,
}

/// One row of a `List` page.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionListItem {
    pub record_id: String,
    /// Which of the two committed record families this item is.
    pub record_kind: RecordKind,
    /// The statistical question; absent for an assembly record.
    pub question_kind: Option<
        medulla_decision_statistical_types::decision::statistical::question_kind::QuestionKind,
    >,
    pub resolution_kind: medulla_decision_types::decision::record::ResolutionKind,
    /// The statistical outcome; absent for an assembly record.
    pub outcome: Option<medulla_decision_types::decision::statistical::StatisticalOutcome>,
    /// Whether the assembly was solved; absent for a statistical record.
    pub assembly_outcome: Option<AssemblyOutcomeState>,
    pub decided_at_ms: u64,
    pub record_digest: String,
    pub inputs: InputsState,
}

/// One page of committed records, ordered by `decided_at_ms` descending then
/// `record_id`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionLogList {
    pub records: Vec<DecisionListItem>,
    pub next_cursor: Option<String>,
}

/// One premise a committed record rested on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProvenancePremise {
    /// The provenance tag of the premise (`graph_row`, `policy`, ...).
    pub kind: String,
    pub reference: String,
    pub class: medulla_decision_statistical_types::decision::record::premise::PremiseClass,
}

/// One fact a decision used, at the revision it read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProvenanceFact {
    pub node_id: String,
    pub revision: u64,
    pub digest: String,
}

/// One rule a decision applied, at the version it applied.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct ProvenanceRule {
    pub rule_id: String,
    pub version: u64,
    pub digest: String,
}

/// The provenance of one committed record.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionProvenance {
    pub record_id: String,
    pub record_kind: RecordKind,
    pub record_digest: String,
    pub premises: Vec<ProvenancePremise>,
    pub facts: Vec<ProvenanceFact>,
    pub rules: Vec<ProvenanceRule>,
    pub approver: Option<String>,
    pub inputs: InputsState,
}

/// Where a re-solved option stands against the committed assembly.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum WhyNotVerdict {
    /// The option is in the assembly.
    Selected,
    /// A rule removed the option before the solve.
    Eliminated,
    /// Forcing the option in leaves no feasible answer.
    Infeasible,
    /// Forcing the option in is feasible and costs more.
    Worse,
    /// The re-solve could not decide.
    Unresolved,
}

/// One reason an option was not chosen.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct WhyNotReason {
    pub kind: String,
    pub detail: String,
}

/// What the compute crate answers for one re-solved option.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct OptionExplanation {
    pub verdict: WhyNotVerdict,
    pub reasons: Vec<WhyNotReason>,
    pub budget_used_ms: u32,
    pub budget_exhausted: bool,
}

/// The answer of a `WhyNot` read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct DecisionWhyNot {
    pub record_id: String,
    pub option_id: String,
    pub verdict: WhyNotVerdict,
    pub reasons: Vec<WhyNotReason>,
    pub budget_used_ms: u32,
    pub budget_exhausted: bool,
}

/// The lesson retrieval of a `HarnessLessons` read.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HarnessLessonQuery {
    pub task_class: String,
    pub deficiency: String,
    /// Trajectory features every returned lesson's applicability contains.
    #[serde(default)]
    pub trajectory_features: BoundedVec<String, 64>,
    /// The instant the read is current as of, in milliseconds.
    pub as_of_ms: u64,
}

/// The stored lessons a `HarnessLessons` read found.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HarnessLessonsFound {
    /// The current lessons, highest confidence first; empty when the read
    /// abstained.
    pub lessons: Vec<medulla_work_types_orchestration::orchestration::improvement::HarnessLesson>,
    /// The registered abstention code when no lesson matched.
    pub abstain_reason: Option<String>,
}

/// What a `HarnessAdoption` op carries: the identity of the adoption, the
/// committed contrast decision it names, and the lesson fields. The contrast
/// deltas are never sent; the handler reads them from the committed decision.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HarnessAdoptionWrite {
    pub task_ref: String,
    pub task_class: String,
    /// The agent the harness belongs to.
    pub agent_ref: String,
    /// The record digest of the committed `HarnessContrast` decision.
    pub decision_record_digest: String,
    /// The digest of the identical probe conditions of the contrast.
    pub conditions_digest: String,
    /// The candidate version the decision adopted.
    pub adopted_version_ref: String,
    pub deficiency: String,
    pub situation: String,
    pub changed_component_kind:
        medulla_work_types_orchestration::orchestration::HarnessComponentKind,
    pub what_changed: String,
    #[serde(default)]
    pub applicability: BoundedVec<String, 64>,
    /// The lesson's confidence in parts per million (0 to 1000000).
    pub confidence_ppm: u32,
    /// The evidence runs of the lesson, by trace id.
    #[serde(default)]
    pub evidence_run_ids: BoundedVec<String, 32>,
}

/// What a `Review` op carries (MEDULLA-DECISION-ENGINE-R805.15): the revision, the
/// decision, the digest the reviewer read and the reason. The reason is 1 to 1024
/// characters and only its SHA-256 is stored.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RevisionReview {
    pub revision_id: String,
    pub decision: ReviewDecision,
    /// The digest of the revision as the reviewer read it.
    pub digest: String,
    pub reason: String,
}

/// An operator's decision about an `evaluated` revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub enum ReviewDecision {
    /// Publish the revision (edge V02 of the revision machine).
    Approve,
    /// Retire the revision (edge V06 of the revision machine).
    Veto,
}

/// The stored refs of one `HarnessAdoption` write.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct HarnessAdoptionStored {
    pub adopted_harness_ref: String,
    pub contrast_ref: String,
    pub lesson_ref: String,
    /// Whether this answer is a repeat of an earlier identical write.
    pub replayed: bool,
}

/// The result of a `PromoteRule` op.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(feature = "contract-schema", derive(schemars::JsonSchema))]
pub struct RulePromotionResult {
    pub rule_id: String,
    pub verdict: RulePromotionVerdict,
    /// Whether the rule is now an active, published `GuardrailRule`.
    pub published: bool,
    /// The published component's content digest when `published`.
    pub definition_digest: Option<String>,
}

/// The authorization class of a decision-log operation: which action it
/// needs, and whether it commits durable state. One table answers both.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LogOpClass {
    /// Commit a decision, or attest a run the caller committed.
    Write,
    /// Join independent evidence to a committed record.
    Evaluate,
    /// Approve what somebody else commits.
    Approve,
    /// Change what the engine serves (fitted heads, adapters, generations).
    Govern,
    /// Log maintenance.
    Admin,
    Read,
}

impl LogOpClass {
    /// The authorization action of the class.
    pub fn action(self) -> &'static str {
        match self {
            Self::Write => "agent:decision-write",
            Self::Evaluate => "agent:decision-evaluate",
            Self::Approve => "approvals:decide",
            Self::Govern => "admin:decision-head",
            Self::Admin => "admin:decision-log",
            Self::Read => "agent:decision-read",
        }
    }
}

impl DecisionLogOp {
    /// Whether the operation approves something in the name of its caller: no run does that for its
    /// person (MEDULLA-IDENTITY-R760.40).
    pub fn approves(&self) -> bool {
        use medulla_decision_program_types::decision::statistical::writeback::WritebackOp;
        match self {
            Self::Approve { .. } | Self::ApproveRule { .. } => true,
            Self::Review { review, .. } => review.decision == ReviewDecision::Approve,
            Self::Writeback { computation, .. } => {
                matches!(computation, WritebackOp::Approve { .. })
            }
            _ => false,
        }
    }

    /// The operation's authorization class; the one classifier.
    pub fn class(&self) -> LogOpClass {
        match self {
            Self::Commit { .. } | Self::CapabilityOutcome { .. } => LogOpClass::Write,
            Self::Approve { .. } => LogOpClass::Approve,
            Self::Evaluate { .. } | Self::Resolve { .. } => LogOpClass::Evaluate,
            Self::Compact { .. } => LogOpClass::Admin,
            Self::Get { .. }
            | Self::Aggregate { .. }
            | Self::Verify { .. }
            | Self::GenerationSpace { .. }
            | Self::WritebackAudit { .. }
            | Self::FeedbackContinuation { .. }
            | Self::HarnessLessons { .. }
            | Self::Pointer { .. }
            | Self::List { .. }
            | Self::LifecycleRecords { .. }
            | Self::Provenance { .. }
            | Self::WhyNot { .. } => LogOpClass::Read,
            Self::Writeback { computation, .. } => {
                use medulla_decision_program_types::decision::statistical::writeback::WritebackOp as W;
                match computation {
                    W::Preflight { .. } | W::Propose { .. } | W::List { .. } => LogOpClass::Read,
                    W::Queue { .. } | W::Release { .. } => LogOpClass::Write,
                    W::Approve { .. } => LogOpClass::Govern,
                }
            }
            Self::Learn { write, .. } => write.class(),
            Self::PromoteRule { .. }
            | Self::ProposeRule { .. }
            | Self::ApproveRule { .. }
            | Self::RevokeRule { .. }
            | Self::PolicyActivation { .. } => LogOpClass::Govern,
            Self::RunRecord { .. }
            | Self::HarnessAdoption { .. }
            | Self::Review { .. }
            | Self::LifecycleRecord { .. } => LogOpClass::Write,
        }
    }

    /// Whether this operation commits durable state.
    pub fn is_mutation(&self) -> bool {
        self.class() != LogOpClass::Read
    }

    /// The authorization action this operation needs.
    pub fn authz_action(&self) -> &'static str {
        self.class().action()
    }

    /// The tenant this operation names.
    pub fn tenant_id(&self) -> &str {
        match self {
            Self::Commit { record, .. } => &record.tenant_id,
            Self::Approve { tenant_id, .. }
            | Self::Evaluate { tenant_id, .. }
            | Self::Get { tenant_id, .. }
            | Self::Compact { tenant_id, .. }
            | Self::Verify { tenant_id, .. }
            | Self::Resolve { tenant_id, .. }
            | Self::Learn { tenant_id, .. }
            | Self::PromoteRule { tenant_id, .. }
            | Self::ProposeRule { tenant_id, .. }
            | Self::ApproveRule { tenant_id, .. }
            | Self::RevokeRule { tenant_id, .. }
            | Self::PolicyActivation { tenant_id, .. }
            | Self::Writeback { tenant_id, .. }
            | Self::RunRecord { tenant_id, .. }
            | Self::CapabilityOutcome { tenant_id, .. }
            | Self::GenerationSpace { tenant_id, .. }
            | Self::WritebackAudit { tenant_id, .. }
            | Self::FeedbackContinuation { tenant_id, .. }
            | Self::HarnessAdoption { tenant_id, .. }
            | Self::Review { tenant_id, .. }
            | Self::HarnessLessons { tenant_id, .. }
            | Self::Pointer { tenant_id, .. }
            | Self::LifecycleRecord { tenant_id, .. }
            | Self::LifecycleRecords { tenant_id, .. }
            | Self::List { tenant_id, .. }
            | Self::Provenance { tenant_id, .. }
            | Self::WhyNot { tenant_id, .. } => tenant_id,
            Self::Aggregate { request } => &request.tenant_id,
        }
    }
}
