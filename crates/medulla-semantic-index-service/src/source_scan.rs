use super::*;
use medulla_ann_codes::semantic_ann_codes::RefusalCause;

impl SemanticIndexService {
    pub(super) fn admit_sql_source_page(
        &self,
        binding: &SemanticBinding,
        resolved_source_scope_digest: SemanticDigest,
        record: &MutationOutboxRecord,
        page: &SemanticSqlSourceReadPage,
        now_ms: u64,
    ) -> Result<SemanticSqlSourcePageAdmission, SemanticCodeError> {
        validate_page_revision_against_binding(binding, &page.source_revision)?;
        let mut receipts = Vec::with_capacity(page.sources.len());
        for source in &page.sources {
            let source_entity_id = source.source_entity_id();
            if source.is_tombstone()
                && !self
                    .store
                    .source_entity_exists(binding.generation, &source_entity_id)?
            {
                return Err(SemanticCodeError::refusal(
                    RefusalCause::SourceInconsistent,
                    "authoritative SQL source tombstone names no durable prior entity".to_string(),
                ));
            }
            receipts.push(self.admit_sql_source_dirty(
                binding,
                resolved_source_scope_digest,
                record,
                source,
                now_ms,
            )?);
        }
        Ok(SemanticSqlSourcePageAdmission {
            receipts,
            next_cursor: page.next_cursor.clone(),
            complete: page.complete,
        })
    }

    pub(super) fn resume_tombstone_reconciliation(
        &self,
        binding: &SemanticBinding,
        scope_digest: SemanticDigest,
        record: &MutationOutboxRecord,
        checkpoint: Option<&SemanticSourceReconciliationCheckpoint>,
        now_ms: u64,
    ) -> Result<Option<SemanticSqlSourceReconciliationAdmission>, SemanticCodeError> {
        let Some(existing) = checkpoint else {
            return Ok(None);
        };
        validate_checkpoint_against_binding(binding, existing)?;
        if !matches!(
            &existing.phase,
            SemanticSourceReconciliationPhase::FinalizingTombstones
        ) {
            return Ok(None);
        }
        self.finalize_source_reconciliation(
            binding,
            scope_digest,
            record,
            existing.clone(),
            Vec::new(),
            now_ms,
        )
        .map(Some)
    }

    pub(super) fn load_checkpoint_for_wakeup(
        &self,
        binding: &SemanticBinding,
        wakeup_digest: SemanticDigest,
    ) -> Result<ReconciliationCheckpointState, SemanticCodeError> {
        let checkpoint = self
            .store
            .read_source_reconciliation_checkpoint(binding.generation)?;
        let Some(existing) = checkpoint else {
            return Ok(ReconciliationCheckpointState::Owned(None));
        };
        validate_checkpoint_against_binding(binding, &existing)?;
        if checkpoint_matches_wakeup(&existing, wakeup_digest) {
            return Ok(ReconciliationCheckpointState::Owned(Some(existing)));
        }
        // Keep the older checkpoint owned by its durable outbox record.  A
        // mismatching wakeup is explicitly pending, so alternating retries
        // cannot clear/restart one another's bounded continuation.
        Ok(ReconciliationCheckpointState::Pending(admission_result(
            Vec::new(),
            &existing,
            false,
        )?))
    }

    pub(super) fn persist_scan_budget_checkpoint(
        &self,
        binding: &SemanticBinding,
        previous_revision: Option<&str>,
        cursor: Option<Vec<u8>>,
        checkpoint: Option<&SemanticSourceReconciliationCheckpoint>,
        receipts: Vec<SemanticMutationReceipt>,
    ) -> Result<SemanticSqlSourceReconciliationAdmission, SemanticCodeError> {
        let state = checkpoint_for_scan(
            previous_revision.ok_or_else(|| {
                SemanticCodeError::Corrupt(
                    "source page had no canonical revision after validation".to_string(),
                )
            })?,
            cursor,
            checkpoint,
        )?;
        // All pages before this cursor were admitted before it advanced. If
        // the process dies between those native commits, retry replays the
        // deterministic S1 rows instead of skipping them.
        self.store.write_source_reconciliation_checkpoint(
            binding.generation,
            checkpoint,
            SemanticSourceReconciliationEvent::AdvanceScan,
            &state,
        )?;
        admission_result(receipts, &state, false)
    }

    pub(super) fn persist_partial_reconciliation_page(
        &self,
        binding: &SemanticBinding,
        checkpoint: Option<&SemanticSourceReconciliationCheckpoint>,
        scanned: ScannedPage<'_>,
        progress: SourceScanProgress<'_>,
        budget: &ReconciliationTurnBudget,
        receipts: Vec<SemanticMutationReceipt>,
    ) -> Result<PartialReconciliationProgress, SemanticCodeError> {
        let ScannedPage { page, cursor } = scanned;
        let SourceScanProgress {
            source_wakeup_digest,
            source_revision,
            rows_seen,
            source_bytes_seen,
            pages_seen,
        } = progress;
        let next_cursor = page.next_cursor.clone().ok_or_else(|| {
            SemanticCodeError::Corrupt(
                "validated partial source page lost its continuation cursor".to_string(),
            )
        })?;
        if cursor == Some(next_cursor.as_slice()) {
            return Err(SemanticCodeError::refusal(
                RefusalCause::SourceInconsistent,
                "authoritative SQL source cursor did not advance".to_string(),
            ));
        }
        let state = SemanticSourceReconciliationCheckpoint {
            source_wakeup_digest,
            source_revision: source_revision.to_string(),
            phase: SemanticSourceReconciliationPhase::Scanning,
            source_cursor: Some(next_cursor.clone()),
            prior_cursor: None,
            rows_seen,
            source_bytes_seen,
            pages_seen,
            complete_snapshot_receipt_digest: None,
        };
        self.store.write_source_reconciliation_checkpoint(
            binding.generation,
            checkpoint,
            SemanticSourceReconciliationEvent::AdvanceScan,
            &state,
        )?;
        if budget.exhausted() {
            return admission_result(receipts, &state, false)
                .map(PartialReconciliationProgress::Yield);
        }
        Ok(PartialReconciliationProgress::Continue {
            checkpoint: state,
            cursor: next_cursor,
            receipts,
        })
    }

    pub(super) fn admit_missing_tombstones(
        &self,
        wakeup: AdmittedSourceWakeup<'_>,
        state: &SemanticSourceReconciliationCheckpoint,
        source_entities: &[String],
        mut receipts: Vec<SemanticMutationReceipt>,
        now_ms: u64,
    ) -> Result<Vec<SemanticMutationReceipt>, SemanticCodeError> {
        let AdmittedSourceWakeup {
            binding,
            scope_digest,
            record,
        } = wakeup;
        // The complete-read proof is READ OFF the checkpoint rather than passed
        // beside it. It used to be both, and two authorities for one fact can
        // disagree: a caller could hand a proof from one snapshot next to a
        // checkpoint recording another.
        let complete_receipt = state.complete_snapshot_receipt_digest.ok_or_else(|| {
            SemanticCodeError::Corrupt(
                "tombstone reconciliation checkpoint has no complete read proof".to_string(),
            )
        })?;
        for source_entity_id in source_entities {
            if self.store.source_entity_seen_at_revision(
                binding.generation,
                source_entity_id,
                &state.source_revision,
            )? {
                continue;
            }
            let proof = sql_source_deletion_proof(
                source_entity_id,
                &state.source_revision,
                complete_receipt,
            );
            let intent = coalesce_sql_source_tombstone_to_s1(
                binding,
                scope_digest,
                record,
                source_entity_id,
                &state.source_revision,
                proof,
            )
            .map_err(|error| {
                SemanticCodeError::refusal(
                    RefusalCause::SourceInconsistent,
                    format!("authoritative SQL deletion proof rejected: {error:?}"),
                )
            })?;
            receipts.push(
                self.store
                    .enqueue_reconciliation_tombstone(&intent, state, now_ms)?,
            );
        }
        Ok(receipts)
    }

    /// Reuse the durable binding and native-scope checks across page, snapshot,
    /// and single-row SQL wakeups. No source read runs before these checks.
    pub(super) fn validated_source_wakeup(
        &self,
        record: &MutationOutboxRecord,
    ) -> Result<(SemanticBinding, SemanticDigest, SemanticSourceDirtyIntent), SemanticCodeError>
    {
        let binding = self
            .store
            .read_binding()?
            .ok_or(SemanticCodeError::SourceRefused(
                SourceRefusal::BindingAbsent,
            ))?;
        let scope_digest = SemanticDigest::from_bytes(*record.identity.binding_digest().as_bytes());
        let wakeup = validate_source_dirty_record(&binding, scope_digest, record)
            .map_err(|_| SemanticCodeError::SourceRefused(SourceRefusal::WakeupRejected))?;
        Ok((binding, scope_digest, wakeup))
    }

    /// Read and validate an authoritative page only after wakeup admission.
    pub(super) fn validated_source_page(
        &self,
        binding: &SemanticBinding,
        wakeup: &SemanticSourceDirtyIntent,
        record: &MutationOutboxRecord,
        read_port: &dyn SemanticSqlSourceReadPort,
        cursor: Option<&[u8]>,
    ) -> Result<SemanticSqlSourceReadPage, SemanticCodeError> {
        let page = read_port
            .read_current_sql_source_page(binding, wakeup, record, cursor)
            .map_err(|_| SemanticCodeError::SourceRefused(SourceRefusal::ReadRejected))?;
        page.validate()
            .map_err(|_| SemanticCodeError::SourceRefused(SourceRefusal::PageInvalid))?;
        validate_page_revision_against_binding(binding, &page.source_revision)?;
        Ok(page)
    }

    /// Resolve one bounded SQL wakeup page against the binding already
    /// admitted in this owner. Each row is admitted through the same durable
    /// S1 path; retrying a partially committed page replays already admitted
    /// row intents before continuing with the opaque cursor.
    pub fn admit_sql_source_dirty_page(
        &self,
        record: &MutationOutboxRecord,
        read_port: &dyn SemanticSqlSourceReadPort,
        cursor: Option<&[u8]>,
        now_ms: u64,
    ) -> Result<SemanticSqlSourcePageAdmission, SemanticCodeError> {
        let (binding, scope_digest, wakeup) = self.validated_source_wakeup(record)?;
        let page = self.validated_source_page(&binding, &wakeup, record, read_port, cursor)?;
        let binding = self.advance_graph_head(binding, &page, now_ms)?;
        self.admit_sql_source_page(&binding, scope_digest, record, &page, now_ms)
    }

    /// A `Live` or `Building` graph-sourced head whose source moved on: the next generation
    /// pinned to the revision the page observed becomes the head, and the page is admitted into
    /// it (MEDULLA-FEDERATED-QUERY-R756.2). Every entity of the page, one that was indexed before
    /// and one that is new alike, is admitted into that one generation, so an entity edited after
    /// its first index is indexed again. The live generation keeps serving until the new one
    /// activates; a building generation is superseded, its leases that remain are fenced by
    /// generation. Any other head, and any SQL-sourced binding (whose refresh an external worker
    /// drives through `RefreshBinding`), is returned unchanged.
    fn advance_graph_head(
        &self,
        binding: SemanticBinding,
        page: &SemanticSqlSourceReadPage,
        now_ms: u64,
    ) -> Result<SemanticBinding, SemanticCodeError> {
        if !matches!(
            binding.durable_state,
            SemanticBindingState::Live | SemanticBindingState::Building
        ) || !graph_source_moved(&binding, page)
        {
            return Ok(binding);
        }
        let replacement = binding
            .pinned_successor(&page.source_revision)
            .map_err(|error| {
                SemanticCodeError::refusal(
                    RefusalCause::ContractRejected,
                    format!("semantic advance rejected: {error:?}"),
                )
            })?;
        let key = format!(
            "engine-semantic-advance:{}:{}",
            binding.binding_id, replacement.binding_digest
        );
        self.rebase_binding_operation(
            binding.generation,
            &replacement,
            now_ms,
            "engine:semantic-index",
            &key,
            medulla_method_contract::contract::Nonce::minted(),
        )?;
        self.store
            .read_binding()?
            .ok_or(SemanticCodeError::SourceRefused(
                SourceRefusal::BindingAbsent,
            ))
    }
}

/// Whether `binding` is graph-sourced and `page` observed a source revision newer than the one
/// the binding is pinned to.
fn graph_source_moved(binding: &SemanticBinding, page: &SemanticSqlSourceReadPage) -> bool {
    use medulla_index_types::semantic_index::{BuildableSelector, SemanticSourceRevision};
    if !matches!(
        binding.source_selector.require_buildable(),
        Ok(BuildableSelector::Graph(_))
    ) {
        return false;
    }
    match (
        SemanticSourceRevision::parse(&page.source_revision),
        SemanticSourceRevision::parse(&binding.source_revision),
    ) {
        (Some(observed), Some(held)) => observed.epoch > held.epoch,
        _ => false,
    }
}
