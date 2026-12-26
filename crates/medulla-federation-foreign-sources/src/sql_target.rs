//! The one way to a SQL connection (MEDULLA-FEDERATED-QUERY-R043).
//!
//! The address of a SQL source is parsed once, into the options the driver connects with. The
//! outbound rules read the host and the port from those finished options, and the connection
//! uses the same options. So the check and the driver cannot read one address in two ways.
//!
//! The name of the server is looked up once. The outbound rules judge every address of that
//! answer, and the driver dials one of them; it makes no lookup of its own. The name stays the
//! one the certificate of the server is checked for (MEDULLA-FEDERATED-QUERY-R043.2).
//!
//! A connection uses TLS and checks the certificate and the name of the server. A weaker mode is
//! a word of the one address, and no mode falls back to plain text
//! (MEDULLA-FEDERATED-QUERY-R043.1).
//!
//! An address takes nothing from the engine's own environment. The PostgreSQL driver fills
//! what an address leaves out from `PG*` variables and from a password file; every such value
//! is set here instead, or the address is refused.

use std::io::Read;
use std::net::{IpAddr, SocketAddr};
use std::path::Path;
use std::time::Duration;

use medulla_attached_source_types::allowed_files::{self, FOREIGN_SQL_ALLOWED_ROOTS};
use medulla_attached_source_types::source_refusals::{SOURCE_TLS_REQUIRED, TLS_REFUSAL};
use medulla_method_contract::readiness_report::{
    note_source_refused, source_registered, source_removed,
};
use sqlx::mysql::{
    MySqlConnectOptions, MySqlConnection, MySqlPool, MySqlPoolOptions, MySqlSslMode,
};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions, PgSslMode};
use sqlx::{ConnectOptions, Connection};

use crate::federation_ssrf::{check_sql_host, look_up, OutboundAllow};

const REFUSED: &str = "federation: SQL destination is not allowed";
const INVALID: &str = "federation: invalid SQL connection configuration";

/// The parameters a PostgreSQL address may carry.
const POSTGRES_PARAMETERS: &[&str] = &[
    "sslmode",
    "ssl-mode",
    "sslrootcert",
    "statement-cache-capacity",
    "dbname",
    "application_name",
];

/// The parameters a MySQL or MariaDB address may carry.
const MYSQL_PARAMETERS: &[&str] = &[
    "sslmode",
    "ssl-mode",
    "ssl-ca",
    "statement-cache-capacity",
    "charset",
    "collation",
    "timezone",
    "time-zone",
];

/// The variables whose values the PostgreSQL driver takes and offers no way to take back.
const POSTGRES_VARIABLES: &[&str] = &["PGSSLROOTCERT", "PGSSLCERT", "PGSSLKEY", "PGOPTIONS"];

/// The longest certificate authority file an address may name.
const MAX_AUTHORITY_BYTES: u64 = 1024 * 1024;

/// How a connection to a SQL source is secured.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SqlSecurity {
    /// TLS; the certificate is checked for the name of the server. The default.
    Verified,
    /// TLS without any check of the certificate.
    Unverified,
    /// No TLS.
    PlainText,
}

impl SqlSecurity {
    /// The word every description of a source shows.
    pub fn word(self) -> &'static str {
        match self {
            Self::Verified => "verified",
            Self::Unverified => "unverified",
            Self::PlainText => "plain_text",
        }
    }

    /// The mode the address `dsn` names, or `None` for an address that is refused.
    pub fn of(dsn: &str) -> Option<Self> {
        let url = url::Url::parse(dsn).ok()?;
        Self::of_url(&url, is_postgres(&url)?).ok()
    }

    /// Read the one `sslmode` of `url`. A mode that can fall back to plain text is refused.
    fn of_url(url: &url::Url, postgres: bool) -> Result<Self, String> {
        let Some(mode) = only_value(url, &["sslmode", "ssl-mode"])? else {
            return Ok(Self::Verified);
        };
        match (postgres, mode.to_ascii_lowercase().as_str()) {
            (true, "verify-full") | (false, "verify_identity") => Ok(Self::Verified),
            (true, "require") | (false, "required") => Ok(Self::Unverified),
            (true, "disable") | (false, "disabled") => Ok(Self::PlainText),
            // The driver trusts the authorities of the host as well, so without the name any
            // public certificate would pass.
            (true, "verify-ca") => Err(format!(
                "{SOURCE_TLS_REQUIRED}: an sslmode that does not check the name of the server \
                 is not served; use verify-full with sslrootcert, or require"
            )),
            (false, "verify_ca") => Err(format!(
                "{SOURCE_TLS_REQUIRED}: an sslmode that does not check the name of the server \
                 is not served; use verify_identity with ssl-ca, or required"
            )),
            (true, _) => Err(format!(
                "{SOURCE_TLS_REQUIRED}: the sslmode of the address is unknown or can fall back \
                 to plain text; use verify-full, require or disable"
            )),
            (false, _) => Err(format!(
                "{SOURCE_TLS_REQUIRED}: the sslmode of the address is unknown or can fall back \
                 to plain text; use verify_identity, required or disabled"
            )),
        }
    }

    fn postgres(self) -> PgSslMode {
        match self {
            Self::Verified => PgSslMode::VerifyFull,
            Self::Unverified => PgSslMode::Require,
            Self::PlainText => PgSslMode::Disable,
        }
    }

    fn mysql(self) -> MySqlSslMode {
        match self {
            Self::Verified => MySqlSslMode::VerifyIdentity,
            Self::Unverified => MySqlSslMode::Required,
            Self::PlainText => MySqlSslMode::Disabled,
        }
    }
}

/// Whether `url` names a PostgreSQL server; `None` for a scheme that is no SQL source.
fn is_postgres(url: &url::Url) -> Option<bool> {
    match url.scheme() {
        "postgres" | "postgresql" => Some(true),
        "mysql" | "mariadb" => Some(false),
        _ => None,
    }
}

/// The value of the one parameter among `names`; two of them would leave open which one holds.
fn only_value(url: &url::Url, names: &[&str]) -> Result<Option<String>, String> {
    let mut values = url
        .query_pairs()
        .filter(|(name, _)| names.contains(&&**name))
        .map(|(_, value)| value.into_owned());
    let first = values.next();
    match values.next() {
        None => Ok(first),
        Some(_) => Err(INVALID.to_string()),
    }
}

/// The certificate authority file the address names, read under the operator's folders. The
/// refusal is the same for a file that exists elsewhere and for one that does not.
fn certificate_authority(
    url: &url::Url,
    postgres: bool,
    security: SqlSecurity,
) -> Result<Option<Vec<u8>>, String> {
    let name = if postgres { "sslrootcert" } else { "ssl-ca" };
    let Some(path) = only_value(url, &[name])? else {
        return Ok(None);
    };
    if matches!(security, SqlSecurity::Unverified | SqlSecurity::PlainText) {
        return Err(format!(
            "{SOURCE_TLS_REQUIRED}: the address names a certificate authority and an sslmode \
             that does not check it"
        ));
    }
    let roots = allowed_files::roots(FOREIGN_SQL_ALLOWED_ROOTS);
    let opened = allowed_files::open(Path::new(&path), roots).map_err(|refusal| {
        format!(
            "{SOURCE_TLS_REQUIRED}: certificate authority: {}",
            refusal.text(FOREIGN_SQL_ALLOWED_ROOTS)
        )
    })?;
    let mut pem = Vec::new();
    let read = opened
        .file
        .take(MAX_AUTHORITY_BYTES + 1)
        .read_to_end(&mut pem);
    let holds_one = String::from_utf8_lossy(&pem).contains("-----BEGIN CERTIFICATE-----");
    if read.is_err() || pem.len() as u64 > MAX_AUTHORITY_BYTES || !holds_one {
        return Err(format!(
            "{SOURCE_TLS_REQUIRED}: the certificate authority file holds no PEM certificate"
        ));
    }
    Ok(Some(pem))
}

/// The address of a SQL source with the destinations it may dial. Nothing is checked yet:
/// [`SqlAddress::check`] runs before every connection.
#[derive(Clone)]
pub struct SqlAddress {
    dsn: String,
    allow: OutboundAllow,
}

impl SqlAddress {
    /// The address `dsn`, which may dial the destinations `allow` names beyond public ones.
    pub fn new(dsn: impl Into<String>, allow: OutboundAllow) -> Self {
        Self {
            dsn: dsn.into(),
            allow,
        }
    }

    /// The address text. It can hold a password: never log or answer it.
    pub fn dsn(&self) -> &str {
        &self.dsn
    }

    /// Check the address now.
    pub fn check(&self) -> Result<SqlTarget, String> {
        SqlTarget::check(&self.dsn, &self.allow)
    }
}

/// Why a checked target gave no connection.
#[derive(Debug)]
pub enum ConnectFailure {
    /// The server did not answer in time.
    TimedOut,
    /// The driver's error. It names the failed step, never the address.
    Driver(sqlx::Error),
    /// The server offers no TLS, or no certificate the source accepts.
    NoCheckedTls,
    /// The target speaks the other SQL dialect.
    OtherDialect,
}

impl From<sqlx::Error> for ConnectFailure {
    fn from(error: sqlx::Error) -> Self {
        // The TLS library reports a refused certificate as invalid data of the stream.
        let no_tls = match &error {
            sqlx::Error::Tls(_) => true,
            sqlx::Error::Io(error) => error.kind() == std::io::ErrorKind::InvalidData,
            _ => false,
        };
        if no_tls {
            Self::NoCheckedTls
        } else {
            Self::Driver(error)
        }
    }
}

impl std::fmt::Display for ConnectFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => f.write_str("the connection timed out"),
            Self::Driver(error) => write!(f, "{error}"),
            Self::NoCheckedTls => f.write_str(TLS_REFUSAL),
            Self::OtherDialect => f.write_str("the source speaks another SQL dialect"),
        }
    }
}

impl ConnectFailure {
    /// The closed refusal text for a caller, without the driver's own words.
    pub fn refusal(&self, engine: &str) -> String {
        match self {
            Self::TimedOut => format!("federation: {engine} connection timed out"),
            Self::NoCheckedTls => TLS_REFUSAL.to_string(),
            Self::Driver(_) | Self::OtherDialect => {
                format!("federation: {engine} connection failed")
            }
        }
    }
}

#[derive(Clone)]
enum Options {
    Postgres(Box<PgConnectOptions>),
    MySql(Box<MySqlConnectOptions>),
}

/// A SQL destination that passed the outbound rules. Only this type opens a SQL connection.
#[derive(Clone)]
pub struct SqlTarget {
    options: Options,
    security: SqlSecurity,
    /// The address without its password and parameters: what readiness counts it by.
    counted_as: String,
    /// The name of the server, without the brackets of an IPv6 address.
    server: String,
    /// Every address of the one lookup, each judged by the outbound rules; never empty.
    addresses: Vec<SocketAddr>,
}

impl SqlTarget {
    /// Parse `dsn` into the driver's options and check the host and the port they hold: a
    /// public address, or an exact entry of `allow` for an internal one. A fragment, a local
    /// socket, several hosts and every parameter outside the named list are refused.
    pub fn check(dsn: &str, allow: &OutboundAllow) -> Result<Self, String> {
        Self::check_with(dsn, allow, look_up)
    }

    /// [`SqlTarget::check`] with the name service `lookup`, which is asked once.
    fn check_with(
        dsn: &str,
        allow: &OutboundAllow,
        lookup: impl FnOnce(&str, u16) -> Result<Vec<SocketAddr>, String>,
    ) -> Result<Self, String> {
        if dsn.len() > crate::federation::MAX_FEDERATED_SQL_DSN_BYTES {
            return Err(INVALID.to_string());
        }
        let url = url::Url::parse(dsn).map_err(|_| REFUSED.to_string())?;
        let postgres = is_postgres(&url).ok_or_else(|| REFUSED.to_string())?;
        // Without a host the driver falls back to a default of its own.
        if url.fragment().is_some() || url.host_str().is_none_or(str::is_empty) {
            return Err(REFUSED.to_string());
        }
        let listed = if postgres {
            POSTGRES_PARAMETERS
        } else {
            MYSQL_PARAMETERS
        };
        for (name, _) in url.query_pairs() {
            if !listed.contains(&&*name) {
                return Err(parameter_refusal(&name));
            }
        }
        let security = SqlSecurity::of_url(&url, postgres)?;
        let authority = certificate_authority(&url, postgres, security)?;
        let options = if postgres {
            let mut options = postgres_options(&url)?.ssl_mode(security.postgres());
            if let Some(pem) = authority {
                options = options.ssl_root_cert_from_pem(pem);
            }
            Options::Postgres(Box::new(options))
        } else {
            let mut options = MySqlConnectOptions::from_url(&url)
                .map_err(|_| INVALID.to_string())?
                .ssl_mode(security.mysql());
            if let Some(pem) = authority {
                options = options.ssl_ca_from_pem(pem);
            }
            Options::MySql(Box::new(options))
        };
        let (host, port, socket) = match &options {
            Options::Postgres(o) => (o.get_host(), o.get_port(), o.get_socket()),
            Options::MySql(o) => (o.get_host(), o.get_port(), o.get_socket()),
        };
        if socket.is_some() || host.contains([',', '/', '%']) {
            return Err(REFUSED.to_string());
        }
        // The driver dials an IPv6 address with and without brackets alike.
        let server = host.trim_matches(['[', ']']).to_string();
        let authority = if server.contains(':') {
            format!("[{server}]:{port}")
        } else {
            format!("{server}:{port}")
        };
        let addresses =
            check_sql_host(&authority, port, allow, lookup).map_err(|_| REFUSED.to_string())?;
        Ok(Self {
            options,
            security,
            counted_as: counted_as(&url),
            server,
            addresses,
        })
    }

    /// Open a connection with `open` within `timeout` and note whether the source is refused.
    async fn within<T>(
        &self,
        timeout: Duration,
        open: impl std::future::Future<Output = Result<T, ConnectFailure>>,
    ) -> Result<T, ConnectFailure> {
        let opened = tokio::time::timeout(timeout, open)
            .await
            .map_err(|_| ConnectFailure::TimedOut)?;
        match &opened {
            // Without TLS the stream has no certificate to refuse: the server sent nonsense.
            Err(ConnectFailure::NoCheckedTls) if self.security == SqlSecurity::PlainText => {
                return Err(ConnectFailure::Driver(sqlx::Error::Protocol(
                    "the server sent invalid data".to_string(),
                )));
            }
            Ok(_) => note_source_refused(&self.counted_as, false),
            Err(ConnectFailure::NoCheckedTls) => note_source_refused(&self.counted_as, true),
            Err(_) => {}
        }
        opened
    }

    /// The judged address to dial: the only one, or the first of several that answers.
    async fn address(&self) -> Result<IpAddr, ConnectFailure> {
        if let [only] = self.addresses[..] {
            return Ok(only.ip());
        }
        let answered = async {
            tokio::net::TcpStream::connect(&self.addresses[..])
                .await?
                .peer_addr()
        };
        let answered = answered.await.map_err(sqlx::Error::from)?;
        Ok(answered.ip())
    }

    /// The PostgreSQL options with the judged address to dial.
    async fn postgres_options(&self) -> Result<PgConnectOptions, ConnectFailure> {
        let Options::Postgres(options) = &self.options else {
            return Err(ConnectFailure::OtherDialect);
        };
        // Always set: the driver would otherwise dial the address that `PGHOSTADDR` names.
        Ok(options.as_ref().clone().hostaddr(self.address().await?))
    }

    /// The MySQL or MariaDB options with the judged address to dial.
    async fn mysql_options(&self) -> Result<MySqlConnectOptions, ConnectFailure> {
        let Options::MySql(options) = &self.options else {
            return Err(ConnectFailure::OtherDialect);
        };
        let address = self.address().await?.to_string();
        Ok(options
            .as_ref()
            .clone()
            .host(&address)
            .tls_sni_servername(&self.server))
    }

    /// Open one PostgreSQL connection within `timeout`.
    pub async fn postgres(&self, timeout: Duration) -> Result<PgConnection, ConnectFailure> {
        self.within(timeout, async {
            Ok(PgConnection::connect_with(&self.postgres_options().await?).await?)
        })
        .await
    }

    /// Open one MySQL or MariaDB connection within `timeout`.
    pub async fn mysql(&self, timeout: Duration) -> Result<MySqlConnection, ConnectFailure> {
        self.within(timeout, async {
            Ok(MySqlConnection::connect_with(&self.mysql_options().await?).await?)
        })
        .await
    }

    /// Open a pool of at most `size` PostgreSQL connections for one bounded read. Every
    /// connection of the pool dials the same judged address.
    pub async fn postgres_pool(
        &self,
        size: u32,
        timeout: Duration,
    ) -> Result<PgPool, ConnectFailure> {
        let pool = PgPoolOptions::new()
            .max_connections(size.max(1))
            .acquire_timeout(timeout);
        self.within(timeout, async {
            Ok(pool.connect_with(self.postgres_options().await?).await?)
        })
        .await
    }

    /// Open a pool of at most `size` MySQL or MariaDB connections for one bounded read. Every
    /// connection of the pool dials the same judged address.
    pub async fn mysql_pool(
        &self,
        size: u32,
        timeout: Duration,
    ) -> Result<MySqlPool, ConnectFailure> {
        let pool = MySqlPoolOptions::new()
            .max_connections(size.max(1))
            .acquire_timeout(timeout);
        self.within(timeout, async {
            Ok(pool.connect_with(self.mysql_options().await?).await?)
        })
        .await
    }
}

/// `url` without its password and its parameters.
fn counted_as(url: &url::Url) -> String {
    let mut bare = url.clone();
    bare.set_query(None);
    // An address with a host always takes a password.
    let _ = bare.set_password(None);
    bare.into()
}

/// Tell readiness that the catalogue holds one more source at `dsn`.
pub fn registered(dsn: &str) {
    if let Ok(url) = url::Url::parse(dsn) {
        source_registered(&counted_as(&url));
    }
}

/// Tell readiness that the catalogue holds one source less at `dsn`.
pub fn removed(dsn: &str) {
    if let Ok(url) = url::Url::parse(dsn) {
        source_removed(&counted_as(&url));
    }
}

/// The driver's options for `url`, without anything from the engine's environment.
fn postgres_options(url: &url::Url) -> Result<PgConnectOptions, String> {
    refuse_variables(|name| std::env::var_os(name).is_some())?;
    let given = |names: &[&str]| url.query_pairs().any(|(name, _)| names.contains(&&*name));
    let mut options = PgConnectOptions::from_url(url)
        .map_err(|_| INVALID.to_string())?
        .port(url.port().unwrap_or(5432));
    if url.username().is_empty() {
        options = options.username("postgres");
    }
    if url.password().is_none() {
        options = options.password("");
    }
    if url.path().trim_start_matches('/').is_empty() && !given(&["dbname"]) {
        // The server's own default is the database with the name of the user.
        let user = options.get_username().to_string();
        options = options.database(&user);
    }
    if !given(&["application_name"]) {
        options = options.application_name("medulla");
    }
    Ok(options)
}

/// Refuse while a variable is set whose value the driver would add to every address.
fn refuse_variables(is_set: impl Fn(&str) -> bool) -> Result<(), String> {
    match POSTGRES_VARIABLES.iter().find(|name| is_set(name)) {
        Some(name) => Err(format!(
            "federation: PostgreSQL sources are refused while {name} is set in the engine's environment"
        )),
        None => Ok(()),
    }
}

/// Name the refused parameter when the name is a plain word; its value is never repeated.
fn parameter_refusal(name: &str) -> String {
    let plain = !name.is_empty()
        && name.len() <= 40
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-');
    if plain {
        format!("federation: the SQL address parameter '{name}' is not allowed")
    } else {
        "federation: a SQL address parameter is not allowed".to_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::path::{Path, PathBuf};

    /// How long a server of a test may take to answer.
    const ANSWER_LIMIT: Duration = Duration::from_secs(30);

    /// A listener on `address` that answers `accept` at once.
    fn listener(address: &str) -> TcpListener {
        let listener = TcpListener::bind(address).expect("a loopback listener");
        listener.set_nonblocking(true).expect("nonblocking");
        listener
    }

    /// The address texts whose driver options name the not allowed `other`, although a reader
    /// that looks for plain text finds only the allowed address.
    fn misleading_addresses(port: u16, other: u16, socket: &Path) -> Vec<String> {
        vec![
            format!("postgres://u@127.0.0.1:{port}/db?h%6Fst=127.0.0.2"),
            format!("postgres://u@127.0.0.1:{port}/db?h%6Fstaddr=127.0.0.2"),
            format!("postgres://u@127.0.0.1:{port}/db?port={other}"),
            format!("mysql://u@127.0.0.1:{port}/db?socket={}", socket.display()),
            format!("postgres://u@127.0.0.2:{port}#@127.0.0.1:{port}/db"),
            format!("mysql://u@127.0.0.2:{port}#@127.0.0.1:{port}/db"),
        ]
    }

    /// A read through an address that names an allowed and a not allowed destination opens no
    /// connection to the not allowed one.
    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn a_misleading_sql_address_reaches_no_destination() {
        let allowed = listener("127.0.0.1:0");
        let port = allowed.local_addr().unwrap().port();
        let other_host = listener(&format!("127.0.0.2:{port}"));
        let other_port = listener("127.0.0.1:0");
        let directory = std::env::temp_dir().join(format!("sql-target-{port}"));
        std::fs::create_dir_all(&directory).expect("a socket directory");
        let path = directory.join("s");
        let socket = std::os::unix::net::UnixListener::bind(&path).expect("a local socket");
        socket.set_nonblocking(true).expect("nonblocking");
        let allow = OutboundAllow::from_entries([format!("127.0.0.1:{port}")]);

        let other = other_port.local_addr().unwrap().port();
        let mut reached = Vec::new();
        for dsn in misleading_addresses(port, other, &path) {
            let read = crate::federation::fetch_sql_columns(&dsn, "SELECT 1", &allow);
            assert!(read.is_err(), "{dsn} answered rows");
            let dialled = [
                other_host.accept().is_ok(),
                other_port.accept().is_ok(),
                socket.accept().is_ok(),
            ];
            if dialled.contains(&true) {
                reached.push(dsn);
            }
        }
        assert!(reached.is_empty(), "not allowed but dialled: {reached:#?}");
        std::fs::remove_dir_all(&directory).expect("remove the socket directory");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn only_named_parameters_are_accepted() {
        let allow = OutboundAllow::from_entries(["127.0.0.1:5432", "127.0.0.1:3306"]);
        let check = |dsn: &str| SqlTarget::check(dsn, &allow).map(|_| ());
        for dsn in [
            "postgres://u:p@127.0.0.1/db?sslmode=disable&application_name=x", // sanitizer:ignore
            "postgres://u@127.0.0.1/db?sslmode=verify-full",
            "postgresql://u@127.0.0.1:5432/db?dbname=other",
            "mysql://u@127.0.0.1/db?charset=utf8mb4&ssl-mode=REQUIRED",
            "mariadb://u@127.0.0.1:3306/db",
        ] {
            assert_eq!(check(dsn), Ok(()), "{dsn}");
        }
        for (scheme, name) in [
            ("postgres", "host"),
            ("postgres", "hostaddr"),
            ("postgres", "port"),
            ("postgres", "user"),
            ("postgres", "password"),
            ("postgres", "ssl-ca"),
            ("postgres", "sslcert"),
            ("postgres", "sslkey"),
            ("postgres", "options"),
            ("postgres", "unknown"),
            ("mysql", "socket"),
            ("mysql", "sslrootcert"),
            ("mysql", "sslcert"),
            ("mysql", "ssl-key"),
        ] {
            // The refusal is the same for a file that exists and for one that does not.
            for value in ["/etc/hostname", "/no/such/file"] {
                let refusal = check(&format!("{scheme}://u@127.0.0.1/db?{name}={value}"));
                let expected =
                    format!("federation: the SQL address parameter '{name}' is not allowed");
                assert_eq!(refusal, Err(expected));
            }
        }
        for dsn in [
            "postgres://u@127.0.0.1,127.0.0.1/db",
            "postgres://u@%2Ftmp/db",
            "postgres:///db",
            "postgres://u@127.0.0.1/db#x",
        ] {
            assert_eq!(check(dsn), Err(REFUSED.to_string()), "{dsn}");
        }
    }

    /// Take one login on `listener` as a PostgreSQL server that asks for the password in plain
    /// text, and answer every byte the client sent.
    fn take_login(listener: &TcpListener) -> Vec<u8> {
        use std::io::{Read, Write};
        let (mut client, _) = listener.accept().expect("a login");
        let mut received = Vec::new();
        let message = |client: &mut std::net::TcpStream, tagged: bool| {
            let mut head = vec![0u8; if tagged { 5 } else { 4 }];
            client.read_exact(&mut head).expect("a message head");
            let size = u32::from_be_bytes(head[head.len() - 4..].try_into().unwrap());
            let mut body = vec![0u8; size as usize - 4];
            client.read_exact(&mut body).expect("a message body");
            body
        };
        received.extend(message(&mut client, false));
        client
            .write_all(&[b'R', 0, 0, 0, 8, 0, 0, 0, 3])
            .expect("ask for the password");
        received.extend(message(&mut client, true));
        received
    }

    /// Run the test `name` again in a process of its own with `variables` set.
    fn run_with(name: &str, variables: &[(&str, &str)]) {
        let run = std::process::Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &format!("sql_target::tests::{name}"),
                "--nocapture",
            ])
            .env("SQL_TARGET_CHILD", "1")
            .envs(variables.iter().copied())
            .output()
            .expect("the test process");
        let text = String::from_utf8_lossy(&run.stdout);
        assert!(
            run.status.success() && text.contains("1 passed"),
            "{text}{}",
            String::from_utf8_lossy(&run.stderr)
        );
    }

    /// A server that a caller names receives nothing of the engine's own environment: neither
    /// the `PG*` variables nor the password file of its account.
    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn a_login_carries_nothing_from_the_engine_environment() {
        const NAME: &str = "a_login_carries_nothing_from_the_engine_environment";
        if std::env::var_os("SQL_TARGET_CHILD").is_none() {
            use std::os::unix::fs::PermissionsExt;
            let file = std::env::temp_dir().join(format!("sql-target-{}", std::process::id()));
            std::fs::write(&file, "*:*:*:*:operator-file\n").expect("a password file");
            std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
            let settings = [
                ("PGUSER", "operator-user"),
                ("PGDATABASE", "operator-database"),
                ("PGAPPNAME", "operator-name"),
                ("PGHOST", "127.0.0.2"),
                ("PGHOSTADDR", "127.0.0.2"),
                ("PGPORT", "1"),
                ("PGSSLMODE", "require"),
            ];
            let mut variable = settings.to_vec();
            variable.push(("PGPASSWORD", "operator-password"));
            run_with(NAME, &variable);
            let mut password_file = settings.to_vec();
            password_file.push(("PGPASSFILE", file.to_str().unwrap()));
            run_with(NAME, &password_file);
            std::fs::remove_file(&file).expect("remove the password file");
            return;
        }
        let server = TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
        let port = server.local_addr().unwrap().port();
        let allow = OutboundAllow::from_entries([format!("127.0.0.1:{port}")]);
        let (sends, login) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || sends.send(take_login(&server)));
        let dsn = format!("postgres://caller@127.0.0.1:{port}?sslmode=disable");
        assert!(crate::federation::fetch_sql_columns(&dsn, "SELECT 1", &allow).is_err());
        let sent = String::from_utf8_lossy(&login.recv_timeout(ANSWER_LIMIT).expect("a login"))
            .into_owned();
        assert!(sent.contains("caller"), "{sent:?}");
        assert!(!sent.contains("operator"), "{sent:?}");
    }

    /// A server without TLS receives the request for TLS and nothing else, neither a name nor a
    /// password, also when `PGSSLMODE` asks for plain text. The refusal names the setting, and
    /// readiness counts the source until a connection opens or the source is detached.
    // spec: MEDULLA-FEDERATED-QUERY-R043.1
    #[test]
    fn a_server_without_tls_is_refused_and_receives_no_login() {
        use medulla_method_contract::readiness_report::refused_source_count;
        const NAME: &str = "a_server_without_tls_is_refused_and_receives_no_login";
        if std::env::var_os("SQL_TARGET_CHILD").is_none() {
            run_with(NAME, &[("PGSSLMODE", "disable")]);
            return;
        }
        let server = TcpListener::bind("127.0.0.1:0").expect("a loopback listener");
        let port = server.local_addr().unwrap().port();
        let allow = OutboundAllow::from_entries([format!("127.0.0.1:{port}")]);
        let (sends, served) = std::sync::mpsc::sync_channel(1);
        std::thread::spawn(move || {
            use std::io::Write;
            let (mut client, _) = server.accept().expect("a connection");
            let mut request = [0u8; 8];
            client.read_exact(&mut request).expect("a request for TLS");
            client.write_all(b"N").expect("no TLS");
            let mut rest = Vec::new();
            let _ = client.read_to_end(&mut rest);
            sends.send((request, rest))
        });
        let dsn = format!("postgres://caller:word@127.0.0.1:{port}/db"); // sanitizer:ignore
        registered(&dsn);
        let refusal = crate::federation::fetch_sql_columns(&dsn, "SELECT 1", &allow).unwrap_err();
        assert!(refusal.starts_with(SOURCE_TLS_REQUIRED), "{refusal}");
        assert!(refusal.contains("sslrootcert") && refusal.contains("sslmode"));
        assert!(!refusal.contains("word"), "{refusal}");
        let (request, rest) = served.recv_timeout(ANSWER_LIMIT).expect("the server");
        assert_eq!(request, [0, 0, 0, 8, 4, 210, 22, 47], "TLS is asked for");
        assert!(rest.is_empty(), "nothing is sent without TLS: {rest:?}");
        assert_eq!(refused_source_count(), 1);
        removed(&dsn);
        assert_eq!(refused_source_count(), 0);
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043.1
    #[test]
    fn the_default_checks_the_certificate_and_a_weaker_mode_is_named() {
        let words = |dsn: &str| SqlSecurity::of(dsn).map(SqlSecurity::word);
        for (dsn, word) in [
            ("postgres://h/db", "verified"),
            ("postgres://h/db?ssl-mode=require", "unverified"),
            ("postgres://h/db?sslmode=disable", "plain_text"),
            ("mysql://h/db", "verified"),
            ("mariadb://h/db?ssl-mode=REQUIRED", "unverified"),
            ("mariadb://h/db?sslmode=disabled", "plain_text"),
        ] {
            assert_eq!(words(dsn), Some(word), "{dsn}");
        }
        let allow = OutboundAllow::from_entries(["127.0.0.1"]);
        for (scheme, query) in [
            ("postgres", "sslmode=prefer"),
            ("postgres", "sslmode=allow"),
            ("postgres", "sslmode=verify-ca"),
            ("mysql", "ssl-mode=VERIFY_CA"),
            ("postgres", "sslmode=verify_identity"),
            ("mysql", "ssl-mode=PREFERRED"),
            ("mysql", "ssl-mode=verify-full"),
        ] {
            let dsn = format!("{scheme}://u@127.0.0.1/db?{query}");
            assert_eq!(words(&dsn), None, "{dsn}");
            let refusal = SqlTarget::check(&dsn, &allow).err().expect("refused");
            assert!(refusal.starts_with(SOURCE_TLS_REQUIRED), "{refusal}");
        }
        let two = "postgres://u@127.0.0.1/db?sslmode=verify-full&ssl-mode=disable";
        assert!(SqlTarget::check(two, &allow).is_err(), "two modes");
        let long = format!("postgres://u@127.0.0.1/{}", "d".repeat(8 * 1024));
        assert!(SqlTarget::check(&long, &allow).is_err(), "over 8 KiB");

        let target = SqlTarget::check("postgres://u@127.0.0.1/db", &allow).expect("allowed");
        let Options::Postgres(options) = target.options else {
            panic!("a PostgreSQL target");
        };
        assert!(matches!(options.get_ssl_mode(), PgSslMode::VerifyFull));
        let target = SqlTarget::check("mysql://u@127.0.0.1/db", &allow).expect("allowed");
        let Options::MySql(options) = target.options else {
            panic!("a MySQL target");
        };
        assert!(matches!(
            options.get_ssl_mode(),
            MySqlSslMode::VerifyIdentity
        ));
    }

    /// The file of a certificate authority is read only under the operator's folders, and the
    /// refusal does not tell whether a file exists elsewhere.
    // spec: MEDULLA-FEDERATED-QUERY-R043.1
    #[test]
    fn a_certificate_authority_is_read_only_under_an_allowed_folder() {
        let folder = std::env::temp_dir().join(format!("sql-authority-{}", std::process::id()));
        std::fs::create_dir_all(&folder).expect("a folder");
        let pem = "-----BEGIN CERTIFICATE-----\nAA==\n-----END CERTIFICATE-----\n";
        std::fs::write(folder.join("ca.pem"), pem).unwrap();
        std::fs::write(folder.join("other.pem"), "no certificate").unwrap();
        allowed_files::install(FOREIGN_SQL_ALLOWED_ROOTS, vec![folder.clone()]);
        let allow = OutboundAllow::from_entries(["127.0.0.1"]);
        let check = |scheme: &str, query: String| {
            let dsn = format!("{scheme}://u@127.0.0.1/db?{query}");
            SqlTarget::check(&dsn, &allow).map(|_| ())
        };
        let inside = folder.join("ca.pem").display().to_string();
        for (scheme, name) in [("postgres", "sslrootcert"), ("mysql", "ssl-ca")] {
            assert_eq!(check(scheme, format!("{name}={inside}")), Ok(()));
            let outside: Vec<_> = ["/etc/hostname", "/no/such/file"]
                .iter()
                .map(|path| check(scheme, format!("{name}={path}")).unwrap_err())
                .collect();
            assert_eq!(outside[0], outside[1]);
            assert!(outside[0].contains(FOREIGN_SQL_ALLOWED_ROOTS));
            let empty = folder.join("other.pem").display().to_string();
            assert!(check(scheme, format!("{name}={empty}")).is_err());
        }
        // An authority that nothing checks is a mistake, never silently ignored.
        assert!(check("postgres", format!("sslmode=require&sslrootcert={inside}")).is_err());
        std::fs::remove_dir_all(&folder).expect("remove the folder");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn a_variable_the_driver_would_add_refuses_the_address() {
        assert_eq!(refuse_variables(|_| false), Ok(()));
        for name in ["PGSSLROOTCERT", "PGSSLCERT", "PGSSLKEY", "PGOPTIONS"] {
            let refusal = refuse_variables(|set| set == name).unwrap_err();
            assert!(refusal.contains(name), "{refusal}");
        }
        let allow = OutboundAllow::from_entries(["127.0.0.1:5432"]);
        let target = SqlTarget::check("postgres://127.0.0.1:5432", &allow).expect("allowed");
        let Options::Postgres(options) = target.options else {
            panic!("a PostgreSQL target");
        };
        let named = (options.get_username(), options.get_database());
        assert_eq!(named, ("postgres", Some("postgres")));
    }

    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn an_ipv6_address_is_read_as_the_driver_dials_it() {
        let allow = OutboundAllow::default();
        for scheme in ["postgres", "mysql"] {
            for host in ["[::1]", "[::ffff:127.0.0.1]", "[fd00::1]"] {
                let dsn = format!("{scheme}://u@{host}:5432/db");
                let refusal = SqlTarget::check(&dsn, &allow).err();
                assert_eq!(refusal.as_deref(), Some(REFUSED), "{dsn}");
            }
            let public = format!("{scheme}://u@[2606:4700:4700::1111]:5432/db");
            assert!(SqlTarget::check(&public, &allow).is_ok(), "{public}");
        }
    }

    /// Run `future` on a runtime of its own.
    fn run<T>(future: impl std::future::Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .expect("a runtime")
            .block_on(future)
    }

    /// The driver dials the address of the one lookup that was judged, also when the name
    /// service gives another answer afterwards and when `PGHOSTADDR` names another address.
    // spec: MEDULLA-FEDERATED-QUERY-R043.2
    #[test]
    fn a_changed_answer_of_the_name_service_is_not_dialled() {
        const NAME: &str = "a_changed_answer_of_the_name_service_is_not_dialled";
        if std::env::var_os("SQL_TARGET_CHILD").is_none() {
            run_with(NAME, &[("PGHOSTADDR", "127.0.0.2")]);
            return;
        }
        let judged = listener("127.0.0.1:0");
        let port = judged.local_addr().unwrap().port();
        let other = listener(&format!("127.0.0.2:{port}"));
        // The host's own name service has no answer for this name, so a second lookup fails.
        let allow = OutboundAllow::from_entries([format!("db.invalid:{port}")]);
        for scheme in ["postgres", "mysql"] {
            let dsn = format!("{scheme}://u@db.invalid:{port}/db");
            let answers = std::cell::Cell::new(0);
            let target = SqlTarget::check_with(&dsn, &allow, |name, port| {
                assert_eq!(name, "db.invalid");
                answers.set(answers.get() + 1);
                Ok(vec![SocketAddr::from(([127, 0, 0, 1], port))])
            })
            .expect("allowed");
            let wait = Duration::from_millis(300);
            let expected = if scheme == "postgres" {
                assert!(run(target.postgres(wait)).is_err());
                assert!(judged.accept().is_ok(), "the connection dials the address");
                run(target.postgres_pool(2, wait)).is_err()
            } else {
                assert!(run(target.mysql(wait)).is_err());
                assert!(judged.accept().is_ok(), "the connection dials the address");
                run(target.mysql_pool(2, wait)).is_err()
            };
            assert!(expected, "the server never answers");
            assert!(judged.accept().is_ok(), "the pool dials the address");
            assert_eq!(answers.get(), 1, "one lookup");
            assert!(other.accept().is_err(), "{scheme} dialled another address");
        }
    }

    /// The name stays for the check of the certificate, and one inner address among several
    /// refuses the whole answer.
    // spec: MEDULLA-FEDERATED-QUERY-R043.2
    #[test]
    fn every_address_of_the_answer_is_judged_and_the_name_is_kept() {
        let public = SocketAddr::from(([93, 184, 215, 14], 3306));
        let inner = SocketAddr::from(([10, 0, 0, 7], 3306));
        let check = |answer: Vec<SocketAddr>| {
            let allow = OutboundAllow::default();
            SqlTarget::check_with("mysql://u@db.example/db", &allow, |_, _| Ok(answer))
        };
        assert_eq!(
            check(vec![public, inner]).err().as_deref(),
            Some(REFUSED),
            "one inner address refuses all"
        );
        let target = check(vec![public]).expect("a public address");
        let options = run(target.mysql_options()).expect("MySQL options");
        assert_eq!(options.get_host(), "93.184.215.14");
        assert!(
            format!("{options:?}").contains(r#"tls_sni_servername: Some("db.example")"#),
            "the certificate is checked for the name"
        );
    }

    /// Of several judged addresses the first that answers is dialled.
    // spec: MEDULLA-FEDERATED-QUERY-R043.2
    #[test]
    fn a_judged_address_that_does_not_answer_is_passed_over() {
        let answering = listener("127.0.0.2:0");
        let port = answering.local_addr().unwrap().port();
        let allow = OutboundAllow::from_entries([format!("db.invalid:{port}")]);
        let dsn = format!("postgres://u@db.invalid:{port}/db");
        let target = SqlTarget::check_with(&dsn, &allow, |_, port| {
            Ok(vec![
                SocketAddr::from(([127, 0, 0, 1], port)),
                SocketAddr::from(([127, 0, 0, 2], port)),
            ])
        })
        .expect("allowed");
        let dialled = run(target.address()).expect("one answers");
        assert_eq!(dialled, IpAddr::from([127, 0, 0, 2]));
    }

    fn rust_files(directory: &Path, out: &mut Vec<PathBuf>) {
        for entry in std::fs::read_dir(directory).expect("a source directory") {
            let path = entry.expect("a directory entry").path();
            if path.is_dir() {
                rust_files(&path, out);
            } else if path.extension().is_some_and(|e| e == "rs") {
                out.push(path);
            }
        }
    }

    /// Every SQL connection of the engine opens through [`SqlTarget`]: no other source file
    /// names the driver's connecting calls.
    // spec: MEDULLA-FEDERATED-QUERY-R043
    #[test]
    fn no_other_code_opens_a_sql_connection() {
        const DRIVER_CALLS: &[&str] = &[
            "PgConnection::connect",
            "MySqlConnection::connect",
            "AnyConnection::connect",
            "Pool::connect",
            "PoolOptions",
            "ConnectOptions",
            "PgListener",
        ];
        let crates = Path::new(env!("CARGO_MANIFEST_DIR")).join("..");
        let mut files = Vec::new();
        for entry in std::fs::read_dir(&crates).expect("the crates directory") {
            let source = entry.expect("a crate").path().join("src");
            if source.is_dir() {
                rust_files(&source, &mut files);
            }
        }
        assert!(files.len() > 1000, "the source tree was not found");
        let mut users = Vec::new();
        for file in &files {
            let text = std::fs::read_to_string(file).expect("a source file");
            // A comment that names the driver opens nothing.
            let text: String = text
                .lines()
                .filter(|line| !line.trim_start().starts_with("//"))
                .collect();
            if text.contains("sqlx") && DRIVER_CALLS.iter().any(|call| text.contains(call)) {
                users.push(file.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        assert_eq!(users, ["sql_target.rs"], "a SQL connection past the rules");
    }
}
