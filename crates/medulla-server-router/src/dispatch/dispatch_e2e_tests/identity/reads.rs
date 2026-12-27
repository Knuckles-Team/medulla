//! Reads of the identity store: they need no write lock and copy nothing, and a right taken
//! away holds for the very next one (MEDULLA-IDENTITY-R781).

use super::revocation::{
    a_token, as_b, list_users, not_authorized, set_status, two_administrators,
};
use super::*;
use std::time::Duration;

const SOON: Duration = Duration::from_secs(20);

/// Ann's status in an answered list, `None` when the list does not hold her.
fn anns_status(response: Response) -> Option<UserStatus> {
    let users = match response.result {
        Some(ResultPayload::Json(value)) => {
            match serde_json::from_value::<IdentityReply>(value).expect("an identity reply") {
                IdentityReply::Users(users) => users,
                other => panic!("expected a list of users, got {other:?}"),
            }
        }
        other => panic!("expected an identity reply, got {other:?}"),
    };
    users
        .into_iter()
        .find(|user| user.principal_id == "usr:ann")
        .map(|user| user.status)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_read_waits_for_no_other_reader_and_copies_nothing() {
    let state = two_administrators().await;
    let held = state.read().await;
    let before = held.isolation.rbac().shared_identity_store();
    for op in [
        list_users(),
        IdentityOp::Access(AccessOp::ListRoles),
        IdentityOp::Config(ConfigOp::Get),
    ] {
        let name = op.name();
        let who = if name == "get_config" {
            broker()
        } else {
            a_token()
        };
        let answered = tokio::time::timeout(SOON, send(&state, who, op)).await;
        let response = answered.unwrap_or_else(|_| panic!("{name} waited for the write lock"));
        assert!(response.error.is_none(), "{name}: {:?}", response.error);
    }
    let after = held.isolation.rbac().shared_identity_store();
    assert!(Arc::ptr_eq(&before, &after));
}

/// Ann reads while the other administrator takes her right away and gives it back. Each
/// answer she gets shows her active, because authority and rows are one state; once the
/// withdrawal is answered, no read of hers is.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_right_taken_away_holds_for_the_next_read_beside_other_reads() {
    let state = two_administrators().await;
    let stop = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let readers: Vec<_> = (0..4)
        .map(|_| {
            let (state, stop) = (Arc::clone(&state), Arc::clone(&stop));
            tokio::spawn(async move {
                let mut answered = 0_u32;
                while !stop.load(std::sync::atomic::Ordering::Relaxed) {
                    let response = send(&state, a_token(), list_users()).await;
                    if not_authorized(&response) {
                        continue;
                    }
                    assert!(response.error.is_none(), "{:?}", response.error);
                    assert_eq!(anns_status(response), Some(UserStatus::Active));
                    answered += 1;
                }
                answered
            })
        })
        .collect();
    for _ in 0..50 {
        as_b(&state, set_status(UserStatus::Disabled)).await;
        let next = send(&state, a_token(), list_users()).await;
        assert!(not_authorized(&next), "{next:?}");
        as_b(&state, set_status(UserStatus::Active)).await;
        let next = send(&state, a_token(), list_users()).await;
        assert!(next.error.is_none(), "{:?}", next.error);
    }
    stop.store(true, std::sync::atomic::Ordering::Relaxed);
    for reader in readers {
        assert!(reader.await.expect("a reader") > 0, "a reader never read");
    }
}
