//! The connector catalog read with SQL: what a statement answers, for whom, and what it does not
//! show (MEDULLA-TYPED-PACKS-R106.17).

use medulla_catalog_types::connector_pack::PackEntryKind;
use medulla_protocol_contracts::support_01::QueryResult;
use medulla_protocol_types::protocol::Method;
use serde_json::{json, Value};

use super::contract::ontology;
use super::templates::prompt;
use medulla_handler_admin_test_harness::connector_pack_served::{
    bind, build_pack, head_of, imported, ok, refused, skill, tool, Content, Served, ADMIN, TENANT,
};
use medulla_protocol_contracts::support_04::Response;

const CLASS: &str = "ex:Order a owl:Class ; rdfs:subClassOf kg:Agreement .\n";

fn sql(query: &str) -> Method {
    Method::Sql {
        query: query.to_string(),
        params_msgpack: Vec::new(),
    }
}

fn rows(answer: Response) -> Vec<Value> {
    let answer: QueryResult = ok("Sql", answer);
    let row = |row: &Vec<u8>| {
        let cells: Vec<Value> = rmp_serde::from_slice(row).unwrap();
        answer.columns.iter().cloned().zip(cells).collect()
    };
    answer.rows.iter().map(row).collect()
}

pub(super) async fn read(served: &Served, key: &str, query: &str) -> Vec<Value> {
    rows(served.call(key, sql(query)).await)
}

/// A tool whose body names its schema, as the body of every published pack does.
fn whole_tool(connector: &str, name: &str) -> Content {
    let mut tool = tool(connector, name, "Does one thing.");
    let schema: Value = serde_json::from_slice(tool.input_schema.as_ref().unwrap()).unwrap();
    let body = json!({"description": "Does one thing.", "input_schema": schema, "name": name});
    tool.body = serde_json::to_vec(&body).unwrap();
    tool
}

fn develop(connector: &str) -> Content {
    let mut develop = skill(connector, &format!("{connector}-how"), &[]);
    develop.body = format!(
        "---\nname: {connector}-how\ndescription: d\ndomain: development\ntags: [a, b]\n---\n# H\n"
    )
    .into_bytes();
    develop
}

// spec: MEDULLA-TYPED-PACKS-R106.17
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_catalog_answers_sql() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let (shown, hidden) = ("sql-shown", "sql-hidden");
    bind(&served, shown, ADMIN).await;
    bind(&served, hidden, ADMIN).await;
    let parts = [
        whole_tool(shown, "list"),
        whole_tool(shown, "remove"),
        develop(shown),
        prompt(shown, "clerk", &["list", "remove", "gone"]),
        prompt(shown, "alone", &["gone"]),
    ];
    let first = imported(&served, &build_pack(shown, &parts), None).await;
    // A pack with a schema is not shown before the schema is there.
    let waiting = [
        whole_tool(hidden, "secret"),
        develop(hidden),
        prompt(hidden, "clerk", &["secret"]),
        ontology(hidden, CLASS),
    ];
    imported(&served, &build_pack(hidden, &waiting), None).await;

    let found = read(
        &served,
        "sql:connectors",
        "SELECT connector, ready, tools, prompts, skills FROM connectors ORDER BY connector",
    );
    assert_eq!(
        found.await,
        [
            json!({"connector": hidden, "ready": false, "tools": null, "prompts": null, "skills": null}),
            json!({"connector": shown, "ready": true, "tools": 2, "prompts": 2, "skills": 1}),
        ]
    );
    let found = read(
        &served,
        "sql:tools",
        "SELECT connector, name, input_schema FROM connector_tools ORDER BY name",
    );
    let found = found.await;
    assert_eq!(found.len(), 2, "{found:?}");
    assert_eq!(
        (&found[0]["connector"], &found[1]["name"]),
        (&json!(shown), &json!("remove"))
    );
    let schema = found[0]["input_schema"].to_string();
    assert!(
        schema.contains("properties") && schema.contains("string"),
        "{schema}"
    );
    let found = read(
        &served,
        "sql:join",
        "SELECT a.goal, t.name, t.read_only FROM agent_templates a \
         JOIN agent_template_tools u ON u.template_id = a.template_id \
         JOIN connector_tools t ON t.component_id = u.component_id \
         WHERE a.connector = 'sql-shown' ORDER BY t.name",
    );
    let row = |name: &str| json!({"goal": "Every order is right", "name": name, "read_only": true});
    assert_eq!(found.await, [row("list"), row("remove")]);
    let found = read(
        &served,
        "sql:reason",
        "SELECT template_id, startable, reason FROM agent_templates ORDER BY template_id",
    );
    let found = found.await;
    assert_eq!(
        found.len(),
        2,
        "the template of a hidden pack is hidden: {found:?}"
    );
    assert_eq!(found[0]["template_id"], json!("sql-shown/alone"));
    assert_eq!(
        (&found[0]["startable"], &found[0]["reason"]),
        (&json!(false), &json!("no_tool"))
    );
    let development = "SELECT connector, name FROM connector_skills WHERE domain = 'development'";
    let found = read(&served, "sql:domain", development).await;
    assert_eq!(
        found,
        [json!({"connector": shown, "name": "sql-shown-how"})]
    );

    // The next statement reads the next state.
    let more = [whole_tool(shown, "list"), whole_tool(shown, "new")];
    let more: Vec<Content> = more.into_iter().chain(parts[2..].iter().cloned()).collect();
    imported(&served, &build_pack(shown, &more), Some(head_of(&first))).await;
    let names = "SELECT name FROM connector_tools WHERE connector = 'sql-shown' ORDER BY name";
    let found = read(&served, "sql:again", names).await;
    assert_eq!(found, [json!({"name": "list"}), json!({"name": "new"})]);
    assert!(parts
        .iter()
        .all(|part| part.kind != PackEntryKind::Ontology));
}

/// The relations are the caller's tenant's, need the right of the component reads, and their
/// names are taken.
// spec: MEDULLA-TYPED-PACKS-R106.17
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_catalog_relations_keep_the_rights() {
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let name = "sql-rights";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(name, &[whole_tool(name, "list")]);
    imported(&served, &pack, None).await;

    let count = "SELECT count(*) AS n FROM connector_tools";
    assert_eq!(read(&served, "rights:own", count).await, [json!({"n": 1})]);
    let action = "query:sql";
    for (at, relation) in ["connector_tools", "connectors", "agent_templates"]
        .iter()
        .enumerate()
    {
        let query = format!("SELECT count(*) AS n FROM {relation}");
        let key = format!("rights:none:{at}");
        let denied = refused(
            "Sql",
            served.call_as(ADMIN, &[action], &key, sql(&query)).await,
        );
        assert_eq!(denied, "ACCESS_DENIED");
    }
    // The plan is refused as the statement is, though it shows no row.
    let plan = "EXPLAIN SELECT name FROM connector_tools WHERE connector = 'sql-rights'";
    let scopes = [action];
    let answer = served.call_as(ADMIN, &scopes, "rights:plan", sql(plan));
    assert_eq!(refused("Sql", answer.await), "ACCESS_DENIED");
    // Without the right every other statement is answered as before.
    let select = sql("SELECT 1 AS n");
    let one = served.call_as(ADMIN, &[action], "rights:one", select).await;
    assert_eq!(rows(one), [json!({"n": 1})]);
    assert_ne!(TENANT, "tenant-other");
    let other = served.call_verified_as_tenant("tenant-other", &["*"], sql(count));
    assert_eq!(rows(other.await), [json!({"n": 0})]);
}

/// A table that took the name of a relation of the engine before it was one fails no statement:
/// the relation has the name, and the table can be renamed or dropped.
// spec: MEDULLA-TYPED-PACKS-R106.17
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_table_under_the_name_of_a_relation_can_go() {
    use medulla_server_auth::sql_catalog_acl::plant_owned_table;
    use medulla_server_request_context::carrier::CarrierAuthority;
    use medulla_server_request_identity::authority_context::VerifiedRequestContext;
    let served = Served::new();
    let _env = served.with_graph_persistence().await;
    let name = "sql-names";
    bind(&served, name, ADMIN).await;
    let pack = build_pack(name, &[whole_tool(name, "list")]);
    imported(&served, &pack, None).await;
    let owner = VerifiedRequestContext::verified_for_test_with_scopes(ADMIN, TENANT, &["*"]);
    let owner = CarrierAuthority::from_verified(&owner).unwrap();
    for planted in ["connectors", "agent_templates", "nodes"] {
        plant_owned_table(&owner, served.dir.path(), planted).unwrap();
    }

    let one = read(&served, "names:one", "SELECT 1 AS n").await;
    assert_eq!(one, [json!({"n": 1})]);
    let relation = "SELECT connector FROM connectors";
    let found = read(&served, "names:relation", relation).await;
    assert_eq!(found, [json!({"connector": name})]);

    for (at, statement) in [
        "ALTER TABLE connectors RENAME TO my_connectors",
        "DROP TABLE agent_templates",
        "DROP TABLE nodes",
    ]
    .iter()
    .enumerate()
    {
        let answer = served.call(&format!("names:go:{at}"), sql(statement)).await;
        assert!(answer.error.is_none(), "{statement}: {:?}", answer.error);
    }
    let mine = "SELECT count(*) AS n FROM my_connectors";
    let found = read(&served, "names:mine", mine).await;
    assert_eq!(found, [json!({"n": 0})]);
    let again = served.call("names:again", sql("CREATE TABLE connectors (id TEXT)"));
    assert!(again.await.error.is_some());
}
