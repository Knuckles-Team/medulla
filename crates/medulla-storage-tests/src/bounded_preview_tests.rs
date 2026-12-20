use medulla_storage::owner::sql_checkpoint_upgrade::preview::bounded::BoundedPreviewBackend;
use medulla_storage::owner::sql_checkpoint_upgrade::preview::exclusive_backend;
use redb::StorageBackend;
use std::fs::{File, OpenOptions};
use std::io;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

#[test]
fn growth_and_overflow_are_refused_before_modifying_preview() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preview.redb");
    let attempts: [fn(&BoundedPreviewBackend) -> io::Result<()>; 2] = [
        |backend| backend.write(u64::MAX, b"overflow"),
        |backend| backend.set_len(9),
    ];
    for attempt in attempts {
        std::fs::write(&path, b"original").unwrap();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(&path)
            .unwrap();
        let (inner, reservation) = exclusive_backend(file, &path).unwrap();
        let poison = Arc::new(AtomicBool::new(false));
        let backend = BoundedPreviewBackend::new(inner, reservation, 8, poison.clone());
        assert!(attempt(&backend).is_err());
        assert_eq!(std::fs::read(&path).unwrap(), b"original");
        assert!(poison.load(Ordering::Acquire));
        assert_eq!(std::fs::metadata(&path).unwrap().len(), 8);
    }
}

#[test]
fn delegated_io_failure_survives_backend_drop() {
    let directory = tempfile::tempdir().unwrap();
    let path = directory.path().join("preview.redb");
    std::fs::write(&path, b"original").unwrap();
    let (inner, reservation) = exclusive_backend(File::open(&path).unwrap(), &path).unwrap();
    let poison = Arc::new(AtomicBool::new(false));
    let backend = BoundedPreviewBackend::new(inner, reservation, 8, poison.clone());
    assert!(backend.write(0, b"changed!").is_err());
    drop(backend);
    assert!(poison.load(Ordering::Acquire));
    assert_eq!(std::fs::read(&path).unwrap(), b"original");
}
