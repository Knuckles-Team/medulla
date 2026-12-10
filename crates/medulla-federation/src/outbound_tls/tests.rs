//! Proofs of the one explicit outbound TLS configuration
//! (MEDULLA-DURABLE-KERNEL-R881.1, MEDULLA-DURABLE-KERNEL-R881.3).

use std::path::Path;
use std::sync::Arc;

use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use rustls::{ClientConnection, NamedGroup, ServerConfig, ServerConnection};

use super::{client_config, operator_ca_certificates, provider, OutboundTlsError};

/// A generated operator CA and a server leaf it signed for `operator.test`.
struct OperatorPki {
    ca_pem: String,
    leaf: CertificateDer<'static>,
    leaf_key: PrivateKeyDer<'static>,
}

fn operator_pki() -> OperatorPki {
    use rcgen::{BasicConstraints, CertificateParams, DnType, IsCa, KeyPair};

    let ca_key = KeyPair::generate().expect("CA key");
    let mut ca_params = CertificateParams::new(Vec::<String>::new()).expect("CA params");
    ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    ca_params
        .distinguished_name
        .push(DnType::CommonName, "operator-test-ca");
    let ca = ca_params.self_signed(&ca_key).expect("CA certificate");
    let leaf_key = KeyPair::generate().expect("leaf key");
    let leaf = CertificateParams::new(vec!["operator.test".to_string()])
        .expect("leaf params")
        .signed_by(&leaf_key, &ca, &ca_key)
        .expect("leaf certificate");
    OperatorPki {
        ca_pem: ca.pem(),
        leaf: leaf.der().clone(),
        leaf_key: PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(leaf_key.serialize_der())),
    }
}

/// Write `contents` to a fresh file in `dir` and return its path.
fn write_file(dir: &Path, name: &str, contents: &[u8]) -> std::path::PathBuf {
    let path = dir.join(name);
    std::fs::write(&path, contents).expect("write fixture");
    path
}

/// Run a TLS handshake between `client` and `server` in memory. Returns the
/// client connection when both sides finished, or the first error.
fn handshake(
    mut client: ClientConnection,
    mut server: ServerConnection,
) -> Result<ClientConnection, rustls::Error> {
    for _ in 0..16 {
        if !client.is_handshaking() && !server.is_handshaking() {
            return Ok(client);
        }
        let mut wire = Vec::new();
        while client.wants_write() {
            client.write_tls(&mut wire).expect("client writes");
        }
        let mut reader = wire.as_slice();
        while !reader.is_empty() {
            server.read_tls(&mut reader).expect("server reads");
            server.process_new_packets()?;
        }
        let mut wire = Vec::new();
        while server.wants_write() {
            server.write_tls(&mut wire).expect("server writes");
        }
        let mut reader = wire.as_slice();
        while !reader.is_empty() {
            client.read_tls(&mut reader).expect("client reads");
            client.process_new_packets()?;
        }
    }
    panic!("the in-memory handshake did not finish");
}

fn server_for(pki: &OperatorPki) -> ServerConnection {
    let config = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .expect("protocol versions")
        .with_no_client_auth()
        .with_single_cert(vec![pki.leaf.clone()], pki.leaf_key.clone_key())
        .expect("server identity");
    ServerConnection::new(Arc::new(config)).expect("server connection")
}

fn client_for(config: rustls::ClientConfig) -> ClientConnection {
    let name = ServerName::try_from("operator.test").expect("server name");
    ClientConnection::new(Arc::new(config), name).expect("client connection")
}

// spec: MEDULLA-DURABLE-KERNEL-R881.1
#[test]
fn the_explicit_config_leads_with_the_hybrid_group_and_keeps_the_classical_ones() {
    let config = client_config(&[]).expect("explicit config");
    let groups: Vec<NamedGroup> = config
        .crypto_provider()
        .kx_groups
        .iter()
        .map(|group| group.name())
        .collect();
    assert_eq!(
        groups.first(),
        Some(&NamedGroup::X25519MLKEM768),
        "the ML-KEM hybrid group leads: {groups:?}"
    );
    for classical in [
        NamedGroup::X25519,
        NamedGroup::secp256r1,
        NamedGroup::secp384r1,
    ] {
        assert!(
            groups[1..].contains(&classical),
            "classical group {classical:?} follows the hybrid: {groups:?}"
        );
    }
    assert!(
        rustls::crypto::CryptoProvider::get_default().is_none(),
        "building the config installs no process default provider"
    );
}

// spec: MEDULLA-DURABLE-KERNEL-R881.1
#[test]
fn an_operator_ca_is_trusted_and_the_hybrid_group_is_negotiated() {
    let pki = operator_pki();
    let dir = tempfile::tempdir().expect("fixture dir");
    let ca_file = write_file(dir.path(), "operator-ca.pem", pki.ca_pem.as_bytes());

    let without = handshake(
        client_for(client_config(&[]).expect("config without the CA")),
        server_for(&pki),
    );
    assert!(
        without.is_err(),
        "a leaf of the operator CA is untrusted without the CA file"
    );

    let client = handshake(
        client_for(client_config(&[ca_file.as_path()]).expect("config with the CA")),
        server_for(&pki),
    )
    .expect("the operator CA makes the leaf trusted");
    assert_eq!(
        client
            .negotiated_key_exchange_group()
            .map(|group| group.name()),
        Some(NamedGroup::X25519MLKEM768)
    );
    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
}

// spec: MEDULLA-DURABLE-KERNEL-R881.1
#[test]
fn a_bad_operator_ca_file_refuses_with_a_named_error() {
    let dir = tempfile::tempdir().expect("fixture dir");
    let missing = dir.path().join("absent.pem");
    let error = client_config(&[missing.as_path()]).expect_err("missing file refuses");
    assert_eq!(
        error,
        OutboundTlsError::CaFileUnreadable {
            path: missing.clone()
        }
    );
    assert_eq!(error.code(), "OUTBOUND_TLS_CA_UNREADABLE");

    let empty = write_file(dir.path(), "empty.pem", b"no certificate here\n");
    let error =
        client_config(&[empty.as_path()]).expect_err("a file without a certificate refuses");
    assert_eq!(error, OutboundTlsError::CaFileInvalid { path: empty });
    assert_eq!(error.code(), "OUTBOUND_TLS_CA_INVALID");

    let broken = write_file(
        dir.path(),
        "broken.pem",
        b"-----BEGIN CERTIFICATE-----\n!!!!\n-----END CERTIFICATE-----\n",
    );
    let error =
        operator_ca_certificates(&[broken.as_path()]).expect_err("a malformed block refuses");
    assert_eq!(error, OutboundTlsError::CaFileInvalid { path: broken });
}

// spec: MEDULLA-DURABLE-KERNEL-R881.3
#[cfg(feature = "outbound-tls-object-store")]
#[test]
fn the_s3_builder_builds_without_a_process_default_provider() {
    use object_store::client::ClientOptions;

    use super::{s3_builder_from_env, ObjectStoreTlsConnector};

    assert!(rustls::crypto::CryptoProvider::get_default().is_none());
    let connector = ObjectStoreTlsConnector::from_ca_files(&[]).expect("connector");
    assert_eq!(
        connector
            .tls_config()
            .crypto_provider()
            .kx_groups
            .first()
            .map(|group| group.name()),
        Some(NamedGroup::X25519MLKEM768)
    );
    connector
        .reqwest_client(&ClientOptions::new().with_allow_http(true))
        .expect("an HTTP client over the explicit config");
    let refused = connector
        .reqwest_client(&ClientOptions::new().with_allow_invalid_certificates(true))
        .expect_err("skipping verification is refused");
    assert!(refused
        .to_string()
        .contains("OUTBOUND_TLS_CLIENT_OPTION_REFUSED"));

    s3_builder_from_env(None)
        .expect("builder")
        .with_bucket_name("bucket")
        .with_region("us-east-1")
        .with_endpoint("https://objects.test")
        .with_access_key_id("access")
        .with_secret_access_key("secret")
        .build()
        .expect("the S3 client builds over the explicit config");
    assert!(
        rustls::crypto::CryptoProvider::get_default().is_none(),
        "building the S3 client installs no process default provider"
    );
}
