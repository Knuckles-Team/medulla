//! The object-store HTTP connector over the explicit TLS configuration
//! (MEDULLA-DURABLE-KERNEL-R881.3).
//!
//! Every S3 client the engine builds takes this connector, so its HTTP stack hands
//! the explicit [`super::client_config`] to the HTTP client and never consults a
//! process-wide crypto provider. The client options the object-store builders set
//! are kept: `allow_http` maps to `https_only`, and the timeouts, pool, HTTP version,
//! proxy, user agent and default headers carry over. Response compression stays off,
//! as the object store's own client has it. Options that would weaken verification
//! (`allow_invalid_certificates`) or add trust outside the operator CA file
//! (`proxy_ca_certificate`) are refused.

use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

use object_store::aws::AmazonS3Builder;
use object_store::client::{ClientConfigKey, ClientOptions, HttpClient, HttpConnector};
use rustls::ClientConfig;

use super::OutboundTlsError;

/// The store name object-store errors from this connector carry.
const STORE: &str = "S3";

/// An object-store [`HttpConnector`] whose clients use one explicit TLS configuration.
#[derive(Debug, Clone)]
pub struct ObjectStoreTlsConnector {
    config: Arc<ClientConfig>,
}

impl ObjectStoreTlsConnector {
    /// A connector over `config`.
    pub fn new(config: ClientConfig) -> Self {
        Self {
            config: Arc::new(config),
        }
    }

    /// A connector over [`super::client_config`] with these operator CA files.
    pub fn from_ca_files(ca_files: &[&Path]) -> Result<Self, OutboundTlsError> {
        Ok(Self::new(super::client_config(ca_files)?))
    }

    /// The TLS configuration every client of this connector uses.
    pub fn tls_config(&self) -> &ClientConfig {
        &self.config
    }

    /// Build the HTTP client for `options` over the explicit TLS configuration.
    pub fn reqwest_client(&self, options: &ClientOptions) -> object_store::Result<reqwest::Client> {
        if flag(options, ClientConfigKey::AllowInvalidCertificates) {
            return Err(generic(OutboundTlsError::ClientOptionRefused {
                option: "allow_invalid_certificates",
            }));
        }
        if options
            .get_config_value(&ClientConfigKey::ProxyCaCertificate)
            .is_some()
        {
            return Err(generic(OutboundTlsError::ClientOptionRefused {
                option: "proxy_ca_certificate",
            }));
        }
        let mut builder = reqwest::Client::builder()
            .tls_backend_preconfigured(ClientConfig::clone(&self.config))
            .https_only(!flag(options, ClientConfigKey::AllowHttp))
            .no_gzip()
            .no_brotli()
            .no_zstd()
            .no_deflate();
        if let Some(agent) = options.get_config_value(&ClientConfigKey::UserAgent) {
            builder = builder.user_agent(agent);
        }
        if let Some(headers) = options.get_default_headers() {
            builder = builder.default_headers(headers.clone());
        }
        if let Some(url) = options.get_config_value(&ClientConfigKey::ProxyUrl) {
            let mut proxy = reqwest::Proxy::all(url).map_err(generic)?;
            if let Some(excludes) = options.get_config_value(&ClientConfigKey::ProxyExcludes) {
                proxy = proxy.no_proxy(reqwest::NoProxy::from_string(&excludes));
            }
            builder = builder.proxy(proxy);
        }
        if let Some(timeout) = duration(options, ClientConfigKey::Timeout)? {
            builder = builder.timeout(timeout);
        }
        if let Some(timeout) = duration(options, ClientConfigKey::ConnectTimeout)? {
            builder = builder.connect_timeout(timeout);
        }
        if let Some(timeout) = duration(options, ClientConfigKey::ReadTimeout)? {
            builder = builder.read_timeout(timeout);
        }
        if let Some(timeout) = duration(options, ClientConfigKey::PoolIdleTimeout)? {
            builder = builder.pool_idle_timeout(timeout);
        }
        if let Some(max) = number::<usize>(options, ClientConfigKey::PoolMaxIdlePerHost)? {
            builder = builder.pool_max_idle_per_host(max);
        }
        if let Some(interval) = duration(options, ClientConfigKey::Http2KeepAliveInterval)? {
            builder = builder.http2_keep_alive_interval(interval);
        }
        if let Some(timeout) = duration(options, ClientConfigKey::Http2KeepAliveTimeout)? {
            builder = builder.http2_keep_alive_timeout(timeout);
        }
        if flag(options, ClientConfigKey::Http2KeepAliveWhileIdle) {
            builder = builder.http2_keep_alive_while_idle(true);
        }
        if let Some(size) = number::<u32>(options, ClientConfigKey::Http2MaxFrameSize)? {
            builder = builder.http2_max_frame_size(Some(size));
        }
        if flag(options, ClientConfigKey::Http1Only) {
            builder = builder.http1_only();
        }
        if flag(options, ClientConfigKey::Http2Only) {
            builder = builder.http2_prior_knowledge();
        }
        builder.build().map_err(generic)
    }
}

impl HttpConnector for ObjectStoreTlsConnector {
    fn connect(&self, options: &ClientOptions) -> object_store::Result<HttpClient> {
        Ok(HttpClient::new(self.reqwest_client(options)?))
    }
}

/// `AmazonS3Builder::from_env()` with the explicit-TLS connector over the optional
/// operator CA file. Every engine S3 client starts here.
pub fn s3_builder_from_env(
    operator_ca: Option<&Path>,
) -> Result<AmazonS3Builder, OutboundTlsError> {
    let ca_files: Vec<&Path> = operator_ca.into_iter().collect();
    Ok(AmazonS3Builder::from_env()
        .with_http_connector(ObjectStoreTlsConnector::from_ca_files(&ca_files)?))
}

fn generic(error: impl std::error::Error + Send + Sync + 'static) -> object_store::Error {
    object_store::Error::Generic {
        store: STORE,
        source: Box::new(error),
    }
}

/// A boolean client option, read the way the object store reads one.
fn flag(options: &ClientOptions, key: ClientConfigKey) -> bool {
    options.get_config_value(&key).is_some_and(|value| {
        matches!(
            value.trim().to_ascii_lowercase().as_str(),
            "1" | "true" | "on" | "yes" | "y"
        )
    })
}

fn duration(
    options: &ClientOptions,
    key: ClientConfigKey,
) -> object_store::Result<Option<Duration>> {
    options
        .get_config_value(&key)
        .map(|value| humantime::parse_duration(value.trim()).map_err(generic))
        .transpose()
}

fn number<T>(options: &ClientOptions, key: ClientConfigKey) -> object_store::Result<Option<T>>
where
    T: std::str::FromStr,
    T::Err: std::error::Error + Send + Sync + 'static,
{
    options
        .get_config_value(&key)
        .map(|value| value.trim().parse::<T>().map_err(generic))
        .transpose()
}
