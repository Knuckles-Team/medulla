//! Stored rows that are there and can not be read (MEDULLA-DURABLE-KERNEL-R086.13).
//!
//! A handler that meets such a row while it plans a write goes on as if the row were absent.
//! [`note`] records it for the request that runs, and the commit asks [`refuse_commit`] before
//! it writes: a request that took an unreadable row for an absent one changes nothing. The notes
//! live in the scope of `medulla_semantic_index::unreadable`, and the durable commit asks again.

use medulla_semantic_index::unreadable::{admit_rows, note_row, RowFault, ROW_UNAVAILABLE};

/// Record that the stored row `id` is there and can not be read.
pub fn note(id: &str, reason: impl std::fmt::Display) {
    record(id, RowFault::Damaged, &reason);
}

/// Whether the store holds the row and can not read it, by the reason it gave.
fn is_damaged(reason: &str) -> bool {
    reason.contains("NODE_UNREADABLE")
}

/// Record that the store did not give the row `id`. A row the store itself can not read stays
/// so; every other failure may pass.
pub fn unavailable(id: &str, reason: &str) {
    let fault = if is_damaged(reason) {
        RowFault::Damaged
    } else {
        RowFault::Unavailable
    };
    record(id, fault, &reason);
}

/// Whether the row `id` is there when the store failed with `reason`: a row it can not read is,
/// any other failure is noted and refused.
pub fn stored(id: &str, reason: &str) -> Result<bool, String> {
    if is_damaged(reason) {
        return Ok(true);
    }
    unavailable(id, reason);
    Err(ROW_UNAVAILABLE.to_string())
}

/// The row `id` as `read` takes it from its properties. A listing leaves a row out that `read`
/// does not take; the log names it, except when its `tenant_id` names another tenant.
pub fn listed<T>(
    id: &str,
    blob: &[u8],
    tenant: Option<&str>,
    read: impl FnOnce(&serde_json::Value) -> Option<T>,
) -> Option<T> {
    let node = medulla_types::msgpack::decode_property_value(blob).ok();
    let row = node.as_ref().and_then(read);
    if row.is_none() {
        let stamp = node
            .as_ref()
            .and_then(|node| node.get("tenant_id")?.as_str());
        if tenant.is_none() || stamp.is_none() || stamp == tenant {
            tracing::warn!("the stored row {id:?} is left out of a list: it does not decode");
        }
    }
    row
}

/// Work without a scope may only read: its commit would not be refused, so the log says it.
fn record(id: &str, fault: RowFault, reason: &dyn std::fmt::Display) {
    if note_row(fault) {
        tracing::warn!("the stored row {id:?} can not be read: {reason}");
    } else {
        tracing::error!("the stored row {id:?} can not be read, outside a request: {reason}");
    }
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
    admit_rows()
}

#[cfg(test)]
mod tests {
    use super::*;
    use medulla_semantic_index::unreadable::{carry, refuse_if_read, Watched, ROW_DAMAGED};
    use std::future::Future;
    use std::task::{Context, Poll};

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
        let _ = refuse_if_read(|| {
            assert!(refuse_commit().is_ok());
            assert_eq!(decoded::<u8, _>("row", Ok::<_, String>(1)), Some(1));
            assert!(refuse_commit().is_ok());
            // Work on another thread tells the request that waits for it.
            let work = carry(|| assert_eq!(decoded::<u8, _>("row", Err("cut off")), None));
            std::thread::spawn(work).join().unwrap();
            assert_eq!(refuse_commit(), Err(ROW_DAMAGED.to_string()));
        });
        assert!(refuse_commit().is_ok(), "nothing is left on the thread");
        let _ = refuse_if_read(|| assert!(refuse_commit().is_ok()));
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn a_store_that_does_not_answer_is_busy_and_a_damaged_row_is_not() {
        let after = |reason: &str| {
            refuse_if_read(|| {
                unavailable("row", reason);
                refuse_commit()
            })
        };
        assert_eq!(after("writer gone"), Ok(Err(ROW_UNAVAILABLE.to_string())));
        assert_eq!(
            after("NODE_UNREADABLE: wrong key"),
            Ok(Err(ROW_DAMAGED.to_string()))
        );
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn the_damaged_row_of_another_tenant_stays_absent() {
        let row = |tenant: &str| {
            rmp_serde::to_vec_named(&serde_json::json!({"tenant_id": tenant})).unwrap()
        };
        let read = |blob: &[u8]| own_row("row", blob, ("tenant_id", "a"), |_| None::<u8>);
        let _ = refuse_if_read(|| {
            assert_eq!(read(&row("b")), None);
            assert!(refuse_commit().is_ok());
            assert_eq!(read(&row("a")), None);
            assert!(refuse_commit().is_err());
        });
        let _ = refuse_if_read(|| {
            assert_eq!(read(&[0xc1]), None);
            assert!(refuse_commit().is_err());
        });
    }

    // spec: MEDULLA-DURABLE-KERNEL-R086.13
    #[test]
    fn requests_that_take_turns_on_a_thread_keep_their_own_notes() {
        let mut context = Context::from_waker(std::task::Waker::noop());
        let mut met = Box::pin(Watched::new(async {
            note("row", "cut off");
            pause().await;
            refuse_commit()
        }));
        let mut other = Box::pin(Watched::new(async {
            pause().await;
            refuse_commit()
        }));
        assert!(met.as_mut().poll(&mut context).is_pending());
        assert!(other.as_mut().poll(&mut context).is_pending());
        assert_eq!(
            other.as_mut().poll(&mut context),
            Poll::Ready((Ok(()), false))
        );
        assert_eq!(
            met.as_mut().poll(&mut context),
            Poll::Ready((Err(ROW_DAMAGED.to_string()), false))
        );
    }
}
