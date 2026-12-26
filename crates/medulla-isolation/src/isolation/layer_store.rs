use super::*;

impl Default for IsolationLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl IsolationLayer {
    pub fn new() -> Self {
        IsolationLayer {
            agents: HashMap::new(),
            #[cfg(feature = "security")]
            rbac: crate::rbac::RbacPolicy::new(),
            #[cfg(feature = "security")]
            identity_bootstrap: crate::rbac_persist::IdentityBootstrapState::Pending,
            #[cfg(feature = "security")]
            persist_revision: 0,
            #[cfg(feature = "security")]
            persist: Some(std::sync::Arc::new(
                crate::rbac_persist::MemoryRbacStore::new(),
            )),
            #[cfg(feature = "security")]
            denials: Default::default(),
            #[cfg(feature = "security")]
            pending_audit_annotate: None,
            #[cfg(feature = "security")]
            governed_clock: std::sync::Arc::new(medulla_types::clock::SystemClock),
        }
    }

    /// Open an [`IsolationLayer`] backed by the durable, kernel-owned RBAC
    /// store at `dir`.
    ///
    /// `verifier` is the composition root's scope-grant proof authority
    /// (RF-RULING-004): the storage kernel owns the physical file, and only the
    /// root may decide that `principal` is entitled to serve its
    /// `security-control` scope. This layer never interprets the proof bytes.
    #[cfg(feature = "security")]
    pub fn with_persist_dir<P: AsRef<std::path::Path>>(
        dir: P,
        verifier: &dyn medulla_storage::ScopeGrantVerifier,
        principal: &str,
        proof: &[u8],
    ) -> Result<Self, crate::rbac_persist::RbacPersistError> {
        let store = crate::rbac_persist::RbacStore::open(dir, verifier, principal, proof)?;
        Self::with_policy_store(std::sync::Arc::new(store))
    }

    /// Native adapter seam. It loads and validates the same complete durable
    /// image as the directory opener. Atomic-store fault fixtures also use it.
    #[doc(hidden)]
    #[cfg(feature = "security")]
    pub fn with_policy_store(
        store: std::sync::Arc<dyn crate::rbac_persist::RbacPolicyStore>,
    ) -> Result<Self, crate::rbac_persist::RbacPersistError> {
        let snapshot = store.authority_snapshot()?;
        let persist_revision = snapshot.revision();
        let rbac = snapshot.policy().clone();
        let identities = snapshot.identities().clone();
        let identity_bootstrap = snapshot.bootstrap();
        if identity_bootstrap == crate::rbac_persist::IdentityBootstrapState::Pending
            && !holds_only_identity_store_state(&rbac, &identities)
        {
            return Err(crate::rbac_persist::RbacPersistError::IncompleteState(
                "pending identity bootstrap requires an empty policy and identity map",
            ));
        }
        let agents: HashMap<String, AgentIdentity> = identities.into_iter().collect();
        Ok(IsolationLayer {
            agents,
            rbac,
            identity_bootstrap,
            persist_revision,
            persist: Some(store),
            denials: Default::default(),
            #[cfg(feature = "security")]
            pending_audit_annotate: None,
            #[cfg(feature = "security")]
            governed_clock: std::sync::Arc::new(medulla_types::clock::SystemClock),
        })
    }

    /// Return the durable identity/RBAC policy store bound to this layer.
    #[cfg(feature = "security")]
    pub fn policy_store(&self) -> Option<std::sync::Arc<dyn crate::rbac_persist::RbacPolicyStore>> {
        self.persist.clone()
    }

    /// The rights `agent` is admitted on at `now_ms`, to be asked again where its write commits
    /// (MEDULLA-IDENTITY-R760.29); `None` without a policy store, where nothing is admitted.
    #[cfg(feature = "security")]
    pub fn admitted_rights(
        &self,
        agent: &str,
        delegation: Option<crate::rbac_persist::kept_rights::ActingDelegation>,
        now_ms: u64,
    ) -> Option<std::sync::Arc<dyn medulla_semantic_index::commit_rights::CommitRights>> {
        let store = self.persist.clone()?;
        Some(crate::rbac_persist::kept_rights::admitted(
            store, agent, delegation, now_ms,
        ))
    }

    /// MEDULLA-DECISION-ENGINE-R036.103: a reservation or its release moves the durable
    /// revision without changing the policy or the identities. Adopt the new revision only
    /// when the durable image still equals this layer's, so the next checked save is not
    /// refused as stale.
    #[cfg(feature = "security")]
    pub fn adopt_reservation_revision(&mut self) -> Result<(), String> {
        let Some(store) = self.persist.clone() else {
            return Ok(());
        };
        let snapshot = store
            .authority_snapshot()
            .map_err(|error| error.to_string())?;
        let identities: std::collections::BTreeMap<String, AgentIdentity> = self
            .agents
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        let policy = crate::rbac_persist::authority_policy_digest(&self.rbac)
            .map_err(|error| error.to_string())?;
        let identity = crate::rbac_persist::authority_identity_digest(&identities)
            .map_err(|error| error.to_string())?;
        if snapshot.policy_digest() != policy || snapshot.identity_digest() != identity {
            return Err("RBAC_REVISION_STALE: the durable image differs from the layer".into());
        }
        self.persist_revision = snapshot.revision();
        Ok(())
    }

    /// Write through the complete RBAC and identity state.
    #[cfg(feature = "security")]
    pub(super) fn persist_state(&mut self) -> Result<(), String> {
        self.persist_state_with(None)
    }

    /// [`Self::persist_state`] with the one delegation the same op changed.
    #[cfg(feature = "security")]
    pub(super) fn persist_state_with(
        &mut self,
        delegation: Option<&medulla_identity_core_types_store::store::delegation::DelegationChange>,
    ) -> Result<(), String> {
        let identities: std::collections::BTreeMap<String, AgentIdentity> = self
            .agents
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        // MEDULLA-IDENTITY-R002: commit the staged audit annotation in this
        // same save, before the image is written; drop it when later
        // entries make it stale.
        if let Some(pending) = self.pending_audit_annotate.take() {
            if self.rbac.identity_store().audit_trail().last_seq() == pending.expected_last_seq {
                let after_digest =
                    crate::rbac_persist::authorization_digest(&self.rbac, &identities)
                        .unwrap_or_default();
                self.rbac
                    .identity_store_mut()
                    .audit_trail_mut()
                    .annotate_since(
                        pending.before_seq,
                        pending.tenant.as_deref(),
                        Some(
                            medulla_identity_core_types::identity::AuthorizationDigestChange {
                                from: Some(pending.before_digest),
                                to: Some(after_digest),
                            },
                        ),
                    );
            }
        }
        let store = self
            .persist
            .as_ref()
            .ok_or_else(|| "identity/RBAC policy store is not bound".to_string())?;
        let (expected, bootstrap) = (self.persist_revision, self.identity_bootstrap);
        let saved = match delegation {
            None => store.compare_and_save(expected, &self.rbac, &identities, bootstrap),
            Some(change) => store.compare_and_save_delegation(
                expected,
                &self.rbac,
                &identities,
                bootstrap,
                change,
            ),
        };
        let committed_revision = saved.map_err(|error| match error {
            // A stale preimage is a typed refusal: its code leads the message so the
            // served boundary classifies it (RBAC_STALE_REVISION) instead of INTERNAL.
            stale @ crate::rbac_persist::RbacPersistError::StaleRevision { .. } => {
                stale.to_string()
            }
            other => format!("identity/RBAC policy save failed: {other}"),
        })?;
        self.persist_revision = committed_revision;
        Ok(())
    }
}

/// The durable open's CORRUPTION check: whether a policy image persisted as
/// pending its System bootstrap holds nothing but what the identity store
/// projects (its `idm:` roles and grants and the principals it manages).
/// Anything else before bootstrap is corruption. It deliberately admits real
/// store principals (a store used before the System bootstrap is legitimate)
/// and does NOT decide whether the bootstrap is open: that is
/// [`holds_only_identity_seed`], evaluated live on every check, so a reopened
/// image holding a real principal comes back with the bootstrap closed.
#[cfg(feature = "security")]
pub(super) fn holds_only_identity_store_state(
    rbac: &crate::rbac::RbacPolicy,
    identities: &std::collections::BTreeMap<String, AgentIdentity>,
) -> bool {
    let store = rbac.identity_store();
    identities.keys().all(|principal| store.manages(principal)) && projection_only(rbac)
}

/// Whether every role and grant is the identity store's own projection.
#[cfg(feature = "security")]
fn projection_only(rbac: &crate::rbac::RbacPolicy) -> bool {
    let owned =
        |name: &str| name.starts_with(medulla_identity_core_types::identity::RBAC_ROLE_PREFIX);
    rbac.roles().all(|role| owned(&role.name))
        && rbac.grants().iter().all(|grant| owned(&grant.role))
}

/// Whether the policy holds nothing but the identity store's SEED (see
/// `IdentityStore::holds_only_seed`): the built-in roles and grants and at
/// most the credential-less bootstrap principal. This -- not
/// [`holds_only_identity_store_state`] -- decides whether the System
/// bootstrap is still open: a real principal, credential or grant made
/// through the store closes it for good.
#[cfg(feature = "security")]
pub(super) fn holds_only_identity_seed<'a>(
    rbac: &crate::rbac::RbacPolicy,
    mut principals: impl Iterator<Item = &'a String>,
) -> bool {
    principals
        .all(|principal| principal == medulla_identity_core_types::identity::BOOTSTRAP_PRINCIPAL)
        && rbac.identity_store().holds_only_seed()
        && projection_only(rbac)
}

/// A policy-image transition's failure: its own refusal, or the write.
#[cfg(feature = "security")]
pub(super) enum PolicyWriteError<E> {
    Refused(E),
    Persist(String),
}

#[cfg(feature = "security")]
impl IsolationLayer {
    /// Apply `transition` to the RBAC policy image and write it through; a
    /// refusal or a failed write leaves the image exactly as it was. The one
    /// discipline behind elevations and governed changes.
    pub(super) fn transact_policy<R, E>(
        &mut self,
        transition: impl FnOnce(&mut crate::rbac::RbacPolicy) -> Result<R, E>,
    ) -> Result<R, PolicyWriteError<E>> {
        let previous = self.rbac.clone();
        let outcome = match transition(&mut self.rbac) {
            Ok(outcome) => outcome,
            Err(refusal) => {
                self.rbac = previous;
                return Err(PolicyWriteError::Refused(refusal));
            }
        };
        if let Err(error) = self.persist_state() {
            self.rbac = previous;
            return Err(PolicyWriteError::Persist(error));
        }
        Ok(outcome)
    }
}
