//! The decoded authorization image, kept while its stored bytes are the same
//! (MEDULLA-IDENTITY-R765.10).
//!
//! Every access decision reads the stored image. Decoding it costs more than the decision, and
//! it changes only when a role, a grant or an identity does. The three stored records are read
//! in the snapshot of each decision and compared byte for byte with the ones the kept image was
//! decoded from; a difference of any byte decodes them again. No clock, counter or notification
//! takes part, so a write by any route is seen by the first decision that opens after it.

use std::collections::BTreeMap;
use std::sync::Arc;

use medulla_identity_core_types::acl::AgentIdentity;
use medulla_storage::{RbacOwner, ScopedRead};
use parking_lot::Mutex;

use super::{
    authority_identity_digest, authority_policy_digest, IdentityBootstrapState, RbacPersistError,
    BOOTSTRAP_KEY, IDENTITIES_KEY, POLICY_KEY, RBAC_TABLE,
};
use crate::rbac::RbacPolicy;

/// The decoded policy, identities and bootstrap state with their canonical digests.
pub(super) struct AuthorityImage {
    pub(super) policy: RbacPolicy,
    pub(super) identities: BTreeMap<String, AgentIdentity>,
    pub(super) bootstrap: IdentityBootstrapState,
    pub(super) policy_digest: String,
    pub(super) identity_digest: String,
}

impl AuthorityImage {
    pub(super) fn new(
        policy: RbacPolicy,
        identities: BTreeMap<String, AgentIdentity>,
        bootstrap: IdentityBootstrapState,
    ) -> Result<Self, RbacPersistError> {
        Ok(Self {
            policy_digest: authority_policy_digest(&policy)?,
            identity_digest: authority_identity_digest(&identities)?,
            policy,
            identities,
            bootstrap,
        })
    }
}

struct Kept {
    /// The stored bytes of the policy, the identities and the bootstrap state.
    stored: [Vec<u8>; 3],
    image: Arc<AuthorityImage>,
}

/// The last image a store decoded.
#[derive(Default)]
pub(super) struct KeptImage(Mutex<Option<Arc<Kept>>>);

impl KeptImage {
    /// The image as `read` sees it. An absent or undecodable record refuses, whatever is kept.
    pub(super) fn read_authority_image(
        &self,
        read: &ScopedRead<'_, RbacOwner>,
    ) -> Result<Arc<AuthorityImage>, RbacPersistError> {
        let table = read
            .open_owner_table(RBAC_TABLE)
            .map_err(RbacPersistError::Redb)?;
        let record = |key: &str, absent: &'static str| {
            table
                .get(key)
                .map_err(|error| RbacPersistError::Redb(error.to_string()))?
                .ok_or(RbacPersistError::IncompleteState(absent))
        };
        let policy = record(POLICY_KEY, "mandatory policy record is absent")?;
        let identities = record(IDENTITIES_KEY, "mandatory identities record is absent")?;
        let bootstrap = record(
            BOOTSTRAP_KEY,
            "mandatory identity bootstrap record is absent",
        )?;
        let stored = [policy.value(), identities.value(), bootstrap.value()];
        let kept = self.0.lock().clone();
        if let Some(kept) = kept.filter(|kept| kept.stored == stored) {
            return Ok(Arc::clone(&kept.image));
        }
        let policy = serde_json::from_slice(stored[0]).map_err(|error| {
            match super::delegation_rows::in_image(stored[0]) {
                true => RbacPersistError::DelegationsInImage,
                false => error.into(),
            }
        })?;
        let image = Arc::new(AuthorityImage::new(
            policy,
            serde_json::from_slice(stored[1])?,
            serde_json::from_slice(stored[2])?,
        )?);
        *self.0.lock() = Some(Arc::new(Kept {
            stored: stored.map(<[u8]>::to_vec),
            image: Arc::clone(&image),
        }));
        Ok(image)
    }
}
