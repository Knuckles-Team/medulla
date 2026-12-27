//! MEDULLA-UNIFIED-DATA-PLANE-R769: the removal of a shared source ends its shares, also when the
//! server stops between the two steps.

use super::super::super::test_support::{new_state_for_test, provisioned_layer};
use super::*;
use medulla_isolation::isolation::IsolationLayer;
use medulla_isolation::test_scope_grant::open_rbac_store;
use medulla_server_ops::api::query_txn::foreign_share::{end_shares, ShareActor};

const OWNER: &str = "svc:owner";
const READER: &str = "svc:reader";
const SOURCE: &str = "docs";

type State = Arc<RwLock<ServerState>>;

/// A server that starts on the policy in `dir`. Its catalog of sources is empty.
fn started(dir: &std::path::Path) -> State {
    let store = open_rbac_store(dir).expect("open the policy");
    let layer = IsolationLayer::with_policy_store(Arc::new(store)).expect("load the policy");
    let mut state = new_state_for_test("dispatch-test-secret", layer);
    let graphs = dir.join("graphs").to_string_lossy().into_owned();
    let backend = medulla_persistence::redb_backend::RedbBackend::open_with_shards_and_crypto(
        graphs,
        256,
        1,
        &medulla_kernel::crypto::AtRestConfig::unencrypted()
            .with_txn_recovery_key(b"source-shares-test-key"),
    );
    state.persistence = Some(Arc::new(backend.expect("open the test backend")));
    Arc::new(RwLock::new(state))
}

async fn ok(state: &State, agent: &str, method: Method) -> Response {
    let response = send_method(
        state,
        context(
            agent,
            medulla_server_api_knob_config::authority_context::TEST_MEMBER_SCOPES,
        ),
        method,
    )
    .await;
    assert!(response.error.is_none(), "{response:?}");
    response
}

async fn register(state: &State) {
    let source = medulla_query_types::wire::ForeignSourceSpec::HttpJson {
        url: "http://source.invalid/".into(),
        json_path: "data".into(),
        field_map: medulla_query_types::wire::HttpFieldMap {
            id: "id".into(),
            score: None,
            columns: Default::default(),
        },
    };
    let method = Method::RegisterForeignSource {
        name: SOURCE.into(),
        source,
        quota: None,
        acceleration: None,
    };
    ok(state, OWNER, method).await;
}

async fn detach(state: &State) {
    let method = Method::ForeignSourceDetach {
        name: SOURCE.into(),
    };
    ok(state, OWNER, method).await;
}

/// Whether `agent` sees the source in its list.
async fn sees(state: &State, agent: &str) -> bool {
    let listed = ok(state, agent, Method::ListForeignSources {}).await;
    format!("{:?}", listed.result).contains(SOURCE)
}

// spec: MEDULLA-UNIFIED-DATA-PLANE-R769
#[tokio::test]
async fn a_removal_that_stopped_after_the_shares_can_be_repeated_and_leaves_neither() {
    let dir = medulla_server_api::api::dispatch_support::unique_temp_dir("medulla-source-shares");
    {
        let seeded = provisioned_layer(
            IsolationLayer::with_policy_store(Arc::new(open_rbac_store(&dir).unwrap())).unwrap(),
            &[OWNER, READER],
        );
        drop(seeded);
    }
    let state = started(&dir);
    register(&state).await;
    let share = Method::ShareForeignSource {
        name: SOURCE.into(),
        grantees: vec![READER.into()],
    };
    ok(&state, OWNER, share).await;
    assert!(sees(&state, READER).await);

    // The first step of the removal is stored, and the server stops before the second.
    {
        let mut state = state.write().await;
        let actor = ShareActor {
            principal: OWNER,
            now_ms: 1,
            tenant: None,
        };
        end_shares(&mut state.isolation, OWNER, SOURCE, actor).unwrap();
    }
    assert!(!sees(&state, READER).await);
    drop(state);

    let state = started(&dir);
    for agent in [OWNER, READER] {
        assert!(!sees(&state, agent).await, "{agent}");
    }
    // The removal repeated, twice: neither the source nor a share comes back.
    detach(&state).await;
    detach(&state).await;
    register(&state).await;
    assert!(sees(&state, OWNER).await);
    assert!(!sees(&state, READER).await);
}
