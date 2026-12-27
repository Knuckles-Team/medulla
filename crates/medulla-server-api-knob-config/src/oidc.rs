//! Shared OIDC/JWKS bearer-token verification core (feature `oidc`).
//!
//! One RSA-signature-against-JWKS verifier (issuer/audience/expiry,
//! Keycloak-compatible) reused by three independently-configured surfaces:
//!
//! * the ancillary KV-cache HTTP surface (`medulla_server::kvcache_http`,
//!   `MEDULLA_KVCACHE_JWT_*`) — [`JwtValidator::from_env`] +
//!   [`JwtValidator::validate`] (a bare bool: does this bearer token belong to
//!   a caller allowed to touch KV pages);
//! * the `/sparql` SELECT/CONSTRUCT/ASK read leg (`medulla_server::sparql_http`, A18,
//!   `MEDULLA_SPARQL_JWT_*`) — [`JwtValidator::from_env_sparql`] +
//!   [`JwtValidator::validate`], the SAME bearer/JWT credential SHAPE as the
//!   KV-cache surface (a caller entitled to KV pages is not automatically
//!   entitled to run federated SPARQL reads, so it is independently
//!   configured rather than sharing the KV-cache surface's issuer);
//! * the Iceberg-REST catalog surface (`medulla_server::lake::rest`, BUG-222,
//!   `MEDULLA_ICEBERG_JWT_*`) — [`JwtValidator::from_env_iceberg`] +
//!   [`JwtValidator::validate_claims`] (the Iceberg REST spec's own native
//!   mechanism is an OAuth2 bearer, and — unlike the two bare-boolean surfaces
//!   above — the verified `tenant` claim is itself compared against this
//!   deployment's configured tenant before a `CarrierAuthority` is minted, so
//!   a validly-signed bearer for a different tenant is rejected);
//! * the primary `eg2.` request envelope (`medulla_server::auth`,
//!   `MEDULLA_OIDC_JWT_*`) — [`JwtValidator::from_env_primary`] +
//!   [`JwtValidator::validate_claims`] (the verified subject/tenant/roles/
//!   scopes, so `medulla_server::auth` can bind the envelope's SELF-ASSERTED
//!   principal/tenant/roles/scopes to a REAL external identity and reject a
//!   mismatch — closing the gap where a holder of the shared HMAC secret
//!   could otherwise claim to be anyone).
//!
//! All four entry points share one verification core ([`JwtValidator::decode_with`])
//! so a signature/issuer/audience/expiry check behaves identically everywhere;
//! only the claim projection differs (a bare boolean vs. a typed claim set).
//! This module writes NO signature/JWKS code of its own beyond what already
//! shipped for the KV-cache surface — each additional surface only adds an
//! independently configured identity over the same checks.
//!
//! JWKS keys are primed once at startup and lazily re-fetched on a `kid` miss so
//! a Keycloak signing-key rotation self-heals without a restart. Validation
//! NEVER panics — any failure is a rejected request (`None`/`false`), the
//! fail-closed posture.
//!
//! [`IssuerTrustList`] is the ordered multi-issuer trust list of
//! MEDULLA-IDENTITY-R001: each entry pairs an issuer, its JWKS source, its
//! audience and the one principal kind it may mint. The verifier tries the
//! entries in order, refuses an ambiguous (duplicate-issuer) list at
//! construction, and enforces the per-issuer `allowed_kind` against the
//! token's declared `principal_kind` claim before the verified claims can be
//! used to build the request envelope.

use std::collections::{HashMap, HashSet};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use jsonwebtoken::errors::ErrorKind;
use jsonwebtoken::jwk::JwkSet;
use jsonwebtoken::{decode, decode_header, Algorithm, DecodingKey, Validation};
use serde::Deserialize;

/// Env: explicit KV-cache-surface issuer, else reuse the platform's inbound-JWT
/// / OIDC issuer.
const ISSUER_ENVS: &[&str] = &[
    "MEDULLA_KVCACHE_JWT_ISSUER",
    "FASTMCP_SERVER_AUTH_JWT_ISSUER",
    "OIDC_ISSUER",
];
/// Env: explicit KV-cache-surface audience, else the platform's fleet audience.
const AUDIENCE_ENVS: &[&str] = &[
    "MEDULLA_KVCACHE_JWT_AUDIENCE",
    "FASTMCP_SERVER_AUTH_JWT_AUDIENCE",
    "OIDC_AUDIENCE",
];
/// Env: explicit KV-cache-surface JWKS URL. Discovery and vendor-specific URL
/// construction belong at the deployment boundary; the engine never guesses an
/// identity-provider layout.
const JWKS_URL_ENV: &str = "MEDULLA_KVCACHE_JWKS_URL";

/// Env: explicit `/sparql` SELECT/CONSTRUCT/ASK read-leg issuer (A18), else
/// reuse the platform's inbound-JWT / OIDC issuer. Independent of the
/// KV-cache surface's issuer — a caller entitled to KV pages is not
/// automatically entitled to run federated SPARQL reads.
const SPARQL_ISSUER_ENVS: &[&str] = &[
    "MEDULLA_SPARQL_JWT_ISSUER",
    "FASTMCP_SERVER_AUTH_JWT_ISSUER",
    "OIDC_ISSUER",
];
/// Env: explicit `/sparql` read-leg audience, else the platform's fleet audience.
const SPARQL_AUDIENCE_ENVS: &[&str] = &[
    "MEDULLA_SPARQL_JWT_AUDIENCE",
    "FASTMCP_SERVER_AUTH_JWT_AUDIENCE",
    "OIDC_AUDIENCE",
];
/// Env: explicit `/sparql` read-leg JWKS URL. No generic fallback, same
/// reasoning as [`JWKS_URL_ENV`].
const SPARQL_JWKS_URL_ENV: &str = "MEDULLA_SPARQL_JWKS_URL";

/// Env: explicit Iceberg-REST catalog surface issuer (BUG-222), else reuse
/// the platform's inbound-JWT / OIDC issuer. Independent of the KV-cache/
/// `/sparql` surfaces' issuers — a caller entitled to KV pages or federated
/// SPARQL reads is not automatically entitled to open Iceberg-REST catalog
/// tables.
const ICEBERG_ISSUER_ENVS: &[&str] = &[
    "MEDULLA_ICEBERG_JWT_ISSUER",
    "FASTMCP_SERVER_AUTH_JWT_ISSUER",
    "OIDC_ISSUER",
];
/// Env: explicit Iceberg-REST surface audience, else the platform's fleet audience.
const ICEBERG_AUDIENCE_ENVS: &[&str] = &[
    "MEDULLA_ICEBERG_JWT_AUDIENCE",
    "FASTMCP_SERVER_AUTH_JWT_AUDIENCE",
    "OIDC_AUDIENCE",
];
/// Env: explicit Iceberg-REST surface JWKS URL. No generic fallback, same
/// reasoning as [`JWKS_URL_ENV`].
const ICEBERG_JWKS_URL_ENV: &str = "MEDULLA_ICEBERG_JWKS_URL";

/// Env: explicit observability-ingest issuer (EH-410: the `alloy-telemetry`
/// collector identity), else the platform's inbound-JWT / OIDC issuer.
const OBS_ISSUER_ENVS: &[&str] = &["MEDULLA_OBS_JWT_ISSUER", "OIDC_ISSUER"];
/// Env: explicit observability-ingest audience, else the platform's `OIDC_AUDIENCE`.
const OBS_AUDIENCE_ENVS: &[&str] = &["MEDULLA_OBS_JWT_AUDIENCE", "OIDC_AUDIENCE"];
/// Env: explicit observability-ingest JWKS URL. No generic fallback, same
/// reasoning as [`JWKS_URL_ENV`].
const OBS_JWKS_URL_ENV: &str = "MEDULLA_OBS_JWKS_URL";

/// Env: explicit primary-`eg2.`-protocol issuer, else the platform's shared
/// `OIDC_ISSUER`. Independent of the KV-cache surface's issuer — a deployment
/// may point the two at different realms/audiences, though most will share one.
const PRIMARY_ISSUER_ENVS: &[&str] = &["MEDULLA_OIDC_JWT_ISSUER", "OIDC_ISSUER"];
/// Env: explicit primary-protocol audience, else the platform's `OIDC_AUDIENCE`.
const PRIMARY_AUDIENCE_ENVS: &[&str] = &["MEDULLA_OIDC_JWT_AUDIENCE", "OIDC_AUDIENCE"];
/// Env: explicit primary-protocol JWKS URL. No generic fallback, same reasoning
/// as [`JWKS_URL_ENV`].
const PRIMARY_JWKS_URL_ENV: &str = "MEDULLA_OIDC_JWKS_URL";

/// Env: the clients of the identity provider whose roles count, separated by commas or blanks, for
/// every surface. Without it only the client named like the audience counts (MEDULLA-IDENTITY-R001.2).
const ROLE_CLIENTS_ENV: &str = "MEDULLA_OIDC_ROLE_CLIENTS";

/// The clients whose roles count for a surface with `audience`, from the setting's text.
fn role_clients(setting: Option<&str>, audience: &str) -> Vec<String> {
    let named: Vec<String> = setting
        .unwrap_or_default()
        .split(|c: char| c == ',' || c.is_whitespace())
        .filter(|client| !client.is_empty())
        .map(str::to_string)
        .collect();
    if named.is_empty() {
        return vec![audience.to_string()];
    }
    named
}

/// The issuer settings, audience settings and key setting of every surface that verifies a
/// token. The first issuer and audience name of a surface is its own; the others are shared.
const SURFACE_SETTINGS: [(&[&str], &[&str], &str); 5] = [
    (
        PRIMARY_ISSUER_ENVS,
        PRIMARY_AUDIENCE_ENVS,
        PRIMARY_JWKS_URL_ENV,
    ),
    (ISSUER_ENVS, AUDIENCE_ENVS, JWKS_URL_ENV),
    (
        SPARQL_ISSUER_ENVS,
        SPARQL_AUDIENCE_ENVS,
        SPARQL_JWKS_URL_ENV,
    ),
    (
        ICEBERG_ISSUER_ENVS,
        ICEBERG_AUDIENCE_ENVS,
        ICEBERG_JWKS_URL_ENV,
    ),
    (OBS_ISSUER_ENVS, OBS_AUDIENCE_ENVS, OBS_JWKS_URL_ENV),
];

/// Refuse a surface whose own issuer or key setting is present while its issuer or audience is
/// empty (MEDULLA-IDENTITY-R001.1). A surface that only sees the shared settings is not
/// configured by them: it denies every token until its own key setting is present.
pub fn check_token_settings(lookup: impl Fn(&str) -> Option<String>) -> Result<(), String> {
    let present = |name: &str| lookup(name).is_some_and(|value| !value.trim().is_empty());
    for (issuers, audiences, keys) in SURFACE_SETTINGS {
        let Some(given) = [keys, issuers[0]].into_iter().find(|name| present(name)) else {
            continue;
        };
        for names in [issuers, audiences] {
            if !names.iter().any(|name| present(name)) {
                return Err(format!(
                    "{given} is set but {} is empty: a token can not be verified without it",
                    names.join(" or ")
                ));
            }
        }
    }
    Ok(())
}

/// Why a token was refused, in words that never carry a part of the token.
fn refusal_reason(kind: &ErrorKind) -> &'static str {
    match kind {
        ErrorKind::MissingRequiredClaim(claim) if claim == "aud" => "the token names no audience",
        ErrorKind::MissingRequiredClaim(claim) if claim == "iss" => "the token names no issuer",
        ErrorKind::MissingRequiredClaim(_) => "the token has no expiry",
        ErrorKind::InvalidAudience => "the token is for another audience",
        ErrorKind::InvalidIssuer => "the token is from another issuer",
        ErrorKind::ExpiredSignature => "the token has expired",
        ErrorKind::ImmatureSignature => "the token is not valid yet",
        ErrorKind::InvalidSignature => "the signature does not match",
        _ => "the token is malformed",
    }
}

/// An unknown key id asks the provider for its keys at most once in this time. The key id comes
/// from the caller before anything is verified.
const KEY_FETCH_INTERVAL: Duration = Duration::from_secs(10);
/// A refusal reason is logged at most once in this time and surface, so a caller can not fill the log.
const REFUSAL_LOG_INTERVAL: Duration = Duration::from_secs(60);

/// What a validator remembers to limit key fetches and log lines.
#[derive(Default)]
struct Limits {
    key_fetch: parking_lot::Mutex<Option<Instant>>,
    /// Per reason, when it was logged and how many refusals were left out since.
    refusals: parking_lot::Mutex<HashMap<&'static str, (Instant, u64)>>,
}

impl Limits {
    /// Whether the keys may be fetched at `now`; the caller that gets `true` fetches.
    fn may_fetch_keys(&self, now: Instant) -> bool {
        let mut last = self.key_fetch.lock();
        let due = last.is_none_or(|at| now.duration_since(at) >= KEY_FETCH_INTERVAL);
        if due {
            *last = Some(now);
        }
        due
    }

    /// The number of refusals left out before this one if it is to be logged, else `None`.
    fn refusal_to_log(&self, reason: &'static str, now: Instant) -> Option<u64> {
        let mut refusals = self.refusals.lock();
        if let Some((logged, left_out)) = refusals.get_mut(reason) {
            if now.duration_since(*logged) < REFUSAL_LOG_INTERVAL {
                *left_out += 1;
                return None;
            }
        }
        let before = refusals.insert(reason, (now, 0));
        Some(before.map_or(0, |(_, left_out)| left_out))
    }
}

fn env_first(names: &[&str]) -> Option<String> {
    names.iter().find_map(|n| {
        std::env::var(n)
            .ok()
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
    })
}

/// Minimal claims for the bare validity check — signature/iss/aud/exp are
/// enforced by [`Validation`]; [`JwtValidator::validate`] needs no claim value
/// beyond that, so this is deliberately empty. [`BindingClaims`] is the richer
/// projection [`JwtValidator::validate_claims`] uses.
#[derive(Debug, Deserialize)]
struct Claims {}

/// Claim shape read for primary-protocol identity binding. Signature/iss/aud/
/// exp are already enforced by [`Validation`] before this is ever populated
/// (see [`JwtValidator::decode_with`]) — this only projects the claim body.
///
/// Deliberately NOT `deny_unknown_fields`: a real access token carries many
/// other standard/vendor claims (`iat`, `jti`, `azp`, `email`, ...) this
/// module does not model.
///
/// Claim locations mirror agent-utilities' `actor_from_claims`
/// (the meristem harness) so both verification
/// boundaries in this ecosystem agree on where subject/tenant/roles/scopes
/// live in a Keycloak-issued access token.
#[derive(Debug, Deserialize)]
struct BindingClaims {
    /// Authenticated subject — the identity anchor. Bound against the
    /// envelope's `principal` (the raw, pre-delegation caller), never
    /// `agent_id` (the possibly-delegated effective actor; delegation is
    /// verified separately by `validate_context_claims`'s chain check).
    sub: String,
    #[serde(default)]
    tenant_id: Option<String>,
    #[serde(default)]
    tenant: Option<String>,
    #[serde(default)]
    org_id: Option<String>,
    #[serde(default)]
    tid: Option<String>,
    #[serde(default)]
    org: Option<String>,
    #[serde(default)]
    roles: Vec<String>,
    #[serde(default)]
    realm_access: Option<RealmAccess>,
    #[serde(default)]
    resource_access: Option<HashMap<String, ResourceAccessEntry>>,
    /// Standard OAuth2 space-delimited scope claim.
    #[serde(default)]
    scope: Option<String>,
    /// Some issuers use `scp` (a list or a space-delimited string) instead of
    /// `scope`; only the space-delimited-string shape is projected here,
    /// matching this deployment's issuer convention.
    #[serde(default)]
    scp: Option<String>,
    /// The class of principal the IdP mints this token for — `"user"` or
    /// `"service"` (MEDULLA-IDENTITY-R001). An absent or unrecognized value
    /// projects to `None`, which the trust list's per-issuer `allowed_kind`
    /// check treats as a refusal, not a default.
    #[serde(default)]
    principal_kind: Option<String>,
}

/// Keycloak realm-level role grants (`realm_access.roles`).
#[derive(Debug, Deserialize, Default)]
struct RealmAccess {
    #[serde(default)]
    roles: Vec<String>,
}

/// Keycloak client-level role grants (one entry of `resource_access`).
#[derive(Debug, Deserialize, Default)]
struct ResourceAccessEntry {
    #[serde(default)]
    roles: Vec<String>,
}

/// The class of principal a trusted issuer may mint. MEDULLA-IDENTITY-R001:
/// principal kind is restricted per issuer — an external identity-provider
/// issuer and the arbora issuer both hold the service-only kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PrincipalKind {
    /// A human or agent principal.
    User,
    /// A service principal (machine identity).
    Service,
}

impl PrincipalKind {
    /// Parse the token's `principal_kind` claim. An absent or unrecognized
    /// spelling parses to `None`; the trust list then fails closed.
    pub fn parse(claim: &str) -> Option<Self> {
        match claim.trim() {
            "user" => Some(Self::User),
            "service" => Some(Self::Service),
            _ => None,
        }
    }
}

/// Verified bearer-token claims projected for `eg2.` identity binding. Every
/// field here has already passed RSA/JWKS signature, issuer, audience, and
/// expiry verification — this is trusted data, not caller input.
#[derive(Debug, Clone, Default)]
pub struct VerifiedTokenClaims {
    pub subject: String,
    pub tenant: Option<String>,
    pub roles: HashSet<String>,
    pub scopes: HashSet<String>,
    /// The token's declared principal kind, if the issuer mints one
    /// (MEDULLA-IDENTITY-R001). The trust list compares it against the
    /// matched entry's `allowed_kind`.
    pub kind: Option<PrincipalKind>,
}

/// A Keycloak-realm JWT validator with a lazily-refreshed JWKS key cache.
pub struct JwtValidator {
    issuer: String,
    audience: String,
    /// The clients whose roles count (MEDULLA-IDENTITY-R001.2).
    role_clients: Vec<String>,
    jwks_url: String,
    keys: RwLock<HashMap<String, DecodingKey>>, // kid -> RSA decoding key
    /// MEDULLA-IDENTITY-R001: signing keys rotated OUT of the realm's JWKS
    /// are kept here (kid -> key) so they can keep authorizing until the
    /// entry's declared `overlap_until`; after that they fail closed.
    retired: RwLock<HashMap<String, DecodingKey>>,
    /// Unix seconds after which a rotated-out signing key stops authorizing
    /// (MEDULLA-IDENTITY-R001). `None` retires a rotated key immediately.
    overlap_until: Option<u64>,
    limits: Limits,
}

impl std::fmt::Debug for JwtValidator {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("JwtValidator")
            .field(
                "cached_kids",
                &self.keys.read().map(|m| m.len()).unwrap_or(0),
            )
            .field(
                "retired_kids",
                &self.retired.read().map(|m| m.len()).unwrap_or(0),
            )
            .finish()
    }
}

/// One entry of the ordered multi-issuer OIDC trust list
/// (MEDULLA-IDENTITY-R001).
#[derive(Debug, Clone)]
pub struct IssuerTrust {
    /// The exact `iss` value this entry trusts.
    pub issuer: String,
    /// The source of this issuer's JWKS document (its URL).
    pub jwks_source: String,
    /// The `aud` value this issuer mints for this deployment.
    pub audience: String,
    /// The one principal kind this issuer may mint — the per-issuer kind
    /// limit. The arbora issuer and every external identity-provider issuer
    /// hold the service-only kind.
    pub allowed_kind: PrincipalKind,
    /// Unix seconds after which a rotated-out signing key of this issuer
    /// stops being accepted. `None` retires a rotated key immediately.
    pub overlap_until: Option<u64>,
}

/// The ordered multi-issuer OIDC trust list (MEDULLA-IDENTITY-R001).
///
/// `entries` and `validators` are positional: entry `i` is verified by
/// validator `i`. This list is the one trust authority for the primary
/// protocol — there is no second trust list anywhere else in the engine.
pub struct IssuerTrustList {
    entries: Vec<IssuerTrust>,
    validators: Vec<JwtValidator>,
}

impl std::fmt::Debug for IssuerTrustList {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IssuerTrustList")
            .field(
                "issuers",
                &self
                    .entries
                    .iter()
                    .map(|e| e.issuer.as_str())
                    .collect::<Vec<_>>(),
            )
            .finish()
    }
}

impl IssuerTrustList {
    /// Validate and order the trust list.
    ///
    /// Ambiguity is refused here, at construction, so it can never reach a
    /// request: an issuer declared in more than one entry is an ambiguous
    /// match and the list refuses to build rather than guess which entry
    /// answers. Entry/validator agreement (issuer, audience, overlap
    /// window) is checked pair by pair, and every field is non-empty.
    pub fn new(entries: Vec<IssuerTrust>, validators: Vec<JwtValidator>) -> Result<Self, String> {
        if entries.len() != validators.len() {
            return Err("issuer trust list: entry and validator counts disagree".to_string());
        }
        let mut seen: HashSet<String> = HashSet::new();
        for (entry, validator) in entries.iter().zip(validators.iter()) {
            for (field, value) in [
                ("issuer", entry.issuer.as_str()),
                ("jwks_source", entry.jwks_source.as_str()),
                ("audience", entry.audience.as_str()),
            ] {
                if value.trim().is_empty() {
                    return Err(format!("issuer trust list: {field} must not be empty"));
                }
            }
            if validator.issuer() != entry.issuer || validator.audience() != entry.audience {
                return Err(format!(
                    "issuer trust list: validator does not match issuer '{}'",
                    entry.issuer
                ));
            }
            if validator.overlap_until() != entry.overlap_until {
                return Err(format!(
                    "issuer trust list: overlap window disagrees with entry '{}'",
                    entry.issuer
                ));
            }
            if !seen.insert(entry.issuer.clone()) {
                return Err(format!(
                    "issuer trust list: ambiguous issuer '{}' is declared more than once",
                    entry.issuer
                ));
            }
        }
        Ok(Self {
            entries,
            validators,
        })
    }

    /// The trust entries, in order.
    pub fn entries(&self) -> &[IssuerTrust] {
        &self.entries
    }

    /// Try the entries IN ORDER and verify the bearer token against the first
    /// one that answers. Because a duplicate issuer is refused at
    /// construction, at most one entry can match the token's `iss`, so the
    /// match is unambiguous; every other entry refuses the token by its own
    /// issuer/audience/expiry check.
    ///
    /// The matched entry's `allowed_kind` is enforced HERE, against the
    /// token's declared `principal_kind` claim, before the verified claims
    /// can be used to build the request envelope — an absent, unrecognized,
    /// or mismatched kind is a refusal (fail closed), and a token signed by
    /// an issuer that is not in the list never reaches the binding step.
    /// `now` is the unix-seconds clock the rotated-key overlap window is
    /// checked against.
    pub fn validate_claims(&self, token: &str, now: u64) -> Option<(usize, VerifiedTokenClaims)> {
        for (idx, (entry, validator)) in self.entries.iter().zip(self.validators.iter()).enumerate()
        {
            let Some(claims) = validator.validate_claims_at(token, now) else {
                continue;
            };
            if claims.kind != Some(entry.allowed_kind) {
                return None;
            }
            return Some((idx, claims));
        }
        None
    }
}

fn configured_identity(
    issuer: Option<String>,
    audience: Option<String>,
    jwks_url: Option<String>,
) -> Result<Option<(String, String, String)>, String> {
    let Some(issuer) = issuer else {
        return Ok(None);
    };
    let audience = audience
        .ok_or_else(|| "OIDC JWT issuer requires an explicit configured audience".to_string())?;
    let jwks_url = jwks_url
        .ok_or_else(|| "OIDC JWT issuer requires an explicit configured JWKS URL".to_string())?;
    Ok(Some((issuer, audience, jwks_url)))
}

impl JwtValidator {
    /// Build the KV-cache HTTP surface's validator from the environment. No
    /// issuer means JWT mode is not selected. Once an issuer is present,
    /// audience and JWKS URL are mandatory and any incomplete configuration is
    /// an error rather than a deployment-specific fallback.
    pub fn from_env() -> Result<Option<Self>, String> {
        Self::from_envs("kvcache-server", ISSUER_ENVS, AUDIENCE_ENVS, JWKS_URL_ENV)
    }

    /// Build the `/sparql` SELECT/CONSTRUCT/ASK read leg's validator from the
    /// environment (A18, `medulla_server::sparql_http`). Independently configured
    /// from [`from_env`](Self::from_env)'s KV-cache surface and
    /// [`from_env_primary`](Self::from_env_primary)'s primary `eg2.` envelope
    /// — all three may point at different realms/audiences, though most
    /// deployments will share one. No issuer configured ⇒ `Ok(None)`: the
    /// read leg falls back to (or stays on) the static-secret /
    /// unconfigured-and-denied posture.
    pub fn from_env_sparql() -> Result<Option<Self>, String> {
        Self::from_envs(
            "sparql-http-client",
            SPARQL_ISSUER_ENVS,
            SPARQL_AUDIENCE_ENVS,
            SPARQL_JWKS_URL_ENV,
        )
    }

    /// Build the Iceberg-REST catalog surface's OAuth2 bearer validator from
    /// the environment (BUG-222, `medulla_server::lake::rest`). Independently
    /// configured from [`from_env`](Self::from_env)'s KV-cache surface and
    /// [`from_env_sparql`](Self::from_env_sparql)'s `/sparql` read leg — the
    /// Iceberg REST spec's own native mechanism is an OAuth2 bearer token
    /// (`/v1/oauth/tokens`), verified with the SAME shared JWKS/RSA core. No
    /// issuer configured ⇒ `Ok(None)`: the surface stays fail-closed (every
    /// request denied) rather than falling back to an unauthenticated
    /// posture — unlike the KV-cache/`/sparql` surfaces there is no
    /// static-secret fallback for Iceberg-REST.
    pub fn from_env_iceberg() -> Result<Option<Self>, String> {
        Self::from_envs(
            "iceberg-rest-client",
            ICEBERG_ISSUER_ENVS,
            ICEBERG_AUDIENCE_ENVS,
            ICEBERG_JWKS_URL_ENV,
        )
    }

    /// Build the observability listener's telemetry-writer validator (EH-410).
    /// No issuer configured ⇒ `Ok(None)`: ingest stays fail-closed under a
    /// secured deployment, exactly as before a collector identity existed.
    pub fn from_env_obs() -> Result<Option<Self>, String> {
        Self::from_envs(
            "obs-telemetry-writer",
            OBS_ISSUER_ENVS,
            OBS_AUDIENCE_ENVS,
            OBS_JWKS_URL_ENV,
        )
    }

    /// Build the primary `eg2.` protocol's OIDC identity-binding validator
    /// from the environment. Independently configured from
    /// [`from_env`](Self::from_env)'s KV-cache surface (the two may point at
    /// different realms/audiences) but falls back to the same platform-wide
    /// `OIDC_ISSUER`/`OIDC_AUDIENCE` when a dedicated value is not set. No
    /// issuer configured ⇒ `Ok(None)`: `eg2.` keeps today's HMAC-only
    /// behavior (unauthenticated local/dev deployments are unaffected).
    pub fn from_env_primary() -> Result<Option<Self>, String> {
        Self::from_envs(
            "eg2-oidc",
            PRIMARY_ISSUER_ENVS,
            PRIMARY_AUDIENCE_ENVS,
            PRIMARY_JWKS_URL_ENV,
        )
    }

    fn from_envs(
        label: &str,
        issuer_envs: &[&str],
        audience_envs: &[&str],
        jwks_url_env: &str,
    ) -> Result<Option<Self>, String> {
        let Some((issuer, audience, jwks_url)) = configured_identity(
            env_first(issuer_envs),
            env_first(audience_envs),
            env_first(&[jwks_url_env]),
        )?
        else {
            return Ok(None);
        };
        let v = JwtValidator {
            issuer,
            role_clients: role_clients(env_first(&[ROLE_CLIENTS_ENV]).as_deref(), &audience),
            audience,
            jwks_url,
            keys: RwLock::new(HashMap::new()),
            retired: RwLock::new(HashMap::new()),
            overlap_until: None,
            limits: Limits::default(),
        };
        // Prime the key cache once; a failure here is non-fatal (validate()
        // re-fetches on demand) but we log it so a misconfigured JWKS URL is
        // visible at boot.
        if v.refresh().is_err() {
            tracing::warn!("{label}: JWKS prime failed; will retry on first token");
        } else {
            tracing::info!("{label}: JWT auth armed");
        }
        Ok(Some(v))
    }

    /// Construct directly from an already-resolved issuer/audience/key set —
    /// the network-free path tests use to exercise the exact same signature/
    /// issuer/audience/expiry checks a live JWKS fetch would produce, without
    /// a real HTTP server. `jwks_url` is left empty, so a `kid` miss fails
    /// closed (no network fetch is attempted) rather than refreshing.
    /// Rotated-out keys retire immediately (no overlap window).
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_parts(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        keys: HashMap<String, DecodingKey>,
    ) -> Self {
        Self::from_parts_with_overlap(issuer, audience, keys, None)
    }

    /// As [`from_parts`](Self::from_parts) but with the declared
    /// MEDULLA-IDENTITY-R001 overlap window: a signing key rotated OUT of
    /// the JWKS keeps authorizing until `overlap_until` (unix seconds) and
    /// fails closed afterwards.
    #[cfg(any(test, feature = "test-support"))]
    pub fn from_parts_with_overlap(
        issuer: impl Into<String>,
        audience: impl Into<String>,
        keys: HashMap<String, DecodingKey>,
        overlap_until: Option<u64>,
    ) -> Self {
        let audience = audience.into();
        JwtValidator {
            issuer: issuer.into(),
            role_clients: role_clients(None, &audience),
            audience,
            jwks_url: String::new(),
            keys: RwLock::new(keys),
            retired: RwLock::new(HashMap::new()),
            overlap_until,
            limits: Limits::default(),
        }
    }

    /// Fetch the realm JWKS and rebuild the `kid -> DecodingKey` cache.
    fn refresh(&self) -> Result<(), String> {
        let body = crate::oidc::outbound_http_config()
            .build()
            .new_agent()
            .get(&self.jwks_url)
            .call()
            .map_err(|e| format!("jwks fetch: {e}"))?
            .into_body()
            .read_to_string()
            .map_err(|e| format!("jwks read: {e}"))?;
        let set: JwkSet = serde_json::from_str(&body).map_err(|e| format!("jwks parse: {e}"))?;
        let mut map = HashMap::new();
        for jwk in &set.keys {
            if let Some(kid) = jwk.common.key_id.clone() {
                if let Ok(key) = DecodingKey::from_jwk(jwk) {
                    map.insert(kid, key);
                }
            }
        }
        self.merge_keys(map)
    }

    /// Apply a freshly fetched (or test-supplied) JWKS key set to the cache,
    /// keeping the bookkeeping MEDULLA-IDENTITY-R001 requires: a kid that was
    /// cached but is GONE from the realm's JWKS is a rotated-out key — it
    /// moves to the `retired` set, where it keeps authorizing only while the
    /// entry's overlap window is open. A kid reappearing in the JWKS drops
    /// back out of `retired`.
    fn merge_keys(&self, fresh: HashMap<String, DecodingKey>) -> Result<(), String> {
        if fresh.is_empty() {
            return Err("jwks contained no usable RSA keys".to_string());
        }
        let mut current = self.keys.write().map_err(|_| "keys lock poisoned")?;
        let mut retired = self.retired.write().map_err(|_| "retired lock poisoned")?;
        // Kids cached before this snapshot that are gone from it are the
        // rotated-out keys; collect the list first so the immutable scan
        // borrow does not live across the mutable `remove` below.
        let rotated_out: Vec<String> = current
            .keys()
            .filter(|&kid| !fresh.contains_key(kid))
            .cloned()
            .collect();
        for kid in rotated_out {
            if let Some(key) = current.remove(&kid) {
                retired.insert(kid, key);
            }
        }
        retired.retain(|kid, _| !fresh.contains_key(kid));
        *current = fresh;
        Ok(())
    }

    /// Test-only: apply a JWKS snapshot without a network fetch, running the
    /// exact rotated-key bookkeeping [`refresh`](Self::refresh) runs on a
    /// live fetch (MEDULLA-IDENTITY-R001).
    #[cfg(any(test, feature = "test-support"))]
    pub fn adopt_jwks(&self, keys: HashMap<String, DecodingKey>) -> Result<(), String> {
        self.merge_keys(keys)
    }

    /// The issuer this validator answers for (trust-list consistency check).
    pub fn issuer(&self) -> &str {
        &self.issuer
    }

    /// The audience this validator answers for (trust-list consistency
    /// check).
    pub fn audience(&self) -> &str {
        &self.audience
    }

    /// The overlap window a rotated-out key is accepted until (trust-list
    /// consistency check).
    pub fn overlap_until(&self) -> Option<u64> {
        self.overlap_until
    }

    fn now_secs() -> u64 {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }

    /// Network-free verification core: RSA signature (against the cached JWKS
    /// key) + issuer + audience + expiry. Every public entry point funnels
    /// through this so a live HTTP-fetched JWKS and a test fixture key are
    /// checked identically. Fail-closed: any error ⇒ `None`.
    ///
    /// `now` (unix seconds) is the clock a rotated-out key's overlap window
    /// is checked against (MEDULLA-IDENTITY-R001).
    fn decode_with_at<T: serde::de::DeserializeOwned>(&self, token: &str, now: u64) -> Option<T> {
        let Ok(header) = decode_header(token) else {
            return self.refused("the token is malformed");
        };
        // Only RSA-signed tokens (Keycloak's RS256 family); never `none`/HMAC —
        // an attacker must not be able to downgrade the algorithm.
        if !matches!(
            header.alg,
            Algorithm::RS256 | Algorithm::RS384 | Algorithm::RS512
        ) {
            return self.refused("the signing algorithm is not accepted");
        }
        let Some(kid) = header.kid else {
            return self.refused("the token names no signing key");
        };

        let mut validation = Validation::new(header.alg);
        validation.set_issuer(&[&self.issuer]);
        validation.set_audience(&[&self.audience]);
        // The library compares `iss` and `aud` only when the token carries them.
        validation.set_required_spec_claims(&["exp", "iss", "aud"]);
        validation.validate_nbf = true;
        let checked = |key: &DecodingKey| match decode::<T>(token, key, &validation) {
            Ok(data) => Some(data.claims),
            Err(error) => self.refused(refusal_reason(error.kind())),
        };

        // Fast path: kid already cached.
        {
            let guard = self.keys.read().ok()?;
            if let Some(key) = guard.get(&kid) {
                return checked(key);
            }
        }
        // A rotated-out key (cached before, removed from the realm's JWKS):
        // it authorizes only inside its declared overlap window. No window
        // declared ⇒ it retires immediately.
        if let Some(key) = self.retired.read().ok()?.get(&kid) {
            let inside_window = self.overlap_until.map(|until| now < until).unwrap_or(false);
            if !inside_window {
                return self.refused("the signing key is retired");
            }
            return checked(key);
        }
        // kid miss ⇒ a possible signing-key rotation: re-fetch once, then retry.
        if self.limits.may_fetch_keys(Instant::now()) && self.refresh().is_err() {
            return self.refused("the provider's signing keys can not be read");
        }
        let guard = self.keys.read().ok()?;
        match guard.get(&kid) {
            Some(key) => checked(key),
            None => self.refused("the signing key is unknown"),
        }
    }

    /// Refuse a token for `reason`, a fixed text that carries nothing of the token.
    fn refused<T>(&self, reason: &'static str) -> Option<T> {
        if let Some(left_out) = self.limits.refusal_to_log(reason, Instant::now()) {
            tracing::warn!(
                reason,
                left_out,
                expected_issuer = %self.issuer,
                expected_audience = %self.audience,
                "identity token refused"
            );
        }
        None
    }

    /// Count a client of a token whose roles do not count, and say so at most once a minute. The
    /// line names the setting and not the client, which is text of the token.
    fn note_ignored_client(&self) {
        const REASON: &str = "the roles of another client";
        if let Some(left_out) = self.limits.refusal_to_log(REASON, Instant::now()) {
            tracing::warn!(
                left_out,
                setting = ROLE_CLIENTS_ENV,
                expected_audience = %self.audience,
                "a token holds roles of a client that is not named; they are ignored"
            );
        }
    }

    /// [`decode_with_at`](Self::decode_with_at) on the deployment's own clock.
    fn decode_with<T: serde::de::DeserializeOwned>(&self, token: &str) -> Option<T> {
        self.decode_with_at(token, Self::now_secs())
    }

    /// Validate a bearer token: RSA signature (against a cached JWKS key) +
    /// issuer + audience + expiry. Fail-closed: any error ⇒ `false`.
    pub fn validate(&self, token: &str) -> bool {
        self.decode_with::<Claims>(token).is_some()
    }

    /// Validate a bearer token and project its claims for `eg2.` primary-
    /// protocol identity binding. Same fail-closed checks as
    /// [`validate`](Self::validate) — this additionally reads the claim body
    /// so the caller can bind it against the envelope's asserted identity.
    /// `None` on any validation failure.
    pub fn validate_claims(&self, token: &str) -> Option<VerifiedTokenClaims> {
        self.validate_claims_at(token, Self::now_secs())
    }

    /// [`validate_claims`](Self::validate_claims) with the rotated-key
    /// overlap window checked against `now` (unix seconds) instead of the
    /// deployment's own clock — the network-free path the trust-list tests
    /// use (MEDULLA-IDENTITY-R001).
    pub fn validate_claims_at(&self, token: &str, now: u64) -> Option<VerifiedTokenClaims> {
        let claims = self.decode_with_at::<BindingClaims>(token, now)?;
        let mut roles: HashSet<String> = claims.roles.into_iter().collect();
        if let Some(realm) = claims.realm_access {
            roles.extend(realm.roles);
        }
        for (client, entry) in claims.resource_access.into_iter().flatten() {
            if self.role_clients.contains(&client) {
                roles.extend(entry.roles);
            } else if !entry.roles.is_empty() {
                self.note_ignored_client();
            }
        }
        let mut scopes = HashSet::new();
        if let Some(scope) = claims.scope.as_deref() {
            scopes.extend(scope.split_whitespace().map(str::to_string));
        }
        if let Some(scp) = claims.scp.as_deref() {
            scopes.extend(scp.split_whitespace().map(str::to_string));
        }
        let tenant = claims
            .tenant_id
            .or(claims.tenant)
            .or(claims.org_id)
            .or(claims.tid)
            .or(claims.org);
        Some(VerifiedTokenClaims {
            subject: claims.sub,
            tenant,
            roles,
            scopes,
            kind: claims
                .principal_kind
                .as_deref()
                .and_then(PrincipalKind::parse),
        })
    }
}

#[cfg(any(test, feature = "test-support"))]
pub mod tests {
    use super::*;
    use jsonwebtoken::{encode, EncodingKey, Header};
    use std::time::{SystemTime, UNIX_EPOCH};

    // spec: MEDULLA-IDENTITY-R001.2
    #[test]
    fn only_the_roles_of_a_named_client_count() {
        assert_eq!(role_clients(None, "medulla"), ["medulla"]);
        assert_eq!(role_clients(Some(" , "), "medulla"), ["medulla"]);
        assert_eq!(
            role_clients(Some("door, other"), "medulla"),
            ["door", "other"]
        );

        let claims = serde_json::json!({
            "iss": ISSUER, "aud": AUDIENCE, "exp": now() + 300, "sub": "svc",
            "realm_access": {"roles": ["realm-role"]},
            "resource_access": {
                "medulla": {"roles": ["kg:read"]},
                "door": {"roles": ["kg:write"]},
                "foreign": {"roles": ["kg:admin", "*"]},
            },
        });
        let token = sign(KID, &claims);
        let roles_with = |clients: Option<&str>| {
            let mut validator = validator();
            validator.role_clients = role_clients(clients, AUDIENCE);
            let mut roles: Vec<String> = validator
                .validate_claims(&token)
                .expect("the token is valid")
                .roles
                .into_iter()
                .collect();
            roles.sort();
            roles
        };
        assert_eq!(roles_with(None), ["kg:read", "realm-role"]);
        assert_eq!(roles_with(Some("door")), ["kg:write", "realm-role"]);
    }

    #[test]
    fn jwt_configuration_is_absent_without_an_issuer() {
        assert_eq!(configured_identity(None, None, None).unwrap(), None);
    }

    #[test]
    fn jwt_configuration_requires_explicit_audience_and_jwks() {
        let issuer = Some("https://identity.example.test".to_string());
        assert!(configured_identity(issuer.clone(), None, None).is_err());
        assert!(configured_identity(issuer, Some("runtime-audience".to_string()), None).is_err());
    }

    #[test]
    fn jwt_configuration_accepts_a_complete_provider_neutral_contract() {
        let configured = configured_identity(
            Some("https://identity.example.test".to_string()),
            Some("runtime-audience".to_string()),
            Some("https://identity.example.test/keys".to_string()),
        )
        .unwrap();
        assert!(configured.is_some());
    }

    // ── real RSA sign/verify round trips ────────────────────────────────
    //
    // RSA-2048 keypair generated solely for this test suite (`openssl genrsa`)
    // and used nowhere else — not a production key, not committed key
    // material for any real deployment. Private key: PKCS#1 `RSAPrivateKey`
    // DER (RFC 8017), matching what `aws_lc_rs::signature::RsaKeyPair::from_der`
    // (the backend `EncodingKey::from_rsa_der` feeds) expects.

    const TEST_RSA_PRIVATE_KEY_PKCS1_DER_HEX: &str = "308204a30201000282010100be4725fd791744d873c4c82cc04ba74db85707a72581e4773e3f9041531b15ea57dcccda092adecbfa818521f10de4f849de2f6b359a20ad4eeec7da6aa550baf49a8f471089348b5c677a4c3d9b7f027395d3a08fa87345e4f842d3f5e6d9846f139883cb9ed94e1a868f85a741a5cb1262beaa4b395c6f9bc82fc46e65267cd50d7d752d2194b69a03ca41f3c135a9862f48d7697f74e8da8dca840cdf4f2cda9addc48ea6445574ffbc79f23144a520ba9aaa3ea8b549c25a89188a869a8ee7f05a096a66bfa4f49d4b5900f49579e88da8c25da9baea53f93cb69e744e5d80b55a41e0de41449bb437b53b57f6ef179eae0b3815a20b1df65fbdf28fc3b7020301000102820100019495093241f2381b5b62ba3f17f71a1b2785e5bfd700af1e323da027f0e2a6b6a21bdacd16b1110aa746becdc21573c67bf4f2dead700b60761fecd2d3f0040d820c7744f8e419d58e4fcd65a443fd7638f95aad0c1e20fcd23463e44d4d8ddf0a4fa0509c4f7bbeebfd31d95374981232b06e0e5539f7a75895fa50b1c061bcb1816d44e1c9155192cc37707747c6abf0af131a3b7d94a774fdc8a491d949ca0049b5845aca493b71352800d31d6f8d4e6beb352571f1586e9c9184a7a691cc556e53953ac5fc7995fed28d0fd92918b2dac30a4892595f70083f18d42a8768bb76077625bc917b347a8c3ec245db23f0eaaebeff571a7141891df5aa380102818100f6cae082d13337d73a723d4672f5a8b7113dfc820251e05380a672055c27dbab82c044f73fdb5d1a3fce5894fda55e57372fcf5f2704ee0ae927fd73c0e80eead6832d5a5938c3c63e69cab78d53e15b535d8a724e93eadf2d9ad45ce6bd2ae3653d087583fd0c7c8e9dac3c33c1f5bc651a2f69f898c379cc3722a85a163c0102818100c5607fbcc1a5a3ae9fa1a3c2469c17dd6d402515ecc724957d7fec575517254acf1dfc70c915390d8f489fae188c17372548603d442b06ad8195c74f8ee8bf51cfa22a2b4740d9e43e35d1942e4e4be545baf43127910c1c7e983f0f5ff5852f85311a56dc8d27fb1b5f669b0f7e83971f99ada964c1f4c6233299a84666dfb702818100d4186938a417d37eca4111be30e044fe07f870c13ec324fa3e8f4d60a3e1b15d46027d82cc4377512ed2e4b82f00e702277094549f51124f18300117710b3e7ebe9a7fe8acd3271581e02392fa07c39e5c1800fad9e32fb05c1e3b32182f2ce3bec6e4353298d0195febcbf0f53e553572e23d2b62b5cf1126db9f9275d1b40102818001a2a60c4b527303bc60db797d9a477c572e63e045a0f4c5a44f8e06bf36bce15ccbf3ce7f6c0497ff2aebdfc6664abef339214b00a8969a936b49467879a734275341a43027f26638b9bb6dcde06a32911c566f9dd34ed5619b23529e49eb7b944feed6ef66e000ed9e21bc81295c2fc15c459b14b1a2b48d901ac3d129830b0281807b5d9e95bf0e2892ff7ee7251fa14bec34d00c031d216c0f06dfa698407ec750e3d357e800907812a61d90281ce93320ad4a50d33364429710f249b87bc925ba89c5f675ed99229d09399943934811b25f4bac5a6cba9303dcd82ccbd31216092e1b9fe5ab1921188bd3e96256c692602be876e09c919c04735638b19646a658";
    const TEST_RSA_MODULUS_HEX: &str = "BE4725FD791744D873C4C82CC04BA74DB85707A72581E4773E3F9041531B15EA57DCCCDA092ADECBFA818521F10DE4F849DE2F6B359A20AD4EEEC7DA6AA550BAF49A8F471089348B5C677A4C3D9B7F027395D3A08FA87345E4F842D3F5E6D9846F139883CB9ED94E1A868F85A741A5CB1262BEAA4B395C6F9BC82FC46E65267CD50D7D752D2194B69A03CA41F3C135A9862F48D7697F74E8DA8DCA840CDF4F2CDA9ADDC48EA6445574FFBC79F23144A520BA9AAA3EA8B549C25A89188A869A8EE7F05A096A66BFA4F49D4B5900F49579E88DA8C25DA9BAEA53F93CB69E744E5D80B55A41E0DE41449BB437B53B57F6EF179EAE0B3815A20B1DF65FBDF28FC3B7";
    const TEST_RSA_EXPONENT_HEX: &str = "010001";

    pub const ISSUER: &str = "https://identity.example.test/realms/eg";
    pub const AUDIENCE: &str = "medulla";
    pub const KID: &str = "test-kid-1";

    pub fn now() -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_secs()
    }

    pub fn sign(kid: &str, claims: &serde_json::Value) -> String {
        let mut header = Header::new(Algorithm::RS256);
        header.kid = Some(kid.to_string());
        let der = hex::decode(TEST_RSA_PRIVATE_KEY_PKCS1_DER_HEX).expect("test key hex");
        let key = EncodingKey::from_rsa_der(&der);
        encode(&header, claims, &key).expect("sign test token")
    }

    pub fn validator() -> JwtValidator {
        validator_for(ISSUER, AUDIENCE, KID)
    }

    pub fn validator_for(issuer: &str, audience: &str, kid: &str) -> JwtValidator {
        let mut keys = HashMap::new();
        let n = hex::decode(TEST_RSA_MODULUS_HEX).expect("modulus hex");
        let e = hex::decode(TEST_RSA_EXPONENT_HEX).expect("exponent hex");
        keys.insert(
            kid.to_string(),
            DecodingKey::from_rsa_raw_components(&n, &e),
        );
        JwtValidator::from_parts(issuer, audience, keys)
    }

    #[cfg(test)]
    fn base_claims() -> serde_json::Value {
        serde_json::json!({
            "sub": "agent:planner",
            "iss": ISSUER,
            "aud": AUDIENCE,
            "exp": now() + 300,
            "tenant_id": "tenant-a",
            "roles": ["kg:read"],
            "scope": "kg:read kg:write",
        })
    }

    #[test]
    fn valid_token_verifies_and_projects_claims() {
        let token = sign(KID, &base_claims());
        assert!(validator().validate(&token));
        let claims = validator().validate_claims(&token).expect("claims");
        assert_eq!(claims.subject, "agent:planner");
        assert_eq!(claims.tenant.as_deref(), Some("tenant-a"));
        assert!(claims.roles.contains("kg:read"));
        assert!(claims.scopes.contains("kg:read"));
        assert!(claims.scopes.contains("kg:write"));
    }

    #[test]
    fn tampered_signature_fails_closed() {
        let mut token = sign(KID, &base_claims());
        token.push('x'); // corrupt the signature segment
        assert!(!validator().validate(&token));
        assert!(validator().validate_claims(&token).is_none());
    }

    #[test]
    fn expired_token_fails_closed() {
        let mut claims = base_claims();
        // Comfortably past jsonwebtoken's default 60s leeway (clock-skew
        // tolerance), so this is unambiguously expired rather than sitting on
        // the leeway boundary.
        claims["exp"] = serde_json::json!(now() - 3600);
        let token = sign(KID, &claims);
        assert!(!validator().validate(&token));
        assert!(validator().validate_claims(&token).is_none());
    }

    #[test]
    fn wrong_audience_fails_closed() {
        let mut claims = base_claims();
        claims["aud"] = serde_json::json!("some-other-service");
        let token = sign(KID, &claims);
        assert!(!validator().validate(&token));
        assert!(validator().validate_claims(&token).is_none());
    }

    #[test]
    fn wrong_issuer_fails_closed() {
        let mut claims = base_claims();
        claims["iss"] = serde_json::json!("https://not-trusted.example.test/realms/eg");
        let token = sign(KID, &claims);
        assert!(!validator().validate(&token));
    }

    /// `base_claims` with `claim` set to `value`, or without it for `None`.
    #[cfg(test)]
    fn claims_with(claim: &str, value: Option<serde_json::Value>) -> serde_json::Value {
        let mut claims = base_claims();
        let fields = claims.as_object_mut().unwrap();
        match value {
            Some(value) => fields.insert(claim.to_string(), value),
            None => fields.remove(claim),
        };
        claims
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn a_token_without_an_audience_or_an_issuer_is_refused() {
        use serde_json::json;
        let refused = [
            ("aud", None),
            ("aud", Some(json!(null))),
            ("aud", Some(json!(""))),
            ("aud", Some(json!([]))),
            ("aud", Some(json!([""]))),
            ("aud", Some(json!(["some-other-service"]))),
            ("iss", None),
            ("iss", Some(json!(null))),
            ("iss", Some(json!(""))),
        ];
        for (claim, value) in refused {
            let token = sign(KID, &claims_with(claim, value.clone()));
            assert!(!validator().validate(&token), "{claim}: {value:?}");
            assert!(
                validator().validate_claims(&token).is_none(),
                "{claim}: {value:?}"
            );
        }
        let several = claims_with("aud", Some(json!(["some-other-service", AUDIENCE])));
        assert!(validator().validate(&sign(KID, &several)));
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn a_token_that_is_not_valid_yet_is_refused() {
        for (not_before, accepted) in [(now() + 3600, false), (now() + 5, true), (now() - 5, true)]
        {
            let claims = claims_with("nbf", Some(serde_json::json!(not_before)));
            assert_eq!(validator().validate(&sign(KID, &claims)), accepted);
        }
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn a_surface_with_keys_or_an_issuer_needs_a_named_issuer_and_audience() {
        let check = |set: &[(&str, &str)]| {
            check_token_settings(|name| {
                let found = set.iter().find(|(key, _)| *key == name);
                found.map(|(_, value)| value.to_string())
            })
        };
        for (issuers, audiences, keys) in SURFACE_SETTINGS {
            let (issuer, audience) = (issuers[0], audiences[0]);
            for given in [&[(keys, "k")][..], &[(keys, "k"), (issuer, " ")]] {
                let error = check(given).expect_err("no issuer");
                assert!(error.contains(keys) && error.contains(issuer), "{error}");
            }
            for given in [
                &[(issuer, "i")][..],
                &[(keys, "k"), (issuer, "i"), (audience, "")],
            ] {
                let error = check(given).expect_err("no audience");
                assert!(error.contains(audience), "{error}");
            }
            check(&[(keys, "k"), (issuer, "i"), (audience, "a")]).expect("complete");
            check(&[(keys, "k"), ("OIDC_ISSUER", "i"), ("OIDC_AUDIENCE", "a")]).expect("shared");
        }
        check(&[]).expect("no surface verifies tokens");
        check(&[("OIDC_ISSUER", "i")]).expect("the shared issuer alone configures no surface");
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn a_refusal_is_explained_without_a_part_of_the_token() {
        let reason = |claims: &serde_json::Value| {
            let mut validation = Validation::new(Algorithm::RS256);
            validation.set_required_spec_claims(&["exp", "iss", "aud"]);
            validation.set_audience(&[AUDIENCE]);
            let guard = validator();
            let keys = guard.keys.read().unwrap();
            let error = decode::<BindingClaims>(&sign(KID, claims), &keys[KID], &validation)
                .expect_err("refused");
            refusal_reason(error.kind())
        };
        assert_eq!(
            reason(&claims_with("aud", None)),
            "the token names no audience"
        );
        assert_eq!(
            reason(&claims_with("iss", None)),
            "the token names no issuer"
        );
        let misshapen = claims_with("sub", Some(serde_json::json!({"private": "value"})));
        assert_eq!(reason(&misshapen), "the token is malformed");
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn refusals_do_not_fill_the_log() {
        let limits = Limits::default();
        let start = Instant::now();
        let later = |seconds| start + Duration::from_secs(seconds);
        assert_eq!(limits.refusal_to_log("one", start), Some(0));
        assert_eq!(limits.refusal_to_log("one", later(1)), None);
        assert_eq!(limits.refusal_to_log("one", later(59)), None);
        assert_eq!(limits.refusal_to_log("other", later(59)), Some(0));
        assert_eq!(limits.refusal_to_log("one", later(60)), Some(2));
        assert_eq!(limits.refusal_to_log("one", later(61)), None);
        assert_eq!(limits.refusal_to_log("one", later(120)), Some(1));
    }

    // spec: MEDULLA-IDENTITY-R001.1
    #[test]
    fn unknown_key_ids_ask_the_provider_once_per_interval() {
        use std::io::{Read, Write};
        let provider = std::net::TcpListener::bind("127.0.0.1:0").expect("bind the provider");
        let address = provider.local_addr().expect("provider address");
        let asked = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let seen = asked.clone();
        std::thread::spawn(move || {
            for mut connection in provider.incoming().flatten() {
                seen.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
                let _ = connection.read(&mut [0; 4096]);
                let _ = connection.write_all(
                    b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                );
            }
        });
        let mut guard = validator();
        guard.jwks_url = format!("http://{address}/keys");
        for key in ["unknown-1", "unknown-2", "unknown-3"] {
            assert!(!guard.validate(&sign(key, &base_claims())));
        }
        assert_eq!(asked.load(std::sync::atomic::Ordering::SeqCst), 1);
        assert!(
            guard.validate(&sign(KID, &base_claims())),
            "a known key needs no fetch"
        );

        let start = Instant::now();
        let limits = Limits::default();
        assert!(limits.may_fetch_keys(start));
        assert!(!limits.may_fetch_keys(start + Duration::from_secs(9)));
        assert!(limits.may_fetch_keys(start + Duration::from_secs(10)));
    }

    #[test]
    fn missing_exp_claim_fails_closed() {
        let mut claims = base_claims();
        claims.as_object_mut().unwrap().remove("exp");
        let token = sign(KID, &claims);
        assert!(!validator().validate(&token));
    }

    #[test]
    fn unknown_kid_fails_closed_without_a_reachable_jwks_url() {
        // validator()'s jwks_url is empty (test fixture) so the kid-miss
        // refresh path fails closed rather than serving a stale/absent key.
        let token = sign("some-other-kid", &base_claims());
        assert!(!validator().validate(&token));
    }

    // ── MEDULLA-IDENTITY-R001: multi-issuer trust list with per-issuer
    //    kind limits ──────────────────────────────────────────────────────

    #[allow(dead_code)] // test scaffolding for the follow-up multi-issuer trust row
    fn trust_entry(issuer: &str, audience: &str, kind: PrincipalKind) -> IssuerTrust {
        IssuerTrust {
            issuer: issuer.to_string(),
            jwks_source: format!("{issuer}/protocol/openid-connect/certs"),
            audience: audience.to_string(),
            allowed_kind: kind,
            overlap_until: None,
        }
    }

    #[allow(dead_code)] // test scaffolding for the follow-up multi-issuer trust row
    fn trust_validator(issuer: &str, audience: &str) -> JwtValidator {
        let n = hex::decode(TEST_RSA_MODULUS_HEX).expect("modulus hex");
        let e = hex::decode(TEST_RSA_EXPONENT_HEX).expect("exponent hex");
        let mut keys = HashMap::new();
        keys.insert(
            KID.to_string(),
            DecodingKey::from_rsa_raw_components(&n, &e),
        );
        JwtValidator::from_parts_with_overlap(issuer, audience, keys, None)
    }

    // spec: MEDULLA-IDENTITY-R001
    #[test]
    fn unknown_ambiguous_or_disallowed_kind_issuer_fails_before_dispatch() {
        // Two issuers, separate audiences and separate kind limits — the
        // trust list the primary verifier consults instead of one issuer.
        let issuer_a = format!("{ISSUER}/trust-a");
        let issuer_b = format!("{ISSUER}/trust-b");
        let list = IssuerTrustList::new(
            vec![
                trust_entry(&issuer_a, "aud-a", PrincipalKind::Service),
                trust_entry(&issuer_b, "aud-b", PrincipalKind::User),
            ],
            vec![
                trust_validator(&issuer_a, "aud-a"),
                trust_validator(&issuer_b, "aud-b"),
            ],
        )
        .expect("two distinct issuers with distinct audiences are not ambiguous");
        let now = now();

        // The positive case: issuer A's service principal binds to entry 0.
        let mut claims = base_claims();
        claims["iss"] = serde_json::json!(issuer_a);
        claims["aud"] = serde_json::json!("aud-a");
        claims["principal_kind"] = serde_json::json!("service");
        let token = sign(KID, &claims);
        let (idx, verified) = list
            .validate_claims(&token, now)
            .expect("a listed issuer with the allowed kind binds");
        assert_eq!(idx, 0);
        assert_eq!(verified.subject, "agent:planner");

        // 1. Unknown issuer: signed by a listed issuer's key, but its `iss`
        //    is not in the trust list — refused before any binding.
        let mut claims = base_claims();
        claims["iss"] = serde_json::json!("https://not-listed.example.test/realms/c");
        claims["aud"] = serde_json::json!("aud-a");
        claims["principal_kind"] = serde_json::json!("service");
        let token = sign(KID, &claims);
        assert!(
            list.validate_claims(&token, now).is_none(),
            "an issuer absent from the trust list fails before dispatch"
        );

        // 2. Ambiguous issuer: the same issuer declared twice is refused at
        //    construction, so the list can never answer for it.
        let ambiguous = IssuerTrustList::new(
            vec![
                trust_entry(&issuer_a, "aud-a", PrincipalKind::Service),
                trust_entry(&issuer_a, "aud-a", PrincipalKind::Service),
            ],
            vec![
                trust_validator(&issuer_a, "aud-a"),
                trust_validator(&issuer_a, "aud-a"),
            ],
        );
        assert!(
            ambiguous.is_err(),
            "a duplicate issuer is an ambiguous match the list refuses to build"
        );

        // 3. Disallowed kind: entry 0 allows service principals only — a
        //    user-kind token, and a token with no kind claim at all, are
        //    both refused before the envelope is built.
        for (label, kind_claim) in [("user", Some("user")), ("absent", None)] {
            let mut claims = base_claims();
            claims["iss"] = serde_json::json!(issuer_a);
            claims["aud"] = serde_json::json!("aud-a");
            if let Some(kind) = kind_claim {
                claims["principal_kind"] = serde_json::json!(kind);
            }
            let token = sign(KID, &claims);
            assert!(
                list.validate_claims(&token, now).is_none(),
                "a {label} principal kind is disallowed by issuer A's entry"
            );
        }

        // The limit is per issuer, not global: issuer B allows user kinds.
        let mut claims = base_claims();
        claims["iss"] = serde_json::json!(issuer_b);
        claims["aud"] = serde_json::json!("aud-b");
        claims["principal_kind"] = serde_json::json!("user");
        let token = sign(KID, &claims);
        assert_eq!(
            list.validate_claims(&token, now).map(|(idx, _)| idx),
            Some(1)
        );
    }

    // spec: MEDULLA-IDENTITY-R001
    #[test]
    fn rotated_jwks_key_is_accepted_only_in_its_overlap_window() {
        let now = now();
        let rotated_kid = "test-kid-rotated";
        let keys_for = |kids: &[&str]| -> HashMap<String, DecodingKey> {
            let n = hex::decode(TEST_RSA_MODULUS_HEX).expect("modulus hex");
            let e = hex::decode(TEST_RSA_EXPONENT_HEX).expect("exponent hex");
            kids.iter()
                .map(|kid| {
                    (
                        kid.to_string(),
                        DecodingKey::from_rsa_raw_components(&n, &e),
                    )
                })
                .collect()
        };
        let claims = base_claims();
        let token_old = sign(KID, &claims);
        let token_rotated = sign(rotated_kid, &claims);

        // While the declared window is open, the rotated-out key keeps
        // authorizing alongside the replacement.
        let in_window = JwtValidator::from_parts_with_overlap(
            ISSUER,
            AUDIENCE,
            keys_for(&[KID]),
            Some(now + 3600),
        );
        assert!(in_window.validate_claims_at(&token_old, now).is_some());
        in_window
            .adopt_jwks(keys_for(&[rotated_kid]))
            .expect("the rotated JWKS snapshot applies");
        assert!(
            in_window.validate_claims_at(&token_old, now).is_some(),
            "the retired key still authorizes inside its overlap window"
        );
        assert!(
            in_window.validate_claims_at(&token_rotated, now).is_some(),
            "the rotated key authorizes as soon as it reaches the JWKS"
        );

        // Once the window closes, the rotated-out key stops authorizing.
        let past_due = JwtValidator::from_parts_with_overlap(
            ISSUER,
            AUDIENCE,
            keys_for(&[KID]),
            Some(now - 60),
        );
        past_due
            .adopt_jwks(keys_for(&[rotated_kid]))
            .expect("the rotated JWKS snapshot applies");
        assert!(
            past_due.validate_claims_at(&token_old, now).is_none(),
            "the retired key is refused once its overlap window has closed"
        );
        assert!(past_due.validate_claims_at(&token_rotated, now).is_some());

        // No window declared ⇒ a rotated-out key retires immediately.
        let no_window =
            JwtValidator::from_parts_with_overlap(ISSUER, AUDIENCE, keys_for(&[KID]), None);
        no_window
            .adopt_jwks(keys_for(&[rotated_kid]))
            .expect("the rotated JWKS snapshot applies");
        assert!(no_window.validate_claims_at(&token_old, now).is_none());

        // A kid this validator never cached is not a rotated key: it is
        // unknown and fails closed (no reachable JWKS URL in the fixture).
        let token_unknown = sign("test-kid-never-seen", &claims);
        assert!(in_window.validate_claims_at(&token_unknown, now).is_none());
    }
}

/// Preserve the existing outbound HTTP defaults during the ureq migration.
#[cfg(any(
    feature = "federation-search",
    feature = "otel-export",
    feature = "lake",
    feature = "oidc"
))]
pub fn outbound_http_config() -> ureq::config::ConfigBuilder<ureq::typestate::AgentScope> {
    ureq::Agent::config_builder()
        .proxy(None)
        .max_redirects(5)
        .timeout_connect(Some(std::time::Duration::from_secs(30)))
}
