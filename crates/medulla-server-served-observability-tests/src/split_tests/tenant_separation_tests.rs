//! MEDULLA-IDENTITY-R727.1: no cross-tenant read, count, search or inference.
//!
//! Two tenants' nodes and embeddings live in ONE store. Each tenant's verified
//! context is dispatched through the real chokepoint (`dispatch_verified_request`),
//! so the read scope (`scope_view`) is what separates them. The door is checked
//! separately: a carrier signed for the other tenant is refused
//! `AUTH_TENANT_MISMATCH` before any handler.

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;

use medulla_protocol_types::protocol::{Method, Request};
use medulla_protocol_types_result_contract::support_04::{GraphType, Response, ResultPayload};
use medulla_server_api::state::ServerState;
use medulla_server_api_knob_config::authority_context::VerifiedRequestContext;
use medulla_server_auth::auth::{dispatch_test_on_heap, scoped_test_request_on, ScopedTestCaller};
use tokio::sync::RwLock;

const SECRET: &str = "tenant-separation-secret"; // sanitizer:ignore
/// The fixed tenant the served test auth policy admits at the door.
const TENANT: &str = "tenant-shared";
/// A second tenant whose nodes live in the same store.
const OTHER_TENANT: &str = "tenant-other";
const ADMIN: &str = "tenant-separation-admin";
const COMMONS: &str = "__commons__";

fn next_id() -> u64 {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    NEXT.fetch_add(1, Ordering::Relaxed)
}

/// The node-id prefix of each tenant's nodes.
fn prefix(tenant: &str) -> &'static str {
    if tenant == TENANT {
        "node-a-"
    } else {
        "node-b-"
    }
}

struct Served {
    _dir: tempfile::TempDir,
    state: Arc<RwLock<ServerState>>,
}

impl Served {
    async fn new() -> Self {
        Self::stamped_with(|tenant| tenant.to_string()).await
    }

    /// Nodes stamped the way ingest stamps documents: the carrier's opaque tenant scope.
    async fn scope_stamped() -> Self {
        Self::stamped_with(medulla_types::tenant_identity::tenant_scope_of).await
    }

    async fn stamped_with(stamp: fn(&str) -> String) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut state = medulla_server::seams_install::new_state_for_test(
            SECRET,
            ServerState::test_isolation(ADMIN),
        );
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
        for tenant in [TENANT, OTHER_TENANT] {
            for index in 0..3u32 {
                let id = format!("{}{index}", prefix(tenant));
                served.seed(&id, tenant, &stamp(tenant), index).await;
            }
        }
        served
    }

    /// One node of `tenant` with `owner_tenant` and `tenant` set, and one embedding.
    async fn seed(&self, id: &str, tenant: &str, stamp: &str, index: u32) {
        let node = Method::AddNode {
            node_id: id.to_string(),
            properties_msgpack: rmp_serde::to_vec_named(&serde_json::json!({
                "type": "Doc", "node_type": "Doc", "text": id,
                "owner_tenant": tenant, "tenant": stamp,
                "_shared_scope": "org",
            }))
            .unwrap(),
        };
        let mut embedding = vec![0.0f32; 64];
        embedding[(index % 64) as usize] = 1.0;
        let embed = Method::AddEmbedding {
            node_id: id.to_string(),
            embedding,
        };
        self.write_as_admin([node, embed]).await;
    }

    /// `methods` in order, written by the administrator.
    async fn write_as_admin<const N: usize>(&self, methods: [Method; N]) {
        for (step, method) in methods.into_iter().enumerate() {
            let call_id = next_id();
            let request = scoped_test_request_on(
                SECRET,
                call_id,
                COMMONS,
                method,
                ScopedTestCaller {
                    principal: ADMIN,
                    tenant: TENANT,
                    scopes: &["*"],
                    nonce: &format!("tenant-separation-nonce-{call_id}"),
                    idempotency_key: &format!("tenant-separation-seed-{step}-{call_id}"),
                },
            );
            let response = dispatch_test_on_heap(&self.state, request).await;
            assert!(
                response.error.is_none(),
                "seed failed: {:?}",
                response.error
            );
        }
    }

    /// One node with exactly `properties`, written by the ordinary writer of `tenant`: a
    /// non-System identity, so the commit stamps it with that writer's owner and tenant.
    async fn put(&self, tenant: &str, id: &str, properties: serde_json::Value) {
        let response = self.write_as(tenant, add_node(id, properties)).await;
        assert!(
            response.error.is_none(),
            "put failed: {:?}",
            response.refusal_text()
        );
    }

    /// `method` as `tenant`'s verified context, through the dispatch chokepoint.
    async fn read_as(&self, tenant: &str, method: Method) -> Response {
        let reader = medulla_served_test_harness::register_tenant_reader(
            &mut *self.state.write().await,
            COMMONS,
            tenant,
        );
        let request = Request {
            id: next_id(),
            graph: COMMONS.into(),
            auth_token: String::new(),
            agent_id: Some(reader.clone()),
            method,
            trace_id: None,
        };
        // A reader holds the read scope and the query scopes its GraphQL and SQL legs need.
        let verified = VerifiedRequestContext::verified_for_test_with_scopes(
            &reader,
            tenant,
            &["kg:read", "query:graphql", "query:sql"],
        );
        Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                verified,
            ),
        )
        .await
    }

    /// `method` as the ordinary writer of `tenant`, below the door, through the dispatch
    /// chokepoint. The writer holds no admin capability.
    async fn write_as(&self, tenant: &str, method: Method) -> Response {
        let writer = medulla_served_test_harness::register_tenant_writer(
            &mut *self.state.write().await,
            COMMONS,
            tenant,
        );
        let request = Request {
            id: next_id(),
            graph: COMMONS.into(),
            auth_token: String::new(),
            agent_id: Some(writer.clone()),
            method,
            trace_id: None,
        };
        let verified = VerifiedRequestContext::from_verified_claims(
            medulla_identity_core_types::acl::RequestContextClaims {
                principal: format!("principal:{writer}"),
                tenant: tenant.to_string(),
                agent_id: writer.clone(),
                audience: "medulla".to_string(),
                policy_version: "policy-test".to_string(),
                scopes: vec!["kg:read".to_string(), "kg:write".to_string()],
                ..Default::default()
            },
            format!("tenant-separation-write-{}", request.id),
        );
        Box::pin(
            medulla_server_router::dispatch::request_boundary::dispatch_verified_request(
                &self.state,
                request,
                verified,
            ),
        )
        .await
    }

    async fn read_at_door(&self, tenant: &str, method: Method) -> Response {
        let call_id = next_id();
        let request = scoped_test_request_on(
            SECRET,
            call_id,
            COMMONS,
            method,
            ScopedTestCaller {
                principal: ADMIN,
                tenant,
                scopes: &["*"],
                nonce: &format!("tenant-separation-door-nonce-{call_id}"),
                idempotency_key: &format!("tenant-separation-door-{call_id}"),
            },
        );
        dispatch_test_on_heap(&self.state, request).await
    }
}

/// A method built from its wire form, so later optional fields keep the literal valid.
fn wire(method: &str, params: serde_json::Value) -> Method {
    serde_json::from_value(serde_json::json!({"method": method, "params": params}))
        .expect("a wire method")
}

fn uql(text: &str) -> Method {
    wire("Uql", serde_json::json!({"text": text}))
}

/// The rows of a `{columns, rows}` query answer (Cypher, SQL) as JSON text: each
/// row is its own MessagePack array of the statement's cells, decoded and
/// re-serialized so the row values are readable text. (The GraphQL answer is
/// already a JSON tree and goes through [`answer_text`] unchanged.)
#[cfg(any(feature = "cypher", feature = "query"))]
fn query_rows_text(label: &str, response: Response) -> String {
    assert!(
        response.error.is_none(),
        "{label} failed: {:?}",
        response.refusal_text()
    );
    let Some(ResultPayload::Raw(bytes)) = response.result else {
        panic!("{label} returned a non-raw answer");
    };
    let result: medulla_protocol_types_result_contract::support_01::QueryResult =
        rmp_serde::from_slice(&bytes).expect("a typed query answer");
    let rows: Vec<Vec<serde_json::Value>> = result
        .rows
        .iter()
        .map(|row| rmp_serde::from_slice(row).expect("a query row"))
        .collect();
    serde_json::to_string(&rows).expect("a serializable answer")
}

/// The answer of `response` as JSON text, whichever payload form carries it.
fn answer_text(label: &str, response: Response) -> String {
    assert!(
        response.error.is_none(),
        "{label} failed: {:?}",
        response.refusal_text()
    );
    match response.result {
        Some(ResultPayload::Raw(bytes)) => {
            let value: serde_json::Value =
                rmp_serde::from_slice(&bytes).expect("a typed MessagePack answer");
            value.to_string()
        }
        Some(other) => serde_json::to_string(&other).expect("a serializable answer"),
        None => String::new(),
    }
}

fn assert_only_own(label: &str, tenant: &str, text: &str) {
    let other = if tenant == TENANT {
        prefix(OTHER_TENANT)
    } else {
        prefix(TENANT)
    };
    assert!(
        !text.contains(other),
        "{label} of {tenant} names {other}*: {text}"
    );
}

// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn each_tenant_reads_counts_and_searches_only_its_own_nodes() {
    let served = Served::new().await;
    for tenant in [TENANT, OTHER_TENANT] {
        let own = prefix(tenant);

        // UQL rows name only the tenant's own nodes, all three of them.
        let rows = answer_text("Uql", served.read_as(tenant, uql("MATCH (:Doc)")).await);
        assert_only_own("UQL rows", tenant, &rows);
        for index in 0..3 {
            assert!(rows.contains(&format!("{own}{index}")), "{rows}");
        }

        // The count is the tenant's three nodes, not six.
        let count = answer_text(
            "Uql count",
            served
                .read_as(
                    tenant,
                    uql("MATCH (:Doc) |> GROUP BY label AGGREGATE COUNT AS n"),
                )
                .await,
        );
        let counts: Vec<u64> = count
            .split(|c: char| !c.is_ascii_digit())
            .filter_map(|part| part.parse().ok())
            .collect();
        assert!(counts.contains(&3), "{count}");
        assert!(!counts.contains(&6), "the count spans tenants: {count}");

        // SPARQL rows and entailed triples name only the tenant's own nodes.
        let triples = answer_text(
            "Sparql",
            served
                .read_as(
                    tenant,
                    wire(
                        "Sparql",
                        serde_json::json!({"query": "SELECT ?s ?p ?o WHERE { ?s ?p ?o }"}),
                    ),
                )
                .await,
        );
        assert_only_own("SPARQL triples", tenant, &triples);

        // Semantic search hits are the tenant's own nodes.
        let hits = answer_text(
            "SemanticSearch",
            served
                .read_as(
                    tenant,
                    Method::SemanticSearch {
                        query_embedding: {
                            let mut query = vec![0.0f32; 64];
                            query[0] = 1.0;
                            query
                        },
                        n_results: 10,
                    },
                )
                .await,
        );
        assert_only_own("semantic search", tenant, &hits);
    }
}

// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn foreign_tenant_context_is_refused_at_the_door() {
    let served = Served::new().await;
    let refused = served.read_at_door(OTHER_TENANT, uql("MATCH (:Doc)")).await;
    assert!(refused.error.is_some(), "expected a refusal");
    assert!(refused
        .refusal_text()
        .unwrap_or_default()
        .contains("AUTH_TENANT_MISMATCH"));
    assert!(refused.result.is_none(), "no row leaks past the door");
}

/// Every read path of `tenant` names only its own nodes and all three of them: UQL,
/// SPARQL, rule reasoning, neighborhood and record read alike, plus the Cypher,
/// GraphQL and SQL query surfaces each build carries.
async fn assert_every_path_reads_only_own(served: &Served, tenant: &str) {
    let own = prefix(tenant);
    let foreign = if tenant == TENANT {
        prefix(OTHER_TENANT)
    } else {
        prefix(TENANT)
    };

    let rows = answer_text("Uql", served.read_as(tenant, uql("MATCH (:Doc)")).await);
    assert_only_own("UQL rows", tenant, &rows);
    for index in 0..3 {
        assert!(rows.contains(&format!("{own}{index}")), "{rows}");
    }

    let triples = answer_text(
        "Sparql",
        served
            .read_as(
                tenant,
                wire(
                    "Sparql",
                    serde_json::json!({"query": "SELECT ?s ?p ?o WHERE { ?s ?p ?o }"}),
                ),
            )
            .await,
    );
    assert_only_own("SPARQL triples", tenant, &triples);
    assert!(triples.contains(&format!("{own}0")), "{triples}");

    let rules = answer_text(
        "RunRules",
        served
            .read_as(tenant, wire("RunRules", serde_json::json!({})))
            .await,
    );
    assert_only_own("RunRules facts", tenant, &rules);

    let neighborhood = answer_text(
        "GetNeighborhood",
        served
            .read_as(
                tenant,
                wire(
                    "GetNeighborhood",
                    serde_json::json!({"node_id": format!("{own}0"), "depth": 1, "per_node_limit": 10, "total_limit": 50}),
                ),
            )
            .await,
    );
    assert_only_own("neighborhood", tenant, &neighborhood);
    let hidden = served
        .read_as(
            tenant,
            wire(
                "GetNeighborhood",
                serde_json::json!({"node_id": format!("{foreign}0"), "depth": 1, "per_node_limit": 10, "total_limit": 50}),
            ),
        )
        .await;
    assert!(
        hidden.error.is_some(),
        "a foreign node anchors a neighborhood"
    );

    let record = served
        .read_as(
            tenant,
            wire(
                "GetNodeProperties",
                serde_json::json!({"node_id": format!("{own}1")}),
            ),
        )
        .await;
    assert!(record.error.is_none(), "{:?}", record.refusal_text());
    let foreign_record = served
        .read_as(
            tenant,
            wire(
                "GetNodeProperties",
                serde_json::json!({"node_id": format!("{foreign}1")}),
            ),
        )
        .await;
    // A hidden row answers exactly like an absent one: no node, never its properties.
    let foreign_answer = if foreign_record.error.is_some() {
        String::new()
    } else {
        answer_text("GetNodeProperties", foreign_record)
    };
    assert!(
        !foreign_answer.contains(foreign),
        "a record read returned another tenant's node: {foreign_answer}"
    );

    // The three query-surface reads the audit confirmed bypassed the tenant leg: each
    // names only its own nodes, all three of them. Each leg is cfg-gated because its
    // surface only exists in that build (a slim build answers not-built, and the
    // `GraphQl` variant itself is feature-gated).
    #[cfg(feature = "cypher")]
    {
        let cypher = query_rows_text(
            "Cypher",
            served
                .read_as(
                    tenant,
                    wire(
                        "CypherQuery",
                        serde_json::json!({
                            "query": "MATCH (n) RETURN n LIMIT 10",
                            "mode": "read"
                        }),
                    ),
                )
                .await,
        );
        assert_only_own("Cypher rows", tenant, &cypher);
        for index in 0..3 {
            assert!(cypher.contains(&format!("{own}{index}")), "{cypher}");
        }
    }
    #[cfg(feature = "graphql")]
    {
        let graphql = answer_text(
            "GraphQL",
            served
                .read_as(
                    tenant,
                    wire(
                        "GraphQl",
                        serde_json::json!({
                            "query": "{ Doc(first: 10) { text } }",
                            "variables": null
                        }),
                    ),
                )
                .await,
        );
        assert_only_own("GraphQL rows", tenant, &graphql);
        for index in 0..3 {
            assert!(graphql.contains(&format!("{own}{index}")), "{graphql}");
        }
    }
    #[cfg(feature = "query")]
    {
        let sql = query_rows_text(
            "SQL",
            served
                .read_as(
                    tenant,
                    wire(
                        "Sql",
                        serde_json::json!({
                            "query": "SELECT id FROM nodes WHERE type = 'Doc' ORDER BY id"
                        }),
                    ),
                )
                .await,
        );
        assert_only_own("SQL rows", tenant, &sql);
        for index in 0..3 {
            assert!(sql.contains(&format!("{own}{index}")), "{sql}");
        }
    }
}

/// Verifies MEDULLA-IDENTITY-R727.1: a node stamped with the carrier tenant scope, the form
/// ingest writes, is read by its own tenant and by no other tenant, through UQL, SPARQL, rule
/// reasoning, neighborhood and record read alike.
// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn scope_stamped_nodes_are_read_only_by_their_own_tenant() {
    let served = Served::scope_stamped().await;
    for tenant in [TENANT, OTHER_TENANT] {
        assert_every_path_reads_only_own(&served, tenant).await;
    }
}

/// Verifies MEDULLA-IDENTITY-R727.1: the same holds for nodes stamped with the raw tenant id,
/// so the two spellings of one tenant are one identity at every read path.
// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn raw_stamped_nodes_are_read_only_by_their_own_tenant() {
    let served = Served::new().await;
    for tenant in [TENANT, OTHER_TENANT] {
        assert_every_path_reads_only_own(&served, tenant).await;
    }
}

/// Verifies MEDULLA-IDENTITY-R727.1: one reach decides every read. A child tenant whose parent
/// shares its graph lists, queries by SPARQL and point-reads the parent's node (stamped with
/// the raw tenant or the carrier tenant scope), and a sibling with no link to the parent is
/// refused on all three.
// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn a_list_and_a_point_read_agree_across_the_tenant_tree() {
    const PARENT: &str = "tenant-parent";
    const CHILD: &str = "tenant-child";
    const SIBLING: &str = "tenant-sibling";
    let served = Served::new().await;
    served
        .put(
            PARENT,
            "shared-parent-doc",
            serde_json::json!({
                "type": "Doc", "node_type": "Doc", "text": "shared-parent-doc",
                "tenant": PARENT,
            }),
        )
        .await;
    served
        .put(
            PARENT,
            "shared-parent-scope-doc",
            serde_json::json!({
                "type": "Doc", "node_type": "Doc", "text": "shared-parent-scope-doc",
                "tenant": medulla_types::tenant_identity::tenant_scope_of(PARENT),
            }),
        )
        .await;
    served
        .write_as_admin([add_node(
            "link-child-to-parent",
            serde_json::json!({
                "type": "TenantParent", "node_type": "TenantParent",
                "tenant": CHILD, "parent": PARENT, "shared": true,
            }),
        )])
        .await;
    for (tenant, sees) in [(CHILD, true), (SIBLING, false)] {
        for id in ["shared-parent-doc", "shared-parent-scope-doc"] {
            let listed = answer_text("Uql", served.read_as(tenant, uql("MATCH (:Doc)")).await);
            let sparql = answer_text(
                "Sparql",
                served
                    .read_as(
                        tenant,
                        wire(
                            "Sparql",
                            serde_json::json!({"query": "SELECT ?s WHERE { ?s ?p ?o }"}),
                        ),
                    )
                    .await,
            );
            let record = served
                .read_as(
                    tenant,
                    wire("GetNodeProperties", serde_json::json!({"node_id": id})),
                )
                .await;
            let pointed = if record.error.is_some() {
                String::new()
            } else {
                answer_text("GetNodeProperties", record)
            };
            for (path, answer) in [("list", &listed), ("sparql", &sparql), ("point", &pointed)] {
                assert_eq!(
                    answer.contains(id),
                    sees,
                    "{tenant} {path} read of {id}: {answer}"
                );
            }
        }
    }
}

/// Verifies MEDULLA-IDENTITY-R727.1: a node written with no tenant and no owner of its own is
/// stamped at the commit with its verified writer's tenant, so the writer's tenant lists and
/// point-reads it and another tenant does not, on every read path.
// spec: MEDULLA-IDENTITY-R727.1
#[tokio::test(flavor = "multi_thread")]
async fn an_unstamped_write_is_read_only_by_its_writers_tenant() {
    let served = Served::new().await;
    served
        .put(
            TENANT,
            "ingested-doc",
            serde_json::json!({
                "type": "Doc", "node_type": "Doc", "text": "ingested-doc",
            }),
        )
        .await;
    for (tenant, sees) in [(TENANT, true), (OTHER_TENANT, false)] {
        let listed = answer_text("Uql", served.read_as(tenant, uql("MATCH (:Doc)")).await);
        let record = served
            .read_as(
                tenant,
                wire(
                    "GetNodeProperties",
                    serde_json::json!({"node_id": "ingested-doc"}),
                ),
            )
            .await;
        let pointed = if record.error.is_some() {
            String::new()
        } else {
            answer_text("GetNodeProperties", record)
        };
        for (path, answer) in [("list", &listed), ("point", &pointed)] {
            assert_eq!(
                answer.contains("ingested-doc"),
                sees,
                "{tenant} {path} read: {answer}"
            );
        }
    }
}

fn add_node(id: &str, properties: serde_json::Value) -> Method {
    Method::AddNode {
        node_id: id.to_string(),
        properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
    }
}

/// Verifies MEDULLA-IDENTITY-R760.6: a tenant writer creates a node with no owner and no
/// tenant of its own and the engine stamps both, so the writer reads it and updates it, and
/// another tenant does neither.
// spec: MEDULLA-IDENTITY-R760.6
#[tokio::test(flavor = "multi_thread")]
async fn a_tenant_writer_owns_what_it_creates() {
    let served = Served::new().await;
    let created = served
        .write_as(
            TENANT,
            add_node(
                "writer-doc",
                serde_json::json!({"type": "Doc", "node_type": "Doc"}),
            ),
        )
        .await;
    assert!(
        created.error.is_none(),
        "create: {:?}",
        created.refusal_text()
    );
    let read_own = served
        .read_as(
            TENANT,
            wire(
                "GetNodeProperties",
                serde_json::json!({"node_id": "writer-doc"}),
            ),
        )
        .await;
    assert!(
        read_own.error.is_none(),
        "own read: {:?}",
        read_own.refusal_text()
    );
    let updated = served
        .write_as(
            TENANT,
            add_node(
                "writer-doc",
                serde_json::json!({"type": "Doc", "node_type": "Doc", "text": "edited"}),
            ),
        )
        .await;
    assert!(
        updated.error.is_none(),
        "own update: {:?}",
        updated.refusal_text()
    );
    let foreign_read = served
        .read_as(
            OTHER_TENANT,
            wire(
                "GetNodeProperties",
                serde_json::json!({"node_id": "writer-doc"}),
            ),
        )
        .await;
    let seen = if foreign_read.error.is_some() {
        String::new()
    } else {
        answer_text("GetNodeProperties", foreign_read)
    };
    assert!(
        !seen.contains("writer-doc"),
        "another tenant read it: {seen}"
    );
    let foreign_write = served
        .write_as(
            OTHER_TENANT,
            add_node(
                "writer-doc",
                serde_json::json!({"type": "Doc", "text": "hijack"}),
            ),
        )
        .await;
    assert!(
        foreign_write.error.is_some(),
        "another tenant updated the node"
    );
}

/// Verifies MEDULLA-IDENTITY-R760.6: a create that names an owner or a tenant other than its
/// writer's is refused `ACCESS_DENIED`.
// spec: MEDULLA-IDENTITY-R760.6
#[tokio::test(flavor = "multi_thread")]
async fn a_forged_owner_or_tenant_on_create_is_refused() {
    let served = Served::new().await;
    for (id, forged) in [
        (
            "forged-owner",
            serde_json::json!({"type": "Doc", "_owner_id": "someone-else"}),
        ),
        (
            "forged-tenant",
            serde_json::json!({"type": "Doc", "tenant": OTHER_TENANT}),
        ),
    ] {
        let refused = served.write_as(TENANT, add_node(id, forged)).await;
        assert!(
            refused
                .refusal_text()
                .unwrap_or_default()
                .contains("ACCESS_DENIED"),
            "{id}: {:?}",
            refused.refusal_text()
        );
    }
}
