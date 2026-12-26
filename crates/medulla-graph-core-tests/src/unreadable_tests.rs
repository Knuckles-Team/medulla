//! White-box tests of `medulla_graph_row_rules::unreadable`.

use medulla_graph_row_rules::unreadable::*;
use medulla_semantic_index::unreadable::{ROW_FAULTED, ROW_UNAVAILABLE};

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
            medulla_kernel::test_rendezvous::join_bounded(
                std::thread::spawn(work),
                "work on another thread",
            );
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
        // A store that an I/O error closed does not answer later either.
        use medulla_method_contract::storage_faults::{
            closed_store_refusal, note_storage_fault, LATER_FAULT,
        };
        note_storage_fault(std::path::Path::new("/data/persist/closed.redb"));
        assert_eq!(after(LATER_FAULT), Ok(Err(ROW_FAULTED.to_string())));
        let closed = format!("graph 'g': {}", closed_store_refusal("closed.redb"));
        assert_eq!(after(&closed), Ok(Err(ROW_FAULTED.to_string())));
        let told = stored("row", LATER_FAULT).unwrap_err();
        assert!(told.starts_with("STORAGE_FAULT_LATCHED: "), "{told}");
        assert_eq!(after("writer gone"), Ok(Err(ROW_UNAVAILABLE.to_string())));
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
