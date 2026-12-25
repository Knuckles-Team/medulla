//! Stage intents and the stage outbox: S1 admission, lease parsing, the
//! outbox consumer port and successor-intent validation.

use super::batch::MetadataMutation;
use super::checkpoint::{authoritative_generation_state, GenerationCoordinates};
use super::reconciliation::compare_source_revision;
use super::record::{decode, encode, encode_valid, row};
use super::{
    ensure, ensure_as, is_stage_intent_topic, kernel_error, refused, semantic_contract_error,
    stage_consumer, stage_consumer_parts, stage_intent_topic, RefusalCause, SemanticCodeError,
    SemanticCodeStore, SemanticMutationReceipt, SEMANTIC_QUEUE_CLASSES,
    SEMANTIC_STAGE_RECEIPT_TOPIC,
};
use medulla_index_types::{
    semantic_index::SemanticBinding, semantic_index::SemanticBindingState,
    semantic_index::SemanticDigest, semantic_index::SemanticEvent,
    semantic_index::SemanticIndexMutation, semantic_index::SemanticQueueClass,
    semantic_index::SemanticSourceProgress, semantic_index::SemanticStage,
    semantic_index::SemanticStageIntent, semantic_index::SemanticStageIntentDraft,
    semantic_index::SemanticStageOutcome, semantic_index::SemanticStagePredecessor,
    semantic_index::SemanticStageScope, semantic_index::SemanticStageTransition,
};
use medulla_mutation_types::mutation_scope::MutationOutboxIntent;
use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_mutation_types::mutation_scope::MutationScopeIdentity;
use medulla_storage::{ScopedRead, SemanticIndexOwner, SEMANTIC_SOURCE_PROGRESS, SEMANTIC_STAGES};
use medulla_transaction::{AdmittedMutation, OutboxClaimBudget, OutboxClaimOutcome};
use std::cmp::Ordering;

/// The marker of the refusal a lease of a superseded generation meets at claim and at complete.
pub const GENERATION_SUPERSEDED: &str = "SEMANTIC_WORKER_GENERATION_SUPERSEDED";

/// Which generation the lease names and which the head holds, for the refusal text.
fn superseded_detail(binding: &SemanticBinding, intent: &SemanticStageIntent) -> String {
    format!(
        "the lease names generation {} and the binding head holds generation {}",
        intent.generation, binding.generation
    )
}
use std::collections::BTreeMap;

/// A completed transition's intent coordinates, as a retained receipt proves
/// them: binding, digest, generation, source revision, stage and entity.
pub(super) type CompletionCoordinates<'a> = (
    &'a str,
    SemanticDigest,
    u64,
    &'a str,
    SemanticStage,
    Option<&'a str>,
);

impl SemanticCodeStore {
    /// Admit an S1 source intent and persist its source cursor atomically with
    /// the claimable outbox row.  Only S1 is accepted here; S2-S6 are produced
    /// by the existing durable consumer/executor ports after their predecessor
    /// receipts are present.  In particular, this method never activates an
    /// ANN generation.
    pub fn enqueue_stage_intent(
        &self,
        intent: &SemanticStageIntent,
        now_ms: u64,
    ) -> Result<SemanticMutationReceipt, SemanticCodeError> {
        intent.validate().map_err(semantic_contract_error)?;
        ensure(
            intent.binding_id == self.binding && intent.generation != 0,
            "semantic stage intent is outside this binding",
        )?;
        ensure(
            intent.stage == SemanticStage::SourceCommit
                && matches!(&intent.predecessor, SemanticStagePredecessor::None),
            "native semantic admission accepts only an S1 intent with no predecessor",
        )?;
        let source_entity_id = intent
            .scope
            .source_entity_id()
            .ok_or_else(|| refused("S1 semantic intent must name one source entity"))?;
        // The canonical intent digest covers every identity field, including
        // delimiters and predecessor data.  A concatenated transport key could
        // alias two otherwise distinct intents when a caller supplied a
        // delimiter-containing component.
        let outbox = stage_intent_outbox(intent)?;
        let batch_id = format!("semantic-index:intent:{}", intent.intent_digest);
        let subject = format!("intent:{}", intent.intent_digest);
        self.commit_maintenance(
            MetadataMutation {
                batch_id: &batch_id,
                event_type: "semantic_stage_intent_enqueued",
                subject: &subject,
                mutation_digest: intent.intent_digest,
            },
            vec![outbox],
            now_ms,
            None,
            |write, rows| {
                self.ensure_first_source_revision(write, intent, source_entity_id)?;
                let progress =
                    encode_valid(&fresh_source_progress(intent, source_entity_id, now_ms))?;
                rows.open_table(SEMANTIC_SOURCE_PROGRESS)
                    .map_err(kernel_error)?
                    .insert(
                        (
                            self.tenant.as_str(),
                            self.binding.as_str(),
                            intent.generation,
                            source_entity_id,
                        ),
                        progress.as_slice(),
                    )
                    .map_err(kernel_error)?;
                Ok(())
            },
        )
    }

    /// Validate a leased stage row before a consumer may run work. The
    /// durable lease is the executor's fencing proof and the current binding
    /// must already be durably `Building`; the canonical payload, key, headers,
    /// owner identity, attempt and expiry are all checked before any stage
    /// transition can be constructed. Actual S2-S6 execution and ack/receipt
    /// persistence remain on the existing outbox consumer port.
    pub fn validate_stage_lease(
        &self,
        lease: &MutationOutboxLease,
        consumer: &str,
        now_ms: u64,
    ) -> Result<SemanticStageIntent, SemanticCodeError> {
        let intent = self.parse_stage_lease(lease, consumer, now_ms)?;
        let read = self.door.serving_read()?;
        self.validate_stage_predecessor_in(&read, &intent, true)?;
        Ok(intent)
    }

    /// Parse and fence the transport-visible lease fields. This helper is
    /// deliberately separate from predecessor validation so a retry can find
    /// an already-recorded transition and acknowledge a newly reclaimed lease
    /// without treating a completed stage as fresh work.
    pub fn parse_stage_lease(
        &self,
        lease: &MutationOutboxLease,
        consumer: &str,
        now_ms: u64,
    ) -> Result<SemanticStageIntent, SemanticCodeError> {
        self.fence_lease_envelope(lease, consumer, now_ms)?;
        let intent: SemanticStageIntent = decode(&lease.record.intent.payload)?;
        ensure(
            intent.binding_id == self.binding,
            "semantic stage lease names another binding",
        )?;
        ensure_canonical_intent_event(&lease.record.intent, &intent)?;
        ensure_class_route(lease, &intent)?;
        self.ensure_building_binding_for(&intent)?;
        Ok(intent)
    }

    /// Install one worker's durable subscriptions: one consumer per queue
    /// class (`<worker>#<class>`), each on its own class topic. Idempotent for
    /// the same worker.
    pub fn subscribe_stage_consumer(&self, worker: &str) -> Result<(), SemanticCodeError> {
        for class in SEMANTIC_QUEUE_CLASSES {
            self.door
                .outbox_subscribe(&stage_consumer(worker, class), stage_intent_topic(class))
                .map_err(kernel_error)?;
        }
        Ok(())
    }

    /// Claim every class for one worker, fastest class first, under one
    /// budget. A class that defers does not stop the others.
    pub fn claim_stage_leases(
        &self,
        worker: &str,
        budget: &mut OutboxClaimBudget,
    ) -> Result<OutboxClaimOutcome, SemanticCodeError> {
        let mut merged: Option<OutboxClaimOutcome> = None;
        for class in SEMANTIC_QUEUE_CLASSES {
            let outcome = self.claim_stage_class(worker, class, budget)?;
            merged = Some(match merged {
                None => outcome,
                Some(all) => merge_claims(all, outcome),
            });
        }
        merged.ok_or_else(|| refused("semantic stage claim names no queue class"))
    }

    /// Bounded, non-blocking claim of ONE class's consumer for a worker. A
    /// scheduler owns the budget and tenant order; this adapter never loops or
    /// creates an in-memory queue.
    pub fn claim_stage_class(
        &self,
        worker: &str,
        class: SemanticQueueClass,
        budget: &mut OutboxClaimBudget,
    ) -> Result<OutboxClaimOutcome, SemanticCodeError> {
        self.claim_stage_class_fenced(worker, class, budget)
            .map(|(claimed, _)| claimed)
    }

    /// [`Self::claim_stage_class`], and the number of leases of superseded generations the claim
    /// dropped.
    pub fn claim_stage_class_fenced(
        &self,
        worker: &str,
        class: SemanticQueueClass,
        budget: &mut OutboxClaimBudget,
    ) -> Result<(OutboxClaimOutcome, u64), SemanticCodeError> {
        let consumer = stage_consumer(worker, class);
        let consumer = consumer.as_str();
        ensure(
            !consumer.trim().is_empty() && budget.limit() <= 256,
            "semantic stage claim is empty or exceeds the bounded consumer budget",
        )?;
        let read = self.door.serving_read()?;
        let binding = self
            .read_binding_in(&read)?
            .ok_or_else(|| refused("semantic stage claim has no durable binding authority"))?;
        ensure(
            binding.durable_state == SemanticBindingState::Building,
            "semantic stage claim requires a durable Building binding state",
        )?;
        let mut claimed = self
            .door
            .outbox_claim(consumer, budget)
            .map_err(kernel_error)?;
        // The generation fence at the one place intents are claimed: a lease of a generation the
        // head has moved past is dropped here, in claim order, and never reaches a worker.
        let now_ms = budget.now_ms();
        let mut dropped = 0u64;
        let mut kept = Vec::with_capacity(claimed.claims.len());
        for lease in std::mem::take(&mut claimed.claims) {
            let superseded = decode::<SemanticStageIntent>(&lease.record.intent.payload)
                .is_ok_and(|intent| intent.generation < binding.generation);
            if superseded && self.discard_superseded_lease(&lease, now_ms).is_ok() {
                dropped += 1;
                continue;
            }
            kept.push(lease);
        }
        claimed.claims = kept;
        Ok((claimed, dropped))
    }

    /// The operator view of this binding's stage outbox.
    pub fn outbox_operator_view(
        &self,
        view: &medulla_transaction::OutboxView,
        now_ms: u64,
    ) -> Result<medulla_transaction::OutboxViewAnswer, SemanticCodeError> {
        self.door.operator_view(view, now_ms).map_err(kernel_error)
    }

    /// An operator write on this binding's stage outbox.
    pub fn outbox_operator_write(
        &self,
        write: medulla_transaction::OutboxWrite,
    ) -> Result<medulla_transaction::OutboxWriteReply, SemanticCodeError> {
        self.door.operator_write(write).map_err(kernel_error)
    }

    /// The outbox status of `consumer` on this binding's stage-intent queue.
    pub fn stage_status(
        &self,
        consumer: &str,
        now_ms: u64,
    ) -> Result<medulla_transaction::OutboxStatus, SemanticCodeError> {
        let read = self.door.serving_read()?;
        medulla_transaction::outbox_status(&read, consumer, now_ms).map_err(kernel_error)
    }

    /// Acknowledge only a semantic stage topic lease.  The transaction kernel
    /// rechecks the durable epoch/expiry/record and advances the watermark in
    /// the same delivery transaction; fabricated or reclaimed leases therefore
    /// cannot be accepted by this port.
    pub fn ack_stage_lease(
        &self,
        lease: &MutationOutboxLease,
        now_ms: u64,
    ) -> Result<(), SemanticCodeError> {
        let _ = self.parse_stage_lease(lease, &lease.consumer, now_ms)?;
        self.door
            .outbox_ack(lease, now_ms)
            .map(|_| ())
            .map_err(kernel_error)
    }

    /// Release a claimed stage lease without acknowledging it, so it can be claimed again.
    pub fn release_stage_lease(
        &self,
        lease: &MutationOutboxLease,
    ) -> Result<(), SemanticCodeError> {
        ensure_stage_topic_owner(
            lease,
            self.door.owner().identity(),
            "semantic stage release is outside this serving owner",
        )?;
        self.door.outbox_release(lease).map_err(kernel_error)
    }

    /// S1 admission starts an entity's progress: any existing row for the
    /// generation is either this revision again, a stale one, or a supersession
    /// that belongs to a replacement binding generation.
    fn ensure_first_source_revision(
        &self,
        write: &AdmittedMutation<'_, SemanticIndexOwner>,
        intent: &SemanticStageIntent,
        source_entity_id: &str,
    ) -> Result<(), SemanticCodeError> {
        let binding = self
            .read_binding_in_write(write)?
            .ok_or_else(|| refused("semantic stage intent names no durable binding"))?;
        ensure(
            (binding.binding_digest, binding.generation)
                == (intent.binding_digest, intent.generation),
            "semantic stage intent binding digest or generation is stale",
        )?;
        let progress_rows = write
            .open_read_table(SEMANTIC_SOURCE_PROGRESS)
            .map_err(kernel_error)?;
        let key = (
            self.tenant.as_str(),
            self.binding.as_str(),
            intent.generation,
            source_entity_id,
        );
        let old: Option<SemanticSourceProgress> = row(progress_rows.get(key))?;
        match old {
            None => Ok(()),
            Some(old) => Err(refused(existing_progress_refusal(&old, intent))),
        }
    }

    /// The lease envelope: a valid record for this consumer, an issued and
    /// unexpired lease, and this owner's stage topic. "Issued" is proven by
    /// `lease_epoch != 0` alone (see EH-315 below) — `attempt` is a per-head
    /// fairness counter, not an issuance signal, and is not checked here.
    fn fence_lease_envelope(
        &self,
        lease: &MutationOutboxLease,
        consumer: &str,
        now_ms: u64,
    ) -> Result<(), SemanticCodeError> {
        lease.record.validate().map_err(|error| {
            SemanticCodeError::refusal(
                RefusalCause::OwnerCheck,
                format!("invalid semantic lease record: {error}"),
            )
        })?;
        ensure(
            !consumer.trim().is_empty() && lease_belongs_to(&lease.consumer, consumer),
            "semantic stage lease consumer does not match",
        )?;
        // EH-315: this used to be one `ensure` over three ANDed conditions
        // (`lease_epoch != 0 && attempt != 0 && lease_until_ms > now_ms`) with
        // one message ("...is absent, unissued, or expired") that could not
        // say which had actually fired. A real build-host failure (`lease_epoch: 1,
        // attempt: 0, lease_until_ms: 5004` at `now_ms: 3`) needed manual
        // arithmetic against the Debug-printed lease to work out that only
        // the middle condition (`attempt != 0`) was false — exactly the class
        // of defect EH-331's guard hit: an error that collapses distinct
        // cases into one string.
        //
        // Splitting it (first pass of this fix) surfaced that the middle
        // condition was not just under-explained but WRONG. `lease_epoch`
        // (`medulla-transaction`'s `next_lease`, outbox/claim.rs) increments
        // UNCONDITIONALLY on every claim, so `lease_epoch != 0` is already
        // complete proof this lease came from `claim_stage_leases` and was
        // never hand-fabricated. `attempt` is a different thing: per X10-R1
        // (`install_leases`/`head_only_attempt`, same file), it only advances
        // for the HEAD row of a scope's ordering queue — every OTHER row a
        // single claim call returns in the same pass is a legitimate
        // successor whose `attempt` is deliberately left at 0 until it
        // becomes the head. `claim_stage_leases` can and does return more
        // than one lease per call (this store's own `OutboxClaimBudget`
        // comment: budget is `4 * row_count` so `consecutive_cap()` admits
        // the whole batch) — so requiring `attempt != 0` here rejected every
        // non-head lease in a legitimately claimed batch, which is exactly
        // what `complete_source_stages` does (claim once, validate each).
        // `attempt` is never checked again after this: nothing downstream of
        // `validate_stage_lease` reads it, so dropping the requirement adds
        // no way to bypass this gate — it only stops the gate from bypassing
        // a real, correctly-issued lease.
        ensure_as(
            lease.lease_epoch != 0,
            RefusalCause::LeaseAbsent,
            &format!(
                "semantic stage lease is ABSENT: lease_epoch=0 for consumer \
                 {consumer:?} — no lease has ever been issued for this outbox row"
            ),
        )?;
        ensure_as(
            lease.lease_until_ms > now_ms,
            RefusalCause::LeaseExpired,
            &format!(
                "semantic stage lease has EXPIRED: lease_until_ms={} <= \
                 now_ms={now_ms} for consumer {consumer:?}",
                lease.lease_until_ms
            ),
        )?;
        ensure_stage_topic_owner(
            lease,
            self.door.owner().identity(),
            "semantic stage lease is outside this serving owner",
        )
    }

    /// A leased intent may only run while its binding generation is durably
    /// `Building`.
    fn ensure_building_binding_for(
        &self,
        intent: &SemanticStageIntent,
    ) -> Result<(), SemanticCodeError> {
        let read = self.door.serving_read()?;
        let binding = self
            .read_binding_in(&read)?
            .ok_or_else(|| refused("semantic stage lease has no durable binding authority"))?;
        ensure_as(
            intent.generation >= binding.generation,
            RefusalCause::LeaseSuperseded,
            &format!(
                "{GENERATION_SUPERSEDED}: {}",
                superseded_detail(&binding, intent)
            ),
        )?;
        ensure(
            (binding.binding_digest, binding.generation)
                == (intent.binding_digest, intent.generation),
            "semantic stage lease binding generation proof is stale",
        )?;
        ensure(
            binding.durable_state == SemanticBindingState::Building,
            "semantic stage lease requires a durable Building binding state",
        )
    }

    /// Drop a lease whose generation the binding head has moved past: the generation was
    /// superseded, its stage can never finish as pinned, and a retry would be refused the same
    /// way. The envelope is fenced as for any lease, and the generation must be older than the
    /// head's; the acknowledgement keeps the ordered queue moving
    /// (MEDULLA-FEDERATED-QUERY-R756.2).
    pub fn discard_superseded_lease(
        &self,
        lease: &MutationOutboxLease,
        now_ms: u64,
    ) -> Result<(), SemanticCodeError> {
        self.fence_lease_envelope(lease, &lease.consumer, now_ms)?;
        let intent: SemanticStageIntent = decode(&lease.record.intent.payload)?;
        let read = self.door.serving_read()?;
        let binding = self
            .read_binding_in(&read)?
            .ok_or_else(|| refused("semantic stage lease has no durable binding authority"))?;
        ensure(
            intent.binding_id == self.binding && intent.generation < binding.generation,
            "semantic stage lease is not of a superseded generation",
        )?;
        self.door
            .outbox_ack(lease, now_ms)
            .map(|_| ())
            .map_err(kernel_error)
    }
}

/// Why an S1 admission is refused when its entity already has progress.
fn existing_progress_refusal(
    old: &SemanticSourceProgress,
    intent: &SemanticStageIntent,
) -> &'static str {
    if old.source_revision == intent.source_revision {
        "semantic source revision is already admitted; retry the same intent"
    } else if compare_source_revision(&intent.source_revision, &old.source_revision)
        != Ordering::Greater
    {
        "semantic source revision is stale or not strictly newer"
    } else if old.completed_stage.is_none() {
        "semantic source revision has no completed predecessor; retain the row and refresh the binding generation"
    } else {
        "semantic source revision supersession requires a replacement binding generation"
    }
}

fn ensure_stage_topic_owner(
    lease: &MutationOutboxLease,
    owner: &MutationScopeIdentity,
    message: &str,
) -> Result<(), SemanticCodeError> {
    ensure(
        lease.record.identity == *owner && is_stage_intent_topic(&lease.record.intent.topic),
        message,
    )
}

/// A lease is presented either under its exact class consumer or by the
/// worker that consumer belongs to.
fn lease_belongs_to(lease_consumer: &str, presented: &str) -> bool {
    lease_consumer == presented
        || stage_consumer_parts(lease_consumer).is_some_and(|(worker, _)| worker == presented)
}

/// A leased intent travels on its own class's topic, to that class's consumer.
fn ensure_class_route(
    lease: &MutationOutboxLease,
    intent: &SemanticStageIntent,
) -> Result<(), SemanticCodeError> {
    let class = intent.stage.queue_class();
    ensure(
        lease.record.intent.topic == stage_intent_topic(class)
            && stage_consumer_parts(&lease.consumer).is_some_and(|(_, leased)| leased == class),
        "semantic stage lease is routed to another queue class",
    )
}

/// One claim outcome over several class consumers: every lease and every
/// dead-lettered position, deferred only when every class deferred.
fn merge_claims(mut all: OutboxClaimOutcome, next: OutboxClaimOutcome) -> OutboxClaimOutcome {
    all.claims.extend(next.claims);
    all.dead_lettered.extend(next.dead_lettered);
    all.more_available |= next.more_available;
    all.idle_until_ms = all
        .idle_until_ms
        .zip(next.idle_until_ms)
        .map(|(first, second)| first.min(second));
    if next.deferred.is_none() || !all.claims.is_empty() {
        all.deferred = None;
    }
    all
}

/// A leased event must carry exactly the key and headers its canonical intent
/// derives, checked in the canonical header order.
fn ensure_canonical_intent_event(
    event: &MutationOutboxIntent,
    intent: &SemanticStageIntent,
) -> Result<(), SemanticCodeError> {
    ensure(
        event.key == stage_intent_key(intent),
        "semantic stage lease key does not match its canonical intent",
    )?;
    for (name, expected) in intent_headers(intent) {
        if event.headers.get(name).map(String::as_str) != Some(expected.as_str()) {
            return Err(SemanticCodeError::refusal(
                RefusalCause::OwnerCheck,
                format!("semantic stage lease header {name} does not match its canonical intent"),
            ));
        }
    }
    Ok(())
}

fn stage_scope_key(intent: &SemanticStageIntent) -> String {
    match &intent.scope {
        SemanticStageScope::Entity { source_entity_id } => source_entity_id.clone(),
        SemanticStageScope::Generation => "generation".to_string(),
    }
}

pub(super) fn stage_intent_key(intent: &SemanticStageIntent) -> String {
    format!("semantic-stage-intent:{}", intent.intent_digest)
}

/// Secondary lookup key for a completed receipt. It lives in the canonical
/// `SEMANTIC_STAGES` table and stores the exact same mutation bytes as the
/// intent row, so refresh proof is a bounded direct read without introducing a
/// second stage authority.
pub(super) fn stage_receipt_index_key(receipt_digest: SemanticDigest) -> String {
    format!("semantic-stage-receipt:{}", receipt_digest)
}

pub(super) fn is_stage_receipt_index_key(key: &str) -> bool {
    key.starts_with("semantic-stage-receipt:")
}

/// The canonical headers of a stage-intent event, in the order a lease check
/// reports the first mismatch.
fn intent_headers(intent: &SemanticStageIntent) -> [(&'static str, String); 8] {
    [
        (
            "schema",
            medulla_index_types::semantic_index::SEMANTIC_STAGE_INTENT_SCHEMA.to_string(),
        ),
        ("binding_id", intent.binding_id.clone()),
        ("binding_digest", intent.binding_digest.to_string()),
        ("generation", intent.generation.to_string()),
        ("source_entity_id", stage_scope_key(intent)),
        ("source_revision", intent.source_revision.clone()),
        ("stage", intent.stage.as_str().to_string()),
        ("intent_digest", intent.intent_digest.to_string()),
    ]
}

pub(super) fn stage_intent_outbox(
    intent: &SemanticStageIntent,
) -> Result<MutationOutboxIntent, SemanticCodeError> {
    Ok(MutationOutboxIntent {
        topic: stage_intent_topic(intent.stage.queue_class()).to_string(),
        key: stage_intent_key(intent),
        payload: encode(intent)?,
        headers: intent_headers(intent)
            .into_iter()
            .map(|(name, value)| (name.to_string(), value))
            .collect(),
    })
}

pub(super) fn stage_receipt_headers(
    transition: &SemanticStageTransition,
) -> BTreeMap<String, String> {
    let intent = &transition.intent;
    BTreeMap::from([
        (
            "schema".to_string(),
            medulla_index_types::semantic_index::SEMANTIC_STAGE_TRANSITION_SCHEMA.to_string(),
        ),
        ("binding_id".to_string(), intent.binding_id.clone()),
        (
            "binding_digest".to_string(),
            intent.binding_digest.to_string(),
        ),
        ("generation".to_string(), intent.generation.to_string()),
        ("stage".to_string(), intent.stage.as_str().to_string()),
        (
            "intent_digest".to_string(),
            intent.intent_digest.to_string(),
        ),
        (
            "receipt_digest".to_string(),
            transition.receipt.receipt_digest().to_string(),
        ),
    ])
}

/// The receipt event every recorded stage transition publishes.
pub(super) fn stage_receipt_event(
    transition: &SemanticStageTransition,
) -> Result<MutationOutboxIntent, SemanticCodeError> {
    Ok(MutationOutboxIntent {
        topic: SEMANTIC_STAGE_RECEIPT_TOPIC.to_string(),
        key: transition.intent.intent_digest.to_string(),
        payload: encode(transition)?,
        headers: stage_receipt_headers(transition),
    })
}

/// `Completed` and `IdempotentNoop` are the terminal outcomes that advance an
/// entity's progress and may publish a successor.
pub(super) fn is_terminal(outcome: SemanticStageOutcome) -> bool {
    matches!(
        outcome,
        SemanticStageOutcome::Completed | SemanticStageOutcome::IdempotentNoop
    )
}

/// The progress row an admitted S1 intent starts for its entity.
pub(super) fn fresh_source_progress(
    intent: &SemanticStageIntent,
    source_entity_id: &str,
    now_ms: u64,
) -> SemanticSourceProgress {
    SemanticSourceProgress {
        binding_id: intent.binding_id.clone(),
        binding_digest: intent.binding_digest,
        generation: intent.generation,
        source_entity_id: source_entity_id.to_string(),
        source_revision: intent.source_revision.clone(),
        completed_stage: None,
        completed_receipt_digest: None,
        superseded_by_revision: None,
        updated_at: format!("unix-ms:{now_ms}"),
    }
}

/// The terminal stage transition a retained stage row records for
/// `receipt_digest`, if it is one.
pub(super) fn retained_completion(
    mutation: SemanticIndexMutation,
    receipt_digest: SemanticDigest,
) -> Option<Box<SemanticStageTransition>> {
    let SemanticIndexMutation::RecordStageTransition { transition, .. } = mutation else {
        return None;
    };
    let exact = is_terminal(transition.receipt.outcome)
        && transition.receipt.receipt_digest() == receipt_digest;
    exact.then_some(transition)
}

pub(super) fn completion_coordinates(intent: &SemanticStageIntent) -> CompletionCoordinates<'_> {
    (
        intent.binding_id.as_str(),
        intent.binding_digest,
        intent.generation,
        intent.source_revision.as_str(),
        intent.stage,
        intent.scope.source_entity_id(),
    )
}

pub(super) fn validate_successor_intent(
    transition: &SemanticStageTransition,
    successor: Option<&SemanticStageIntent>,
) -> Result<Option<SemanticStageIntent>, SemanticCodeError> {
    if !is_terminal(transition.receipt.outcome) {
        ensure(
            successor.is_none(),
            "non-terminal semantic stage outcome cannot publish a successor",
        )?;
        return Ok(None);
    }
    let derived = derived_successor(transition)?;
    // S4 and S5 publish a successor only when their generation-level checkpoint covers the whole
    // entity set; the store refuses a missing or a premature one where it advances that checkpoint
    // (`persist_transition_checkpoints`).
    let Some(successor) = successor else {
        return Ok(derived);
    };
    successor.validate().map_err(semantic_contract_error)?;
    let intent = &transition.intent;
    ensure(
        (
            successor.binding_id.as_str(),
            successor.binding_digest,
            successor.generation,
            successor.source_revision.as_str(),
            successor.input_digest,
        ) == (
            intent.binding_id.as_str(),
            intent.binding_digest,
            intent.generation,
            intent.source_revision.as_str(),
            transition.receipt.output_digest,
        ),
        "successor intent coordinates or predecessor input are stale",
    )?;
    ensure_successor_proof(intent.stage, successor, derived.as_ref())?;
    Ok(Some(successor.clone()))
}

/// The successor S1-S3 derive from their own receipt; S4-S6 derive none.
fn derived_successor(
    transition: &SemanticStageTransition,
) -> Result<Option<SemanticStageIntent>, SemanticCodeError> {
    let receipt_digest = transition.receipt.receipt_digest();
    let stage = transition.intent.stage;
    let next = match stage {
        SemanticStage::SourceCommit | SemanticStage::GraphProjection => Some((
            next_stage(stage)?,
            SemanticStagePredecessor::EntityReceipt {
                stage,
                receipt_digest,
            },
        )),
        SemanticStage::LexicalIndex => {
            let checkpoint = transition
                .generation_checkpoint
                .as_ref()
                .ok_or_else(|| refused("completed S3 transition has no lexical checkpoint"))?;
            // A lexical checkpoint that does not yet cover the whole entity set derives no S4.
            if checkpoint.successor.aggregate.is_complete() {
                Some((
                    next_stage(stage)?,
                    SemanticStagePredecessor::GenerationCheckpoint {
                        stage,
                        checkpoint_digest: checkpoint.successor.checkpoint_digest,
                    },
                ))
            } else {
                None
            }
        }
        SemanticStage::Vector | SemanticStage::AnnIndex | SemanticStage::ReconcileAndActivate => {
            None
        }
    };
    next.map(|(stage, predecessor)| {
        let intent = &transition.intent;
        SemanticStageIntent::create(SemanticStageIntentDraft {
            binding_id: intent.binding_id.clone(),
            binding_digest: intent.binding_digest,
            generation: intent.generation,
            scope: intent.scope.clone(),
            source_revision: intent.source_revision.clone(),
            stage,
            predecessor,
            input_digest: transition.receipt.output_digest,
        })
    })
    .transpose()
    .map_err(|error| {
        SemanticCodeError::refusal(
            RefusalCause::TransitionRefused,
            format!("successor intent rejected: {error:?}"),
        )
    })
}

impl SemanticCodeStore {
    /// The successor intents of every other entity of the generation, published with the one
    /// successor that completes a generation-level S3 or S4 checkpoint: each carries the same
    /// predecessor proof as `successor` and its own entity's stage output as input.
    pub(super) fn sibling_successors(
        &self,
        read: &ScopedRead<'_, SemanticIndexOwner>,
        transition: &SemanticStageTransition,
        successor: Option<&SemanticStageIntent>,
    ) -> Result<Vec<SemanticStageIntent>, SemanticCodeError> {
        let intent = &transition.intent;
        let Some(successor) = successor else {
            return Ok(Vec::new());
        };
        if !matches!(
            intent.stage,
            SemanticStage::LexicalIndex | SemanticStage::Vector
        ) {
            return Ok(Vec::new());
        }
        let at =
            GenerationCoordinates::of_intent(self.tenant.as_str(), self.binding.as_str(), intent);
        let (_, members) = authoritative_generation_state(
            &read
                .open_owner_table(SEMANTIC_SOURCE_PROGRESS)
                .map_err(kernel_error)?,
            &read
                .open_owner_table(SEMANTIC_STAGES)
                .map_err(kernel_error)?,
            at,
            intent.stage,
            intent.stage,
            None,
        )?;
        let current = intent.scope.source_entity_id();
        members
            .into_iter()
            .filter(|(source_entity_id, _)| Some(source_entity_id.as_str()) != current)
            .map(|(source_entity_id, member)| {
                SemanticStageIntent::create(SemanticStageIntentDraft {
                    binding_id: successor.binding_id.clone(),
                    binding_digest: successor.binding_digest,
                    generation: successor.generation,
                    scope: SemanticStageScope::Entity { source_entity_id },
                    source_revision: successor.source_revision.clone(),
                    stage: successor.stage,
                    predecessor: successor.predecessor.clone(),
                    input_digest: member.artifact_digest,
                })
            })
            .collect::<Result<Vec<_>, _>>()
            .map_err(|error| {
                SemanticCodeError::refusal(
                    RefusalCause::TransitionRefused,
                    format!("sibling successor intent rejected: {error:?}"),
                )
            })
    }
}

/// The stage the semantic-stage machine reaches from `stage` by its one advancing event.
fn next_stage(stage: SemanticStage) -> Result<SemanticStage, SemanticCodeError> {
    let event = SemanticEvent::advancing(stage)
        .ok_or_else(|| refused("S6 is terminal and cannot publish another stage"))?;
    stage
        .apply(event)
        .map_err(|refused_by_machine| refused(&refused_by_machine.to_string()))
}

/// The proof each completed stage's explicit successor must carry.
fn ensure_successor_proof(
    stage: SemanticStage,
    successor: &SemanticStageIntent,
    derived: Option<&SemanticStageIntent>,
) -> Result<(), SemanticCodeError> {
    match stage {
        SemanticStage::SourceCommit
        | SemanticStage::GraphProjection
        | SemanticStage::LexicalIndex => ensure(
            derived == Some(successor),
            "successor intent does not carry the exact stage receipt proof",
        ),
        SemanticStage::Vector => ensure(
            successor.stage == next_stage(stage)? && has_complete_coverage(successor),
            "S4 successor must be a complete S5 generation-coverage intent",
        ),
        SemanticStage::AnnIndex => ensure(
            successor.stage == next_stage(stage)? && is_activation_successor(successor),
            "S5 successor must be the generation-scoped S6 activation intent",
        ),
        SemanticStage::ReconcileAndActivate => {
            Err(refused("S6 is terminal and cannot publish another stage"))
        }
    }
}

/// An S5 intent whose predecessor is the complete vector coverage checkpoint
/// of its own generation.
fn has_complete_coverage(successor: &SemanticStageIntent) -> bool {
    let SemanticStagePredecessor::GenerationCoverage { checkpoint } = &successor.predecessor else {
        return false;
    };
    checkpoint.require_complete().is_ok()
        && (
            checkpoint.binding_id.as_str(),
            checkpoint.binding_digest,
            checkpoint.generation,
            checkpoint.source_revision.as_str(),
        ) == (
            successor.binding_id.as_str(),
            successor.binding_digest,
            successor.generation,
            successor.source_revision.as_str(),
        )
}

fn is_activation_successor(successor: &SemanticStageIntent) -> bool {
    successor.stage == SemanticStage::ReconcileAndActivate
        && matches!(successor.scope, SemanticStageScope::Generation)
        && matches!(
            successor.predecessor,
            SemanticStagePredecessor::Activation { .. }
        )
}
