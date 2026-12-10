//! The one explicit TLS client configuration of every outbound engine client
//! (MEDULLA-DURABLE-KERNEL-R881.1).
//!
//! Each outbound HTTP client of the engine (the S3 object-store clients, the
//! iceberg object I/O client and the natural-language planner's endpoint client)
//! builds its TLS from here. This crate sits below every crate that builds such a
//! client, so the configuration has one home. The
//! configuration names its crypto provider explicitly: aws-lc-rs, whose default key
//! exchange groups lead with the X25519MLKEM768 hybrid under rustls'
//! `prefer-post-quantum` feature and keep the classical groups behind it. Nothing here
//! installs a process-wide default provider or consults the platform verifier: the
//! trust roots are the bundled web PKI roots plus the certificates of the optional
//! operator CA files, each read and parsed before any connection is made.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use rustls::crypto::CryptoProvider;
use rustls::pki_types::pem::PemObject;
use rustls::pki_types::CertificateDer;
use rustls::{ClientConfig, RootCertStore};

/// Why an outbound TLS configuration could not be built. Every variant is raised
/// before any connection is attempted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OutboundTlsError {
    /// `OUTBOUND_TLS_CA_UNREADABLE`: the operator CA file could not be read.
    CaFileUnreadable {
        /// The file that was named.
        path: PathBuf,
    },
    /// `OUTBOUND_TLS_CA_INVALID`: the operator CA file holds no certificate, or a
    /// PEM block or certificate that does not parse.
    CaFileInvalid {
        /// The file that was named.
        path: PathBuf,
    },
    /// `OUTBOUND_TLS_PROTOCOL_VERSIONS`: the provider refused the safe default
    /// protocol versions.
    ProtocolVersions,
    /// `OUTBOUND_TLS_CLIENT_OPTION_REFUSED`: an object-store client option asks for
    /// something the explicit configuration never does, such as skipping certificate
    /// verification.
    ClientOptionRefused {
        /// The refused option.
        option: &'static str,
    },
}

impl OutboundTlsError {
    /// The stable error code of this refusal.
    pub fn code(&self) -> &'static str {
        match self {
            Self::CaFileUnreadable { .. } => "OUTBOUND_TLS_CA_UNREADABLE",
            Self::CaFileInvalid { .. } => "OUTBOUND_TLS_CA_INVALID",
            Self::ProtocolVersions => "OUTBOUND_TLS_PROTOCOL_VERSIONS",
            Self::ClientOptionRefused { .. } => "OUTBOUND_TLS_CLIENT_OPTION_REFUSED",
        }
    }
}

impl std::fmt::Display for OutboundTlsError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::CaFileUnreadable { path } => {
                write!(
                    f,
                    "{}: operator CA file {} is unreadable",
                    self.code(),
                    path.display()
                )
            }
            Self::CaFileInvalid { path } => write!(
                f,
                "{}: operator CA file {} holds no valid certificate",
                self.code(),
                path.display()
            ),
            Self::ProtocolVersions => {
                write!(
                    f,
                    "{}: the safe default protocol versions are unavailable",
                    self.code()
                )
            }
            Self::ClientOptionRefused { option } => {
                write!(f, "{}: client option {option} is refused", self.code())
            }
        }
    }
}

impl std::error::Error for OutboundTlsError {}

/// The crypto provider of every outbound client: aws-lc-rs, X25519MLKEM768 first.
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::aws_lc_rs::default_provider())
}

/// Read and parse the certificates of each operator CA file, in order. A file that
/// cannot be read, holds a malformed PEM block, holds a certificate that is not a
/// usable trust anchor, or holds no certificate refuses.
pub fn operator_ca_certificates(
    ca_files: &[&Path],
) -> Result<Vec<CertificateDer<'static>>, OutboundTlsError> {
    let mut certificates = Vec::new();
    for path in ca_files {
        let invalid = || OutboundTlsError::CaFileInvalid {
            path: path.to_path_buf(),
        };
        let pem = std::fs::read(path).map_err(|_| OutboundTlsError::CaFileUnreadable {
            path: path.to_path_buf(),
        })?;
        let mut anchors = RootCertStore::empty();
        for certificate in CertificateDer::pem_slice_iter(&pem) {
            let certificate = certificate.map_err(|_| invalid())?;
            anchors.add(certificate.clone()).map_err(|_| invalid())?;
            certificates.push(certificate);
        }
        if anchors.is_empty() {
            return Err(invalid());
        }
    }
    Ok(certificates)
}

/// The trust roots of an outbound client: the bundled web PKI roots plus every
/// certificate of the operator CA files.
pub fn root_store(ca_files: &[&Path]) -> Result<RootCertStore, OutboundTlsError> {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    // Every certificate already parsed as a trust anchor in `operator_ca_certificates`.
    roots.add_parsable_certificates(operator_ca_certificates(ca_files)?);
    Ok(roots)
}

/// The explicit TLS client configuration: the aws-lc-rs provider, the safe default
/// protocol versions, and [`root_store`] as the trust roots. No client certificate.
pub fn client_config(ca_files: &[&Path]) -> Result<ClientConfig, OutboundTlsError> {
    let roots = root_store(ca_files)?;
    Ok(ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|_| OutboundTlsError::ProtocolVersions)?
        .with_root_certificates(roots)
        .with_no_client_auth())
}

/// The operator CA file the engine was started with (the `tls.operator_ca_file`
/// knob), installed once at startup and read by every outbound client builder.
static OPERATOR_CA_FILE: OnceLock<PathBuf> = OnceLock::new();

/// Record the operator CA file the knob names. The first installation wins.
pub fn install_operator_ca_file(path: PathBuf) {
    let _ = OPERATOR_CA_FILE.set(path);
}

/// The operator CA file the knob named, if any.
pub fn operator_ca_file() -> Option<&'static Path> {
    OPERATOR_CA_FILE.get().map(PathBuf::as_path)
}

#[cfg(test)]
mod tests;
