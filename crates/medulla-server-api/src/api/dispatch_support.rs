//! Helpers and types moved down from the server dispatch layer.

/// How many threads one piece of work may use: the cores the engine may use on this host or in
/// this container, less the reserve.
pub fn reserved_cpus() -> usize {
    medulla_resource::detect_capacity().reserved_cpus().max(1)
}

/// Return freed memory to the system when the process holds more of it than the knobs
/// `memory.give_back_bytes` and `memory.give_back_percent` allow (MEDULLA-DURABLE-KERNEL-R086.15).
/// Asked where a large piece of work ends and in a sweep. The step runs on a blocking thread, and
/// nobody has to wait for it.
pub fn give_back_freed_memory() -> tokio::task::JoinHandle<()> {
    let knobs = medulla_server_api_knob_config::knob_config::knobs();
    give_back_above(medulla_observe::memory::Limit {
        bytes: knobs.memory_give_back_bytes,
        percent: knobs.memory_give_back_percent,
    })
}

/// Return what an import freed: it is asked for by one large piece of work, so all but a small
/// rest goes back, whatever the process may hold otherwise (MEDULLA-DURABLE-KERNEL-R086.15).
pub fn give_back_after_import() -> tokio::task::JoinHandle<()> {
    give_back_above(medulla_observe::memory::Limit {
        bytes: 64 * 1024 * 1024,
        percent: 0,
    })
}

/// The same between two parts of an import. The caller is on a blocking thread, and 256 MiB of
/// freed memory are enough: the next part uses some of it.
pub fn give_back_between_parts() {
    give_back_now(medulla_observe::memory::Limit {
        bytes: 256 * 1024 * 1024,
        percent: 0,
    });
}

fn give_back_above(limit: medulla_observe::memory::Limit) -> tokio::task::JoinHandle<()> {
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || give_back_now(limit))
}

fn give_back_now(limit: medulla_observe::memory::Limit) {
    let Some(look) = medulla_observe::give_back().when_due(limit) else {
        return;
    };
    medulla_kernel::metrics::process().set_memory_held_free(look.now.held());
    let Some(given) = look.given else {
        return;
    };
    medulla_kernel::metrics::process().loop_tick("memory_give_back", given.took.as_secs_f64());
    tracing::info!(
        resident_before = given.before.resident,
        in_use_before = given.before.in_use,
        resident_after = given.after.resident,
        took_ms = given.took.as_millis() as u64,
        "gave memory that was free back to the system"
    );
}

/// Run blocking store work off the async runtime; a task that panics or is
/// cancelled answers `"<task> task failed: …"`, the work's own error otherwise.
pub async fn blocking_task<T: Send + 'static>(
    task: &str,
    work: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    medulla_kernel::kernel::dispatch_support::spawn_blocking(work)
        .await
        .map_err(|error| format!("{task} task failed: {error}"))?
}

fn loopback_hostname_addr(addr: &str) -> bool {
    addr.rsplit_once(':')
        .map(|(host, port)| {
            host.trim_matches(|character| character == '[' || character == ']')
                .eq_ignore_ascii_case("localhost")
                && !port.is_empty()
                && port.chars().all(|character| character.is_ascii_digit())
        })
        .unwrap_or(false)
}

fn direct_wire_addr_is_loopback(addr: &str) -> bool {
    addr.parse::<std::net::SocketAddr>()
        .map(|socket| socket.ip().is_loopback())
        .unwrap_or_else(|_| loopback_hostname_addr(addr))
}

/// Validate a plaintext database-compatibility listener before it binds.
///
/// PGWire, MySQL, MSSQL TDS, Bolt, AMQP, MQTT and STOMP do not terminate TLS themselves. Their direct
/// listeners therefore remain loopback-only even when the broader auxiliary
/// two-key ingress exception is enabled. A routable deployment terminates TLS
/// (preferably mTLS) in an identity-aware sidecar/gateway and connects that
/// gateway to this loopback backend. The protocol login must be
/// cryptographically verified before its principal becomes an engine ACL actor;
/// there is no anonymous or trust compatibility mode.
pub fn validate_direct_wire_security(
    addr: &str,
    surface: &str,
    verified_identity_binding: bool,
) -> std::io::Result<()> {
    if !direct_wire_addr_is_loopback(addr) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{surface} direct listener is plaintext and must bind loopback; expose it only through an authenticated TLS identity-binding gateway"
            ),
        ));
    }
    if !verified_identity_binding {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            format!(
                "{surface} listener requires cryptographically verified login-to-actor binding"
            ),
        ));
    }
    Ok(())
}

/// Convert a successfully authenticated broker principal into a stable, bounded,
/// non-reversible actor reference before it reaches engine authorization or durable
/// audit state. The same principal maps to the same actor across AMQP/MQTT/STOMP,
/// while the deployment secret prevents offline recovery of low-entropy usernames.
pub fn pseudonymous_broker_actor(secret: &str, principal: &str) -> std::io::Result<String> {
    if secret.is_empty() || principal.is_empty() || principal.len() > 4 * 1024 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "broker identity cannot be pseudonymized",
        ));
    }
    use hmac::Mac as _;
    let mut mac = hmac::Hmac::<sha2::Sha256>::new_from_slice(secret.as_bytes())
        .expect("HMAC accepts any key length");
    mac.update(b"broker-actor:");
    mac.update(principal.as_bytes());
    Ok(format!(
        "broker:actor:hmac-sha256:{}",
        hex::encode(mac.finalize().into_bytes())
    ))
}

/// Refuse an auxiliary listener that is reachable off-host. Auxiliary HTTP and
/// database-wire protocols terminate only on loopback; remote deployments place
/// an authenticated TLS identity-binding gateway in front of that local socket.
pub fn require_loopback_listener(listener: &tokio::net::TcpListener) -> std::io::Result<()> {
    let address = listener.local_addr()?;
    if address.ip().is_loopback() {
        return Ok(());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::PermissionDenied,
        "auxiliary listeners must bind loopback",
    ))
}

/// A temp dir guaranteed unique even across concurrent tests in one process.
///
/// `pid + nanos` is NOT sufficient: two threads can observe the same nanosecond,
/// and redb takes an EXCLUSIVE per-file lock, so the loser fails with
/// `Database already open. Cannot acquire lock.` That is exactly how
/// `medulla_server::lake::rest::tests` began failing once the suite ran on a 64-core
/// host -- more tests in flight at once, so the collision window is actually
/// hit. The monotonic counter removes the race rather than narrowing it.
///
/// Gated on `redb` (not `blob`): every current caller (this module's
/// `test_state`, `medulla_h_ingest::blob::store`, `medulla_server::lake::rest`) needs a durable
/// redb-backed temp dir, and `blob`/`lake` both imply `redb` transitively, so
/// this is the widest feature that still keeps the fn used (never dead code)
/// in every build that calls it.
#[cfg(feature = "redb")]
pub fn unique_temp_dir(prefix: &str) -> std::path::PathBuf {
    use std::sync::atomic::{AtomicU64, Ordering};
    static SEQ: AtomicU64 = AtomicU64::new(0);
    std::env::temp_dir().join(format!(
        "{prefix}-{}-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0),
        SEQ.fetch_add(1, Ordering::Relaxed),
    ))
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

/// Current typed event carried by the signed `ApplyMutation` protocol method.
pub const SPARQL_HTTP_UPDATE_EVENT: &str = "sparql_http_update_v1";

/// Typed event of the signed `ApplyMutation` method that writes one graph from an RDF body
/// in one of the six media types (MEDULLA-FEDERATED-QUERY-R740.3). Its `query` is one JSON
/// object `{media_type, mode, body}` with `mode` `replace` or `merge`; the write commits
/// through the SPARQL update coordinator.
pub const RDF_GRAPH_WRITE_EVENT: &str = "rdf_graph_write";

#[cfg(test)]
mod tests {
    use super::{pseudonymous_broker_actor, validate_direct_wire_security};

    #[test]
    fn nonloopback_direct_wire_is_always_rejected() {
        assert!(validate_direct_wire_security("0.0.0.0:5433", "pgwire", true).is_err());
        assert!(validate_direct_wire_security("192.0.2.10:3306", "mysql-wire", true).is_err());
    }

    #[test]
    fn anonymous_loopback_wire_is_rejected_in_every_profile() {
        assert!(validate_direct_wire_security("127.0.0.1:5433", "pgwire", false).is_err());
        assert!(validate_direct_wire_security("localhost:7687", "bolt-wire", false).is_err());
    }

    #[test]
    fn verified_loopback_wire_is_accepted() {
        assert!(validate_direct_wire_security("[::1]:5433", "pgwire", true).is_ok());
        assert!(validate_direct_wire_security("127.0.0.1:7687", "bolt-wire", true).is_ok());
    }

    #[test]
    fn broker_actor_reference_is_stable_opaque_and_secret_bound() {
        let actor = pseudonymous_broker_actor("secret", "human-readable-name").unwrap();
        assert_eq!(
            actor,
            pseudonymous_broker_actor("secret", "human-readable-name").unwrap()
        );
        assert!(!actor.contains("human-readable-name"));
        assert_ne!(
            actor,
            pseudonymous_broker_actor("other", "human-readable-name").unwrap()
        );
        assert!(pseudonymous_broker_actor("", "principal").is_err());
    }
}
