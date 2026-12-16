//! One test-only composition root for every kernel-owned store this crate opens.
//!
//! RF-RULING-004 puts the scope-grant proof authority in the composition root:
//! only it may decide that a principal is entitled to serve a given scope. The
//! crate's tests, and the tests of the crates above it, have no such root, so they
//! use the verifier here. It is compiled only under `cfg(test)` or the
//! `test-support` feature.
//!
//! It is not a permissive stub. It is constructed for ONE `OwnerLayout` and
//! checks that layout, the principal and the proof bytes, so a store opened for
//! the wrong layout or principal still fails closed under test.

use medulla_storage::{OwnerLayout, PhysicalStoreIdentity, ScopeGrantVerifier};

/// The one principal the test verifier accepts.
pub const TEST_PRINCIPAL: &str =
    "principal:sha256:d70d97fc35a6e2dfbef26a2bca76a96c6dd2c4142ae2a14850deaf61b478bba0";
/// The one proof the test verifier accepts.
pub const TEST_PROOF: &[u8] = b"medulla-core-test-scope-grant";

/// A scope-grant verifier that accepts only [`TEST_PRINCIPAL`] with [`TEST_PROOF`]
/// on the native tenant, for the one owner layout it was built for.
pub struct TestScopeVerifier {
    /// The owner layout this verifier authorizes; every other layout is refused.
    pub layout: OwnerLayout,
}

impl ScopeGrantVerifier for TestScopeVerifier {
    fn verify(
        &self,
        _physical: &PhysicalStoreIdentity,
        layout: OwnerLayout,
        identity: &medulla_mutation_types::mutation_scope::MutationScopeIdentity,
        principal: &str,
        proof: &[u8],
    ) -> Result<(), String> {
        if layout != self.layout
            || identity.tenant().as_str() != "native"
            || principal != TEST_PRINCIPAL
            || proof != TEST_PROOF
        {
            return Err("test scope authority rejected".to_string());
        }
        Ok(())
    }
}
