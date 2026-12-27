//! What a request that only reads began to read of a graph, kept until the request ends.
//!
//! A graph takes over a whole new image of its rows in one step
//! (MEDULLA-DURABLE-KERNEL-R064.10). A request that reads at that moment goes on with the image it
//! began with, the next request sees the new one. The graph gives the old image to every such
//! request before it shows the new one; the last request that ends lets it go. Nobody waits.

use std::any::Any;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Weak};

use parking_lot::Mutex;

type AnyImage = Arc<dyn Any + Send + Sync>;

/// The requests that read now, by the address of what they keep.
static READERS: Mutex<Option<HashMap<usize, Weak<Kept>>>> = Mutex::new(None);

/// The images one reading request keeps, by the number of their graph.
#[derive(Default)]
pub(crate) struct Kept {
    any: AtomicBool,
    images: Mutex<Vec<(u64, AnyImage)>>,
}

impl Kept {
    /// A new reading request.
    pub(crate) fn begin() -> Arc<Self> {
        let kept = Arc::new(Self::default());
        READERS
            .lock()
            .get_or_insert_default()
            .insert(Arc::as_ptr(&kept) as usize, Arc::downgrade(&kept));
        kept
    }

    /// The image of the graph `graph` this request began with, when the graph has another by now.
    pub(crate) fn image(&self, graph: u64) -> Option<AnyImage> {
        if !self.any.load(Ordering::Acquire) {
            return None;
        }
        let images = self.images.lock();
        let kept = images.iter().find(|(of, _)| *of == graph)?;
        Some(Arc::clone(&kept.1))
    }

    fn keep(&self, graph: u64, image: &AnyImage) {
        let mut images = self.images.lock();
        // The first one is what the request began with; it saw none of those between.
        if images.iter().all(|(of, _)| *of != graph) {
            images.push((graph, Arc::clone(image)));
            self.any.store(true, Ordering::Release);
        }
    }

    pub(crate) fn let_go(&self) {
        let gone = std::mem::take(&mut *self.images.lock());
        self.any.store(false, Ordering::Release);
        drop(gone);
    }
}

impl Drop for Kept {
    fn drop(&mut self) {
        if let Some(readers) = READERS.lock().as_mut() {
            readers.remove(&(std::ptr::from_ref(self) as usize));
        }
    }
}

/// Let every request that reads now keep `image` of the graph `graph`, then run `show`, which
/// shows the next one. A request that begins in between waits for `show`, which is one step.
pub fn replace<T>(graph: u64, image: &AnyImage, show: impl FnOnce() -> T) -> T {
    // They go after the lock: the last holder of a request's notes takes it.
    let mut reading: Vec<Arc<Kept>> = Vec::new();
    let mut readers = READERS.lock();
    reading.extend(
        readers
            .iter()
            .flat_map(|all| all.values())
            .filter_map(Weak::upgrade),
    );
    for kept in &reading {
        kept.keep(graph, image);
    }
    let shown = show();
    drop(readers.take_if(|all| all.is_empty()));
    drop(readers);
    shown
}
