//! MEDULLA-FEDERATED-QUERY-R755, R755.1: `NodeCountBySource` answers the readable node total
//! grouped by the connector that stamped each node and by class.
//!
//! Every call goes through the real dispatch chokepoint (`dispatch_verified_request`) under a
//! verified `kg:read` context, so the row scope that separates tenants is the one the answer is
//! computed over.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, ResultPayload};
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_api::state::ServerState;
use medulla_server_auth::auth::{dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller};
use medulla_types::types::{ClassNodeCount, NodeCountBySourceResult, SourceNodeCount};
use medulla_identity_core_types::acl::{
    AgentIdentity, AgentRole, Grant, GrantEffect, RbacAction, ResourceSelector, Role,
};
use tokio::sync::RwLock;

const SECRET: &str = "node-count-by-source-secret"; // sanitizer:ignore
/// The fixed tenant the served test auth policy admits at the door.
const TENANT: &str = "tenant-shared";
const OTHER_TENANT: &str = "tenant-other";
const ADMIN: &str = "node-count-admin";
const TENANT_READER: &str = "node-count-reader-a";
const OTHER_READER: &str = "node-count-reader-b";
const COMMONS: &str = "__commons__";

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

struct Served {
    _dir: tempfile::TempDir,
    state: Arc<RwLock<ServerState>>,
}

impl Served {
    async fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        // The administrator seeds; each tenant reads as a regular identity whose row rules
        // narrow what it counts (a System identity reads every row).
        let mut isolation = ServerState::test_isolation(ADMIN);
        isolation.add_role(Role::new("count-reader".to_string()));
        for action in [RbacAction::Read, RbacAction::Write] {
            isolation.add_grant(Grant {
                role: "count-reader".to_string(),
                resource: ResourceSelector::Graph(COMMONS.to_string()),
                action,
                effect: GrantEffect::Allow,
            });
        }
        for reader in [TENANT_READER, OTHER_READER] {
            isolation.register_agent(AgentIdentity {
                agent_id: reader.to_string(),
                role: AgentRole::Agent,
                teams: Vec::new(),
                roles: vec!["count-reader".to_string()],
            });
        }
        let mut state = medulla_server::seams_install::new_state_for_test(SECRET, isolation);
        state.persist_dir = Some(dir.path().to_string_lossy().into_owned());
        let graphs = dir.path().join("graphs");
        std::fs::create_dir_all(&graphs).unwrap();
        state.persistence = Some(Arc::new(
            medulla_persistence::redb_backend::RedbBackend::open(
                graphs.to_string_lossy().into_owned(),
                64,
            )
            .expect("open the served graph backend"),
        ));
        let served = Self {
            _dir: dir,
            state: Arc::new(RwLock::new(state)),
        };
        {
            let mut guard = served.state.write().await;
            if guard.registry.get(COMMONS).is_none() {
                guard
                    .registry
                    .create_graph(COMMONS, GraphType::Team, None)
                    .unwrap();
            }
        }
        served
    }

    /// One node of `tenant` with the given provenance source and class, either of which may be
    /// absent.
    async fn seed(&self, id: &str, tenant: &str, source: Option<&str>, class: Option<&str>) {
        let owner = if tenant == TENANT {
            TENANT_READER
        } else {
            OTHER_READER
        };
        let mut properties = serde_json::json!({
            "owner_tenant": tenant, "_tenant": tenant,
            "_owner_id": owner, "_shared_scope": "private",
        });
        let object = properties.as_object_mut().unwrap();
        if let Some(source) = source {
            object.insert("source_system".into(), source.into());
        }
        if let Some(class) = class {
            object.insert("type".into(), class.into());
        }
        let call_id = next_id();
        let request = scoped_test_request_on(
            SECRET,
            call_id,
            COMMONS,
            Method::AddNode {
                node_id: id.to_string(),
                properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
            },
            ScopedTestCaller {
                principal: ADMIN,
                tenant: TENANT,
                scopes: &["*"],
                nonce: &format!("node-count-nonce-{call_id}"),
                idempotency_key: &format!("node-count-seed-{call_id}"),
            },
        );
        let response = dispatch_test_on_heap(&self.state, request).await;
        assert!(
            response.error.is_none(),
            "seed failed: {:?}",
            response.error
        );
    }

    /// The node ids `tenant` reads, for a failure message that names what was counted.
    async fn ids_as(&self, tenant: &str) -> Vec<String> {
        let request = Request {
            id: next_id(),
            graph: COMMONS.into(),
            auth_token: String::new(),
            agent_id: Some(reader_of(tenant).into()),
            method: Method::NodeIds,
            trace_id: None,
        };
        let verified =
            VerifiedRequestContext::verified_for_test_with_scopes(
                reader_of(tenant),
                tenant,
                &["kg:read"],
            );
        let response = Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                verified,
            ),
        )
        .await;
        match response.result {
            Some(ResultPayload::Ids(ids)) => ids,
            other => vec![format!("{other:?}")],
        }
    }

    /// The `NodeCountBySource` answer `tenant` reads.
    async fn count_as(&self, tenant: &str) -> NodeCountBySourceResult {
        let request = Request {
            id: next_id(),
            graph: COMMONS.into(),
            auth_token: String::new(),
            agent_id: Some(reader_of(tenant).into()),
            method: Method::NodeCountBySource,
            trace_id: None,
        };
        let verified =
            VerifiedRequestContext::verified_for_test_with_scopes(
                reader_of(tenant),
                tenant,
                &["kg:read"],
            );
        let response = Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                verified,
            ),
        )
        .await;
        assert!(
            response.error.is_none(),
            "NodeCountBySource failed: {:?}",
            response.refusal_text()
        );
        match response.result {
            Some(ResultPayload::Json(value)) => {
                serde_json::from_value(value).expect("a NodeCountBySource answer")
            }
            Some(ResultPayload::Raw(bytes)) => {
                rmp_serde::from_slice(&bytes).expect("a NodeCountBySource answer")
            }
            other => panic!("unexpected NodeCountBySource payload: {other:?}"),
        }
    }
}

fn reader_of(tenant: &str) -> &'static str {
    if tenant == TENANT {
        TENANT_READER
    } else {
        OTHER_READER
    }
}

fn source(name: &str, node_count: u64) -> SourceNodeCount {
    SourceNodeCount {
        source: name.to_string(),
        node_count,
    }
}

fn class(name: &str, node_count: u64) -> ClassNodeCount {
    ClassNodeCount {
        class: name.to_string(),
        node_count,
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R755
#[tokio::test(flavor = "multi_thread")]
async fn node_count_by_source_groups_readable_nodes_by_provenance_source() {
    let served = Served::new().await;
    served.seed("a-1", TENANT, Some("erpnext-mcp"), None).await;
    served.seed("a-2", TENANT, Some("erpnext-mcp"), None).await;
    served.seed("a-3", TENANT, Some("gitlab-mcp"), None).await;
    served.seed("a-4", TENANT, None, None).await;
    served.seed("b-1", OTHER_TENANT, Some("radarr"), None).await;

    let own = served.count_as(TENANT).await;
    // The node with no source is in the total and in no group.
    assert_eq!(own.node_count, 4, "{:?}", served.ids_as(TENANT).await);
    assert_eq!(
        own.by_source,
        vec![source("erpnext-mcp", 2), source("gitlab-mcp", 1)]
    );

    // The second tenant sees only its own node.
    let other = served.count_as(OTHER_TENANT).await;
    assert_eq!(other.node_count, 1);
    assert_eq!(other.by_source, vec![source("radarr", 1)]);
}

// spec: MEDULLA-FEDERATED-QUERY-R755.1
#[tokio::test(flavor = "multi_thread")]
async fn node_count_by_source_also_groups_readable_nodes_by_class() {
    let served = Served::new().await;
    let supplier = "https://example.org/ontology/core#Supplier";
    let item = "https://example.org/ontology/core#Item";
    served.seed("c-1", TENANT, None, Some(supplier)).await;
    served.seed("c-2", TENANT, None, Some(supplier)).await;
    served.seed("c-3", TENANT, None, Some(supplier)).await;
    served.seed("c-4", TENANT, None, Some(item)).await;
    served.seed("c-5", TENANT, None, None).await;

    let own = served.count_as(TENANT).await;
    // The node with no class is in the total and in no group.
    assert_eq!(own.node_count, 5);
    assert_eq!(own.by_class, vec![class(supplier, 3), class(item, 1)]);
    assert!(own.by_source.is_empty());
}
