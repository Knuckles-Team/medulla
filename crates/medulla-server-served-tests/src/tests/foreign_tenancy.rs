//! EH-373 foreign-source ownership proofs through the FULL served dispatch chain
//! (CONCEPT:MEDULLA-KG.query.query-federation, CONCEPT:MEDULLA-KG.query.closure-backed-source).
//!
//! `RegisterForeignSource` used to write ONE process-global `name → spec` map that every
//! caller's plan resolved against, so a principal could make the server spend another
//! principal's registered credential. One engine is bound to ONE tenant (every verified
//! carrier carries `MEDULLA_TENANT`), so the boundary is the principal: these
//! tests register as one principal (`worker1`) and query as another (`worker2`) in the
//! same tenant, both with R/W on `__commons__`, over every served name-resolving
//! surface: a `Named` `Op::ForeignScan` (`UnifiedQuery`), the UQL `FOREIGN "<name>"`
//! marker (`Uql`), and an NL-planned query (`NlQuery`).

use super::*;

const OWNER_A: &str = "worker1";
const OTHER_B: &str = "worker2";

/// Echoes the NL text back as the UQL to run, so an `NlQuery` exercises the NL handler's
/// own foreign binding with a deterministic plan.
struct EchoPlanner;

impl medulla_nlq::nl::NlPlanner for EchoPlanner {
    fn id(&self) -> String {
        "scripted".to_string()
    }

    fn revision(&self) -> String {
        "1".to_string()
    }

    fn plan(&self, nl: &str, _schema_hint: &str) -> Result<String, String> {
        Ok(nl.to_string())
    }
}

/// The UQL marker query every surface below runs: the remote's CITES-traversal set
/// `{d2, d3, d4}` replaces the local seed.
const FOREIGN_UQL: &str = "MATCH (:Doc) |> FOREIGN \"remote_docs\" |> LIMIT 10";

async fn register_in(
    state: &Arc<RwLock<ServerState>>,
    id: u64,
    agent: &str,
    source: medulla_query_types::wire::ForeignSourceSpec,
) {
    let method = Method::RegisterForeignSource {
        name: "remote_docs".into(),
        quota: None,
        source,
        acceleration: None,
    };
    assert_ok(&dispatch_as(state, id, agent, method).await);
}

/// A live remote engine (keep the returned handle alive) and a local fixture graph on
/// which `OWNER_A` registered `remote_docs` against that remote, as request `id`.
async fn registered_by_owner_a(id: u64) -> (Arc<RwLock<ServerState>>, Arc<RwLock<ServerState>>) {
    let (remote, remote_addr) = spawn_federation_remote().await;
    let local = multi_tenant_state().await;
    build_unified_fixture(&local).await;
    register_in(&local, id, OWNER_A, federation_remote_spec(remote_addr)).await;
    (remote, local)
}

fn named_scan_plan() -> Method {
    Method::UnifiedQuery {
        plan: medulla_query_types::wire::Plan::new(vec![
            medulla_query_types::wire::Op::Scan {
                label: "Doc".into(),
            },
            medulla_query_types::wire::Op::ForeignScan {
                source: Box::new(medulla_query_types::wire::ForeignSourceSpec::Named {
                    name: "remote_docs".into(),
                }),
                join: true,
            },
            medulla_query_types::wire::Op::Limit { k: 10 },
        ]),
        foreign_execution: None,

        foreign_executions: Default::default(),
        code_map: None,
        spec_report: None,
        retrieval: None,
        latency_class: Default::default(),
    }
}

fn sorted_ids(resp: &medulla_protocol_types_result_contract::support_04::Response) -> Vec<String> {
    let mut ids = unified_ids(resp);
    ids.sort();
    ids
}

/// [`sorted_ids`] of a `Method::Uql` response.
fn sorted_uql_ids(
    resp: &medulla_protocol_types_result_contract::support_04::Response,
) -> Vec<String> {
    let mut ids = medulla_server::decode_uql_ids(resp);
    ids.sort();
    ids
}

/// A parameterless UQL statement.
fn uql(text: impl Into<String>) -> Method {
    Method::Uql {
        text: text.into(),
        params: Default::default(),
        prepare: false,
        foreign_executions: Default::default(),
        budget: None,
    }
}

/// Principal B naming principal A's source without an explicit share grant is concealed exactly
/// like an unknown name, so the response cannot reveal another principal's registration.
fn assert_not_registered_for_caller(
    resp: &medulla_protocol_types_result_contract::support_04::Response,
    surface: &str,
) {
    let err = resp
        .error_detail
        .as_deref()
        .unwrap_or_else(|| panic!("{surface}: principal B must not resolve principal A's source"));
    assert!(
        err.contains("no foreign source registered under name 'remote_docs' (registered: [])"),
        "{surface}: cross-principal name must look unregistered, got: {err}"
    );
    assert!(
        !err.contains("ACCESS_DENIED"),
        "{surface}: existence oracle: {err}"
    );
    assert!(
        !err.contains("does not match graph tenant"),
        "{surface}: refused at the envelope, not by the foreign catalog: {err}"
    );
}

/// A caller with an exact share grant has independently visible source identity. Naming that
/// source through its unqualified plain name is the one refusal that may use stable ACCESS_DENIED;
/// the caller must use the qualified shared name.
fn assert_access_denied_for_caller(
    resp: &medulla_protocol_types_result_contract::support_04::Response,
    surface: &str,
) {
    assert_eq!(
        resp.error.as_deref(),
        Some("ACCESS_DENIED"),
        "{surface}: cross-principal name must be refused by the catalog"
    );
    assert_eq!(
        resp.error_detail.as_deref(),
        Some("foreign source is outside the caller's owner scope"),
        "{surface}: stable owner-scope refusal detail"
    );
}

/// A registers `remote_docs`; A's queries succeed on every surface and B's ungranted names are
/// concealed. A queries FIRST with the identical plan, so B's refusal also proves the result cache
/// is keyed by the foreign owner (B is never served A's cached foreign rows).
// spec: MEDULLA-FEDERATED-QUERY-R013
#[tokio::test]
async fn foreign_source_resolves_only_for_the_registering_principal() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (_remote, local) = registered_by_owner_a(900).await;
    // The local rows of the fixture are open to nobody but `System`, so the join of A's own view
    // with the remote set is empty: what the remote answers is no way to rows A cannot read.
    let closed = dispatch_as(&local, 905, OWNER_A, named_scan_plan()).await;
    assert_ok(&closed);
    assert_eq!(sorted_ids(&closed), Vec::<String>::new());
    for (id, node_id) in (906..).zip(["d1", "d2", "d3", "d4", "d5", "old"]) {
        let row = serde_json::json!({"type": "Doc", "year": 2025, "_shared_scope": "org"});
        let open = Method::AddNode {
            node_id: node_id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
        };
        assert_ok(&dispatch_on_heap(&local, request(id, "__commons__", None, open)).await);
    }
    // The join keeps what is in both sets, and a join behind an empty set answers without asking
    // the source, so both principals must read the local rows. The remote does not answer `d1`.
    for (id, reader) in [(912, OWNER_A), (913, OTHER_B)] {
        let docs = dispatch_as(&local, id, reader, uql("MATCH (:Doc) |> LIMIT 10")).await;
        assert_ok(&docs);
        assert_eq!(
            sorted_uql_ids(&docs),
            ["d1", "d2", "d3", "d4", "d5", "old"],
            "{reader}"
        );
    }

    let a = dispatch_as(&local, 901, OWNER_A, named_scan_plan()).await;
    assert_ok(&a);
    assert_eq!(
        sorted_ids(&a),
        vec!["d2", "d3", "d4"],
        "local Docs joined with the remote set"
    );
    let b = dispatch_as(&local, 902, OTHER_B, named_scan_plan()).await;
    assert_not_registered_for_caller(&b, "Named ForeignScan");

    let text = || uql(FOREIGN_UQL);
    let a = dispatch_as(&local, 903, OWNER_A, text()).await;
    assert_ok(&a);
    assert_eq!(sorted_uql_ids(&a), vec!["d2", "d3", "d4"]);
    let b = dispatch_as(&local, 904, OTHER_B, text()).await;
    assert_not_registered_for_caller(&b, "UQL FOREIGN marker");
}

/// The column read uses the same owner boundary as UQL and rejects an unmapped
/// column before attempting the registered SQL connection.
#[tokio::test]
async fn foreign_column_read_is_owner_scoped_and_mapping_gated() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let state = multi_tenant_state().await;
    state.write().await.federation_allow = vec!["127.0.0.1:5432".to_string()];
    // Registration through the served method discovers the source's live catalog before it
    // writes anything (MEDULLA-UNIFIED-DATA-PLANE-R038.2.1), and this destination has none, so
    // the owner's entry is recorded in the catalog directly: the test judges the column read,
    // which never dials the destination.
    state
        .read()
        .await
        .foreign_sources()
        .register(
            &carrier_as(OWNER_A),
            "remote_docs".into(),
            medulla_query_types::wire::ForeignSourceSpec::Sql {
                dsn: "postgres://127.0.0.1:5432/records".into(),
                query: "SELECT id, name FROM records".into(),
                id_field: "id".into(),
                score_field: None,
                columns: vec!["name".into()],
            },
            serde_json::from_value(serde_json::json!({
                "max_concurrent": 4, "max_rows": 1_000, "max_wall_ms": 10_000
            }))
            .expect("a source quota"),
            None,
        )
        .expect("record the owner's source");
    let query = || Method::QueryForeignColumns {
        name: "remote_docs".into(),
        columns: vec!["hidden".into()],
        predicates: vec![],
    };
    let owner = dispatch_as(&state, 941, OWNER_A, query()).await;
    assert!(
        owner
            .error
            .as_deref()
            .unwrap_or("")
            .starts_with("INVALID_ARGUMENT"),
        "mapped-column refusal must precede connection: {:?}",
        owner.error
    );
    let other = dispatch_as(&state, 942, OTHER_B, query()).await;
    assert!(other
        .error
        .as_deref()
        .unwrap_or("")
        .starts_with("INVALID_ARGUMENT"));
    let too_many = dispatch_as(
        &state,
        943,
        OWNER_A,
        Method::QueryForeignColumns {
            name: "remote_docs".into(),
            columns: vec!["name".into(); 129],
            predicates: vec![],
        },
    )
    .await;
    assert!(too_many
        .error
        .as_deref()
        .unwrap_or("")
        .starts_with("INVALID_ARGUMENT"));
    let numeric = dispatch_as(
        &state,
        944,
        OWNER_A,
        Method::QueryForeignColumns {
            name: "remote_docs".into(),
            columns: vec!["name".into()],
            predicates: vec![medulla_query_types::wire::ForeignColumnPredicate {
                column: "name".into(),
                comparison: medulla_query_types::wire::ForeignColumnComparison::Eq,
                value: serde_json::json!(42),
            }],
        },
    )
    .await;
    assert!(numeric
        .error
        .as_deref()
        .unwrap_or("")
        .starts_with("INVALID_ARGUMENT"));
}

/// A verified owner receives only projected columns after the local residual;
/// another owner cannot spend this HTTP source or read its mapped values.
#[tokio::test]
async fn foreign_column_http_read_returns_projected_filtered_rows() {
    use std::collections::BTreeMap;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin = format!("http://{}", listener.local_addr().unwrap());
    let body = r#"{"data":[{"ref":"a","name":"Ada","age":19},{"ref":"b","name":"Bea","age":42},{"ref":"c","name":"Cam","age":55}]}"#;
    let server = tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut request = [0; 1024];
        let _ = socket.read(&mut request).await.unwrap();
        let response = format!(
            "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(response.as_bytes()).await.unwrap();
    });
    let state = multi_tenant_state().await;
    // The mock origin is this state's own declared allow-list entry: no other state, and no
    // process environment, admits it.
    state.write().await.federation_allow = vec![origin.clone()];
    register_in(
        &state,
        945,
        OWNER_A,
        medulla_query_types::wire::ForeignSourceSpec::HttpJson {
            url: format!("{origin}/"),
            json_path: "data".into(),
            field_map: medulla_query_types::wire::HttpFieldMap {
                id: "ref".into(),
                score: None,
                columns: BTreeMap::from([
                    ("name".into(), "name".into()),
                    ("age".into(), "age".into()),
                ]),
            },
        },
    )
    .await;
    let query = || Method::QueryForeignColumns {
        name: "remote_docs".into(),
        columns: vec!["name".into()],
        predicates: vec![medulla_query_types::wire::ForeignColumnPredicate {
            column: "age".into(),
            comparison: medulla_query_types::wire::ForeignColumnComparison::Ge,
            value: serde_json::json!(40),
        }],
    };
    let owner = dispatch_as(&state, 946, OWNER_A, query()).await;
    assert_ok(&owner);
    let Some(ResultPayload::Raw(raw)) = owner.result else {
        panic!("foreign column response must be typed MessagePack rows");
    };
    let rows: Vec<medulla_query_types::wire::ForeignColumnRow> =
        rmp_serde::from_slice(&raw).unwrap();
    assert_eq!(
        rows.iter().map(|row| row.id.as_str()).collect::<Vec<_>>(),
        vec!["b", "c"]
    );
    assert_eq!(
        rows[0].columns,
        BTreeMap::from([("name".into(), serde_json::json!("Bea"))])
    );
    assert_eq!(
        rows[1].columns,
        BTreeMap::from([("name".into(), serde_json::json!("Cam"))])
    );
    let other = dispatch_as(&state, 947, OTHER_B, query()).await;
    assert!(other
        .error
        .as_deref()
        .unwrap_or("")
        .starts_with("INVALID_ARGUMENT"));
    tokio::time::timeout(std::time::Duration::from_secs(5), server)
        .await
        .expect("mock HTTP source was not called")
        .unwrap();
}

/// Both principals register the SAME name. Each resolves its OWN spec: A still reaches
/// the remote engine (B's registration did not overwrite A's), and B's query runs B's
/// own unreachable HTTP spec — it fails on the fetch, not on name resolution, and never
/// returns A's rows.
#[tokio::test]
async fn same_name_for_two_principals_resolves_each_owners_own_spec() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (_remote, local) = registered_by_owner_a(910).await;
    let b_spec = medulla_query_types::wire::ForeignSourceSpec::HttpJson {
        url: "http://127.0.0.1:9/eh373-principal-b".into(),
        json_path: "data".into(),
        field_map: medulla_query_types::wire::HttpFieldMap {
            id: "id".into(),
            score: None,
            columns: Default::default(),
        },
    };
    register_in(&local, 911, OTHER_B, b_spec).await;

    let text = || uql(FOREIGN_UQL);
    let a = dispatch_as(&local, 912, OWNER_A, text()).await;
    assert_ok(&a);
    assert_eq!(
        sorted_uql_ids(&a),
        vec!["d2", "d3", "d4"],
        "principal B registering the same name must not overwrite principal A's source"
    );
    let b = dispatch_as(&local, 913, OTHER_B, text()).await;
    let err = b
        .error
        .expect("principal B's own spec points at an unreachable endpoint");
    assert!(
        !err.contains("no foreign source registered") && !err.contains("does not match"),
        "principal B must resolve its OWN registration, got: {err}"
    );
}

/// NL grounding and execution bind the same owner-scoped registry. The local
/// fixture belongs to system, so the foreign-only query needs no hidden local label.
// spec: MEDULLA-FEDERATED-QUERY-R058.4.7.1
#[tokio::test]
async fn nl_query_foreign_leg_is_owner_scoped() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    medulla_h_query_read::nl::set_nl_planner(Arc::new(EchoPlanner));
    let (_remote, local) = registered_by_owner_a(920).await;

    let nl = |text: &str| Method::NlQuery {
        text: text.into(),
        graph: "__commons__".into(),
        history: Vec::new(),
        dialect: Default::default(),
        max_steps: None,
    };
    let a = dispatch_as(
        &local,
        921,
        OWNER_A,
        nl("FOREIGN \"remote_docs\" |> LIMIT 10"),
    )
    .await;
    assert!(
        a.error.is_none(),
        "owner foreign query: {:?}",
        a.error_detail
    );
    assert_eq!(sorted_ids(&a), vec!["d2", "d3", "d4"]);
    let b = dispatch_as(
        &local,
        922,
        OTHER_B,
        nl("FOREIGN \"remote_docs\" |> LIMIT 10"),
    )
    .await;
    // A grounding refusal on every step spends the budget (MEDULLA-FEDERATED-QUERY-R058.4.4).
    assert_eq!(b.error.as_deref(), Some("NL_QUERY_STEPS_EXHAUSTED"));
    assert!(b.result.is_none());
    let detail = b.error_detail.as_deref().expect("grounding refusal detail");
    assert!(detail.contains("NL_SCHEMA_UNKNOWN_SOURCE"), "{detail}");
    assert!(detail.contains("sources: none"), "{detail}");
    assert!(!detail.contains("ACCESS_DENIED"), "{detail}");
    assert!(!detail.contains("does not match graph tenant"), "{detail}");

    #[cfg(feature = "security")]
    {
        // Even an authorized foreign replacement cannot expose system's local schema.
        let hidden = dispatch_as(&local, 923, OWNER_A, nl(FOREIGN_UQL)).await;
        assert_eq!(hidden.error.as_deref(), Some("NL_QUERY_STEPS_EXHAUSTED"));
        assert!(hidden.result.is_none());
        let detail = hidden
            .error_detail
            .as_deref()
            .expect("hidden-label refusal");
        assert!(detail.contains("NL_SCHEMA_UNKNOWN_LABEL"), "{detail}");
        // The one label the caller reads is the contract of its own registered source; the
        // engine's local `Doc` schema is not among them.
        assert!(detail.contains("(labels: MetadataContract)"), "{detail}");
    }
}

/// EH-378: principal B uses principal A's source only through the explicit,
/// engine-provisioned share role, by its qualified name; revoking the role stops use.
/// The granted success is result-cached, so the post-revocation refusal also proves the
/// cache key follows the grant.
// spec: MEDULLA-FEDERATED-QUERY-R013
#[tokio::test]
async fn shared_source_needs_an_explicit_grant() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (_remote, local) = registered_by_owner_a(940).await;
    let qualified =
        medulla_server_ops::api::query_txn::foreign_share::shared_name(OWNER_A, "remote_docs");
    let text = || {
        uql(format!(
            "MATCH (:Doc) |> FOREIGN \"{qualified}\" |> LIMIT 10"
        ))
    };
    let not_found =
        format!("no foreign source registered under name '{qualified}' (registered: [])");
    let assert_refused = |resp: &medulla_protocol_types_result_contract::support_04::Response,
                          stage: &str| {
        let err = resp
            .error_detail
            .as_deref()
            .unwrap_or_else(|| panic!("{stage}: must be refused"));
        assert!(
            err.contains(&not_found),
            "{stage}: exact not-found, got: {err}"
        );
        assert!(!err.contains("ACCESS_DENIED") && !err.contains("does not match graph tenant"));
    };
    let set_other_roles = |roles: Vec<String>| {
        let local = local.clone();
        async move {
            let mut s = local.write().await;
            let mut identity = s.isolation.get_identity(OTHER_B).expect("worker2 exists");
            identity.roles = roles;
            s.isolation
                .try_register_agent(identity)
                .expect("update worker2 roles");
        }
    };
    let original = local
        .read()
        .await
        .isolation
        .get_identity(OTHER_B)
        .expect("worker2 exists")
        .roles;

    assert_refused(&dispatch_as(&local, 941, OTHER_B, text()).await, "no grant");

    let mut granted = original.clone();
    granted.push(
        medulla_server_ops::api::query_txn::foreign_share::share_role(OWNER_A, "remote_docs"),
    );
    set_other_roles(granted).await;
    let used = dispatch_as(&local, 942, OTHER_B, text()).await;
    assert_ok(&used);
    assert_eq!(
        sorted_uql_ids(&used),
        vec!["d2", "d3", "d4"],
        "grantee uses the source"
    );
    let wrong_plain_name = dispatch_as(&local, 944, OTHER_B, uql(FOREIGN_UQL)).await;
    assert_access_denied_for_caller(
        &wrong_plain_name,
        "granted principal using an unqualified source name",
    );

    set_other_roles(original).await;
    assert_refused(
        &dispatch_as(&local, 943, OTHER_B, text()).await,
        "after revoke",
    );
}

/// EH-378 namespace isolation: the RBAC model has no typed resource kinds, so the share
/// resource `foreign-source:<agent>|<name>` would collide with a graph of that exact
/// name (a grant on that graph would convey use of the source). `CreateGraph` must
/// refuse the reserved prefix with a typed error, before any durable commit, even for a
/// System caller.
#[tokio::test]
async fn a_graph_cannot_take_a_reserved_foreign_source_resource_name() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let local = multi_tenant_state().await;
    let reserved =
        medulla_server_ops::api::query_txn::foreign_share::share_resource(OWNER_A, "remote_docs");
    let create = Method::CreateGraph {
        graph_name: reserved.clone(),
        graph_type: GraphType::Global,
    };
    let refused = dispatch_on_heap(&local, request(950, "__commons__", None, create)).await;
    let err = refused
        .error
        .expect("a reserved RBAC-resource name must not become a graph");
    assert!(err == "RESERVED_GRAPH_NAME", "typed refusal, got: {err}");
    assert!(
        !local.read().await.registry.exists(&reserved),
        "nothing was registered"
    );
}

const AUTHORITY_TEMPLATE: &str =
    include_str!("../../../medulla-rdf/tests/fixtures/source_authority_incident.ttl");
const INCIDENT_CLASS: &str = "https://knuckles-team.github.io/ontology/core#Incident";

/// The decoded `SourceCoverage` reply of a served response.
fn coverage_reply(resp: &Response) -> serde_json::Value {
    assert_ok(resp);
    match resp.result.as_ref() {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).expect("a coverage reply"),
        other => panic!("expected a Raw coverage reply, got {other:?}"),
    }
}

fn coverage_request() -> Method {
    Method::SourceCoverage {
        classes: vec![INCIDENT_CLASS.to_string()],
        facets: Vec::new(),
        hop_budget: Some(0),
        needs_current_state: false,
    }
}

/// MEDULLA-SRC-AUTH-R004.6: a source is connected only for the principal that
/// registered it. Principal A registers both sources of the shared authority rows, so A
/// sees the rank-1 source win. Principal B registers neither, so for B every source is
/// `Unconnected` and no verdict names a registered source.
// spec: MEDULLA-SRC-AUTH-R004.6
#[tokio::test]
async fn connected_sources_exclude_another_owners_source() {
    let _env_read_lock = medulla_kernel::crypto::acquire_test_env_read_lock().await;
    let (_remote, remote_addr) = spawn_federation_remote().await;
    let local = multi_tenant_state().await;
    let document = AUTHORITY_TEMPLATE
        .replace("RANK_SERVICENOW", "1")
        .replace("RANK_PAGERDUTY", "2");
    let attach = Method::GraphSchema {
        op: Box::new(medulla_catalog_types::graph_schema::GraphSchemaOp::Attach {
            source_id: "admin:authority-incident".into(),
            shapes_ttl: None,
            ontology_ttl: Some(document),
            if_composed_digest: None,
        }),
    };
    assert_ok(&dispatch_on_heap(&local, request(960, "__commons__", None, attach)).await);
    for (id, name) in [(961, "servicenow-mcp"), (962, "pagerduty-mcp")] {
        let register = Method::RegisterForeignSource {
            name: name.into(),
            source: federation_remote_spec(remote_addr.clone()),
            quota: None,
            acceleration: None,
        };
        assert_ok(&dispatch_as(&local, id, OWNER_A, register).await);
    }

    let a = coverage_reply(&dispatch_as(&local, 963, OWNER_A, coverage_request()).await);
    let covered = a["verdicts"]
        .as_array()
        .expect("verdicts")
        .iter()
        .find(|v| v["verdict"] == "covered" && v["class"] == INCIDENT_CLASS)
        .unwrap_or_else(|| panic!("the owner's own sources cover the class: {a}"));
    assert_eq!(covered["source"], "servicenow-mcp");

    let b_resp = dispatch_as(&local, 964, OTHER_B, coverage_request()).await;
    let b = coverage_reply(&b_resp);
    let text = b.to_string();
    assert!(
        !b["verdicts"]
            .as_array()
            .expect("verdicts")
            .iter()
            .any(|v| v["verdict"] == "covered"),
        "another principal's registration connects nothing: {text}"
    );
    assert!(
        text.contains("unconnected"),
        "the sources are Unconnected for B: {text}"
    );
    assert!(
        !text.contains("registered"),
        "the reply never names a source as registered: {text}"
    );
}
