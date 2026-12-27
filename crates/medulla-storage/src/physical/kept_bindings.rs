//! The scope bindings one open store has proved, each with the stored bytes it was proved from
//! (MEDULLA-DURABLE-KERNEL-R004.11).
//!
//! A binding proves nothing by being kept. Each use reads the stored row again and compares it with
//! these bytes; the same bytes prove the same identity of the same store, and any other row is
//! decoded and judged anew.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use medulla_mutation_types::mutation_scope::{MutationScopeDigest, MutationScopeIdentity};

use super::root::STORE_LOCK_POISONED;

pub(super) struct KeptBinding {
    identity: MutationScopeIdentity,
    pub(super) key: String,
    pub(super) stored: Vec<u8>,
}

#[derive(Default)]
pub(crate) struct KeptBindings(RwLock<HashMap<MutationScopeDigest, Arc<KeptBinding>>>);

impl KeptBindings {
    /// The binding proved for exactly this identity.
    pub(super) fn of(&self, identity: &MutationScopeIdentity) -> Option<Arc<KeptBinding>> {
        let kept = self.0.read().expect(STORE_LOCK_POISONED);
        let kept = kept.get(&identity.identity_digest())?;
        (kept.identity == *identity).then(|| Arc::clone(kept))
    }

    pub(super) fn keep(&self, identity: &MutationScopeIdentity, key: String, stored: &[u8]) {
        let kept = KeptBinding {
            identity: identity.clone(),
            key,
            stored: stored.to_vec(),
        };
        let mut all = self.0.write().expect(STORE_LOCK_POISONED);
        all.insert(identity.identity_digest(), Arc::new(kept));
    }

    pub(super) fn forget(&self, identity: &MutationScopeIdentity) {
        let mut all = self.0.write().expect(STORE_LOCK_POISONED);
        all.remove(&identity.identity_digest());
    }
}
