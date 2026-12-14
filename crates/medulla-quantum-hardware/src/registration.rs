//! Credential-gated provider registration (MEDULLA-QUANTUM-WISDOM-R004).
//!
//! The served engine decides which hardware backends exist by asking THIS probe,
//! once per process, at the first quantum call served with a provider feature on:
//!
//! - a provider with NONE of its required credential environment variables set
//!   stays unregistered and absent — a default deployment links the adapters but
//!   registers nothing;
//! - a provider with its COMPLETE required set registers as a backend with its
//!   identity, capabilities and quota snapshot;
//! - a provider with a PARTIAL set refuses the registration, naming the MISSING
//!   VARIABLE NAMES and never their values — a half-configured deployment is a
//!   loud misconfiguration, never a silent fallback some caller could mistake
//!   for hardware capacity.
//!
//! The probe reads a [`CredentialSource`] (production [`EnvCredentials`], tests
//! [`StaticCredentials`]), performs NO network I/O and opens NO connection, and
//! runs at most once per process — the served handler caches the result,
//! including the refusal. Each registering provider's idle transport is
//! constructed once with it (no request is sent); the probe installs the
//! process's rustls crypto provider first, the convention every other
//! build-a-client site in this workspace follows. Credentials are populated
//! from the secret store at deploy time (the `S3_SECRET_KEY_ENV`/
//! `KVCACHE_TOKEN_ENV` convention documented in [`crate::credentials`]), never
//! from a call argument and never committed.
//!
//! The optional endpoint/region/session variables (`IBM_QUANTUM_IAM_URL`,
//! `IBM_QUANTUM_API_BASE`, `AWS_BRAKET_SESSION_TOKEN`, `AWS_BRAKET_REGION`) and
//! Azure's budget variables (`AZURE_QUANTUM_BUDGET_UNITS` /
//! `AZURE_QUANTUM_BUDGET_WINDOW_DAYS`) NEVER gate registration: the first group
//! is endpoint configuration, the second is quota configuration the adapters
//! enforce at submit time (Azure registers with a null budget until the operator
//! declares one).

use std::sync::Arc;

use medulla_quantum_core::backend::{BackendFamily, QuantumBackend};

use crate::credentials::CredentialSource;
use crate::quota::QuotaStatus;

/// The registration-time snapshot of one provider's rolling-window budget —
/// the numbers a caller sees in the served backend listing. No credential
/// value is ever stored here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QuotaSnapshot {
    /// The quota tracker's provider label (e.g. `ibm-quantum-open-plan`).
    pub tracker: &'static str,
    /// What the budget counts in (e.g. `qpu-seconds`).
    pub unit: &'static str,
    pub used: u64,
    pub limit: u64,
    pub remaining: u64,
    /// The rolling window's length in seconds.
    pub window_seconds: u64,
}

impl QuotaSnapshot {
    fn from_status(status: &QuotaStatus) -> Self {
        Self {
            tracker: status.provider,
            unit: status.unit_name,
            used: status.used.0,
            limit: status.limit.0,
            remaining: status.remaining.0,
            window_seconds: status.window.as_secs(),
        }
    }
}

/// One registered hardware backend: everything a caller needs to name and run
/// it, and everything the served listing reports about it.
pub struct RegisteredBackend {
    /// The backend id a run names to target this provider — a run may target a
    /// hardware backend ONLY through this registered id (planner R5 override).
    pub backend_id: String,
    /// The provider that owns the backend (`ibm` / `braket` / `azure`).
    pub provider: &'static str,
    /// The execution family (always [`BackendFamily::Hardware`] for this crate).
    pub family: BackendFamily,
    /// Whether the backend is exact-capable — always `false`: the whole Hardware
    /// family is conservatively non-exact (see this crate's module docs).
    pub exact_capable: bool,
    /// The provider's budget snapshot at registration time; `None` for a
    /// provider budget not yet configured (Azure before its budget variables
    /// are declared).
    pub quota: Option<QuotaSnapshot>,
    /// The runnable adapter instance the served handler dispatches to.
    pub backend: Arc<dyn QuantumBackend>,
}

// Hand-written so the Debug form never touches the adapter instance (a
// `dyn QuantumBackend` trait object carries no Debug bound): the debug form
// reports the registration's identity and quota, never anything credential-
// shaped.
impl std::fmt::Debug for RegisteredBackend {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RegisteredBackend")
            .field("backend_id", &self.backend_id)
            .field("provider", &self.provider)
            .field("family", &self.family)
            .field("exact_capable", &self.exact_capable)
            .field("quota", &self.quota)
            .finish_non_exhaustive()
    }
}

/// A provider whose required credential environment set is PARTIAL: some
/// variables are set, at least one is missing. The refusal names the missing
/// VARIABLE NAMES only — a credential VALUE never appears in this struct, its
/// [`Display`](std::fmt::Display) output, or anywhere else this crate logs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartialCredentials {
    /// The provider whose set is partial.
    pub provider: &'static str,
    /// The required environment variables that are unset or empty, in the
    /// provider's fixed declaration order.
    pub missing: Vec<&'static str>,
}

impl std::fmt::Display for PartialCredentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(
            f,
            "hardware provider '{}' has a partial credential set; missing required \
             environment variables: {}",
            self.provider,
            self.missing.join(", ")
        )
    }
}

/// What one provider's credential check found.
#[derive(Debug, Clone, PartialEq, Eq)]
enum ProviderState {
    /// NONE of the required variables is set: the provider stays unregistered.
    Absent,
    /// EVERY required variable is set and non-empty: register.
    Complete,
    /// SOME are set: refuse the registration, naming the missing variables.
    Partial(Vec<&'static str>),
}

fn provider_state(credentials: &dyn CredentialSource, required: &[&'static str]) -> ProviderState {
    // `require` resolves the value only to test presence; the value itself is
    // dropped here and never stored, logged, or returned.
    let missing: Vec<&'static str> = required
        .iter()
        .copied()
        .filter(|var| credentials.require(var).is_err())
        .collect();
    match missing.len() {
        0 => ProviderState::Complete,
        n if n == required.len() => ProviderState::Absent,
        _ => ProviderState::Partial(missing),
    }
}

/// Probe every provider feature compiled into this build, in the fixed order
/// ibm → braket → azure. The FIRST provider with a partial set fails the whole
/// probe (fail-closed): one half-configured provider must be loud, never
/// silently simulator-only while the operator believes hardware is live.
///
/// No network I/O happens here: the check reads the credential source, and each
/// registering provider is constructed through its existing `::new()` adapter
/// constructor (credential reads and any HTTP happen later, at submit time).
pub fn probe(
    credentials: &dyn CredentialSource,
) -> Result<Vec<RegisteredBackend>, PartialCredentials> {
    // Each registering provider's `::new()` builds its idle outbound transport,
    // and reqwest is compiled `rustls-no-provider`: the process must have a
    // crypto provider installed before the first client is built — the same
    // one-line convention the S3/object-store clients and the iceberg-federation
    // runtime follow. Another installer winning the race is fine: any installed
    // provider serves.
    let _ = rustls::crypto::ring::default_provider().install_default();

    let mut registered: Vec<RegisteredBackend> = Vec::new();

    #[cfg(feature = "ibm")]
    {
        let state = provider_state(
            credentials,
            &[
                crate::ibm::IBM_QUANTUM_API_KEY_ENV,
                crate::ibm::IBM_QUANTUM_INSTANCE_CRN_ENV,
            ],
        );
        match state {
            ProviderState::Absent => {}
            ProviderState::Complete => registered.push(register_ibm()),
            ProviderState::Partial(missing) => {
                return Err(PartialCredentials {
                    provider: "ibm",
                    missing,
                })
            }
        }
    }

    #[cfg(feature = "braket")]
    {
        let state = provider_state(
            credentials,
            &[
                crate::braket::AWS_BRAKET_ACCESS_KEY_ID_ENV,
                crate::braket::AWS_BRAKET_SECRET_ACCESS_KEY_ENV,
            ],
        );
        match state {
            ProviderState::Absent => {}
            ProviderState::Complete => registered.push(register_braket()),
            ProviderState::Partial(missing) => {
                return Err(PartialCredentials {
                    provider: "braket",
                    missing,
                })
            }
        }
    }

    #[cfg(feature = "azure")]
    {
        let state = provider_state(
            credentials,
            &[
                crate::azure::AZURE_QUANTUM_TENANT_ID_ENV,
                crate::azure::AZURE_QUANTUM_CLIENT_ID_ENV,
                crate::azure::AZURE_QUANTUM_CLIENT_SECRET_ENV,
                crate::azure::AZURE_QUANTUM_SUBSCRIPTION_ID_ENV,
                crate::azure::AZURE_QUANTUM_RESOURCE_GROUP_ENV,
                crate::azure::AZURE_QUANTUM_WORKSPACE_ENV,
                crate::azure::AZURE_QUANTUM_LOCATION_ENV,
            ],
        );
        match state {
            ProviderState::Absent => {}
            ProviderState::Complete => registered.push(register_azure()),
            ProviderState::Partial(missing) => {
                return Err(PartialCredentials {
                    provider: "azure",
                    missing,
                })
            }
        }
    }

    Ok(registered)
}

#[cfg(feature = "ibm")]
fn register_ibm() -> RegisteredBackend {
    let backend = crate::ibm::IbmQuantumBackend::new();
    let quota = QuotaSnapshot::from_status(&backend.quota_status());
    registered_from("ibm", Arc::new(backend), Some(quota))
}

#[cfg(feature = "braket")]
fn register_braket() -> RegisteredBackend {
    let backend = crate::braket::BraketBackend::new();
    let quota = QuotaSnapshot::from_status(&backend.quota_status());
    registered_from("braket", Arc::new(backend), Some(quota))
}

#[cfg(feature = "azure")]
fn register_azure() -> RegisteredBackend {
    let backend = crate::azure::AzureQuantumBackend::new();
    // Azure's budget is operator-declared at submit time; before that the
    // provider registers with a null quota, never a fabricated number.
    let quota = backend
        .quota_status()
        .map(|status| QuotaSnapshot::from_status(&status));
    registered_from("azure", Arc::new(backend), quota)
}

/// Build the registration record from a constructed adapter: identity, family
/// and exactness come from the adapter's OWN trait surface (never restated
/// here), the quota snapshot from its budget tracker.
fn registered_from(
    provider: &'static str,
    backend: Arc<dyn QuantumBackend>,
    quota: Option<QuotaSnapshot>,
) -> RegisteredBackend {
    RegisteredBackend {
        backend_id: backend.backend_id().0.clone(),
        provider,
        family: backend.family(),
        exact_capable: backend.capabilities().is_exact_capable,
        quota,
        backend,
    }
}
