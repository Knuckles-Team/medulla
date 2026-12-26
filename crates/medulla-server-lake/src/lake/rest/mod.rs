//! Iceberg-REST catalog HTTP surface (INT-P2-3, `iceberg.apache.org/rest-catalog-spec`,
//! feature `lake-rest`).
//!
//! A hand-rolled, dependency-free HTTP/1.1 listener — the SAME idiom as the Prometheus
//! `--metrics-addr` exposition / `crate::sparql_http` / `crate::obs`
//! (NO axum/hyper/warp, so the Pi contract holds) — serving the Iceberg-REST endpoints a
//! standard client (PyIceberg / Spark / Trino) issues to discover and open a table:
//!
//! * `GET  /v1/config`                              → `{"defaults":{},"overrides":{}}`
//! * `POST /v1/oauth/tokens`                         → re-verifies an already Keycloak-
//!   issued bearer through the SAME `JwtValidator` every other endpoint uses (this engine
//!   is not an authorization server — it issues no NEW tokens)
//! * `GET  /v1/namespaces[?pageToken=&pageSize=]`    → `ListNamespaces` (paginated)
//! * `GET  /v1/namespaces/{ns}`                      → `GetNamespace` (exists check)
//! * `GET  /v1/namespaces/{ns}/tables[?pageToken=&pageSize=]` → `ListTables` (paginated)
//! * `GET  /v1/namespaces/{ns}/tables/{table}[?as_of=<LSN>]` → `LoadTable` (INLINE
//!   `metadata`, so a client needs no second fetch to open the table).  The explicit
//!   `as_of` extension pins the response to a committed engine LSN; absent means the
//!   current snapshot, preserving the Iceberg response shape and normal auth path.
//! * `HEAD /v1/namespaces/{ns}/tables/{table}`       → `TableExists`
//!
//! Every lake table is a read-only projection of the graph, which is the only
//! write boundary (MEDULLA-FEDERATED-QUERY-R080): every POST, PUT, PATCH and
//! DELETE (CreateTable, CommitTable, DropTable, RenameTable and any other write)
//! is refused with `405 PROJECTION_READ_ONLY` after the scope and visibility
//! checks and before any `LakeManager` call. [`super::LakeManager::commit_table`]
//! stays an internal call for the engine compaction job.
//!
//! `{ns}` accepts the spec's multi-level `\x1f`-joined namespace identifier
//! (percent-encoded `%1F` on the wire); it round-trips through this tier's flat-string
//! namespace model losslessly (see [`super::namespace_levels`]) rather than requiring
//! `medulla-lake`'s catalog itself to model nesting.
//!
//! **W04 (tenant/RLS projection):** every read/write above is projected through a
//! [`super::LakeVisibility`] derived from the request's verified `CarrierAuthority` — see
//! that type's docs for why this keys on per-agent ownership (`owner_scope`) rather than
//! `MEDULLA_TENANT` (already enforced, single-valued per deployment, at carrier-
//! minting time by BUG-222's W01/W02 fix).
//!
//! **W05 (audit + rate limits):** every denial and mutation is recorded through
//! [`super::LakeManager::record_audit`]; a per-source-IP token-bucket
//! ([`MEDULLA_ICEBERG_RATE_LIMIT_PER_MIN`]) sheds excess traffic with a typed
//! `429`, opt-in like every other rate/interval knob in this codebase (unset ⇒ disabled).

use std::collections::HashMap;
use std::sync::Arc;

use serde_json::{json, Value};
use tokio::io::AsyncWriteExt;
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::RwLock;

use medulla_server_api::state::ServerState;
use medulla_server_blob::blob::store::ChunkStore;
use medulla_server_request_context::carrier::CarrierAuthority;
use medulla_server_request_context::http1;
use medulla_server_request_context::http1::HttpMessage;
use medulla_server_request_context::http1::RequestLimits;
use medulla_server_request_identity::oidc::JwtValidator;
use medulla_server_request_identity::oidc::VerifiedTokenClaims;

use super::{LakeManager, LakeVisibility};

/// Env var carrying the Iceberg-REST listener bind address (`host:port`). Unset ⇒ no
/// listener (matches `--metrics-addr`/`--sparql-addr`/`--obs-addr`'s opt-in idiom).
pub const ICEBERG_ADDR_ENV: &str = "MEDULLA_ICEBERG_ADDR";
/// Env var for the per-source-IP token-bucket rate limit, requests per minute (W05,
/// GOC-75-W05). Positive integer ⇒ enabled; unset/invalid/non-positive ⇒ disabled —
/// the same "0/unset = off" convention every interval knob in this codebase uses.
pub const ICEBERG_RATE_LIMIT_ENV: &str = "MEDULLA_ICEBERG_RATE_LIMIT_PER_MIN";
/// The Iceberg REST surface carries JSON control payloads, never data files.
const HTTP_LIMITS: RequestLimits = RequestLimits {
    max_head_bytes: 64 * 1024,
    max_body_bytes: 1024 * 1024,
};
const HTTP_READ_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(15);

/// Serve the Iceberg-REST catalog surface on `listener`, backed by `lake` (the tables +
/// catalog) and `store` (the blob CAS a `CommitTable` compaction reads/writes through).
pub async fn serve(listener: TcpListener, lake: Arc<LakeManager>, store: Arc<dyn ChunkStore>) {
    serve_inner(listener, lake, store, None).await;
}

/// Production Iceberg listener linked to live engine isolation (BUG-222). A
/// `CarrierAuthority` is minted from the Iceberg REST spec's own OAuth2
/// bearer convention (`/v1/oauth/tokens`), verified against the deployment's
/// configured Keycloak/JWKS issuer (`MEDULLA_ICEBERG_JWT_*`) — no
/// bearer, an invalid bearer, or a bearer verified for a different tenant all
/// fail the carrier closed, same as before this fix; only a bearer that BOTH
/// verifies AND asserts this deployment's own tenant now succeeds.
pub async fn serve_with_security(
    listener: TcpListener,
    lake: Arc<LakeManager>,
    store: Arc<dyn ChunkStore>,
    state: Arc<RwLock<ServerState>>,
) {
    serve_inner(listener, lake, store, Some(state)).await;
}

/// The Iceberg-REST surface's own OAuth2 bearer credential (BUG-222):
/// resolved once at listener start from `MEDULLA_ICEBERG_JWT_*`
/// (falling back to the platform-wide `FASTMCP_SERVER_AUTH_JWT_*`/`OIDC_*`
/// vars, mirroring the KV-cache/`/sparql` bearer surfaces —
/// `oidc::JwtValidator::from_env_iceberg`). There is no static-secret
/// fallback here (unlike the KV-cache surface): the Iceberg REST spec's own
/// native mechanism is an OAuth2 bearer, a deliberate scheme decision, so an
/// unconfigured deployment stays fail-closed rather than accepting a shared
/// secret this protocol was never meant to carry.
struct IcebergCredential {
    validator: JwtValidator,
    /// The server context whose policy names this deployment's tenant.
    server: Arc<medulla_server_request_identity::server_context::ServerContext>,
}

fn resolve_iceberg_credential(
    server: Arc<medulla_server_request_identity::server_context::ServerContext>,
) -> Result<Option<IcebergCredential>, String> {
    Ok(JwtValidator::from_env_iceberg()?.map(|validator| IcebergCredential { validator, server }))
}

/// Extract the raw bearer token from an `Authorization: Bearer <token>` header, if
/// present and well-formed. Shared by the per-request carrier guard
/// ([`verify_bearer`]) and the `/v1/oauth/tokens` endpoint (which additionally accepts
/// the token via form fields — see [`handle_oauth_token`]).
fn extract_bearer(headers: &HashMap<String, String>) -> Option<String> {
    headers
        .get("authorization")
        .and_then(|header| header.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_string)
}

/// Verify the request's `Authorization: Bearer <token>` against `credential`
/// (RSA/JWKS signature + issuer + audience + expiry — `JwtValidator::
/// validate_claims`). `None` on a missing header, a malformed/non-Bearer
/// header, or a token that fails verification.
fn verify_bearer(
    credential: Option<&IcebergCredential>,
    headers: &HashMap<String, String>,
) -> Option<VerifiedTokenClaims> {
    let credential = credential?;
    let token = extract_bearer(headers)?;
    credential.validator.validate_claims(&token)
}

/// Resolve THIS request's [`CarrierAuthority`] and whether it is denied (BUG-222,
/// W04). `state.is_none()` ⇒ the non-security `serve()` path (used by this module's
/// own `handle()`-level tests and any caller with no live engine isolation to bind
/// to) — gating is a no-op there, AND no carrier is produced (so downstream
/// [`LakeVisibility`] is `Unfiltered`), mirroring the pre-existing behavior byte for
/// byte. Otherwise: no verified bearer, or a verified bearer whose tenant claim
/// disagrees with this deployment's own configured tenant, both deny through the
/// SAME shared `access::unauthenticated_carrier_denied` gate every other auxiliary
/// surface uses; a bearer that both verifies AND matches yields `Some(carrier)`.
///
/// Iceberg carrier has no verified tenant/table ownership until this OAuth2 bearer
/// verification succeeds — mirrors the S3 (`mint_fixed_service_carrier`) and
/// KV-cache surfaces' identical "no ownership before the carrier is minted"
/// invariant, so `visibility_for`/`scope_authorized` below only ever see a carrier
/// that already carries a verified, correctly-tenanted owner scope.
fn resolve_carrier(
    state: Option<&Arc<RwLock<ServerState>>>,
    credential: Option<&IcebergCredential>,
    headers: &HashMap<String, String>,
) -> Result<Option<CarrierAuthority>, ()> {
    if state.is_none() {
        return Ok(None);
    }
    let Some(credential) = credential else {
        return Err(());
    };
    let verified = verify_bearer(Some(credential), headers);
    let carrier = medulla_server_authentication::auth::mint_iceberg_carrier(
        &credential.server,
        verified.as_ref(),
    );
    if medulla_server_request_context::carrier::unauthenticated_carrier_denied(carrier.as_ref()) {
        Err(())
    } else {
        Ok(carrier)
    }
}

fn visibility_for(carrier: Option<&CarrierAuthority>) -> LakeVisibility {
    match carrier {
        None => LakeVisibility::Unfiltered,
        Some(c) if c.is_admin() => LakeVisibility::Unfiltered,
        Some(c) => LakeVisibility::Owner(c.owner_scope().to_string()),
    }
}

/// The minimum scope one Iceberg-REST operation needs (NE-048, P0). `None` for a
/// route that carries no per-table/-namespace authority of its own
/// (`GET /v1/config` is static capability advertisement; `/v1/oauth/tokens` is
/// handled before a carrier is even resolved, in `handle_open`/its callers — see
/// [`resolve_carrier`]'s doc comment) — such a route is never gated here.
///
/// This is the "map the REST surface's operations to the minimum scope each
/// needs" half of the fix: `POST`/`DELETE` (create/commit/drop/rename a table)
/// mutate the catalog and require `kg:write`; every `GET`/`HEAD` (list/exists/
/// load) requires only `kg:read`. An unmatched (method, path) pair returns `None`
/// too — `handle`'s own routing match falls through to `404 Not Found` for those,
/// so there is nothing to gate.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum IcebergScope {
    Read,
    Write,
}

/// Every Iceberg-REST route `handle` serves, with the minimum scope it needs
/// (MEDULLA-UNIFIED-DATA-PLANE-R039.3). A `"*"` segment matches any one path
/// segment. `GET /v1/config` is the only row without a scope; every other route
/// needs `Read` or `Write`. `POST /v1/oauth/tokens` is not here: it is the one
/// route `route` serves before a carrier is resolved ([`PRE_CARRIER_ROUTE`]).
/// A route added to `handle` without a row here fails
/// `tests::every_route_has_a_scope_row`.
const ROUTE_TABLE: &[(&str, &[&str], Option<IcebergScope>)] = &[
    (
        "DELETE",
        &["v1", "namespaces", "*", "tables", "*"],
        Some(IcebergScope::Write),
    ),
    ("GET", &["v1", "config"], None),
    ("GET", &["v1", "files", "*"], Some(IcebergScope::Read)),
    ("GET", &["v1", "namespaces"], Some(IcebergScope::Read)),
    ("GET", &["v1", "namespaces", "*"], Some(IcebergScope::Read)),
    (
        "GET",
        &["v1", "namespaces", "*", "tables"],
        Some(IcebergScope::Read),
    ),
    (
        "GET",
        &["v1", "namespaces", "*", "tables", "*"],
        Some(IcebergScope::Read),
    ),
    (
        "HEAD",
        &["v1", "namespaces", "*", "tables", "*"],
        Some(IcebergScope::Read),
    ),
    (
        "POST",
        &["v1", "namespaces", "*", "tables"],
        Some(IcebergScope::Write),
    ),
    (
        "POST",
        &["v1", "namespaces", "*", "tables", "*"],
        Some(IcebergScope::Write),
    ),
    (
        "POST",
        &["v1", "tables", "rename"],
        Some(IcebergScope::Write),
    ),
];

/// The one route served before a carrier exists (the OAuth2 token endpoint).
const PRE_CARRIER_ROUTE: (&str, &[&str]) = ("POST", &["v1", "oauth", "tokens"]);

fn route_matches(pattern: &[&str], segs: &[&str]) -> bool {
    pattern.len() == segs.len()
        && pattern
            .iter()
            .zip(segs)
            .all(|(want, got)| *want == "*" || want == got)
}

/// The scope [`ROUTE_TABLE`] assigns to (method, path); `None` for
/// `GET /v1/config` and for an unmatched pair, which `handle` answers with
/// `404 Not Found`.
fn operation_scope(method: &str, segs: &[&str]) -> Option<IcebergScope> {
    ROUTE_TABLE
        .iter()
        .find(|(m, pattern, _)| *m == method && route_matches(pattern, segs))
        .and_then(|(_, _, scope)| *scope)
}

/// Is `carrier` entitled to perform an operation requiring `scope`?
///
/// `carrier: None` is the non-security `serve()` path (no live engine
/// isolation to bind to — see `handle`'s own doc comment); it stays
/// ungated here exactly as it was before this scope gate existed, matching
/// [`visibility_for`]'s identical `None => Unfiltered` treatment. `scope:
/// None` (a route [`operation_scope`] does not classify) is always allowed —
/// there is nothing to check.
///
/// A `Some(carrier)` is admin-unconditional (mirrors [`visibility_for`]);
/// otherwise it must carry the specific `kg:read`/`kg:write` grant the
/// operation needs. Before NE-048, `authenticated_iceberg_bearer` minted
/// EVERY verified, correctly-tenanted bearer with both scopes hardcoded, so
/// this check was structurally unreachable-false for any real bearer; it now
/// reflects the bearer's own verified scope claim
/// (`CarrierAuthority::can_read`/`can_write`).
fn scope_authorized(carrier: Option<&CarrierAuthority>, scope: Option<IcebergScope>) -> bool {
    let (Some(carrier), Some(scope)) = (carrier, scope) else {
        return true;
    };
    if carrier.is_admin() {
        return true;
    }
    match scope {
        IcebergScope::Read => carrier.can_read(),
        IcebergScope::Write => carrier.can_write(),
    }
}

/// A minimal per-source-IP token bucket (W05, GOC-75-W05). Deliberately
/// dependency-free (no new crate) — a bounded `HashMap` behind the SAME
/// `parking_lot::Mutex` idiom `LakeManager` already uses. Keyed by source IP rather
/// than by authenticated principal so an unauthenticated flood (including a flood of
/// invalid bearers) is governed too, not just successfully-authenticated traffic.
struct RateLimiter {
    capacity: f64,
    refill_per_sec: f64,
    buckets: parking_lot::Mutex<HashMap<String, (f64, std::time::Instant)>>,
}

impl RateLimiter {
    fn new(per_minute: f64) -> Self {
        RateLimiter {
            capacity: per_minute.max(1.0),
            refill_per_sec: per_minute.max(1.0) / 60.0,
            buckets: parking_lot::Mutex::new(HashMap::new()),
        }
    }

    /// `true` = admitted (a token was consumed), `false` = rate-limited.
    fn try_admit(&self, key: &str) -> bool {
        let mut buckets = self.buckets.lock();
        let now = std::time::Instant::now();
        let entry = buckets
            .entry(key.to_string())
            .or_insert((self.capacity, now));
        let elapsed = now.duration_since(entry.1).as_secs_f64();
        entry.0 = (entry.0 + elapsed * self.refill_per_sec).min(self.capacity);
        entry.1 = now;
        if entry.0 >= 1.0 {
            entry.0 -= 1.0;
            true
        } else {
            false
        }
    }
}

fn resolve_rate_limiter() -> Option<RateLimiter> {
    let raw = std::env::var(ICEBERG_RATE_LIMIT_ENV).ok()?;
    let per_minute: f64 = raw.trim().parse().ok()?;
    if per_minute > 0.0 {
        Some(RateLimiter::new(per_minute))
    } else {
        None
    }
}

async fn serve_inner(
    listener: TcpListener,
    lake: Arc<LakeManager>,
    store: Arc<dyn ChunkStore>,
    security_state: Option<Arc<RwLock<ServerState>>>,
) {
    if let Err(error) =
        medulla_server_api::api::dispatch_support::require_loopback_listener(&listener)
    {
        tracing::error!("Iceberg listener refused: {error}");
        return;
    }
    // Resolved ONCE for the listener's lifetime (mirrors the KV-cache
    // surface's `resolve_auth()`): a live JWKS refetch happens per-`kid`-miss
    // inside `JwtValidator`, not per request. A misconfigured issuer (one set
    // without its mandatory audience/JWKS URL) or no issuer at all both leave
    // `credential` `None`, so every request is denied — fail closed, never a
    // startup crash of the whole server process.
    let credential = if let Some(state) = &security_state {
        match resolve_iceberg_credential(state.read().await.context.clone()) {
            Ok(credential) => credential,
            Err(error) => {
                tracing::error!("Iceberg-REST OAuth2 bearer verifier misconfigured: {error}");
                None
            }
        }
    } else {
        None
    };
    let credential = credential.map(Arc::new);
    let rate_limiter = resolve_rate_limiter().map(Arc::new);
    loop {
        let Ok((mut stream, peer)) = listener.accept().await else {
            continue;
        };
        let lake = lake.clone();
        let store = store.clone();
        let security_state = security_state.clone();
        let credential = credential.clone();
        let rate_limiter = rate_limiter.clone();
        tokio::spawn(async move {
            let reply = match tokio::time::timeout(
                HTTP_READ_TIMEOUT,
                http1::read_request(&mut stream, HTTP_LIMITS),
            )
            .await
            {
                Ok(Some(req)) => {
                    if let Some(limiter) = rate_limiter.as_ref() {
                        if !limiter.try_admit(&peer.ip().to_string()) {
                            lake.record_audit(json!({
                                "ts_ms": crate::lake::lineage::now_ms(),
                                "op": "RateLimited",
                                "method": req.method,
                                "path": req.target,
                                "source_ip": peer.ip().to_string(),
                                "outcome": "deny",
                            }));
                            return respond(
                                &mut stream,
                                RestReply::Json(
                                    "429 Too Many Requests",
                                    err_body(
                                        "Iceberg-REST request rate exceeded",
                                        "RateLimitedException",
                                        429,
                                    ),
                                ),
                            )
                            .await;
                        }
                    }
                    route(
                        &lake,
                        store.as_ref(),
                        &req,
                        security_state.as_ref(),
                        credential.as_deref(),
                    )
                }
                _ => RestReply::Json(
                    "400 Bad Request",
                    err_body("malformed HTTP request", "BadRequestException", 400),
                ),
            };
            respond(&mut stream, reply).await;
        });
    }
}

/// One reply of the REST listener: a JSON body, or the raw bytes of a published
/// lake file (MEDULLA-FEDERATED-QUERY-R079.6).
pub(super) enum RestReply {
    Json(&'static str, String),
    Bytes(&'static str, Vec<u8>),
}

impl From<(&'static str, String)> for RestReply {
    fn from((status, body): (&'static str, String)) -> Self {
        Self::Json(status, body)
    }
}

impl RestReply {
    /// The `(status, body)` of a JSON reply; a byte reply has no JSON body.
    #[cfg(test)]
    fn into_json(self) -> (&'static str, String) {
        match self {
            Self::Json(status, body) => (status, body),
            Self::Bytes(status, _) => panic!("{status}: a byte reply has no JSON body"),
        }
    }
}

async fn respond(stream: &mut TcpStream, reply: RestReply) {
    // `handle`'s HEAD arm already returns an empty body, so the response
    // envelope needs no extra verb-tracking here (unlike a framework that
    // strips the body post-hoc) — content-length is 0 for HEAD/404-empty
    // responses and the body write below is simply empty.
    let (status, content_type, body) = match reply {
        RestReply::Json(status, body) => (status, "application/json", body.into_bytes()),
        RestReply::Bytes(status, bytes) => (status, "application/octet-stream", bytes),
    };
    let head = format!(
        "HTTP/1.1 {status}\r\ncontent-type: {content_type}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
        body.len(),
    );
    let _ = stream.write_all(head.as_bytes()).await;
    let _ = stream.write_all(&body).await;
    let _ = stream.shutdown().await;
}

/// Top-level per-request dispatch: `/v1/oauth/tokens` is reachable WITHOUT a
/// pre-existing carrier (that is the whole point of a token endpoint — a client
/// presents a bearer to get "the identical authentication semantics" per the
/// lane's design note, it does not already have a gated carrier), so it is routed
/// BEFORE the carrier gate applies to every other endpoint.
fn route(
    lake: &LakeManager,
    store: &dyn ChunkStore,
    req: &HttpMessage,
    security_state: Option<&Arc<RwLock<ServerState>>>,
    credential: Option<&IcebergCredential>,
) -> RestReply {
    let path = req.target.split('?').next().unwrap_or(&req.target);
    let segs: Vec<String> = path
        .trim_matches('/')
        .split('/')
        .filter(|s| !s.is_empty())
        .map(percent_decode)
        .collect();
    let seg_refs: Vec<&str> = segs.iter().map(String::as_str).collect();

    if req.method == PRE_CARRIER_ROUTE.0 && seg_refs.as_slice() == PRE_CARRIER_ROUTE.1 {
        let (status, body) = handle_oauth_token(credential, req);
        if status != "200 OK" {
            lake.record_audit(json!({
                "ts_ms": crate::lake::lineage::now_ms(),
                "op": "OAuthTokenDenied",
                "outcome": "deny",
                "status": status,
            }));
        }
        return RestReply::Json(status, body);
    }

    match resolve_carrier(security_state, credential, &req.headers) {
        Err(()) => {
            lake.record_audit(json!({
                "ts_ms": crate::lake::lineage::now_ms(),
                "op": "AccessDenied",
                "method": req.method,
                "path": req.target,
                "outcome": "deny",
            }));
            carrier_denied_response().into()
        }
        Ok(carrier) => handle(lake, store, req, carrier.as_ref()),
    }
}

fn err_body(message: &str, kind: &str, code: u16) -> String {
    json!({ "error": { "message": message, "type": kind, "code": code } }).to_string()
}

/// Privacy-safe response shared by every carrier-authority denial. The audit
/// event retains the internal reason (`AccessDenied` versus
/// `InsufficientScope`), while callers receive one stable envelope so missing,
/// expired, cross-tenant and under-scoped credentials cannot be distinguished
/// by an authorization oracle.
fn carrier_denied_response() -> (&'static str, String) {
    (
        "403 Forbidden",
        err_body("Iceberg carrier request denied", "ForbiddenException", 403),
    )
}

fn not_found(kind: &str) -> String {
    err_body(&format!("{kind} not found"), "NoSuchTableException", 404)
}

/// The OAuth2 error envelope (RFC 6749 §5.2 / the spec's `OAuthErrorResponse`) —
/// deliberately DIFFERENT from [`err_body`]'s `{"error":{...}}` object shape: OAuth's
/// `error` field is a bare token string, not a nested object.
fn oauth_error_body(error: &str, description: &str) -> String {
    json!({ "error": error, "error_description": description }).to_string()
}

fn hex_val(b: u8) -> Option<u8> {
    match b {
        b'0'..=b'9' => Some(b - b'0'),
        b'a'..=b'f' => Some(b - b'a' + 10),
        b'A'..=b'F' => Some(b - b'A' + 10),
        _ => None,
    }
}

/// Minimal percent-decoder (W03, GOC-75-W03): turns `%1F` (the spec's multi-level
/// namespace separator) and any other `%XX` escape back into its raw byte. An
/// incomplete/invalid escape is passed through literally rather than erroring — a
/// client sending a malformed path gets a 404 from the route not matching, not a
/// crash.
fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let (Some(h), Some(l)) = (hex_val(bytes[i + 1]), hex_val(bytes[i + 2])) {
                out.push(h * 16 + l);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

/// `application/x-www-form-urlencoded` body decoder — only what
/// [`handle_oauth_token`] needs (no nested/repeated keys).
fn parse_form(body: &str) -> HashMap<String, String> {
    body.split('&')
        .filter(|pair| !pair.is_empty())
        .filter_map(|pair| {
            let mut it = pair.splitn(2, '=');
            let k = it.next()?;
            let v = it.next().unwrap_or("");
            Some((
                percent_decode(&k.replace('+', " ")),
                percent_decode(&v.replace('+', " ")),
            ))
        })
        .collect()
}

/// Parse the Iceberg-REST pagination query params (W03, GOC-75-W03): the spec names
/// the `in: query` parameters `pageToken`/`pageSize` (camelCase — distinct from the
/// `next-page-token` JSON response field, which stays kebab-case to match this
/// codebase's existing `metadata-location`-style wire fields).
fn parse_pagination(target: &str) -> (Option<String>, Option<usize>) {
    let mut page_token = None;
    let mut page_size = None;
    if let Some(query) = target.split_once('?').map(|(_, q)| q) {
        for pair in query.split('&') {
            let mut it = pair.splitn(2, '=');
            let k = it.next().unwrap_or("");
            let v = percent_decode(it.next().unwrap_or(""));
            match k {
                "pageToken" => page_token = Some(v),
                "pageSize" => page_size = v.parse::<usize>().ok(),
                _ => {}
            }
        }
    }
    (page_token, page_size)
}

/// Parse the optional engine-owned `LoadTable` time-travel extension.  `as_of` is
/// deliberately an unsigned decimal engine LSN rather than a timestamp: the lake
/// manager's verified contract maps an `Op::AsOf` request to one concrete committed
/// LSN, with `0` reserved for the valid empty-history boundary.  A present but empty,
/// malformed, duplicated, or overflowing value is rejected by the handler as a typed
/// bad request; an out-of-range *representable* LSN is checked by
/// [`LakeManager::load_table_as_of`] after owner visibility has been established.
fn parse_as_of_lsn(target: &str) -> Result<Option<u64>, ()> {
    let Some(query) = target.split_once('?').map(|(_, q)| q) else {
        return Ok(None);
    };
    let mut as_of = None;
    for pair in query.split('&') {
        let mut it = pair.splitn(2, '=');
        let key = percent_decode(&it.next().unwrap_or("").replace('+', " "));
        if key != "as_of" {
            continue;
        }
        if as_of.is_some() {
            return Err(());
        }
        let value = percent_decode(it.next().unwrap_or(""));
        as_of = Some(value.parse::<u64>().map_err(|_| ())?);
    }
    Ok(as_of)
}

/// Join a `TableIdentifier.namespace` JSON array (`["a","b"]`) back into this
/// tier's internal `\x1f`-joined flat namespace string — the inverse of
/// [`super::namespace_levels`]. `None` if the field is missing or not an array of strings.
fn table_ident_namespace(v: &Value) -> Option<String> {
    let levels = v.get("namespace")?.as_array()?;
    let parts: Option<Vec<&str>> = levels.iter().map(|l| l.as_str()).collect();
    Some(parts?.join("\u{1f}"))
}

/// `POST /v1/oauth/tokens` (W03, GOC-75-W03). This engine is not an OAuth2
/// authorization server — it mints no NEW tokens. It re-verifies an already
/// Keycloak-issued bearer through the SAME [`JwtValidator`] + the SAME
/// `auth::mint_iceberg_carrier` tenant check every other endpoint uses (the lane's
/// own design note: "identical authentication semantics as one presenting a
/// pre-minted bearer"), then echoes it back as the `access_token` — giving a client
/// that only speaks the spec's token-endpoint convention (rather than sending its
/// bearer directly) the same pass/fail outcome. The bearer may arrive as the
/// request's own `Authorization` header, or — PyIceberg's `token` catalog property
/// convention — as the form's `client_secret`/`subject_token`/`assertion` field.
fn handle_oauth_token(
    credential: Option<&IcebergCredential>,
    req: &HttpMessage,
) -> (&'static str, String) {
    let Some(credential) = credential else {
        return (
            "401 Unauthorized",
            oauth_error_body(
                "invalid_client",
                "Iceberg-REST OAuth2 bearer is not configured for this deployment",
            ),
        );
    };
    let form = parse_form(&req.text());
    let grant_type = form.get("grant_type").cloned().unwrap_or_default();
    if grant_type.trim().is_empty() {
        return (
            "400 Bad Request",
            oauth_error_body("invalid_request", "grant_type is required"),
        );
    }
    let candidate = extract_bearer(&req.headers)
        .or_else(|| form.get("client_secret").cloned())
        .or_else(|| form.get("subject_token").cloned())
        .or_else(|| form.get("assertion").cloned())
        .filter(|t| !t.trim().is_empty());
    let Some(token) = candidate else {
        return (
            "400 Bad Request",
            oauth_error_body(
                "invalid_request",
                "no bearer/client_secret/subject_token/assertion presented",
            ),
        );
    };
    let verified = credential.validator.validate_claims(&token);
    match verified.as_ref().and_then(|v| {
        medulla_server_authentication::auth::mint_iceberg_carrier(&credential.server, Some(v))
    }) {
        Some(_carrier) => (
            "200 OK",
            json!({ "access_token": token, "token_type": "bearer" }).to_string(),
        ),
        None => (
            "401 Unauthorized",
            oauth_error_body(
                "invalid_client",
                "presented credential does not verify for this deployment's tenant",
            ),
        ),
    }
}

/// Route + execute one already-authenticated request → `(status, body)`. Pure (sync,
/// aside from the audit-log side effect) so it stays fully unit-testable without a
/// socket, mirroring `crate::s3::handle`'s precedent. `carrier` is `None` on
/// the non-security `serve()` path (unfiltered — today's pre-W04 behavior) or an
/// admin caller; `Some` projects every read/write through [`LakeVisibility::Owner`].
///
/// W04's tenant/ownership projection above is necessary but not sufficient: a
/// verified, correctly-tenanted `Some(carrier)` must ALSO carry the scope the
/// specific operation needs (NE-048, P0) — [`operation_scope`] maps each route to
/// its minimum `kg:read`/`kg:write` requirement and [`scope_authorized`] gates on
/// it before any of the routing below runs.
mod catalog;
use catalog::handle;

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_lake::schema::{LakeField, LakeSchema, LakeType};

    /// The `(method, path)` patterns of every match arm in `catalog.rs`'s
    /// `handle` (and of its one `if let` route, the file read that returns before the catalog
    /// match), with each bound segment normalised to `"*"`.
    fn handle_arms() -> std::collections::BTreeSet<(String, Vec<String>)> {
        let source = include_str!("catalog.rs");
        let mut arms = std::collections::BTreeSet::new();
        for line in source.lines() {
            let line = line.trim_start();
            let line = line.strip_prefix("if let ").unwrap_or(line);
            let Some(rest) = line.strip_prefix("(\"") else {
                continue;
            };
            let Some((method, rest)) = rest.split_once('"') else {
                continue;
            };
            let Some(rest) = rest.strip_prefix(", [") else {
                continue;
            };
            let Some((path, tail)) = rest.split_once(']') else {
                continue;
            };
            if !(tail.starts_with(") =>") || tail.starts_with(") = (req.method")) {
                continue;
            }
            let segs = path
                .split(',')
                .map(str::trim)
                .map(
                    |seg| match seg.strip_prefix('"').and_then(|s| s.strip_suffix('"')) {
                        Some(literal) => literal.to_string(),
                        None => "*".to_string(),
                    },
                )
                .collect();
            arms.insert((method.to_string(), segs));
        }
        arms
    }

    /// R039.3: every route `handle` serves has exactly one scope row, every row
    /// names a served route, and only `GET /v1/config` has no scope.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R039.3
    #[test]
    fn every_route_has_a_scope_row() {
        let arms = handle_arms();
        assert!(arms.len() >= ROUTE_TABLE.len(), "parsed arms: {arms:?}");
        let rows: std::collections::BTreeSet<(String, Vec<String>)> = ROUTE_TABLE
            .iter()
            .map(|(m, p, _)| (m.to_string(), p.iter().map(|s| s.to_string()).collect()))
            .collect();
        assert_eq!(rows.len(), ROUTE_TABLE.len(), "duplicate scope rows");
        assert_eq!(arms, rows, "handle arms and ROUTE_TABLE differ");
        let unscoped: Vec<_> = ROUTE_TABLE
            .iter()
            .filter(|(_, _, scope)| scope.is_none())
            .map(|(m, p, _)| (*m, *p))
            .collect();
        assert_eq!(unscoped, vec![("GET", &["v1", "config"][..])]);
        assert!(!ROUTE_TABLE
            .iter()
            .any(|(m, p, _)| *m == PRE_CARRIER_ROUTE.0 && *p == PRE_CARRIER_ROUTE.1));
        for (method, pattern, scope) in ROUTE_TABLE {
            let concrete: Vec<&str> = pattern
                .iter()
                .map(|s| if *s == "*" { "x" } else { s })
                .collect();
            assert_eq!(operation_scope(method, &concrete), *scope);
        }
        assert_eq!(operation_scope("PATCH", &["v1", "namespaces"]), None);
    }
    use medulla_server_blob::blob::store::RedbChunkStore;
    use medulla_tsdb::point::Point;
    use medulla_tsdb::store::SeriesStore;
    use tokio::io::AsyncReadExt as _;

    /// The JSON routes' `(status, body)`; the file route has its own tests.
    fn handle(
        lake: &LakeManager,
        store: &dyn ChunkStore,
        req: &HttpMessage,
        carrier: Option<&CarrierAuthority>,
    ) -> (&'static str, String) {
        super::handle(lake, store, req, carrier).into_json()
    }

    fn seed() -> (LakeManager, RedbChunkStore) {
        let store = RedbChunkStore::open_temp().unwrap();
        let tsdb = SeriesStore::open_in_dir(
            &medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-lake-rest-test"),
            medulla_kernel::store_authority::process_verifier(),
            medulla_kernel::store_authority::process_authority().principal(),
            &medulla_kernel::store_authority::process_authority().proof(),
        )
        .unwrap();
        tsdb.append_batch(
            "rest.series1",
            1,
            3_600_000_000_000,
            &["v".to_string()],
            &[Point::single(0, 1.0), Point::single(1, 2.0)],
        )
        .unwrap();
        let mgr = LakeManager::new();
        mgr.drain_series(&store, &tsdb, "rest.series1").unwrap();
        (mgr, store)
    }

    fn req(method: &str, target: &str) -> HttpMessage {
        HttpMessage {
            method: method.to_string(),
            target: target.to_string(),
            version: "HTTP/1.1".to_string(),
            headers: HashMap::new(),
            body: Vec::new(),
        }
    }

    fn req_body(method: &str, target: &str, body: &str) -> HttpMessage {
        HttpMessage {
            method: method.to_string(),
            target: target.to_string(),
            version: "HTTP/1.1".to_string(),
            headers: HashMap::new(),
            body: body.as_bytes().to_vec(),
        }
    }

    /// Every existing (pre-W03) unit test call site of `handle()` runs with no
    /// live carrier — the exact behavior `serve()` (non-security) had before this
    /// lane; kept as a helper so those tests read unchanged.
    fn handle_open(
        lake: &LakeManager,
        store: &dyn ChunkStore,
        req: &HttpMessage,
    ) -> (&'static str, String) {
        handle(lake, store, req, None)
    }

    /// Pins the route -> required-scope table `scope_authorized` gates on.
    #[test]
    fn operation_scope_classifies_every_catalog_route() {
        let read = Some(IcebergScope::Read);
        let write = Some(IcebergScope::Write);
        let cases: [(&str, &[&str], Option<IcebergScope>); 17] = [
            ("GET", &["v1", "config"], None),
            ("GET", &["v1", "namespaces"], read),
            ("GET", &["v1", "namespaces", "ns"], read),
            ("GET", &["v1", "namespaces", "ns", "tables"], read),
            ("POST", &["v1", "namespaces", "ns", "tables"], write),
            ("GET", &["v1", "namespaces", "ns", "tables", "t"], read),
            ("HEAD", &["v1", "namespaces", "ns", "tables", "t"], read),
            ("POST", &["v1", "namespaces", "ns", "tables", "t"], write),
            ("DELETE", &["v1", "namespaces", "ns", "tables", "t"], write),
            ("POST", &["v1", "tables", "rename"], write),
            ("POST", &["v1", "config"], None),
            ("HEAD", &["v1", "namespaces"], None),
            ("DELETE", &["v1", "namespaces", "ns"], None),
            ("PUT", &["v1", "namespaces", "ns", "tables", "t"], None),
            ("GET", &["v1", "tables", "rename"], None),
            ("GET", &["v2", "namespaces"], None),
            ("GET", &[], None),
        ];
        for (method, segs, expected) in cases {
            assert_eq!(operation_scope(method, segs), expected, "{method} {segs:?}");
        }
    }

    /// A `GET /v1/files/<lake path>` request: the whole path is one percent-encoded segment.
    fn file_req(lake_path: &str) -> HttpMessage {
        let encoded: String = lake_path
            .bytes()
            .map(|b| match b {
                b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                    (b as char).to_string()
                }
                other => format!("%{other:02X}"),
            })
            .collect();
        req("GET", &format!("/v1/files/{encoded}"))
    }

    // spec: MEDULLA-FEDERATED-QUERY-R079.6
    #[test]
    fn file_route_serves_visible_bytes_and_hides_others() {
        let (mgr, store) = seed();
        let alice = carrier_for("file-alice", "tenant-shared");
        let bob = carrier_for("file-bob", "tenant-shared");
        let (status, body) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/engine/tables/rest_series1"),
            None,
        );
        assert_eq!(status, "200 OK");
        let loaded: serde_json::Value = serde_json::from_str(&body).unwrap();
        let manifest_list = loaded["metadata"]["snapshots"][0]["manifest-list"]
            .as_str()
            .expect("snapshot manifest-list path")
            .to_string();
        let expected = mgr.read_path_bytes(&store, &manifest_list).unwrap();

        // A visible table's published manifest list is served byte for byte.
        let reply = super::handle(&mgr, &store, &file_req(&manifest_list), None);
        match reply {
            RestReply::Bytes(status, bytes) => {
                assert_eq!(status, "200 OK");
                assert_eq!(bytes, expected);
            }
            RestReply::Json(status, body) => panic!("{status}: {body}"),
        }

        // Another owner's table, an unindexed path and a non-lake path all answer 404.
        publish(
            &store,
            &mgr,
            "alice_ns",
            "alice_private",
            Some(alice.owner_scope()),
        );
        let digest = mgr.paths.lock().get(&manifest_list).cloned().unwrap();
        let alice_path = "lake://alice_ns/alice_private/metadata/list.avro";
        mgr.paths.lock().insert(alice_path.to_string(), digest);
        assert!(matches!(
            super::handle(&mgr, &store, &file_req(alice_path), Some(&alice)),
            RestReply::Bytes("200 OK", _)
        ));
        for hidden in [
            (alice_path, Some(&bob)),
            ("lake://engine/rest_series1/metadata/absent.avro", None),
            ("s3://engine/rest_series1/metadata/list.avro", None),
        ] {
            match super::handle(&mgr, &store, &file_req(hidden.0), hidden.1) {
                RestReply::Json(status, _) => assert_eq!(status, "404 Not Found", "{}", hidden.0),
                RestReply::Bytes(..) => panic!("{} must not be served", hidden.0),
            }
        }
    }

    #[test]
    fn config_and_namespace_listing_shapes() {
        let (mgr, store) = seed();
        let (status, body) = handle_open(&mgr, &store, &req("GET", "/v1/config"));
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["defaults"].is_object());

        let (status, body) = handle_open(&mgr, &store, &req("GET", "/v1/namespaces"));
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["namespaces"][0][0], "engine");

        let (status, _) = handle_open(&mgr, &store, &req("GET", "/v1/namespaces/engine"));
        assert_eq!(status, "200 OK");
        let (status, _) = handle_open(&mgr, &store, &req("GET", "/v1/namespaces/nope"));
        assert_eq!(status, "404 Not Found");
    }

    #[test]
    fn list_and_load_table_shapes_match_iceberg_rest_spec() {
        let (mgr, store) = seed();
        let (status, body) = handle_open(&mgr, &store, &req("GET", "/v1/namespaces/engine/tables"));
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let ids = v["identifiers"].as_array().unwrap();
        assert_eq!(ids.len(), 1);
        assert_eq!(ids[0]["name"], "rest_series1");
        assert_eq!(ids[0]["namespace"][0], "engine");

        let (status, body) = handle_open(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/engine/tables/rest_series1"),
        );
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert!(v["metadata-location"]
            .as_str()
            .unwrap()
            .ends_with(".metadata.json"));
        // Inline metadata: a client needs NO second fetch to open the table.
        assert_eq!(v["metadata"]["format-version"], 2);
        assert_eq!(
            v["metadata"]["schemas"][0]["fields"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert!(v["config"].is_object());

        let (status, _) = handle_open(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/engine/tables/nope"),
        );
        assert_eq!(status, "404 Not Found");

        let (status, body_head) = handle_open(
            &mgr,
            &store,
            &req("HEAD", "/v1/namespaces/engine/tables/rest_series1"),
        );
        assert_eq!(status, "200 OK");
        assert!(body_head.is_empty());
    }

    /// NE-033: the authenticated Iceberg LoadTable caller maps its explicit
    /// `as_of=<LSN>` query parameter to the scoped lake-manager contract while
    /// preserving the ordinary current response when the parameter is absent.
    #[test]
    fn authenticated_load_table_as_of_serves_current_historical_and_empty_history() {
        let (mgr, store) = seed();
        // The seeded table has no owner, so an administrator reads it.
        let reader = carrier_for_scopes("asof-admin", "tenant-shared", &["kg:admin"]);
        let current_path = "/v1/namespaces/engine/tables/rest_series1";

        // The existing authenticated LoadTable shape remains the current view.
        let (status, body) = handle(&mgr, &store, &req("GET", current_path), Some(&reader));
        assert_eq!(status, "200 OK");
        let current: serde_json::Value = serde_json::from_str(&body).unwrap();
        let historical_lsn = current["metadata"]["current-snapshot-id"]
            .as_i64()
            .expect("seeded table has a current LSN") as u64;

        // Move the current projection forward, leaving the first committed LSN
        // available as a real historical point.
        let compacted = mgr
            .compact(&store, "engine", "rest_series1")
            .unwrap()
            .expect("seeded table compacts");
        assert!(compacted.lsn > historical_lsn);

        let (status, body) = handle(
            &mgr,
            &store,
            &req("GET", &format!("{current_path}?as_of={historical_lsn}")),
            Some(&reader),
        );
        assert_eq!(status, "200 OK");
        let historical: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            historical["metadata"]["current-snapshot-id"], historical_lsn as i64,
            "as_of must pin the requested committed LSN, not silently serve current"
        );

        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", &format!("{current_path}?as_of=0")),
            Some(&reader),
        );
        assert_eq!(status, "404 Not Found");

        let (status, body) = handle(&mgr, &store, &req("GET", current_path), Some(&reader));
        assert_eq!(status, "200 OK");
        let current_after: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            current_after["metadata"]["current-snapshot-id"], compacted.lsn as i64,
            "an absent as_of parameter keeps current LoadTable behavior"
        );
    }

    /// NE-033: invalid syntax and unavailable LSNs are typed, privacy-safe
    /// denials, while the visibility check runs first so a different owner
    /// receives the same 404 as an actually missing table.
    #[test]
    fn authenticated_load_table_as_of_rejects_invalid_and_hides_cross_owner_history() {
        let (mgr, store) = seed();
        let alice = carrier_for("asof-alice", "tenant-shared");
        let bob = carrier_for("asof-bob", "tenant-shared");
        // The seeded table has no owner, so an administrator reads it.
        let admin = carrier_for_scopes("asof-admin", "tenant-shared", &["kg:admin"]);
        let current_path = "/v1/namespaces/engine/tables/rest_series1";
        let (status, body) = handle(&mgr, &store, &req("GET", current_path), Some(&admin));
        assert_eq!(status, "200 OK");
        let current: serde_json::Value = serde_json::from_str(&body).unwrap();
        let current_lsn = current["metadata"]["current-snapshot-id"]
            .as_i64()
            .expect("seeded table has a current LSN") as u64;

        for unavailable in [current_lsn + 1, u64::MAX] {
            let target = format!("{current_path}?as_of={unavailable}");
            let (status, body) = handle(&mgr, &store, &req("GET", &target), Some(&admin));
            assert_eq!(status, "400 Bad Request");
            let error: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(error["error"]["type"], "InvalidSnapshotException");
            assert!(
                !body.contains(&unavailable.to_string()),
                "invalid LSN detail must not echo into the response: {body}"
            );
        }

        let (status, body) = handle(
            &mgr,
            &store,
            &req("GET", &format!("{current_path}?as_of=not-a-number")),
            Some(&admin),
        );
        assert_eq!(status, "400 Bad Request");
        let error: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(error["error"]["type"], "InvalidAsOfException");

        publish(
            &store,
            &mgr,
            "alice_ns",
            "alice_private",
            Some(alice.owner_scope()),
        );

        let hidden_current = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/alice_private"),
            Some(&bob),
        );
        let hidden_invalid = handle(
            &mgr,
            &store,
            &req(
                "GET",
                "/v1/namespaces/alice_ns/tables/alice_private?as_of=not-a-number",
            ),
            Some(&bob),
        );
        let hidden_overflow = handle(
            &mgr,
            &store,
            &req(
                "GET",
                "/v1/namespaces/alice_ns/tables/alice_private?as_of=18446744073709551615",
            ),
            Some(&bob),
        );
        assert_eq!(hidden_current.0, "404 Not Found");
        assert_eq!(hidden_invalid, hidden_current);
        assert_eq!(hidden_overflow, hidden_current);
    }

    #[test]
    fn as_of_parser_rejects_ambiguous_or_malformed_values() {
        assert_eq!(parse_as_of_lsn("/table"), Ok(None));
        assert_eq!(parse_as_of_lsn("/table?other=1"), Ok(None));
        assert_eq!(parse_as_of_lsn("/table?as_of=0"), Ok(Some(0)));
        assert_eq!(parse_as_of_lsn("/table?as_of=1%32"), Ok(Some(12)));
        assert_eq!(parse_as_of_lsn("/table?as%5Fof=12"), Ok(Some(12)));

        for target in [
            "/table?as_of",
            "/table?as_of=",
            "/table?as_of=-1",
            "/table?as_of=1.0",
            "/table?as_of=%2D1",
            "/table?as_of=1&as_of=2",
            "/table?as_of=18446744073709551616",
        ] {
            assert_eq!(
                parse_as_of_lsn(target),
                Err(()),
                "ambiguous or malformed target must fail closed: {target}"
            );
        }
    }

    // ── W03: CreateTable / DropTable / RenameTable / pagination / multi-level ──

    fn create_table_body(name: &str) -> String {
        json!({
            "name": name,
            "schema": {
                "type": "struct",
                "schema-id": 0,
                "fields": [
                    {"id": 1, "name": "ts", "required": true, "type": "timestamp"},
                    {"id": 2, "name": "value", "required": false, "type": "double"},
                ],
            },
        })
        .to_string()
    }

    /// A table created by the engine (here: directly on the manager, the way
    /// a projection is published) for the REST tests to address.
    fn publish(
        store: &RedbChunkStore,
        mgr: &LakeManager,
        ns: &str,
        name: &str,
        owner: Option<&str>,
    ) {
        let schema = LakeSchema::new(vec![
            LakeField::required("ts", LakeType::Timestamp),
            LakeField::new("value", LakeType::Double),
        ]);
        mgr.create_table(store, ns, name, schema, owner)
            .expect("publish a projection table");
    }

    fn assert_projection_refusal(status: &str, body: &str, table: &str) {
        assert_eq!(status, "405 Method Not Allowed", "got: {body}");
        let v: serde_json::Value = serde_json::from_str(body).unwrap();
        assert_eq!(v["error"]["type"], "ProjectionReadOnlyException");
        assert_eq!(v["error"]["code"], 405);
        assert_eq!(
            v["error"]["message"],
            format!("{}: {table}", medulla_lake::catalog::PROJECTION_READ_ONLY)
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R080.3
    #[test]
    fn every_write_route_is_refused_as_projection_read_only() {
        let (mgr, store) = seed();
        let before = handle_open(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/engine/tables/rest_series1"),
        );
        assert_eq!(before.0, "200 OK");
        let rename = json!({"source": {"namespace": ["engine"], "name": "rest_series1"},
                            "destination": {"namespace": ["engine"], "name": "renamed"}})
        .to_string();
        let commit = json!({ "requirements": [], "updates": [] }).to_string();
        let cases: [(&str, &str, String, &str); 7] = [
            (
                "POST",
                "/v1/namespaces/engine/tables",
                create_table_body("brand_new"),
                "engine.brand_new",
            ),
            ("POST", "/v1/tables/rename", rename, "engine.rest_series1"),
            (
                "POST",
                "/v1/namespaces/engine/tables/rest_series1",
                commit,
                "engine.rest_series1",
            ),
            (
                "DELETE",
                "/v1/namespaces/engine/tables/rest_series1",
                String::new(),
                "engine.rest_series1",
            ),
            (
                "PUT",
                "/v1/namespaces/engine/tables/rest_series1",
                String::new(),
                "./v1/namespaces/engine/tables/rest_series1",
            ),
            (
                "PATCH",
                "/v1/namespaces/engine",
                String::new(),
                "./v1/namespaces/engine",
            ),
            ("POST", "/v1/config", String::new(), "./v1/config"),
        ];
        for (method, target, body, table) in cases {
            let (status, resp) = handle_open(&mgr, &store, &req_body(method, target, &body));
            assert_projection_refusal(status, &resp, table);
        }
        // Nothing was created, renamed, committed or dropped.
        for missing in ["brand_new", "renamed"] {
            let (status, _) = handle_open(
                &mgr,
                &store,
                &req("GET", &format!("/v1/namespaces/engine/tables/{missing}")),
            );
            assert_eq!(status, "404 Not Found");
        }
        let after = handle_open(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/engine/tables/rest_series1"),
        );
        assert_eq!(after.0, "200 OK");
        let (b, a): (Value, Value) = (
            serde_json::from_str(&before.1).unwrap(),
            serde_json::from_str(&after.1).unwrap(),
        );
        assert_eq!(b["metadata"]["snapshots"], a["metadata"]["snapshots"]);
        assert_eq!(b["metadata-location"], a["metadata-location"]);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R080.4
    #[test]
    fn projection_write_returns_405_and_leaves_graph_version() {
        let (mgr, store) = seed();
        let alice = carrier_for("alice", "tenant-shared");
        let bob = carrier_for("bob", "tenant-shared");
        publish(
            &store,
            &mgr,
            "alice_ns",
            "ledger",
            Some(alice.owner_scope()),
        );
        let version = |mgr: &LakeManager| {
            mgr.table_lsn("alice_ns", "ledger", &LakeVisibility::Unfiltered)
                .expect("the table has a snapshot LSN")
        };
        let before = version(&mgr);
        let (status, body) = handle(
            &mgr,
            &store,
            &req_body("POST", "/v1/namespaces/alice_ns/tables/ledger", "{}"),
            Some(&alice),
        );
        assert_projection_refusal(status, &body, "alice_ns.ledger");
        assert_eq!(
            version(&mgr),
            before,
            "a refused commit must not move the version"
        );

        // The visibility check runs first: another owner gets the same 404 a
        // table that does not exist gets, never the 405.
        let hidden = handle(
            &mgr,
            &store,
            &req_body("POST", "/v1/namespaces/alice_ns/tables/ledger", "{}"),
            Some(&bob),
        );
        let absent = handle(
            &mgr,
            &store,
            &req_body("POST", "/v1/namespaces/alice_ns/tables/nope", "{}"),
            Some(&bob),
        );
        assert_eq!(hidden.0, "404 Not Found");
        assert_eq!(hidden, absent);
        assert_eq!(version(&mgr), before);
    }

    #[test]
    fn multi_level_namespace_round_trips_through_unit_separator() {
        let (mgr, store) = seed();
        // `accounting\x1ftax` percent-encoded as ONE path segment.
        publish(&store, &mgr, "accounting\u{1f}tax", "ledger", None);

        let (status, body) =
            handle_open(&mgr, &store, &req("GET", "/v1/namespaces/accounting%1Ftax"));
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["namespace"], json!(["accounting", "tax"]));

        let (status, body) = handle_open(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/accounting%1Ftax/tables"),
        );
        assert_eq!(status, "200 OK");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(
            v["identifiers"][0]["namespace"],
            json!(["accounting", "tax"])
        );
        assert_eq!(v["identifiers"][0]["name"], "ledger");
    }

    #[test]
    fn list_tables_pagination_pages_deterministically_and_terminates() {
        let (mgr, store) = seed();
        for i in 0..5 {
            publish(&store, &mgr, "engine", &format!("paged_{i}"), None);
        }
        // 6 total (5 new + the seeded rest_series1).
        let mut seen = std::collections::HashSet::new();
        let mut page_token: Option<String> = None;
        let mut pages = 0;
        loop {
            let target = match &page_token {
                Some(t) => format!("/v1/namespaces/engine/tables?pageSize=2&pageToken={t}"),
                None => "/v1/namespaces/engine/tables?pageSize=2".to_string(),
            };
            let (status, body) = handle_open(&mgr, &store, &req("GET", &target));
            assert_eq!(status, "200 OK");
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            let ids = v["identifiers"].as_array().unwrap();
            assert!(ids.len() <= 2, "page-size=2 must never return more than 2");
            for id in ids {
                seen.insert(id["name"].as_str().unwrap().to_string());
            }
            pages += 1;
            assert!(pages <= 10, "pagination did not terminate");
            match v.get("next-page-token").and_then(Value::as_str) {
                Some(t) => page_token = Some(t.to_string()),
                None => break,
            }
        }
        assert_eq!(
            seen.len(),
            6,
            "every table must be seen exactly once across pages"
        );
    }

    // ── W04: tenant/RLS projection — the disjoint-catalog proof ─────────────────

    /// A carrier with BOTH `kg:read` and `kg:write` (NE-048 finding: before this
    /// lane's scope gate existed, EVERY caller of this helper implicitly
    /// exercised a read-only carrier — `verified_for_test_in_tenant`'s fixed
    /// `kg:read`-only default — because the surface under test never looked at
    /// scope at all, so it didn't matter. That was itself an instance of the bug
    /// this lane fixes: it happened to still pass CreateTable/DropTable/etc.
    /// only because those operations weren't scope-gated yet. These call sites
    /// test tenant/ownership isolation and audit behavior, not scope
    /// enforcement, so they now request a full grant explicitly rather than
    /// relying on that gap. Dedicated scope-enforcement coverage lives in the
    /// "NE-048: per-operation scope enforcement" section below, using
    /// [`carrier_for_scopes`].
    fn carrier_for(agent: &str, tenant: &str) -> CarrierAuthority {
        carrier_for_scopes(agent, tenant, &["kg:read", "kg:write"])
    }

    fn carrier_for_scopes(agent: &str, tenant: &str, scopes: &[&str]) -> CarrierAuthority {
        CarrierAuthority::from_verified(
            &medulla_server_request_identity::authority_context::VerifiedRequestContext::verified_for_test_with_scopes(
                agent, tenant, scopes,
            ),
        )
        .unwrap()
    }

    /// GOC-75-W04's own acceptance bar: two callers see DISJOINT catalogs from the
    /// SAME endpoint. Proven at owner-scope granularity (see [`super::super::
    /// LakeVisibility`]'s docs for why: `MEDULLA_TENANT` is single-valued
    /// per deployment and already enforced at carrier-minting time by W01/W02, so
    /// within one deployment "two tenants" is necessarily "two distinct verified
    /// principals" — this test uses two agents in the SAME `MEDULLA_TENANT`
    /// to isolate exactly the NEW behavior this lane adds).
    #[test]
    fn two_owners_see_disjoint_namespace_and_table_listings() {
        let (mgr, store) = seed();
        let alice = carrier_for("alice", "tenant-shared");
        let bob = carrier_for("bob", "tenant-shared");

        // Alice creates a table in a namespace only she should ever see.
        publish(
            &store,
            &mgr,
            "alice_ns",
            "alice_secret",
            Some(alice.owner_scope()),
        );
        // Bob creates his own, disjoint namespace/table.
        publish(
            &store,
            &mgr,
            "bob_ns",
            "bob_secret",
            Some(bob.owner_scope()),
        );

        // 1) Namespace listing: Alice sees her own namespace, NEVER Bob's.
        let (_, body) = handle(&mgr, &store, &req("GET", "/v1/namespaces"), Some(&alice));
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        let ns_names: Vec<String> = v["namespaces"]
            .as_array()
            .unwrap()
            .iter()
            .map(|n| n[0].as_str().unwrap().to_string())
            .collect();
        assert!(ns_names.contains(&"alice_ns".to_string()));
        assert!(
            !ns_names.contains(&"bob_ns".to_string()),
            "cross-tenant leak: alice's namespace listing contains bob's namespace: {ns_names:?}"
        );

        // 2) Table listing: Bob's table listing of HIS OWN namespace shows his
        // table; Alice's namespace is invisible to him as a namespace at all.
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns"),
            Some(&bob),
        );
        assert_eq!(
            status, "404 Not Found",
            "cross-tenant leak: bob can see alice's namespace exists (via a non-404)"
        );

        // 3) LoadTable: Bob cannot load Alice's table by name even if he somehow
        // knew it existed — no distinguishing 403, the SAME 404 a nonexistent
        // table gets (no existence oracle via status code).
        let (status_bob, body_bob) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/alice_secret"),
            Some(&bob),
        );
        let (status_nonexistent, body_nonexistent) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/truly_does_not_exist"),
            Some(&bob),
        );
        assert_eq!(status_bob, "404 Not Found");
        assert_eq!(
            status_bob, status_nonexistent,
            "cross-tenant leak: a real-but-invisible table must be indistinguishable \
             from a nonexistent one"
        );
        assert_eq!(
            body_bob, body_nonexistent,
            "cross-tenant leak: response body must not differ (no error-message side channel)"
        );

        // 4) Counts don't leak either: Bob's OWN namespace's table listing has
        // exactly his 1 table, not 2.
        let (_, body) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/bob_ns/tables"),
            Some(&bob),
        );
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["identifiers"].as_array().unwrap().len(), 1);

        // 5) Mutation isolation: Bob cannot DROP Alice's table.
        let (status, _) = handle(
            &mgr,
            &store,
            &req("DELETE", "/v1/namespaces/alice_ns/tables/alice_secret"),
            Some(&bob),
        );
        assert_eq!(
            status, "404 Not Found",
            "cross-tenant leak: bob dropped alice's table"
        );
        // Proven still alive for Alice.
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/alice_secret"),
            Some(&alice),
        );
        assert_eq!(
            status, "200 OK",
            "alice's table must be unaffected by bob's denied drop"
        );

        // 6) Positive control: Alice CAN see/load/drop her own table throughout.
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/alice_secret"),
            Some(&alice),
        );
        assert_eq!(status, "200 OK");
    }

    /// The table of a time series has no owner, and the series belongs to one person. For
    /// an ordinary reader it does not exist. The listener admits no token with `kg:admin`, the
    /// one right that would show it.
    // spec: MEDULLA-UNIFIED-DATA-PLANE-R039
    #[test]
    fn a_table_without_an_owner_is_hidden_from_every_ordinary_reader() {
        let (mgr, store) = seed();
        let alice = carrier_for("alice", "tenant-shared");
        let admin = carrier_for_scopes("root", "tenant-shared", &["kg:admin"]);
        let table = "/v1/namespaces/engine/tables/rest_series1";
        let missing = "/v1/namespaces/engine/tables/missing";
        let read = |path: &str, carrier| handle(&mgr, &store, &req("GET", path), Some(carrier));
        assert_eq!(read(table, &admin).0, "200 OK");
        assert_eq!(read(table, &alice), read(missing, &alice));
        assert_eq!(read(table, &alice).0, "404 Not Found");
        let (_, namespaces) = read("/v1/namespaces", &alice);
        assert!(!namespaces.contains("engine"), "{namespaces}");
    }

    // ── W05: audit trail + rate limiting ────────────────────────────────────────

    // spec: MEDULLA-FEDERATED-QUERY-R080.5
    #[test]
    fn refusal_and_read_leave_audit_records() {
        let (mgr, store) = seed();
        let alice = carrier_for("alice", "tenant-shared");
        publish(
            &store,
            &mgr,
            "alice_ns",
            "ledger",
            Some(alice.owner_scope()),
        );
        let (status, _) = handle(
            &mgr,
            &store,
            &req("DELETE", "/v1/namespaces/alice_ns/tables/ledger"),
            Some(&alice),
        );
        assert_eq!(status, "405 Method Not Allowed");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/alice_ns/tables/ledger"),
            Some(&alice),
        );
        assert_eq!(status, "200 OK");
        let lsn = mgr
            .table_lsn("alice_ns", "ledger", &LakeVisibility::Unfiltered)
            .unwrap();
        let events = mgr.recent_audit(10);
        assert!(
            events.iter().any(|e| e["op"] == "ProjectionWriteRefused"
                && e["table"] == "alice_ns.ledger"
                && e["operation"] == "drop_table"
                && e["principal"] == alice.owner_scope()
                && e["outcome"] == "deny"),
            "the refusal must be recorded with table, operation and principal: {events:?}"
        );
        assert!(
            events.iter().any(|e| e["op"] == "LoadTable"
                && e["table"] == "alice_ns.ledger"
                && e["principal"] == alice.owner_scope()
                && e["lsn"] == lsn),
            "a served read must record the snapshot LSN: {events:?}"
        );
    }

    #[test]
    fn a_denied_cross_owner_drop_is_audited_as_a_denial() {
        let (mgr, store) = seed();
        let alice = carrier_for("alice", "tenant-shared");
        let bob = carrier_for("bob", "tenant-shared");
        publish(
            &store,
            &mgr,
            "alice_ns",
            "alice_secret",
            Some(alice.owner_scope()),
        );
        handle(
            &mgr,
            &store,
            &req("DELETE", "/v1/namespaces/alice_ns/tables/alice_secret"),
            Some(&bob),
        );
        let events = mgr.recent_audit(10);
        assert!(
            events
                .iter()
                .any(|e| e["op"] == "drop_table" && e["outcome"] == "deny"),
            "a denied cross-owner drop must be audited as a denial: {events:?}"
        );
    }

    // ── NE-048: per-operation scope enforcement (P0 privilege-escalation fix) ──
    //
    // Before this lane, `handle()` never looked at scope at all — a verified,
    // correctly-tenanted carrier could perform every operation regardless of
    // what its own bearer was actually issued (compounded by
    // `authenticated_iceberg_bearer` also hardcoding both scopes for every
    // bearer, fixed alongside this in `server::auth`). These tests exercise the
    // gate `handle()` now runs directly, independent of the scope-derivation
    // tests in `server::auth`'s `iceberg_bearer_carrier` module.

    #[test]
    fn read_only_carrier_is_denied_every_write_operation() {
        let (mgr, store) = seed();
        let writer = carrier_for_scopes("writer", "tenant-shared", &["kg:read", "kg:write"]);
        let reader = carrier_for_scopes("writer", "tenant-shared", &["kg:read"]);

        // Seed a table with a write-capable carrier so CommitTable/DropTable/
        // RenameTable below have something real to target.
        publish(
            &store,
            &mgr,
            "scoped_ns",
            "scoped_table",
            Some(writer.owner_scope()),
        );

        // CreateTable
        let (status, _) = handle(
            &mgr,
            &store,
            &req_body(
                "POST",
                "/v1/namespaces/scoped_ns/tables",
                &create_table_body("denied_create"),
            ),
            Some(&reader),
        );
        assert_eq!(
            status, "403 Forbidden",
            "kg:read-only must be denied CreateTable"
        );

        // CommitTable
        let (status, _) = handle(
            &mgr,
            &store,
            &req_body("POST", "/v1/namespaces/scoped_ns/tables/scoped_table", "{}"),
            Some(&reader),
        );
        assert_eq!(
            status, "403 Forbidden",
            "kg:read-only must be denied CommitTable"
        );

        // DropTable
        let (status, _) = handle(
            &mgr,
            &store,
            &req("DELETE", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&reader),
        );
        assert_eq!(
            status, "403 Forbidden",
            "kg:read-only must be denied DropTable"
        );

        // RenameTable
        let rename_body = json!({
            "source": {"namespace": ["scoped_ns"], "name": "scoped_table"},
            "destination": {"namespace": ["scoped_ns"], "name": "renamed_table"},
        })
        .to_string();
        let (status, _) = handle(
            &mgr,
            &store,
            &req_body("POST", "/v1/tables/rename", &rename_body),
            Some(&reader),
        );
        assert_eq!(
            status, "403 Forbidden",
            "kg:read-only must be denied RenameTable"
        );

        // The table must be completely unaffected by all four denied attempts.
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&reader),
        );
        assert_eq!(
            status, "200 OK",
            "the table must survive every denied write attempt"
        );
    }

    #[test]
    fn read_only_carrier_is_allowed_every_read_operation() {
        let (mgr, store) = seed();
        let writer = carrier_for_scopes("owner", "tenant-shared", &["kg:read", "kg:write"]);
        let reader = carrier_for_scopes("owner", "tenant-shared", &["kg:read"]);
        publish(
            &store,
            &mgr,
            "scoped_ns",
            "scoped_table",
            Some(writer.owner_scope()),
        );

        let (status, _) = handle(&mgr, &store, &req("GET", "/v1/config"), Some(&reader));
        assert_eq!(status, "200 OK");
        let (status, _) = handle(&mgr, &store, &req("GET", "/v1/namespaces"), Some(&reader));
        assert_eq!(status, "200 OK");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/scoped_ns"),
            Some(&reader),
        );
        assert_eq!(status, "200 OK");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/scoped_ns/tables"),
            Some(&reader),
        );
        assert_eq!(status, "200 OK");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&reader),
        );
        assert_eq!(status, "200 OK");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("HEAD", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&reader),
        );
        assert_eq!(status, "200 OK");
    }

    #[test]
    fn write_only_carrier_is_denied_reads_least_privilege_is_symmetric() {
        // Completes the mapping proof: a kg:write-only carrier must not
        // silently also receive kg:read. Not the headline escalation this
        // lane fixes, but proof `operation_scope`/`scope_authorized` really
        // project per-operation minimum scope rather than just special-casing
        // "deny writes for read-only".
        let (mgr, store) = seed();
        let writer_only = carrier_for_scopes("writer-only", "tenant-shared", &["kg:write"]);
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces"),
            Some(&writer_only),
        );
        assert_eq!(
            status, "403 Forbidden",
            "kg:write-only must be denied a read operation"
        );
    }

    #[test]
    fn both_scopes_carrier_reads_and_is_refused_projection_writes() {
        let (mgr, store) = seed();
        let full = carrier_for_scopes("full", "tenant-shared", &["kg:read", "kg:write"]);
        publish(
            &store,
            &mgr,
            "scoped_ns",
            "scoped_table",
            Some(full.owner_scope()),
        );
        let (status, _) = handle(
            &mgr,
            &store,
            &req("GET", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&full),
        );
        assert_eq!(status, "200 OK");
        let (status, _) = handle(
            &mgr,
            &store,
            &req("DELETE", "/v1/namespaces/scoped_ns/tables/scoped_table"),
            Some(&full),
        );
        assert_eq!(status, "405 Method Not Allowed");
    }

    #[test]
    fn insufficient_scope_denial_is_audited() {
        let (mgr, store) = seed();
        let reader = carrier_for_scopes("auditee", "tenant-shared", &["kg:read"]);
        let (status, _) = handle(
            &mgr,
            &store,
            &req_body(
                "POST",
                "/v1/namespaces/scoped_ns/tables",
                &create_table_body("denied"),
            ),
            Some(&reader),
        );
        assert_eq!(status, "403 Forbidden");
        let events = mgr.recent_audit(10);
        assert!(
            events
                .iter()
                .any(|e| e["op"] == "InsufficientScope" && e["outcome"] == "deny"),
            "an insufficient-scope denial must be audited: {events:?}"
        );
    }

    #[test]
    fn rate_limiter_admits_up_to_capacity_then_sheds() {
        let limiter = RateLimiter::new(3.0);
        assert!(limiter.try_admit("1.2.3.4"));
        assert!(limiter.try_admit("1.2.3.4"));
        assert!(limiter.try_admit("1.2.3.4"));
        // known-bad: a 4th request within the same instant, with no refill time
        // elapsed, must be shed rather than silently admitted.
        assert!(
            !limiter.try_admit("1.2.3.4"),
            "a caller over its bucket capacity must be rate-limited"
        );
        // A DIFFERENT key has its own, untouched bucket.
        assert!(limiter.try_admit("5.6.7.8"));
    }

    /// End-to-end over the REAL listener + a raw `TcpStream` — literal Iceberg-REST
    /// request shapes (method/path/media type) a standard client (PyIceberg/Spark/
    /// Trino) issues, exercised without adding a client SDK dependency.
    #[tokio::test]
    async fn http_listener_serves_config_namespaces_and_load_table() {
        let (mgr, store) = seed();
        let lake = Arc::new(mgr);
        let store: Arc<dyn ChunkStore> = Arc::new(store);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(serve(listener, lake, store));

        async fn get(addr: std::net::SocketAddr, path: &str) -> (String, String) {
            let mut sock = tokio::net::TcpStream::connect(addr).await.unwrap();
            let req = format!("GET {path} HTTP/1.1\r\nHost: x\r\naccept: application/json\r\n\r\n");
            sock.write_all(req.as_bytes()).await.unwrap();
            let mut resp = Vec::new();
            sock.read_to_end(&mut resp).await.unwrap();
            let text = String::from_utf8_lossy(&resp).to_string();
            let status = text.lines().next().unwrap_or("").to_string();
            let body = text.split("\r\n\r\n").nth(1).unwrap_or("").to_string();
            (status, body)
        }

        let (status, body) = get(addr, "/v1/config").await;
        assert!(status.contains("200"), "got: {status}");
        assert!(body.contains("defaults"));

        let (status, body) = get(addr, "/v1/namespaces").await;
        assert!(status.contains("200"));
        assert!(body.contains("engine"));

        let (status, body) = get(addr, "/v1/namespaces/engine/tables/rest_series1").await;
        assert!(status.contains("200"), "got: {status}");
        let v: serde_json::Value =
            serde_json::from_str(&body).expect("valid JSON LoadTableResponse");
        assert!(v["metadata"]["current-snapshot-id"].is_number());
    }

    // ── OAuth2 bearer verification (BUG-222) ────────────────────────────
    //
    // `verify_bearer` is the pure (header-parsing + RSA/JWKS) half of the
    // carrier gate; the tenant-match decision it feeds into
    // (`crate::auth::mint_iceberg_carrier`) has its own dedicated
    // test coverage in `server::auth`'s `iceberg_bearer_carrier` module. The
    // The full wire-level acceptance matrix (authenticated plus missing,
    // expired, cross-tenant and insufficient-scope denials) is proven
    // end-to-end against the real compiled server binary by
    // `tests/test_lake_iceberg_delta_parity.py`.
    mod bearer_verification {
        use super::*;
        use jsonwebtoken::{encode, Algorithm as JwtAlgorithm, DecodingKey, EncodingKey, Header};

        // Fixture RSA-2048 keypair generated solely for this test suite
        // (`openssl genrsa`), reused nowhere else — not a production key.
        // Mirrors `crate::oidc`'s own test fixture exactly.
        const TEST_RSA_PRIVATE_KEY_PKCS1_DER_HEX: &str = "308204a30201000282010100be4725fd791744d873c4c82cc04ba74db85707a72581e4773e3f9041531b15ea57dcccda092adecbfa818521f10de4f849de2f6b359a20ad4eeec7da6aa550baf49a8f471089348b5c677a4c3d9b7f027395d3a08fa87345e4f842d3f5e6d9846f139883cb9ed94e1a868f85a741a5cb1262beaa4b395c6f9bc82fc46e65267cd50d7d752d2194b69a03ca41f3c135a9862f48d7697f74e8da8dca840cdf4f2cda9addc48ea6445574ffbc79f23144a520ba9aaa3ea8b549c25a89188a869a8ee7f05a096a66bfa4f49d4b5900f49579e88da8c25da9baea53f93cb69e744e5d80b55a41e0de41449bb437b53b57f6ef179eae0b3815a20b1df65fbdf28fc3b7020301000102820100019495093241f2381b5b62ba3f17f71a1b2785e5bfd700af1e323da027f0e2a6b6a21bdacd16b1110aa746becdc21573c67bf4f2dead700b60761fecd2d3f0040d820c7744f8e419d58e4fcd65a443fd7638f95aad0c1e20fcd23463e44d4d8ddf0a4fa0509c4f7bbeebfd31d95374981232b06e0e5539f7a75895fa50b1c061bcb1816d44e1c9155192cc37707747c6abf0af131a3b7d94a774fdc8a491d949ca0049b5845aca493b71352800d31d6f8d4e6beb352571f1586e9c9184a7a691cc556e53953ac5fc7995fed28d0fd92918b2dac30a4892595f70083f18d42a8768bb76077625bc917b347a8c3ec245db23f0eaaebeff571a7141891df5aa380102818100f6cae082d13337d73a723d4672f5a8b7113dfc820251e05380a672055c27dbab82c044f73fdb5d1a3fce5894fda55e57372fcf5f2704ee0ae927fd73c0e80eead6832d5a5938c3c63e69cab78d53e15b535d8a724e93eadf2d9ad45ce6bd2ae3653d087583fd0c7c8e9dac3c33c1f5bc651a2f69f898c379cc3722a85a163c0102818100c5607fbcc1a5a3ae9fa1a3c2469c17dd6d402515ecc724957d7fec575517254acf1dfc70c915390d8f489fae188c17372548603d442b06ad8195c74f8ee8bf51cfa22a2b4740d9e43e35d1942e4e4be545baf43127910c1c7e983f0f5ff5852f85311a56dc8d27fb1b5f669b0f7e83971f99ada964c1f4c6233299a84666dfb702818100d4186938a417d37eca4111be30e044fe07f870c13ec324fa3e8f4d60a3e1b15d46027d82cc4377512ed2e4b82f00e702277094549f51124f18300117710b3e7ebe9a7fe8acd3271581e02392fa07c39e5c1800fad9e32fb05c1e3b32182f2ce3bec6e4353298d0195febcbf0f53e553572e23d2b62b5cf1126db9f9275d1b40102818001a2a60c4b527303bc60db797d9a477c572e63e045a0f4c5a44f8e06bf36bce15ccbf3ce7f6c0497ff2aebdfc6664abef339214b00a8969a936b49467879a734275341a43027f26638b9bb6dcde06a32911c566f9dd34ed5619b23529e49eb7b944feed6ef66e000ed9e21bc81295c2fc15c459b14b1a2b48d901ac3d129830b0281807b5d9e95bf0e2892ff7ee7251fa14bec34d00c031d216c0f06dfa698407ec750e3d357e800907812a61d90281ce93320ad4a50d33364429710f249b87bc925ba89c5f675ed99229d09399943934811b25f4bac5a6cba9303dcd82ccbd31216092e1b9fe5ab1921188bd3e96256c692602be876e09c919c04735638b19646a658";
        const TEST_RSA_MODULUS_HEX: &str = "BE4725FD791744D873C4C82CC04BA74DB85707A72581E4773E3F9041531B15EA57DCCCDA092ADECBFA818521F10DE4F849DE2F6B359A20AD4EEEC7DA6AA550BAF49A8F471089348B5C677A4C3D9B7F027395D3A08FA87345E4F842D3F5E6D9846F139883CB9ED94E1A868F85A741A5CB1262BEAA4B395C6F9BC82FC46E65267CD50D7D752D2194B69A03CA41F3C135A9862F48D7697F74E8DA8DCA840CDF4F2CDA9ADDC48EA6445574FFBC79F23144A520BA9AAA3EA8B549C25A89188A869A8EE7F05A096A66BFA4F49D4B5900F49579E88DA8C25DA9BAEA53F93CB69E744E5D80B55A41E0DE41449BB437B53B57F6EF179EAE0B3815A20B1DF65FBDF28FC3B7";
        const TEST_RSA_EXPONENT_HEX: &str = "010001";
        const ISSUER: &str = "https://identity.example.test/realms/eg";
        const AUDIENCE: &str = "medulla";
        const KID: &str = "iceberg-rest-test-kid";

        fn now_secs() -> u64 {
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        }

        fn credential() -> IcebergCredential {
            let mut keys = HashMap::new();
            let n = hex::decode(TEST_RSA_MODULUS_HEX).unwrap();
            let e = hex::decode(TEST_RSA_EXPONENT_HEX).unwrap();
            keys.insert(
                KID.to_string(),
                DecodingKey::from_rsa_raw_components(&n, &e),
            );
            IcebergCredential {
                validator: JwtValidator::from_parts(ISSUER, AUDIENCE, keys),
                server: Arc::new(
                    medulla_server_request_identity::server_context::ServerContext::fixture(),
                ),
            }
        }

        /// Sign a bearer carrying BOTH Iceberg scopes.
        ///
        /// These fixtures previously minted a token with **no `scope` claim at
        /// all**, which was harmless only while `authenticated_iceberg_bearer`
        /// hardcoded `kg:read`+`kg:write` for every correctly-tenanted bearer.
        /// Now that scope is derived from the claim and an absent claim denies
        /// (NE-048), a scope-less fixture would make every test below fail for
        /// the wrong reason. Tests here vary TENANT and signature validity, so
        /// the scope claim is held constant and valid; scope behaviour itself is
        /// covered by the dedicated `carrier_for_scopes` tests.
        fn sign(sub: &str, tenant: &str, exp_offset_secs: i64) -> String {
            sign_with_scope(sub, tenant, exp_offset_secs, "kg:read kg:write")
        }

        fn sign_with_scope(sub: &str, tenant: &str, exp_offset_secs: i64, scope: &str) -> String {
            let mut header = Header::new(JwtAlgorithm::RS256);
            header.kid = Some(KID.to_string());
            let der = hex::decode(TEST_RSA_PRIVATE_KEY_PKCS1_DER_HEX).unwrap();
            let exp = (now_secs() as i64 + exp_offset_secs) as u64;
            let claims = serde_json::json!({
                "sub": sub,
                "iss": ISSUER,
                "aud": AUDIENCE,
                "exp": exp,
                "tenant_id": tenant,
                "scope": scope,
            });
            encode(&header, &claims, &EncodingKey::from_rsa_der(&der)).unwrap()
        }

        /// A verified, correctly-tenanted bearer with NO scope claim must still
        /// mint nothing — the fail-closed half of NE-048, pinned here so the
        /// `sign` default above can never quietly become the only path tested.
        #[test]
        fn verified_bearer_without_a_scope_claim_mints_no_carrier() {
            let credential = credential();
            let token = sign_with_scope("agent:reader", "tenant-shared", 300, "");
            let verified = verify_bearer(Some(&credential), &headers_with_bearer(&token));
            let minted = verified.as_ref().and_then(|v| {
                medulla_server_authentication::auth::mint_iceberg_carrier(
                    &medulla_server_request_identity::server_context::ServerContext::fixture(),
                    Some(v),
                )
            });
            assert!(
                minted.is_none(),
                "a bearer with an empty scope claim must not mint a carrier"
            );
        }

        fn headers_with_bearer(token: &str) -> HashMap<String, String> {
            let mut headers = HashMap::new();
            headers.insert("authorization".to_string(), format!("Bearer {token}"));
            headers
        }

        #[test]
        fn no_authorization_header_verifies_nothing() {
            let credential = credential();
            assert!(verify_bearer(Some(&credential), &HashMap::new()).is_none());
        }

        #[test]
        fn no_credential_configured_verifies_nothing_even_with_a_header() {
            let token = sign("agent:reader", "tenant-shared", 300);
            assert!(verify_bearer(None, &headers_with_bearer(&token)).is_none());
        }

        #[test]
        fn malformed_authorization_header_verifies_nothing() {
            let credential = credential();
            let mut headers = HashMap::new();
            headers.insert(
                "authorization".to_string(),
                "Basic dXNlcjpwYXNz".to_string(),
            );
            assert!(verify_bearer(Some(&credential), &headers).is_none());
        }

        #[test]
        fn valid_bearer_verifies_and_projects_subject_and_tenant() {
            let credential = credential();
            let token = sign("agent:reader", "tenant-shared", 300);
            let verified = verify_bearer(Some(&credential), &headers_with_bearer(&token))
                .expect("a validly-signed, unexpired, matching-issuer/audience bearer verifies");
            assert_eq!(verified.subject, "agent:reader");
            assert_eq!(verified.tenant.as_deref(), Some("tenant-shared"));
        }

        #[test]
        fn tampered_bearer_fails_verification() {
            let credential = credential();
            let mut token = sign("agent:reader", "tenant-shared", 300);
            token.push('x'); // corrupt the signature segment
            assert!(verify_bearer(Some(&credential), &headers_with_bearer(&token)).is_none());
        }

        #[test]
        fn expired_bearer_fails_verification() {
            let credential = credential();
            let token = sign("agent:reader", "tenant-shared", -3600);
            assert!(verify_bearer(Some(&credential), &headers_with_bearer(&token)).is_none());
        }

        /// End-to-end proof that a verified, correctly-scoped bearer mints an
        /// ALLOWED carrier while a verified bearer for a DIFFERENT tenant does
        /// not (BUG-222's own acceptance bar), chaining `verify_bearer`
        /// straight into `crate::auth::mint_iceberg_carrier` exactly
        /// as `resolve_carrier` does.
        #[test]
        fn verified_claims_feed_the_tenant_gate_correctly() {
            let credential = credential();
            let matching = sign("agent:reader", "tenant-shared", 300);
            let verified_matching =
                verify_bearer(Some(&credential), &headers_with_bearer(&matching)).unwrap();
            assert!(medulla_server_authentication::auth::mint_iceberg_carrier(
                &medulla_server_request_identity::server_context::ServerContext::fixture(),
                Some(&verified_matching)
            )
            .is_some());

            let other_tenant = sign("agent:reader", "tenant-other", 300);
            let verified_other =
                verify_bearer(Some(&credential), &headers_with_bearer(&other_tenant)).unwrap();
            assert!(medulla_server_authentication::auth::mint_iceberg_carrier(
                &medulla_server_request_identity::server_context::ServerContext::fixture(),
                Some(&verified_other)
            )
            .is_none());
        }

        /// W03: `/v1/oauth/tokens` gives an already-verifying bearer the SAME
        /// pass/fail outcome as presenting it directly — the lane's own design
        /// note ("identical authentication semantics").
        #[test]
        fn oauth_token_endpoint_echoes_a_verifying_bearer_and_rejects_a_bad_one() {
            let credential = credential();
            let token = sign("agent:reader", "tenant-shared", 300);
            let req = HttpMessage {
                method: "POST".to_string(),
                target: "/v1/oauth/tokens".to_string(),
                version: "HTTP/1.1".to_string(),
                headers: HashMap::new(),
                body: format!("grant_type=client_credentials&client_id=x&client_secret={token}")
                    .into_bytes(),
            };
            let (status, body) = handle_oauth_token(Some(&credential), &req);
            assert_eq!(status, "200 OK", "got: {body}");
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["access_token"], token);
            assert_eq!(v["token_type"], "bearer");

            // known-bad: a token for a mismatched tenant is denied, not echoed.
            let other_tenant = sign("agent:reader", "tenant-other", 300);
            let bad_req = HttpMessage {
                method: "POST".to_string(),
                target: "/v1/oauth/tokens".to_string(),
                version: "HTTP/1.1".to_string(),
                headers: HashMap::new(),
                body: format!(
                    "grant_type=client_credentials&client_id=x&client_secret={other_tenant}"
                )
                .into_bytes(),
            };
            let (status, body) = handle_oauth_token(Some(&credential), &bad_req);
            assert_eq!(status, "401 Unauthorized", "got: {body}");
            let v: serde_json::Value = serde_json::from_str(&body).unwrap();
            assert_eq!(v["error"], "invalid_client");

            // known-bad: no credential configured at all is fail-closed, never a
            // 200 with a fabricated token.
            let (status, _) = handle_oauth_token(None, &req);
            assert_eq!(status, "401 Unauthorized");

            // known-bad: missing grant_type is a typed 400.
            let no_grant = HttpMessage {
                method: "POST".to_string(),
                target: "/v1/oauth/tokens".to_string(),
                version: "HTTP/1.1".to_string(),
                headers: HashMap::new(),
                body: format!("client_secret={token}").into_bytes(),
            };
            let (status, _) = handle_oauth_token(Some(&credential), &no_grant);
            assert_eq!(status, "400 Bad Request");
        }
    }
}
