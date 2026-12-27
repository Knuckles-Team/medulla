//! Postgres wire-protocol shim (CONCEPT:AU-KG.query.raw-python) — the FIRST `WireProtocol` adapter
//! (CONCEPT:MEDULLA-KG.compute.subsystems-reference). A thin facade over the engine's internal SQL surface that lets
//! `psql`, BI tools, and ORMs connect and run SQL against a graph.
//!
//! ## What this is (and is NOT)
//! This is a SHIM, not a second SQL engine, and — since MEDULLA-074 — not even a second
//! copy of the query orchestration: the wire-agnostic `classify → dispatch → exec`
//! pipeline, the per-connection session state, and the mixed-store transaction logic
//! all live in [`medulla_server::wire`] ([`WireSession`], the one shared
//! [`WireProtocol`] impl). THIS module is now purely the Postgres-SPECIFIC adapter:
//!   * the TCP listener + `process_socket` framing,
//!   * mandatory SCRAM startup auth (see `auth.rs`),
//!   * the simple + extended (prepared-statement) query protocols, parameter binding,
//!   * the Arrow→OID result encoding and the `COPY … FROM STDIN` wire decoders,
//!
//! all of which sit ON TOP of [`WireSession`] via [`WireProtocol::execute`], turning a
//! wire-neutral [`WireOutcome`] / [`WireError`] into Postgres bytes.
//!
//! A SELECT arriving over the wire is parsed/planned/executed by the SAME DataFusion
//! path `Method::Sql` uses; a write is classified (`medulla_sql::sql::classify`) and routed
//! through the engine's `GraphTxn` write path so it gets `mark_dirty` + durability for
//! free. No SQL grammar, planner, or executor is reimplemented here.
//!
//! ## Protocols supported
//! BOTH Postgres query protocols (CONCEPT:MEDULLA-KG.query.describe):
//!   * **Simple query** (`SimpleQueryHandler`) — a single text query string, one
//!     round-trip. What raw `psql` and `client.simple_query(...)` use.
//!   * **Extended / prepared** (`ExtendedQueryHandler`) — the Parse / Bind /
//!     Describe / Execute / Sync / Close flow with prepared statements, parameter
//!     binding (`$1`, `$2`, …), and portals. This is what psycopg3, asyncpg, JDBC,
//!     sqlx, SQLAlchemy, and `tokio-postgres::prepare`/`query`/`execute` use by
//!     DEFAULT. Both protocols funnel into the SAME [`WireProtocol::execute`] core:
//!     the extended path substitutes bound parameters into the SQL as literals first
//!     (`substitute_params`), then runs the identical classify → read/write path.
//!
//! ## DML / transactions / connected graph / auth / OID mapping
//! Unchanged from KG-2.189/KG-2.198/MEDULLA-020/MEDULLA-045..049/MEDULLA-072/MEDULLA-102/MEDULLA-115 — the
//! behavior now lives in [`medulla_server::wire`]; this adapter only frames it. See the
//! `wire` module header for the mixed-store transaction and durability semantics, and
//! `auth.rs` for the SCRAM identity model (CONCEPT:MEDULLA-KG.query.concept-13).
//!
//! ## Arrow → pg type-OID mapping
//! Result columns are described from the Arrow result schema via
//! `medulla_sql::sql::PgColType`: `Int8 → INT8`, `Float8 → FLOAT8`, `Bool → BOOL`,
//! everything else `TEXT` (JSON-stringified) — so a column is never lossy-dropped.

use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use futures::{stream, Stream};
use tokio::net::TcpListener;
use tokio::sync::RwLock;
use tokio::time::{timeout, Duration};

use medulla_server_api_knob_config::front_door::FrontDoor;

use pgwire::api::auth::StartupHandler;
use pgwire::api::portal::{Format, Portal};
use pgwire::api::query::{ExtendedQueryHandler, SimpleQueryHandler};
use pgwire::api::results::{
    DataRowEncoder, DescribePortalResponse, DescribeStatementResponse, FieldInfo, QueryResponse,
    Response, Tag,
};
use pgwire::api::stmt::{QueryParser, StoredStatement};
use pgwire::api::{ClientInfo, PgWireServerHandlers, Type};
use pgwire::error::{ErrorInfo, PgWireError, PgWireResult};
use pgwire::messages::data::DataRow;

use medulla_sql_lang::{
    sql::classify::CopyFormat, sql::classify::DeleteNodes, sql::classify::InsertNodes,
    sql::classify::StatementKind, sql::classify::UpdateNodes, sql::typed_result::PgColType,
    sql::typed_result::TypedQueryResult,
};
use medulla_tables::{schema::ColumnType, schema::TableSchema};

use medulla_server_api::state::ServerState;
use medulla_wire_core::wire::CopyState;
use medulla_wire_core::wire::WireError;
use medulla_wire_core::wire::WireOutcome;
use medulla_wire_core::wire::WireProtocol;
use medulla_wire_core::wire::WireSession;

mod auth;
mod cancel;
mod message_loop;
mod plan_cache;
mod replication;

pub use auth::{derive_pg_password, password_verifier, PgWireAuthMode, PGWIRE_AUTH_ENV};
pub use plan_cache::plan_cache_hits;
// The TLS stack the pgwire listener itself uses, re-exported so the mTLS wire
// proof (tests/pgwire_roundtrip.rs) can build its client connector on the
// exact same rustls/tokio-rustls -- both sides of the handshake then share
// one TLS implementation. (Re-exported under its own name, never as `tokio`:
// a binding of that name would shadow the tokio crate for this module.)
pub use pgwire::tokio::tokio_rustls;

/// Env var: when set (and the binary is built `--features pgwire`), the pgwire
/// listener binds this address (e.g. `127.0.0.1:5433`). Unset → no listener.
pub const PGWIRE_ADDR_ENV: &str = "MEDULLA_PGWIRE_ADDR";
/// Env var: the default graph a fresh connection runs against when the libpq
/// `database` parameter is not supplied. Defaults to `__commons__`.
pub const PGWIRE_GRAPH_ENV: &str = "MEDULLA_PGWIRE_GRAPH";
/// Env var: PEM certificate chain for the native pgwire TLS listener.
pub const PGWIRE_TLS_CERT_ENV: &str = "MEDULLA_PGWIRE_TLS_CERT";
/// Env var: PEM private key for the native pgwire TLS listener.
pub const PGWIRE_TLS_KEY_ENV: &str = "MEDULLA_PGWIRE_TLS_KEY";
/// Env var: optional PEM CA bundle that makes the native pgwire listener require
/// a client certificate (mTLS).
pub const PGWIRE_TLS_CLIENT_CA_ENV: &str = "MEDULLA_PGWIRE_TLS_CLIENT_CA";

/// Upper bound for each configured PEM input. TLS material is loaded only at
/// listener startup, but it is still deployment-controlled input and must not
/// permit an unbounded allocation on the blocking worker.
const MAX_TLS_PEM_BYTES: u64 = 1024 * 1024;

/// Runtime-only TLS material for the pgwire listener. Certificate contents never
/// enter [`ServerState`] or logs; the PEM bytes are retained only so the SCRAM
/// handler can offer certificate-bound authentication on each fresh connection.
#[derive(Clone, Debug)]
pub struct PgWireTlsConfig {
    /// PEM certificate chain the listener presents.
    pub cert_path: String,
    /// PEM private key for the chain.
    pub key_path: String,
    /// PEM CA bundle; when set, the listener requires a client certificate (mTLS).
    pub client_ca_path: Option<String>,
}

type PgWireTlsMaterial = (pgwire::tokio::TlsAcceptor, Arc<Vec<u8>>);

/// Fully validated startup state for one pgwire listener. The TLS material and
/// authentication secret remain private and this value is intentionally not
/// cloneable, so preparation can be consumed by exactly one listener bind.
pub struct PreparedPgWireListener {
    addr: String,
    auth_mode: PgWireAuthMode,
    auth_secret: String,
    tls_material: Option<PgWireTlsMaterial>,
    mtls: bool,
}

fn read_path_env(name: &str) -> std::io::Result<Option<String>> {
    match std::env::var(name) {
        Ok(value) if value.trim().is_empty() => Err(Error::new(
            ErrorKind::InvalidInput,
            format!("{name} must not be empty when configured"),
        )),
        Ok(value) => Ok(Some(value)),
        Err(std::env::VarError::NotPresent) => Ok(None),
        Err(std::env::VarError::NotUnicode(_)) => Err(Error::new(
            ErrorKind::InvalidInput,
            format!("{name} is not valid UTF-8"),
        )),
    }
}

/// Resolve pgwire-specific TLS paths. A partial certificate/key/client-CA
/// configuration is rejected rather than silently degrading to plaintext.
pub fn resolve_tls_config() -> std::io::Result<Option<(String, String, Option<String>)>> {
    let cert = read_path_env(PGWIRE_TLS_CERT_ENV)?;
    let key = read_path_env(PGWIRE_TLS_KEY_ENV)?;
    let client_ca = read_path_env(PGWIRE_TLS_CLIENT_CA_ENV)?;
    if cert.is_none() && key.is_none() && client_ca.is_none() {
        return Ok(None);
    }
    let cert = cert.ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            format!("{PGWIRE_TLS_CERT_ENV} is required when pgwire TLS is configured"),
        )
    })?;
    let key = key.ok_or_else(|| {
        Error::new(
            ErrorKind::InvalidInput,
            format!("{PGWIRE_TLS_KEY_ENV} is required when pgwire TLS is configured"),
        )
    })?;
    Ok(Some((cert, key, client_ca)))
}

fn tls_config_from_env() -> std::io::Result<Option<PgWireTlsConfig>> {
    Ok(
        resolve_tls_config()?.map(|(cert_path, key_path, client_ca_path)| PgWireTlsConfig {
            cert_path,
            key_path,
            client_ca_path,
        }),
    )
}

fn addr_is_loopback(addr: &str) -> bool {
    addr.parse::<SocketAddr>()
        .map(|socket| socket.ip().is_loopback())
        .unwrap_or_else(|_| {
            addr.rsplit_once(':')
                .map(|(host, port)| {
                    host.trim_matches(|character| character == '[' || character == ']')
                        .eq_ignore_ascii_case("localhost")
                        && !port.is_empty()
                        && port.chars().all(|character| character.is_ascii_digit())
                })
                .unwrap_or(false)
        })
}

/// Resolve the opt-in pgwire listener address. Unlike the other auxiliary
/// listeners, an explicit non-loopback address is allowed only after
/// [`prepare_startup_policy`] proves native TLS is configured. Bare enable
/// tokens and ports retain the loopback-safe defaults.
pub fn resolve_listener_addr(value: Option<&str>, default_addr: &str) -> Option<String> {
    let value = value.map(str::trim).filter(|value| !value.is_empty())?;
    match value.to_ascii_lowercase().as_str() {
        "0" | "off" | "false" | "no" | "disabled" => None,
        "1" | "on" | "true" | "yes" | "enabled" => Some(default_addr.to_owned()),
        _ if value.chars().all(|character| character.is_ascii_digit()) => {
            Some(format!("127.0.0.1:{value}"))
        }
        _ => Some(value.to_owned()),
    }
}

fn validate_startup_policy_with_tls(
    addr: &str,
    auth_secret: &str,
    auth_mode: PgWireAuthMode,
    tls: Option<&PgWireTlsConfig>,
) -> std::io::Result<()> {
    if !auth_mode.verified_identity_binding(auth_secret) {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "pgwire listener requires cryptographically verified login-to-actor binding",
        ));
    }
    if !addr_is_loopback(addr) && tls.is_none() {
        return Err(Error::new(
            ErrorKind::PermissionDenied,
            "non-loopback pgwire requires native TLS; configure certificate and private key",
        ));
    }
    Ok(())
}

struct LoadedPem {
    bytes: Vec<u8>,
    group_or_other_permissions: bool,
}

/// Read one regular, non-symlink PEM input with a hard allocation bound. The
/// open itself refuses a final symlink/reparse point and cannot block on a FIFO;
/// all validation is then performed against that opened descriptor.
fn read_bounded_pem(
    path: &Path,
    unavailable: &'static str,
    invalid: &'static str,
) -> std::io::Result<LoadedPem> {
    let file = open_tls_file(path, unavailable)?;
    let (length, group_or_other_permissions) = inspect_open_tls_file(&file, unavailable)?;
    if length > MAX_TLS_PEM_BYTES {
        return Err(Error::new(ErrorKind::InvalidInput, invalid));
    }

    let mut bytes = Vec::with_capacity(length as usize);
    file.take(MAX_TLS_PEM_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))?;
    if bytes.len() as u64 > MAX_TLS_PEM_BYTES {
        return Err(Error::new(ErrorKind::InvalidInput, invalid));
    }
    Ok(LoadedPem {
        bytes,
        group_or_other_permissions,
    })
}

#[cfg(unix)]
fn inspect_open_tls_file(file: &File, unavailable: &'static str) -> std::io::Result<(u64, bool)> {
    use rustix::fs::{fstat, FileType, Mode};

    let stat = fstat(file).map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(Error::new(ErrorKind::InvalidInput, unavailable));
    }
    let length = u64::try_from(stat.st_size)
        .map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))?;
    let mode = Mode::from_raw_mode(stat.st_mode);
    Ok((length, mode.intersects(Mode::RWXG | Mode::RWXO)))
}

#[cfg(windows)]
fn inspect_open_tls_file(file: &File, unavailable: &'static str) -> std::io::Result<(u64, bool)> {
    use std::os::windows::fs::MetadataExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;

    // Fully qualified calls make explicit that this is handle metadata, not a
    // second path lookup after the no-follow open above.
    let metadata =
        File::metadata(file).map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))?;
    if MetadataExt::file_attributes(&metadata) & FILE_ATTRIBUTE_REPARSE_POINT != 0
        || !std::fs::FileType::is_file(&std::fs::Metadata::file_type(&metadata))
    {
        return Err(Error::new(ErrorKind::InvalidInput, unavailable));
    }
    Ok((std::fs::Metadata::len(&metadata), false))
}

#[cfg(not(any(unix, windows)))]
fn inspect_open_tls_file(_file: &File, unavailable: &'static str) -> std::io::Result<(u64, bool)> {
    Err(Error::new(ErrorKind::InvalidInput, unavailable))
}

#[cfg(unix)]
fn open_tls_file(path: &Path, unavailable: &'static str) -> std::io::Result<File> {
    use rustix::fs::{open, Mode, OFlags};

    let descriptor = open(
        path,
        OFlags::RDONLY | OFlags::CLOEXEC | OFlags::NOFOLLOW | OFlags::NONBLOCK,
        Mode::empty(),
    )
    .map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))?;
    Ok(descriptor.into())
}

#[cfg(windows)]
fn open_tls_file(path: &Path, unavailable: &'static str) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    use windows_sys::Win32::Storage::FileSystem::FILE_FLAG_OPEN_REPARSE_POINT;

    File::options()
        .read(true)
        .custom_flags(FILE_FLAG_OPEN_REPARSE_POINT)
        .open(path)
        .map_err(|_| Error::new(ErrorKind::InvalidInput, unavailable))
}

#[cfg(not(any(unix, windows)))]
fn open_tls_file(_path: &Path, unavailable: &'static str) -> std::io::Result<File> {
    Err(Error::new(ErrorKind::InvalidInput, unavailable))
}

fn load_tls_certificates(
    path: &Path,
) -> std::io::Result<(
    Vec<u8>,
    Vec<pgwire::tokio::tokio_rustls::rustls::pki_types::CertificateDer<'static>>,
)> {
    use pgwire::tokio::tokio_rustls::rustls::pki_types::{pem::PemObject, CertificateDer};

    let certificate_pem = read_bounded_pem(
        path,
        "pgwire TLS certificate unavailable",
        "pgwire TLS certificate invalid",
    )?
    .bytes;
    let certs = CertificateDer::pem_reader_iter(BufReader::new(certificate_pem.as_slice()))
        .collect::<Result<Vec<_>, _>>()
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS certificate invalid"))?;
    if certs.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "pgwire TLS certificate invalid",
        ));
    }
    Ok((certificate_pem, certs))
}

fn load_tls_private_key(
    path: &Path,
) -> std::io::Result<pgwire::tokio::tokio_rustls::rustls::pki_types::PrivateKeyDer<'static>> {
    use pgwire::tokio::tokio_rustls::rustls::pki_types::{pem::PemObject, PrivateKeyDer};

    let key_pem = read_bounded_pem(
        path,
        "pgwire TLS private key unavailable",
        "pgwire TLS private key invalid",
    )?;
    #[cfg(unix)]
    {
        if key_pem.group_or_other_permissions {
            return Err(Error::new(
                ErrorKind::PermissionDenied,
                "pgwire TLS private key permissions are too broad",
            ));
        }
    }
    PrivateKeyDer::from_pem_reader(BufReader::new(key_pem.bytes.as_slice()))
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS private key invalid"))
}

fn load_tls_client_roots(
    path: &Path,
) -> std::io::Result<pgwire::tokio::tokio_rustls::rustls::RootCertStore> {
    use pgwire::tokio::tokio_rustls::rustls::pki_types::{pem::PemObject, CertificateDer};

    let ca_pem = read_bounded_pem(
        path,
        "pgwire TLS client CA unavailable",
        "pgwire TLS client CA invalid",
    )?
    .bytes;
    let mut roots = pgwire::tokio::tokio_rustls::rustls::RootCertStore::empty();
    for certificate in CertificateDer::pem_reader_iter(BufReader::new(ca_pem.as_slice())) {
        let certificate = certificate
            .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS client CA invalid"))?;
        roots
            .add(certificate)
            .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS client CA invalid"))?;
    }
    if roots.is_empty() {
        return Err(Error::new(
            ErrorKind::InvalidInput,
            "pgwire TLS client CA invalid",
        ));
    }
    Ok(roots)
}

/// Load and validate the native pgwire TLS identity. The async owner below runs
/// this complete filesystem/parse/build operation on one blocking worker.
fn build_tls_material_blocking(config: &PgWireTlsConfig) -> std::io::Result<PgWireTlsMaterial> {
    let (certificate_pem, certs) = load_tls_certificates(Path::new(&config.cert_path))?;
    let key = load_tls_private_key(Path::new(&config.key_path))?;

    let _ = pgwire::tokio::tokio_rustls::rustls::crypto::ring::default_provider().install_default();
    let builder = pgwire::tokio::tokio_rustls::rustls::ServerConfig::builder();
    let server_config = if let Some(client_ca_path) = &config.client_ca_path {
        let roots = load_tls_client_roots(Path::new(client_ca_path))?;
        let verifier = pgwire::tokio::tokio_rustls::rustls::server::WebPkiClientVerifier::builder(
            Arc::new(roots),
        )
        .build()
        .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS client CA invalid"))?;
        builder
            .with_client_cert_verifier(verifier)
            .with_single_cert(certs, key)
    } else {
        builder.with_no_client_auth().with_single_cert(certs, key)
    }
    .map_err(|_| Error::new(ErrorKind::InvalidInput, "pgwire TLS identity invalid"))?;

    let mut server_config = server_config;
    // Advertise the PostgreSQL ALPN token for direct TLS clients. The normal
    // PostgreSQL SSLRequest path remains compatible with clients that omit ALPN.
    server_config.alpn_protocols = vec![b"postgresql".to_vec()];

    auth::validate_certificate(&certificate_pem).map_err(|_| {
        Error::new(
            ErrorKind::InvalidInput,
            "pgwire TLS certificate cannot be used for SCRAM channel binding",
        )
    })?;

    Ok((
        pgwire::tokio::tokio_rustls::TlsAcceptor::from(Arc::new(server_config)),
        Arc::new(certificate_pem),
    ))
}

async fn run_tls_material_job<F>(
    config: PgWireTlsConfig,
    build: F,
) -> std::io::Result<PgWireTlsMaterial>
where
    F: FnOnce(&PgWireTlsConfig) -> std::io::Result<PgWireTlsMaterial> + Send + 'static,
{
    medulla_kernel::kernel::dispatch_support::spawn_blocking(move || build(&config))
        .await
        .map_err(|error| Error::other(format!("pgwire TLS material worker failed: {error}")))?
}

/// Load and validate the native pgwire TLS identity once at startup. This uses
/// pgwire's already-selected pure-Rust rustls/ring stack, so the listener and
/// SCRAM channel-binding implementation share one certificate source without
/// adding a second TLS dependency or an OpenSSL path.
async fn build_tls_material(config: PgWireTlsConfig) -> std::io::Result<PgWireTlsMaterial> {
    run_tls_material_job(config, build_tls_material_blocking).await
}

/// Validate the pgwire startup policy and build configured TLS material once,
/// off the async reactor, before the listener is detached or bound. Missing or
/// invalid material therefore remains an engine-startup error rather than a
/// background-task log, while the returned private state prevents a second
/// filesystem read between validation and serving.
pub async fn prepare_startup_policy(
    addr: &str,
    auth_secret: String,
    auth_mode: PgWireAuthMode,
) -> std::io::Result<PreparedPgWireListener> {
    let tls_config = tls_config_from_env()?;
    prepare_startup_policy_with_tls(addr, auth_secret, auth_mode, tls_config).await
}

/// [`prepare_startup_policy`] with EXPLICIT TLS material instead of the
/// `MEDULLA_PGWIRE_TLS_*` environment: the environment path resolves its paths and
/// calls this. A deployment or a test that holds the certificate, key and client CA
/// paths passes them here, so no process-global variable decides the listener's TLS.
pub async fn prepare_startup_policy_with_tls(
    addr: &str,
    auth_secret: String,
    auth_mode: PgWireAuthMode,
    tls_config: Option<PgWireTlsConfig>,
) -> std::io::Result<PreparedPgWireListener> {
    validate_startup_policy_with_tls(addr, &auth_secret, auth_mode, tls_config.as_ref())?;
    let mtls = tls_config
        .as_ref()
        .and_then(|config| config.client_ca_path.as_ref())
        .is_some();
    let tls_material = match tls_config {
        Some(config) => Some(build_tls_material(config).await?),
        None => None,
    };
    Ok(PreparedPgWireListener {
        addr: addr.to_owned(),
        auth_mode,
        auth_secret,
        tls_material,
        mtls,
    })
}

const POSTGRES_SSL_REQUEST: [u8; 8] = [0, 0, 0, 8, 0x04, 0xd2, 0x16, 0x2f];

/// Inspect (without consuming) the first startup bytes so a non-loopback
/// listener never hands plaintext to pgwire when native TLS is configured.
/// PostgreSQL clients either send the eight-byte SSLRequest or begin a direct
/// TLS ClientHello with content-type `0x16`.
async fn client_requested_tls(
    socket: &tokio::net::TcpStream,
    within: Duration,
) -> std::io::Result<bool> {
    timeout(within, async {
        let mut first = [0u8; 1];
        let n = socket.peek(&mut first).await?;
        if n == 0 {
            return Ok(false);
        }
        if first[0] == 0x16 {
            return Ok(true);
        }
        if first[0] != 0 {
            return Ok(false);
        }
        let mut header = [0u8; POSTGRES_SSL_REQUEST.len()];
        loop {
            // `peek` always copies from the stream's beginning; retry with the
            // same full buffer until all eight startup bytes are available.
            let n = socket.peek(&mut header).await?;
            if n == 0 {
                return Ok(false);
            }
            if n >= header.len() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(1)).await;
        }
        Ok(header == POSTGRES_SSL_REQUEST)
    })
    .await
    .map_err(|_| Error::new(ErrorKind::TimedOut, "pgwire TLS negotiation timed out"))?
}

// ── error + outcome adaptation (CONCEPT:MEDULLA-KG.compute.subsystems-reference) ───────────────────────────────

/// Map an internal error string to a pgwire user error (SQLSTATE 58000 — system
/// error) for the Postgres-SPECIFIC surfaces of this adapter (COPY framing, etc.).
fn user_err(msg: impl Into<String>) -> PgWireError {
    let message = msg.into();
    PgWireError::UserError(Box::new(ErrorInfo::new(
        "ERROR".to_owned(),
        medulla_wire_core::wire::sqlstate::sqlstate_of_message(&message).to_owned(),
        message,
    )))
}

/// Map a wire-neutral [`WireError`] onto a Postgres error frame, preserving the exact
/// SQLSTATE + message the shared core produced (so a client sees byte-for-byte the
/// same `ERROR` it did before MEDULLA-074 — e.g. `25P02` aborted-txn, `42501` denied).
/// Stable refusal code of a wire login whose tenant the verified authority does
/// not carry (MEDULLA-ENGINE-PARITY-R007.2).
const PLAN_SCOPE_UNVERIFIED: &str = "PLAN_SCOPE_UNVERIFIED";
/// SQLSTATE of [`PLAN_SCOPE_UNVERIFIED`]; the sqlstate table maps the code to it.
const PLAN_SCOPE_UNVERIFIED_SQLSTATE: &str = "28000";

fn wire_err_to_pg(e: WireError) -> PgWireError {
    PgWireError::UserError(Box::new(ErrorInfo::new(
        "ERROR".to_owned(),
        e.code,
        e.message,
    )))
}

/// Encode a wire-neutral [`WireOutcome`] into the Postgres `Response` the protocol
/// sends, honouring the requested per-column result `format` (text by default; the
/// extended protocol's `result_column_format` for prepared portals). This is the ONE
/// place Postgres framing is applied over the shared execution core.
fn outcome_to_response(outcome: WireOutcome, format: Option<&Format>) -> Response {
    match outcome {
        WireOutcome::Rows(result) => Response::Query(query_response(result, format)),
        WireOutcome::Command { tag, rows } => {
            let mut t = Tag::new(tag);
            // libpq compatibility: the `INSERT` CommandComplete tag carries a leading
            // always-zero oid field — `INSERT 0 <n>` (the oid of the inserted row, 0
            // since we never insert into a table WITH oids). UPDATE/DELETE/SELECT have
            // no oid field and render as `<verb> <n>`. Emitting `INSERT <n>` without the
            // oid makes libpq clients (psql, DBeaver) log a malformed-tag warning.
            if tag == "INSERT" {
                t = t.with_oid(0);
            }
            if let Some(n) = rows {
                t = t.with_rows(n);
            }
            Response::Execution(t)
        }
        WireOutcome::TxnStart => Response::TransactionStart(Tag::new("BEGIN")),
        WireOutcome::TxnEnd { tag } => Response::TransactionEnd(Tag::new(tag)),
        WireOutcome::CopyIn {
            format_code,
            num_columns,
        } => Response::CopyIn(pgwire::api::results::CopyResponse::new(
            format_code,
            num_columns,
            futures::stream::empty(),
        )),
        // `COPY … TO STDOUT`: CopyOutResponse, one CopyData per row, CopyDone, then
        // the `COPY n` completion tag, all framed by the pgwire server API.
        WireOutcome::CopyOut {
            format_code,
            num_columns,
            lines,
        } => Response::CopyOut(pgwire::api::results::CopyResponse::new(
            format_code,
            num_columns,
            futures::stream::iter(
                lines
                    .into_iter()
                    .map(|line| Ok(pgwire::messages::copy::CopyData::new(line.into()))),
            ),
        )),
    }
}

// ── Arrow → Postgres result encoding ──────────────────────────────────────────

/// `medulla_sql::sql::PgColType` → a Postgres wire `Type` (the OID the client sees).
fn pg_type(t: PgColType) -> Type {
    match t {
        PgColType::Int8 => Type::INT8,
        PgColType::Float8 => Type::FLOAT8,
        PgColType::Bool => Type::BOOL,
        PgColType::Text => Type::TEXT,
        // CONCEPT:MEDULLA-KG.query.pgvector-binary-wire — pgvector `vector`. pgvector's own OID is dynamically assigned
        // by the extension, so we report the stable, always-present float4-array OID
        // (`_float4` = 1021, "float-array-ish"): a client without the vector type
        // registered still resolves a sane type, and the value is sent as the pgvector
        // text form `[1,2,3]` (see `encode_cell`), which pgvector clients parse.
        PgColType::Vector => Type::FLOAT4_ARRAY,
    }
}

/// Build the `RowDescription` fields from a typed result, honouring the requested
/// per-column wire format (text for the simple-query protocol; the extended
/// protocol's `result_column_format` for prepared portals). A `None` format
/// defaults to text — the universally-compatible path.
fn field_defs(result: &TypedQueryResult, format: Option<&Format>) -> Arc<Vec<FieldInfo>> {
    Arc::new(
        result
            .columns
            .iter()
            .enumerate()
            .map(|(i, c)| {
                let fmt = format
                    .map(|f| f.format_for(i))
                    .unwrap_or(pgwire::api::results::FieldFormat::Text);
                FieldInfo::new(c.name.clone(), None, None, pg_type(c.ty), fmt)
            })
            .collect(),
    )
}

/// Render one decoded JSON cell as the representation Postgres expects for the
/// column's type, honouring the encoder's per-field text/binary format. NULL stays
/// NULL; strings pass through; numbers/bools render canonically; anything
/// structural is JSON-stringified. The `DataRowEncoder` chooses text vs binary
/// from the `FieldInfo` format it was built with, so this single path serves both
/// the simple (text) and extended (text-or-binary) protocols.
fn encode_cell(
    encoder: &mut DataRowEncoder,
    ty: PgColType,
    cell: &serde_json::Value,
) -> PgWireResult<()> {
    use serde_json::Value;
    if cell.is_null() {
        return encoder.encode_field(&None::<&str>);
    }
    match ty {
        PgColType::Int8 => encode_int8_cell(encoder, cell),
        PgColType::Float8 => encode_float8_cell(encoder, cell),
        PgColType::Bool => encode_bool_cell(encoder, cell),
        PgColType::Text => match cell {
            Value::String(s) => encoder.encode_field(&s.as_str()),
            other => encoder.encode_field(&other.to_string()),
        },
        // CONCEPT:MEDULLA-KG.query.pgvector-binary-wire — render a vector (a JSON array of numbers) as the pgvector
        // text literal `[1,2,3]`; a non-array value falls back to its JSON text.
        PgColType::Vector => encode_vector_cell(encoder, cell),
    }
}

/// Encode one `Int8`-typed cell. Split out of `encode_cell` (extract-method,
/// cx/wD8) — same terms, same order as before.
fn encode_int8_cell(encoder: &mut DataRowEncoder, cell: &serde_json::Value) -> PgWireResult<()> {
    match cell.as_i64() {
        Some(i) => encoder.encode_field(&i),
        None => encoder.encode_field(&cell.to_string()),
    }
}

/// Encode one `Float8`-typed cell. Split out of `encode_cell` (extract-method,
/// cx/wD8) — same terms, same order as before.
fn encode_float8_cell(encoder: &mut DataRowEncoder, cell: &serde_json::Value) -> PgWireResult<()> {
    match cell.as_f64() {
        Some(f) => encoder.encode_field(&f),
        None => encoder.encode_field(&cell.to_string()),
    }
}

/// Encode one `Bool`-typed cell. Split out of `encode_cell` (extract-method,
/// cx/wD8) — same terms, same order as before.
fn encode_bool_cell(encoder: &mut DataRowEncoder, cell: &serde_json::Value) -> PgWireResult<()> {
    match cell.as_bool() {
        Some(b) => encoder.encode_field(&b),
        None => encoder.encode_field(&cell.to_string()),
    }
}

/// Encode one `Vector`-typed cell. Split out of `encode_cell` (extract-method,
/// cx/wD8) — same terms, same order as before.
fn encode_vector_cell(encoder: &mut DataRowEncoder, cell: &serde_json::Value) -> PgWireResult<()> {
    use serde_json::Value;
    match cell {
        Value::Array(items) => {
            let parts: Vec<String> = items
                .iter()
                .map(|v| match v {
                    Value::Number(n) => n.to_string(),
                    Value::Null => "0".to_string(),
                    other => other.to_string(),
                })
                .collect();
            encoder.encode_field(&format!("[{}]", parts.join(",")))
        }
        Value::String(s) => encoder.encode_field(&s.as_str()),
        other => encoder.encode_field(&other.to_string()),
    }
}

/// Build the streamed `DataRow`s for a typed result, encoding each cell in the
/// schema's per-column format.
fn rows_stream(
    result: TypedQueryResult,
    schema: Arc<Vec<FieldInfo>>,
) -> impl Stream<Item = PgWireResult<DataRow>> {
    let col_types: Vec<PgColType> = result.columns.iter().map(|c| c.ty).collect();
    let mut out = Vec::with_capacity(result.rows.len());
    for row in &result.rows {
        let mut encoder = DataRowEncoder::new(schema.clone());
        let mut err = None;
        for (i, cell) in row.iter().enumerate() {
            let ty = col_types.get(i).copied().unwrap_or(PgColType::Text);
            if let Err(e) = encode_cell(&mut encoder, ty, cell) {
                err = Some(e);
                break;
            }
        }
        match err {
            Some(e) => out.push(Err(e)),
            None => out.push(Ok(encoder.take_row())),
        }
    }
    stream::iter(out)
}

/// Turn a [`TypedQueryResult`] into a pgwire `QueryResponse` honouring the result
/// column format (text by default; the portal's `result_column_format` for the
/// extended protocol).
fn query_response(result: TypedQueryResult, format: Option<&Format>) -> QueryResponse {
    let schema = field_defs(&result, format);
    let data = rows_stream(result, schema.clone());
    QueryResponse::new(schema, data)
}

// ── the Postgres wire adapter ──────────────────────────────────────────────────

/// Per-connection Postgres wire handler (CONCEPT:MEDULLA-KG.compute.subsystems-reference). Owns the wire-agnostic
/// [`WireSession`] that does the actual SQL work and adds ONLY the Postgres framing:
/// the simple/extended protocol handlers, the extended-protocol Describe support (OID
/// resolution + result-column schema), and the COPY wire decoders. One instance per
/// connection (a fresh factory per accepted connection in `serve`), so each
/// connection's `SET graph` / txn state stays isolated.
struct EngineBackend {
    /// The shared, wire-agnostic execution core (CONCEPT:MEDULLA-KG.compute.subsystems-reference).
    session: Arc<WireSession>,
    /// The SQL parser used for the extended protocol's Parse step. Stateless.
    parser: Arc<EngineQueryParser>,
    /// Every statement name the extended handler stored in this connection's
    /// `PortalStore` (MEDULLA-DURABLE-KERNEL-R035.6). `DISCARD ALL` removes each one,
    /// so a transaction-mode pooler never hands one client's prepared statement to
    /// the next.
    prepared_names: parking_lot::Mutex<std::collections::BTreeSet<String>>,
    /// This connection's cache of prepared template classifications
    /// (MEDULLA-ENGINE-PARITY-R006.4); `DISCARD ALL` clears it with `prepared_names`.
    plan_cache: parking_lot::Mutex<plan_cache::KindCache>,
    /// The listener's wire logins: the identity store behind a `wire_login.cache_ttl_s` cache
    /// (MEDULLA-ENGINE-PARITY-R007.4).
    logins: Arc<dyn medulla_wire_core::sql_wire_auth::WireLoginSource>,
}

/// Whether `sql` is the served `DISCARD ALL` (MEDULLA-DURABLE-KERNEL-R035.6).
fn is_discard_all(sql: &str) -> bool {
    matches!(
        medulla_sql_lang::sql::classify::classify(sql),
        Ok(StatementKind::DiscardAll)
    )
}

/// Resolve one inferred `$N` param site to its Postgres column type. Split
/// out of `param_type_oids` (extract-method, cx/wD8) — same terms, same
/// order as before.
fn param_site_pg_col_type(
    site: medulla_sql_lang::sql::classify::ParamSite,
    cols: &std::collections::HashMap<String, PgColType>,
) -> PgColType {
    match site {
        medulla_sql_lang::sql::classify::ParamSite::IdColumn => PgColType::Text,
        medulla_sql_lang::sql::classify::ParamSite::Column(name) => {
            cols.get(&name).copied().unwrap_or(PgColType::Text)
        }
        medulla_sql_lang::sql::classify::ParamSite::Literal(lt) => match lt {
            medulla_sql_lang::sql::classify::ParamLiteralType::Int => PgColType::Int8,
            medulla_sql_lang::sql::classify::ParamLiteralType::Float => PgColType::Float8,
            medulla_sql_lang::sql::classify::ParamLiteralType::Bool => PgColType::Bool,
            medulla_sql_lang::sql::classify::ParamLiteralType::Text => PgColType::Text,
        },
    }
}

impl EngineBackend {
    fn new(
        state: Arc<RwLock<ServerState>>,
        default_graph: String,
        activity: Arc<medulla_wire_core::wire::activity::WireActivity>,
        logins: Arc<dyn medulla_wire_core::sql_wire_auth::WireLoginSource>,
    ) -> Self {
        let session = Arc::new(WireSession::new(state, default_graph));
        // MEDULLA-DURABLE-KERNEL-R035.3.2: the session registers its row in the listener's registry.
        session.bind_activity(activity);
        Self {
            session,
            parser: Arc::new(EngineQueryParser),
            prepared_names: Default::default(),
            plan_cache: Default::default(),
            logins,
        }
    }

    /// The statement kind of a prepared `template`, classified once per schema version
    /// through the connection's plan cache (MEDULLA-ENGINE-PARITY-R006.4). The schema
    /// version is the commit sequence of the session tenant's table store, the engine's
    /// dependency clock; a session without a table store keys under version 0.
    async fn prepared_kind(&self, template: &str) -> Result<StatementKind, String> {
        let schema_version = self
            .session
            .user_table_store()
            .await
            .map_or(0, |store| store.commit_seq());
        plan_cache::prepare_kind(&mut self.plan_cache.lock(), template, schema_version)
    }

    /// After a served `DISCARD ALL` (MEDULLA-DURABLE-KERNEL-R035.6): drop every portal
    /// and every statement this connection stored. `WireSession::execute` already
    /// refused the statement inside a transaction (`25001`) and reset the session to
    /// its startup graph binding.
    fn discard_client_statements<C>(&self, client: &C)
    where
        C: pgwire::api::ClientPortalStore,
        C::PortalStore: pgwire::api::store::PortalStore,
    {
        use pgwire::api::store::PortalStore as _;
        let store = client.portal_store();
        store.clear_portals();
        for name in std::mem::take(&mut *self.prepared_names.lock()) {
            store.rm_statement(&name);
        }
        *self.plan_cache.lock() = Default::default();
    }

    /// Latch the connection's startup graph + actor from the libpq `database`/`user`
    /// startup parameters (readable only once startup completes, so on the first
    /// query). Delegates the rules to [`WireProtocol::resolve_startup`].
    ///
    /// BUG-CX-084: also the pgwire-side "top of the SQL entry point" — mirrors the
    /// call `medulla_h_query::query::handle_sql` makes for the native RPC path. Neither
    /// `do_query` (simple protocol) nor the extended protocol's `do_query` ever calls
    /// `handle_sql` (see `bind_sql_text_embedder`'s doc), and both call THIS method
    /// first, so without this call `medulla_embed(text)`'s process-wide embedder was never
    /// bound for a session that only ever spoke pgwire — `medulla_embed(...)` always fell
    /// through to its typed "no server-side text embedder is bound" error even with
    /// `MEDULLA_UQL_TEXT_EMBEDDER` configured. Idempotent/cheap (`Once`-guarded internally).
    async fn bind_startup_from_client<C: ClientInfo>(&self, client: &C) -> PgWireResult<()> {
        medulla_server_ops::api::query_txn::query_support::bind_sql_text_embedder();
        let meta = client.metadata();
        let user = meta.get(pgwire::api::METADATA_USER).cloned();
        let db = meta.get(pgwire::api::METADATA_DATABASE).cloned();
        self.session.resolve_startup(user.clone(), db);
        // MEDULLA-UNIFIED-DATA-PLANE-R026.4.1: the startup parameter `medulla.mapping`
        // (or `-c medulla.mapping=` in `options`) makes this a read-only projection session.
        self.session.bind_mapping(
            meta.get(medulla_wire_core::wire::projection::MAPPING_STARTUP_PARAMETER)
                .cloned()
                .or_else(|| {
                    meta.get("options").and_then(|options| {
                        medulla_wire_core::wire::projection::mapping_from_options(options)
                    })
                }),
        );
        let user = user
            .filter(|value| !value.trim().is_empty())
            .ok_or_else(|| user_err("authenticated SQL identity is required"))?;
        // A registered, active wire login acts as the principal it maps to, in the
        // tenant its record names; every other login (engine agents) acts as itself.
        // The connection carries the login record's scopes (`kg:read` and `kg:write` unless the
        // grant named others); an engine agent login carries the default pair. A revoked record
        // never turns into an engine agent of the same name (MEDULLA-IDENTITY-R789).
        let record = self.logins.find(&user);
        match &record {
            Some(record) if !record.is_active() => Err(WireSession::session_revoked()),
            Some(record) => self.session.bind_wire_login("pgwire", record).await,
            None => {
                let scopes = medulla_identity_core_types::identity::default_wire_login_scopes();
                self.session
                    .bind_authenticated_sql_actor("pgwire", &user, &scopes)
                    .await
            }
        }
        .map_err(wire_err_to_pg)?;
        // MEDULLA-DURABLE-KERNEL-R035.3.2: register the session's activity row under the
        // backend-key pid `complete_login` set (idempotent across queries).
        self.session
            .register_activity(client.pid_and_secret_key().0)
            .map_err(wire_err_to_pg)?;
        // The scope every read of this connection carries is the verified
        // authority's tenant. A login whose record names another tenant never
        // reads under this one (MEDULLA-ENGINE-PARITY-R007.2).
        if let Some(record) = record {
            let authority = self.session.carrier_authority().map_err(wire_err_to_pg)?;
            if authority.tenant_scope()
                != medulla_types::tenant_identity::tenant_scope_of(&record.tenant)
            {
                return Err(wire_err_to_pg(WireError {
                    code: PLAN_SCOPE_UNVERIFIED_SQLSTATE.to_string(),
                    message: format!(
                        "{PLAN_SCOPE_UNVERIFIED}: wire login `{}` names a tenant this connection's verified authority does not carry",
                        record.login
                    ),
                }));
            }
        }
        Ok(())
    }

    /// Resolve the wire `Type` OIDs for a statement's `$N` parameters
    /// (CONCEPT:MEDULLA-KG.query.describe). Locates each param via `medulla_sql::sql::infer_param_sites` (a
    /// column / `id` / literal site), then types it: an `id` site → TEXT; a column
    /// site → that column's type from the shared node column-type map; a literal site
    /// → its directly-derived type. A column with no observed type defaults to TEXT.
    /// Reporting CONCRETE OIDs (not UNKNOWN) is what lets a real driver
    /// (tokio-postgres/psycopg/asyncpg) encode a typed parameter — UNKNOWN is
    /// rejected client-side as `WrongType`.
    async fn param_type_oids(&self, graph: &str, sql: &str) -> PgWireResult<Vec<Type>> {
        let sites = match medulla_sql_lang::sql::classify::infer_param_sites(sql) {
            Ok(s) => s,
            Err(_) => return Ok(Vec::new()),
        };
        if sites.is_empty() {
            return Ok(Vec::new());
        }
        let cols = self
            .session
            .column_types(graph)
            .await
            .map_err(wire_err_to_pg)?;
        // A statement over a user table types its parameters from that table's own columns,
        // `id` included; the node property map only covers the schema-on-read graph.
        let table_columns = match medulla_sql_lang::sql::classify::param_statement_table(sql) {
            Some(table) => self.session.user_table_column_types(&table).await,
            None => None,
        };
        let mut out = Vec::with_capacity(sites.len());
        for site in sites {
            let column = match &site {
                medulla_sql_lang::sql::classify::ParamSite::IdColumn => Some("id".to_string()),
                medulla_sql_lang::sql::classify::ParamSite::Column(name) => Some(name.clone()),
                medulla_sql_lang::sql::classify::ParamSite::Literal(_) => None,
            };
            let typed = column.and_then(|name| {
                table_columns
                    .as_ref()
                    .and_then(|map| map.get(&name).copied())
            });
            out.push(pg_type(
                typed.unwrap_or_else(|| param_site_pg_col_type(site, &cols)),
            ));
        }
        Ok(out)
    }

    /// Derive the result-set `FieldInfo`s a statement will produce, for the Describe
    /// step (CONCEPT:MEDULLA-KG.query.describe) — WITHOUT mutating state. The extended protocol sends
    /// the `RowDescription` from Describe (not from Execute), so a wrong/empty schema
    /// here makes the client miscount DataRow fields. `sql` must already have any
    /// bound params substituted (portal describe) or `$N`→dummy (statement describe).
    ///   * Read → run the SAME `exec_sql_typed` read path and report its typed
    ///     columns (the real schema-on-read result schema).
    ///   * Write with a NAMED `RETURNING` list → report those columns, typed from the
    ///     node column-type map (no execution, no side effect).
    ///   * Write without RETURNING (or `RETURNING *`) → no result columns.
    async fn describe_result_columns(
        &self,
        graph: &str,
        sql: &str,
    ) -> PgWireResult<Vec<FieldInfo>> {
        // A wire-only session-parameter statement (SET/SHOW family) is answered
        // by the intercept chain BEFORE classification (MEDULLA-DURABLE-KERNEL-
        // R035.2): `SHOW server_version` classifies as a read but no planner
        // serves it, so Describe answers it from the intercept's own row set —
        // planning it is what refused the federation catalog probe's first
        // statement on the extended protocol.
        if let Some(outcome) = self.session.session_parameter_intercept(sql) {
            return Ok(match outcome.map_err(wire_err_to_pg)? {
                WireOutcome::Rows(result) => field_defs(&result, None).as_ref().clone(),
                _ => Vec::new(),
            });
        }
        match medulla_sql_lang::sql::classify::classify(sql) {
            Ok(StatementKind::Read | StatementKind::Explain) => {
                // Derive the schema from a PROBE form (WHERE/LIMIT dropped) so the
                // engine's schema-on-read path always sees rows — a filtered query
                // matching ZERO rows can otherwise lose its column schema, which would
                // make the described `RowDescription` disagree with the executed
                // DataRows. The probe keeps the projection/FROM/GROUP BY, so the
                // columns are identical to the real query.
                let probe = medulla_sql_lang::sql::classify::schema_probe_sql(sql)
                    .unwrap_or_else(|| sql.to_string());
                let result = self
                    .session
                    .run_read(graph, probe)
                    .await
                    .map_err(wire_err_to_pg)?;
                Ok(field_defs(&result, None).as_ref().clone())
            }
            Ok(StatementKind::InsertNodes(InsertNodes { returning, .. }))
            | Ok(StatementKind::UpdateNodes(UpdateNodes { returning, .. }))
            | Ok(StatementKind::DeleteNodes(DeleteNodes { returning, .. })) => {
                // A write. Only a RETURNING write yields a result set. Compute the
                // EXACT same projection + types the execute path will (via the shared
                // `returning_cols`), so Describe and Execute never disagree.
                if !returning {
                    return Ok(Vec::new());
                }
                let (cols, types) = self
                    .session
                    .returning_cols(graph, sql)
                    .await
                    .map_err(wire_err_to_pg)?;
                Ok(cols
                    .into_iter()
                    .map(|name| {
                        let ty = if name == "id" {
                            PgColType::Text
                        } else {
                            types.get(&name).copied().unwrap_or(PgColType::Text)
                        };
                        FieldInfo::new(
                            name,
                            None,
                            None,
                            pg_type(ty),
                            pgwire::api::results::FieldFormat::Text,
                        )
                    })
                    .collect())
            }
            // DDL / user-table DML (CONCEPT:MEDULLA-KG.query.register-user-tables-alongside) → no result columns (like a
            // non-RETURNING write); and unclassifiable (e.g. SET graph) → none either.
            Ok(_) | Err(_) => Ok(Vec::new()),
        }
    }
}

#[async_trait]
impl SimpleQueryHandler for EngineBackend {
    async fn do_query<C>(&self, client: &mut C, query: &str) -> PgWireResult<Vec<Response>>
    where
        C: ClientInfo
            + pgwire::api::ClientPortalStore
            + futures::Sink<pgwire::messages::PgWireBackendMessage>
            + Unpin
            + Send
            + Sync,
        C::PortalStore: pgwire::api::store::PortalStore,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        // On the first query, adopt the libpq `database` startup parameter as the
        // target graph (priority 1) — readable only now that startup has completed.
        self.bind_startup_from_client(client).await?;
        if medulla_sql_lang::sql::plpgsql::is_empty_statement(query) {
            return Ok(vec![Response::EmptyQuery]);
        }
        // MEDULLA-DURABLE-KERNEL-R035.5: the statement's cancellation scope. pgwire
        // drops this future when a cancel request fires; the scope then stops the read.
        let statement = cancel::StatementCancel::begin(&self.session);
        // Simple query: the unified TEXT wire format (no per-column format codes).
        let outcome = self.session.execute(query).await;
        statement.finish();
        let outcome = outcome.map_err(wire_err_to_pg)?;
        if is_discard_all(query) {
            self.discard_client_statements(client);
        }
        Ok(vec![outcome_to_response(outcome, None)])
    }
}

// ── COPY … FROM STDIN handler (CONCEPT:MEDULLA-KG.query.register-each-user-table) ───────────────────────────────

#[async_trait]
impl pgwire::api::copy::CopyHandler for EngineBackend {
    /// Accumulate a `CopyData` frame's bytes into the per-connection copy buffer.
    async fn on_copy_data<C>(
        &self,
        _client: &mut C,
        copy_data: pgwire::messages::copy::CopyData,
    ) -> PgWireResult<()>
    where
        C: ClientInfo + futures::Sink<pgwire::messages::PgWireBackendMessage> + Unpin + Send + Sync,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        self.session
            .append_copy_data(copy_data.data.as_ref())
            .map_err(wire_err_to_pg)
    }

    /// Decode the accumulated copy body, durably ingest the rows, then complete the
    /// command with CommandComplete `COPY n` (the server loop sends ReadyForQuery).
    async fn on_copy_done<C>(
        &self,
        client: &mut C,
        _done: pgwire::messages::copy::CopyDone,
    ) -> PgWireResult<()>
    where
        C: ClientInfo + futures::Sink<pgwire::messages::PgWireBackendMessage> + Unpin + Send + Sync,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        use futures::SinkExt;
        let state = self
            .session
            .take_copy_state()
            .ok_or_else(|| user_err("COPY done with no COPY in progress"))?;
        let store = self
            .session
            .user_table_store()
            .await
            .map_err(wire_err_to_pg)?;
        let schema = store
            .get_schema(state.table())
            .map_err(user_err)?
            .ok_or_else(|| user_err(format!("table `{}` does not exist", state.table())))?;
        let rows = decode_copy_rows(&state, &schema).map_err(user_err)?;
        let table = state.table().to_string();
        let columns = state.columns().to_vec();
        let n = self
            .session
            .commit_copy_rows(table, columns, rows)
            .await
            .map_err(wire_err_to_pg)?;

        // Complete the copy with CommandComplete and leave copy mode. The server loop owns
        // ReadyForQuery: it sends it on CopyDone for a simple query and on Sync for an extended
        // one, so a second one from here would desynchronise the client.
        let tag = Tag::new("COPY").with_rows(n);
        client
            .send(pgwire::messages::PgWireBackendMessage::CommandComplete(
                tag.into(),
            ))
            .await?;
        client.set_state(pgwire::api::PgWireConnectionState::ReadyForQuery);
        Ok(())
    }
}

/// Decode a `COPY … FROM STDIN` body into typed rows aligned to the copy target's
/// columns (CONCEPT:MEDULLA-KG.query.register-each-user-table). Supports the Postgres TEXT, CSV, and BINARY formats; each
/// field is coerced to its target column's [`ColumnType`] so the store's typed insert
/// path accepts it (and SERIAL/DEFAULT fill any column the COPY omits).
/// Resolve the declared type of each COPY target column. Split out of
/// `decode_copy_rows` (extract-method, cx/wD8) — same terms, same order as
/// before.
fn resolve_copy_column_types(
    state: &CopyState,
    schema: &TableSchema,
) -> Result<Vec<ColumnType>, String> {
    let columns = state.columns();
    let mut types = Vec::with_capacity(columns.len());
    for name in columns {
        let col = schema
            .column(name)
            .ok_or_else(|| format!("COPY column `{name}` does not exist in `{}`", state.table()))?;
        types.push(col.ty);
    }
    Ok(types)
}

/// Convert one parsed CSV/TEXT line's fields into a typed row, checking the
/// field count matches `types`. Split out of `decode_copy_rows`
/// (extract-method, cx/wD8) — same terms, same order as before.
fn copy_row_from_fields(
    fields: &[Option<String>],
    types: &[ColumnType],
) -> Result<Vec<serde_json::Value>, String> {
    if fields.len() != types.len() {
        return Err(format!(
            "COPY row has {} fields, expected {}",
            fields.len(),
            types.len()
        ));
    }
    let mut row = Vec::with_capacity(types.len());
    for (f, ty) in fields.iter().zip(types.iter()) {
        row.push(copy_field_to_value(f.as_deref(), *ty)?);
    }
    Ok(row)
}

/// What one decoded COPY CSV/TEXT line contributes. Split out of
/// `decode_copy_rows` (extract-method, cx/wD8): `Stop` for the `\.` sentinel,
/// `Skip` for a blank or header line, `Row` for a decoded data row.
enum CopyLineOutcome {
    Stop,
    Skip,
    Row(Vec<serde_json::Value>),
}

/// Decode one COPY CSV/TEXT line. Split out of `decode_copy_rows`
/// (extract-method, cx/wD8) — same terms, same order as before.
fn decode_copy_text_line(
    line: &str,
    li: usize,
    is_csv: bool,
    header: bool,
    delim: char,
    types: &[ColumnType],
) -> Result<CopyLineOutcome, String> {
    // Text format terminates on a `\.` sentinel line; skip a trailing blank.
    if line == "\\." {
        return Ok(CopyLineOutcome::Stop);
    }
    if line.is_empty() {
        return Ok(CopyLineOutcome::Skip);
    }
    if is_csv && header && li == 0 {
        return Ok(CopyLineOutcome::Skip); // skip the header row
    }
    let fields = if is_csv {
        parse_csv_line(line, delim)
    } else {
        parse_text_line(line, delim)
    };
    Ok(CopyLineOutcome::Row(copy_row_from_fields(&fields, types)?))
}

fn decode_copy_rows(
    state: &CopyState,
    schema: &TableSchema,
) -> Result<Vec<Vec<serde_json::Value>>, String> {
    let types = resolve_copy_column_types(state, schema)?;

    match state.format() {
        CopyFormat::Binary => decode_copy_binary(state.buf(), &types),
        CopyFormat::Csv | CopyFormat::Text => {
            let is_csv = state.format() == CopyFormat::Csv;
            let delim = state.delimiter().unwrap_or(if is_csv { ',' } else { '\t' });
            let text = std::str::from_utf8(state.buf())
                .map_err(|e| format!("COPY body is not valid UTF-8: {e}"))?;
            let mut out = Vec::new();
            for (li, raw_line) in text.split('\n').enumerate() {
                let line = raw_line.strip_suffix('\r').unwrap_or(raw_line);
                match decode_copy_text_line(line, li, is_csv, state.header(), delim, &types)? {
                    CopyLineOutcome::Stop => break,
                    CopyLineOutcome::Skip => continue,
                    CopyLineOutcome::Row(row) => out.push(row),
                }
            }
            Ok(out)
        }
    }
}

/// One Postgres TEXT-format line → fields (`\N` ⇒ NULL; `\t`/`\n`/`\\` unescaped).
fn parse_text_line(line: &str, delim: char) -> Vec<Option<String>> {
    line.split(delim)
        .map(|raw| {
            if raw == "\\N" {
                None
            } else {
                Some(unescape_text(raw))
            }
        })
        .collect()
}

/// Unescape the Postgres TEXT-format backslash sequences in a field.
fn unescape_text(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            match chars.next() {
                Some('t') => out.push('\t'),
                Some('n') => out.push('\n'),
                Some('r') => out.push('\r'),
                Some('\\') => out.push('\\'),
                Some(other) => out.push(other),
                None => out.push('\\'),
            }
        } else {
            out.push(c);
        }
    }
    out
}

/// One CSV line → fields, honouring `"`-quoting with `""` escapes (no embedded
/// newlines). An empty UNQUOTED field is NULL; an empty QUOTED field (`""`) is "".
/// Parse one CSV field (quoted or unquoted) starting at `chars[start]`.
/// Returns the decoded content, whether it was quoted, and the index just
/// past the field (before any delimiter). Split out of `parse_csv_line`
/// (extract-method, cx/wD8) — same terms, same order as before.
/// Parse a quoted CSV field's body, starting just past the opening quote.
/// Split out of `parse_csv_field` (extract-method, cx/wD8) — same terms,
/// same order as before.
fn parse_quoted_csv_field(chars: &[char], start: usize) -> (String, usize) {
    let mut field = String::new();
    let mut i = start;
    while i < chars.len() {
        if chars[i] == '"' {
            if i + 1 < chars.len() && chars[i + 1] == '"' {
                field.push('"');
                i += 2;
            } else {
                i += 1; // closing quote
                break;
            }
        } else {
            field.push(chars[i]);
            i += 1;
        }
    }
    (field, i)
}

/// Parse an unquoted CSV field's body, starting at `start`. Split out of
/// `parse_csv_field` (extract-method, cx/wD8) — same terms, same order as
/// before.
fn parse_unquoted_csv_field(chars: &[char], start: usize, delim: char) -> (String, usize) {
    let mut field = String::new();
    let mut i = start;
    while i < chars.len() && chars[i] != delim {
        field.push(chars[i]);
        i += 1;
    }
    (field, i)
}

fn parse_csv_field(chars: &[char], start: usize, delim: char) -> (String, bool, usize) {
    if start < chars.len() && chars[start] == '"' {
        let (field, i) = parse_quoted_csv_field(chars, start + 1);
        (field, true, i)
    } else {
        let (field, i) = parse_unquoted_csv_field(chars, start, delim);
        (field, false, i)
    }
}

fn parse_csv_line(line: &str, delim: char) -> Vec<Option<String>> {
    let mut out = Vec::new();
    let chars: Vec<char> = line.chars().collect();
    let mut i = 0;
    while i <= chars.len() {
        let (field, was_quoted, next_i) = parse_csv_field(&chars, i, delim);
        i = next_i;
        if was_quoted {
            out.push(Some(field));
        } else if field.is_empty() {
            out.push(None); // empty unquoted ⇒ NULL
        } else {
            out.push(Some(field));
        }
        if i < chars.len() && chars[i] == delim {
            i += 1;
            if i == chars.len() {
                // trailing delimiter ⇒ one more empty field
                out.push(None);
                break;
            }
            continue;
        }
        break;
    }
    out
}

/// Coerce a decoded text/csv field to a JSON value of the target column type so the
/// store's typed insert accepts it. `None` ⇒ JSON null.
fn copy_field_to_value(field: Option<&str>, ty: ColumnType) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    let Some(s) = field else {
        return Ok(Value::Null);
    };
    let v = match ty {
        ColumnType::Int | ColumnType::BigInt | ColumnType::Timestamp => Value::Number(
            s.trim()
                .parse::<i64>()
                .map_err(|_| format!("invalid integer `{s}`"))?
                .into(),
        ),
        ColumnType::Float | ColumnType::Double => serde_json::Number::from_f64(
            s.trim()
                .parse::<f64>()
                .map_err(|_| format!("invalid float `{s}`"))?,
        )
        .map(Value::Number)
        .ok_or_else(|| format!("non-finite float `{s}`"))?,
        ColumnType::Bool => match s.trim().to_ascii_lowercase().as_str() {
            "t" | "true" | "1" | "y" | "yes" => Value::Bool(true),
            "f" | "false" | "0" | "n" | "no" => Value::Bool(false),
            other => return Err(format!("invalid boolean `{other}`")),
        },
        ColumnType::Json => serde_json::from_str(s).unwrap_or(Value::String(s.to_string())),
        // CONCEPT:MEDULLA-KG.query.pgvector-binary-wire — a vector arrives as pgvector text `[1,2,3]`; pass it through
        // as a string so the store's `Cell::coerce` parses + dimension-checks it.
        // Added with the constraint/column-type work. Each of these has an exact
        // canonical TEXT form on the Postgres wire, and the store's `Cell::coerce`
        // is what validates it (UUID shape, NUMERIC precision/scale, timestamptz
        // offset, array literal). Passing the text through unparsed keeps ONE
        // parser rather than a second, divergent one here -- and critically avoids
        // routing NUMERIC through f64, which would silently lose the exactness the
        // type exists to guarantee.
        ColumnType::Uuid
        | ColumnType::Numeric(_)
        | ColumnType::TimestampTz
        | ColumnType::Array(_) => Value::String(s.to_string()),
        ColumnType::Text | ColumnType::Bytes | ColumnType::Vector(_) => {
            Value::String(s.to_string())
        }
    };
    Ok(v)
}

/// Decode the Postgres BINARY COPY format into typed rows (CONCEPT:MEDULLA-KG.query.register-each-user-table). Parses the
/// 11-byte `PGCOPY` signature + flags + header extension, then per row a 2-byte field
/// count (`-1` ⇒ the trailer) and per field a 4-byte length (`-1` ⇒ NULL) + bytes
/// decoded by the target column's type (the common scalar widths).
fn decode_copy_binary(
    buf: &[u8],
    types: &[ColumnType],
) -> Result<Vec<Vec<serde_json::Value>>, String> {
    use serde_json::Value;
    const SIG: &[u8] = b"PGCOPY\n\xff\r\n\0";
    let mut p = 0usize;
    let need = |p: usize, n: usize| -> Result<(), String> {
        if p + n > buf.len() {
            Err("truncated COPY BINARY stream".to_string())
        } else {
            Ok(())
        }
    };
    need(p, SIG.len())?;
    if &buf[..SIG.len()] != SIG {
        return Err("bad COPY BINARY signature".to_string());
    }
    p += SIG.len();
    need(p, 8)?; // 4-byte flags + 4-byte header-extension length
    let ext_len = u32::from_be_bytes(buf[p + 4..p + 8].try_into().unwrap()) as usize;
    p += 8 + ext_len;

    let mut out = Vec::new();
    loop {
        need(p, 2)?;
        let fcount = i16::from_be_bytes(buf[p..p + 2].try_into().unwrap());
        p += 2;
        if fcount == -1 {
            break; // trailer
        }
        if fcount as usize != types.len() {
            return Err(format!(
                "COPY BINARY row has {fcount} fields, expected {}",
                types.len()
            ));
        }
        let mut row = Vec::with_capacity(types.len());
        for ty in types {
            need(p, 4)?;
            let flen = i32::from_be_bytes(buf[p..p + 4].try_into().unwrap());
            p += 4;
            if flen == -1 {
                row.push(Value::Null);
                continue;
            }
            let flen = flen as usize;
            need(p, flen)?;
            let bytes = &buf[p..p + flen];
            p += flen;
            row.push(decode_binary_field(bytes, *ty)?);
        }
        out.push(row);
    }
    Ok(out)
}

/// Decode one BINARY-format field's bytes to a typed JSON value.
/// Decode a big-endian binary integer field of 1/2/4/8 bytes. Split out of
/// `decode_binary_field` (extract-method, cx/wD8) — same terms, same order
/// as before.
fn decode_int_bytes(b: &[u8]) -> Result<i64, String> {
    Ok(match b.len() {
        1 => b[0] as i8 as i64,
        2 => i16::from_be_bytes(b.try_into().unwrap()) as i64,
        4 => i32::from_be_bytes(b.try_into().unwrap()) as i64,
        8 => i64::from_be_bytes(b.try_into().unwrap()),
        n => return Err(format!("unexpected {n}-byte integer field")),
    })
}

/// Decode a big-endian binary float field of 4/8 bytes. Split out of
/// `decode_binary_field` (extract-method, cx/wD8) — same terms, same order
/// as before.
fn decode_float_bytes(bytes: &[u8]) -> Result<f64, String> {
    Ok(match bytes.len() {
        4 => f32::from_be_bytes(bytes.try_into().unwrap()) as f64,
        8 => f64::from_be_bytes(bytes.try_into().unwrap()),
        n => return Err(format!("unexpected {n}-byte float field")),
    })
}

/// Decode a `Text`/`Json` binary field. Split out of `decode_binary_field`
/// (extract-method, cx/wD8) — same terms, same order as before.
fn decode_text_or_json_field(bytes: &[u8], ty: ColumnType) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    let s = std::str::from_utf8(bytes).map_err(|e| format!("invalid utf8 text field: {e}"))?;
    Ok(if ty == ColumnType::Json {
        serde_json::from_str(s).unwrap_or(Value::String(s.to_string()))
    } else {
        Value::String(s.to_string())
    })
}

fn decode_binary_field(bytes: &[u8], ty: ColumnType) -> Result<serde_json::Value, String> {
    use serde_json::Value;
    let v = match ty {
        ColumnType::Int | ColumnType::BigInt | ColumnType::Timestamp => {
            Value::Number(decode_int_bytes(bytes)?.into())
        }
        ColumnType::Float | ColumnType::Double => {
            let f = decode_float_bytes(bytes)?;
            serde_json::Number::from_f64(f)
                .map(Value::Number)
                .ok_or("non-finite float")?
        }
        ColumnType::Bool => Value::Bool(bytes.first().copied().unwrap_or(0) != 0),
        ColumnType::Bytes => {
            Value::Array(bytes.iter().map(|b| Value::Number((*b).into())).collect())
        }
        ColumnType::Text | ColumnType::Json => decode_text_or_json_field(bytes, ty)?,
        // CONCEPT:MEDULLA-KG.query.pgvector-binary-wire — the pgvector BINARY wire format is a distinct later item;
        // for now a vector must be sent via TEXT/CSV COPY (or INSERT).
        ColumnType::Vector(_) => {
            return Err(
                "binary COPY of a vector column is not supported (use TEXT COPY or \
                        INSERT)"
                    .to_string(),
            );
        }
        // Added with the constraint/column-type work. Binary COPY is REFUSED for
        // these rather than guessed at: each has a non-obvious Postgres binary
        // encoding (UUID is 16 raw bytes, NUMERIC is a base-10000 digit vector
        // with sign/weight/scale, timestamptz is i64 micros from a 2000-01-01
        // epoch, arrays carry a dimension/lower-bound header). Decoding any of
        // them incorrectly would silently corrupt data on ingest, which is worse
        // than refusing -- and TEXT COPY and INSERT both work today. Same posture
        // as Vector above.
        ColumnType::Uuid
        | ColumnType::Numeric(_)
        | ColumnType::TimestampTz
        | ColumnType::Array(_) => {
            return Err(format!(
                "binary COPY of a {ty:?} column is not supported (use TEXT COPY or INSERT)"
            ));
        }
    };
    Ok(v)
}

/// A prepared statement parsed at `Parse` time (CONCEPT:MEDULLA-KG.query.describe). Holds the raw
/// SQL (with `$N` placeholders intact) and the count of distinct parameters so the
/// `Bind` step can validate and the describe step can report a `ParameterDescription`.
#[derive(Debug, Clone)]
struct PreparedStatement {
    sql: String,
    param_count: usize,
    /// The parameter types the last statement Describe reported. A client that declared
    /// no types in `Parse` encodes its binary parameters by these.
    described: Arc<std::sync::OnceLock<Vec<Type>>>,
}

/// The extended-protocol SQL parser. Stateless: `parse_sql` records the raw SQL and
/// counts `$N` placeholders. It does NOT type-resolve params or result columns
/// up-front (the engine is schema-on-read), so `get_parameter_types` reports the
/// client-supplied/`UNKNOWN` types and `get_result_schema` reports an empty schema
/// — the actual `RowDescription` is emitted from the executed result, which the
/// real drivers (tokio-postgres/psycopg/asyncpg) accept.
#[derive(Debug)]
struct EngineQueryParser;

/// Count the distinct `$N` placeholders in a SQL string (the parameter count a
/// `ParameterDescription` reports). Scans for `$` followed by one or more ASCII
/// digits, tracking the max N seen (Postgres params are 1-based and dense in
/// practice; max-N is the conventional count). Skips `$` inside single-quoted
/// string literals so a literal `'$1'` is not miscounted.
/// Parse the decimal digits of a `$N` param starting right after the `$`.
/// Split out of `count_params` (extract-method, cx/wD8) — same terms, same
/// order as before.
fn parse_dollar_param_digits(bytes: &[u8], start: usize) -> (usize, usize) {
    let mut j = start;
    let mut n = 0usize;
    while j < bytes.len() && bytes[j].is_ascii_digit() {
        n = n * 10 + (bytes[j] - b'0') as usize;
        j += 1;
    }
    (n, j)
}

/// Advance past a single-quoted string literal starting at an opening `'`.
/// Split out of `count_params` (extract-method, cx/wD8) — same terms, same
/// order as before. Returns the index just past the literal's closing quote.
fn skip_string_literal(bytes: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == b'\'' {
            // Doubled '' is an escaped quote inside the literal.
            if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    i
}

fn count_params(sql: &str) -> usize {
    let bytes = sql.as_bytes();
    let mut i = 0usize;
    let mut max_n = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            i = skip_string_literal(bytes, i);
            continue;
        }
        if b == b'$' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let (n, j) = parse_dollar_param_digits(bytes, i + 1);
            if n > max_n {
                max_n = n;
            }
            i = j;
            continue;
        }
        i += 1;
    }
    max_n
}

#[async_trait]
impl QueryParser for EngineQueryParser {
    type Statement = PreparedStatement;

    async fn parse_sql<C>(
        &self,
        _client: &C,
        sql: &str,
        _types: &[Option<Type>],
    ) -> PgWireResult<Option<Self::Statement>>
    where
        C: ClientInfo + Unpin + Send + Sync,
    {
        // pgwire 0.43's contract: an empty query yields `Ok(None)` and is stored
        // as an empty statement (it binds/describes/executes as an
        // `EmptyQueryResponse`, like PostgreSQL). Queries of semicolons and white space
        // are filtered upstream; a query of comments arrives here.
        if medulla_sql_lang::sql::plpgsql::is_empty_statement(sql) {
            return Ok(None);
        }
        Ok(Some(PreparedStatement {
            sql: sql.to_owned(),
            param_count: count_params(sql),
            described: Arc::default(),
        }))
    }

    fn get_parameter_types(&self, stmt: &Self::Statement) -> PgWireResult<Vec<Type>> {
        // Schema-on-read: we don't statically resolve parameter types. Report each
        // as UNKNOWN so the client (and `Bind`'s typed decode) drives the type.
        Ok(vec![Type::UNKNOWN; stmt.param_count])
    }

    fn get_result_schema(
        &self,
        _stmt: &Self::Statement,
        _column_format: Option<&Format>,
    ) -> PgWireResult<Vec<FieldInfo>> {
        // The result schema is known only after execution (schema-on-read). Return
        // empty; the real `RowDescription` is sent with the executed result. Real
        // drivers (tokio-postgres/psycopg/asyncpg) describe via the executed rows.
        Ok(vec![])
    }
}

/// Render a bound parameter (already decoded from the wire by the typed-decode
/// ladder) as a SQL literal to splice into the statement. NULL → `NULL`; strings
/// are single-quoted with `'` doubled; numbers/bools render canonically.
fn json_to_sql_literal(v: &serde_json::Value) -> String {
    use serde_json::Value;
    match v {
        Value::Null => "NULL".to_string(),
        Value::Bool(b) => {
            if *b {
                "TRUE".to_string()
            } else {
                "FALSE".to_string()
            }
        }
        Value::Number(n) => n.to_string(),
        Value::String(s) => format!("'{}'", s.replace('\'', "''")),
        Value::Array(items) => {
            let items: Vec<String> = items.iter().map(json_to_sql_literal).collect();
            format!("ARRAY[{}]", items.join(","))
        }
        // Objects: pass as a quoted JSON text literal (TEXT column).
        other => format!("'{}'", other.to_string().replace('\'', "''")),
    }
}

/// The type the client encoded parameter `idx` with: the one it declared in `Parse`, or,
/// for a binary value, the one Describe reported to it. `None` when neither is known.
fn bound_param_type(portal: &Portal<PreparedStatement>, idx: usize) -> Option<(Type, bool)> {
    let declared = portal.statement.parameter_types.get(idx).cloned().flatten();
    if let Some(ty) = declared.filter(|ty| *ty != Type::UNKNOWN) {
        return Some((ty, true));
    }
    if !portal.parameter_format.is_binary(idx) {
        return None;
    }
    let described = portal.statement.statement.described.get()?;
    described.get(idx).cloned().map(|ty| (ty, false))
}

/// A float as JSON; a value JSON has no number for keeps its SQL text form.
fn float_value(v: f64) -> serde_json::Value {
    serde_json::Number::from_f64(v).map_or_else(
        || serde_json::Value::String(v.to_string()),
        serde_json::Value::Number,
    )
}

/// Decode parameter `idx` as the type `ty` the client encoded it with. A type the engine
/// cannot decode is refused by name: guessing from the bytes would bind another value.
fn decode_typed_param(
    portal: &Portal<PreparedStatement>,
    idx: usize,
    ty: &Type,
) -> PgWireResult<serde_json::Value> {
    use serde_json::Value;
    macro_rules! scalar {
        ($t:ty, $as:expr, $conv:expr) => {
            Ok(portal.parameter::<$t>(idx, $as)?.map_or(Value::Null, $conv))
        };
    }
    macro_rules! array {
        ($t:ty, $as:expr, $conv:expr) => {
            Ok(portal
                .parameter::<Vec<Option<$t>>>(idx, $as)?
                .map_or(Value::Null, |items| {
                    Value::Array(
                        items
                            .into_iter()
                            .map(|item| item.map_or(Value::Null, $conv))
                            .collect(),
                    )
                }))
        };
    }
    match *ty {
        Type::INT8 => scalar!(i64, ty, Value::from),
        Type::INT4 => scalar!(i32, ty, Value::from),
        Type::INT2 => scalar!(i16, ty, Value::from),
        Type::FLOAT8 => scalar!(f64, ty, float_value),
        Type::FLOAT4 => scalar!(f32, ty, |v: f32| float_value(f64::from(v))),
        Type::BOOL => scalar!(bool, ty, Value::Bool),
        Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => {
            scalar!(String, &Type::TEXT, Value::String)
        }
        Type::INT8_ARRAY => array!(i64, ty, Value::from),
        Type::INT4_ARRAY => array!(i32, ty, Value::from),
        Type::INT2_ARRAY => array!(i16, ty, Value::from),
        Type::FLOAT8_ARRAY => array!(f64, ty, float_value),
        Type::FLOAT4_ARRAY => array!(f32, ty, |v: f32| float_value(f64::from(v))),
        Type::BOOL_ARRAY => array!(bool, ty, Value::Bool),
        Type::TEXT_ARRAY | Type::VARCHAR_ARRAY | Type::BPCHAR_ARRAY | Type::NAME_ARRAY => {
            array!(String, &Type::TEXT_ARRAY, Value::String)
        }
        // The text form of any other type is its SQL literal text.
        _ if !portal.parameter_format.is_binary(idx) => {
            scalar!(String, &Type::TEXT, Value::String)
        }
        _ => Err(user_err(format!(
            "parameter ${} has type {}, which has no binary decoding here; send it as text",
            idx + 1,
            ty.name()
        ))),
    }
}

/// Decode the `idx`-th bound parameter from a portal into a JSON value: by the type the
/// client encoded it with when that is known ([`bound_param_type`]), else by
/// [`guess_param`].
fn decode_param(portal: &Portal<PreparedStatement>, idx: usize) -> PgWireResult<serde_json::Value> {
    let Some((ty, declared)) = bound_param_type(portal, idx) else {
        return guess_param(portal, idx);
    };
    let value = decode_typed_param(portal, idx, &ty)?;
    // Describe reports a pgvector column as a float array; its SQL literal is the
    // pgvector text form `'[1,2,3]'`, not an `ARRAY[..]`.
    if !declared && ty == Type::FLOAT4_ARRAY && value.is_array() {
        return Ok(serde_json::Value::String(value.to_string()));
    }
    Ok(value)
}

/// Decode a parameter whose type neither the client nor Describe named, trying the
/// common Postgres types in turn (the formats psycopg3/asyncpg/JDBC/sqlx send for
/// int/float/text/bool). `Portal::parameter` handles BOTH the text and binary wire
/// formats per the portal's `parameter_format`, so this serves both. A NULL
/// parameter (`None`) decodes to JSON null. Unrecognized types fall back to a TEXT
/// decode so an exotic type still binds as its text rendering.
fn guess_param(portal: &Portal<PreparedStatement>, idx: usize) -> PgWireResult<serde_json::Value> {
    // Try INT8, then INT4, then FLOAT8, FLOAT4, BOOL, finally TEXT. The first type
    // whose decode succeeds wins; a NULL value short-circuits to JSON null.
    macro_rules! try_as {
        ($t:ty, $pgty:expr, $conv:expr) => {
            match portal.parameter::<$t>(idx, &$pgty) {
                Ok(Some(v)) => return Ok($conv(v)),
                Ok(None) => return Ok(serde_json::Value::Null),
                Err(_) => {}
            }
        };
    }
    try_as!(i64, Type::INT8, |v: i64| serde_json::Value::Number(
        v.into()
    ));
    try_as!(i32, Type::INT4, |v: i32| serde_json::Value::Number(
        (v as i64).into()
    ));
    try_as!(f64, Type::FLOAT8, |v: f64| serde_json::Number::from_f64(v)
        .map(serde_json::Value::Number)
        .unwrap_or(serde_json::Value::Null));
    try_as!(f32, Type::FLOAT4, |v: f32| serde_json::Number::from_f64(
        v as f64
    )
    .map(serde_json::Value::Number)
    .unwrap_or(serde_json::Value::Null));
    try_as!(bool, Type::BOOL, serde_json::Value::Bool);
    // Final fallback: TEXT.
    match portal.parameter::<String>(idx, &Type::TEXT) {
        Ok(Some(s)) => Ok(serde_json::Value::String(s)),
        Ok(None) => Ok(serde_json::Value::Null),
        Err(e) => Err(e),
    }
}

/// Substitute the portal's bound parameters into the prepared SQL, replacing each
/// `$N` placeholder with its bound value rendered as a SQL literal
/// (CONCEPT:MEDULLA-KG.query.describe). This is what lets the extended protocol reuse the EXACT
/// simple-query classify → read/write path: after substitution the statement is a
/// plain literal SQL string, identical to what `psql` would send. Scans the SQL
/// once, skipping `$N` inside single-quoted string literals so a literal `'$1'` is
/// left intact.
/// Copy a single-quoted string literal's body (starting just past the
/// already-copied opening quote) into `out`, byte for byte, unescaping
/// nothing (a doubled `''` is echoed as two quote chars, same as the source).
/// Split out of `substitute_params` (extract-method, cx/wD8) — same terms,
/// same order as before. Returns the index just past the closing quote.
fn copy_string_literal_body(bytes: &[u8], start: usize, out: &mut Vec<u8>) -> usize {
    let mut i = start;
    while i < bytes.len() {
        let b = bytes[i];
        out.push(b);
        if b == b'\'' {
            if i + 1 < bytes.len() && bytes[i + 1] == b'\'' {
                out.push(b'\'');
                i += 2;
                continue;
            }
            return i + 1;
        }
        i += 1;
    }
    i
}

/// The spliced statement as text. Placeholders and quotes are ASCII, so splicing bytes
/// never cuts a multi-byte character of the client's own SQL.
fn spliced_sql(bytes: Vec<u8>) -> PgWireResult<String> {
    String::from_utf8(bytes).map_err(|_| user_err("the statement is not valid UTF-8"))
}

/// Substitute one `$N` placeholder (digits starting at `start`) with its
/// bound param's SQL literal. Split out of `substitute_params`
/// (extract-method, cx/wD8) — same terms, same order as before. Returns the
/// index just past the placeholder's digits.
fn substitute_dollar_param(
    bytes: &[u8],
    start: usize,
    portal: &Portal<PreparedStatement>,
    out: &mut Vec<u8>,
) -> PgWireResult<usize> {
    let (n, j) = parse_dollar_param_digits(bytes, start);
    if n == 0 {
        return Err(user_err("parameter placeholders are 1-based ($1, $2, …)"));
    }
    let val = decode_param(portal, n - 1)?;
    out.extend_from_slice(json_to_sql_literal(&val).as_bytes());
    Ok(j)
}

fn substitute_params(sql: &str, portal: &Portal<PreparedStatement>) -> PgWireResult<String> {
    let bytes = sql.as_bytes();
    let mut out = Vec::with_capacity(sql.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            out.push(b'\'');
            i = copy_string_literal_body(bytes, i + 1, &mut out);
            continue;
        }
        if b == b'$' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            i = substitute_dollar_param(bytes, i + 1, portal, &mut out)?;
            continue;
        }
        out.push(b);
        i += 1;
    }
    spliced_sql(out)
}

#[async_trait]
impl ExtendedQueryHandler for EngineBackend {
    type Statement = PreparedStatement;
    type QueryParser = EngineQueryParser;

    fn query_parser(&self) -> Arc<Self::QueryParser> {
        self.parser.clone()
    }

    /// Parse and store a statement exactly as the trait default does, and record
    /// its name so `DISCARD ALL` can remove it (MEDULLA-DURABLE-KERNEL-R035.6).
    async fn on_parse<C>(
        &self,
        client: &mut C,
        message: pgwire::messages::extendedquery::Parse,
    ) -> PgWireResult<()>
    where
        C: ClientInfo
            + pgwire::api::ClientPortalStore
            + futures::Sink<pgwire::messages::PgWireBackendMessage>
            + Unpin
            + Send
            + Sync,
        C::PortalStore: pgwire::api::store::PortalStore<Statement = Self::Statement>,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        use futures::SinkExt as _;
        use pgwire::api::store::PortalStore as _;
        // Mirror the 0.43 trait default exactly (an empty query is stored as an
        // empty statement, like PostgreSQL) plus the R035.6 recording of named
        // statements for `DISCARD ALL`.
        let name = message
            .name
            .clone()
            .unwrap_or_else(|| pgwire::api::DEFAULT_NAME.to_owned());
        match StoredStatement::parse(client, &message, self.query_parser()).await? {
            Some(stmt) => {
                self.prepared_names.lock().insert(stmt.id.clone());
                client.portal_store().put_statement(Arc::new(stmt));
            }
            None => client.portal_store().put_empty_statement(&name),
        }
        client
            .send(pgwire::messages::PgWireBackendMessage::ParseComplete(
                pgwire::messages::extendedquery::ParseComplete::new(),
            ))
            .await?;
        Ok(())
    }

    /// Execute a bound portal (CONCEPT:MEDULLA-KG.query.describe). Substitutes the portal's
    /// parameters into the prepared SQL, then runs the SAME [`WireProtocol::execute`]
    /// core the simple-query path uses — so a prepared/parameterized statement from a
    /// real driver takes the identical classify → DataFusion-read / GraphTxn-write
    /// path. The portal's `result_column_format` is honoured so a binary-format client
    /// gets binary cells.
    async fn do_query<C>(
        &self,
        client: &mut C,
        portal: &Portal<Self::Statement>,
        _max_rows: usize,
    ) -> PgWireResult<Response>
    where
        C: ClientInfo
            + pgwire::api::ClientPortalStore
            + futures::Sink<pgwire::messages::PgWireBackendMessage>
            + Unpin
            + Send
            + Sync,
        C::PortalStore: pgwire::api::store::PortalStore<Statement = Self::Statement>,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        self.bind_startup_from_client(client).await?;
        let template = &portal.statement.statement.sql;
        let sql = substitute_params(template, portal)?;
        // MEDULLA-ENGINE-PARITY-R006.4: a read template reuses its cached classification;
        // every other kind (and a cached refusal) runs through `execute` unchanged.
        let cached_kind = self.prepared_kind(template).await;
        // MEDULLA-DURABLE-KERNEL-R035.5: the statement's cancellation scope.
        let statement = cancel::StatementCancel::begin(&self.session);
        let outcome = match cached_kind {
            Ok(StatementKind::Read | StatementKind::Explain) => {
                self.session.execute_read(&sql).await
            }
            _ => self.session.execute(&sql).await,
        };
        statement.finish();
        let outcome = outcome.map_err(wire_err_to_pg)?;
        if is_discard_all(&sql) {
            self.discard_client_statements(client);
        }
        Ok(outcome_to_response(
            outcome,
            Some(&portal.result_column_format),
        ))
    }

    /// Describe a parsed-but-unbound statement (CONCEPT:MEDULLA-KG.query.describe): report concrete
    /// parameter type OIDs (resolved against the node column schema, so a real
    /// driver can encode typed params) AND the result column schema. Params are not
    /// yet bound, so the result schema is derived from the SQL with each `$N`
    /// replaced by a typed dummy (a runnable read shape) — schema-on-read needs to
    /// execute to know a read's columns, and a placeholder does not change the columns.
    async fn do_describe_statement<C>(
        &self,
        client: &mut C,
        target: &StoredStatement<Self::Statement>,
    ) -> PgWireResult<DescribeStatementResponse>
    where
        C: ClientInfo
            + pgwire::api::ClientPortalStore
            + futures::Sink<pgwire::messages::PgWireBackendMessage>
            + Unpin
            + Send
            + Sync,
        C::PortalStore: pgwire::api::store::PortalStore<Statement = Self::Statement>,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        self.bind_startup_from_client(client).await?;
        let graph = self.session.current_graph();
        let sql = &target.statement.sql;
        let inferred = self.param_type_oids(&graph, sql).await?;
        let param_types = reported_param_types(target, &inferred);
        // The first report stands: a client encodes every later Bind by it.
        let param_types = target
            .statement
            .described
            .get_or_init(|| param_types)
            .clone();
        // Substitute `$N` → a TYPED dummy literal for the schema-derivation run
        // (params unbound here), so the read keeps its real projection schema.
        let dummy_sql = replace_placeholders_with_dummy(sql, &param_types)?;
        let fields = self.describe_result_columns(&graph, &dummy_sql).await?;
        Ok(DescribeStatementResponse::new(param_types, fields))
    }

    /// Describe a bound portal (CONCEPT:MEDULLA-KG.query.describe): report the result column schema
    /// for THIS binding. The params ARE bound, so we substitute them into the SQL
    /// (the same `substitute_params` the execute path uses) and derive the columns
    /// from that concrete statement, honouring the portal's result column format.
    async fn do_describe_portal<C>(
        &self,
        client: &mut C,
        target: &Portal<Self::Statement>,
    ) -> PgWireResult<DescribePortalResponse>
    where
        C: ClientInfo
            + pgwire::api::ClientPortalStore
            + futures::Sink<pgwire::messages::PgWireBackendMessage>
            + Unpin
            + Send
            + Sync,
        C::PortalStore: pgwire::api::store::PortalStore<Statement = Self::Statement>,
        C::Error: std::fmt::Debug,
        PgWireError: From<<C as futures::Sink<pgwire::messages::PgWireBackendMessage>>::Error>,
    {
        self.bind_startup_from_client(client).await?;
        let graph = self.session.current_graph();
        let sql = substitute_params(&target.statement.statement.sql, target)?;
        let mut fields = self.describe_result_columns(&graph, &sql).await?;
        // Re-stamp each field with the portal's requested wire format (text/binary).
        for (i, f) in fields.iter_mut().enumerate() {
            let fmt = target.result_column_format.format_for(i);
            *f = FieldInfo::new(f.name().to_owned(), None, None, f.datatype().clone(), fmt);
        }
        Ok(DescribePortalResponse::new(fields))
    }
}

/// One type per `$N` of the statement: the type the client declared in `Parse`, else the
/// inferred one, else TEXT.
fn reported_param_types(
    target: &StoredStatement<PreparedStatement>,
    inferred: &[Type],
) -> Vec<Type> {
    (0..target.statement.param_count)
        .map(|idx| {
            let declared = target.parameter_types.get(idx).cloned().flatten();
            declared
                .filter(|ty| *ty != Type::UNKNOWN)
                .or_else(|| inferred.get(idx).cloned())
                .unwrap_or(Type::TEXT)
        })
        .collect()
}

/// Replace each `$N` placeholder with a TYPED dummy literal for the unbound-statement
/// Describe path (CONCEPT:MEDULLA-KG.query.describe). The result columns of a read depend only on its
/// projection + FROM, not the param VALUES — but a degenerate placeholder like `NULL`
/// changes the query's typing (e.g. `WHERE rank > NULL` makes DataFusion fold the
/// scan to an EMPTY, column-less result, which would mis-describe the schema). A typed
/// dummy (`0` / `0.0` / `FALSE` / `''`) keeps the predicate well-typed so the real
/// projection schema survives. `param_oids[k]` is the resolved OID of `$(k+1)`; an
/// out-of-range / unknown param defaults to the empty-text literal. Skips `$N` inside
/// single-quoted string literals.
/// The dummy SQL literal for a `$N` placeholder's inferred param type. Split
/// out of `replace_placeholders_with_dummy` (extract-method, cx/wD8) — same
/// terms, same order as before.
fn dummy_literal_for_param(param_oids: &[Type], idx: usize) -> &'static str {
    match param_oids.get(idx) {
        Some(t) if *t == Type::INT8 || *t == Type::INT4 => "0",
        Some(t) if *t == Type::FLOAT8 || *t == Type::FLOAT4 => "0.0",
        Some(t) if *t == Type::BOOL => "FALSE",
        _ => "''",
    }
}

fn replace_placeholders_with_dummy(sql: &str, param_oids: &[Type]) -> PgWireResult<String> {
    let bytes = sql.as_bytes();
    let mut out = Vec::with_capacity(sql.len());
    let mut i = 0usize;
    while i < bytes.len() {
        let b = bytes[i];
        if b == b'\'' {
            out.push(b'\'');
            i = copy_string_literal_body(bytes, i + 1, &mut out);
            continue;
        }
        if b == b'$' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            let (n, j) = parse_dollar_param_digits(bytes, i + 1);
            // `$N` is 1-based.
            out.extend_from_slice(
                dummy_literal_for_param(param_oids, n.saturating_sub(1)).as_bytes(),
            );
            i = j;
            continue;
        }
        out.push(b);
        i += 1;
    }
    spliced_sql(out)
}

/// The PER-CONNECTION handler factory. pgwire calls `simple_query_handler()` and
/// `extended_query_handler()` ONCE EACH per connection, so to keep the connection's
/// `SET graph` selection (and the one-time startup-graph latch) consistent across
/// BOTH protocols, this factory holds a SINGLE shared `EngineBackend` and returns
/// it from both slots. A fresh factory is built per accepted connection in `serve`,
/// so two connections never share a backend (their `SET graph` stays isolated).
struct EngineBackendFactory {
    backend: Arc<EngineBackend>,
    /// The resolved auth mode + the engine secret, used to build the per-connection
    /// startup handler (CONCEPT:MEDULLA-KG.query.concept-13). The SCRAM handler holds per-connection
    /// SASL state, so a FRESH one is built in `startup_handler()` (called once per
    /// connection — a fresh factory is created per accepted connection in `serve`).
    auth_mode: PgWireAuthMode,
    auth_secret: String,
    /// The validated server certificate, retained solely for SCRAM channel
    /// binding (`SCRAM-SHA-256-PLUS`) on this connection.
    tls_certificate_pem: Option<Arc<Vec<u8>>>,
    /// The listener's one registry of live connections (MEDULLA-DURABLE-KERNEL-R035.5),
    /// shared by every connection's factory: login registers into it and a cancel
    /// request, which arrives on its own connection, looks the target up in it.
    connections: Arc<pgwire::api::ConnectionManager>,
    /// The listener's wire logins (MEDULLA-ENGINE-PARITY-R007.4), shared by every connection.
    logins: Arc<dyn medulla_wire_core::sql_wire_auth::WireLoginSource>,
}

impl EngineBackendFactory {
    fn new(
        state: Arc<RwLock<ServerState>>,
        default_graph: String,
        (auth_mode, auth_secret): (PgWireAuthMode, String),
        tls_certificate_pem: Option<Arc<Vec<u8>>>,
        connections: Arc<pgwire::api::ConnectionManager>,
        activity: Arc<medulla_wire_core::wire::activity::WireActivity>,
        logins: Arc<dyn medulla_wire_core::sql_wire_auth::WireLoginSource>,
    ) -> Self {
        Self {
            backend: Arc::new(EngineBackend::new(
                state,
                default_graph,
                activity,
                logins.clone(),
            )),
            auth_mode,
            auth_secret,
            tls_certificate_pem,
            connections,
            logins,
        }
    }
}

impl message_loop::ReplicationHost for Arc<EngineBackendFactory> {
    fn replication_backend(&self) -> Arc<EngineBackend> {
        self.backend.clone()
    }
}

impl PgWireServerHandlers for EngineBackendFactory {
    fn simple_query_handler(&self) -> Arc<impl SimpleQueryHandler> {
        self.backend.clone()
    }

    fn extended_query_handler(&self) -> Arc<impl ExtendedQueryHandler> {
        // SAME instance as the simple handler — prepared statements/portals live in
        // the per-connection `PortalStore` pgwire threads through, while the shared
        // backend keeps `SET graph` / startup resolution consistent across protocols.
        self.backend.clone()
    }

    fn startup_handler(&self) -> Arc<impl StartupHandler> {
        // Mandatory SCRAM, resolved once at serve() startup. A fresh handler per
        // connection: the SCRAM SASL state machine is per-conn.
        Arc::new(auth::EngineStartupHandler::new(
            self.auth_mode,
            &self.auth_secret,
            self.tls_certificate_pem
                .as_ref()
                .map(|certificate| certificate.as_slice()),
            self.logins.clone(),
            self.connections.clone(),
        ))
    }

    fn copy_handler(&self) -> Arc<impl pgwire::api::copy::CopyHandler> {
        // SAME shared backend instance (CONCEPT:MEDULLA-KG.query.register-each-user-table) so `COPY … FROM STDIN`'s
        // per-connection copy state is the one the query handler set up.
        self.backend.clone()
    }

    fn cancel_handler(&self) -> Arc<impl pgwire::api::cancel::CancelHandler> {
        // MEDULLA-DURABLE-KERNEL-R035.5: delegate to the listener's registry.
        Arc::new(cancel::EngineCancelHandler::new(self.connections.clone()))
    }

    // `error_handler` uses the `PgWireServerHandlers` trait default (NoopHandler).
}

/// Bind `addr` and serve pgwire connections until the process exits. Spawned by
/// `main.rs` only when built `--features pgwire` AND `MEDULLA_PGWIRE_ADDR`
/// is set. The default graph is read once from `MEDULLA_PGWIRE_GRAPH`
/// (falling back to `__commons__`). Native TLS/mTLS is enabled by the
/// `MEDULLA_PGWIRE_TLS_*` environment variables; loopback remains
/// plaintext-compatible when those variables are absent.
pub async fn serve(addr: &str, state: Arc<RwLock<ServerState>>) -> std::io::Result<()> {
    // Resolve the auth mode once from the engine secret + env (CONCEPT:MEDULLA-KG.query.concept-13).
    let auth_secret = state.read().await.auth_secret.clone();
    let auth_mode = PgWireAuthMode::resolve(&auth_secret)?;
    serve_with_auth(addr, state, auth_mode).await
}

/// `serve` with an EXPLICIT auth mode (CONCEPT:MEDULLA-KG.query.concept-13). `serve` resolves the mode
/// from the env + engine secret and delegates here; integration tests call this
/// directly so they pin the secure mode deterministically without a process-global
/// env toggle (tests run in parallel).
pub async fn serve_with_auth(
    addr: &str,
    state: Arc<RwLock<ServerState>>,
    auth_mode: PgWireAuthMode,
) -> std::io::Result<()> {
    let auth_secret = state.read().await.auth_secret.clone();
    let prepared = prepare_startup_policy(addr, auth_secret, auth_mode).await?;
    serve_prepared(state, prepared).await
}

/// Consume startup state prepared before task detachment and serve pgwire until
/// the process exits. Callers cannot construct or clone the private TLS state.
pub async fn serve_prepared(
    state: Arc<RwLock<ServerState>>,
    prepared: PreparedPgWireListener,
) -> std::io::Result<()> {
    let PreparedPgWireListener {
        addr,
        auth_mode,
        auth_secret,
        tls_material,
        mtls,
    } = prepared;
    let default_graph =
        std::env::var(PGWIRE_GRAPH_ENV).unwrap_or_else(|_| "__commons__".to_string());
    let persist_dir = state.read().await.persist_dir.clone();
    // Once native TLS is configured, do not permit a plaintext downgrade even
    // on loopback. The safe plaintext exception is only the explicit no-TLS
    // loopback default.
    let require_tls = tls_material.is_some();
    medulla_server_auth::sql_tables::validate_served_configuration(
        persist_dir.as_deref().map(std::path::Path::new),
    )?;
    let listener = TcpListener::bind(&addr).await?;
    tracing::info!(
        "pgwire: serving Postgres wire protocol (addr='{}', tls={}, mtls={}, default graph '{}', auth={}, simple+extended)",
        addr,
        tls_material.is_some(),
        mtls,
        default_graph,
        auth_mode.as_str()
    );
    let startup_timeout = Duration::from_millis(
        medulla_server_api_knob_config::knob_config::knobs().pgwire_startup_timeout_ms,
    );
    // MEDULLA-DURABLE-KERNEL-R035.5: one registry of live connections per listener.
    let connections = Arc::new(pgwire::api::ConnectionManager::new());
    // MEDULLA-DURABLE-KERNEL-R035.3.2: one registry of session activity rows per listener.
    let activity = Arc::new(medulla_wire_core::wire::activity::WireActivity::default());
    // MEDULLA-ENGINE-PARITY-R007.4: one wire-login lookup per listener, the identity store behind
    // a cache of `wire_login.cache_ttl_s` seconds, shared by every connection.
    let logins: Arc<dyn medulla_wire_core::sql_wire_auth::WireLoginSource> =
        Arc::new(medulla_wire_core::sql_wire_auth::CachedWireLogins::new(
            Arc::new(auth::IdentityStoreWireLogins::new(state.clone())),
            medulla_server_api_knob_config::knob_config::knobs().wire_login_cache_ttl_s,
        ));
    let door = FrontDoor::configured();
    loop {
        let (socket, peer) = listener.accept().await?;
        let Some(arrival) = door.admit() else {
            continue;
        };
        // A FRESH factory (and thus a fresh shared `EngineBackend`) per connection,
        // so each connection's `SET graph` is isolated.
        let factory = Arc::new(EngineBackendFactory::new(
            state.clone(),
            default_graph.clone(),
            (auth_mode, auth_secret.clone()),
            tls_material
                .as_ref()
                .map(|(_, certificate_pem)| certificate_pem.clone()),
            connections.clone(),
            activity.clone(),
            logins.clone(),
        ));
        let tls_acceptor = tls_material.as_ref().map(|(acceptor, _)| acceptor.clone());
        tokio::spawn(async move {
            if require_tls {
                match client_requested_tls(&socket, startup_timeout).await {
                    Ok(true) => {}
                    Ok(false) => {
                        tracing::warn!(
                            "pgwire rejected plaintext connection from {peer}; native TLS is required"
                        );
                        return;
                    }
                    Err(e) => {
                        tracing::warn!("pgwire TLS preflight from {peer} failed: {e}");
                        return;
                    }
                }
            }
            if let Err(e) = message_loop::serve_connection(
                socket,
                tls_acceptor,
                factory,
                (startup_timeout, arrival),
            )
            .await
            {
                tracing::warn!("pgwire connection from {peer} ended with error: {e}");
            }
        });
    }
}

#[cfg(test)]
mod tls_policy_tests {
    use super::*;

    fn tls_config(cert_path: &Path) -> PgWireTlsConfig {
        PgWireTlsConfig {
            cert_path: cert_path.to_string_lossy().into_owned(),
            key_path: cert_path.to_string_lossy().into_owned(),
            client_ca_path: None,
        }
    }

    async fn tls_build_error(config: PgWireTlsConfig) -> std::io::Error {
        match build_tls_material(config).await {
            Ok(_) => panic!("expected TLS material build to fail"),
            Err(error) => error,
        }
    }

    #[test]
    fn pgwire_address_defaults_remain_loopback_safe() {
        assert_eq!(
            resolve_listener_addr(Some("on"), "127.0.0.1:5433"),
            Some("127.0.0.1:5433".to_owned())
        );
        assert_eq!(
            resolve_listener_addr(Some("5434"), "127.0.0.1:5433"),
            Some("127.0.0.1:5434".to_owned())
        );
        assert_eq!(resolve_listener_addr(Some("off"), "127.0.0.1:5433"), None);
    }

    #[test]
    fn explicit_remote_address_is_left_for_tls_policy() {
        assert_eq!(
            resolve_listener_addr(Some("0.0.0.0:5433"), "127.0.0.1:5433"),
            Some("0.0.0.0:5433".to_owned())
        );
        assert!(addr_is_loopback("127.0.0.1:5433"));
        assert!(addr_is_loopback("[::1]:5433"));
        assert!(!addr_is_loopback("0.0.0.0:5433"));
    }

    #[test]
    fn remote_listener_requires_tls_and_verified_scram() {
        assert!(validate_startup_policy_with_tls(
            "0.0.0.0:5433",
            "secret",
            PgWireAuthMode::Scram,
            None,
        )
        .is_err());
        assert!(validate_startup_policy_with_tls(
            "127.0.0.1:5433",
            "",
            PgWireAuthMode::Scram,
            None,
        )
        .is_err());
    }

    #[tokio::test(flavor = "current_thread")]
    async fn tls_material_build_runs_once_off_the_async_reactor() {
        use std::sync::atomic::{AtomicUsize, Ordering};

        let reactor_thread = std::thread::current().id();
        let calls = Arc::new(AtomicUsize::new(0));
        let calls_in_worker = calls.clone();
        let (entered_barrier, entered) = tokio::sync::oneshot::channel();
        let (release_barrier, release) = std::sync::mpsc::sync_channel(0);
        let config = PgWireTlsConfig {
            cert_path: "unused-cert".to_owned(),
            key_path: "unused-key".to_owned(),
            client_ca_path: None,
        };

        let loader = tokio::spawn(run_tls_material_job(config, move |_| {
            assert_ne!(std::thread::current().id(), reactor_thread);
            calls_in_worker.fetch_add(1, Ordering::SeqCst);
            entered_barrier.send(()).expect("signal worker entry");
            medulla_kernel::test_rendezvous::recv_within(
                &release,
                "the async side releasing the TLS-material worker",
            );
            Err(Error::new(ErrorKind::InvalidInput, "test TLS failure"))
        }));

        entered.await.expect("blocking worker entered");
        assert_eq!(calls.load(Ordering::SeqCst), 1);
        release_barrier.send(()).expect("release blocking worker");
        let outcome = loader.await.expect("TLS loader task joined");
        match outcome {
            Ok(_) => panic!("expected injected TLS failure"),
            Err(error) => assert_eq!(error.to_string(), "test TLS failure"),
        }
        assert_eq!(calls.load(Ordering::SeqCst), 1);
    }

    #[tokio::test(flavor = "current_thread")]
    async fn missing_tls_material_fails_closed() {
        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let error = tls_build_error(tls_config(&directory.path().join("missing.pem"))).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate unavailable");
    }

    #[tokio::test(flavor = "current_thread")]
    async fn missing_tls_material_fails_listener_startup_preparation() {
        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let config = tls_config(&directory.path().join("missing.pem"));
        let outcome = prepare_startup_policy_with_tls(
            "127.0.0.1:5433",
            "secret".to_owned(),
            PgWireAuthMode::Scram,
            Some(config),
        )
        .await;
        match outcome {
            Ok(_) => panic!("expected listener startup preparation to fail"),
            Err(error) => {
                assert_eq!(error.kind(), ErrorKind::InvalidInput);
                assert_eq!(error.to_string(), "pgwire TLS certificate unavailable");
            }
        }
    }

    #[test]
    fn engine_startup_awaits_tls_preparation_before_listener_detachment() {
        let main_source = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../../src/main.rs"));
        let listener_start = main_source
            .find("async fn spawn_pgwire_listener(")
            .expect("pgwire startup function");
        let listener_end = main_source[listener_start..]
            .find("async fn spawn_sqlite_listener(")
            .map(|offset| listener_start + offset)
            .expect("next startup function");
        let listener_source = &main_source[listener_start..listener_end];
        let preparation = listener_source
            .find("let prepared_pgwire =")
            .expect("production TLS preparation");
        let awaited = listener_source[preparation..]
            .find(".await?;")
            .map(|offset| preparation + offset)
            .expect("startup awaits TLS preparation");
        let detachment = listener_source
            .find("tokio::spawn(async move {")
            .expect("pgwire listener detachment");

        assert!(preparation < awaited && awaited < detachment);
        assert!(listener_source[detachment..].contains("serve_prepared(pg_state, prepared_pgwire)"));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn malformed_tls_material_fails_closed() {
        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let cert_path = directory.path().join("malformed.pem");
        tokio::fs::write(&cert_path, b"not a certificate")
            .await
            .expect("write malformed certificate");

        let error = tls_build_error(tls_config(&cert_path)).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate invalid");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn symlinked_tls_material_fails_closed() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let target_path = directory.path().join("target.pem");
        let cert_path = directory.path().join("certificate.pem");
        tokio::fs::write(&target_path, b"not a certificate")
            .await
            .expect("write symlink target");
        symlink(&target_path, &cert_path).expect("create certificate symlink");

        let error = tls_build_error(tls_config(&cert_path)).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate unavailable");
    }

    #[cfg(unix)]
    #[tokio::test(flavor = "current_thread")]
    async fn same_inode_symlink_swap_fails_closed() {
        use std::os::unix::fs::symlink;

        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let configured_path = directory.path().join("certificate.pem");
        let relocated_path = directory.path().join("relocated.pem");
        tokio::fs::write(&configured_path, b"not a certificate")
            .await
            .expect("write initial certificate path");
        tokio::fs::rename(&configured_path, &relocated_path)
            .await
            .expect("relocate original inode");
        symlink(&relocated_path, &configured_path).expect("swap configured path to symlink");

        let error = tls_build_error(tls_config(&configured_path)).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate unavailable");
    }

    #[cfg(target_os = "linux")]
    #[tokio::test(flavor = "current_thread")]
    async fn fifo_tls_material_fails_closed_as_non_regular() {
        use rustix::fs::{mkfifoat, open, Mode, OFlags, CWD};

        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let fifo_path = directory.path().join("certificate.pem");
        mkfifoat(CWD, &fifo_path, Mode::RUSR | Mode::WUSR).expect("create certificate FIFO");
        let _fifo_anchor = open(
            &fifo_path,
            OFlags::RDWR | OFlags::CLOEXEC | OFlags::NONBLOCK,
            Mode::empty(),
        )
        .expect("open FIFO anchor without blocking");

        let error = tls_build_error(tls_config(&fifo_path)).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate unavailable");
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn tls_file_descriptor_is_nonblocking() {
        use rustix::fs::{fcntl_getfl, OFlags};

        let cert = tempfile::NamedTempFile::new().expect("temporary certificate fixture");
        let file = open_tls_file(cert.path(), "unavailable").expect("open certificate fixture");
        let flags = fcntl_getfl(&file).expect("inspect opened certificate flags");
        assert!(flags.contains(OFlags::NONBLOCK));
    }

    #[tokio::test(flavor = "current_thread")]
    async fn oversized_tls_material_fails_closed() {
        let directory = tempfile::tempdir().expect("temporary TLS directory");
        let cert_path = directory.path().join("oversized.pem");
        tokio::fs::write(&cert_path, vec![b'x'; MAX_TLS_PEM_BYTES as usize + 1])
            .await
            .expect("write oversized certificate");

        let error = tls_build_error(tls_config(&cert_path)).await;
        assert_eq!(error.kind(), ErrorKind::InvalidInput);
        assert_eq!(error.to_string(), "pgwire TLS certificate invalid");
    }
}

#[cfg(test)]
mod copy_tests {
    //! Unit tests for the `COPY … FROM STDIN` decoders + a full decode→ingest proving
    //! "COPY ingests N rows" deterministically (CONCEPT:MEDULLA-KG.query.register-each-user-table), without a socket.
    use super::*;
    use medulla_tables::{schema::Column, schema::ColumnType, schema::TableSchema};

    fn items_schema() -> TableSchema {
        TableSchema::new(
            "items",
            vec![
                {
                    let mut c = Column::new("id", ColumnType::BigInt, false, true);
                    c.serial = true;
                    c
                },
                {
                    let mut c = Column::new("sku", ColumnType::Text, false, false);
                    c.unique = true;
                    c
                },
                Column::new("qty", ColumnType::Int, true, false),
            ],
        )
    }

    fn copy_state(format: CopyFormat, buf: &[u8], header: bool) -> CopyState {
        CopyState {
            table: "items".into(),
            columns: vec!["sku".into(), "qty".into()],
            format,
            delimiter: None,
            header,
            buf: buf.to_vec(),
        }
    }

    #[test]
    fn csv_decode_and_ingest_n_rows() {
        let schema = items_schema();
        let st = copy_state(
            CopyFormat::Csv,
            b"sku,qty\nAAPL,1\nMSFT,2\n\"x,y\",3\n",
            true,
        );
        let rows = decode_copy_rows(&st, &schema).unwrap();
        assert_eq!(rows.len(), 3, "header skipped, 3 data rows");
        assert_eq!(rows[0][0], serde_json::json!("AAPL"));
        assert_eq!(rows[0][1], serde_json::json!(1));
        assert_eq!(
            rows[2][0],
            serde_json::json!("x,y"),
            "quoted comma preserved"
        );

        // Ingest into a real store: SERIAL id auto-fills, all 3 rows land.
        let (store, _p) = medulla_kernel::store_authority::open_ephemeral_sql_store().unwrap();
        store.create_table(&schema, false).unwrap();
        let n = store.insert_rows("items", st.columns(), &rows).unwrap();
        assert_eq!(n, 3, "COPY ingested 3 rows");
        let scanned = store.scan("items").unwrap();
        assert_eq!(scanned.len(), 3);
    }

    #[test]
    fn text_format_null_marker() {
        let schema = items_schema();
        let st = copy_state(CopyFormat::Text, b"AAPL\t1\nMSFT\t\\N\n", false);
        let rows = decode_copy_rows(&st, &schema).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1][1], serde_json::Value::Null, "\\N ⇒ NULL");
    }

    #[test]
    fn binary_format_decodes_rows() {
        // Two rows of (text sku, int4 qty) in the PGCOPY binary format.
        let mut buf: Vec<u8> = Vec::new();
        buf.extend_from_slice(b"PGCOPY\n\xff\r\n\0");
        buf.extend_from_slice(&0u32.to_be_bytes()); // flags
        buf.extend_from_slice(&0u32.to_be_bytes()); // header ext length
        for (sku, qty) in [("AAPL", 1i32), ("MSFT", 2)] {
            buf.extend_from_slice(&2i16.to_be_bytes()); // field count
            buf.extend_from_slice(&(sku.len() as i32).to_be_bytes());
            buf.extend_from_slice(sku.as_bytes());
            buf.extend_from_slice(&4i32.to_be_bytes());
            buf.extend_from_slice(&qty.to_be_bytes());
        }
        buf.extend_from_slice(&(-1i16).to_be_bytes()); // trailer

        let schema = items_schema();
        let st = copy_state(CopyFormat::Binary, &buf, false);
        let rows = decode_copy_rows(&st, &schema).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0][0], serde_json::json!("AAPL"));
        assert_eq!(rows[1][1], serde_json::json!(2));
    }
}

#[cfg(test)]
mod tag_tests {
    //! CommandComplete tag framing (libpq compatibility): INSERT must carry the
    //! always-zero oid field (`INSERT 0 <n>`), while UPDATE/DELETE/SELECT are
    //! `<verb> <n>` with no oid field.
    use super::*;
    use pgwire::messages::response::CommandComplete;

    /// Render the CommandComplete tag string a client would see for a given outcome.
    fn tag_string(outcome: WireOutcome) -> String {
        match outcome_to_response(outcome, None) {
            Response::Execution(tag) => CommandComplete::from(tag).tag,
            other => panic!("expected Response::Execution, got {other:?}"),
        }
    }

    #[test]
    fn insert_tag_has_leading_zero_oid() {
        // libpq expects `INSERT 0 <n>` — the leading 0 is the always-zero oid field.
        assert_eq!(
            tag_string(WireOutcome::command_rows("INSERT", 2)),
            "INSERT 0 2"
        );
        assert_eq!(
            tag_string(WireOutcome::command_rows("INSERT", 0)),
            "INSERT 0 0"
        );
    }

    #[test]
    fn update_delete_select_tags_have_no_oid() {
        // Non-INSERT verbs are `<verb> <n>` — no oid field.
        assert_eq!(
            tag_string(WireOutcome::command_rows("UPDATE", 3)),
            "UPDATE 3"
        );
        assert_eq!(
            tag_string(WireOutcome::command_rows("DELETE", 1)),
            "DELETE 1"
        );
        assert_eq!(
            tag_string(WireOutcome::command_rows("SELECT", 5)),
            "SELECT 5"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Arc, Portal, PreparedStatement, StoredStatement, Type};
    use pgwire::messages::extendedquery::Bind;
    use {
        medulla_catalog_source_types::engine_capabilities::EngineCapabilities,
        medulla_catalog_source_types::engine_capabilities::PG_SERVER_VERSION,
    };

    // spec: MEDULLA-ENGINE-PARITY-R020.2
    #[test]
    fn startup_parameters_come_from_the_capability_report() {
        let provider = super::auth::startup_parameters();
        for (name, value) in EngineCapabilities::for_build(true, false, None).wire_parameters() {
            let reported = match name {
                "server_version" => provider.server_version.clone(),
                "server_encoding" => provider.server_encoding.clone(),
                "client_encoding" => provider.client_encoding.clone().unwrap_or_default(),
                "integer_datetimes" => if provider.integer_datetimes {
                    "on"
                } else {
                    "off"
                }
                .to_string(),
                other => panic!("unexpected startup parameter {other}"),
            };
            assert_eq!(reported, value, "{name}");
        }
        assert_eq!(provider.server_version, PG_SERVER_VERSION);
    }

    /// `sql` prepared with the `declared` types and bound to binary `values`.
    fn binary_portal(
        sql: &str,
        declared: Vec<Option<Type>>,
        values: Vec<Option<Vec<u8>>>,
    ) -> Portal<PreparedStatement> {
        let statement = PreparedStatement {
            sql: sql.to_string(),
            param_count: super::count_params(sql),
            described: Arc::default(),
        };
        let stored = StoredStatement::new("s".to_string(), statement, declared);
        let values = values.into_iter().map(|v| v.map(Into::into)).collect();
        let bind = Bind::new(None, None, vec![1], values, vec![]);
        Portal::try_new(&bind, Arc::new(stored)).unwrap()
    }

    /// The PostgreSQL binary form of a one-dimensional `text[]`.
    fn binary_text_array(items: &[Option<&str>]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend(i32::from(!items.is_empty()).to_be_bytes());
        out.extend(i32::from(items.contains(&None)).to_be_bytes());
        out.extend(Type::TEXT.oid().to_be_bytes());
        if !items.is_empty() {
            out.extend((items.len() as i32).to_be_bytes());
            out.extend(1i32.to_be_bytes());
        }
        for item in items {
            match item {
                Some(text) => {
                    out.extend((text.len() as i32).to_be_bytes());
                    out.extend(text.as_bytes());
                }
                None => out.extend((-1i32).to_be_bytes()),
            }
        }
        out
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_declared_text_array_binds_as_an_array_literal() {
        let sql = "SELECT cardinality($1::text[])";
        let none: &[Option<&str>] = &[];
        for (items, expected) in [
            (none, "SELECT cardinality(ARRAY[]::text[])"),
            (
                &[Some("public"), Some("o'k"), None][..],
                "SELECT cardinality(ARRAY['public','o''k',NULL]::text[])",
            ),
        ] {
            let portal = binary_portal(
                sql,
                vec![Some(Type::TEXT_ARRAY)],
                vec![Some(binary_text_array(items))],
            );
            assert_eq!(super::substitute_params(sql, &portal).unwrap(), expected);
        }
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_binary_text_value_is_never_read_as_a_number() {
        let sql = "SELECT id FROM t WHERE name = $1 AND note = 'é'";
        let expected = "SELECT id FROM t WHERE name = 'abcd' AND note = 'é'";
        let declared = binary_portal(sql, vec![Some(Type::TEXT)], vec![Some(b"abcd".to_vec())]);
        assert_eq!(super::substitute_params(sql, &declared).unwrap(), expected);

        let described = binary_portal(sql, vec![], vec![Some(b"abcd".to_vec())]);
        let types = super::reported_param_types(&described.statement, &[Type::TEXT]);
        described.statement.statement.described.set(types).unwrap();
        assert_eq!(super::substitute_params(sql, &described).unwrap(), expected);
    }

    // spec: MEDULLA-DURABLE-KERNEL-R035.2
    #[test]
    fn a_binary_type_without_a_decoder_is_refused_by_name() {
        let sql = "SELECT $1";
        let portal = binary_portal(sql, vec![Some(Type::POINT)], vec![Some(vec![0; 16])]);
        let error = super::substitute_params(sql, &portal).unwrap_err();
        assert!(error.to_string().contains("point"), "{error}");
    }
}
