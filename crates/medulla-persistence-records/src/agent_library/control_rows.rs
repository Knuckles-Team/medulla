//! The bounded control-plane write every Agent Library control row goes through.

use medulla_storage::{ledger_scope_key, AgentLibraryOwner};
use medulla_transaction::{AdmittedOwnerWrite, Begin, MaintenanceBatch};

use super::AgentLibraryStore;

impl AgentLibraryStore {
    /// Apply one bounded Agent Library control-plane write for `tenant_id`.
    /// Shared by the write-back, decision-artifact, admission, reward and component rows.
    pub fn maintain_control_rows<F>(
        &self,
        tenant_id: &str,
        event: &str,
        apply: F,
    ) -> Result<(), String>
    where
        F: FnOnce(&AdmittedOwnerWrite<'_, AgentLibraryOwner>) -> Result<(), String>,
    {
        let owner = self.scope_handle(tenant_id)?;
        let subject = ledger_scope_key(owner.identity());
        let write = MaintenanceBatch::new(
            medulla_mutation_types::mutation_scope::DurabilityDomain::ControlPlane,
            event,
            &subject,
        );
        let (txn, batch, begun) = self
            .mutations
            .admit_current(&owner, |version| write.for_scope_version(&owner, version))?;
        let source_version = match begun {
            Begin::Replay(_) => return txn.abort(),
            Begin::Apply { source_version } => source_version,
        };
        let owner_write = txn.owner_rows(&owner, &batch)?;
        if let Err(error) = apply(&owner_write) {
            drop(owner_write);
            txn.abort()?;
            return Err(error);
        }
        owner_write.finish_owner()?;
        self.mutations
            .finish(&txn, &batch, None, 0, source_version)?;
        self.mutations.commit(txn, &batch)
    }
}
