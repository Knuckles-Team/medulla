// MEDULLA-FEDERATED-QUERY-R708.12: reading, listing and retiring stored queries through the
// served dispatch. A missing name, a name outside the caller's share scope and a retired name
// all answer the same refusal, the list is cursor-paged and bound to its tenant, and a retired
// name keeps its versions but is never served or published again.

use medulla_identity_core_types_relations::segment::ShareScope;
use medulla_protocol_types::protocol::Method;
use medulla_protocol_types_result_contract::support_04::Response;
use medulla_source_types::stored_query::{
    RefreshPolicy, StoredParamType, StoredQuery, StoredQueryLanguage, StoredQueryPage,
    StoredQueryRetireReason, StoredQueryRetired, StoredQueryView,
};

use medulla_served_test_harness::connector_pack_harness::{ok, Served, GRAPH, TENANT};

const CONNECTOR: &str = "stored-query-source";
const STREAM: &str = "paper";
const TEXT: &str = "MATCH (:StoredIncident) WHERE status = $status";
const OTHER: &str = "usr:other-reader";
/// The catalog queries compiled into the engine, in name order. A graph that holds no head of
/// these names lists them beside its own queries (MEDULLA-TYPED-PACKS-R108.17).
const BUILT_IN: [&str; 4] = [
    "catalog.asset_detail",
    "catalog.assets_by_kind",
    "catalog.assets_search",
    "catalog.critical_gaps",
];

fn stored(name: &str, version: u32, share: ShareScope) -> StoredQuery {
    StoredQuery {
        name: name.to_string(),
        version,
        language: StoredQueryLanguage::Uql,
        text: TEXT.to_string(),
        params: [("status".to_string(), StoredParamType::String)].into(),
        materialize: false,
        refresh: RefreshPolicy::OnChange,
        author: String::new(),
        share,
    }
}

async fn put(served: &Served, query: StoredQuery) {
    let key = format!("put-{}-{}", query.name, query.version);
    let response = served
        .call_on(served.graph(), &key, Method::StoredQueryPut { query })
        .await;
    assert!(response.error.is_none(), "StoredQueryPut: {response:?}");
}

/// Register `agent` as a regular identity holding read, and when `writable` write, on the served
/// graph, so a refusal of its requests can only come from the stored-query handler and not from
/// the graph's access check.
async fn admit(served: &Served, agent: &str, writable: bool) {
    use {
        medulla_identity_core_types::acl::AgentIdentity,
        medulla_identity_core_types::acl::AgentRole, medulla_identity_core_types::acl::Grant,
        medulla_identity_core_types::acl::GrantEffect,
        medulla_identity_core_types::acl::RbacAction,
        medulla_identity_core_types::acl::ResourceSelector, medulla_identity_core_types::acl::Role,
    };
    let role = format!("stored-query-{agent}");
    let mut state = served.state().write().await;
    state.isolation.add_role(Role::new(&role));
    let mut actions = vec![RbacAction::Read];
    if writable {
        actions.push(RbacAction::Write);
    }
    for action in actions {
        state.isolation.add_grant(Grant {
            role: role.clone(),
            resource: ResourceSelector::Graph(served.graph().to_string()),
            action,
            effect: GrantEffect::Allow,
        });
    }
    state.isolation.register_agent(AgentIdentity {
        agent_id: agent.to_string(),
        role: AgentRole::Agent,
        teams: Vec::new(),
        roles: vec![role],
    });
}

/// The refusal text with the requested name masked, so refusals of different names compare.
fn masked(response: &Response, name: &str) -> String {
    refusal_text(response).replace(name, "<name>")
}

/// As the reader `OTHER`, who is outside every private share scope.
async fn as_other(served: &Served, method: Method) -> Response {
    served
        .verified_as(OTHER, TENANT, &["kg:read"], method)
        .await
}

fn refusal_text(response: &Response) -> String {
    format!(
        "{} {}",
        response.error.clone().unwrap_or_default(),
        response.error_detail.clone().unwrap_or_default()
    )
}

fn get(name: &str, version: Option<u32>) -> Method {
    Method::StoredQueryGet {
        name: name.to_string(),
        version,
    }
}

fn list(limit: Option<u32>, cursor: Option<String>, include_retired: bool) -> Method {
    Method::StoredQueryList {
        limit,
        cursor,
        author: None,
        include_retired,
    }
}

fn names(page: &StoredQueryPage) -> Vec<&str> {
    page.queries
        .iter()
        .map(|entry| entry.name.as_str())
        .collect()
}

/// The built-in names and the `published` ones, in the name order a list answers.
fn with_built_in<'a>(published: &[&'a str]) -> Vec<&'a str> {
    let mut all: Vec<&str> = BUILT_IN.iter().chain(published).copied().collect();
    all.sort_unstable();
    all
}

// spec: MEDULLA-FEDERATED-QUERY-R708.12
#[tokio::test]
async fn get_and_list_hide_a_private_query_from_another_principal_exactly_like_a_missing_one() {
    let served = Served::provisioned(GRAPH, CONNECTOR, &[(STREAM, "ResearchPaper")]).await;
    admit(&served, OTHER, false).await;
    put(&served, stored("alpha_private", 1, ShareScope::Private)).await;
    put(&served, stored("beta_shared", 1, ShareScope::Tenant)).await;
    put(&served, stored("beta_shared", 2, ShareScope::Tenant)).await;

    // The author reads the latest version as written, and a named version.
    let latest: StoredQueryView = ok(
        "StoredQueryGet latest",
        served
            .verified(TENANT, &["kg:read"], get("beta_shared", None))
            .await,
    );
    assert_eq!((latest.version, latest.text.as_str()), (2, TEXT));
    assert!(
        latest.created_at_ms.is_some(),
        "a put stamps its publication time"
    );
    let first: StoredQueryView = ok(
        "StoredQueryGet v1",
        served
            .verified(TENANT, &["kg:read"], get("beta_shared", Some(1)))
            .await,
    );
    assert_eq!(first.version, 1);

    // Another principal reads the shared one and is refused the private one with the very text a
    // missing name gets.
    let shared: StoredQueryView = ok(
        "StoredQueryGet shared as other",
        as_other(&served, get("beta_shared", None)).await,
    );
    assert_eq!(shared.name, "beta_shared");
    let foreign = refusal_text(&as_other(&served, get("alpha_private", None)).await);
    let missing = refusal_text(&as_other(&served, get("absent_query", None)).await);
    assert!(foreign.contains("STORED_QUERY_NOT_FOUND"), "{foreign}");
    assert_eq!(
        foreign.replace("alpha_private", "<name>"),
        missing.replace("absent_query", "<name>"),
        "a foreign name and a missing name must refuse alike"
    );
    let unpublished = refusal_text(&as_other(&served, get("beta_shared", Some(9))).await);
    assert!(
        unpublished.contains("STORED_QUERY_NOT_FOUND"),
        "{unpublished}"
    );

    // The list shows the other principal only what it may call; the author sees both.
    let other_page: StoredQueryPage = ok(
        "StoredQueryList as other",
        as_other(&served, list(None, None, false)).await,
    );
    assert_eq!(names(&other_page), with_built_in(&["beta_shared"]));
    assert_eq!(other_page.queries[0].latest_version, 2);
    // Every other row is the engine's own, never a principal's.
    assert!(other_page.queries[1..]
        .iter()
        .all(|entry| entry.author == "engine"));
    let author_page: StoredQueryPage = ok(
        "StoredQueryList as author",
        served
            .verified(TENANT, &["kg:read"], list(None, None, false))
            .await,
    );
    assert_eq!(
        names(&author_page),
        with_built_in(&["alpha_private", "beta_shared"])
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R708.12
#[tokio::test]
async fn list_pages_by_cursor_in_name_order_and_refuses_a_foreign_cursor() {
    let served = Served::provisioned(GRAPH, CONNECTOR, &[(STREAM, "ResearchPaper")]).await;
    for name in ["q_a", "q_b", "q_c"] {
        put(&served, stored(name, 1, ShareScope::Tenant)).await;
    }
    let mut seen = Vec::new();
    let mut cursor = None;
    let mut pages = 0;
    loop {
        let page: StoredQueryPage = ok(
            "StoredQueryList page",
            served
                .verified(TENANT, &["kg:read"], list(Some(2), cursor.clone(), false))
                .await,
        );
        seen.extend(page.queries.iter().map(|entry| entry.name.clone()));
        pages += 1;
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => break,
        }
    }
    // The built-in names page with the published ones: seven names, two to a page, none twice.
    assert_eq!(seen, with_built_in(&["q_a", "q_b", "q_c"]));
    assert_eq!(pages, 4);

    // A cursor minted for this tenant does not resume another tenant's listing, and a limit
    // outside its bound is refused. The foreign reader holds the read scope and the graph's
    // read grant, so the handler is what refuses.
    let minted = ok::<StoredQueryPage>(
        "StoredQueryList first page",
        served
            .verified(TENANT, &["kg:read"], list(Some(1), None, false))
            .await,
    )
    .next_cursor
    .expect("more names remain");
    let foreign_reader = "usr:tenant-other-reader";
    admit(&served, foreign_reader, false).await;
    let transplanted = served
        .verified_as(
            foreign_reader,
            "tenant-other",
            &["kg:read"],
            list(None, Some(minted), false),
        )
        .await;
    let text = refusal_text(&transplanted);
    assert!(text.contains("STORED_QUERY_INVALID"), "{text}");
    assert!(
        text.contains("stored query list cursor was not minted for this tenant"),
        "{text}"
    );
    let zero = served
        .verified(TENANT, &["kg:read"], list(Some(0), None, false))
        .await;
    let zero_text = refusal_text(&zero);
    assert!(zero_text.contains("STORED_QUERY_INVALID"), "{zero_text}");
    assert!(zero_text.contains("limit must be 1..=256"), "{zero_text}");
}

// spec: MEDULLA-FEDERATED-QUERY-R708.12
#[tokio::test]
async fn retire_is_a_tombstone_only_the_author_can_write() {
    let served = Served::provisioned(GRAPH, CONNECTOR, &[(STREAM, "ResearchPaper")]).await;
    admit(&served, OTHER, true).await;
    put(&served, stored("old_report", 1, ShareScope::Tenant)).await;
    put(&served, stored("keeper", 1, ShareScope::Tenant)).await;

    // Another principal holding the write scope and the graph's write grant cannot retire it:
    // the handler refuses with the very text a missing name gets, and the refusal changes
    // nothing.
    let retire_as_other = |name: &str| {
        served.verified_as(
            OTHER,
            TENANT,
            &["query:write"],
            Method::StoredQueryRetire {
                name: name.to_string(),
                reason: StoredQueryRetireReason::Superseded,
            },
        )
    };
    let foreign = retire_as_other("old_report").await;
    let absent = retire_as_other("absent_report").await;
    let foreign_text = refusal_text(&foreign);
    assert!(
        foreign_text.contains("STORED_QUERY_NOT_FOUND"),
        "{foreign_text}"
    );
    assert!(foreign_text.contains("no stored query"), "{foreign_text}");
    assert_eq!(
        masked(&foreign, "old_report"),
        masked(&absent, "absent_report"),
        "a foreign name and a missing name must refuse alike"
    );
    let still: StoredQueryView = ok(
        "StoredQueryGet after a foreign retire",
        served
            .verified(TENANT, &["kg:read"], get("old_report", None))
            .await,
    );
    assert_eq!(still.name, "old_report");

    // The author retires it with a typed reason; a second retire answers the same tombstone.
    let retire = |key: &'static str| {
        served.call_on(
            served.graph(),
            key,
            Method::StoredQueryRetire {
                name: "old_report".to_string(),
                reason: StoredQueryRetireReason::Superseded,
            },
        )
    };
    let retired: StoredQueryRetired = ok("StoredQueryRetire", retire("retire-1").await);
    assert!(retired.retired);
    assert_eq!(
        retired.tombstone.reason,
        StoredQueryRetireReason::Superseded
    );
    let again: StoredQueryRetired = ok("StoredQueryRetire again", retire("retire-2").await);
    assert_eq!(again.tombstone, retired.tombstone);

    // The name is no longer served to anyone: not read, not called, not published again, and
    // left out of the list unless retired names are asked for.
    let gone = refusal_text(
        &served
            .verified(TENANT, &["kg:read"], get("old_report", None))
            .await,
    );
    assert!(gone.contains("STORED_QUERY_NOT_FOUND"), "{gone}");
    let call = served
        .verified(
            TENANT,
            &["query:write"],
            Method::StoredQueryCall {
                name: "old_report".to_string(),
                version: None,
                args: [("status".to_string(), serde_json::json!("open"))].into(),
            },
        )
        .await;
    assert!(
        refusal_text(&call).contains("STORED_QUERY_NOT_FOUND"),
        "{call:?}"
    );
    let republish = served
        .call_on(
            served.graph(),
            "put-old-report-2",
            Method::StoredQueryPut {
                query: stored("old_report", 2, ShareScope::Tenant),
            },
        )
        .await;
    assert!(
        refusal_text(&republish).contains("STORED_QUERY_IMMUTABLE"),
        "{republish:?}"
    );
    let live: StoredQueryPage = ok(
        "StoredQueryList live",
        served
            .verified(TENANT, &["kg:read"], list(None, None, false))
            .await,
    );
    assert_eq!(names(&live), with_built_in(&["keeper"]));
    let with_retired: StoredQueryPage = ok(
        "StoredQueryList with retired",
        served
            .verified(TENANT, &["kg:read"], list(None, None, true))
            .await,
    );
    assert_eq!(
        names(&with_retired),
        with_built_in(&["keeper", "old_report"])
    );
    let tombstone = with_retired
        .queries
        .iter()
        .find(|entry| entry.name == "old_report")
        .expect("the retired name is listed")
        .retired
        .as_ref()
        .expect("the retired name carries its tombstone");
    assert_eq!(tombstone.reason, StoredQueryRetireReason::Superseded);
}

// spec: MEDULLA-FEDERATED-QUERY-R708.8, MEDULLA-FEDERATED-QUERY-R708.12
#[tokio::test]
async fn call_refuses_missing_retired_out_of_scope_and_unpublished_names_identically() {
    let served = Served::provisioned(GRAPH, CONNECTOR, &[(STREAM, "ResearchPaper")]).await;
    admit(&served, OTHER, true).await;
    put(&served, stored("alpha_private", 1, ShareScope::Private)).await;
    put(&served, stored("beta_shared", 1, ShareScope::Tenant)).await;
    put(&served, stored("gamma_retired", 1, ShareScope::Tenant)).await;
    let retired = served
        .call_on(
            served.graph(),
            "retire-gamma",
            Method::StoredQueryRetire {
                name: "gamma_retired".to_string(),
                reason: StoredQueryRetireReason::Incorrect,
            },
        )
        .await;
    assert!(retired.error.is_none(), "StoredQueryRetire: {retired:?}");

    // A call can rewrite a materialized result, so it is a `query:write` method.
    let call = |name: &str, version: Option<u32>| {
        served.verified_as(
            OTHER,
            TENANT,
            &["query:write"],
            Method::StoredQueryCall {
                name: name.to_string(),
                version,
                args: [("status".to_string(), serde_json::json!("open"))].into(),
            },
        )
    };
    let missing = call("absent_query", None).await;
    let out_of_scope = call("alpha_private", None).await;
    let retired_name = call("gamma_retired", None).await;
    let unpublished = call("beta_shared", Some(9)).await;

    let reference = masked(&missing, "absent_query");
    assert!(reference.contains("STORED_QUERY_NOT_FOUND"), "{reference}");
    assert!(!reference.contains("ACCESS_DENIED"), "{reference}");
    assert_eq!(masked(&out_of_scope, "alpha_private"), reference);
    assert_eq!(masked(&retired_name, "gamma_retired"), reference);
    assert_eq!(masked(&unpublished, "beta_shared"), reference);
}
