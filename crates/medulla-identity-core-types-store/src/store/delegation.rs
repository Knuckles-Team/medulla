//! Delegation records for background work (MEDULLA-IDENTITY-R701).

use super::{ApplyContext, IdentityStore};
use medulla_identity_core_types::identity::delegation::{
    DelegationEvent, DelegationExtend, DelegationKind, DelegationRecord, DelegationRecordWrite,
    DelegationRunItem, DelegationStanding, DelegationState, MAX_DELEGATION_OPERATIONS,
    MAX_EXTENSION_APPROVALS,
};
use medulla_identity_core_types::identity::ops::DelegationOp;
use medulla_identity_core_types::identity::requests_admin::ObjectRef;
use medulla_identity_core_types::identity::scope::ScopeClassifier;
use medulla_identity_core_types::identity::stamp::IdentityStamp;
use medulla_identity_core_types::identity::text::{bounded, identifier, MAX_NAME_BYTES};
use medulla_identity_core_types::identity::views::IdentityReply;
use medulla_identity_core_types::identity::MAX_SELF_DELEGATION_LIFETIME_MS;
use medulla_identity_core_types::identity::{IdentityEvent, IdentityRefusal};

/// Most delegations kept that did not end; a write past it is refused.
pub const MAX_DELEGATIONS: usize = 100_000;

/// How long after its recorded end a delegation keeps the list of its operations.
pub const DELEGATION_KEPT_WHOLE_MS: u64 = 86_400_000;

/// Most ended delegations one delegation write takes out of the live ones.
pub const ENDED_PER_WRITE: usize = 32;

/// The one row a delegation op changed, at the clock of the op.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegationChange {
    /// The id of the WorkItem or of the delegation.
    pub id: String,
    /// The row as the op left it.
    pub record: DelegationRecord,
    /// The clock of the op.
    pub now_ms: u64,
}

/// When `record` ends: at its expiry, or at its withdrawal if that came first.
pub fn delegation_end(record: &DelegationRecord) -> u64 {
    record
        .revoked_at
        .map_or(record.expires_at, |at| at.min(record.expires_at))
}

/// What stays of an ended delegation: who it was for, the run and its times, without the list of
/// its operations. The row stays, so that its id refuses for good and no later delegation takes it.
pub fn ended_delegation(mut record: DelegationRecord) -> DelegationRecord {
    record.operations.clear();
    record
}

/// An agent-run record names its run and a bounded, non-empty operation set, no tool scope, and
/// expires in the future of the engine clock.
fn agent_run_shape(record: &DelegationRecord, now_ms: u64) -> Result<(), IdentityRefusal> {
    let run_id = record
        .run_id
        .as_deref()
        .ok_or(IdentityRefusal::InvalidRequest)?;
    bounded(run_id, MAX_NAME_BYTES)?;
    if let Some(agent) = &record.agent {
        identifier(agent)?;
    }
    if !record.tool.is_empty()
        || record.operations.is_empty()
        || record.operations.len() > MAX_DELEGATION_OPERATIONS
        || record.expires_at <= now_ms
    {
        return Err(IdentityRefusal::InvalidRequest);
    }
    for operation in &record.operations {
        bounded(operation, MAX_NAME_BYTES)?;
    }
    Ok(())
}

/// Who a request acts as under an agent-run delegation (MEDULLA-IDENTITY-R744).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelegatedActor {
    /// The principal the run acts for.
    pub principal: String,
    /// The roles the principal holds right now.
    pub roles: Vec<String>,
    /// The operations the delegation bounds the run to, sorted.
    pub operations: Vec<String>,
    /// The run the delegation is for.
    pub run_id: Option<String>,
    /// The agent that runs it, when the record names one.
    pub agent: Option<String>,
    /// The WorkItem the run ends with, when it moved its end.
    pub run_item: Option<DelegationRunItem>,
}

/// Where `record` stands at `now_ms`; `ended_at` is when its principal last ended every run.
fn standing(record: &DelegationRecord, ended_at: Option<u64>, now_ms: u64) -> DelegationStanding {
    let of_ended = record.kind == DelegationKind::AgentRun
        && ended_at.is_some_and(|ended| record.recorded_at.unwrap_or_default() <= ended);
    if record.revoked_at.is_some() || of_ended {
        DelegationStanding::Revoked
    } else if record.expires_at <= now_ms {
        DelegationStanding::Expired
    } else {
        DelegationStanding::Active
    }
}

impl IdentityStore {
    /// End every agent-run delegation of `principal_id` recorded until `now_ms`
    /// (MEDULLA-IDENTITY-R742.5). It costs the same for any number of them.
    pub(crate) fn end_delegations_of(&mut self, principal_id: &str, now_ms: u64) {
        if let Some(user) = self.users.get_mut(principal_id) {
            user.delegations_ended_at_ms = Some(now_ms);
        }
    }

    /// Where the delegation `record` stands at `now_ms`.
    fn standing_of(&self, record: &DelegationRecord, now_ms: u64) -> DelegationStanding {
        let user = self.users.get(&record.principal);
        let ended = user.and_then(|user| user.delegations_ended_at_ms);
        standing(record, ended, now_ms)
    }

    /// Lend the store the row under `id`, if there is one, for the op that names it, and the
    /// number of delegations that did not end.
    pub fn lend_delegation(&mut self, id: &str, record: Option<DelegationRecord>, live: usize) {
        self.delegations = record
            .map(|record| (id.to_string(), record))
            .into_iter()
            .collect();
        self.live_delegations = live;
    }

    /// Take back what [`Self::lend_delegation`] lent, as the op left it.
    pub fn take_delegation(&mut self, id: &str) -> Option<DelegationRecord> {
        self.live_delegations = 0;
        std::mem::take(&mut self.delegations).remove(id)
    }

    pub(super) fn apply_delegation(
        &mut self,
        op: &DelegationOp,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        match op {
            DelegationOp::Record { request } => self.record_delegation(request, stamp, ctx),
            DelegationOp::Revoke { request } => self.revoke_delegation(request, stamp, ctx.now_ms),
            DelegationOp::Extend { request } => self.move_end(request, stamp, ctx),
        }
    }

    fn record_delegation(
        &mut self,
        request: &DelegationRecordWrite,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let now_ms = ctx.now_ms;
        identifier(&request.work_item_id)?;
        let record = &request.record;
        bounded(&record.tenant, MAX_NAME_BYTES)?;
        if record.tenant.is_empty()
            || record.revoked_at.is_some()
            || record.recorded_at.is_some()
            || record.first_expires_at.is_some()
            || record.run_item.is_some()
            || !self.users.contains_key(&record.principal)
        {
            return Err(IdentityRefusal::InvalidRequest);
        }
        match record.kind {
            DelegationKind::ToolTask => {
                bounded(&record.tool, MAX_NAME_BYTES)?;
                if record.run_id.is_some()
                    || record.agent.is_some()
                    || !record.operations.is_empty()
                {
                    return Err(IdentityRefusal::InvalidRequest);
                }
            }
            DelegationKind::AgentRun => agent_run_shape(record, now_ms)?,
        }
        // A person approves in a session of their own; not even an administrator hands it on.
        let mut handed_on = record.operations.iter().chain([&record.tool]);
        if handed_on.any(|operation| ctx.classifier.approves(operation)) {
            return Err(IdentityRefusal::DelegationExceedsGrants);
        }
        if !self.administers(&stamp.actor, ctx.classifier, ctx.engine) {
            self.self_delegation_bounds(record, stamp, ctx)?;
        }
        if self.delegations.contains_key(&request.work_item_id) {
            return Err(IdentityRefusal::Collision);
        }
        if self.live_delegations >= MAX_DELEGATIONS {
            return Err(IdentityRefusal::Full);
        }
        let kept = DelegationRecord {
            recorded_at: Some(now_ms),
            first_expires_at: Some(record.expires_at),
            ..record.clone()
        };
        self.delegations.insert(request.work_item_id.clone(), kept);
        self.audit_event(
            stamp,
            now_ms,
            IdentityEvent::DelegationRecorded,
            Some(&request.work_item_id),
        );
        Ok(IdentityReply::Done { changed: true })
    }

    /// What a caller without `identity:admin` may record (MEDULLA-IDENTITY-R742.1): an agent-run
    /// delegation of its own rights, for its own session tenant, bounded in time.
    fn self_delegation_bounds(
        &self,
        record: &DelegationRecord,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<(), IdentityRefusal> {
        let actor = &stamp.actor;
        if actor.delegated
            || record.principal != actor.principal_id
            || record.kind != DelegationKind::AgentRun
        {
            return Err(IdentityRefusal::DelegationNotSelf);
        }
        if stamp.session_tenant.as_deref() != Some(record.tenant.as_str()) {
            return Err(IdentityRefusal::DelegationTenantMismatch);
        }
        if record.expires_at > ctx.now_ms.saturating_add(MAX_SELF_DELEGATION_LIFETIME_MS) {
            return Err(IdentityRefusal::DelegationTooLong);
        }
        let held = self
            .resolve(&record.principal, ctx.classifier)
            .map_err(|_| IdentityRefusal::DelegationExceedsGrants)?;
        if !record.operations.iter().all(|op| held.scopes.contains(op)) {
            return Err(IdentityRefusal::DelegationExceedsGrants);
        }
        Ok(())
    }

    /// A run moves the end of the delegation it acts under (MEDULLA-IDENTITY-R742.5). Whom it is
    /// for, its run and its operations never change.
    fn move_end(
        &mut self,
        request: &DelegationExtend,
        stamp: &IdentityStamp,
        ctx: &ApplyContext<'_>,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let facts = stamp.extension.as_ref();
        let facts = facts.ok_or(IdentityRefusal::Unstamped)?;
        let id = &request.delegation_id;
        let record = self.delegations.get(id).cloned();
        let own = self.delegated_actor(record.clone(), &request.tenant, ctx.now_ms, ctx.classifier);
        let same_run = facts.acting_under == *id
            && facts.run_item.work_item_id == request.work_item_id
            && own.is_some_and(|own| own.principal == stamp.actor.principal_id);
        let (true, Some(mut record)) = (same_run, record) else {
            return Err(IdentityRefusal::DelegationInvalid);
        };
        let longest_work = record.first_lifetime_ms();
        if request.remaining_work_ms > longest_work
            || request.approval_ids.len() > MAX_EXTENSION_APPROVALS
        {
            return Err(IdentityRefusal::InvalidRequest);
        }
        self.standing_of(&record, ctx.now_ms)
            .apply(DelegationEvent::MoveEnd)
            .map_err(|_| IdentityRefusal::DelegationInvalid)?;
        let asked = match facts.approvals_end_ms {
            Some(end) => end.saturating_add(request.remaining_work_ms),
            // Without an open approval nothing is waited for, so the end only comes nearer.
            None => record
                .expires_at
                .min(ctx.now_ms.saturating_add(request.remaining_work_ms)),
        };
        let recorded_at = record.recorded_at.unwrap_or_default();
        let last = recorded_at.saturating_add(facts.longest_ms);
        let before = record.expires_at;
        record.expires_at = asked.min(last);
        record.run_item = Some(facts.run_item.clone());
        let after = record.expires_at;
        self.delegations.insert(id.clone(), record);
        let approvals: Vec<&str> = request.approval_ids.iter().map(String::as_str).collect();
        self.audit_detail(
            stamp,
            ctx.now_ms,
            IdentityEvent::DelegationExtended,
            Some(id),
            format!("from={before} to={after} approvals={}", approvals.join(",")),
        );
        Ok(IdentityReply::DelegationExtended {
            delegation_id: id.clone(),
            expires_at_ms: after,
            bounded: asked > last,
        })
    }

    fn revoke_delegation(
        &mut self,
        request: &ObjectRef,
        stamp: &IdentityStamp,
        now_ms: u64,
    ) -> Result<IdentityReply, IdentityRefusal> {
        let record = self
            .delegations
            .get_mut(&request.id)
            .ok_or(IdentityRefusal::NotFound)?;
        let changed = record.revoked_at.is_none();
        if changed {
            record.revoked_at = Some(now_ms);
            self.audit_event(
                stamp,
                now_ms,
                IdentityEvent::DelegationRevoked,
                Some(&request.id),
            );
        }
        Ok(IdentityReply::Done { changed })
    }

    /// The current state of the stored delegation `record` as seen by `tenant`. A
    /// record of another tenant is indistinguishable from an absent one.
    pub fn delegation_state(
        &self,
        record: Option<DelegationRecord>,
        tenant: &str,
        now_ms: u64,
        classifier: &dyn ScopeClassifier,
    ) -> Option<DelegationState> {
        let record = record.filter(|record| record.tenant == tenant)?;
        let standing = self.standing_of(&record, now_ms);
        let principal_active = self.is_active(&record.principal);
        let holds_tool_scope = principal_active
            && self
                .resolve(&record.principal, classifier)
                .is_ok_and(|resolved| match record.kind {
                    DelegationKind::ToolTask => resolved.scopes.contains(&record.tool),
                    DelegationKind::AgentRun => record
                        .operations
                        .iter()
                        .all(|operation| resolved.scopes.contains(operation)),
                });
        Some(DelegationState {
            record,
            standing,
            principal_active,
            holds_tool_scope,
        })
    }

    /// The actor an agent-run delegation lets a host act as, or `None` for every reason the
    /// delegation cannot be used: no such record in `tenant` (a record of another tenant reads
    /// as absent), a record of another kind, a revoked or expired delegation, an inactive
    /// principal, or an operation the principal no longer holds. The one answer for every
    /// refusal keeps the read from being an existence oracle (MEDULLA-IDENTITY-R744).
    pub fn delegated_actor(
        &self,
        record: Option<DelegationRecord>,
        tenant: &str,
        now_ms: u64,
        classifier: &dyn ScopeClassifier,
    ) -> Option<DelegatedActor> {
        let state = self.delegation_state(record, tenant, now_ms, classifier)?;
        let usable = state.record.kind == DelegationKind::AgentRun
            && state.standing == DelegationStanding::Active
            && state.principal_active
            && state.holds_tool_scope;
        if !usable {
            return None;
        }
        let resolved = self.resolve(&state.record.principal, classifier).ok()?;
        Some(DelegatedActor {
            principal: state.record.principal,
            roles: resolved.roles.into_iter().collect(),
            operations: state.record.operations.into_iter().collect(),
            run_id: state.record.run_id,
            agent: state.record.agent,
            run_item: state.record.run_item,
        })
    }
}
