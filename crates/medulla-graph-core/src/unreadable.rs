//! Stored rows that are there and can not be read (MEDULLA-DURABLE-KERNEL-R086.13).
//!
//! A handler that meets such a row while it plans a write goes on as if the row were absent.
//! [`note`] records it for the request that runs, and the commit asks [`refuse_commit`] before
//! it writes: a request that took an unreadable row for an absent one changes nothing.

use std::cell::RefCell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::task::{Context, Poll};

/// The refusal of a write that met an unreadable row. It names no row: the caller may not be
/// allowed to know it. The log names it.
pub const REFUSAL: &str =
    "GRAPH_UNREADABLE: a stored record this change depends on can not be read; nothing was changed";

thread_local! {
    static CURRENT: RefCell<Option<Arc<AtomicBool>>> = const { RefCell::new(None) };
}

/// One request, whose notes are its own.
struct Scoped<F> {
    work: Pin<Box<F>>,
    noted: Arc<AtomicBool>,
}

/// Puts the scope that was current before back, also when the work panics.
struct Restore(Option<Arc<AtomicBool>>);

impl Drop for Restore {
    fn drop(&mut self) {
        CURRENT.with(|current| *current.borrow_mut() = self.0.take());
    }
}

impl<F: Future> Future for Scoped<F> {
    type Output = F::Output;

    fn poll(mut self: Pin<&mut Self>, context: &mut Context<'_>) -> Poll<F::Output> {
        let noted = Arc::clone(&self.noted);
        let _restore = Restore(CURRENT.with(|current| current.borrow_mut().replace(noted)));
        self.work.as_mut().poll(context)
    }
}

/// Run one request. A request inside another one shares its notes.
pub fn scope<F: Future>(work: F) -> impl Future<Output = F::Output> {
    let noted = CURRENT
        .with(|current| current.borrow().clone())
        .unwrap_or_default();
    Scoped {
        work: Box::pin(work),
        noted,
    }
}

/// `work` with the notes of the request that hands it over, for work on another thread.
pub fn carry<T>(work: impl FnOnce() -> T) -> impl FnOnce() -> T {
    let noted = CURRENT.with(|current| current.borrow().clone());
    move || {
        let _restore =
            Restore(CURRENT.with(|current| std::mem::replace(&mut *current.borrow_mut(), noted)));
        work()
    }
}

/// Record that the stored row `id` is there and can not be read.
pub fn note(id: &str, reason: impl std::fmt::Display) {
    tracing::warn!("the stored row {id:?} can not be read: {reason}");
    CURRENT.with(|current| {
        if let Some(noted) = current.borrow().as_ref() {
            noted.store(true, Ordering::Relaxed);
        }
    });
}

/// The value of the stored row `id`, or `None` with a note when it does not decode. The error is
/// not logged: it may quote the content.
pub fn decoded<T, E>(id: &str, value: Result<T, E>) -> Option<T> {
    value.map_err(|_| note(id, "it does not decode")).ok()
}

/// A part the stored row `id` must have, or `None` with a note when it is missing.
pub fn required<T>(id: &str, value: Option<T>) -> Option<T> {
    if value.is_none() {
        note(id, "a required part is missing");
    }
    value
}

/// The row `id` as `read` decodes it. One that does not decode is noted, except when its
/// `tenant_key` names another tenant than `tenant`: for the caller that row is absent.
pub fn own_row<T>(
    id: &str,
    blob: &[u8],
    (tenant_key, tenant): (&str, &str),
    read: impl FnOnce(&[u8]) -> Option<T>,
) -> Option<T> {
    let row = read(blob);
    if row.is_none() {
        let foreign = medulla_types::msgpack::decode_property_value(blob).is_ok_and(|props| {
            props
                .get(tenant_key)
                .and_then(serde_json::Value::as_str)
                .is_some_and(|stamp| stamp != tenant)
        });
        if !foreign {
            note(id, "the row does not decode");
        }
    }
    row
}

/// Refuse the write of a request that met an unreadable row.
pub fn refuse_commit() -> Result<(), String> {
    let noted = CURRENT.with(|current| {
        current
            .borrow()
            .as_ref()
            .is_some_and(|noted| noted.load(Ordering::Relaxed))
    });
    if noted {
        Err(REFUSAL.to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run<F: Future>(work: F) -> F::Output {
        let mut work = Box::pin(work);
        let mut context = Context::from_waker(std::task::Waker::noop());
        loop {
            if let Poll::Ready(output) = work.as_mut().poll(&mut context) {
                return output;
            }
        }
    }

    /// Pending once, so that a scope is left and entered again.
    async fn pause() {
        let mut waited = false;
        std::future::poll_fn(|_| {
            if std::mem::replace(&mut waited, true) {
                Poll::Ready(())
            } else {
                Poll::Pending
            }
        })
        .await;
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn a_request_that_met_an_unreadable_row_commits_nothing() {
        run(scope(async {
            assert!(refuse_commit().is_ok());
            assert_eq!(decoded::<u8, _>("row", Ok::<_, String>(1)), Some(1));
            assert!(refuse_commit().is_ok());
            // A request inside this one tells it.
            scope(async { assert_eq!(decoded::<u8, _>("row", Err("cut off")), None) }).await;
            pause().await;
            assert_eq!(refuse_commit(), Err(REFUSAL.to_string()));
        }));
        assert!(refuse_commit().is_ok(), "nothing is left on the thread");
        run(scope(async { assert!(refuse_commit().is_ok()) }));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn work_on_another_thread_tells_the_request_that_waits_for_it() {
        run(scope(async {
            let work = carry(|| note("row", "cut off"));
            std::thread::spawn(work).join().unwrap();
            assert!(refuse_commit().is_err());
        }));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn the_damaged_row_of_another_tenant_stays_absent() {
        let row = |tenant: &str| {
            rmp_serde::to_vec_named(&serde_json::json!({"tenant_id": tenant})).unwrap()
        };
        let read = |blob: &[u8]| own_row("row", blob, ("tenant_id", "a"), |_| None::<u8>);
        run(scope(async {
            assert_eq!(read(&row("b")), None);
            assert!(refuse_commit().is_ok());
            assert_eq!(read(&row("a")), None);
            assert!(refuse_commit().is_err());
        }));
        run(scope(async {
            assert_eq!(read(&[0xc1]), None);
            assert!(refuse_commit().is_err());
        }));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn requests_that_take_turns_on_a_thread_keep_their_own_notes() {
        let mut context = Context::from_waker(std::task::Waker::noop());
        let mut met = Box::pin(scope(async {
            note("row", "cut off");
            pause().await;
            refuse_commit()
        }));
        let mut other = Box::pin(scope(async {
            pause().await;
            refuse_commit()
        }));
        assert!(met.as_mut().poll(&mut context).is_pending());
        assert!(other.as_mut().poll(&mut context).is_pending());
        assert_eq!(other.as_mut().poll(&mut context), Poll::Ready(Ok(())));
        assert_eq!(
            met.as_mut().poll(&mut context),
            Poll::Ready(Err(REFUSAL.to_string()))
        );
    }
}
