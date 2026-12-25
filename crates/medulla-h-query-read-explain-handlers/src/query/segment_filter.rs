//! The served read scope: visible knowledge units (MEDULLA-IDENTITY-R023.3) and the
//! tenant predicate (MEDULLA-IDENTITY-R610.3), applied once at the read chokepoint
//! `run_unified_off_lock_with` and by the served SQL read, with the read audit
//! (MEDULLA-IDENTITY-R023.5, MEDULLA-IDENTITY-R610.5).

use std::sync::Arc;

use medulla_graph_core::graph::GraphView;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_server_api_knob_config::read_scope::{scope_view, ReadCaller, ScopedView};
use medulla_types_contract::contract::ServerErrorCode;

/// The verified reader of one served read plus where its audit line goes.
pub struct ReadScope {
    pub caller: ReadCaller,
    pub graph_name: String,
    #[cfg(all(feature = "security", feature = "redb"))]
    pub persistence: Option<Arc<dyn medulla_server_api::api::persistence::PersistenceBackend>>,
    /// The audit of the read, open until the read has run: the reservation
    /// was queued when the read was admitted ([`Self::narrow`]), and
    /// [`Self::close`] queues the outcome against it.
    #[cfg(all(feature = "security", feature = "redb"))]
    pub pending: std::sync::Mutex<Option<medulla_persistence::redb_backend::OpenAudit>>,
}

impl ReadScope {
    /// The scope of the request: the caller comes from the verified read authority only.
    pub async fn resolve(
        state: &Arc<tokio::sync::RwLock<medulla_server_api::state::ServerState>>,
        authority: Option<&medulla_server_api_knob_config::carrier::GraphReadAuthority>,
        graph_name: &str,
    ) -> Self {
        #[cfg(not(all(feature = "security", feature = "redb")))]
        let _ = state;
        Self {
            caller: ReadCaller::from_authority(authority, graph_name),
            graph_name: graph_name.to_owned(),
            #[cfg(all(feature = "security", feature = "redb"))]
            persistence: state.read().await.persistence.clone(),
            #[cfg(all(feature = "security", feature = "redb"))]
            pending: std::sync::Mutex::new(None),
        }
    }

    /// Narrow `view` to what the caller may read and queue the read audit
    /// reservation; [`Self::close`] queues its outcome once the read has run.
    /// `QUERY_UNSCOPABLE` when the plan binds no node variable (nothing runs, nothing
    /// is audited); `AUDIT_UNAVAILABLE` when the audit queue is full.
    pub fn narrow(
        &self,
        req_id: u64,
        revision: u64,
        view: Arc<GraphView>,
        plan_variables: &[String],
    ) -> Result<Arc<GraphView>, Response> {
        let scoped = filter_visible_units(view, &self.caller, plan_variables)
            .map_err(|error| Response::err(req_id, error.to_string()))?;
        self.audit(req_id, revision, &scoped)
            .map_err(|code| Response::err(req_id, code.as_str()))?;
        Ok(scoped.view)
    }

    /// Answer from a kept result, audited like the read it stands for: no read goes unaudited
    /// (MEDULLA-IDENTITY-R610.5).
    #[cfg(feature = "result-cache")]
    pub fn answer_kept(
        &self,
        req_id: u64,
        revision: u64,
        view: Arc<GraphView>,
        plan: &medulla_query_types::wire::Plan,
        kept: Response,
    ) -> Response {
        let variables = medulla_server_api_knob_config::read_scope::bound_variables(plan);
        if let Err(refused) = self.narrow(req_id, revision, view, &variables) {
            return refused;
        }
        self.answered(req_id, kept)
    }

    /// The answer of a read that ran, once its audit outcome is queued (MEDULLA-IDENTITY-R023.5).
    pub fn answered(&self, req_id: u64, response: Response) -> Response {
        match self.close(response.error.is_none()) {
            Ok(()) => response,
            Err(code) => Response::err(req_id, code.as_str()),
        }
    }

    /// Verifies MEDULLA-IDENTITY-R023.5: Evidence: read audit with hidden count
    // spec: MEDULLA-IDENTITY-R023.5
    #[cfg(all(feature = "security", feature = "redb"))]
    fn audit(
        &self,
        req_id: u64,
        revision: u64,
        scoped: &ScopedView,
    ) -> Result<(), ServerErrorCode> {
        use medulla_identity_core_types_relations::segment::SegmentReadAudit;
        use sha2::{Digest, Sha256};

        let Some(persistence) = self.persistence.clone() else {
            return Ok(());
        };
        let line = SegmentReadAudit {
            principal: self.caller.principal.id.clone(),
            tenant: self.caller.principal.tenant.clone(),
            unit_ids: scoped.unit_ids.clone(),
            hidden_count: scoped.hidden_count,
            revision,
        };
        let digest = hex::encode(Sha256::digest(
            serde_json::to_vec(&line).unwrap_or_default(),
        ));
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_nanos());
        let event = medulla_store::redb_store::OperationAuditEvent {
            tenant: line.tenant,
            principal: line.principal,
            op: format!("SegmentReadAudit.hidden-{}", line.hidden_count),
            surface: "read".to_owned(),
            params_sha256: digest,
            status: medulla_store::redb_store::audit_machine::AUDIT_MACHINE.initial,
            request_id: format!("read-{req_id}-{nanos}"),
            audit_class: "event".to_owned(),
            subject_iri: None,
            policy_iri: None,
            evidence: Default::default(),
        };
        // The line goes to the tenant's read-audit chain for this graph, a scope
        // of its own: a read-audit line is never a graph mutation, so it never
        // advances the graph's version and a later write never meets
        // `STALE_VERSION` because a read happened.
        let chain = medulla_store::redb_store::read_audit_chain_scope(
            &event.tenant,
            &medulla_kernel::persist::sanitize(&self.graph_name),
        );
        // The operation audit is two-phase: the reservation is queued now, at
        // admission, before the read runs; `close` queues the outcome that
        // links to it. One drain task appends in queue order.
        let open =
            medulla_persistence::redb_backend::OpenAudit::reserve(persistence, chain, event)?;
        if let Ok(mut pending) = self.pending.lock() {
            *pending = Some(open);
        }
        Ok(())
    }

    /// Queue the outcome of the audited read: `ok` when it answered, `error`
    /// when it failed after admission. A read whose outcome is never queued
    /// leaves its reservation pending, which is how the chain records a read
    /// that was admitted but did not finish. `AUDIT_UNAVAILABLE` when the
    /// audit queue is full.
    #[cfg(all(feature = "security", feature = "redb"))]
    pub fn close(&self, answered: bool) -> Result<(), ServerErrorCode> {
        let pending = self
            .pending
            .lock()
            .ok()
            .and_then(|mut pending| pending.take());
        use medulla_store::redb_store::audit_machine::AuditEvent;
        let outcome = if answered {
            AuditEvent::Succeed
        } else {
            AuditEvent::Fail
        };
        pending.map_or(Ok(()), |open| open.close(outcome))
    }

    #[cfg(not(all(feature = "security", feature = "redb")))]
    pub fn close(&self, _: bool) -> Result<(), ServerErrorCode> {
        Ok(())
    }

    /// Queue the audit record of one shape-policy evaluation (MEDULLA-FEDERATED-QUERY-R706.11)
    /// on the read-audit chain, once per evaluation and settled at once: the digest of the
    /// policy set, the principal, and the counts of `allowed`, `filtered` and `violation`
    /// nodes, with no node id and no node value. `AUDIT_UNAVAILABLE` when the audit queue is
    /// full.
    #[cfg(all(feature = "security", feature = "redb"))]
    pub fn audit_policy_evaluation(
        &self,
        req_id: u64,
        evaluation: &medulla_exec_incremental::policy_mask::PolicyEvaluation,
    ) -> Result<(), ServerErrorCode> {
        medulla_h_sparql::policy_audit::append_policy_evaluation(
            self.persistence.clone(),
            &self.caller,
            &self.graph_name,
            req_id,
            evaluation,
        )
    }

    #[cfg(not(all(feature = "security", feature = "redb")))]
    pub fn audit_policy_evaluation(
        &self,
        _: u64,
        _: &medulla_exec_incremental::policy_mask::PolicyEvaluation,
    ) -> Result<(), ServerErrorCode> {
        Ok(())
    }

    #[cfg(not(all(feature = "security", feature = "redb")))]
    fn audit(&self, _: u64, _: u64, _: &ScopedView) -> Result<(), ServerErrorCode> {
        Ok(())
    }
}

/// Narrow `view` to the caller's tenant and the knowledge units its principal may
/// see (`visible_units`); rows of other labels pass unchanged. Built from the
/// verified caller, never from request fields.
pub fn filter_visible_units(
    view: Arc<GraphView>,
    caller: &ReadCaller,
    plan_variables: &[String],
) -> Result<ScopedView, medulla_identity_core_types_relations::tenancy::TenancyError> {
    scope_view(view, caller, plan_variables)
}
