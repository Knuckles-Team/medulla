//! A pack is checked against itself before its tenant is locked, and everything that reads stored
//! state is decided under the lock (MEDULLA-TYPED-PACKS-R041.5).

use std::future::Future;
use std::time::Duration;

use medulla_catalog_types::connector_pack::{
    ConnectorPackBindRequest, ConnectorPackOp, ConnectorPackRetireRequest,
    ConnectorPackUnbindRequest, PackImportResult,
};
use medulla_handler_admin::admin::connector_pack::test_access::{
    checked_before_lock, connector_is_locked, free_places, import_lock, import_place,
    tenant_pack_lock,
};
use medulla_method_contract::contract::ResourceId;
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_server_api::request_scope::{scope, RequestCancel};

use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, context, head_of, import, imported, ok, refused, tool, Served, ADMIN,
    OTHER_PRINCIPAL, TENANT,
};
use medulla_protocol_contracts::support_04::Response;
use medulla_server_api::state::ServerState;

const CONNECTOR: &str = "pack-check-first";

/// The answer of `work`, which runs while the tenant is locked until `checks` more packs were
/// checked; `then` runs before the lock is given back.
async fn behind_the_lock<T>(
    checks: u64,
    work: impl Future<Output = T>,
    then: impl Future<Output = ()>,
) -> T {
    let held = tenant_pack_lock(TENANT).await.expect("the free lock");
    let before = checked_before_lock();
    let release = async move {
        while checked_before_lock() < before + checks {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        then.await;
        drop(held);
    };
    let both = async { tokio::join!(work, release) };
    tokio::time::timeout(Duration::from_secs(60), both)
        .await
        .unwrap_or_else(|_| {
            panic!(
                "no pack was checked while its tenant was locked: {} places free, connector locked: {}, {} of {checks} checked",
                free_places(TENANT),
                connector_is_locked(TENANT, CONNECTOR),
                checked_before_lock() - before,
            )
        })
        .0
}

async fn stored(served: &Served) -> serde_json::Value {
    served
        .state
        .write()
        .await
        .ensure_agent_library()
        .unwrap()
        .connector_pack_refusal_snapshot(TENANT)
}

fn landed(
    label: &str,
    response: Response,
) -> medulla_catalog_types::connector_pack::PackImportReceipt {
    match ok(label, response) {
        PackImportResult::Imported { receipt } => *receipt,
        other => panic!("{label} did not land: {other:?}"),
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[tokio::test]
async fn a_pack_is_checked_while_its_tenant_is_locked() {
    let served = Served::new();
    let other = "pack-check-first-other";
    bind(&served, CONNECTOR, ADMIN).await;
    bind(&served, other, ADMIN).await;
    let left = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]);
    let right = build_pack(other, &[tool(other, "a", "Tool a.")]);
    let (left, right) = behind_the_lock(
        2,
        async { tokio::join!(import(&served, &left, None), import(&served, &right, None)) },
        async {},
    )
    .await;
    assert_eq!(landed("the first pack", left).binding_revision, 1);
    assert_eq!(landed("the second pack", right).binding_revision, 1);
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[tokio::test]
async fn the_same_pack_twice_at_once_commits_once() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let first = imported(
        &served,
        &build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]),
        None,
    )
    .await;
    let pack = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a, changed.")]);
    let head = Some(head_of(&first));
    let (left, right) = behind_the_lock(
        2,
        async {
            tokio::join!(
                import(&served, &pack, head.clone()),
                import(&served, &pack, head.clone())
            )
        },
        async {},
    )
    .await;
    let (left, right) = (landed("one import", left), landed("its repeat", right));
    assert_eq!(left.record_id, right.record_id);
    assert_eq!(left.binding_revision, first.binding_revision + 1);
    let imports = &stored(&served).await["CONNECTOR_PACK_IMPORTS"];
    assert_eq!(imports.as_array().unwrap().len(), 2);
}

// spec: MEDULLA-TYPED-PACKS-R041
#[tokio::test]
async fn a_first_import_sent_again_gives_its_receipt() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let pack = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]);
    let first = imported(&served, &pack, None).await;
    let before = stored(&served).await;
    let again = landed("the repeat", import(&served, &pack, None).await);
    assert_eq!(again.record_id, first.record_id);
    assert_eq!(again.binding_revision, 1);
    assert_eq!(stored(&served).await, before);

    // Another pack that expects no head, and the first one after a newer version, are refused.
    let newer = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Newer.")]);
    let other = import(&served, &newer, None).await;
    assert!(refused("another first import", other).contains("PACK_HEAD_CONFLICT"));
    imported(&served, &newer, Some(head_of(&first))).await;
    let late = import(&served, &pack, None).await;
    assert!(refused("a late repeat", late).contains("PACK_HEAD_CONFLICT"));
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[tokio::test]
async fn two_versions_at_once_have_one_winner() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let first = imported(
        &served,
        &build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]),
        None,
    )
    .await;
    let head = Some(head_of(&first));
    let newer = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Newer.")]);
    let newest = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Newest.")]);
    let (left, right) = behind_the_lock(
        2,
        async {
            tokio::join!(
                import(&served, &newer, head.clone()),
                import(&served, &newest, head.clone())
            )
        },
        async {},
    )
    .await;
    let (won, lost, pack) = if left.error.is_none() {
        (left, right, &newer)
    } else {
        (right, left, &newest)
    };
    assert!(refused("the version that came second", lost).contains("PACK_HEAD_CONFLICT"));
    assert_eq!(landed("the winner", won).pack_digest, pack.0.pack_digest);
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let status = store
        .connector_pack_status(TENANT, &ResourceId::new(CONNECTOR).unwrap())
        .unwrap();
    assert_eq!(status.head.unwrap().pack_digest, pack.0.pack_digest);
    let imports = &stored(&served).await["CONNECTOR_PACK_IMPORTS"];
    assert_eq!(imports.as_array().unwrap().len(), 2);
}

/// What one import answered: its refusal, or the kind of its result.
#[cfg(all(feature = "owl", feature = "shacl"))]
fn answer(response: Response) -> String {
    if let Some(error) = response.error {
        return error;
    }
    match ok("Import", response) {
        PackImportResult::Imported { receipt } => format!("imported {:?}", receipt.warnings),
        PackImportResult::Unchanged { .. } => "unchanged".to_string(),
        PackImportResult::Rejected { violations, .. } => format!("rejected {violations:?}"),
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[cfg(all(feature = "owl", feature = "shacl"))]
#[tokio::test]
async fn two_packs_that_define_one_term_answer_as_one_after_the_other() {
    use super::contract::ontology;

    let names = ["pack-term-left", "pack-term-right"];
    let packs = [("Contract", "Agreement"), ("Contract", "Document")].map(|(class, parent)| {
        format!(
            "<https://example.org/term#{class}> a owl:Class ;\n\
             rdfs:subClassOf <https://knuckles-team.github.io/ontology/core#{parent}> .\n"
        )
    });
    let packs = [0, 1].map(|n| {
        build_pack(
            names[n],
            &[
                tool(names[n], "a", "Tool a."),
                ontology(names[n], &packs[n]),
            ],
        )
    });
    let mut in_turn = Vec::new();
    for [first, second] in [[0, 1], [1, 0]] {
        let served = Served::new();
        for name in names {
            bind(&served, name, ADMIN).await;
        }
        let mut answers = [String::new(), String::new()];
        answers[first] = answer(import(&served, &packs[first], None).await);
        answers[second] = answer(import(&served, &packs[second], None).await);
        in_turn.push(answers);
    }
    let served = Served::new();
    for name in names {
        bind(&served, name, ADMIN).await;
    }
    let (left, right) = behind_the_lock(
        2,
        async {
            tokio::join!(
                import(&served, &packs[0], None),
                import(&served, &packs[1], None)
            )
        },
        async {},
    )
    .await;
    let at_once = [answer(left), answer(right)];
    assert!(
        in_turn.contains(&at_once),
        "{at_once:?} against {in_turn:?}"
    );
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[tokio::test]
async fn an_import_cancelled_after_its_check_leaves_nothing() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let pack = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]);
    let before = stored(&served).await;
    let cancel = RequestCancel::new();
    let abandoned = behind_the_lock(
        1,
        scope(cancel.clone(), import(&served, &pack, None)),
        async {
            cancel.cancel();
        },
    )
    .await;
    assert_eq!(refused("the abandoned import", abandoned), "CANCELLED");
    assert_eq!(stored(&served).await, before);
    assert_eq!(imported(&served, &pack, None).await.binding_revision, 1);
}

// spec: MEDULLA-TYPED-PACKS-R041.5
#[tokio::test]
async fn a_right_taken_after_the_check_refuses_the_import() {
    let served = Served::new();
    bind(&served, CONNECTOR, ADMIN).await;
    let pack = build_pack(CONNECTOR, &[tool(CONNECTOR, "a", "Tool a.")]);
    let before = stored(&served).await;
    let answer = behind_the_lock(1, import(&served, &pack, None), async {
        // The administrator is no registered identity any more.
        served.state.write().await.isolation =
            ServerState::test_isolation_for([OTHER_PRINCIPAL.to_string()]);
    })
    .await;
    assert_eq!(
        refused("the import without its right", answer),
        "ACCESS_DENIED"
    );
    assert_eq!(stored(&served).await, before);
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn imports_that_meet_share_a_commit_and_answer_as_one_after_the_other() {
    let served = Served::new();
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let mut pair = 0;
    let (names, packs, left, right) = loop {
        pair += 1;
        assert!(pair <= 20, "no two imports reach their commit side by side");
        let names = ["a", "b"].map(|side| format!("pack-meet-{side}{pair}"));
        for name in &names {
            bind(&served, name, ADMIN).await;
        }
        let packs = names
            .each_ref()
            .map(|name| build_pack(name, &[tool(name, "a", "Tool a.")]));
        // Every test of this process shares the lock of the tenant. A write of another one that
        // waits for it alone goes before the second import, so the first is not held for good:
        // the two then commit one after the other, and the next pair meets.
        let release = async {
            let held = store.hold_joined_imports();
            let meet = async {
                while held.waiting() < packs.len() {
                    tokio::time::sleep(Duration::from_millis(5)).await;
                }
            };
            let met = tokio::time::timeout(Duration::from_secs(10), meet).await;
            drop(held);
            met.is_ok()
        };
        let (met, left, right) = tokio::join!(
            release,
            import(&served, &packs[0], None),
            import(&served, &packs[1], None)
        );
        if met {
            break (names, packs, left, right);
        }
        landed("one import", left);
        landed("the other", right);
    };
    assert_eq!(store.last_joined_commit(), 2);
    let receipts = [landed("one import", left), landed("the other", right)];
    // Each pack has an import record and an outbox event of its own, as after a commit alone.
    let after = stored(&served).await;
    for table in ["CONNECTOR_PACK_IMPORTS", "outbox"] {
        let rows = after[table].as_array().unwrap();
        for name in &names {
            // A row holds the name as text or as the bytes of its encoded value.
            let bytes = serde_json::to_string(name.as_bytes()).unwrap();
            let bytes = bytes.trim_matches(['[', ']']);
            let named = |row: &&serde_json::Value| {
                let row = row.to_string();
                row.contains(name.as_str()) || row.contains(bytes)
            };
            assert!(rows.iter().any(|row| named(&row)), "{table}: {name}");
        }
    }
    let imports = after["CONNECTOR_PACK_IMPORTS"].as_array().unwrap();
    assert_eq!(imports.len(), packs.len() * pair);
    assert_ne!(receipts[0].committed_version, receipts[1].committed_version);
    for (receipt, (index, _)) in receipts.iter().zip(&packs) {
        assert_eq!(receipt.binding_revision, 1);
        let status = store
            .connector_pack_status(TENANT, &index.connector)
            .unwrap();
        assert_eq!(status.head.unwrap().pack_digest, index.pack_digest);
        // Each repeat finds its own import.
        let pack = packs
            .iter()
            .find(|(other, _)| other.connector == index.connector)
            .unwrap();
        let again = landed("a repeat", import(&served, pack, None).await);
        assert_eq!(again.record_id, receipt.record_id);
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[tokio::test]
async fn an_import_holds_its_connector_before_it_waits_for_the_tenant() {
    let served = Served::new();
    // The first import of a process sweeps the pack bodies before it takes its connector, and the
    // sweep needs the tenant alone. This one does it, so the import below only takes its locks.
    let sweeps = "pack-lock-order-first";
    bind(&served, sweeps, ADMIN).await;
    imported(
        &served,
        &build_pack(sweeps, &[tool(sweeps, "a", "Tool a.")]),
        None,
    )
    .await;
    let name = "pack-lock-order";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(name, &[tool(name, "a", "Tool a.")]);
    let answer = behind_the_lock(1, import(&served, &pack, None), async {
        // In the other order the import waits here without its connector, and this never ends.
        while !connector_is_locked(TENANT, name) {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await;
    landed("the import", answer);
    assert!(!connector_is_locked(TENANT, name));
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_stream_of_imports_does_not_hold_up_a_write_that_needs_the_tenant_alone() {
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
    use std::sync::Arc;

    const STREAMS: usize = 6;
    let tenant = "tenant-pack-stream";
    let (taken, ends) = (
        Arc::new(AtomicUsize::new(0)),
        Arc::new(AtomicBool::new(false)),
    );
    let streams: Vec<_> = (0..STREAMS)
        .map(|n| {
            let (taken, ends) = (Arc::clone(&taken), Arc::clone(&ends));
            let name = format!("pack-{n}");
            tokio::spawn(async move {
                while !ends.load(Ordering::SeqCst) {
                    let held = import_lock(tenant, [&name, &name]).await.unwrap();
                    taken.fetch_add(1, Ordering::SeqCst);
                    // The streams overlap, so at every moment some import holds the tenant.
                    tokio::time::sleep(Duration::from_millis(3 + n as u64)).await;
                    drop(held);
                }
            })
        })
        .collect();
    let all = async {
        for _ in 0..20 {
            tokio::time::sleep(Duration::from_millis(10)).await;
            let before = taken.load(Ordering::SeqCst);
            let alone = tenant_pack_lock(tenant).await.unwrap();
            let passed = taken.load(Ordering::SeqCst) - before;
            assert!(passed <= STREAMS, "{passed} imports went before the write");
            drop(alone);
        }
    };
    tokio::time::timeout(Duration::from_secs(30), all)
        .await
        .expect("the write gets the tenant while imports keep coming");
    ends.store(true, Ordering::SeqCst);
    for stream in streams {
        stream.await.unwrap();
    }
}

// spec: MEDULLA-TYPED-PACKS-R041.6
#[tokio::test]
async fn a_waiting_large_import_leaves_room_for_other_tenants() {
    let import = |tenant: &'static str| {
        let place = import_place(tenant, 64 << 20);
        tokio::time::timeout(Duration::from_millis(200), place)
    };
    let waiting = import("tenant-large").await.expect("the first has a place");
    // The same tenant waits for its own; another one, as large, does not.
    assert!(import("tenant-large").await.is_err());
    let other = import("tenant-other").await;
    assert!(other.expect("another tenant has its place").is_ok());
    drop(waiting);
    assert!(import("tenant-large").await.is_ok());
}

/// Two packs that name each other's connector as their server, two that share one name, and a
/// write that needs the tenant alone: whatever order they ask in, each gets its locks.
// spec: MEDULLA-TYPED-PACKS-R041.8
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn locks_asked_for_in_any_order_never_wait_for_each_other() {
    let tenant = "tenant-pack-order";
    let mut writes = tokio::task::JoinSet::new();
    for names in [["left", "right"], ["right", "left"], ["left", "left"]] {
        for _ in 0..4 {
            writes.spawn(async move {
                for _ in 0..200 {
                    let held = import_lock(tenant, names).await.unwrap();
                    tokio::task::yield_now().await;
                    drop(held);
                }
            });
        }
    }
    writes.spawn(async move {
        for _ in 0..200 {
            drop(tenant_pack_lock(tenant).await.unwrap());
            tokio::task::yield_now().await;
        }
    });
    let all = async {
        while let Some(ended) = writes.join_next().await {
            ended.unwrap();
        }
    };
    tokio::time::timeout(Duration::from_secs(60), all)
        .await
        .expect("no write waits for ever");
}

/// A deployment binds each connector right before it loads it. A binding waits for the imports of
/// its own connector and for no other one, so a long import does not stop the connectors behind it.
// spec: MEDULLA-TYPED-PACKS-R106.25
#[tokio::test]
async fn a_binding_waits_for_the_imports_of_its_own_connector_only() {
    let served = Served::new();
    let other = import_lock(TENANT, ["pack-long-import", "pack-long-import"])
        .await
        .unwrap();
    let limit = Duration::from_secs(30);
    tokio::time::timeout(limit, bind(&served, CONNECTOR, ADMIN))
        .await
        .expect("another connector holds no binding up");
    drop(other);

    let own = import_lock(TENANT, [CONNECTOR, CONNECTOR]).await.unwrap();
    let mut waits = std::pin::pin!(bind(&served, CONNECTOR, OTHER_PRINCIPAL));
    let early = tokio::time::timeout(Duration::from_millis(300), &mut waits).await;
    assert!(early.is_err(), "the import of this connector goes first");
    drop(own);
    tokio::time::timeout(limit, waits)
        .await
        .expect("the binding gets its turn");
}

fn bind_op(key: &str, connector: &str) -> ConnectorPackOp {
    ConnectorPackOp::Bind {
        request: ConnectorPackBindRequest {
            context: context(key),
            connector: ResourceId::new(connector).unwrap(),
            importer: ADMIN.to_string(),
        },
    }
}

/// A right that is taken while the binding waits for its lock counts.
// spec: MEDULLA-TYPED-PACKS-R106.25
#[tokio::test]
async fn a_right_taken_while_a_binding_waits_refuses_it() {
    let served = Served::new();
    let own = import_lock(TENANT, [CONNECTOR, CONNECTOR]).await.unwrap();
    let key = "bind:right-taken";
    let op = bind_op(key, CONNECTOR);
    let mut waits = std::pin::pin!(served.pack_as(OTHER_PRINCIPAL, key, op));
    let early = tokio::time::timeout(Duration::from_millis(300), &mut waits).await;
    assert!(early.is_err(), "the binding waits for its connector");
    let mut state = served.state.write().await;
    assert!(state
        .isolation
        .try_unregister_agent(OTHER_PRINCIPAL)
        .unwrap());
    drop(state);
    drop(own);
    let answer = tokio::time::timeout(Duration::from_secs(30), waits).await;
    let error = refused("the binding", answer.expect("the binding gets its turn"));
    assert!(error.contains("ACCESS_DENIED"), "{error}");
    assert!(stored(&served).await["CONNECTOR_PACK_BINDINGS"]
        .as_array()
        .is_none_or(|rows| rows.is_empty()));
}

/// Every kind of pack write at once, on connectors that also change places: none waits for ever.
// spec: MEDULLA-TYPED-PACKS-R106.25
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn imports_bindings_and_retirements_at_once_all_end() {
    const CONNECTORS: usize = 6;
    let served = Served::new();
    let name = |at: usize| format!("pack-at-once-{}", at % CONNECTORS);
    let mut heads = Vec::new();
    for at in 0..CONNECTORS {
        let name = name(at);
        bind(&served, &name, ADMIN).await;
        let pack = build_pack(
            &name,
            &[tool(&name, "a", "Tool a."), tool(&name, "b", "Tool b.")],
        );
        heads.push(head_of(&imported(&served, &pack, None).await));
    }
    let (served, heads) = (&served, &heads);
    // Boxed, since the thread of a test has a smaller stack than a worker of the engine.
    let one = |at: usize| async move {
        let name = name(at);
        let newer = [tool(&name, "a", "Newer."), tool(&name, "b", "Tool b.")];
        let pack = build_pack(&name, &newer);
        let (bound, unbound) = (format!("again:{at}"), format!("away:{at}"));
        let retired = format!("retire:{at}");
        let connector = ResourceId::new(name.as_str()).unwrap();
        let away = ConnectorPackOp::Unbind {
            request: ConnectorPackUnbindRequest {
                context: context(&unbound),
                connector: ResourceId::new(format!("{name}-other")).unwrap(),
            },
        };
        let uris = vec![format!("tool://{name}/b")];
        let retire = ConnectorPackOp::Retire {
            request: ConnectorPackRetireRequest {
                context: context(&retired),
                connector,
                uri_pages: medulla_catalog_types::connector_pack::paginate(uris).unwrap(),
            },
        };
        let (landed, bound, _, _) = tokio::join!(
            Box::pin(import(served, &pack, Some(heads[at].clone()))),
            Box::pin(served.pack(&bound, bind_op(&bound, &name))),
            Box::pin(served.pack(&unbound, away)),
            Box::pin(served.pack(&retired, retire)),
        );
        assert!(bound.error.is_none(), "{:?}", bound.error);
        // The retirement may come first; the import then names an entry that is gone for good.
        if let Some(error) = landed.error {
            assert!(error.contains("PACK_HEAD_CONFLICT"), "{error}");
        }
    };
    let all = async { tokio::join!(one(0), one(1), one(2), one(3), one(4), one(5)) };
    tokio::time::timeout(Duration::from_secs(120), all)
        .await
        .expect("no write waits for ever");
    let free = Duration::from_secs(5);
    let alone = tokio::time::timeout(free, tenant_pack_lock(TENANT)).await;
    assert!(alone.is_ok(), "every lock was given back");
}
