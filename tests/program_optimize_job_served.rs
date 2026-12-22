//! MEDULLA-DECISION-ENGINE-R810.3: a served `ProgramOptimize` job is submitted,
//! claimed and run by the colocated executor over a Redb persistence backend, and
//! publishes its evaluated revision through the governed promotion commit.

#![cfg(all(
    feature = "program-optimization",
    feature = "jobs",
    feature = "redb",
    feature = "security"
))]

use crate::program_job_support;
use crate::test_support;

use medulla_decision_policy_types::decision::held_out::GraderKind;
use medulla_program::ExampleSplit;
use program_job_support::{
    evaluated_journey, foreign_status, program_request, refused_submit, refused_submit_bytes,
};

/// The journey reads the evaluated `ProgramRevision` back from the graph, every row the
/// publication wrote for the agent decodes, and another owner's read of the job is refused.
// spec: MEDULLA-DECISION-ENGINE-R810.3
// spec: MEDULLA-DECISION-ENGINE-R810.5
#[test]
fn program_optimize_job_end_to_end() {
    let driver = medulla_server::spawn_engine_driver(|| {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .enable_all()
            .build()
            .expect("build runtime");
        runtime.block_on(async {
            let directory = tempfile::tempdir().expect("private persistence");
            let state = program_job_support::redb_state_with_foreign_owner(directory.path());
            let journey = evaluated_journey(&state).await;
            assert_eq!(journey.revision["type"], "ProgramRevision");
            assert_eq!(
                journey.revision["revision_ref"],
                journey.revision_ref.as_str()
            );

            // The job wrote the revision for its caller, an ordinary agent: the revision node
            // carries that caller as owner, so the caller reads its own revision back.
            assert_eq!(
                journey.revision["_owner"],
                medulla_test_agent(),
                "the revision node is owned by the agent the job ran for"
            );

            every_published_row_reads_back(&state, &journey.revision_ref).await;

            let foreign = foreign_status(&state, 3_000, &journey.job_id).await;
            assert!(
                foreign.error.is_some(),
                "another owner must not read the job: {foreign:?}"
            );
        });
    })
    .expect("start engine driver");
    medulla_server::join_engine_driver(driver).expect("engine driver failed");
}

/// Every row the publication wrote for the agent decodes through the reader of its type. The rows
/// come from the publication itself, so a type it starts to write fails here until it has an arm.
async fn every_published_row_reads_back(state: &test_support::SharedState, revision_ref: &str) {
    use medulla_result_types::epistemic_node::{Claim, Evidence};

    let core = {
        let guard = state.read().await;
        let entry = guard.registry.get(program_job_support::GRAPH);
        entry.expect("the job's graph").core.clone()
    };
    let snapshot = core.snapshot();
    let mut read = std::collections::BTreeSet::new();
    for id in snapshot.node_properties.keys() {
        let blob = core.get_node_properties(id).expect("a listed row");
        let row = medulla_types::msgpack::decode_property_value(&blob).expect("a property map");
        if row["_owner"] != medulla_test_agent() {
            continue;
        }
        let row_type = row["type"].as_str().expect("a published row has a type");
        match row_type {
            "Claim" => drop(Claim::from_properties(&row).expect("a stamped claim decodes")),
            "Evidence" => {
                drop(Evidence::from_properties(&row).expect("a stamped evidence row decodes"));
            }
            // Read by property: no typed record.
            "Activity" | "KnowledgeBatch" => {}
            // The resolver reads the revision, its candidate and both claims.
            "ProgramRevision" | "ProgramCandidate" => {
                let revision_ref = medulla_modality::OpaqueRef::new(revision_ref.to_string())
                    .expect("a revision reference");
                medulla_server_mutation::mutation_batch::resolve_program_promotion_identity(
                    &core,
                    &revision_ref,
                )
                .expect("the owned revision resolves");
            }
            other => panic!("the publication writes `{other}`: add its reader to this test"),
        }
        read.insert(row_type.to_string());
    }
    assert_eq!(
        read.iter().map(String::as_str).collect::<Vec<_>>(),
        [
            "Activity",
            "Claim",
            "Evidence",
            "KnowledgeBatch",
            "ProgramCandidate",
            "ProgramRevision",
        ],
    );
}

fn medulla_test_agent() -> &'static str {
    crate::common::TEST_AGENT
}

/// Runs `body` on the engine driver over a private Redb state.
fn with_state<F, Fut>(body: F)
where
    F: FnOnce(test_support::SharedState) -> Fut + Send + 'static,
    Fut: std::future::Future<Output = ()>,
{
    let driver = medulla_server::spawn_engine_driver(move || {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_stack_size(medulla_server::ENGINE_WORKER_STACK_BYTES)
            .enable_all()
            .build()
            .expect("build runtime");
        runtime.block_on(async {
            let directory = tempfile::tempdir().expect("private persistence");
            let state = program_job_support::redb_state(directory.path());
            body(state).await;
        });
    })
    .expect("start engine driver");
    medulla_server::join_engine_driver(driver).expect("engine driver failed");
}

/// Each invalid request is refused at submit with its own code, before a job is
/// stored: an optimizer outside the closed list, a budget above a ceiling and a
/// corpus with no test split.
// spec: MEDULLA-DECISION-ENGINE-R810.4
#[test]
fn program_job_refusals() {
    with_state(|state| async move {
        let mut unknown =
            serde_json::to_value(program_request("unknown", Vec::new())).expect("request as json");
        unknown["optimizer"] = "gradient_descent".into();
        let text = refused_submit_bytes(
            &state,
            10,
            rmp_serde::to_vec_named(&unknown).expect("encode request"),
        )
        .await;
        assert!(text.starts_with("PROGRAM_OPTIMIZER_UNKNOWN"), "{text}");

        let mut over_budget = program_request("budget", Vec::new());
        over_budget.budget.max_candidates = medulla_program::MAX_CANDIDATES + 1;
        let text = refused_submit(&state, 20, &over_budget).await;
        assert!(text.starts_with("PROGRAM_BUDGET_EXCEEDED"), "{text}");

        let mut no_test = program_request("no-test", Vec::new());
        no_test
            .corpus
            .examples
            .retain(|example| example.split != ExampleSplit::Test);
        let text = refused_submit(&state, 30, &no_test).await;
        assert!(text.starts_with("PROGRAM_HELDOUT_MISSING"), "{text}");
    });
}

/// A corpus whose whole test split is graded by a model judge cannot decide a
/// promotion: the submit is refused with `EVAL_SET_NOT_INDEPENDENT`, and the
/// empty test split of the same corpus is `PROGRAM_HELDOUT_MISSING`. No job and
/// no evaluated revision is staged by either.
// spec: MEDULLA-DECISION-ENGINE-R804.4
#[test]
fn judge_only_test_split_refuses() {
    with_state(|state| async move {
        let mut judged = program_request("judge-only", Vec::new());
        for example in &mut judged.corpus.examples {
            if example.split == ExampleSplit::Test {
                example.grader_kind = GraderKind::ModelJudge;
            }
        }
        let text = refused_submit(&state, 10, &judged).await;
        assert!(text.starts_with("EVAL_SET_NOT_INDEPENDENT"), "{text}");

        judged
            .corpus
            .examples
            .retain(|example| example.split != ExampleSplit::Test);
        let text = refused_submit(&state, 20, &judged).await;
        assert!(text.starts_with("PROGRAM_HELDOUT_MISSING"), "{text}");

        // The refusal staged nothing: no champion exists for the program.
        assert!(program_job_support::champion_target(&state).await.is_none());
    });
}
