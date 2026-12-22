//! The server program runs as one server.

use crate::test_support;
use medulla_server::server_startup::REPLICATION_SETTINGS;

// spec: MEDULLA-DURABLE-KERNEL-R897
/// Each replication setting alone ends the start with its name, before the server locks, upgrades
/// or creates a file of the data directory. The value is not repeated.
#[test]
fn each_replication_setting_is_refused_before_a_store_opens() {
    for setting in REPLICATION_SETTINGS {
        let dir = tempfile::tempdir().expect("tempdir");
        let data = dir.path().join("data");
        std::fs::create_dir(&data).expect("data directory");
        std::fs::write(data.join("graphs.redb"), b"a store").expect("write the store");
        let output = test_support::isolated_server_command()
            .env("GRAPH_SERVICE_AUTH_SECRET", "test")
            .env(setting, "configured-value")
            .arg("--socket-path")
            .arg(dir.path().join("engine.sock"))
            .arg("--persist-dir")
            .arg(&data)
            .output()
            .expect("run the server program");
        let message = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success(), "{setting}: {message}");
        assert!(
            message.contains("runs as one server"),
            "{setting}: {message}"
        );
        let named = message
            .split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .any(|word| word == setting);
        assert!(named, "{setting}: {message}");
        assert!(
            !message.contains("configured-value"),
            "{setting}: {message}"
        );
        let entries = std::fs::read_dir(&data).expect("read the data directory");
        assert_eq!(entries.count(), 1, "{setting}: {message}");
        let store = std::fs::read(data.join("graphs.redb")).expect("read the store");
        assert_eq!(store, b"a store", "{setting}: {message}");
    }
}
