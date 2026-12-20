//! The private-payload integrity authority of the admin-mutations store: the
//! transaction-recovery-plan cipher that sealed a 2PC recovery plan authenticates
//! it on every read and write.

use std::sync::Arc;

/// [`medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity`] for the admin-mutations store, backed by the
/// SAME transaction-recovery-plan cipher (D-ORC-50) that sealed the bytes in the first
/// place (`medulla_h_txn::txn::seal_txn_recovery_plan`/`open_txn_recovery_plan`). The storage
/// kernel enforces it on every private-payload read/write, so without a real authority
/// here every 2PC recovery-plan write/read fails closed — not optional plumbing.
#[cfg(feature = "security")]
struct TxnRecoveryPrivateIntegrity(medulla_kernel::crypto::ValueCipher);
/// Authenticate one sealed private payload against the binding carried by its
/// parent receipt. SPARQL recovery binds the exact plaintext digest. Transaction
/// recovery binds the stable semantic intent so a retry may carry fresh OCC
/// observations without becoming a different operation.
#[cfg(feature = "security")]
pub fn authenticate_private_payload(
    cipher: &medulla_kernel::crypto::ValueCipher,
    sealed: &[u8],
    expected_binding: &str,
) -> Result<(), String> {
    use sha2::Digest;
    let plaintext = cipher.unseal(sealed)?;
    let exact_binding = hex::encode(sha2::Sha256::digest(&plaintext));
    let semantic_binding = medulla_server_api::txn::GraphTxnState::decode_recovery_plan(
        &plaintext,
        "private-recovery-integrity".to_string(),
    )
    .and_then(|txn| txn.replay_intent_digest())
    .ok();
    [Some(exact_binding), semantic_binding]
        .into_iter()
        .flatten()
        .any(|binding| binding == expected_binding)
        .then_some(())
        .ok_or_else(|| {
            "private recovery payload digest does not match its parent receipt".to_string()
        })
}
#[cfg(feature = "security")]
impl medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity
    for TxnRecoveryPrivateIntegrity
{
    fn authenticate(&self, sealed: &[u8], expected_plaintext_digest: &str) -> Result<(), String> {
        authenticate_private_payload(&self.0, sealed, expected_plaintext_digest)
    }
}
/// Resolve the admin-mutations store's private-payload integrity authority. Reads the
/// SAME `MEDULLA_TXN_RECOVERY_KEY` (falling back to the shared data key) as every
/// shard writer's own `txn_recovery_cipher`, but as a function of the environment
/// rather than of any one shard (none is constructed yet at this call site). `None` without the
/// `security` feature or the key: the write/read path already fails closed itself there.
#[cfg(feature = "security")]
pub fn admin_mutations_private_integrity(
) -> Option<Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>> {
    medulla_kernel::crypto::ValueCipher::from_env_for_txn_recovery().map(|cipher| {
        Arc::new(TxnRecoveryPrivateIntegrity(cipher))
            as Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>
    })
}

/// [`admin_mutations_private_integrity`] under an explicit at-rest posture: the store opened
/// under that posture authenticates its private payloads with the same recovery cipher.
#[cfg(feature = "security")]
pub fn admin_mutations_private_integrity_under(
    crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Option<Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>> {
    crypto.txn_recovery_cipher().map(|cipher| {
        Arc::new(TxnRecoveryPrivateIntegrity(cipher))
            as Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>
    })
}

/// Without the `security` feature there is no recovery cipher, so there is no
/// admin-mutations private-payload integrity authority.
#[cfg(not(feature = "security"))]
pub fn admin_mutations_private_integrity(
) -> Option<Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>> {
    None
}

/// Without the `security` feature there is no recovery cipher under any at-rest
/// posture, so there is no admin-mutations private-payload integrity authority.
#[cfg(not(feature = "security"))]
pub fn admin_mutations_private_integrity_under(
    _crypto: &medulla_kernel::crypto::AtRestConfig,
) -> Option<Arc<dyn medulla_storage_recovery::physical::integrity::PrivatePayloadIntegrity>> {
    None
}
