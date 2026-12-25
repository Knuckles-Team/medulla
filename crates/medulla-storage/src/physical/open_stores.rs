//! Every owner file this process opened for writing (MEDULLA-DURABLE-KERNEL-R006.9).
//!
//! A store can sit in a process-wide slot that nothing drops. Its file would then stay marked for
//! repair after a normal stop. A stop therefore closes whatever is still open here, and
//! afterwards asks each file whether it was closed.

use crate::kernel::StoreOpenOptions;
use crate::owner::identity::PhysicalStoreIdentity;
use crate::owner::layout::OwnerLayout;
use crate::physical::root::PhysicalStore;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Condvar, Mutex, Weak};

use medulla_protocol_types_result_contract::storage_wire::RecoveryStoreCounts;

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

/// The closed files a backup is reading. An open of one waits for the end of the copy.
static COPIED: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
static COPY_ENDED: Condvar = Condvar::new();

/// How long a copy waits for a store that another thread is just opening.
const OPENING_ATTEMPTS: u32 = 200;
const OPENING_PAUSE: std::time::Duration = std::time::Duration::from_millis(50);

/// Marks one closed file as being copied, as long as it lives.
struct Copied(PathBuf);

impl Copied {
    fn mark(path: PathBuf) -> Self {
        COPIED.lock().expect(REGISTRY_POISONED).insert(path.clone());
        Self(path)
    }
}

impl Drop for Copied {
    fn drop(&mut self) {
        COPIED.lock().expect(REGISTRY_POISONED).remove(&self.0);
        COPY_ENDED.notify_all();
    }
}

/// Wait until no backup reads the closed file at `path`: a file has one opener at a time.
pub(crate) fn wait_for_copy(path: &Path) {
    let path = canonical(path);
    let copied = COPIED.lock().expect(REGISTRY_POISONED);
    drop(
        COPY_ENDED
            .wait_while(copied, |copied| copied.contains(&path))
            .expect(REGISTRY_POISONED),
    );
}

/// The store of `path`, when this process has it open.
fn open_store(path: &Path) -> Option<Arc<PhysicalStore>> {
    OPENED
        .lock()
        .expect(REGISTRY_POISONED)
        .get(path)
        .and_then(Weak::upgrade)
        .filter(|store| store.is_open())
}

/// Copy the owner file at `path` into the new file `destination`, from one snapshot
/// (MEDULLA-DURABLE-KERNEL-R862.17). A store this process has open is read through its open handle
/// while it goes on serving. A store nobody has open is opened for the copy, under the identity
/// and layout its owner declares, and closed after it; an open of it in between waits.
pub fn backup_store_file(
    path: &Path,
    identity: &PhysicalStoreIdentity,
    layout: OwnerLayout,
    destination: &Path,
) -> Result<RecoveryStoreCounts, String> {
    let path = canonical(path);
    let copy = |store: &PhysicalStore| {
        let manifest = store.manifest();
        if manifest.physical_identity != *identity || manifest.layout != layout {
            return Err("the store file is not the store its name declares".to_string());
        }
        crate::recovery::backup::backup_recovery_store_of(store, destination)
    };
    let mut attempt = 0;
    loop {
        if let Some(store) = open_store(&path) {
            return copy(&store);
        }
        let copied = Copied::mark(path.clone());
        match crate::kernel::open_physical_now(
            &path,
            identity.clone(),
            None,
            layout,
            StoreOpenOptions::default(),
        ) {
            Ok(store) => {
                let counts = copy(&store);
                store.close();
                return counts;
            }
            // Another thread is opening the store: it is registered in a moment.
            Err(_) if attempt < OPENING_ATTEMPTS => {
                drop(copied);
                attempt += 1;
                std::thread::sleep(OPENING_PAUSE);
            }
            Err(error) => return Err(error),
        }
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
