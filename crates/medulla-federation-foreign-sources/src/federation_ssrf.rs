//! The ONE outbound-destination gate for federation (CONCEPT:MEDULLA-KG.query.query-federation,
//! EH-563 FO-05). Every destination a foreign source dials — an HTTP/JSON URL or an external
//! SQL DSN host — is resolved, vetted against the SSRF-sensitive ranges, and admitted only
//! when public (HTTPS for HTTP) or explicitly allow-listed by exact host / `host:port` /
//! origin in [`HTTP_JSON_FEDERATION_ALLOW_ENV`]. Errors never reflect the destination or its
//! credentials. The SQL gate resolves and vets but cannot pin the address inside the SQL
//! driver (residual resolve-then-connect window, documented in the federation design).

use medulla_attached_source_types::outbound_host;

/// Existing federation SSRF opt-in, shared with the server's peer fan-out. Values are
/// comma-separated exact bare hosts, `host:port` authorities, or origins. Wildcards and
/// suffix matching are deliberately unsupported. A bare host is an explicit opt-in for
/// that exact host on any port, preserving the established server-side configuration.
pub const HTTP_JSON_FEDERATION_ALLOW_ENV: &str = "MEDULLA_FEDERATION_ALLOW";

/// The operator's exact destination opt-ins, resolved once where an engine is composed and
/// carried as declared configuration. The default is empty: every internal destination is
/// refused. A test supplies its own list; nothing reads the process environment per call.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OutboundAllow {
    entries: std::sync::Arc<[String]>,
    /// The verified tenant whose sources are read; without one no credential is used.
    tenant_scope: Option<std::sync::Arc<str>>,
}

impl OutboundAllow {
    /// The list of exact entries (bare hosts, `host:port` authorities or origins).
    pub fn from_entries<I, S>(entries: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        Self {
            entries: entries.into_iter().take(1024).map(Into::into).collect(),
            tenant_scope: None,
        }
    }

    /// The same destinations for the sources of the verified tenant `tenant_scope`, which may use
    /// the credentials the operator gave it (MEDULLA-FEDERATED-QUERY-R043.4).
    pub fn for_tenant(&self, tenant_scope: &str) -> Self {
        Self {
            entries: self.entries.clone(),
            tenant_scope: Some(tenant_scope.into()),
        }
    }

    /// The verified tenant, when the list was made for one.
    pub fn tenant_scope(&self) -> Option<&str> {
        self.tenant_scope.as_deref()
    }

    /// The entries.
    pub fn entries(&self) -> &[String] {
        &self.entries
    }
}

/// The list that admits nothing beyond public HTTPS.
pub fn deny_all() -> &'static OutboundAllow {
    static EMPTY: std::sync::OnceLock<OutboundAllow> = std::sync::OnceLock::new();
    EMPTY.get_or_init(OutboundAllow::default)
}

const MAX_HTTP_JSON_URL_BYTES: usize = 2 * 1024;
const MAX_HTTP_JSON_ADDRESSES: usize = 8;

/// The validated, DNS-pinned transport target. No URL/host is retained here, keeping it
/// out of `Debug`/error paths and reducing the chance that embedded query credentials are
/// reflected by a future caller.
pub struct ValidatedHttpJsonTarget {
    /// Every DNS answer passed the destination gate. Pin this list in the HTTP resolver.
    pub addresses: Vec<std::net::SocketAddr>,
    /// `false` is only possible for an exact-allowlisted internal HTTP target.
    pub https_only: bool,
}

/// Whether the caller requires an explicit destination grant, even for public HTTPS.
#[derive(Debug, Clone, Copy)]
pub enum OutboundAllowPolicy {
    /// Public HTTPS is admitted; sensitive addresses need an exact allowlist entry.
    PublicHttps,
    /// Every destination needs an exact allowlist entry (SPARQL SERVICE).
    ExplicitOnly,
}

/// Parse and validate a federation URL without reflecting it in any error. Public
/// destinations are HTTPS-only. An internal/special-use resolution is accepted only
/// when the exact host, authority, or origin is present in the established federation
/// allowlist. Explicitly allowlisted internal endpoints may use HTTP for a local trusted
/// tunnel/test service; HTTP to a public destination remains forbidden.
pub fn validate_http_json_target(
    url: &str,
    allow: &OutboundAllow,
) -> Result<ValidatedHttpJsonTarget, String> {
    validate_outbound_http_target(url, allow.entries(), OutboundAllowPolicy::PublicHttps)
}

/// The shared destination gate for HTTP/JSON, SPARQL SERVICE, and peer fan-out.
/// Callers must disable implicit proxies and redirects and pin `addresses` in their
/// HTTP client's resolver; validating a URL and then resolving it again is unsafe.
pub fn validate_outbound_http_target(
    url: &str,
    allow: &[String],
    policy: OutboundAllowPolicy,
) -> Result<ValidatedHttpJsonTarget, String> {
    validate_http_json_url_shape(url)?;

    let (is_https, rest) = split_http_scheme(url)?;
    let authority = rest.split(['/', '?']).next().unwrap_or_default();
    if authority.is_empty() || authority.contains('@') || authority.contains('%') {
        return Err("federation: invalid HTTP JSON URL authority".to_string());
    }

    let default_port = if is_https { 443 } else { 80 };
    let (host, port) = parse_http_authority(authority, default_port)?;
    let host = outbound_host::normalize(host)?;
    let allowlisted = target_allowlisted(&host, port, is_https, allow);
    if matches!(policy, OutboundAllowPolicy::ExplicitOnly) && !allowlisted {
        return Err("federation: destination is not allowed".to_string());
    }

    let addresses = resolve_http_json_addresses(&host, port)?;
    check_http_json_ssrf(&addresses, allowlisted, is_https)?;

    Ok(ValidatedHttpJsonTarget {
        addresses,
        https_only: is_https,
    })
}

/// Build a transport from validated addresses without a second DNS lookup.
/// Proxy routing and redirects remain disabled because those targets were not validated.
pub fn pinned_agent(
    target: &ValidatedHttpJsonTarget,
    builder: ureq::config::ConfigBuilder<ureq::typestate::AgentScope>,
) -> ureq::Agent {
    let config = builder
        .proxy(None)
        .https_only(target.https_only)
        .max_redirects(0)
        .build();
    ureq::Agent::with_parts(
        config,
        ureq::unversioned::transport::DefaultConnector::default(),
        PinnedResolver(target.addresses.clone()),
    )
}

#[derive(Debug)]
struct PinnedResolver(Vec<std::net::SocketAddr>);

impl ureq::unversioned::resolver::Resolver for PinnedResolver {
    fn resolve(
        &self,
        _: &ureq::http::Uri,
        _: &ureq::config::Config,
        _: ureq::unversioned::transport::NextTimeout,
    ) -> Result<ureq::unversioned::resolver::ResolvedSocketAddrs, ureq::Error> {
        let mut addresses = self.empty();
        for address in self.0.iter().take(16) {
            addresses.push(*address);
        }
        if addresses.is_empty() {
            return Err(ureq::Error::HostNotFound);
        }
        Ok(addresses)
    }
}

/// Reject a URL with disallowed bytes/shape before any scheme/authority
/// parsing runs.
fn validate_http_json_url_shape(url: &str) -> Result<(), String> {
    if url.is_empty()
        || url.len() > MAX_HTTP_JSON_URL_BYTES
        || url.trim() != url
        || url
            .bytes()
            .any(|byte| byte.is_ascii_control() || byte == b'\\')
        || url.contains('#')
    {
        return Err("federation: invalid HTTP JSON URL".to_string());
    }
    Ok(())
}

/// Split a validated URL into `(is_https, rest-after-scheme)`; any scheme
/// other than `http://`/`https://` is rejected.
fn split_http_scheme(url: &str) -> Result<(bool, &str), String> {
    if let Some(rest) = url.strip_prefix("https://") {
        Ok((true, rest))
    } else if let Some(rest) = url.strip_prefix("http://") {
        Ok((false, rest))
    } else {
        Err("federation: HTTP JSON source requires HTTPS".to_string())
    }
}

/// Resolve `host:port`, bounding and deduplicating the address set.
fn resolve_http_json_addresses(host: &str, port: u16) -> Result<Vec<std::net::SocketAddr>, String> {
    bounded_answer(look_up(host, port)?)
}

/// Ask the host's name service once for the addresses of `host`.
pub(crate) fn look_up(host: &str, port: u16) -> Result<Vec<std::net::SocketAddr>, String> {
    use std::net::ToSocketAddrs;
    Ok((host, port)
        .to_socket_addrs()
        .map_err(|_| "federation: unable to resolve HTTP JSON source".to_string())?
        .take(MAX_HTTP_JSON_ADDRESSES + 1)
        .collect())
}

/// Refuse an empty or oversized answer of the name service; drop its duplicates.
fn bounded_answer(
    mut addresses: Vec<std::net::SocketAddr>,
) -> Result<Vec<std::net::SocketAddr>, String> {
    addresses.sort_unstable();
    addresses.dedup();
    if addresses.is_empty() || addresses.len() > MAX_HTTP_JSON_ADDRESSES {
        return Err("federation: invalid HTTP JSON source resolution".to_string());
    }
    Ok(addresses)
}

/// Enforce the SSRF policy: a sensitive resolved address requires the
/// destination be explicitly allowlisted, and a non-HTTPS source is only
/// ever permitted for an allowlisted sensitive destination.
fn check_http_json_ssrf(
    addresses: &[std::net::SocketAddr],
    allowlisted: bool,
    is_https: bool,
) -> Result<(), String> {
    let has_sensitive_address = addresses
        .iter()
        .any(|address| is_ssrf_sensitive_ip(address.ip()));
    if has_sensitive_address && !allowlisted {
        return Err("federation: HTTP JSON destination is not allowed".to_string());
    }
    if !(is_https || has_sensitive_address && allowlisted) {
        return Err("federation: HTTP JSON source requires HTTPS".to_string());
    }
    Ok(())
}

fn parse_http_authority(authority: &str, default_port: u16) -> Result<(&str, u16), String> {
    if let Some(bracketed) = authority.strip_prefix('[') {
        let close = bracketed
            .find(']')
            .ok_or_else(|| "federation: invalid HTTP JSON URL authority".to_string())?;
        let host = &bracketed[..close];
        let suffix = &bracketed[close + 1..];
        let port = if suffix.is_empty() {
            default_port
        } else {
            let raw_port = suffix
                .strip_prefix(':')
                .ok_or_else(|| "federation: invalid HTTP JSON URL authority".to_string())?;
            parse_http_port(raw_port)?
        };
        if host.parse::<std::net::Ipv6Addr>().is_err() {
            return Err("federation: invalid HTTP JSON URL authority".to_string());
        }
        return Ok((host, port));
    }

    if authority.matches(':').count() > 1 {
        return Err("federation: invalid HTTP JSON URL authority".to_string());
    }
    match authority.rsplit_once(':') {
        Some((host, raw_port)) => Ok((host, parse_http_port(raw_port)?)),
        None => Ok((authority, default_port)),
    }
}

fn parse_http_port(raw: &str) -> Result<u16, String> {
    if raw.is_empty() || !raw.bytes().all(|byte| byte.is_ascii_digit()) {
        return Err("federation: invalid HTTP JSON URL port".to_string());
    }
    raw.parse::<u16>()
        .ok()
        .filter(|port| *port != 0)
        .ok_or_else(|| "federation: invalid HTTP JSON URL port".to_string())
}

/// Exact allowlist matching only: no substrings, suffixes, globs, regexes, or CIDRs.
fn http_json_target_allowlisted(
    host: &str,
    port: u16,
    is_https: bool,
    allow: &OutboundAllow,
) -> bool {
    target_allowlisted(host, port, is_https, allow.entries())
}

fn target_allowlisted(host: &str, port: u16, is_https: bool, allow: &[String]) -> bool {
    let scheme = if is_https { "https" } else { "http" };
    let authority_host = if host.contains(':') {
        format!("[{host}]")
    } else {
        host.to_string()
    };
    let authority = format!("{authority_host}:{port}");
    let origin = format!("{scheme}://{authority}");
    let scheme_host = format!("{scheme}://{authority_host}");
    allow.iter().take(1024).any(|entry| {
        let entry = entry.trim().to_ascii_lowercase();
        entry == host
            || entry == authority_host
            || entry == authority
            || entry == scheme_host
            || entry == origin
    })
}

/// Reject every local/private/link-local/multicast/documentation/transition range that
/// can address a non-public service. Public HTTPS is allowed; an operator must explicitly
/// opt an exact host/origin into this set's exceptions.
fn is_ssrf_sensitive_ip(ip: std::net::IpAddr) -> bool {
    match ip {
        std::net::IpAddr::V4(address) => is_ssrf_sensitive_ipv4(address),
        std::net::IpAddr::V6(address) => is_ssrf_sensitive_ipv6(address),
    }
}

fn is_ssrf_sensitive_ipv4(address: std::net::Ipv4Addr) -> bool {
    is_ssrf_std_range_v4(address) || is_ssrf_custom_range_v4(address)
}

/// The IPv4 ranges the standard library already classifies as non-public.
fn is_ssrf_std_range_v4(address: std::net::Ipv4Addr) -> bool {
    address.is_loopback()
        || address.is_unspecified()
        || address.is_private()
        || address.is_link_local()
        || address.is_multicast()
        || address.is_broadcast()
        || address.is_documentation()
}

/// IPv4 ranges the standard library does NOT classify as non-public but that
/// still can address a non-public/transition service.
fn is_ssrf_custom_range_v4(address: std::net::Ipv4Addr) -> bool {
    let [a, b, c, _] = address.octets();
    is_ssrf_custom_range_v4_reserved(a, b) || is_ssrf_custom_range_v4_special(a, b, c)
}

/// The all-zero, reserved-future-use, and carrier-grade-NAT ranges.
fn is_ssrf_custom_range_v4_reserved(a: u8, b: u8) -> bool {
    a == 0 || a >= 240 || (a == 100 && (64..=127).contains(&b)) // carrier-grade NAT
}

/// The IETF-protocol-assignment, deprecated-6to4-relay, and benchmark ranges.
fn is_ssrf_custom_range_v4_special(a: u8, b: u8, c: u8) -> bool {
    (a == 192 && b == 0 && c == 0) // IETF protocol assignments
        || (a == 192 && b == 88 && c == 99) // deprecated 6to4 relay anycast
        || (a == 198 && (b == 18 || b == 19)) // benchmark networks
}

fn is_ssrf_sensitive_ipv6(address: std::net::Ipv6Addr) -> bool {
    if let Some(mapped) = address.to_ipv4() {
        return is_ssrf_sensitive_ipv4(mapped);
    }
    is_ssrf_std_range_v6(address) || is_ssrf_custom_range_v6(address)
}

/// The IPv6 ranges the standard library already classifies as non-public.
fn is_ssrf_std_range_v6(address: std::net::Ipv6Addr) -> bool {
    address.is_loopback() || address.is_unspecified() || address.is_multicast()
}

/// IPv6 ranges the standard library does NOT classify as non-public but that
/// still can address a non-public/transition/documentation service.
fn is_ssrf_custom_range_v6(address: std::net::Ipv6Addr) -> bool {
    let segments = address.segments();
    is_ssrf_custom_range_v6_local(segments) || is_ssrf_custom_range_v6_transition(segments)
}

/// unique-local / link-local / deprecated site-local / discard-only ranges.
fn is_ssrf_custom_range_v6_local(segments: [u16; 8]) -> bool {
    (segments[0] & 0xfe00) == 0xfc00 // unique-local fc00::/7
        || (segments[0] & 0xffc0) == 0xfe80 // link-local fe80::/10
        || (segments[0] & 0xffc0) == 0xfec0 // deprecated site-local fec0::/10
        || (segments[0] == 0x0100 && segments[1..4] == [0, 0, 0]) // discard-only
}

/// NAT64 / 6to4 / Teredo / documentation / ORCHID transition ranges.
fn is_ssrf_custom_range_v6_transition(segments: [u16; 8]) -> bool {
    (segments[0] == 0x0064 && segments[1] == 0xff9b) // NAT64 translation
        || segments[0] == 0x2002 // 6to4 embeds an IPv4 target
        || (segments[0] == 0x2001 && segments[1] == 0x0000) // Teredo
        || (segments[0] == 0x2001 && segments[1] == 0x0db8) // documentation
        || (segments[0] == 0x2001 && (segments[1] & 0xfff0) == 0x0020) // ORCHID
}

/// Admit a Postgres/MySQL address only when the host and port the driver would dial pass the
/// same gate as an HTTP destination: a public address, or an exact allow-list entry for an
/// internal one. The registration of a source asks this; every read checks again through
/// [`crate::sql_target::SqlTarget`], the one way to a SQL connection.
#[cfg(feature = "federation-sql")]
pub fn check_sql_dsn(dsn: &str, allow: &OutboundAllow) -> Result<(), String> {
    crate::sql_target::SqlTarget::check(dsn, allow).map(|_| ())
}

/// Admit a metastore `host:port` endpoint through the same resolve, sensitive-range and exact
/// allow-list gate as an HTTP destination (MEDULLA-UNIFIED-DATA-PLANE-R038.4.3). An endpoint
/// with no host or a bad port is refused. The answer is the checked addresses: a caller dials
/// these and never resolves the name again.
pub fn check_metastore_endpoint(
    endpoint: &str,
    allow: &OutboundAllow,
) -> Result<Vec<std::net::SocketAddr>, String> {
    const REFUSED: &str = "federation: metastore destination is not allowed";
    let (host, port) = parse_http_authority(endpoint, 9083).map_err(|_| REFUSED.to_string())?;
    let host = outbound_host::normalize(host).map_err(|_| REFUSED.to_string())?;
    let allowlisted = http_json_target_allowlisted(&host, port, true, allow)
        || http_json_target_allowlisted(&host, port, false, allow);
    resolve_http_json_addresses(&host, port)
        .ok()
        .and_then(|addresses| admit_answer(addresses, allowlisted))
        .ok_or_else(|| REFUSED.to_string())
}

/// The whole answer of one name lookup, or nothing: one sensitive address refuses all of it,
/// unless the operator listed the destination.
fn admit_answer(
    addresses: Vec<std::net::SocketAddr>,
    allowlisted: bool,
) -> Option<Vec<std::net::SocketAddr>> {
    let sensitive = addresses.iter().any(|a| is_ssrf_sensitive_ip(a.ip()));
    (allowlisted || !sensitive).then_some(addresses)
}

/// One `host[:port]` of a SQL DSN through the shared sensitive-range + allow-list gate.
/// `lookup` is asked once. The answer is the judged addresses: the caller dials one of these
/// and never resolves the name again.
#[cfg(feature = "federation-sql")]
pub(crate) fn check_sql_host(
    host_port: &str,
    default_port: u16,
    allow: &OutboundAllow,
    lookup: impl FnOnce(&str, u16) -> Result<Vec<std::net::SocketAddr>, String>,
) -> Result<Vec<std::net::SocketAddr>, String> {
    let (host, port) = parse_http_authority(host_port, default_port)?;
    let host = outbound_host::normalize(host)?;
    let allowlisted = http_json_target_allowlisted(&host, port, true, allow)
        || http_json_target_allowlisted(&host, port, false, allow);
    admit_answer(bounded_answer(lookup(&host, port)?)?, allowlisted)
        .ok_or_else(|| "federation: SQL destination is not allowed".to_string())
}

#[cfg(test)]
mod http_json_security_tests {
    #[cfg(feature = "federation-sql")]
    use super::check_sql_dsn;
    use super::{
        is_ssrf_sensitive_ip, parse_http_authority, validate_http_json_target,
        validate_outbound_http_target, OutboundAllow, OutboundAllowPolicy,
    };
    use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

    #[test]
    fn internal_and_transition_addresses_are_sensitive() {
        for address in [
            IpAddr::V4(Ipv4Addr::LOCALHOST),
            IpAddr::V4(Ipv4Addr::new(10, 0, 0, 1)),
            IpAddr::V4(Ipv4Addr::new(100, 64, 0, 1)),
            IpAddr::V6(Ipv6Addr::LOCALHOST),
            "2001:db8::1".parse().unwrap(),
            "64:ff9b::1".parse().unwrap(),
        ] {
            assert!(is_ssrf_sensitive_ip(address));
        }
        assert!(!is_ssrf_sensitive_ip(IpAddr::V4(Ipv4Addr::new(
            93, 184, 216, 34
        ))));
    }

    #[test]
    fn authority_parser_rejects_ambiguous_or_invalid_ports() {
        assert!(parse_http_authority("::1:443", 443).is_err());
        assert!(parse_http_authority("example.invalid:0", 443).is_err());
        assert!(parse_http_authority("[::1]:443", 80).is_ok());
    }

    #[test]
    fn destination_errors_do_not_reflect_url_secrets() {
        let secret = "test-sensitive-token-value"; // sanitizer:ignore
        let error = validate_http_json_target(
            &format!("ftp://example.invalid/?token={secret}"),
            &OutboundAllow::default(),
        )
        .err()
        .expect("unsupported scheme must fail");
        assert!(!error.contains(secret));
        assert!(!error.contains("example.invalid"));
    }

    #[test]
    fn explicit_service_grant_is_exact_and_pins_every_resolution() {
        let allow = vec!["127.0.0.1:7900".to_string()];
        let target = validate_outbound_http_target(
            "http://127.0.0.1:7900/sparql",
            &allow,
            OutboundAllowPolicy::ExplicitOnly,
        )
        .expect("explicit internal endpoint");
        assert!(!target.https_only);
        assert_eq!(target.addresses.len(), 1);
        for endpoint in [
            "http://127.0.0.1:7901/sparql",
            "http://100.64.0.1:7900/sparql",
            "http://[2002::1]:7900/sparql",
        ] {
            assert!(
                validate_outbound_http_target(endpoint, &allow, OutboundAllowPolicy::ExplicitOnly)
                    .is_err(),
                "{endpoint}"
            );
        }
    }

    /// One lookup that answers an allowed and a not allowed address is refused as a whole. A
    /// second lookup cannot differ for a metastore: its client holds these addresses and does
    /// not know the name.
    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn a_mixed_answer_is_refused_as_a_whole() {
        let public = "93.184.216.34:9083".parse().unwrap();
        let internal = "10.255.255.1:9083".parse().unwrap();
        assert_eq!(super::admit_answer(vec![public, internal], false), None);
        assert_eq!(super::admit_answer(vec![public], false), Some(vec![public]));
        assert_eq!(
            super::admit_answer(vec![public, internal], true),
            Some(vec![public, internal])
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn an_empty_injected_list_refuses_every_non_public_destination() {
        let empty = OutboundAllow::default();
        let private = "http://10.255.255.1:8080/data";
        assert!(validate_http_json_target(private, &empty).is_err());
        assert!(validate_http_json_target("http://127.0.0.1:9/", &empty).is_err());
        assert!(super::check_metastore_endpoint("10.255.255.1:9083", &empty).is_err());
        // The same destination opens only when the injected list names it exactly.
        let named = OutboundAllow::from_entries(["10.255.255.1:8080"]);
        assert!(validate_http_json_target(private, &named).is_ok());
        assert!(validate_http_json_target("http://10.255.255.1:8081/", &named).is_err());
        #[cfg(feature = "federation-sql")]
        assert!(check_sql_dsn("postgres://u@10.255.255.1:5432/db", &empty).is_err());
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[cfg(feature = "federation-sql")]
    #[test]
    fn sql_dsn_hosts_are_vetted_like_http_destinations() {
        let allow = OutboundAllow::from_entries(["unused.invalid"]);
        for dsn in [
            "postgres://u:p@127.0.0.1:5432/db", // sanitizer:ignore
            "postgresql://u@[::1]/db",
            "mysql://u@10.1.2.3/db",
            "postgres:///db",
            "postgres://u@db.invalid/db?host=/var/run/postgresql",
            "postgres://u@db.invalid:0/db",
        ] {
            assert!(check_sql_dsn(dsn, &allow).is_err(), "{dsn}");
        }
        let err = check_sql_dsn("postgres://user:hunter2@127.0.0.1/db", &allow).unwrap_err(); // sanitizer:ignore
        assert!(
            !err.contains("hunter2") && !err.contains("127.0.0.1"),
            "{err}"
        );
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[cfg(feature = "federation-sql")]
    #[test]
    fn an_allowlisted_internal_sql_host_is_accepted() {
        let allow = OutboundAllow::from_entries(["127.0.0.1:5432"]);
        assert!(check_sql_dsn("postgres://u@127.0.0.1:5432/db", &allow).is_ok());
        assert!(check_sql_dsn("postgres://u@127.0.0.1:5433/db", &allow).is_err());
    }
}

#[cfg(test)]
#[path = "federation_transport_regressions.rs"]
mod transport_regressions;
