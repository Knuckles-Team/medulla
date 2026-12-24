use super::*;
use medulla_kernel::crypto::{AtRestConfig, EncryptionRequiredMode};
use std::io::Write;
use std::sync::Mutex;

#[derive(Clone, Default)]
struct Log(Arc<Mutex<Vec<u8>>>);

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// Open the store in `dir` under `crypto`, close it, and answer whether the log named the
/// consequence for media records.
fn warned(dir: &str, crypto: &AtRestConfig) -> bool {
    let log = Log::default();
    let writer = log.clone();
    let subscriber = tracing_subscriber::fmt()
        .with_ansi(false)
        .with_max_level(tracing::Level::WARN)
        .with_writer(move || writer.clone())
        .finish();
    // Another test may reach the same log line first, on a thread without a subscriber, and the
    // line would then stay off. A second live subscriber makes every line ask all of them.
    static ANCHOR: std::sync::LazyLock<tracing::Dispatch> = std::sync::LazyLock::new(|| {
        tracing::Dispatch::new(tracing::subscriber::NoSubscriber::default())
    });
    std::sync::LazyLock::force(&ANCHOR);
    let backend = tracing::subscriber::with_default(subscriber, || {
        tracing::callsite::rebuild_interest_cache();
        RedbBackend::open_with_shards_and_crypto(dir.to_string(), 64, 2, crypto)
    })
    .expect("open");
    assert_eq!(backend.close(), Ok(()));
    let text = String::from_utf8(log.0.lock().unwrap().clone()).unwrap();
    text.contains("media records are refused")
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R798.3
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_store_without_a_data_key_is_named_at_the_start() {
    let _env = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let without = AtRestConfig::unencrypted().with_required(EncryptionRequiredMode::Warn);
    let dir = tempfile::tempdir().expect("directory");
    let path = dir.path().to_string_lossy().to_string();
    assert!(warned(&path, &without), "an empty store");
    assert!(!warned(&path, &AtRestConfig::unencrypted()), "not asked");

    let backend =
        RedbBackend::open_with_shards_and_crypto(path.clone(), 64, 2, &without).expect("open");
    let seed = medulla_protocol_types::protocol::Method::AddNode {
        node_id: "seed".to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({})).expect("encode"),
    };
    backend.record_durable("g", &seed).await.expect("seed");
    assert_eq!(backend.close(), Ok(()));
    assert!(!warned(&path, &without), "a store with a graph");

    let keyed = tempfile::tempdir().expect("directory");
    let key = AtRestConfig::sealed_under(&medulla_kernel::crypto::EncryptionKeyConfig::new(
        medulla_kernel::crypto::EncryptionKeyRef::legacy(),
        b"start-warning-key".to_vec(),
    ))
    .with_required(EncryptionRequiredMode::Warn);
    assert!(
        !warned(&keyed.path().to_string_lossy(), &key),
        "a store with a key"
    );
}
