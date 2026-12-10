//! The object-store client, built from the spec's secret references
//! (MEDULLA-OBJECT-STORAGE-BACKEND-R002.2).
//!
//! Each [`SecretRef`](medulla_storage::SecretRef) of an `object_store` spec
//! names one environment variable of the engine process; its value is the
//! secret. The endpoint, bucket and root resolve first, the endpoint scheme is
//! checked, and only then is the client built, so every refusal happens before
//! any request to the store. The client is the same `object_store` S3 builder
//! the blob store uses; no second client type exists. Its HTTP stack runs on the
//! explicit outbound TLS configuration with the operator CA file, if one is
//! configured (MEDULLA-DURABLE-KERNEL-R881.3).

use std::path::Path;
use std::sync::Arc;

use medulla_storage::{SecretRef, StorageBackendSpec};
use object_store::aws::S3ConditionalPut;
use object_store::ObjectStore;

use super::ObjectStoreOpenRefusal;

/// Resolve one secret reference from the process environment. An unset or
/// empty variable refuses with the field name; the value is never echoed.
fn resolve_secret(
    field: &'static str,
    reference: &Option<SecretRef>,
    lookup: SecretLookup<'_>,
) -> Result<String, ObjectStoreOpenRefusal> {
    let Some(SecretRef(name)) = reference else {
        return Err(ObjectStoreOpenRefusal::SecretUnresolved { field });
    };
    match lookup(name.trim()) {
        Some(value) if !value.trim().is_empty() => Ok(value),
        _ => Err(ObjectStoreOpenRefusal::SecretUnresolved { field }),
    }
}

/// Where a secret reference gets its value: the variable of that name in a deployed engine
/// ([`process_env_secret`]), a fixed table in a test. The engine composes one lookup and hands it
/// down; nothing below it reads the process environment, so a test never has to mutate it.
pub type SecretLookup<'a> = &'a dyn Fn(&str) -> Option<String>;

/// The deployed lookup: the environment variable named by the reference.
pub fn process_env_secret(name: &str) -> Option<String> {
    std::env::var(name).ok()
}

/// The scheme and host of an `http://` or `https://` endpoint.
fn scheme_and_host(endpoint: &str) -> Option<(String, String)> {
    let (scheme, rest) = endpoint.trim().split_once("://")?;
    let authority = rest.split(['/', '?', '#']).next().unwrap_or("");
    let authority = authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host);
    let host = if let Some(bracketed) = authority.strip_prefix('[') {
        bracketed.split(']').next().unwrap_or("")
    } else {
        authority.split(':').next().unwrap_or("")
    };
    Some((scheme.to_ascii_lowercase(), host.to_ascii_lowercase()))
}

/// Whether `host` names the loopback interface.
fn is_loopback_host(host: &str) -> bool {
    matches!(host, "127.0.0.1" | "::1" | "localhost")
}

/// Build the object-store client of an `object_store` spec and return it with
/// the root key prefix. Refusals: `OBJECT_STORE_SECRET_UNRESOLVED`,
/// `EXTERNAL_PLACEMENT_FORBIDDEN`, `OBJECT_STORE_PLAIN_HTTP_REFUSED` and
/// `OBJECT_STORE_CLIENT_INVALID`, each before any request to the store.
pub fn resolve_object_store_client(
    spec: &StorageBackendSpec,
) -> Result<(Arc<dyn ObjectStore>, String), ObjectStoreOpenRefusal> {
    resolve_object_store_client_with(
        spec,
        &process_env_secret,
        medulla_server_api::knob_config::tls_operator_ca_file(),
    )
}

/// [`resolve_object_store_client`] with the secret references resolved through `lookup`
/// and the TLS client trusting `operator_ca` beside the bundled roots.
pub fn resolve_object_store_client_with(
    spec: &StorageBackendSpec,
    lookup: SecretLookup<'_>,
    operator_ca: Option<&Path>,
) -> Result<(Arc<dyn ObjectStore>, String), ObjectStoreOpenRefusal> {
    let StorageBackendSpec::ObjectStore {
        endpoint,
        bucket,
        root,
        ..
    } = spec
    else {
        return Err(ObjectStoreOpenRefusal::WrongVariant);
    };
    let endpoint = resolve_secret("endpoint", endpoint, lookup)?;
    let bucket = resolve_secret("bucket", bucket, lookup)?;
    let root = resolve_secret("root", root, lookup)?;
    spec.check_endpoint_scheme(&endpoint)
        .map_err(ObjectStoreOpenRefusal::Spec)?;
    let (scheme, host) =
        scheme_and_host(&endpoint).ok_or_else(|| ObjectStoreOpenRefusal::ClientBuild {
            reason: "endpoint is not an http or https url".to_string(),
        })?;
    let allow_http = match scheme.as_str() {
        "https" => false,
        "http" if is_loopback_host(&host) => true,
        "http" => return Err(ObjectStoreOpenRefusal::PlainHttpNotLoopback),
        _ => {
            return Err(ObjectStoreOpenRefusal::ClientBuild {
                reason: "endpoint is not an http or https url".to_string(),
            })
        }
    };
    let client = medulla_federation::outbound_tls::s3_builder_from_env(operator_ca)
        .map_err(|error| ObjectStoreOpenRefusal::ClientBuild {
            reason: error.to_string(),
        })?
        .with_endpoint(endpoint)
        .with_bucket_name(bucket)
        .with_virtual_hosted_style_request(false)
        .with_conditional_put(S3ConditionalPut::ETagMatch)
        .with_allow_http(allow_http)
        .build()
        .map_err(|error| ObjectStoreOpenRefusal::ClientBuild {
            reason: error.to_string(),
        })?;
    Ok((Arc::new(client), root))
}
