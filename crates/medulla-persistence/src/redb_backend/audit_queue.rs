//! The one way an audited request hands its operation-audit events to the read-audit sink
//! (MEDULLA-IDENTITY-R610.5).

use super::*;
use crate::AsRedb;
use medulla_server_api::api::persistence::PersistenceBackend;
use medulla_server_api::read_audit::ReadAuditSink;
use medulla_store::redb_store::audit_machine::{AuditEvent, AUDIT_MACHINE};
use medulla_store::redb_store::audit_status::AuditStatus;
use medulla_store::redb_store::{
    audit_refusal_of_event, AuditScope, OperationAuditEvent, ReadAuditChain,
};
use medulla_types_contract::contract::ServerErrorCode;
use medulla_types_contract::readiness_report::note_audit_replaced;
use std::sync::atomic::{AtomicUsize, Ordering};

/// The event with the status that `outcome` leads to.
fn settled(event: &OperationAuditEvent, outcome: AuditEvent) -> OperationAuditEvent {
    OperationAuditEvent {
        status: AuditStatus::settled(outcome),
        ..event.clone()
    }
}

/// The event as the reservation that its outcome closes.
fn reserved(event: &OperationAuditEvent) -> OperationAuditEvent {
    OperationAuditEvent {
        status: AUDIT_MACHINE.initial,
        ..event.clone()
    }
}

/// An audited request whose reservation is queued. The store refuses an outcome without one, so
/// an outcome is only made from this.
pub struct OpenAudit {
    persistence: Arc<dyn PersistenceBackend>,
    chain: ReadAuditChain,
    event: OperationAuditEvent,
}

impl OpenAudit {
    /// Queue the reservation of `event`. Its status is not looked at.
    pub fn reserve(
        persistence: Arc<dyn PersistenceBackend>,
        chain: ReadAuditChain,
        event: OperationAuditEvent,
    ) -> Result<Self, ServerErrorCode> {
        queue(&persistence, chain.clone(), vec![reserved(&event)])?;
        Ok(Self {
            persistence,
            chain,
            event,
        })
    }

    /// Queue the outcome of the request.
    pub fn close(self, outcome: AuditEvent) -> Result<(), ServerErrorCode> {
        let event = settled(&self.event, outcome);
        queue(&self.persistence, self.chain, vec![event])
    }
}

/// Queue the reservation and the outcome of an event that is over. Its status is not looked at.
pub fn queue_audit(
    persistence: &Arc<dyn PersistenceBackend>,
    chain: ReadAuditChain,
    event: &OperationAuditEvent,
    outcome: AuditEvent,
) -> Result<(), ServerErrorCode> {
    let events = vec![reserved(event), settled(event, outcome)];
    queue(persistence, chain, events)
}

/// Queue `events` for `chain`, in their order. `AUDIT_UNAVAILABLE` while the store file of the
/// chain takes no line. Persistence without a redb store keeps no audit chain, so there is
/// nothing to queue.
fn queue(
    persistence: &Arc<dyn PersistenceBackend>,
    chain: ReadAuditChain,
    events: Vec<OperationAuditEvent>,
) -> Result<(), ServerErrorCode> {
    let Some(store) = persistence
        .as_redb()
        .map(|redb| redb.shard_of(chain.as_str()))
    else {
        return Ok(());
    };
    let at_ms = medulla_kernel::kernel::dispatch_support::authoritative_now_ms();
    let work = Arc::new((persistence.clone(), chain, events));
    // A line that is tried again does not repeat an event that is written.
    let done = Arc::new(AtomicUsize::new(0));
    ReadAuditSink::global().enqueue(
        store,
        Box::new(move || {
            let (work, done) = (Arc::clone(&work), Arc::clone(&done));
            Box::pin(async move {
                let (persistence, chain, events) = &*work;
                let Some(redb) = persistence.as_redb() else {
                    return Ok(());
                };
                for event in events.iter().skip(done.load(Ordering::SeqCst)) {
                    redb.audit_append_or_replace(chain, event, at_ms).await?;
                    done.fetch_add(1, Ordering::SeqCst);
                }
                Ok(())
            })
        }),
    )
}

impl RedbBackend {
    /// Append the reservation and the outcome of an event that is over. Its status is not looked
    /// at.
    pub async fn audit_append_settled(
        &self,
        scope: impl Into<AuditScope> + Clone,
        event: &OperationAuditEvent,
        outcome: AuditEvent,
    ) -> Result<(), String> {
        self.audit_append(scope.clone(), reserved(event)).await?;
        self.audit_append(scope, settled(event, outcome)).await?;
        Ok(())
    }

    /// Append `event`, queued at `at_ms`. An event that is refused for its content is refused at
    /// each try, so its [`OperationAuditEvent::replacement`] takes its place. An error says that
    /// the store did not take it.
    async fn audit_append_or_replace(
        &self,
        chain: &ReadAuditChain,
        event: &OperationAuditEvent,
        at_ms: u64,
    ) -> Result<(), String> {
        let Err(error) = self.audit_append(chain, event.clone()).await else {
            return Ok(());
        };
        let Some(code) = audit_refusal_of_event(&error) else {
            return Err(error);
        };
        for line in event.replacement(code, at_ms) {
            self.audit_append(chain, line).await?;
        }
        tracing::error!(code, op = %event.op, "an audit line was refused for its content and replaced");
        note_audit_replaced(code, at_ms);
        Ok(())
    }
}

#[cfg(test)]
#[path = "audit_queue_tests.rs"]
mod tests;
