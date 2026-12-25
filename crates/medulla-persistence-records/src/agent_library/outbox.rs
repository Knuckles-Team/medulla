//! The Agent Library's mutation outbox, as its consumers and operators see it.
//!
//! Every Agent Library write publishes on its tenant's native ledger scope:
//! component revisions on `medulla.agent-component.revision.v1`, pack imports on
//! `medulla.connector-pack.import.v1`. The pack projection worker is the first
//! consumer of that outbox (PB1); `Method::MutationOutbox` is how an operator
//! reads and rewinds it (X10). Both go through the owner-generic
//! [`medulla_server::outbox_operator`] functions over this store's kernel and
//! the tenant's scope handle.

use medulla_mutation_types::mutation_scope::MutationOutboxLease;
use medulla_transaction::{OutboxClaimBudget, OutboxClaimOutcome};

use super::AgentLibraryStore;
use medulla_transaction::operate_outbox as operate;
use medulla_transaction::read_outbox_view as read_view;
use medulla_transaction::OutboxView;
use medulla_transaction::OutboxViewAnswer;
use medulla_transaction::OutboxWrite;
use medulla_transaction::OutboxWriteReply;

impl AgentLibraryStore {
    /// Answer one operator view of a consumer's stream in `tenant_id`'s scope.
    pub fn outbox_view(
        &self,
        tenant_id: &str,
        view: &OutboxView,
        now_ms: u64,
    ) -> Result<OutboxViewAnswer, String> {
        let owner = self.scope_handle(tenant_id)?;
        let read = self.kernel.read_scope(&owner)?;
        read_view(&self.mutations, &read, view, now_ms)
    }

    /// Apply one reject or rewind in `tenant_id`'s scope.
    pub fn outbox_write(
        &self,
        tenant_id: &str,
        write: OutboxWrite,
    ) -> Result<OutboxWriteReply, String> {
        let owner = self.scope_handle(tenant_id)?;
        operate(&self.mutations, &owner, write)
    }

    /// Durably subscribe `consumer` to `topic` in `tenant_id`'s scope.
    /// Idempotent for the same topic; refused for a different one.
    pub fn outbox_subscribe(
        &self,
        tenant_id: &str,
        consumer: &str,
        topic: &str,
    ) -> Result<(), String> {
        let owner = self.scope_handle(tenant_id)?;
        self.mutations.outbox_subscribe(&owner, consumer, topic)
    }

    /// Lease pending rows of `consumer` in `tenant_id`'s scope.
    pub fn outbox_claim(
        &self,
        tenant_id: &str,
        consumer: &str,
        budget: &mut OutboxClaimBudget,
    ) -> Result<OutboxClaimOutcome, String> {
        let owner = self.scope_handle(tenant_id)?;
        self.mutations.outbox_claim(&owner, consumer, budget)
    }

    /// How often this process has committed a write to `tenant_id`'s scope, read from memory.
    pub fn outbox_writes(&self, tenant_id: &str) -> Result<u64, String> {
        let owner = self.scope_handle(tenant_id)?;
        Ok(self.mutations.scope_commits(&owner))
    }

    /// Acknowledge one held lease in `tenant_id`'s scope.
    pub fn outbox_ack(
        &self,
        tenant_id: &str,
        lease: &MutationOutboxLease,
        now_ms: u64,
    ) -> Result<(), String> {
        let owner = self.scope_handle(tenant_id)?;
        self.mutations.outbox_ack(&owner, lease, now_ms).map(drop)
    }

    /// Acknowledge several held leases of `tenant_id`'s scope in their order and in one
    /// transaction, each at its own instant: all of them or none.
    pub fn outbox_ack_all(
        &self,
        tenant_id: &str,
        leases: &[(&MutationOutboxLease, u64)],
    ) -> Result<(), String> {
        let owner = self.scope_handle(tenant_id)?;
        self.mutations.outbox_ack_all(&owner, leases)
    }

    /// Give several held leases of `tenant_id`'s scope back in one transaction, so their rows
    /// can be claimed at once: all of them or none.
    pub fn outbox_release_all(
        &self,
        tenant_id: &str,
        leases: &[MutationOutboxLease],
    ) -> Result<(), String> {
        let owner = self.scope_handle(tenant_id)?;
        self.mutations.outbox_release_all(&owner, leases)
    }
}
