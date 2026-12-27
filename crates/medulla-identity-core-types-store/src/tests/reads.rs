//! What has nothing to write is answered from the shared store, and answers as `apply` does.

use super::*;

const LATER: u64 = NOW + TOUCH_GRANULARITY_MS;

fn both(scopes: &[&str]) -> IdentityStamp {
    IdentityStamp::for_actor(actor("usr:bootstrap", scopes))
}

fn by_id(id: &str) -> ObjectRef {
    ObjectRef { id: id.to_string() }
}

fn page() -> ListQuery {
    ListQuery {
        after: None,
        limit: 50,
    }
}

fn link(subject: &str) -> LinkRequest {
    LinkRequest {
        idp_id: "corp".to_string(),
        subject: subject.to_string(),
        principal_id: String::new(),
    }
}

/// Every read an administrator, a reader or a broker asks of the store.
fn reads() -> Vec<IdentityOp> {
    vec![
        IdentityOp::Config(ConfigOp::Get),
        IdentityOp::Config(ConfigOp::Audit { request: page() }),
        IdentityOp::Config(ConfigOp::ExportSql),
        IdentityOp::User(UserOp::Get {
            request: by_id("usr:alice"),
        }),
        IdentityOp::User(UserOp::Get {
            request: by_id("usr:nobody"),
        }),
        IdentityOp::User(UserOp::List { request: page() }),
        IdentityOp::User(UserOp::Resolve {
            request: by_id("usr:alice"),
        }),
        IdentityOp::Session(SessionOp::List {
            request: by_id(BOOTSTRAP_PRINCIPAL),
        }),
        IdentityOp::Session(SessionOp::Liveness {
            session_ref: "unknown".to_string(),
            tenant: "t".to_string(),
        }),
        IdentityOp::Token(TokenOp::ListApiKeys {
            request: by_id("usr:alice"),
        }),
        IdentityOp::Token(TokenOp::ReadIssuerKeys),
        IdentityOp::Token(TokenOp::ListScimClients),
        IdentityOp::Token(TokenOp::GetScimClient {
            request: by_id("nobody"),
        }),
        IdentityOp::Access(AccessOp::ListRoles),
        IdentityOp::Access(AccessOp::ListGroups),
        IdentityOp::Idp(IdpOp::List),
        IdentityOp::Idp(IdpOp::ResolveLink {
            request: link("nobody"),
        }),
    ]
}

fn session_op(refresh: Option<bool>) -> IdentityOp {
    IdentityOp::Session(SessionOp::Resolve {
        request: SessionTouch {
            refresh,
            session_token: Secret::default(),
            code: Secret::default(),
        },
    })
}

fn session_stamp() -> IdentityStamp {
    let mut stamp = broker();
    stamp.token_hashes = vec![ADMIN_SESSION.to_string()];
    stamp
}

/// The answer of `op` without a write equals the one `apply` gives, for one who may and for one
/// who may not, and `apply` leaves the store as it was.
#[test]
fn a_read_is_answered_as_apply_answers_it() {
    let mut store = store_in(AuthMode::Local);
    with_admin_session(&mut store);
    create(&mut store, "alice", UserKind::Human).unwrap();
    let may = both(&[
        IDENTITY_ADMIN_SCOPE,
        IDENTITY_READ_SCOPE,
        IDENTITY_AUTHENTICATE_SCOPE,
    ]);
    let mut answered = 0;
    for op in reads() {
        assert!(!op.is_mutation(), "{} is a read", op.name());
        for stamp in [may.clone(), both(&["identity:self"])] {
            let read = store.read(&op, &stamp, &ctx_at(NOW));
            answered += usize::from(read.is_ok());
            let before = store.clone();
            let applied = store.apply(&op, &stamp, &ctx_at(NOW));
            assert_eq!(read, applied.map(Some), "{}", op.name());
            assert_eq!(store, before, "{} wrote", op.name());
        }
    }
    assert!(answered >= 12, "only {answered} reads were answered");
}

/// A session is resolved without a write until its last use is a minute old. Then the read
/// has no answer, and the write moves the stamp.
#[test]
fn a_session_is_a_read_until_its_touch_is_due() {
    let mut store = store_in(AuthMode::Local);
    with_admin_session(&mut store);
    let (op, stamp) = (session_op(None), session_stamp());
    let read = store.read(&op, &stamp, &ctx_at(LATER - 1)).unwrap();
    let before = store.clone();
    let applied = apply_kept(&mut store, &op, &stamp, LATER - 1).unwrap();
    assert_eq!((read, &store), (Some(applied), &before));

    assert_eq!(store.read(&op, &stamp, &ctx_at(LATER)), Ok(None));
    let asked = store.read(&session_op(Some(false)), &stamp, &ctx_at(LATER));
    assert!(matches!(asked, Ok(Some(IdentityReply::Resolution(_)))));
    apply_kept(&mut store, &op, &stamp, LATER).unwrap();
    assert_ne!(store, before, "the last use is kept");
    let after = store.read(&op, &stamp, &ctx_at(LATER)).unwrap();
    assert!(matches!(after, Some(IdentityReply::Resolution(_))));

    let revoke = IdentityOp::Session(SessionOp::Revoke {
        request: SessionTouch {
            refresh: None,
            session_token: Secret::default(),
            code: Secret::default(),
        },
    });
    apply_kept(&mut store, &revoke, &stamp, LATER).unwrap();
    assert_eq!(
        store.read(&op, &stamp, &ctx_at(LATER)),
        Err(IdentityRefusal::NotFound)
    );
}

/// An operation that writes is never answered as a read, also not one that is refused.
#[test]
fn a_write_is_never_answered_as_a_read() {
    let store = store_in(AuthMode::Local);
    for op in [
        IdentityOp::Access(AccessOp::RemoveRole {
            request: by_id("nobody"),
        }),
        IdentityOp::Token(TokenOp::RevokeApiKey {
            request: by_id("nobody"),
        }),
        IdentityOp::Session(SessionOp::RevokeAll {
            request: by_id(BOOTSTRAP_PRINCIPAL),
        }),
        IdentityOp::Idp(IdpOp::Unlink {
            request: link("nobody"),
        }),
    ] {
        assert_eq!(store.read(&op, &admin(), &ctx_at(NOW)), Ok(None));
    }
}

/// What `get_user` says of `principal`, and what a session of it resolves to now.
fn standing_and_session(
    store: &IdentityStore,
    principal: &str,
    session: &str,
) -> (UserView, Result<Option<IdentityReply>, IdentityRefusal>) {
    let get = IdentityOp::User(UserOp::Get {
        request: by_id(principal),
    });
    let reader = both(&[IDENTITY_ADMIN_SCOPE, IDENTITY_READ_SCOPE]);
    let Ok(Some(IdentityReply::User(user))) = store.read(&get, &reader, &ctx_at(NOW)) else {
        panic!("the reader reads {principal}");
    };
    let mut stamp = broker();
    stamp.token_hashes = vec![session.to_string()];
    let resolved = store.read(&session_op(Some(false)), &stamp, &ctx_at(NOW));
    (user, resolved)
}

/// `get_user` answers the rights a session of the same principal is given: with a role of its
/// own, one through a group, after the group ended, and for the bootstrap. A principal that
/// may not sign in has a status and no rights.
#[test]
fn a_read_person_has_the_rights_its_session_is_given() {
    use super::access::{bind, join, role};
    let mut store = store_in(AuthMode::Local);
    with_admin_session(&mut store);
    let alice = super::auth::with_password(&mut store, "alice");
    open_session(&mut store, "alice", &alice, "alice-session");
    let group = |roles: &[&str]| {
        IdentityOp::Access(AccessOp::UpsertGroup {
            request: GroupUpsert {
                group_id: "crew".to_string(),
                name: "crew".to_string(),
                roles: roles.iter().map(|role| role.to_string()).collect(),
                mfa_required: false,
            },
        })
    };
    let agree = |store: &IdentityStore, principal: &str, session: &str| {
        let (user, resolved) = standing_and_session(store, principal, session);
        let Ok(Some(IdentityReply::Resolution(resolved))) = resolved else {
            panic!("the session of {principal} is resolved: {resolved:?}");
        };
        let standing = user.standing.expect("a principal that may sign in");
        assert_eq!(
            (&standing.roles, &standing.groups, &standing.scopes),
            (&resolved.roles, &resolved.groups, &resolved.scopes)
        );
        assert_eq!(
            (standing.mfa_required, standing.mfa_enrolled),
            (resolved.mfa_required, resolved.mfa_enrolled)
        );
        (standing.roles.len(), standing.scopes.len())
    };
    let none = agree(&store, &alice, "alice-session");
    let step = |store: &mut IdentityStore, op: IdentityOp| {
        apply_kept(store, &op, &admin(), NOW).unwrap();
        agree(store, &alice, "alice-session")
    };
    step(&mut store, role("reader", &["workflow:registry"]));
    let own = step(&mut store, bind(&alice, "reader", BindingChange::Add));
    assert_eq!(own, (none.0 + 1, none.1 + 1));
    let gone = step(&mut store, bind(&alice, "reader", BindingChange::Remove));
    assert_eq!(gone, none);
    step(&mut store, group(&["reader"]));
    assert_eq!(step(&mut store, join(&alice, "crew")), own);
    assert_eq!(
        step(&mut store, group(&[])),
        none,
        "the group ended its role"
    );
    assert!(agree(&store, BOOTSTRAP_PRINCIPAL, ADMIN_SESSION).1 > 0);

    let disable = IdentityOp::User(UserOp::SetStatus {
        request: UserStatusChange {
            principal_id: alice.clone(),
            status: UserStatus::Disabled,
        },
    });
    apply_kept(&mut store, &disable, &admin(), NOW).unwrap();
    let (user, resolved) = standing_and_session(&store, &alice, "alice-session");
    assert_eq!((user.status, user.standing), (UserStatus::Disabled, None));
    assert_eq!(resolved, Err(IdentityRefusal::NotFound));
}

/// The holders of a right are the principals whose session carries it, each with its ways.
// spec: MEDULLA-IDENTITY-R782
#[test]
fn the_holders_of_a_right_are_those_whose_session_has_it() {
    use super::access::{bind, join, role};
    let mut store = store_in(AuthMode::Local);
    let names = ["ann", "ben", "cem", "dan", "eve"];
    let ids: Vec<String> = names
        .iter()
        .map(|name| create(&mut store, name, UserKind::Human).unwrap())
        .collect();
    let step = |store: &mut IdentityStore, op: IdentityOp| {
        apply_kept(store, &op, &admin(), NOW).unwrap();
    };
    let group = |roles: &[&str]| {
        IdentityOp::Access(AccessOp::UpsertGroup {
            request: GroupUpsert {
                group_id: "crew".to_string(),
                name: "crew".to_string(),
                roles: roles.iter().map(|role| role.to_string()).collect(),
                mfa_required: false,
            },
        })
    };
    let ask = |store: &IdentityStore, of: HeldThing, after: Option<String>, limit: u32| {
        let op = IdentityOp::User(UserOp::ListHolders {
            request: HolderQuery {
                of,
                page: ListQuery { after, limit },
            },
        });
        let refused = store.read(&op, &both(&["identity:self"]), &ctx_at(NOW));
        assert_eq!(refused, Err(IdentityRefusal::NotAuthorized));
        match store.read(&op, &both(&[IDENTITY_READ_SCOPE]), &ctx_at(NOW)) {
            Ok(Some(IdentityReply::Holders(page))) => page,
            other => panic!("a page of holders, not {other:?}"),
        }
    };
    let read = || HeldThing::Scope("workflow:registry".to_string());
    // The ids of the holders, and the same from the standing of every principal.
    let holders = |store: &IdentityStore| {
        let page = ask(store, read(), None, 100);
        assert_eq!(page.next, None);
        let page: Vec<_> = page.holders.into_iter().map(|h| h.principal_id).collect();
        let resolver = ctx_at(NOW).classifier;
        let everybody = IdentityOp::User(UserOp::List {
            request: ListQuery {
                after: None,
                limit: 500,
            },
        });
        let everybody = store.read(&everybody, &both(&[IDENTITY_READ_SCOPE]), &ctx_at(NOW));
        let Ok(Some(IdentityReply::Users(everybody))) = everybody else {
            panic!("a list of users");
        };
        let mut by_session: Vec<String> = everybody
            .into_iter()
            .filter(|user| user.status.is_active())
            .map(|user| user.principal_id)
            .filter(|id| {
                let scopes = store.resolve(id, resolver).unwrap().scopes;
                scopes.contains("workflow:registry") || scopes.contains("kg:admin")
            })
            .collect();
        by_session.sort();
        assert_eq!(page, by_session);
        page
    };

    let before = holders(&store).len();
    step(&mut store, role("reader", &["workflow:registry"]));
    step(&mut store, bind(&ids[0], "reader", BindingChange::Add));
    step(&mut store, bind(&ids[1], "reader", BindingChange::Add));
    step(&mut store, group(&["reader"]));
    step(&mut store, join(&ids[1], "crew"));
    step(&mut store, join(&ids[2], "crew"));
    assert_eq!(holders(&store).len(), before + 3);

    let of_role = ask(&store, HeldThing::Role("reader".to_string()), None, 100);
    let ways: Vec<Vec<HolderSource>> = of_role
        .holders
        .iter()
        .map(|holder| holder.ways.iter().map(|way| way.from.clone()).collect())
        .collect();
    let crew = || HolderSource::Group("crew".to_string());
    let mut expected = vec![
        (ids[0].clone(), vec![HolderSource::Own]),
        (ids[1].clone(), vec![HolderSource::Own, crew()]),
        (ids[2].clone(), vec![crew()]),
    ];
    expected.sort_by(|a, b| a.0.cmp(&b.0));
    let expected: Vec<_> = expected.into_iter().map(|(_, ways)| ways).collect();
    assert_eq!(ways, expected);

    // One at a time gives the same holders once each, also when one leaves between two pages.
    let mut paged = Vec::new();
    let mut after = None;
    loop {
        let page = ask(&store, read(), after, 1);
        paged.extend(page.holders.into_iter().map(|holder| holder.principal_id));
        match page.next {
            Some(next) => after = Some(next),
            None => break,
        }
    }
    assert_eq!(paged, holders(&store));

    let disable = IdentityOp::User(UserOp::SetStatus {
        request: UserStatusChange {
            principal_id: ids[0].clone(),
            status: UserStatus::Disabled,
        },
    });
    step(&mut store, disable);
    assert_eq!(holders(&store).len(), before + 2, "a disabled account left");
    step(&mut store, group(&[]));
    assert_eq!(
        holders(&store).len(),
        before + 1,
        "the group ended its role"
    );
    let unknown = ask(&store, HeldThing::Role("nobody".to_string()), None, 100);
    assert_eq!((unknown.holders.len(), unknown.next), (0, None));
}
