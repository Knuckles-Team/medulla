//! A vector store whose stored bytes can not be read (MEDULLA-DURABLE-KERNEL-R895.1).
//!
//! The graph of such a store opens. The store is marked, so it refuses a write and it does not
//! serialize, and no image of it can replace the stored bytes. A read of it returns nothing,
//! which a caller could take for "nothing found"; so each read leaves a note on its thread, and
//! the request that made the read answers [`REFUSAL`] in place of its result.

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

/// What a request that needs the vectors of such a graph answers.
pub const REFUSAL: &str = "ENGINE_UNAVAILABLE: the stored vectors of this graph can not be read; \
     they are kept as they are, and no vector of this graph is searched or written";

static FOUND: AtomicU64 = AtomicU64::new(0);

thread_local! {
    static NOTED: Cell<bool> = const { Cell::new(false) };
}

/// Count one graph whose vector store could not be read when it opened.
pub fn count_one() {
    FOUND.fetch_add(1, Ordering::Relaxed);
}

/// How many times this process opened a graph whose vector store could not be read.
pub fn count() -> u64 {
    FOUND.load(Ordering::Relaxed)
}

/// Note that this thread read an unreadable store.
pub fn note() {
    NOTED.with(|noted| noted.set(true));
}

/// Whether this thread read an unreadable store since the last call.
pub fn take() -> bool {
    NOTED.with(|noted| noted.replace(false))
}

/// Run `work` on this thread and say whether it read an unreadable store.
pub fn watched<T>(work: impl FnOnce() -> T) -> (T, bool) {
    let before = take();
    let output = work();
    let read = take();
    if before {
        note();
    }
    (output, read)
}

/// Drive a request to its end and say whether it read an unreadable store. Each poll is watched
/// on the thread that runs it, so requests that share a thread do not see each other's notes.
pub struct Watched<F> {
    request: Pin<Box<F>>,
    read: bool,
}

impl<F: Future> Watched<F> {
    /// Watch `request`.
    pub fn new(request: F) -> Self {
        Self {
            request: Box::pin(request),
            read: false,
        }
    }
}

impl<F: Future> Future for Watched<F> {
    type Output = (F::Output, bool);

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let (step, read) = watched(|| self.request.as_mut().poll(context));
        self.read |= read;
        step.map(|output| (output, self.read))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::semantic::SemanticStore;

    // spec: MEDULLA-DURABLE-KERNEL-R895.1
    #[test]
    fn an_unreadable_store_refuses_writes_and_images_and_notes_every_read() {
        let store = SemanticStore::unreadable();
        let mut copy = store.clone();
        assert!(copy.is_unreadable());
        assert!(copy.add_embedding("a".into(), vec![1.0]).is_err());
        assert!(rmp_serde::to_vec_named(&copy).is_err());

        assert!(watched(|| store.semantic_search(&[1.0], 1)).1);
        assert!(watched(|| store.semantic_search_filtered(&[1.0], 1, |_| true)).1);
        assert!(watched(|| store.get_embedding("a")).1);
        assert!(watched(|| store.exact_rank_candidates(&[1.0], ["a"], 1)).1);
        assert!(!watched(|| SemanticStore::new().get_embedding("a")).1);
        assert_ne!(store.generation(), store.generation());
    }
}
