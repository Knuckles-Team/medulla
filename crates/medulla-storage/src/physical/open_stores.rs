//! Every owner file this process opened for writing (MEDULLA-DURABLE-KERNEL-R006.9).
//!
//! A store can sit in a process-wide slot that nothing drops. Its file would then stay marked for
//! repair after a normal stop. A stop therefore closes whatever is still open here, and
//! afterwards asks each file whether it was closed.

use crate::owner::layout::OwnerLayout;
use crate::physical::root::PhysicalStore;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, Weak};

static OPENED: Mutex<BTreeMap<PathBuf, Weak<PhysicalStore>>> = Mutex::new(BTreeMap::new());

const REGISTRY_POISONED: &str = "the registry of opened stores is poisoned";

/// One store that is still open.
pub struct OpenStore {
    path: PathBuf,
    store: Arc<PhysicalStore>,
}

impl OpenStore {
    pub fn path(&self) -> &Path {
        &self.path
    }

    /// Whether this is a graph shard. Its writer thread commits what it holds before it closes the
    /// file, so a stop leaves the shard to that thread.
    pub fn is_graph_shard(&self) -> bool {
        self.store.manifest().layout == OwnerLayout::GraphShard
    }

    /// Release the file and write its clean-shutdown marker. A later use of the store is refused.
    pub fn close(self) {
        self.store.close();
    }
}

pub(crate) fn register(store: &Arc<PhysicalStore>) {
    OPENED
        .lock()
        .expect(REGISTRY_POISONED)
        .insert(store.physical_path().to_path_buf(), Arc::downgrade(store));
}

/// The stores below `root` that this process opened for writing and has not closed.
pub fn open_stores(root: &Path) -> Vec<OpenStore> {
    let root = canonical(root);
    let opened = OPENED.lock().expect(REGISTRY_POISONED);
    opened
        .iter()
        .filter(|(path, _)| path.starts_with(&root))
        .filter_map(|(path, store)| {
            let store = store.upgrade().filter(|store| store.is_open())?;
            Some(OpenStore {
                path: path.clone(),
                store,
            })
        })
        .collect()
}

/// The stores below `root` that this process opened for writing and whose file is not closed,
/// each with the reason. Every file is opened read-only once, so the caller must own `root`.
pub fn unclosed_stores(root: &Path) -> Vec<(PathBuf, String)> {
    let root = canonical(root);
    let opened: Vec<PathBuf> = {
        let opened = OPENED.lock().expect(REGISTRY_POISONED);
        opened
            .keys()
            .filter(|path| path.starts_with(&root) && path.exists())
            .cloned()
            .collect()
    };
    opened
        .into_iter()
        .filter_map(
            |path| match crate::recovery::authority::store_closed_cleanly(&path) {
                Ok(true) => None,
                Ok(false) => Some((path, "the file is marked for repair".to_string())),
                Err(reason) => Some((path, reason)),
            },
        )
        .collect()
}

/// Stores are registered under their canonical path.
fn canonical(root: &Path) -> PathBuf {
    root.canonicalize().unwrap_or_else(|_| root.to_path_buf())
}
