//! Integration tests for the credential-gated registration probe
//! ([`medulla_quantum_hardware::registration`], MEDULLA-QUANTUM-WISDOM-R004).
//!
//! Every test runs against [`StaticCredentials`] with fake credentials: no
//! network, no ambient environment variables, no real provider budget.
#![cfg(feature = "ibm")]

use medulla_quantum_core::backend::BackendFamily;
use medulla_quantum_hardware::credentials::StaticCredentials;
use medulla_quantum_hardware::ibm::{IBM_QUANTUM_API_KEY_ENV, IBM_QUANTUM_INSTANCE_CRN_ENV};
use medulla_quantum_hardware::registration::probe;

// spec: MEDULLA-QUANTUM-WISDOM-R004
#[test]
fn test_no_credentials_leave_every_provider_unregistered() {
    let registered = probe(&StaticCredentials::new()).expect("no set is absent, not partial");
    assert!(
        registered.is_empty(),
        "a deployment with no credential variables registers no hardware backend"
    );
}

// spec: MEDULLA-QUANTUM-WISDOM-R004
#[test]
fn test_a_complete_credential_set_registers_the_provider() {
    let creds = StaticCredentials::new()
        .with(IBM_QUANTUM_API_KEY_ENV, "fake-api-key")
        .with(IBM_QUANTUM_INSTANCE_CRN_ENV, "crn:v1:fake:instance");
    let registered = probe(&creds).expect("a complete IBM set registers");
    assert_eq!(registered.len(), 1, "only the IBM set is complete here");
    let ibm = &registered[0];
    assert_eq!(ibm.backend_id, "hardware-ibm");
    assert_eq!(ibm.provider, "ibm");
    assert_eq!(ibm.family, BackendFamily::Hardware);
    assert!(!ibm.exact_capable, "the Hardware family is never exact");
    let quota = ibm.quota.expect("IBM registers with its Open Plan budget");
    assert_eq!(quota.tracker, "ibm-quantum-open-plan");
    assert_eq!(quota.unit, "qpu-seconds");
    assert_eq!(quota.used, 0);
    assert_eq!(quota.limit, 600);
    assert_eq!(quota.remaining, 600);
}

// spec: MEDULLA-QUANTUM-WISDOM-R004
#[test]
fn test_a_partial_credential_set_refuses_naming_the_missing_variable() {
    // The API key is set, the instance CRN is missing: a PARTIAL set, never an
    // absence — the probe refuses instead of silently skipping the provider.
    let creds = StaticCredentials::new().with(IBM_QUANTUM_API_KEY_ENV, "fake-api-key");
    let refusal = probe(&creds).expect_err("a partial set refuses the registration");
    assert_eq!(refusal.provider, "ibm");
    assert_eq!(refusal.missing, vec![IBM_QUANTUM_INSTANCE_CRN_ENV]);
}

// spec: MEDULLA-QUANTUM-WISDOM-R004
#[test]
fn test_the_partial_set_refusal_never_names_a_credential_value() {
    const FAKE_VALUE: &str = "fake-secret-value-never-log-this";
    let creds = StaticCredentials::new().with(IBM_QUANTUM_API_KEY_ENV, FAKE_VALUE);
    let refusal = probe(&creds).expect_err("a partial set refuses the registration");
    let detail = refusal.to_string();
    assert!(
        detail.contains(IBM_QUANTUM_INSTANCE_CRN_ENV),
        "the refusal names the missing variable: {detail}"
    );
    assert!(
        !detail.contains(FAKE_VALUE),
        "the refusal names the missing VARIABLE, never a credential VALUE: {detail}"
    );
    assert!(
        !format!("{refusal:?}").contains(FAKE_VALUE),
        "the refusal's debug form carries variable names only"
    );
}
