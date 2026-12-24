//! A pack is checked against itself before its tenant is locked, and everything that reads stored
//! state is decided under the lock (MEDULLA-TYPED-PACKS-R041.5).

use std::future::Future;
use std::time::Duration;

use medulla_catalog_types::connector_pack::PackImportResult;
use medulla_h_admin::admin::connector_pack::test_access::{checked_before_lock, tenant_pack_lock};
use medulla_persistence_catalog_ledgers::connector_pack::ConnectorPackCatalogExt;
use medulla_persistence_records::agent_library::AgentLibraryStateExt;
use medulla_server_api::request_scope::{scope, RequestCancel};
use medulla_types_contract::contract::ResourceId;

use super::{
    bind, build_pack, head_of, import, imported, ok, refused, tool, Response, Served, ServerState,
    ADMIN, OTHER_PRINCIPAL, TENANT,
};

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
        .expect("a pack is checked while its tenant is locked")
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
    let names = ["pack-meet-a", "pack-meet-b"];
    let served = Served::new();
    for name in names {
        bind(&served, name, ADMIN).await;
    }
    let packs = names.map(|name| build_pack(name, &[tool(name, "a", "Tool a.")]));
    let store = served.state.write().await.ensure_agent_library().unwrap();
    let release = async {
        let held = store.hold_joined_imports();
        while held.waiting() < packs.len() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        drop(held);
    };
    let imports = async {
        tokio::join!(
            import(&served, &packs[0], None),
            import(&served, &packs[1], None)
        )
    };
    let both = async { tokio::join!(release, imports) };
    let (_, (left, right)) = tokio::time::timeout(Duration::from_secs(60), both)
        .await
        .expect("both imports reach their commit side by side");
    assert_eq!(store.last_joined_commit(), 2);
    let receipts = [landed("one import", left), landed("the other", right)];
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
