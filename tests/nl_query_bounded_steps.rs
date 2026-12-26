//! Bounded NL planning through the served dispatch chain
//! (MEDULLA-FEDERATED-QUERY-R058.8): a follow-up question with earlier turns is
//! rewritten to one standalone question before planning, and the rewrite is
//! disclosed by `NlQueryPlan`; without history the question plans unchanged.
#![cfg(all(feature = "server", feature = "security", feature = "nl-query"))]

use crate::common;
use crate::test_support;

use std::sync::Arc;

use medulla_protocol_contracts::support_04::{Response, ResultPayload};
use medulla_protocol_types::protocol::Method;
use medulla_query_types::nl_query::{NlDialect, NlQueryExplainResult, NlQueryPlanResult, NlTurn};
use medulla_query_types::wire::UqlResult;

const SECRET: &str = "nl-query-bounded-steps-secret";
const GRAPH: &str = "__commons__";

/// Resolves "them" against the earlier turn when asked to rewrite; otherwise
/// echoes the question back as the UQL to plan.
struct ScriptedPlanner;

impl medulla_nlq::nl::NlPlanner for ScriptedPlanner {
    fn id(&self) -> String {
        "scripted".to_string()
    }

    fn revision(&self) -> String {
        "1".to_string()
    }

    fn plan(&self, nl: &str, schema_hint: &str) -> Result<String, String> {
        if schema_hint.starts_with("Rewrite the question") {
            assert!(
                schema_hint.contains("Which documents exist?"),
                "{schema_hint}"
            );
            assert_eq!(nl, "show two of them");
            return Ok("MATCH (:Doc) |> LIMIT 2".to_string());
        }
        // A first answer that does not parse; the corrected one only after the
        // engine sent the typed refusal back (MEDULLA-FEDERATED-QUERY-R058.4.1).
        if nl == "two documents, corrected" {
            return Ok(if schema_hint.contains("A previous answer was refused") {
                "MATCH (:Doc) |> LIMIT 2".to_string()
            } else {
                "MATCH (:Doc".to_string()
            });
        }
        Ok(nl.to_string())
    }
}

fn state() -> test_support::SharedState {
    common::configure_authority();
    test_support::durable_state(SECRET, common::current_isolation())
}

async fn plan(
    state: &test_support::SharedState,
    id: u64,
    text: &str,
    history: Vec<NlTurn>,
) -> Response {
    let method = Method::NlQueryPlan {
        text: text.into(),
        graph: GRAPH.into(),
        history,
    };
    test_support::dispatch(state, test_support::request(SECRET, id, GRAPH, method)).await
}

fn plan_body(resp: &Response) -> NlQueryPlanResult {
    match &resp.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
        other => panic!("expected Raw plan result, got {other:?} / {:?}", resp.error),
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R058.8
#[tokio::test]
async fn follow_up_is_rewritten_and_disclosed() {
    medulla_handler_query_read::nl::set_nl_planner(Arc::new(ScriptedPlanner));
    let state = state();

    let history = vec![NlTurn {
        question: "Which documents exist?".into(),
        answer_summary: Some("Three documents.".into()),
    }];
    let rewritten = plan(&state, 1, "show two of them", history).await;
    let body = plan_body(&rewritten);
    assert_eq!(
        body.rewritten_question.as_deref(),
        Some("MATCH (:Doc) |> LIMIT 2")
    );
    assert_eq!(body.uql, "MATCH (:Doc) |> LIMIT 2");

    let plain = plan(&state, 2, "MATCH (:Doc) |> LIMIT 1", Vec::new()).await;
    let body = plan_body(&plain);
    assert_eq!(body.rewritten_question, None);
    assert_eq!(body.uql, "MATCH (:Doc) |> LIMIT 1");

    let too_many = vec![
        NlTurn {
            question: "q".into(),
            answer_summary: None,
        };
        5
    ];
    let refused = plan(&state, 3, "show two of them", too_many).await;
    let error = format!("{:?} {:?}", refused.error, refused.error_detail);
    assert!(error.contains("INVALID_ARGUMENT"), "{error}");
    assert!(error.contains("max_history_turns"), "{error}");
}

async fn nl_with_steps(
    state: &test_support::SharedState,
    id: u64,
    text: &str,
    max_steps: Option<u32>,
) -> Response {
    let method = Method::NlQuery {
        text: text.into(),
        graph: GRAPH.into(),
        history: Vec::new(),
        dialect: NlDialect::Auto,
        max_steps,
    };
    test_support::dispatch(state, test_support::request(SECRET, id, GRAPH, method)).await
}

fn refusal(resp: &Response) -> String {
    format!("{:?} {:?}", resp.error, resp.error_detail)
}

// proves R058.4: Natural-language planning context, dialect choice and bounded steps
// spec: MEDULLA-FEDERATED-QUERY-R058.4
// spec: MEDULLA-FEDERATED-QUERY-R058.4.2
// spec: MEDULLA-FEDERATED-QUERY-R058.4.1
#[tokio::test]
async fn second_step_corrects_parse_error() {
    medulla_handler_query_read::nl::set_nl_planner(Arc::new(ScriptedPlanner));
    let state = state();
    for (i, node) in ["d1", "d2", "d3"].iter().enumerate() {
        let added = test_support::dispatch(
            &state,
            test_support::commons_request(
                SECRET,
                10 + i as u64,
                Method::AddNode {
                    node_id: (*node).to_string(),
                    properties_msgpack: test_support::json_bytes(
                        serde_json::json!({"type": "Doc", "year": 2000 + i}),
                    ),
                },
            ),
        )
        .await;
        assert!(added.error.is_none(), "{:?}", added.error);
    }

    // The default budget (3) lets the second step correct the parse error; the
    // rows equal a direct `Uql` call of the corrected text.
    let corrected = nl_with_steps(&state, 20, "two documents, corrected", None).await;
    let nl_rows: Vec<(String, Option<f32>)> = match &corrected.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
        other => panic!("expected Raw rows, got {other:?} / {:?}", corrected.error),
    };
    let direct = test_support::dispatch(
        &state,
        test_support::commons_request(
            SECRET,
            21,
            Method::Uql {
                text: "MATCH (:Doc) |> LIMIT 2".into(),
                params: Default::default(),
                prepare: false,
                foreign_executions: Default::default(),
                budget: None,
            },
        ),
    )
    .await;
    let UqlResult::Rows { rows, .. } = (match direct.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice::<UqlResult>(&bytes).unwrap(),
        other => panic!("expected Raw UQL result, got {other:?}"),
    }) else {
        panic!("expected rows");
    };
    assert_eq!(nl_rows.len(), 2);
    assert_eq!(
        nl_rows.iter().map(|r| r.0.clone()).collect::<Vec<_>>(),
        rows.iter().map(|r| r.id.clone()).collect::<Vec<_>>()
    );

    // Two steps are enough, one is not: the budget is the request's `max_steps`.
    let two = nl_with_steps(&state, 22, "two documents, corrected", Some(2)).await;
    assert!(two.error.is_none(), "{}", refusal(&two));
    let one = nl_with_steps(&state, 23, "two documents, corrected", Some(1)).await;
    let text = refusal(&one);
    assert!(text.contains("NL_QUERY_STEPS_EXHAUSTED"), "{text}");
    assert!(text.contains("step 1"), "{text}");
    assert!(one.result.is_none(), "an exhausted budget returns no rows");

    // Outside 1..=4 the request is refused before any planning.
    for (id, bad) in [(24u64, 0u32), (25, 5)] {
        let refused = nl_with_steps(&state, id, "two documents, corrected", Some(bad)).await;
        let text = refusal(&refused);
        assert!(text.contains("NL_STEPS_INVALID"), "{text}");
        assert!(refused.result.is_none());
    }
}

/// Answers the question text as the UQL, so each case chooses its candidate.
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

// spec: MEDULLA-FEDERATED-QUERY-R058.4.4
// Each case runs in its own process (nextest), so this test owns the planner slot:
// the unconfigured case runs first, then one planner is injected for the others.
#[tokio::test]
async fn refusals_return_code_and_no_rows() {
    let state = state();

    let unconfigured = nl_with_steps(&state, 30, "MATCH (:Doc) |> LIMIT 1", None).await;
    let text = refusal(&unconfigured);
    assert!(text.contains("NL_PLANNER_UNCONFIGURED"), "{text}");
    assert!(text.contains("MEDULLA_NL_ENDPOINT"), "{text}");
    assert!(unconfigured.result.is_none(), "{text}");

    medulla_handler_query_read::nl::set_nl_planner(Arc::new(EchoPlanner));

    // Every step refused and the budget spent: the code and every step's text.
    let exhausted = nl_with_steps(&state, 31, "MATCH (:Doc", Some(2)).await;
    let text = refusal(&exhausted);
    assert!(text.contains("NL_QUERY_STEPS_EXHAUSTED"), "{text}");
    assert!(text.contains("step 1") && text.contains("step 2"), "{text}");
    assert!(exhausted.result.is_none(), "{text}");

    // A mutation-shaped candidate is refused at once, before the budget runs out.
    for candidate in ["CREATE (:Doc)", "MATCH (:Doc) |> SET year = 1900"] {
        let refused = nl_with_steps(&state, 32, candidate, Some(4)).await;
        let text = refusal(&refused);
        assert!(text.contains("NL_MUTATION_REFUSED"), "{text}");
        assert!(!text.contains("step 2"), "{text}");
        assert!(refused.result.is_none(), "{text}");
    }
}

async fn add_doc(state: &test_support::SharedState, id: u64, node: &str, label: &str) {
    let added = test_support::dispatch(
        state,
        test_support::commons_request(
            SECRET,
            id,
            Method::AddNode {
                node_id: node.to_string(),
                properties_msgpack: test_support::json_bytes(
                    serde_json::json!({"type": label, "year": 2000}),
                ),
            },
        ),
    )
    .await;
    assert!(added.error.is_none(), "{:?}", added.error);
}

async fn explain(state: &test_support::SharedState, id: u64, text: &str) -> NlQueryExplainResult {
    let method = Method::NlQueryExplain {
        text: text.into(),
        graph: GRAPH.into(),
        history: Vec::new(),
    };
    let resp =
        test_support::dispatch(state, test_support::request(SECRET, id, GRAPH, method)).await;
    match &resp.result {
        Some(ResultPayload::Raw(bytes)) => rmp_serde::from_slice(bytes).unwrap(),
        other => panic!(
            "expected Raw explain result, got {other:?} / {}",
            refusal(&resp)
        ),
    }
}

// proves R058.4.5: NL planning context: evidence
// spec: MEDULLA-FEDERATED-QUERY-R058.4.5
#[tokio::test]
async fn served_response_carries_steps_and_digest() {
    medulla_handler_query_read::nl::set_nl_planner(Arc::new(ScriptedPlanner));
    let state = state();
    add_doc(&state, 40, "d1", "Doc").await;

    // Step 1 is refused (does not parse), step 2 is the accepted correction.
    let first = explain(&state, 41, "two documents, corrected").await;
    assert_eq!(first.steps.len(), 2, "{:?}", first.steps);
    assert_eq!(first.steps[0].dialect, "uql");
    assert_eq!(first.steps[0].query_text, "MATCH (:Doc");
    assert_ne!(first.steps[0].outcome, "accepted");
    assert_eq!(first.steps[1].dialect, "uql");
    assert_eq!(first.steps[1].query_text, "MATCH (:Doc) |> LIMIT 2");
    assert_eq!(first.steps[1].outcome, "accepted");
    assert_eq!(first.uql, first.steps[1].query_text);

    // The digest is 64 lowercase hex characters (the `Digest256` text form), the planner
    // identity and revision are the planner's own.
    let hex = first.context_digest.to_hex();
    assert_eq!(hex.len(), 64);
    assert!(hex
        .chars()
        .all(|c| c.is_ascii_digit() || ('a'..='f').contains(&c)));
    assert_eq!(first.planner_id, "scripted");
    assert_eq!(first.planner_revision, "1");

    // The same schema gives the same digest; a new label changes it.
    let again = explain(&state, 42, "MATCH (:Doc) |> LIMIT 1").await;
    assert_eq!(again.context_digest, first.context_digest);
    assert_eq!(again.steps.len(), 1);
    assert_eq!(again.steps[0].outcome, "accepted");
    add_doc(&state, 43, "p1", "Person").await;
    let changed = explain(&state, 44, "MATCH (:Doc) |> LIMIT 1").await;
    assert_ne!(changed.context_digest, first.context_digest);
}

/// Records every schema hint the engine hands it. The first call of the probe
/// question writes a new label through the served path, then answers text that does
/// not parse, so the second step runs after the graph changed.
struct ProbePlanner {
    state: test_support::SharedState,
    handle: tokio::runtime::Handle,
    hints: std::sync::Mutex<Vec<String>>,
}

impl medulla_nlq::nl::NlPlanner for ProbePlanner {
    fn id(&self) -> String {
        "probe".to_string()
    }

    fn revision(&self) -> String {
        "1".to_string()
    }

    fn plan(&self, nl: &str, schema_hint: &str) -> Result<String, String> {
        let mut hints = self.hints.lock().unwrap();
        hints.push(schema_hint.to_string());
        if hints.len() == 1 {
            let state = self.state.clone();
            tokio::task::block_in_place(|| {
                self.handle.block_on(add_doc(&state, 60, "p1", "Person"))
            });
            return Ok("MATCH (:Doc".to_string());
        }
        Ok(nl.replace("probe doc person ledger_entries, ", ""))
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R058.4.3
#[test]
fn one_schema_read_per_request() {
    // The planner blocks inside the request (`block_in_place`), which needs a multi-thread
    // runtime, and a served request nests deeper than the default 2 MiB stack: the journey runs
    // on the engine driver thread with the engine's worker stack, as the served engine does.
    let driver = medulla_server::spawn_engine_driver(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .enable_all()
            .build()
            .expect("build runtime");
        runtime.block_on(one_schema_read_per_request_body());
    })
    .expect("start engine driver");
    medulla_server::join_engine_driver(driver).expect("engine driver failed");
}

async fn one_schema_read_per_request_body() {
    let state = state();
    add_doc(&state, 50, "d1", "Doc").await;
    let created = test_support::dispatch(
        &state,
        test_support::commons_request(
            SECRET,
            51,
            Method::Sql {
                query: "CREATE TABLE ledger_entries (id TEXT, amount TEXT)".into(),
                params_msgpack: Vec::new(),
            },
        ),
    )
    .await;
    assert!(created.error.is_none(), "{}", refusal(&created));
    let planner = Arc::new(ProbePlanner {
        state: state.clone(),
        handle: tokio::runtime::Handle::current(),
        hints: std::sync::Mutex::new(Vec::new()),
    });
    medulla_handler_query_read::nl::set_nl_planner(planner.clone());

    // Step 1 is refused after the planner changed the graph; step 2 still sees the
    // schema read at the start of the request: one read, shared by every step.
    let text = "probe doc person ledger_entries, MATCH (:Doc) |> LIMIT 1";
    let first = explain(&state, 52, text).await;
    assert_eq!(first.steps.len(), 2, "{:?}", first.steps);
    let hints = planner.hints.lock().unwrap().clone();
    assert_eq!(hints.len(), 2, "{hints:?}");
    assert!(hints[0].contains("Doc"), "{}", hints[0]);
    assert!(
        hints[0].contains("ledger_entries"),
        "the caller's catalog tables are in the context: {}",
        hints[0]
    );
    assert!(!hints[0].contains("Person"), "{}", hints[0]);
    assert!(
        !hints[1].contains("Person"),
        "the second step must not re-read the schema: {}",
        hints[1]
    );

    // A new request reads again and now sees the label written during the first.
    let second = explain(&state, 53, text).await;
    let hints = planner.hints.lock().unwrap().clone();
    assert!(hints[2].contains("Person"), "{}", hints[2]);
    assert_ne!(second.context_digest, first.context_digest);
}
