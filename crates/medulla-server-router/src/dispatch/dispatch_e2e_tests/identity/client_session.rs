//! `ClientSession` node writes through the served boundary
//! (MEDULLA-IDENTITY-R705): the `principal` must be the verified caller unless
//! the caller holds `identity:admin`, and the node id must name the caller's
//! tenant.

use super::*;
use medulla_server_api_knob_config::client_session::{
    client_session_node_id, CLIENT_SESSION_LABEL,
};

const TENANT: &str = "tenant-shared";
const WRITE_SCOPE: &str = "kg:write";

fn session_write(node_id: &str, principal: &str) -> Method {
    let properties = serde_json::json!({
        "type": CLIENT_SESSION_LABEL,
        "principal": principal,
        "tenant": TENANT,
        "session_id": "s1",
        "client": "arbora-mcp",
        "started_at_ms": 1u64,
    });
    Method::AddNode {
        node_id: node_id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).expect("encode"),
    }
}

/// The shared graph with persons who may write it and hold no other right.
async fn admit_writers(state: &Arc<RwLock<ServerState>>, persons: &[&str]) {
    state.write().await.isolation = crate::dispatch::test_support::provisioned_layer(
        medulla_isolation::isolation::IsolationLayer::new(),
        persons,
    );
}

fn mismatch(response: &Response) -> bool {
    response.error.as_deref() == Some("CLIENT_SESSION_PRINCIPAL_MISMATCH")
}

#[tokio::test]
async fn client_session_node_round_trip_and_principal_mismatch_refused() {
    // spec: MEDULLA-IDENTITY-R705
    let state = state();
    // An admitted node write commits through the authoritative MutationBatch,
    // which needs a persistence backend.
    #[cfg(feature = "redb")]
    {
        state.write().await.persistence = Some(std::sync::Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                medulla_server_api::api::dispatch_support::unique_temp_dir(
                    "medulla-client-session-dispatch",
                )
                .to_string_lossy()
                .into_owned(),
                256,
            )
            .expect("open client-session test redb backend"),
        ));
    }
    // The graph ACL admits only registered principals with write on the
    // shared graph; both callers write their session node there, so the
    // principal rule alone decides each case.
    admit_writers(&state, &["usr:ann", "usr:root"]).await;
    state
        .write()
        .await
        .isolation
        .register_agent(medulla_identity_core_types::acl::AgentIdentity {
            agent_id: "svc:host".to_string(),
            role: medulla_identity_core_types::acl::AgentRole::System,
            teams: Vec::new(),
            roles: Vec::new(),
        });
    let own_id = client_session_node_id(TENANT, "s1");
    let by_admin_id = client_session_node_id(TENANT, "s2");
    let by_host_id = client_session_node_id(TENANT, "s3");
    let other_tenant_id = client_session_node_id("tenant-other", "s1");
    let caller = || context("usr:ann", &[WRITE_SCOPE]);
    let admin = || context("usr:root", &[WRITE_SCOPE, IDENTITY_ADMIN_SCOPE]);
    let host = || context("svc:host", &[WRITE_SCOPE]);
    // (caller, node id, principal property, refused)
    let cases = [
        (caller(), &own_id, "usr:ann", false),
        (caller(), &own_id, "usr:bob", true),
        (caller(), &other_tenant_id, "usr:ann", true),
        (admin(), &by_admin_id, "usr:bob", false),
        // The host records the session of a person, in its own tenant only.
        (host(), &by_host_id, "usr:bob", false),
        (host(), &by_host_id, "", true),
        (host(), &other_tenant_id, "usr:bob", true),
    ];
    for (context, node_id, principal, refused) in cases {
        let response = send_method(&state, context, session_write(node_id, principal)).await;
        assert_eq!(
            mismatch(&response),
            refused,
            "{node_id} {principal}: {response:?}"
        );
        if !refused {
            assert!(
                response.error.is_none(),
                "{node_id} {principal}: {response:?}"
            );
        }
    }
}

#[tokio::test]
async fn a_refused_create_says_why() {
    // spec: MEDULLA-IDENTITY-R705
    let state = state();
    admit_writers(&state, &["usr:ann"]).await;
    let Method::AddNode {
        node_id,
        properties_msgpack,
    } = session_write(&client_session_node_id(TENANT, "s2"), "usr:bob")
    else {
        unreachable!("session_write builds an AddNode")
    };
    let create = Method::CreateNodeIfAbsent {
        node_id,
        properties_msgpack,
    };
    let response = send_method(&state, context("usr:ann", &[WRITE_SCOPE]), create).await;
    assert!(mismatch(&response), "{response:?}");
}
