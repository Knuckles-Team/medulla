//! A vector store whose stored bytes can not be read (MEDULLA-DURABLE-KERNEL-R895.1).
//!
//! The graph of such a store opens. The store is marked, so it refuses a write and it does not
//! serialize, and no image of it can replace the stored bytes. A read of it returns nothing,
//! which a caller could take for "nothing found". So a request runs in a [`Watched`] scope that
//! keeps a note of such a read: the request answers [`REFUSAL`] in place of its result, and
//! [`admit_commit`] refuses a commit that would store something derived from that read.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

/// What a request that needs the vectors of such a graph answers.
pub const REFUSAL: &str = "ENGINE_UNAVAILABLE: the stored vectors of this graph can not be read; \
     they are kept as they are, and no vector of this graph is searched or written";

static FOUND: AtomicU64 = AtomicU64::new(0);

/// What one request did so far.
#[derive(Default)]
struct Notes {
    read: AtomicBool,
    committed: AtomicBool,
}

impl Notes {
    /// A request that committed before it read keeps its answer: the commit stands.
    fn refuses(&self) -> bool {
        self.read.load(Ordering::Acquire) && !self.committed.load(Ordering::Acquire)
    }
}

thread_local! {
    static SCOPE: RefCell<Option<Arc<Notes>>> = const { RefCell::new(None) };
}

/// Puts the outer scope back, also when the work panics.
struct Restore(Option<Arc<Notes>>);

impl Drop for Restore {
    fn drop(&mut self) {
        let outer = self.0.take();
        SCOPE.with(|scope| *scope.borrow_mut() = outer);
    }
}

fn within<T>(notes: Option<Arc<Notes>>, work: impl FnOnce() -> T) -> T {
    let _restore = Restore(SCOPE.with(|scope| scope.replace(notes)));
    work()
}

fn current() -> Option<Arc<Notes>> {
    SCOPE.with(|scope| scope.borrow().clone())
}

/// Count one graph whose vector store could not be read when it opened.
pub fn count_one() {
    FOUND.fetch_add(1, Ordering::Relaxed);
}

/// How many times this process opened a graph whose vector store could not be read.
pub fn count() -> u64 {
    FOUND.load(Ordering::Relaxed)
}

/// Note that the running request read an unreadable store. Outside a scope there is no note.
pub fn note() {
    if let Some(notes) = current() {
        notes.read.store(true, Ordering::Release);
    }
}

/// Admit one durable commit of the running request, or refuse it because the request read an
/// unreadable store and would store what it derived without the vectors.
pub fn admit_commit() -> Result<(), String> {
    let Some(notes) = current() else {
        return Ok(());
    };
    if notes.refuses() {
        return Err(REFUSAL.to_string());
    }
    notes.committed.store(true, Ordering::Release);
    Ok(())
}

/// Run `work` on this thread, and refuse its result if it read an unreadable store.
pub fn refuse_if_read<T>(work: impl FnOnce() -> T) -> Result<T, String> {
    let notes = Arc::new(Notes::default());
    let output = within(Some(Arc::clone(&notes)), work);
    if notes.refuses() {
        note();
        return Err(REFUSAL.to_string());
    }
    Ok(output)
}

/// Carry the scope of the caller into `work`, which runs on another thread.
pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let notes = current();
    move || within(notes, work)
}

/// A request in its scope. Each poll enters the scope on the thread that runs it, so requests
/// that share a thread do not see each other's notes.
pub struct Watched<F> {
    request: Pin<Box<F>>,
    notes: Option<Arc<Notes>>,
}

impl<F: Future> Watched<F> {
    /// Run `request` in a scope of its own.
    pub fn new(request: F) -> Self {
        Self {
            request: Box::pin(request),
            notes: Some(Arc::default()),
        }
    }

    /// Run `request`, which another task drives, in the scope of the caller.
    pub fn carried(request: F) -> Self {
        Self {
            request: Box::pin(request),
            notes: current(),
        }
    }
}

impl<F: Future> Future for Watched<F> {
    /// The output, and whether it must be refused.
    type Output = (F::Output, bool);

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<Self::Output> {
        let notes = self.notes.clone();
        let step = within(notes.clone(), || self.request.as_mut().poll(context));
        step.map(|output| (output, notes.is_some_and(|notes| notes.refuses())))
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

        let refused = |read: &dyn Fn()| refuse_if_read(read).is_err();
        assert!(refused(&|| drop(store.semantic_search(&[1.0], 1))));
        assert!(refused(&|| drop(store.semantic_search_filtered(
            &[1.0],
            1,
            |_| true
        ))));
        assert!(refused(&|| drop(store.get_embedding("a"))));
        assert!(refused(&|| drop(store.exact_rank_candidates(
            &[1.0],
            ["a"],
            1
        ))));
        assert!(!refused(&|| drop(SemanticStore::new().get_embedding("a"))));
        assert_ne!(store.generation(), store.generation());
    }

    // spec: MEDULLA-DURABLE-KERNEL-R895.1
    #[test]
    fn a_commit_after_such_a_read_is_refused_and_a_commit_before_it_stands() {
        let read_then_commit = refuse_if_read(|| {
            std::thread::scope(|scope| {
                scope.spawn(carry(note));
            });
            admit_commit()
        });
        assert_eq!(read_then_commit, Err(REFUSAL.to_string()));
        let commit_then_read = refuse_if_read(|| {
            let admitted = admit_commit();
            note();
            admitted
        });
        assert_eq!(commit_then_read, Ok(Ok(())));
        note();
        assert_eq!(admit_commit(), Ok(()), "no scope, no note");
    }
}
