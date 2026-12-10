# Seam: the engine's TLS crypto posture implements the pipelines crypto-agility standard

Provider: pipelines PIPE-GATES-R112
Provider: pipelines PIPE-GATES-R112.3
Consumer: medulla MEDULLA-CONTRACT-R065.2

The pipelines crypto-agility standard (`PIPE-GATES-R112`; `reference/crypto-agility.md` in the
pipelines repository) approves TLS 1.3 preferred, hybrid key exchange where peers support it, and
migration to ML-KEM, ML-DSA and SLH-DSA per FIPS 203, FIPS 204 and FIPS 205. MEDULLA-CONTRACT-R065.2
makes aws-lc-rs the backend of every TLS and crypto surface that offers it, because ring has no
post-quantum KEM path and rustls exposes the X25519MLKEM768 hybrid group only through the aws-lc-rs
provider under `prefer-post-quantum`. Every listener and outbound client names that provider
itself (MEDULLA-DURABLE-KERNEL-R860.7, MEDULLA-DURABLE-KERNEL-R860.8, MEDULLA-DURABLE-KERNEL-R881).

## Wire shape

Document-to-contract, no runtime wire. The provider side is the standard document: the approved
posture list (transport, key establishment, signatures, inventory, cadence) in
`reference/crypto-agility.md`. The consumer side is the MEDULLA-CONTRACT-R065.2 row: one TLS and
crypto backend, `aws-lc-rs`, on every surface that offers it, with the remaining `ring` dependents
confined in `Cargo.lock` to a reasoned set.

## Authoritative types

No Rust types cross this seam. The authoritative artifacts are the standard document
(`reference/crypto-agility.md`, pipelines) and the requirements row
(`specs/public-engine-contract-and-release/requirements.md`, `MEDULLA-CONTRACT-R065.2`, medulla).

## Test vectors

- medulla: `tests/test_cargo_lock_duplicates.py::test_one_tls_and_crypto_backend` (L1) proves the
  lock-level backend confinement;
  `crates/medulla-server/src/transport/tests.rs::the_tls_listener_prefers_post_quantum_hybrid_key_exchange`
  and `::the_tls_listener_handshakes_with_a_client` (L1, MEDULLA-DURABLE-KERNEL-R860.7) prove the
  provider leads with X25519MLKEM768 and a real handshake negotiates it;
  `crates/medulla-federation/src/outbound_tls/tests.rs::an_operator_ca_is_trusted_and_the_hybrid_group_is_negotiated`
  (L1, MEDULLA-DURABLE-KERNEL-R881.1) proves an outbound client negotiates it.
- pipelines: `tests/test_crypto_agility_doc.py` proves the standard document carries the mandated
  posture (PIPE-GATES-R112.3 / SC-007).

## Refusal codes

This seam is document-to-contract and carries no wire refusal codes. The listener's fail-closed
refusals for missing or invalid TLS material are owned by MEDULLA-DURABLE-KERNEL-R860.7 and keep
the existing `prepare_tcp_tls` error forms; the outbound clients' operator CA refusals are owned by
MEDULLA-DURABLE-KERNEL-R881.1.

## Owner rows

- pipelines: PIPE-GATES-R112 (crypto-agility standard: approved posture, crypto inventory, cadence),
  PIPE-GATES-R112.3 (the contract test proving the document carries the mandated posture).
- medulla: MEDULLA-CONTRACT-R065.2 (one TLS and crypto backend: aws-lc-rs on every surface that
  offers it).
