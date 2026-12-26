use super::{
    AgentIdentity, BTreeMap, IdentityBootstrapState, RbacAuthoritySnapshot, RbacPersistError,
    RbacPolicy, RbacPolicyStore,
};
use medulla_identity_core_types::identity::delegation::DelegationRecord;
use medulla_identity_core_types_store::store::delegation::{
    delegation_end, ended_delegation, DelegationChange, DELEGATION_KEPT_WHOLE_MS, ENDED_PER_WRITE,
};

/// Current in-process policy store used by embedded/test isolation layers that do not
/// have a filesystem persistence directory. It preserves the same atomic full-image
/// contract as redb; there is no absent or no-op persistence state.
#[derive(Debug, Default)]
pub struct MemoryRbacStore {
    /// Policy, identities, bootstrap state, and the store revision under ONE
    /// lock so `authority_snapshot` cannot compose a revision with a policy
    /// image from a different checked write.
    ///
    /// GRAPH-POLICY-LEASE-CONTRACT.md §2.4 (R5): this store has no
    /// mutation ledger to reuse an existing durable counter from
    /// (unlike `RbacStore`), so the fourth slot is a genuinely new counter,
    /// incremented once per successful checked write -- the in-memory analogue of the
    /// same "monotonic, bumped once per successful save" property.
    state: parking_lot::RwLock<(
        RbacPolicy,
        BTreeMap<String, AgentIdentity>,
        IdentityBootstrapState,
        u64,
    )>,
    /// The delegations and the ends of the live ones, changed under the lock of `state`.
    delegations: parking_lot::RwLock<Delegations>,
}

#[derive(Debug, Default)]
struct Delegations {
    rows: BTreeMap<String, DelegationRecord>,
    ends: std::collections::BTreeSet<(u64, String)>,
}

impl Delegations {
    fn write(&mut self, change: &DelegationChange) {
        let id = &change.id;
        let before = self.rows.insert(id.clone(), change.record.clone());
        let counts = before.is_none_or(|row| self.ends.remove(&(delegation_end(&row), id.clone())));
        if counts {
            let end = delegation_end(&change.record);
            self.ends.insert((end, id.clone()));
        }
        let until = change.now_ms.saturating_sub(DELEGATION_KEPT_WHOLE_MS);
        for _ in 0..ENDED_PER_WRITE {
            if self.ends.first().is_none_or(|(end, _)| *end >= until) {
                break;
            }
            let Some((_, id)) = self.ends.pop_first() else {
                break;
            };
            if let Some(row) = self.rows.remove(&id) {
                self.rows.insert(id, ended_delegation(row));
            }
        }
    }
}

impl MemoryRbacStore {
    pub fn new() -> Self {
        Self::default()
    }

    fn save_with(
        &self,
        expected_revision: u64,
        (policy, identities, bootstrap): (
            &RbacPolicy,
            &BTreeMap<String, AgentIdentity>,
            IdentityBootstrapState,
        ),
        delegation: Option<&DelegationChange>,
    ) -> Result<u64, RbacPersistError> {
        let mut state = self.state.write();
        if state.3 != expected_revision {
            return Err(RbacPersistError::StaleRevision {
                expected: expected_revision,
                actual: state.3,
            });
        }
        let revision = state.3.checked_add(1).ok_or_else(|| {
            RbacPersistError::Redb("identity/RBAC state version overflow".to_string())
        })?;
        *state = (policy.clone(), identities.clone(), bootstrap, revision);
        if let Some(change) = delegation {
            self.delegations.write().write(change);
        }
        Ok(revision)
    }
}

impl RbacPolicyStore for MemoryRbacStore {
    fn load(
        &self,
    ) -> Result<
        (
            RbacPolicy,
            BTreeMap<String, AgentIdentity>,
            IdentityBootstrapState,
        ),
        RbacPersistError,
    > {
        let state = self.state.read();
        Ok((state.0.clone(), state.1.clone(), state.2))
    }

    fn compare_and_save(
        &self,
        expected_revision: u64,
        policy: &RbacPolicy,
        identities: &BTreeMap<String, AgentIdentity>,
        bootstrap: IdentityBootstrapState,
    ) -> Result<u64, RbacPersistError> {
        self.save_with(expected_revision, (policy, identities, bootstrap), None)
    }

    fn compare_and_save_delegation(
        &self,
        expected_revision: u64,
        policy: &RbacPolicy,
        identities: &BTreeMap<String, AgentIdentity>,
        bootstrap: IdentityBootstrapState,
        change: &DelegationChange,
    ) -> Result<u64, RbacPersistError> {
        let state = (policy, identities, bootstrap);
        self.save_with(expected_revision, state, Some(change))
    }

    fn delegation(&self, id: &str) -> Result<Option<DelegationRecord>, RbacPersistError> {
        Ok(self.delegations.read().rows.get(id).cloned())
    }

    fn live_delegations(&self) -> Result<usize, RbacPersistError> {
        Ok(self.delegations.read().ends.len())
    }

    fn authority_snapshot(&self) -> Result<RbacAuthoritySnapshot, RbacPersistError> {
        let state = self.state.read();
        RbacAuthoritySnapshot::from_parts(state.3, state.0.clone(), state.1.clone(), state.2)
    }

    fn current_version(&self) -> Result<u64, RbacPersistError> {
        Ok(self.state.read().3)
    }
}
