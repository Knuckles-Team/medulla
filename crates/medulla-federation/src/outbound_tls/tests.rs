//! Proof that the S3 client builds over the explicit outbound TLS configuration
//! (MEDULLA-DURABLE-KERNEL-R881.3).

use rustls::NamedGroup;

// spec: MEDULLA-DURABLE-KERNEL-R881.3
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
