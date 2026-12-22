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
//! An address takes nothing from the engine's own environment. The PostgreSQL driver fills
//! what an address leaves out from `PG*` variables and from a password file; every such value
//! is set here instead, or the address is refused.

use std::net::{IpAddr, SocketAddr};
use std::time::Duration;

use sqlx::mysql::{MySqlConnectOptions, MySqlConnection, MySqlPool, MySqlPoolOptions};
use sqlx::postgres::{PgConnectOptions, PgConnection, PgPool, PgPoolOptions, PgSslMode};
use sqlx::{ConnectOptions, Connection};

use crate::federation_ssrf::{check_sql_host, look_up, OutboundAllow};

const REFUSED: &str = "federation: SQL destination is not allowed";
const INVALID: &str = "federation: invalid SQL connection configuration";

/// The parameters a PostgreSQL address may carry.
const POSTGRES_PARAMETERS: &[&str] = &[
    "sslmode",
    "ssl-mode",
    "statement-cache-capacity",
    "dbname",
    "application_name",
];

/// The parameters a MySQL or MariaDB address may carry.
const MYSQL_PARAMETERS: &[&str] = &[
    "sslmode",
    "ssl-mode",
    "statement-cache-capacity",
    "charset",
    "collation",
    "timezone",
    "time-zone",
];

/// The variables whose values the PostgreSQL driver takes and offers no way to take back.
const POSTGRES_VARIABLES: &[&str] = &["PGSSLROOTCERT", "PGSSLCERT", "PGSSLKEY", "PGOPTIONS"];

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
    /// The target speaks the other SQL dialect.
    OtherDialect,
}

impl From<sqlx::Error> for ConnectFailure {
    fn from(error: sqlx::Error) -> Self {
        Self::Driver(error)
    }
}

impl std::fmt::Display for ConnectFailure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::TimedOut => f.write_str("the connection timed out"),
            Self::Driver(error) => write!(f, "{error}"),
            Self::OtherDialect => f.write_str("the source speaks another SQL dialect"),
        }
    }
}

impl ConnectFailure {
    /// The closed refusal text for a caller, without the driver's own words.
    pub fn refusal(&self, engine: &str) -> String {
        match self {
            Self::TimedOut => format!("federation: {engine} connection timed out"),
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
        let url = url::Url::parse(dsn).map_err(|_| REFUSED.to_string())?;
        let postgres = match url.scheme() {
            "postgres" | "postgresql" => true,
            "mysql" | "mariadb" => false,
            _ => return Err(REFUSED.to_string()),
        };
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
        let options = if postgres {
            Options::Postgres(Box::new(postgres_options(&url)?))
        } else {
            Options::MySql(Box::new(
                MySqlConnectOptions::from_url(&url).map_err(|_| INVALID.to_string())?,
            ))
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
            server,
            addresses,
        })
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
        within(timeout, async {
            Ok(PgConnection::connect_with(&self.postgres_options().await?).await?)
        })
        .await
    }

    /// Open one MySQL or MariaDB connection within `timeout`.
    pub async fn mysql(&self, timeout: Duration) -> Result<MySqlConnection, ConnectFailure> {
        within(timeout, async {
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
        within(timeout, async {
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
        within(timeout, async {
            Ok(pool.connect_with(self.mysql_options().await?).await?)
        })
        .await
    }
}

/// Open a connection with `open` within `timeout`.
async fn within<T>(
    timeout: Duration,
    open: impl std::future::Future<Output = Result<T, ConnectFailure>>,
) -> Result<T, ConnectFailure> {
    tokio::time::timeout(timeout, open)
        .await
        .map_err(|_| ConnectFailure::TimedOut)?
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
    if !given(&["sslmode", "ssl-mode"]) {
        options = options.ssl_mode(PgSslMode::Prefer);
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
            ("postgres", "sslrootcert"),
            ("postgres", "sslcert"),
            ("postgres", "sslkey"),
            ("postgres", "options"),
            ("postgres", "unknown"),
            ("mysql", "socket"),
            ("mysql", "ssl-ca"),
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
        const TLS_REQUEST: u32 = 80_877_103;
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
        let first = message(&mut client, false);
        assert_eq!(first, TLS_REQUEST.to_be_bytes(), "TLS is asked for first");
        client.write_all(b"N").expect("no TLS");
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
                ("PGSSLMODE", "disable"),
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
        let login = std::thread::spawn(move || take_login(&server));
        let dsn = format!("postgres://caller@127.0.0.1:{port}");
        assert!(crate::federation::fetch_sql_columns(&dsn, "SELECT 1", &allow).is_err());
        let sent = String::from_utf8_lossy(&login.join().expect("a login")).into_owned();
        assert!(sent.contains("caller"), "{sent:?}");
        assert!(!sent.contains("operator"), "{sent:?}");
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
            if text.contains("sqlx") && DRIVER_CALLS.iter().any(|call| text.contains(call)) {
                users.push(file.file_name().unwrap().to_string_lossy().into_owned());
            }
        }
        assert_eq!(users, ["sql_target.rs"], "a SQL connection past the rules");
    }
}
