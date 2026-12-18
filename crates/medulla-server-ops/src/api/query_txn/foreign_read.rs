//! Server side of the host-driven bounded foreign-read lifecycle.
//!
//! The host owns the connector call.  This module owns only the authenticated
//! execution handle, its approval identity, bounded pages, and the request
//! scoped `ForeignSource` that the existing UQL/plan executor consumes.
//!
//! The current `RowSet` currency carries only `(id, score)`. This leaf validates
//! and bounds the source-provided provenance references, but deliberately does
//! not claim the R722.5 answer-provenance projection; that remains a separate
//! result/projection leaf until the existing column/evidence path is wired.

use std::collections::BTreeMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use dashmap::DashMap;
use medulla_catalog_types::connector_pack::ConnectorPackSourceApprovalResult;
use medulla_catalog_types::{
    foreign_read::ForeignReadAbortRequest, foreign_read::ForeignReadAbortResult,
    foreign_read::ForeignReadChunkRequest, foreign_read::ForeignReadChunkResult,
    foreign_read::ForeignReadCompleteRequest, foreign_read::ForeignReadCompleteResult,
    foreign_read::ForeignReadExecutionRef, foreign_read::ForeignReadLimits,
    foreign_read::ForeignReadRow, foreign_read::ForeignReadSourceIdentity,
};
use medulla_types_contract::contract::Digest256;

use super::foreign_catalog::{ForeignSourceCatalog, OwnedForeignRegistry};
use super::session_machine::{SessionEvent, SessionState};
use medulla_isolation::isolation::IsolationLayer;
use medulla_server_api::api::persistence::SourceApprovalStore;
use medulla_server_api_knob_config::carrier::CarrierAuthority;

/// Resolves the approved `owl:sameAs` components around a set of seed node ids.
pub type SameAsResolver = Arc<
    dyn Fn(&[String]) -> medulla_catalog_source_types::entity_link_proposal::SameAsComponents
        + Send
        + Sync,
>;

/// Owner-controlled dependencies used to revalidate and bind completed reads.
pub struct ForeignBindingContext<'a> {
    pub catalog: &'a ForeignSourceCatalog,
    pub store: &'a dyn SourceApprovalStore,
    pub isolation: &'a IsolationLayer,
    /// MEDULLA-CQ-XSRC-R004.5: reads the approved `owl:sameAs` components around the given
    /// seed node ids. A bind of two or more executions calls it once, with the node of every
    /// row it reads; a single-execution bind leaves it `None` and keeps the host's row ids.
    pub same_as: Option<SameAsResolver>,
}

const MAX_SESSIONS: usize = 1_024;
// A process-wide cap protects the page cache when many otherwise-valid
// executions each stay below their per-execution limit. The budget is held
// until a handle is removed or expires; it is never inferred from caller
// supplied limits.
const MAX_TOTAL_ROWS: u64 = 1_000_000;
const MAX_TOTAL_BYTES: u64 = 256 * 1024 * 1024;
const MAX_ID_BYTES: usize = 64 * 1024;
const MAX_COLUMNS: usize = 128;
const MAX_COLUMN_NAME_BYTES: usize = 256;
const MAX_COLUMN_VALUE_BYTES: usize = 64 * 1024;
const MAX_PROVENANCE_ITEMS: usize = 32;
const MAX_PROVENANCE_BYTES: usize = 4 * 1024;

struct SessionRecord {
    owner_scope: String,
    effective_actor_scope: String,
    delegation_digest: Digest256,
    authority_digest: Digest256,
    source_name: String,
    source_identity: ForeignReadSourceIdentity,
    /// MEDULLA-FEDERATED-QUERY-R053.701: the server-derived submission id of a
    /// job-form execution; a resubmission in the same owner scope resumes it.
    submission_id: Option<String>,
    approval: ConnectorPackSourceApprovalResult,
    plan_digest: Digest256,
    query_digest: Digest256,
    limits: ForeignReadLimits,
    expires_at: Instant,
    #[allow(dead_code)] // wall-clock deadline recorded beside the monotonic expires_at
    expires_at_ms: u64,
    next_sequence: u64,
    total_rows: u64,
    total_bytes: u64,
    rows: Vec<BufferedForeignRow>,
    state: SessionState,
    consumed: bool,
}

#[derive(Clone)]
struct BufferedForeignRow {
    id: String,
    score: Option<f32>,
    columns: std::collections::BTreeMap<String, serde_json::Value>,
    provenance: Vec<String>,
}

/// What an open (or a resumed submission) hands back.
pub struct OpenedForeignRead {
    pub execution: ForeignReadExecutionRef,
    pub expires_at_ms: u64,
    pub next_sequence: u64,
    pub source_identity: ForeignReadSourceIdentity,
    /// True when an identical submission already had a live execution.
    pub resumed: bool,
}

/// Process-local bounded execution handles. Durable approval and catalog state
/// remain authoritative; this map is only the in-flight page buffer.
pub struct ForeignReadSessions {
    next_id: AtomicU64,
    sessions: DashMap<u64, Arc<Mutex<SessionRecord>>>,
    admission: Mutex<()>,
    budget: Mutex<GlobalBudget>,
}

#[derive(Default)]
struct GlobalBudget {
    rows: u64,
    bytes: u64,
}

impl Default for ForeignReadSessions {
    fn default() -> Self {
        Self {
            next_id: AtomicU64::new(1),
            sessions: DashMap::new(),
            admission: Mutex::new(()),
            budget: Mutex::new(GlobalBudget::default()),
        }
    }
}

impl ForeignReadSessions {
    pub fn open(
        &self,
        caller: &CarrierAuthority,
        source_name: String,
        approval: ConnectorPackSourceApprovalResult,
        plan_digest: Digest256,
        query_digest: Digest256,
        limits: ForeignReadLimits,
    ) -> Result<(ForeignReadExecutionRef, u64, ForeignReadSourceIdentity), String> {
        let opened = self.open_submission(
            caller,
            source_name,
            approval,
            plan_digest,
            query_digest,
            limits,
            None,
        )?;
        Ok((
            opened.execution,
            opened.expires_at_ms,
            opened.source_identity,
        ))
    }

    /// MEDULLA-FEDERATED-QUERY-R053.701: open an execution, or -- when
    /// `submission_id` names a live execution this caller already opened --
    /// resume it: one submission id is one run, never a second execution.
    /// The lookup is keyed by the caller's owner and effective-actor scope, so
    /// another owner's identical submission never sees this execution.
    #[allow(clippy::too_many_arguments)]
    pub fn open_submission(
        &self,
        caller: &CarrierAuthority,
        source_name: String,
        approval: ConnectorPackSourceApprovalResult,
        plan_digest: Digest256,
        query_digest: Digest256,
        limits: ForeignReadLimits,
        submission_id: Option<String>,
    ) -> Result<OpenedForeignRead, String> {
        limits.validate()?;
        if source_name.is_empty() || source_name.len() > MAX_ID_BYTES {
            return Err("INVALID_ARGUMENT: foreign read source_name is empty or too large".into());
        }
        let source_identity = ForeignReadSourceIdentity::from_approval(&approval)?;
        let _admission = self
            .admission
            .lock()
            .map_err(|_| "INTERNAL: foreign read admission lock poisoned".to_string())?;
        self.reap_expired();
        if let Some(id) = submission_id.as_deref() {
            for entry in self.sessions.iter() {
                let record = lock(entry.value())?;
                if record.submission_id.as_deref() == Some(id)
                    && record.owner_scope == caller.owner_scope()
                    && record.effective_actor_scope == caller.effective_actor_scope()
                    && record.state != SessionState::Aborted
                    && self.check_expiry(&record).is_ok()
                {
                    return Ok(OpenedForeignRead {
                        execution: ForeignReadExecutionRef {
                            execution_id: *entry.key(),
                            query_digest: record.query_digest,
                        },
                        expires_at_ms: record.expires_at_ms,
                        next_sequence: record.next_sequence,
                        source_identity: record.source_identity.clone(),
                        resumed: true,
                    });
                }
            }
        }
        if self.sessions.len() >= MAX_SESSIONS {
            return Err("ENGINE_RESOURCE_EXHAUSTED: too many foreign read executions".into());
        }
        let execution_id = self.next_id.fetch_add(1, Ordering::Relaxed);
        if execution_id == 0 {
            return Err("INTERNAL: foreign read execution id exhausted".into());
        }
        let expires_at = Instant::now() + Duration::from_millis(limits.deadline_ms);
        let expires_at_ms = now_ms().saturating_add(limits.deadline_ms);
        let record = Arc::new(Mutex::new(SessionRecord {
            owner_scope: caller.owner_scope().to_string(),
            effective_actor_scope: caller.effective_actor_scope().to_string(),
            delegation_digest: caller.delegation_digest(),
            authority_digest: caller.authority_digest(),
            source_name,
            source_identity: source_identity.clone(),
            submission_id,
            approval,
            plan_digest,
            query_digest,
            limits,
            expires_at,
            expires_at_ms,
            next_sequence: 0,
            total_rows: 0,
            total_bytes: 0,
            rows: Vec::new(),
            state: SessionState::Open,
            consumed: false,
        }));
        self.sessions.insert(execution_id, Arc::clone(&record));
        Ok(OpenedForeignRead {
            execution: ForeignReadExecutionRef {
                execution_id,
                query_digest,
            },
            expires_at_ms,
            next_sequence: 0,
            source_identity,
            resumed: false,
        })
    }

    pub fn remove(&self, execution_id: u64) {
        let Some((_, record)) = self.sessions.remove(&execution_id) else {
            return;
        };
        let Ok(record) = record.lock() else {
            return;
        };
        let Ok(mut budget) = self.budget.lock() else {
            return;
        };
        budget.rows = budget.rows.saturating_sub(record.total_rows);
        budget.bytes = budget.bytes.saturating_sub(record.total_bytes);
    }

    pub fn page_source(
        &self,
        execution_id: u64,
    ) -> Result<medulla_federation_engine::federation::SharedForeignSource, String> {
        let record = self
            .sessions
            .get(&execution_id)
            .map(|entry| Arc::clone(entry.value()))
            .ok_or_else(|| "FOREIGN_READ_NOT_FOUND: execution handle is unknown".to_string())?;
        Ok(Arc::new(PageBackedSource {
            record: Arc::downgrade(&record),
            canonical: None,
        }))
    }

    pub fn append(
        &self,
        caller: &CarrierAuthority,
        store: &dyn SourceApprovalStore,
        catalog: &ForeignSourceCatalog,
        request: ForeignReadChunkRequest,
    ) -> Result<ForeignReadChunkResult, String> {
        let record = self.record_for(caller, request.execution)?;
        self.revalidate_phase(caller, store, catalog, &record)?;
        self.append_inner(request, record)
    }

    #[cfg(test)]
    fn append_for_test(
        &self,
        caller: &CarrierAuthority,
        request: ForeignReadChunkRequest,
    ) -> Result<ForeignReadChunkResult, String> {
        let record = self.record_for(caller, request.execution)?;
        self.append_inner(request, record)
    }

    #[cfg(test)]
    fn complete_for_test(
        &self,
        caller: &CarrierAuthority,
        request: ForeignReadCompleteRequest,
    ) -> Result<ForeignReadCompleteResult, String> {
        let record: Arc<Mutex<SessionRecord>> = self.record_for(caller, request.execution)?;
        let mut guard = lock(&record)?;
        let record: &mut SessionRecord = &mut guard;
        self.check_open(record, request.execution, request.sequence)?;
        self.check_expiry(record)?;
        record.state = record
            .state
            .apply(SessionEvent::Complete)
            .map_err(|refused| refused.to_string())?;
        Ok(ForeignReadCompleteResult {
            execution: request.execution,
            sequence: request.sequence,
            total_rows: record.total_rows,
            total_bytes: record.total_bytes,
        })
    }

    #[cfg(test)]
    fn abort_for_test(
        &self,
        caller: &CarrierAuthority,
        request: ForeignReadAbortRequest,
    ) -> Result<ForeignReadAbortResult, String> {
        let record: Arc<Mutex<SessionRecord>> = self.record_for(caller, request.execution)?;
        let mut guard = lock(&record)?;
        let record: &mut SessionRecord = &mut guard;
        self.check_open(record, request.execution, request.sequence)?;
        self.check_expiry(record)?;
        if request.reason.is_empty() || request.reason.len() > MAX_ID_BYTES {
            return Err("INVALID_ARGUMENT: foreign read abort reason is empty or too large".into());
        }
        record.state = record
            .state
            .apply(SessionEvent::Abort)
            .map_err(|refused| refused.to_string())?;
        Ok(ForeignReadAbortResult {
            execution: request.execution,
            sequence: request.sequence,
            reason: request.reason,
        })
    }

    fn append_inner(
        &self,
        request: ForeignReadChunkRequest,
        record: Arc<Mutex<SessionRecord>>,
    ) -> Result<ForeignReadChunkResult, String> {
        let mut record = lock(&record)?;
        self.check_open(&record, request.execution, request.sequence)?;
        self.check_expiry(&record)?;
        if request.rows.is_empty() {
            return Err(
                "INVALID_ARGUMENT: foreign read chunk must contain at least one row".into(),
            );
        }
        if request.source_identity != record.source_identity {
            return Err(
                "FOREIGN_READ_SOURCE_IDENTITY_MISMATCH: chunk source identity differs".into(),
            );
        }
        if request.rows.len() > record.limits.chunk_rows as usize {
            return Err("ENGINE_RESOURCE_EXHAUSTED: foreign read chunk exceeds row limit".into());
        }
        let chunk_bytes = encoded_rows_bytes(&request.rows)?;
        if chunk_bytes > u64::from(record.limits.chunk_bytes) {
            return Err("ENGINE_RESOURCE_EXHAUSTED: foreign read chunk exceeds byte limit".into());
        }
        if record.total_rows.saturating_add(request.rows.len() as u64)
            > u64::from(record.limits.max_rows)
        {
            return Err("ENGINE_RESOURCE_EXHAUSTED: foreign read exceeds max_rows".into());
        }
        if record.total_bytes.saturating_add(chunk_bytes) > record.limits.max_bytes {
            return Err("ENGINE_RESOURCE_EXHAUSTED: foreign read exceeds max_bytes".into());
        }
        for row in &request.rows {
            validate_row(row)?;
        }
        let row_count = request.rows.len() as u64;
        self.reserve_budget(row_count, chunk_bytes)?;
        for row in &request.rows {
            record.rows.push(BufferedForeignRow {
                id: row.id.clone(),
                score: row.score,
                columns: row.columns.clone(),
                provenance: row.provenance.clone(),
            });
        }
        record.total_rows += row_count;
        record.total_bytes += chunk_bytes;
        record.next_sequence += 1;
        Ok(ForeignReadChunkResult {
            execution: request.execution,
            sequence: request.sequence,
            accepted_rows: request.rows.len() as u32,
            total_rows: record.total_rows,
            total_bytes: record.total_bytes,
            next_sequence: record.next_sequence,
        })
    }

    pub fn complete(
        &self,
        caller: &CarrierAuthority,
        store: &dyn SourceApprovalStore,
        catalog: &ForeignSourceCatalog,
        request: ForeignReadCompleteRequest,
    ) -> Result<ForeignReadCompleteResult, String> {
        let record: Arc<Mutex<SessionRecord>> = self.record_for(caller, request.execution)?;
        self.revalidate_phase(caller, store, catalog, &record)?;
        let mut guard = lock(&record)?;
        let record: &mut SessionRecord = &mut guard;
        self.check_open(record, request.execution, request.sequence)?;
        self.check_expiry(record)?;
        record.state = record
            .state
            .apply(SessionEvent::Complete)
            .map_err(|refused| refused.to_string())?;
        Ok(ForeignReadCompleteResult {
            execution: request.execution,
            sequence: request.sequence,
            total_rows: record.total_rows,
            total_bytes: record.total_bytes,
        })
    }

    pub fn abort(
        &self,
        caller: &CarrierAuthority,
        store: &dyn SourceApprovalStore,
        catalog: &ForeignSourceCatalog,
        request: ForeignReadAbortRequest,
    ) -> Result<ForeignReadAbortResult, String> {
        let record: Arc<Mutex<SessionRecord>> = self.record_for(caller, request.execution)?;
        self.revalidate_phase(caller, store, catalog, &record)?;
        let mut guard = lock(&record)?;
        let record: &mut SessionRecord = &mut guard;
        self.check_open(record, request.execution, request.sequence)?;
        self.check_expiry(record)?;
        if request.reason.is_empty() || request.reason.len() > MAX_ID_BYTES {
            return Err("INVALID_ARGUMENT: foreign read abort reason is empty or too large".into());
        }
        record.state = record
            .state
            .apply(SessionEvent::Abort)
            .map_err(|refused| refused.to_string())?;
        Ok(ForeignReadAbortResult {
            execution: request.execution,
            sequence: request.sequence,
            reason: request.reason,
        })
    }

    /// Take the rows of one completed execution for a source sync
    /// (MEDULLA-SRC-AUTH-R012.6). The execution must belong to the caller, be
    /// complete, unconsumed and pinned to `request_digest` (the digest the host
    /// opened it with for this connection and class). It is consumed exactly
    /// once and its buffer budget is released. Returns the source name the
    /// approval pinned and every row's id and mapping-approved cells.
    pub fn take_sync_rows(
        &self,
        caller: &CarrierAuthority,
        execution: ForeignReadExecutionRef,
        request_digest: Digest256,
    ) -> Result<(String, Vec<ForeignReadRow>), String> {
        let handle = self.record_for(caller, execution)?;
        let (source_name, rows) = {
            let mut record = lock(&handle)?;
            if record.plan_digest != request_digest {
                return Err("FOREIGN_READ_PLAN_MISMATCH: sync request digest differs".into());
            }
            if record.state != SessionState::Complete {
                return Err("FOREIGN_READ_NOT_COMPLETE: source pages are not complete".into());
            }
            if record.consumed {
                return Err("FOREIGN_READ_REPLAY: execution was already consumed".into());
            }
            record.consumed = true;
            let rows = record
                .rows
                .iter()
                .map(|row| ForeignReadRow {
                    id: row.id.clone(),
                    score: row.score,
                    columns: row.columns.clone(),
                    provenance: row.provenance.clone(),
                })
                .collect::<Vec<_>>();
            (record.source_name.clone(), rows)
        };
        self.remove(execution.execution_id);
        Ok((source_name, rows))
    }

    /// Revalidate the one authoritative approval/catalog and return a registry
    /// whose named source is the completed page buffer.
    pub fn bind_for_query(
        &self,
        caller: &CarrierAuthority,
        execution: ForeignReadExecutionRef,
        plan_digest: Digest256,
        catalog: &ForeignSourceCatalog,
        store: &dyn SourceApprovalStore,
        isolation: &IsolationLayer,
    ) -> Result<OwnedForeignRegistry, String> {
        let record_handle = self.record_for(caller, execution)?;
        let mut record = lock(&record_handle)?;
        if record.plan_digest != plan_digest {
            return Err("FOREIGN_READ_PLAN_MISMATCH: query plan digest differs".into());
        }
        if record.state != SessionState::Complete {
            return Err("FOREIGN_READ_NOT_COMPLETE: source pages are not complete".into());
        }
        if record.consumed {
            return Err("FOREIGN_READ_REPLAY: execution was already consumed".into());
        }
        record.consumed = true;
        let source_name = record.source_name.clone();
        let approval = record.approval.clone();
        let page_source = Arc::new(PageBackedSource {
            record: Arc::downgrade(&record_handle),
            canonical: None,
        });
        drop(record);
        catalog.bind_registered_for(
            caller,
            store,
            isolation,
            &approval,
            &source_name,
            page_source,
        )
    }

    /// Atomically bind bounded, distinct completed executions to one plan.
    /// Every session and durable approval is revalidated before any is consumed.
    pub fn bind_many_for_query(
        &self,
        caller: &CarrierAuthority,
        executions: &[ForeignReadExecutionRef],
        plan: &medulla_query_types::wire::Plan,
        plan_digest: Digest256,
        binding: ForeignBindingContext<'_>,
    ) -> Result<OwnedForeignRegistry, String> {
        if executions.is_empty() || executions.len() > 16 {
            return Err("INVALID_ARGUMENT: foreign execution count is out of bounds".into());
        }
        let mut ordered = executions.to_vec();
        ordered.sort_by_key(|execution| execution.execution_id);
        if ordered
            .windows(2)
            .any(|pair| pair[0].execution_id == pair[1].execution_id)
        {
            return Err("INVALID_ARGUMENT: repeated foreign execution".into());
        }
        let handles = ordered
            .iter()
            .map(|execution| self.record_for(caller, *execution))
            .collect::<Result<Vec<_>, _>>()?;
        // A stable lock order prevents two concurrent group binds from deadlocking.
        let mut records = handles
            .iter()
            .map(|handle| lock(handle))
            .collect::<Result<Vec<_>, _>>()?;
        let mut sources = Vec::with_capacity(records.len());
        // One resolution per query, over the nodes of every row this bind reads
        // (MEDULLA-CQ-XSRC-R004.5). A single execution has nothing to join across, so its
        // rows keep the ids the host supplied.
        let same_as = match (&binding.same_as, records.len() >= 2) {
            (Some(resolve), true) => {
                let seeds: Vec<String> = records
                    .iter()
                    .flat_map(|record| {
                        record
                            .rows
                            .iter()
                            .map(|row| format!("{}:{}", record.source_name, row.id))
                    })
                    .collect();
                let components = Arc::new(resolve(&seeds));
                let mut cells = LinkedCells::new();
                for record in &records {
                    for row in &record.rows {
                        cells
                            .entry(components.canonical_row_id(&record.source_name, &row.id))
                            .or_default()
                            .push((record.source_name.clone(), row.columns.clone()));
                    }
                }
                Some((components, Arc::new(cells)))
            }
            _ => None,
        };
        // The plan's source names include those inside a `UNION` or `FUSE` branch, as
        // the served leg that excludes unreadable sources reads them (MEDULLA-CQ-CONN-R090).
        let plan_names: std::collections::HashSet<String> =
            crate::api::query_txn::query_support::plan_foreign_names(&plan.ops)
                .into_iter()
                .collect();
        for (record, handle) in records.iter().zip(&handles) {
            self.check_expiry(record)?;
            if record.plan_digest != plan_digest {
                return Err("FOREIGN_READ_PLAN_MISMATCH: query plan digest differs".into());
            }
            if record.state != SessionState::Complete {
                return Err("FOREIGN_READ_NOT_COMPLETE: source pages are not complete".into());
            }
            if record.consumed {
                return Err("FOREIGN_READ_REPLAY: execution was already consumed".into());
            }
            if !plan_names.contains(&record.source_name) {
                return Err("FOREIGN_READ_UNUSED: execution source is absent from plan".into());
            }
            let driver: medulla_federation_engine::federation::SharedForeignSource =
                Arc::new(PageBackedSource {
                    record: Arc::downgrade(handle),
                    canonical: same_as.clone().map(|(components, cells)| LinkCanonical {
                        source: record.source_name.clone(),
                        components,
                        cells,
                    }),
                });
            sources.push((record.approval.clone(), record.source_name.clone(), driver));
        }
        let registry = binding.catalog.bind_registered_many(
            caller,
            binding.store,
            binding.isolation,
            &sources,
        )?;
        for record in &mut records {
            record.consumed = true;
        }
        Ok(registry)
    }

    fn record_for(
        &self,
        caller: &CarrierAuthority,
        execution: ForeignReadExecutionRef,
    ) -> Result<Arc<Mutex<SessionRecord>>, String> {
        let record = self
            .sessions
            .get(&execution.execution_id)
            .map(|entry| Arc::clone(entry.value()))
            .ok_or_else(|| "FOREIGN_READ_NOT_FOUND: execution handle is unknown".to_string())?;
        let guard = lock(&record)?;
        if guard.owner_scope != caller.owner_scope() {
            return Err("ACCESS_DENIED: foreign read belongs to another owner".into());
        }
        if guard.effective_actor_scope != caller.effective_actor_scope() {
            return Err("ACCESS_DENIED: foreign read belongs to another effective actor".into());
        }
        if guard.delegation_digest != caller.delegation_digest() {
            return Err("ACCESS_DENIED: foreign read delegation differs".into());
        }
        if guard.authority_digest != caller.authority_digest() {
            return Err("ACCESS_DENIED: foreign read authority differs".into());
        }
        if guard.query_digest != execution.query_digest {
            return Err("FOREIGN_READ_QUERY_MISMATCH: query digest differs".into());
        }
        self.check_expiry(&guard)?;
        drop(guard);
        Ok(record)
    }

    fn revalidate_phase(
        &self,
        caller: &CarrierAuthority,
        store: &dyn SourceApprovalStore,
        catalog: &ForeignSourceCatalog,
        record: &Arc<Mutex<SessionRecord>>,
    ) -> Result<(), String> {
        let (approval, source_name) = {
            let guard = lock(record)?;
            let (tenant, _) = caller.log_owner();
            if tenant != guard.approval.tenant_id {
                return Err("ACCESS_DENIED: source approval belongs to another tenant".into());
            }
            (guard.approval.clone(), guard.source_name.clone())
        };
        catalog.verify_registered_for(caller, store, &approval, &source_name)?;
        let current_identity = ForeignReadSourceIdentity::from_approval(&approval)?;
        let guard = lock(record)?;
        if current_identity != guard.source_identity {
            return Err("FOREIGN_READ_SOURCE_IDENTITY_STALE: source identity changed".into());
        }
        Ok(())
    }

    fn check_expiry(&self, record: &SessionRecord) -> Result<(), String> {
        if Instant::now() >= record.expires_at {
            return Err(format!(
                "{}: execution deadline elapsed",
                medulla_types_contract::contract::ServerErrorCode::ForeignReadExpired.as_str()
            ));
        }
        Ok(())
    }

    fn check_open(
        &self,
        record: &SessionRecord,
        execution: ForeignReadExecutionRef,
        sequence: u64,
    ) -> Result<(), String> {
        if record.state != SessionState::Open {
            return Err("FOREIGN_READ_TERMINAL: execution is already terminal".into());
        }
        if record.next_sequence != sequence {
            return Err("FOREIGN_READ_SEQUENCE: unexpected page sequence".into());
        }
        if record.query_digest != execution.query_digest {
            return Err("FOREIGN_READ_QUERY_MISMATCH: query digest differs".into());
        }
        Ok(())
    }

    fn reserve_budget(&self, rows: u64, bytes: u64) -> Result<(), String> {
        let mut budget = self
            .budget
            .lock()
            .map_err(|_| "INTERNAL: foreign read budget lock poisoned".to_string())?;
        let next_rows = budget.rows.checked_add(rows).ok_or_else(|| {
            "ENGINE_RESOURCE_EXHAUSTED: foreign read row budget overflow".to_string()
        })?;
        let next_bytes = budget.bytes.checked_add(bytes).ok_or_else(|| {
            "ENGINE_RESOURCE_EXHAUSTED: foreign read byte budget overflow".to_string()
        })?;
        if next_rows > MAX_TOTAL_ROWS {
            return Err(
                "ENGINE_RESOURCE_EXHAUSTED: foreign read process row budget exceeded".into(),
            );
        }
        if next_bytes > MAX_TOTAL_BYTES {
            return Err(
                "ENGINE_RESOURCE_EXHAUSTED: foreign read process byte budget exceeded".into(),
            );
        }
        budget.rows = next_rows;
        budget.bytes = next_bytes;
        Ok(())
    }

    fn reap_expired(&self) {
        let expired = self
            .sessions
            .iter()
            .filter_map(|entry| {
                let record = entry.value().lock().ok()?;
                (Instant::now() >= record.expires_at).then_some(*entry.key())
            })
            .collect::<Vec<_>>();
        for execution_id in expired {
            self.remove(execution_id);
        }
    }
}

/// The text a mapped cell contributes to an answer row's text channels: the
/// scalar's lexical form (MEDULLA-FEDERATED-QUERY-R722.5). Containers carry no
/// text cell, and a null cell contributes none, so both are left out.
fn scalar_cell_text(value: &serde_json::Value) -> Option<String> {
    match value {
        serde_json::Value::String(text) => Some(text.clone()),
        serde_json::Value::Number(number) => Some(number.to_string()),
        serde_json::Value::Bool(flag) => Some(flag.to_string()),
        serde_json::Value::Null | serde_json::Value::Array(_) | serde_json::Value::Object(_) => {
            None
        }
    }
}

/// The source callback is installed only after `ForeignSourceCatalog` has
/// revalidated the durable approval and current owner registration.
/// `fetch_columns` exposes the bounded connector/contract/mapping/fetch-time
/// metadata plus the mapped cells through the existing `ForeignRows`
/// projection; the RowSet path attaches the same cells as text channels
/// beside the provenance (MEDULLA-FEDERATED-QUERY-R722.5).
struct PageBackedSource {
    record: Weak<Mutex<SessionRecord>>,
    /// The link canonicalization of a bind of two or more executions; `None` keeps each row
    /// id and its cells as the host supplied them.
    canonical: Option<LinkCanonical>,
}

/// The mapped cells of every row of a canonicalized bind, by canonical row id, with the
/// source each came from.
type LinkedCells = BTreeMap<String, Vec<(String, BTreeMap<String, serde_json::Value>)>>;

/// What one source of a canonicalized bind needs: its own name, the components that
/// canonicalize its row ids and the cells of the rows linked to each of them.
#[derive(Clone)]
struct LinkCanonical {
    source: String,
    components: Arc<medulla_catalog_source_types::entity_link_proposal::SameAsComponents>,
    cells: Arc<LinkedCells>,
}

/// The names the answer's provenance reserves; a linked cell never takes one.
const RESERVED_CELLS: [&str; 5] = [
    "connector",
    "contract_iri",
    "mapping_iri",
    "fetch_time_ms",
    "provenance",
];

impl PageBackedSource {
    /// The id a row carries in the answer: its component's canonical node id when the
    /// bind is canonicalized (MEDULLA-CQ-XSRC-R004.5), the host's id otherwise.
    fn row_id(&self, id: &str) -> String {
        match &self.canonical {
            Some(link) => link.components.canonical_row_id(&link.source, id),
            None => id.to_string(),
        }
    }

    /// The cells of the rows other sources hold for the same linked record, for the names
    /// this row does not carry itself: the joined answer row shows every joined source's
    /// columns, and this row's own cells and provenance win every collision.
    fn linked_cells(
        &self,
        id: &str,
        own: &BTreeMap<String, serde_json::Value>,
    ) -> Vec<(String, serde_json::Value)> {
        let Some(link) = &self.canonical else {
            return Vec::new();
        };
        let canonical = link.components.canonical_row_id(&link.source, id);
        let mut extra: Vec<(String, serde_json::Value)> = Vec::new();
        for (source, cells) in link.cells.get(&canonical).into_iter().flatten() {
            if *source == link.source {
                continue;
            }
            for (name, value) in cells {
                if own.contains_key(name)
                    || RESERVED_CELLS.contains(&name.as_str())
                    || extra.iter().any(|(taken, _)| taken == name)
                {
                    continue;
                }
                extra.push((name.clone(), value.clone()));
            }
        }
        extra
    }
}

impl PageBackedSource {
    /// The cells of the rows other sources hold for the same linked record, each named
    /// `<source>.<column>` (MEDULLA-FEDERATED-QUERY-R758.3): a `RETURN` alias reads one source's
    /// own value, whatever the other sources call their columns.
    fn linked_qualified_cells(&self, id: &str) -> Vec<(String, serde_json::Value)> {
        let Some(link) = &self.canonical else {
            return Vec::new();
        };
        let canonical = link.components.canonical_row_id(&link.source, id);
        let mut qualified = Vec::new();
        for (source, cells) in link.cells.get(&canonical).into_iter().flatten() {
            if *source == link.source {
                continue;
            }
            for (name, value) in cells {
                if !RESERVED_CELLS.contains(&name.as_str()) {
                    qualified.push((format!("{source}.{name}"), value.clone()));
                }
            }
        }
        qualified
    }
}

impl medulla_federation_engine::federation::ForeignSource for PageBackedSource {
    fn fetch(&self) -> Result<medulla_exec_incremental::rowset::RowSet, String> {
        let record = self
            .record
            .upgrade()
            .ok_or_else(|| "FOREIGN_READ_NOT_FOUND: execution handle is unknown".to_string())?;
        let record = lock(&record)?;
        if Instant::now() >= record.expires_at {
            return Err(format!(
                "{}: execution deadline elapsed",
                medulla_types_contract::contract::ServerErrorCode::ForeignReadExpired.as_str()
            ));
        }
        if record.state != SessionState::Complete {
            return Err("FOREIGN_READ_NOT_COMPLETE: source pages are not complete".into());
        }
        // Every answer row carries its provenance as text channels so the served answer
        // can show where it came from (MEDULLA-FEDERATED-QUERY-R722.5). Nothing is stored.
        // The host-chunked mapping-approved scalar cells ride the same channels, so the
        // served answer exposes the connector's own recorded fields beside them; a cell
        // whose name a provenance name reserves is refused, the column path's own rule.
        let fetch_time_ms = now_ms().to_string();
        let connector = record.approval.connector.as_str().to_string();
        let contract_iri = record.approval.registration.contract_iri.clone();
        let mut texts = medulla_exec_incremental::rowset::TextChannels::new();
        for row in &record.rows {
            let provenance = serde_json::to_string(&row.provenance)
                .map_err(|error| format!("FOREIGN_READ_PROVENANCE: {error}"))?;
            let mut channels = std::collections::BTreeMap::from([
                ("connector".to_string(), connector.clone()),
                ("contract_iri".to_string(), contract_iri.clone()),
                ("mapping_iri".to_string(), contract_iri.clone()),
                ("fetch_time_ms".to_string(), fetch_time_ms.clone()),
                ("provenance".to_string(), provenance),
            ]);
            for (name, value) in &row.columns {
                let Some(text) = scalar_cell_text(value) else {
                    continue;
                };
                if channels.insert(name.clone(), text).is_some() {
                    return Err(format!(
                        "FOREIGN_READ_COLUMN_COLLISION: mapped cell '{name}' is reserved for answer provenance"
                    ));
                }
            }
            for (name, value) in self.linked_cells(&row.id, &row.columns) {
                if let Some(text) = scalar_cell_text(&value) {
                    channels.entry(name).or_insert(text);
                }
            }
            for (name, value) in &row.columns {
                if let Some(text) = scalar_cell_text(value) {
                    channels.insert(format!("{}.{name}", record.source_name), text);
                }
            }
            for (name, value) in self.linked_qualified_cells(&row.id) {
                if let Some(text) = scalar_cell_text(&value) {
                    channels.entry(name).or_insert(text);
                }
            }
            texts.insert(self.row_id(&row.id), channels);
        }
        Ok(medulla_exec_incremental::rowset::RowSet::from_rows(
            record
                .rows
                .iter()
                .map(|row| (self.row_id(&row.id), row.score)),
        )
        .with_texts(texts))
    }

    fn fetch_columns(
        &self,
    ) -> Result<medulla_federation_engine::federation_opt::ForeignRows, String> {
        let record = self
            .record
            .upgrade()
            .ok_or_else(|| "FOREIGN_READ_NOT_FOUND: execution handle is unknown".to_string())?;
        let record = lock(&record)?;
        if Instant::now() >= record.expires_at {
            return Err(format!(
                "{}: execution deadline elapsed",
                medulla_types_contract::contract::ServerErrorCode::ForeignReadExpired.as_str()
            ));
        }
        if record.state != SessionState::Complete {
            return Err("FOREIGN_READ_NOT_COMPLETE: source pages are not complete".into());
        }
        let fetch_time_ms = now_ms();
        let connector = record.approval.connector.as_str().to_string();
        let contract_iri = record.approval.registration.contract_iri.clone();
        // The SDK access contract's IRI is its virtual-mapping identity. The
        // registration's resource URI identifies the served MCP/API resource
        // and must not be relabeled as the mapping.
        let mapping_iri = contract_iri.clone();
        let rows = record
            .rows
            .iter()
            .map(|row| {
                let mut columns = row.columns.clone();
                for (name, value) in self.linked_cells(&row.id, &row.columns) {
                    columns.entry(name).or_insert(value);
                }
                for (name, value) in &row.columns {
                    columns.insert(format!("{}.{name}", record.source_name), value.clone());
                }
                for (name, value) in self.linked_qualified_cells(&row.id) {
                    columns.entry(name).or_insert(value);
                }
                for (name, value) in [
                    (
                        "connector",
                        serde_json::Value::String(connector.clone()),
                    ),
                    (
                        "contract_iri",
                        serde_json::Value::String(contract_iri.clone()),
                    ),
                    (
                        "mapping_iri",
                        serde_json::Value::String(mapping_iri.clone()),
                    ),
                    (
                        "fetch_time_ms",
                        serde_json::Value::Number(fetch_time_ms.into()),
                    ),
                    (
                        "provenance",
                        serde_json::Value::Array(
                            row.provenance
                                .iter()
                                .cloned()
                                .map(serde_json::Value::String)
                                .collect(),
                        ),
                    ),
                ] {
                    if columns.insert(name.to_string(), value).is_some() {
                        return Err(format!(
                            "FOREIGN_READ_COLUMN_COLLISION: mapped cell '{name}' is reserved for answer provenance"
                        ));
                    }
                }
                Ok(medulla_federation_engine::federation_opt::ForeignRow {
                    id: self.row_id(&row.id),
                    score: row.score,
                    columns,
                })
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(medulla_federation_engine::federation_opt::ForeignRows::from_rows(rows))
    }

    fn fetch_projected(
        &self,
        plan: &medulla_federation_engine::federation_opt::ColumnPlan,
    ) -> Result<medulla_federation_engine::federation_opt::ForeignRows, String> {
        // Reuse the same mapped-cell currency and local residual semantics as
        // SQL/HTTP foreign sources. The host has already supplied cells that
        // the approved connector mapping permits; this step only filters and
        // projects them according to the existing plan.
        Ok(plan.finish(self.fetch_columns()?))
    }
}

fn lock<T>(value: &Mutex<T>) -> Result<std::sync::MutexGuard<'_, T>, String> {
    value
        .lock()
        .map_err(|_| "INTERNAL: foreign read session lock poisoned".to_string())
}

fn encoded_rows_bytes(rows: &[ForeignReadRow]) -> Result<u64, String> {
    rmp_serde::to_vec_named(rows)
        .map(|bytes| bytes.len() as u64)
        .map_err(|error| format!("INVALID_ARGUMENT: foreign read rows are not encodable: {error}"))
}

fn validate_row(row: &ForeignReadRow) -> Result<(), String> {
    if row.id.is_empty() || row.id.len() > MAX_ID_BYTES {
        return Err("INVALID_ARGUMENT: foreign read row id is empty or too large".into());
    }
    if row.provenance.len() > MAX_PROVENANCE_ITEMS
        || row
            .provenance
            .iter()
            .any(|item| item.is_empty() || item.len() > MAX_PROVENANCE_BYTES)
    {
        return Err("INVALID_ARGUMENT: foreign read row provenance is invalid".into());
    }
    if row.columns.len() > MAX_COLUMNS {
        return Err("INVALID_ARGUMENT: foreign read row has too many columns".into());
    }
    for (name, value) in &row.columns {
        if name.is_empty() || name.len() > MAX_COLUMN_NAME_BYTES {
            return Err("INVALID_ARGUMENT: foreign read column name is empty or too large".into());
        }
        let value_bytes = serde_json::to_vec(value)
            .map_err(|_| "INVALID_ARGUMENT: foreign read column value is not JSON")?;
        if value_bytes.len() > MAX_COLUMN_VALUE_BYTES {
            return Err("ENGINE_RESOURCE_EXHAUSTED: foreign read column value is too large".into());
        }
    }
    Ok(())
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |duration| duration.as_millis() as u64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::query_txn::query_support::canonical_plan_digest;
    use medulla_catalog_types::connector_pack::{
        PackHeadRef, PackSourceApproval, PackSourceKind, PackSourceRegistration,
        CONNECTOR_PACK_SCHEMA_VERSION,
    };
    use medulla_identity_core_types::acl::RequestContextClaims;
    use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
    use medulla_types_contract::contract::ResourceId;

    fn limits() -> ForeignReadLimits {
        ForeignReadLimits {
            max_rows: 8,
            max_bytes: 16 * 1024,
            chunk_rows: 4,
            chunk_bytes: 8 * 1024,
            deadline_ms: 1_000,
        }
    }

    #[cfg(feature = "query")]
    #[test]
    fn canonical_plan_digest_is_the_query_binding_pin() {
        let plan =
            medulla_query_types::wire::Plan::new(vec![medulla_query_types::wire::Op::Scan {
                label: "Issue".into(),
            }]);
        let canonical = medulla_types_contract::contract::canonical_value_of(&plan)
            .expect("canonical query plan");
        let expected =
            Digest256::sha256(&rmp_serde::to_vec_named(&canonical).expect("serialize query plan"));
        assert_eq!(canonical_plan_digest(&plan).expect("digest plan"), expected);
    }

    fn approval() -> ConnectorPackSourceApprovalResult {
        let connector = ResourceId::new("connector").expect("connector id");
        ConnectorPackSourceApprovalResult {
            schema_version: CONNECTOR_PACK_SCHEMA_VERSION,
            tenant_id: "tenant-shared".into(),
            connector: connector.clone(),
            head: PackHeadRef {
                binding_revision: 1,
                pack_digest: Digest256::sha256(b"head"),
            },
            registration: PackSourceRegistration {
                connector,
                contract_iri: "ac:contract".into(),
                resource_uri: "mcp://connector/read".into(),
                source_kind: PackSourceKind::McpTool,
                approval: PackSourceApproval::Approved,
                class_iri: "ac:Issue".into(),
                source_id: "connector.issue.read".into(),
                operation: "read".into(),
                entity: "issue".into(),
                key_field: "id".into(),
            },
            contract_digest: Digest256::sha256(b"contract"),
            batch_id: "batch".into(),
            committed_version: 1,
        }
    }

    fn execution(
        sessions: &ForeignReadSessions,
        owner: &CarrierAuthority,
    ) -> ForeignReadExecutionRef {
        sessions
            .open(
                owner,
                "source".into(),
                approval(),
                Digest256::sha256(b"plan"),
                Digest256::sha256(b"query"),
                limits(),
            )
            .expect("open")
            .0
    }

    fn source_identity() -> ForeignReadSourceIdentity {
        ForeignReadSourceIdentity::from_approval(&approval()).expect("source identity")
    }

    #[test]
    fn source_identity_is_derived_from_approved_registration_and_head() {
        let approval = approval();
        let identity =
            ForeignReadSourceIdentity::from_approval(&approval).expect("source identity");
        assert_eq!(identity.source_ref, approval.registration.resource_uri);
        assert_eq!(identity.source_revision, approval.head.binding_revision);
        assert_eq!(identity.schema_digest, approval.contract_digest);
        assert_eq!(identity.snapshot_ref, approval.head.pack_digest);
    }

    fn carrier_with_delegation(agent_id: &str, delegation: &[&str]) -> CarrierAuthority {
        CarrierAuthority::from_verified(&VerifiedRequestContext::from_verified_claims(
            RequestContextClaims {
                principal: "principal:owner".into(),
                tenant: "tenant-shared".into(),
                agent_id: agent_id.into(),
                audience: "medulla".into(),
                policy_version: "policy-test".into(),
                scopes: vec!["kg:read".into()],
                delegation: delegation.iter().map(|value| (*value).into()).collect(),
                ..RequestContextClaims::default()
            },
            format!("test:{agent_id}"),
        ))
        .expect("verified test carrier")
    }

    #[test]
    fn owner_digest_and_sequence_are_checked_before_page_acceptance() {
        let sessions = ForeignReadSessions::default();
        let owner = CarrierAuthority::verified_for_test("owner");
        let other = CarrierAuthority::verified_for_test("other");
        let execution = execution(&sessions, &owner);
        let row = ForeignReadRow {
            id: "issue-1".into(),
            score: Some(1.0),
            columns: std::collections::BTreeMap::new(),
            provenance: vec!["connector:issue-1".into()],
        };

        let denied = sessions.append_for_test(
            &other,
            ForeignReadChunkRequest {
                execution,
                sequence: 0,
                source_identity: source_identity(),
                rows: vec![row.clone()],
            },
        );
        assert!(denied
            .expect_err("another owner must be refused")
            .starts_with("ACCESS_DENIED:"));

        let wrong_digest = ForeignReadExecutionRef {
            query_digest: Digest256::sha256(b"other-query"),
            ..execution
        };
        let mismatch = sessions.append_for_test(
            &owner,
            ForeignReadChunkRequest {
                execution: wrong_digest,
                sequence: 0,
                source_identity: source_identity(),
                rows: vec![row.clone()],
            },
        );
        assert!(mismatch
            .expect_err("caller cannot substitute a query digest")
            .starts_with("FOREIGN_READ_QUERY_MISMATCH:"));

        let out_of_sequence = sessions.append_for_test(
            &owner,
            ForeignReadChunkRequest {
                execution,
                sequence: 1,
                source_identity: source_identity(),
                rows: vec![row.clone()],
            },
        );
        assert!(out_of_sequence
            .expect_err("page sequence must start at zero")
            .starts_with("FOREIGN_READ_SEQUENCE:"));

        let mut wrong_identity = source_identity();
        wrong_identity.schema_digest = Digest256::sha256(b"different-contract");
        let identity_mismatch = sessions.append_for_test(
            &owner,
            ForeignReadChunkRequest {
                execution,
                sequence: 0,
                source_identity: wrong_identity,
                rows: vec![row.clone()],
            },
        );
        assert!(identity_mismatch
            .expect_err("a chunk cannot replace the approved source identity")
            .starts_with("FOREIGN_READ_SOURCE_IDENTITY_MISMATCH:"));

        let accepted = sessions
            .append_for_test(
                &owner,
                ForeignReadChunkRequest {
                    execution,
                    sequence: 0,
                    source_identity: source_identity(),
                    rows: vec![row],
                },
            )
            .expect("owner may append the first page");
        assert_eq!(accepted.next_sequence, 1);
        sessions
            .complete_for_test(
                &owner,
                ForeignReadCompleteRequest {
                    execution,
                    sequence: 1,
                },
            )
            .expect("owner may complete the page stream");
        let replay = sessions.complete_for_test(
            &owner,
            ForeignReadCompleteRequest {
                execution,
                sequence: 1,
            },
        );
        assert!(replay
            .expect_err("terminal executions cannot be replayed")
            .starts_with("FOREIGN_READ_TERMINAL:"));
    }

    #[test]
    fn execution_binds_effective_actor_and_delegation_not_just_owner_scope() {
        let sessions = ForeignReadSessions::default();
        let owner = carrier_with_delegation("worker-a", &["principal:owner", "agent:worker-a"]);
        let same_owner_other_actor =
            carrier_with_delegation("worker-b", &["principal:owner", "agent:worker-b"]);
        let same_actor_other_delegation =
            carrier_with_delegation("worker-a", &["principal:owner", "agent:other"]);
        let execution = execution(&sessions, &owner);
        let row = ForeignReadRow {
            id: "issue-1".into(),
            score: None,
            columns: std::collections::BTreeMap::new(),
            provenance: vec!["connector:issue-1".into()],
        };

        for (caller, expected) in [
            (&same_owner_other_actor, "effective actor"),
            (&same_actor_other_delegation, "delegation"),
        ] {
            let refusal = sessions
                .append_for_test(
                    caller,
                    ForeignReadChunkRequest {
                        execution,
                        sequence: 0,
                        source_identity: source_identity(),
                        rows: vec![row.clone()],
                    },
                )
                .expect_err("a phase must retain the verified authority binding");
            assert!(
                refusal.starts_with("ACCESS_DENIED:"),
                "{expected}: {refusal}"
            );
            assert!(refusal.contains(expected), "{expected}: {refusal}");
        }
    }

    #[test]
    fn abort_is_terminal_and_expired_execution_cannot_complete() {
        let sessions = ForeignReadSessions::default();
        let owner = CarrierAuthority::verified_for_test("owner");
        let execution = execution(&sessions, &owner);
        sessions
            .abort_for_test(
                &owner,
                ForeignReadAbortRequest {
                    execution,
                    sequence: 0,
                    reason: "source unavailable".into(),
                },
            )
            .expect("owner may abort an open execution");
        let replay = sessions.abort_for_test(
            &owner,
            ForeignReadAbortRequest {
                execution,
                sequence: 0,
                reason: "replay".into(),
            },
        );
        assert!(replay
            .expect_err("abort is terminal")
            .starts_with("FOREIGN_READ_TERMINAL:"));

        let mut expired_limits = limits();
        expired_limits.deadline_ms = 1;
        let expired = sessions
            .open(
                &owner,
                "expired".into(),
                approval(),
                Digest256::sha256(b"expired-plan"),
                Digest256::sha256(b"expired-query"),
                expired_limits,
            )
            .expect("open short-lived execution")
            .0;
        std::thread::sleep(Duration::from_millis(10));
        let refusal = sessions.complete_for_test(
            &owner,
            ForeignReadCompleteRequest {
                execution: expired,
                sequence: 0,
            },
        );
        assert!(refusal
            .expect_err("expired execution cannot complete")
            .starts_with("FOREIGN_READ_EXPIRED:"));
    }

    #[test]
    fn foreign_read_rows_match_sdk_msgpack_golden_fixture() {
        let rows = vec![ForeignReadRow {
            id: "東京".into(),
            score: None,
            columns: std::collections::BTreeMap::from([
                ("unicode".into(), serde_json::Value::String("café".into())),
                ("float".into(), serde_json::json!(0.0)),
                ("array".into(), serde_json::json!([1, "é", true])),
            ]),
            provenance: vec!["source:✓".into()],
        }];
        let bytes = rmp_serde::to_vec_named(&rows).expect("encode rows");
        let expected = concat!(
            "9184a26964a6e69db1e4baaca573636f7265c0",
            "a7636f6c756d6e7383a561727261799301a2c3a9c3a5",
            "666c6f6174cb0000000000000000a7756e69636f6465",
            "a5636166c3a9aa70726f76656e616e636591aa736f7572",
            "63653ae29c93",
        );
        assert_eq!(bytes.len(), 92);
        assert_eq!(hex::encode(&bytes), expected);
        assert_eq!(
            Digest256::sha256(&bytes).to_hex(),
            "28a764dca2b38da98b274805f746279d5899a01cd1111d169803a9981e12c3a0"
        );
        assert_eq!(
            encoded_rows_bytes(&rows).expect("count encoded rows"),
            bytes.len() as u64
        );
    }

    #[test]
    fn foreign_read_score_uses_optional_f32_wire_width() {
        let some = vec![ForeignReadRow {
            id: "row-1".into(),
            score: Some(0.5),
            columns: std::collections::BTreeMap::new(),
            provenance: Vec::new(),
        }];
        let none = vec![ForeignReadRow {
            score: None,
            ..some[0].clone()
        }];
        let some_bytes = rmp_serde::to_vec_named(&some).expect("encode f32 score");
        let none_bytes = rmp_serde::to_vec_named(&none).expect("encode nil score");
        assert_eq!(some_bytes.len(), 43);
        assert_eq!(none_bytes.len(), 39);
        assert_eq!(
            hex::encode(some_bytes),
            concat!(
                "9184a26964a5726f772d31a573636f7265ca3f000000",
                "a7636f6c756d6e7380aa70726f76656e616e636590",
            )
        );
        assert_eq!(encoded_rows_bytes(&some).expect("count f32 score"), 43);
    }

    #[test]
    fn mapped_cells_use_existing_foreign_rows_residual_and_projection() {
        use medulla_federation_engine::federation_opt::{
            ColumnPlan, ColumnPredicate, Comparison, PushdownSupport,
        };

        let sessions = ForeignReadSessions::default();
        let owner = CarrierAuthority::verified_for_test("owner");
        let execution = execution(&sessions, &owner);
        let row = |id: &str, title: &str, state: &str| ForeignReadRow {
            id: id.into(),
            score: None,
            columns: std::collections::BTreeMap::from([
                ("title".into(), serde_json::Value::String(title.into())),
                ("state".into(), serde_json::Value::String(state.into())),
            ]),
            provenance: vec![format!("connector:{id}")],
        };
        sessions
            .append_for_test(
                &owner,
                ForeignReadChunkRequest {
                    execution,
                    sequence: 0,
                    source_identity: source_identity(),
                    rows: vec![
                        row("issue-1", "keep", "open"),
                        row("issue-2", "drop", "closed"),
                    ],
                },
            )
            .expect("mapped page accepted");
        sessions
            .complete_for_test(
                &owner,
                ForeignReadCompleteRequest {
                    execution,
                    sequence: 1,
                },
            )
            .expect("mapped page completed");

        let source = sessions
            .page_source(execution.execution_id)
            .expect("page source exists");
        let mapped = source
            .fetch_columns()
            .expect("mapped rows are materialized");
        assert_eq!(
            mapped.rows()[0].columns.get("mapping_iri"),
            Some(&serde_json::Value::String("ac:contract".into()))
        );
        let plan = ColumnPlan::new(
            &std::collections::BTreeSet::from(["title".into(), "state".into()]),
            &["title".into()],
            &[ColumnPredicate {
                column: "state".into(),
                comparison: Comparison::Eq,
                value: serde_json::Value::String("open".into()),
            }],
            false,
            |_| PushdownSupport::Unsupported,
        )
        .expect("mapping-approved columns form a plan");
        let rows = source
            .fetch_projected(&plan)
            .expect("existing ForeignRows projection applies");
        assert_eq!(rows.rows().len(), 1);
        assert_eq!(rows.rows()[0].id, "issue-1");
        assert_eq!(
            rows.rows()[0].columns,
            std::collections::BTreeMap::from([(
                "title".into(),
                serde_json::Value::String("keep".into()),
            )])
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R053.701
    #[test]
    fn identical_submission_resumes_one_execution_per_owner() {
        let sessions = ForeignReadSessions::default();
        let owner = CarrierAuthority::verified_for_test("owner");
        let other = CarrierAuthority::verified_for_test("other");
        let digest = Digest256::sha256(b"submission-query");
        let open = |caller: &CarrierAuthority, id: &str| {
            sessions
                .open_submission(
                    caller,
                    "source".into(),
                    approval(),
                    digest,
                    digest,
                    limits(),
                    Some(id.into()),
                )
                .expect("open")
        };
        let first = open(&owner, "id-a");
        assert!(!first.resumed);
        let again = open(&owner, "id-a");
        assert!(again.resumed);
        assert_eq!(again.execution, first.execution);
        let changed = open(&owner, "id-b");
        assert!(!changed.resumed);
        assert_ne!(changed.execution, first.execution);
        let foreign = open(&other, "id-a");
        assert!(!foreign.resumed, "another owner never resumes this run");
        assert_ne!(foreign.execution, first.execution);
    }

    // spec: MEDULLA-CQ-XSRC-R004.5
    #[test]
    fn linked_rows_share_cells_and_the_rows_own_cells_win() {
        use medulla_catalog_source_types::entity_link_proposal::SameAsComponents;
        let cells = |pairs: &[(&str, &str)]| -> BTreeMap<String, serde_json::Value> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), serde_json::json!(v)))
                .collect()
        };
        let components = Arc::new(SameAsComponents::from_edges([("a:1", "b:1")]));
        let own_b = cells(&[("name", "B"), ("number", "N1")]);
        let linked = LinkedCells::from([(
            "a:1".to_string(),
            vec![
                (
                    "a".to_string(),
                    cells(&[("name", "A"), ("hostId", "h1"), ("provenance", "x")]),
                ),
                ("b".to_string(), own_b.clone()),
            ],
        )]);
        let source = PageBackedSource {
            record: Weak::new(),
            canonical: Some(LinkCanonical {
                source: "b".to_string(),
                components,
                cells: Arc::new(linked),
            }),
        };
        assert_eq!(source.row_id("1"), "a:1");
        // The linked row's cell joins; own cells, reserved names and own-source cells do not.
        assert_eq!(
            source.linked_cells("1", &own_b),
            vec![("hostId".to_string(), serde_json::json!("h1"))]
        );
        // An unlinked row and a bind without canonicalization are unchanged.
        assert!(source.linked_cells("2", &own_b).is_empty());
        let plain = PageBackedSource {
            record: Weak::new(),
            canonical: None,
        };
        assert_eq!(plain.row_id("1"), "1");
        assert!(plain.linked_cells("1", &own_b).is_empty());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R758.3
    #[test]
    fn a_linked_row_carries_each_other_source_s_cells_under_that_source() {
        use medulla_catalog_source_types::entity_link_proposal::SameAsComponents;
        let cells = |pairs: &[(&str, &str)]| -> BTreeMap<String, serde_json::Value> {
            pairs
                .iter()
                .map(|(k, v)| (k.to_string(), serde_json::json!(v)))
                .collect()
        };
        let linked = LinkedCells::from([(
            "a:1".to_string(),
            vec![
                ("a".to_string(), cells(&[("head", "A1")])),
                (
                    "b".to_string(),
                    cells(&[("head", "B1"), ("provenance", "x")]),
                ),
            ],
        )]);
        let source = PageBackedSource {
            record: Weak::new(),
            canonical: Some(LinkCanonical {
                source: "a".to_string(),
                components: Arc::new(SameAsComponents::from_edges([("a:1", "b:1")])),
                cells: Arc::new(linked),
            }),
        };
        // The other source's cell is named for its source; the row's own source and the
        // reserved provenance names are left out, and an unlinked row has none.
        assert_eq!(
            source.linked_qualified_cells("1"),
            vec![("b.head".to_string(), serde_json::json!("B1"))]
        );
        assert!(source.linked_qualified_cells("2").is_empty());
    }
}
