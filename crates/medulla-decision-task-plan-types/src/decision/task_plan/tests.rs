use super::*;

fn index(proposal: &TaskPlanProposal) -> Result<BTreeMap<String, TaskPlanTask>, String> {
    super::index(proposal, &PlanLimits::default())
}

fn task(id: &str, deps: &[&str]) -> TaskPlanTask {
    TaskPlanTask {
        task_id: id.into(),
        prompt: format!("Analyze {id} with cited evidence"),
        depends_on: BoundedVec::new(deps.iter().map(|s| s.to_string()).collect()).unwrap(),
        call: None,
        aggregation: None,
        assignee: None,
        branch: None,
        join: None,
        decision: None,
        approval: None,
        duration_ms: None,
        priority_weight: None,
        reasoning: None,
        agent: None,
        changes: None,
        foreach: None,
    }
}

fn proposal() -> TaskPlanProposal {
    TaskPlanProposal {
        tasks: BoundedVec::new(vec![
            task("join", &["c", "a"]),
            task("c", &["b"]),
            task("b", &[]),
            task("a", &[]),
        ])
        .unwrap(),
        output_task_id: "join".into(),
        max_concurrency: 2,
        max_steps: 4,
        final_artifact: None,
    }
}

// spec: MEDULLA-DECISION-ENGINE-R134
// spec: MEDULLA-DECISION-ENGINE-R134.111.1
#[test]
fn task_plan_round_trips() {
    let plan = plan_explicit_tasks(&proposal()).unwrap();
    let value = serde_json::to_value(&plan).unwrap();
    assert_eq!(
        serde_json::from_value::<TaskPlan>(value.clone()).unwrap(),
        plan
    );
    let mut unknown = value;
    unknown["authorize"] = serde_json::json!(true);
    assert!(serde_json::from_value::<TaskPlan>(unknown).is_err());
    let mut value = serde_json::to_value(proposal()).unwrap();
    value["tasks"][0]["model"] = serde_json::json!("untrusted");
    assert!(serde_json::from_value::<TaskPlanProposal>(value).is_err());
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.2
#[test]
fn plan_respects_dependencies() {
    let original = proposal();
    let plan = plan_explicit_tasks(&original).unwrap();
    assert_eq!(
        plan.tasks
            .iter()
            .map(|t| t.task_id.as_str())
            .collect::<Vec<_>>(),
        ["a", "b", "c", "join"]
    );
    assert_eq!(plan.tasks.as_slice()[2].depends_on.as_slice(), ["b"]);
    assert_eq!(plan.tasks.as_slice()[3].depends_on.as_slice(), ["a", "c"]);
    assert_eq!(
        (plan.total_tasks, plan.max_steps, plan.max_concurrency),
        (4, 4, 2)
    );
    let mut reordered = original.clone();
    reordered.tasks = BoundedVec::new(original.tasks.iter().cloned().rev().collect()).unwrap();
    let other = plan_explicit_tasks(&reordered).unwrap();
    assert_eq!(plan.plan_digest, other.plan_digest);
    assert_ne!(plan.input_digest, other.input_digest);
    let mut changed = original.clone();
    let mut tasks = changed.tasks.as_slice().to_vec();
    tasks[0].prompt.push('!');
    changed.tasks = BoundedVec::new(tasks).unwrap();
    assert_ne!(
        plan.plan_digest,
        plan_explicit_tasks(&changed).unwrap().plan_digest
    );
}

fn refuses(mutator: impl FnOnce(&mut TaskPlanProposal), reason: &str) {
    let mut input = proposal();
    mutator(&mut input);
    assert!(plan_explicit_tasks(&input).unwrap_err().starts_with(reason));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.4
#[test]
fn invalid_graphs_refuse() {
    refuses(|p| p.tasks = BoundedVec::default(), "EMPTY_PLAN");
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("a", &[]), task("a", &[])]).unwrap(),
        "DUPLICATE_TASK_ID",
    );
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("bad id", &[])]).unwrap(),
        "INVALID_TASK_ID",
    );
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("a", &["missing"])]).unwrap(),
        "MISSING_DEPENDENCY",
    );
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("a", &["a"])]).unwrap(),
        "PLAN_CYCLE",
    );
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("a", &["b"]), task("b", &["a"])]).unwrap(),
        "PLAN_CYCLE",
    );
    refuses(
        |p| p.tasks = BoundedVec::new(vec![task("a", &["b", "b"]), task("b", &[])]).unwrap(),
        "DUPLICATE_DEPENDENCY",
    );
    refuses(
        |p| p.output_task_id = "missing".into(),
        "INVALID_OUTPUT_TASK",
    );
    refuses(|p| p.output_task_id = "c".into(), "DISCONNECTED_OUTPUT");
}

/// The default bound of one prompt.
const PROMPT: usize = 1_048_576;

// spec: MEDULLA-DECISION-ENGINE-R134.111.4
#[test]
fn work_and_text_bounds_refuse() {
    for value in [0, 3, 1_001] {
        refuses(|p| p.max_steps = value, "PLAN_BOUNDS");
    }
    for value in [0, 5, 257] {
        refuses(|p| p.max_concurrency = value, "PLAN_BOUNDS");
    }
    for prompt in [" ".into(), "x".repeat(PROMPT + 1)] {
        refuses(
            |p| {
                p.tasks = BoundedVec::new(vec![TaskPlanTask {
                    prompt,
                    ..task("join", &[])
                }])
                .unwrap()
            },
            "PLAN_TEXT_BOUNDS",
        );
    }
    let mut input = proposal();
    input.tasks = BoundedVec::new(
        (0..5)
            .map(|i| TaskPlanTask {
                prompt: "x".repeat(PROMPT),
                ..task(&format!("t{i}"), &[])
            })
            .collect(),
    )
    .unwrap();
    input.max_steps = 5;
    assert!(plan_explicit_tasks(&input)
        .unwrap_err()
        .starts_with("PLAN_TEXT_BOUNDS"));
    let input = TaskPlanProposal {
        tasks: BoundedVec::new(
            (0..64)
                .map(|i| task(&format!("t{i:02}"), if i == 0 { &[] } else { &["t00"] }))
                .collect(),
        )
        .unwrap(),
        output_task_id: "t63".into(),
        max_concurrency: 8,
        max_steps: 64,
        final_artifact: None,
    };
    // All tasks are bounded, but most do not feed the output sink.
    assert!(plan_explicit_tasks(&input)
        .unwrap_err()
        .starts_with("DISCONNECTED_OUTPUT"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.2
#[test]
fn maximum_bounded_chain_is_valid() {
    let tasks = (0..64)
        .map(|i| TaskPlanTask {
            task_id: format!("t{i:02}"),
            prompt: "Bounded work".to_string(),
            depends_on: BoundedVec::new(if i == 0 {
                vec![]
            } else {
                vec![format!("t{:02}", i - 1)]
            })
            .unwrap(),
            call: None,
            aggregation: None,
            assignee: None,
            branch: None,
            join: None,
            decision: None,
            approval: None,
            duration_ms: None,
            priority_weight: None,
            reasoning: None,
            agent: None,
            changes: None,
            foreach: None,
        })
        .collect();
    let input = TaskPlanProposal {
        tasks: BoundedVec::new(tasks).unwrap(),
        output_task_id: "t63".into(),
        max_concurrency: 8,
        max_steps: 64,
        final_artifact: None,
    };
    let plan = plan_explicit_tasks(&input).unwrap();
    assert_eq!(plan.total_tasks, 64);
    assert_eq!(plan.tasks.as_slice()[63].task_id, "t63");
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.4
#[test]
fn deserialization_enforces_collection_bounds() {
    let mut value = serde_json::to_value(proposal()).unwrap();
    value["tasks"] = serde_json::json!((0..=medulla_method_contract::start_order::MAX_PLAN_STEPS)
        .map(|i| task(&format!("t{i}"), &[]))
        .collect::<Vec<_>>());
    assert!(serde_json::from_value::<TaskPlanProposal>(value).is_err());
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.4
#[test]
fn index_refusal_precedence_is_stable() {
    let mut input = proposal();
    input.max_steps = 0;
    input.tasks = BoundedVec::default();
    assert_eq!(
        index(&input).unwrap_err(),
        "EMPTY_PLAN: at least one task is required"
    );
    input.tasks = BoundedVec::new(vec![task("bad id", &[])]).unwrap();
    assert_eq!(
        index(&input).unwrap_err(),
        "PLAN_BOUNDS: 1 tasks with max_steps 0; the policy allows 1000 (task_plan.max_tasks)"
    );
    input.max_steps = 4;
    let mut invalid = task("bad id", &["missing", "missing"]);
    invalid.prompt = " ".into();
    input.tasks = BoundedVec::new(vec![invalid.clone()]).unwrap();
    assert_eq!(index(&input).unwrap_err(), "INVALID_TASK_ID: bad id");
    invalid.task_id = "a".into();
    input.tasks = BoundedVec::new(vec![invalid.clone()]).unwrap();
    assert_eq!(
        index(&input).unwrap_err(),
        "PLAN_TEXT_BOUNDS: a: a prompt holds 1 to 1048576 bytes (task_plan.max_prompt_bytes) \
         and a plan 4194304 (task_plan.max_total_prompt_bytes)"
    );
    invalid.prompt = "Valid prompt".into();
    input.tasks = BoundedVec::new(vec![task("a", &[]), invalid]).unwrap();
    assert_eq!(index(&input).unwrap_err(), "DUPLICATE_DEPENDENCY: a");
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.4
#[test]
fn index_accepts_exact_total_prompt_byte_limit() {
    let mut input = proposal();
    let mut tasks = input.tasks.as_slice().to_vec();
    for task in &mut tasks {
        task.prompt = "é".repeat(PROMPT / 2);
    }
    input.tasks = BoundedVec::new(tasks).unwrap();
    assert!(index(&input).is_ok());
    let mut tasks = input.tasks.as_slice().to_vec();
    tasks.push(task("extra", &[]));
    input.tasks = BoundedVec::new(tasks).unwrap();
    input.max_steps = 5;
    let told = index(&input).unwrap_err();
    assert!(told.starts_with("PLAN_TEXT_BOUNDS: extra: "), "{told}");
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.7
#[test]
fn the_canonical_task_plan_feature_schema_is_valid_and_stable() {
    let body = task_plan_feature_schema().checked().unwrap();
    assert_eq!(
        body.names(),
        [
            "task_position",
            "task_call",
            "task_call_bindings",
            "task_step_kind",
            "task_foreach"
        ]
    );
    let digest = crate::decision::statistical::body::encode_body(&body)
        .unwrap()
        .content_digest;
    assert_eq!(
        digest,
        crate::decision::statistical::body::encode_body(&task_plan_feature_schema())
            .unwrap()
            .content_digest
    );
}

fn tool(id: &str, deps: &[&str], arguments: serde_json::Value) -> TaskPlanTask {
    TaskPlanTask {
        call: Some(TaskPlanCall {
            server: "github".into(),
            tool: "get_issue".into(),
            arguments,
        }),
        ..task(id, deps)
    }
}

fn mixed(arguments: serde_json::Value) -> TaskPlanProposal {
    TaskPlanProposal {
        tasks: BoundedVec::new(vec![task("a", &[]), tool("b", &["a"], arguments)]).unwrap(),
        output_task_id: "b".into(),
        max_concurrency: 1,
        max_steps: 2,
        final_artifact: None,
    }
}

fn reference(text: &str) -> serde_json::Value {
    serde_json::json!({ "$ref": text })
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.8
#[test]
fn tool_step_round_trips_with_literals_and_bindings() {
    let arguments = serde_json::json!({
        "repo": "medulla",
        "limit": 3,
        "issue": reference("steps.a.output.items.0.number"),
        "labels": ["bug", reference("steps.a.output.label")],
    });
    let proposal = mixed(arguments.clone());
    let wire = serde_json::to_value(&proposal).unwrap();
    assert!(
        wire["tasks"][0].get("call").is_none(),
        "prompt step keeps its form"
    );
    assert_eq!(
        serde_json::from_value::<TaskPlanProposal>(wire).unwrap(),
        proposal
    );
    let plan = plan_explicit_tasks(&proposal).unwrap();
    let call = plan.tasks.as_slice()[1].call.as_ref().unwrap();
    assert_eq!(call.arguments, arguments);
    assert_eq!(
        serde_json::from_value::<TaskPlan>(serde_json::to_value(&plan).unwrap()).unwrap(),
        plan
    );
    assert!(plan.tasks.as_slice()[0].call.is_none());
    let bindings = task_bindings(&plan.tasks.as_slice()[1]);
    assert_eq!(
        bindings
            .iter()
            .map(|b| (b.pointer.as_str(), b.source_task.as_str()))
            .collect::<Vec<_>>(),
        [("/issue", "a"), ("/labels/1", "a")]
    );
    let mut unknown = serde_json::to_value(mixed(arguments)).unwrap();
    unknown["tasks"][1]["call"]["credential"] = serde_json::json!("secret");
    assert!(serde_json::from_value::<TaskPlanProposal>(unknown).is_err());
    let extra = serde_json::json!({ "x": { "$ref": "steps.a.output", "default": 1 } });
    assert!(plan_explicit_tasks(&mixed(extra))
        .unwrap_err()
        .starts_with("BINDING_BAD_PATH"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.9
#[test]
fn binding_canonicalization_is_order_independent() {
    let first: serde_json::Value = serde_json::from_str(
        r#"{"b": 1, "a": {"y": [1, 2], "x": {"$ref": " steps.a.output.items.007 "}}}"#,
    )
    .unwrap();
    let second: serde_json::Value = serde_json::from_str(
        r#"{ "a" : { "x" : { "$ref" : "steps.a.output.items.7" }, "y" : [1,2] }, "b" : 1 }"#,
    )
    .unwrap();
    let one = plan_explicit_tasks(&mixed(first)).unwrap();
    let two = plan_explicit_tasks(&mixed(second)).unwrap();
    assert_eq!(one.plan_digest, two.plan_digest);
    assert_eq!(
        one.tasks.as_slice()[1].call.as_ref().unwrap().arguments["a"]["x"],
        reference("steps.a.output.items.7")
    );
    // A binding never adds an edge: the referenced task is still only `a`.
    assert_eq!(one.tasks.as_slice()[1].depends_on.as_slice(), ["a"]);
}

fn bound_arguments(bindings: usize, padding: usize) -> serde_json::Value {
    let mut map = serde_json::Map::new();
    for i in 0..bindings {
        map.insert(format!("k{i:02}"), reference("steps.a.output"));
    }
    map.insert("pad".into(), serde_json::Value::String("x".repeat(padding)));
    serde_json::Value::Object(map)
}

fn argument_bytes(arguments: &serde_json::Value) -> usize {
    serde_json::to_vec(arguments).unwrap().len()
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.9
#[test]
fn binding_bounds() {
    assert!(plan_explicit_tasks(&mixed(bound_arguments(MAX_BINDINGS_PER_CALL, 0))).is_ok());
    assert!(
        plan_explicit_tasks(&mixed(bound_arguments(MAX_BINDINGS_PER_CALL + 1, 0)))
            .unwrap_err()
            .starts_with("CALL_BOUNDS")
    );
    let base = argument_bytes(&bound_arguments(0, 0));
    let exact = bound_arguments(0, MAX_CALL_ARGUMENT_BYTES - base);
    assert_eq!(argument_bytes(&exact), MAX_CALL_ARGUMENT_BYTES);
    assert!(plan_explicit_tasks(&mixed(exact)).is_ok());
    let over = bound_arguments(0, MAX_CALL_ARGUMENT_BYTES - base + 1);
    assert!(plan_explicit_tasks(&mixed(over))
        .unwrap_err()
        .starts_with("CALL_BOUNDS"));
    let path = |n: usize| {
        let segments = vec!["k"; n].join(".");
        serde_json::json!({ "x": reference(&format!("steps.a.output.{segments}")) })
    };
    assert!(plan_explicit_tasks(&mixed(path(MAX_BINDING_PATH_SEGMENTS))).is_ok());
    assert!(
        plan_explicit_tasks(&mixed(path(MAX_BINDING_PATH_SEGMENTS + 1)))
            .unwrap_err()
            .starts_with("BINDING_BAD_PATH")
    );
    let long = |len: usize| {
        let key = "k".repeat(len - "steps.a.output.".len());
        serde_json::json!({ "x": reference(&format!("steps.a.output.{key}")) })
    };
    assert!(plan_explicit_tasks(&mixed(long(MAX_BINDING_PATH_BYTES))).is_ok());
    assert!(
        plan_explicit_tasks(&mixed(long(MAX_BINDING_PATH_BYTES + 1)))
            .unwrap_err()
            .starts_with("BINDING_BAD_PATH")
    );
    let tools = TaskPlanProposal {
        tasks: BoundedVec::new(
            (0..64)
                .map(|i| {
                    let deps: Vec<String> = (i > 0)
                        .then(|| format!("t{:02}", i - 1))
                        .into_iter()
                        .collect();
                    let deps: Vec<&str> = deps.iter().map(String::as_str).collect();
                    tool(&format!("t{i:02}"), &deps, serde_json::json!({}))
                })
                .collect(),
        )
        .unwrap(),
        output_task_id: "t63".into(),
        max_concurrency: 8,
        max_steps: 64,
        final_artifact: None,
    };
    assert_eq!(plan_explicit_tasks(&tools).unwrap().total_tasks, 64);
    let mut over_total = mixed(bound_arguments(0, MAX_CALL_ARGUMENT_BYTES - base));
    let mut tasks = over_total.tasks.as_slice().to_vec();
    for task in &mut tasks {
        task.prompt = "x".repeat(PROMPT);
    }
    for i in 0..2 {
        tasks.push(TaskPlanTask {
            prompt: "x".repeat(PROMPT),
            ..task(&format!("p{i}"), &[])
        });
    }
    tasks[1].depends_on = BoundedVec::new(vec!["a".into(), "p0".into(), "p1".into()]).unwrap();
    over_total.tasks = BoundedVec::new(tasks).unwrap();
    over_total.max_steps = 4;
    // Four full prompts fit; the call text pushes the plan past the total.
    assert!(plan_explicit_tasks(&over_total)
        .unwrap_err()
        .starts_with("PLAN_TEXT_BOUNDS"));
}

fn binding_refusal(proposal: TaskPlanProposal) -> String {
    plan_explicit_tasks(&proposal).unwrap_err()
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.10
#[test]
fn refuses_each_binding_defect() {
    let cases = [
        (
            serde_json::json!({ "x": reference("steps.zz.output") }),
            "BINDING_UNKNOWN_TASK: task=b pointer=/x",
        ),
        (
            serde_json::json!({ "n": { "x": reference("steps.a.output.a b") } }),
            "BINDING_BAD_PATH: task=b pointer=/n/x",
        ),
        (
            serde_json::json!({ "x": [reference("steps.b.output")] }),
            "BINDING_CYCLE: task=b pointer=/x/0",
        ),
    ];
    for (arguments, expected) in cases {
        assert_eq!(binding_refusal(mixed(arguments)), expected);
    }
    let mut not_dependency = mixed(serde_json::json!({ "x": reference("steps.c.output") }));
    let mut tasks = not_dependency.tasks.as_slice().to_vec();
    tasks.push(task("c", &[]));
    tasks[1].depends_on = BoundedVec::new(vec!["a".into()]).unwrap();
    tasks[0].depends_on = BoundedVec::new(vec!["c".into()]).unwrap();
    not_dependency.tasks = BoundedVec::new(tasks).unwrap();
    not_dependency.max_steps = 3;
    assert_eq!(
        binding_refusal(not_dependency),
        "BINDING_NOT_DEPENDENCY: task=b pointer=/x"
    );
    // A reference to a downstream task closes a cycle through `depends_on`.
    let mut downstream = mixed(serde_json::json!({}));
    let mut tasks = downstream.tasks.as_slice().to_vec();
    tasks[0] = tool(
        "a",
        &[],
        serde_json::json!({ "y": reference("steps.b.output") }),
    );
    downstream.tasks = BoundedVec::new(tasks).unwrap();
    assert_eq!(
        binding_refusal(downstream),
        "BINDING_CYCLE: task=a pointer=/y"
    );
    for call in [
        TaskPlanCall {
            server: String::new(),
            tool: "t".into(),
            arguments: serde_json::json!({}),
        },
        TaskPlanCall {
            server: "s".into(),
            tool: "bad tool".into(),
            arguments: serde_json::json!({}),
        },
        TaskPlanCall {
            server: "s".into(),
            tool: "t".into(),
            arguments: serde_json::json!([1]),
        },
        TaskPlanCall {
            server: "s".into(),
            tool: "t".into(),
            arguments: reference("steps.a.output"),
        },
    ] {
        let mut input = mixed(serde_json::json!({}));
        let mut tasks = input.tasks.as_slice().to_vec();
        tasks[1].call = Some(call);
        input.tasks = BoundedVec::new(tasks).unwrap();
        assert_eq!(binding_refusal(input), "CALL_INVALID: task=b pointer=");
    }
    assert_eq!(
        binding_refusal(mixed(bound_arguments(MAX_BINDINGS_PER_CALL + 1, 0))),
        "CALL_BOUNDS: task=b pointer=/k00"
    );
    // A plain dependency cycle still refuses as a plan cycle.
    let mut cyclic = mixed(serde_json::json!({ "x": reference("steps.a.output") }));
    let mut tasks = cyclic.tasks.as_slice().to_vec();
    tasks[0].depends_on = BoundedVec::new(vec!["b".into()]).unwrap();
    cyclic.tasks = BoundedVec::new(tasks).unwrap();
    assert!(binding_refusal(cyclic).starts_with("PLAN_CYCLE"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.11
#[test]
fn digest_covers_calls_and_bindings() {
    let arguments = serde_json::json!({ "repo": "medulla", "x": reference("steps.a.output.id") });
    let base = plan_explicit_tasks(&mixed(arguments.clone())).unwrap();
    let digest = |edit: &dyn Fn(&mut TaskPlanCall)| {
        let mut input = mixed(arguments.clone());
        let mut tasks = input.tasks.as_slice().to_vec();
        edit(tasks[1].call.as_mut().unwrap());
        input.tasks = BoundedVec::new(tasks).unwrap();
        plan_explicit_tasks(&input).unwrap().plan_digest
    };
    assert_eq!(digest(&|_| {}), base.plan_digest);
    assert_ne!(digest(&|c| c.tool = "list_issues".into()), base.plan_digest);
    assert_ne!(digest(&|c| c.server = "gitlab".into()), base.plan_digest);
    assert_ne!(
        digest(&|c| c.arguments["repo"] = serde_json::json!("other")),
        base.plan_digest
    );
    assert_ne!(
        digest(&|c| c.arguments["x"] = reference("steps.a.output.name")),
        base.plan_digest
    );
    let prompt_only = plan_explicit_tasks(&proposal()).unwrap();
    assert_ne!(prompt_only.policy_digest, "");
    assert_eq!(
        base.policy_digest,
        task_plan_policy_digest(&PlanLimits::default())
    );
}

fn aggregated(op: AggregationOp, reducer_id: Option<&str>) -> TaskPlanProposal {
    let mut input = proposal();
    let mut tasks = input.tasks.as_slice().to_vec();
    tasks[0].aggregation = Some(TaskPlanAggregation {
        op,
        reducer_id: reducer_id.map(str::to_string),
    });
    tasks[1].assignee = Some("skill:summarize".into());
    input.tasks = BoundedVec::new(tasks).unwrap();
    input
}

// spec: MEDULLA-DECISION-ENGINE-R134.1
#[test]
fn aggregation_round_trips() {
    let plan = plan_explicit_tasks(&aggregated(AggregationOp::MajorityVote, None)).unwrap();
    let value = serde_json::to_value(&plan).unwrap();
    let back = serde_json::from_value::<TaskPlan>(value.clone()).unwrap();
    assert_eq!(back, plan);
    let join = back.tasks.iter().find(|t| t.task_id == "join").unwrap();
    assert_eq!(
        join.aggregation,
        Some(TaskPlanAggregation {
            op: AggregationOp::MajorityVote,
            reducer_id: None
        })
    );
    let c = back.tasks.iter().find(|t| t.task_id == "c").unwrap();
    assert_eq!(c.assignee.as_deref(), Some("skill:summarize"));
    for (op, wire) in [
        (AggregationOp::Concat, "concat"),
        (AggregationOp::MajorityVote, "majority_vote"),
        (AggregationOp::Reduce, "reduce"),
        (AggregationOp::FirstValid, "first_valid"),
    ] {
        assert_eq!(serde_json::to_value(op).unwrap(), serde_json::json!(wire));
    }
    assert!(
        serde_json::from_value::<TaskPlanAggregation>(serde_json::json!({"op": "average"}))
            .is_err()
    );
    // Plans without the fields keep their serialized form.
    let plain = serde_json::to_value(plan_explicit_tasks(&proposal()).unwrap()).unwrap();
    assert!(plain["tasks"][0].get("aggregation").is_none());
    assert!(plain["tasks"][0].get("assignee").is_none());
    assert_eq!(plan.policy_revision, "bounded-explicit-dag-v3");
}

// spec: MEDULLA-DECISION-ENGINE-R134.1
#[test]
fn aggregation_off_the_output_task_refuses() {
    let mut off = proposal();
    let mut tasks = off.tasks.as_slice().to_vec();
    tasks[1].aggregation = Some(TaskPlanAggregation {
        op: AggregationOp::Concat,
        reducer_id: None,
    });
    off.tasks = BoundedVec::new(tasks).unwrap();
    assert!(plan_explicit_tasks(&off)
        .unwrap_err()
        .starts_with(PLAN_AGGREGATION_NOT_OUTPUT));
    for (op, reducer) in [
        (AggregationOp::Reduce, None),
        (AggregationOp::Concat, Some("reducer:sum")),
        (AggregationOp::Reduce, Some("bad id")),
    ] {
        assert!(plan_explicit_tasks(&aggregated(op, reducer))
            .unwrap_err()
            .starts_with(PLAN_AGGREGATION_INVALID));
    }
    let base = plan_explicit_tasks(&proposal()).unwrap();
    let reduce =
        plan_explicit_tasks(&aggregated(AggregationOp::Reduce, Some("reducer:sum"))).unwrap();
    let concat = plan_explicit_tasks(&aggregated(AggregationOp::Concat, None)).unwrap();
    assert_ne!(base.plan_digest, reduce.plan_digest);
    assert_ne!(reduce.plan_digest, concat.plan_digest);
}

fn step(id: &str, deps: &[&str], extra: serde_json::Value) -> serde_json::Value {
    let mut value = serde_json::json!({
        "task_id": id,
        "prompt": format!("Do {id}"),
        "depends_on": deps,
    });
    value
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    value
}

/// A plan with all four control kinds: a parallel fork and join, a decision, an
/// exclusive branch with a default arm, and an approval wait on that arm.
fn control_json() -> serde_json::Value {
    let none = serde_json::json!({});
    serde_json::json!({
        "tasks": [
            step("start", &[], none.clone()),
            step("fork", &["start"], serde_json::json!({"branch": {
                "kind": "parallel",
                "arms": [{"target_task_id": "x"}, {"target_task_id": "y"}]
            }})),
            step("x", &["fork"], none.clone()),
            step("y", &["fork"], none.clone()),
            step("merge", &["x", "y"], serde_json::json!({"join": {"branch_task_id": "fork"}})),
            step("decide", &["merge"], serde_json::json!({"decision": {
                "decision_iri": "urn:decision:route",
                "inputs": ["steps.merge.output.score"]
            }})),
            step("route", &["decide"], serde_json::json!({"branch": {
                "kind": "exclusive",
                "arms": [{"target_task_id": "ok", "condition":
                    {"ref": "steps.decide.output.verdict", "op": "eq", "value": "approve"}}],
                "default_arm": "review"
            }})),
            step("ok", &["route"], none.clone()),
            step("review", &["route"], serde_json::json!({"approval": {
                "approver_role": "reviewer", "timeout_s": 3600
            }})),
            step("final", &["ok", "review"], none),
        ],
        "output_task_id": "final",
        "max_concurrency": 4,
        "max_steps": 12
    })
}

fn control_proposal(edit: impl FnOnce(&mut serde_json::Value)) -> TaskPlanProposal {
    let mut value = control_json();
    edit(&mut value);
    serde_json::from_value(value).unwrap()
}

fn task_mut<'a>(value: &'a mut serde_json::Value, id: &str) -> &'a mut serde_json::Value {
    value["tasks"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find(|t| t["task_id"] == id)
        .unwrap()
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.14
#[test]
fn control_steps_round_trip_and_refuse_two_kinds() {
    let plan = plan_explicit_tasks(&control_proposal(|_| {})).unwrap();
    let value = serde_json::to_value(&plan).unwrap();
    assert_eq!(
        serde_json::from_value::<TaskPlan>(value.clone()).unwrap(),
        plan
    );
    let by_id = |id: &str| plan.tasks.iter().find(|t| t.task_id == id).unwrap();
    assert_eq!(
        by_id("fork").branch.as_ref().unwrap().kind,
        BranchKind::Parallel
    );
    assert_eq!(by_id("merge").join.as_ref().unwrap().branch_task_id, "fork");
    assert_eq!(
        by_id("decide").decision.as_ref().unwrap().decision_iri,
        "urn:decision:route"
    );
    assert_eq!(by_id("review").approval.as_ref().unwrap().timeout_s, 3600);
    assert!(matches!(
        by_id("route").branch.as_ref().unwrap().arms.as_slice()[0].condition,
        Some(BranchCondition::Compare(_))
    ));
    // An unset step is an absent key, never null.
    assert!(value["tasks"][0].get("branch").is_none());

    // A decision-IRI condition is the other condition shape.
    let decided = control_proposal(|v| {
        task_mut(v, "route")["branch"]["arms"][0]["condition"] =
            serde_json::json!({"decision_iri": "urn:decision:approved"});
    });
    assert!(plan_explicit_tasks(&decided).is_ok());

    // Unknown fields are rejected on every control type.
    for (id, key, field) in [
        ("fork", "branch", "extra"),
        ("merge", "join", "extra"),
        ("decide", "decision", "extra"),
        ("review", "approval", "extra"),
    ] {
        let mut v = control_json();
        task_mut(&mut v, id)[key][field] = serde_json::json!(1);
        assert!(
            serde_json::from_value::<TaskPlanProposal>(v).is_err(),
            "{key}"
        );
    }

    // Two kinds on one task refuse STEP_KIND_CONFLICT and name it.
    for (id, extra) in [
        (
            "review",
            serde_json::json!({"join": {"branch_task_id": "fork"}}),
        ),
        (
            "x",
            serde_json::json!({"call": {"server": "s", "tool": "t", "arguments": {}},
                "approval": {"approver_role": "r", "timeout_s": 60}}),
        ),
    ] {
        let err = plan_explicit_tasks(&control_proposal(|v| {
            task_mut(v, id)
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
        }))
        .unwrap_err();
        assert_eq!(err, format!("{STEP_KIND_CONFLICT}: task={id}"));
    }
}

fn refused(edit: impl FnOnce(&mut serde_json::Value), code: &str, task: &str) {
    let err = plan_explicit_tasks(&control_proposal(edit)).unwrap_err();
    assert_eq!(err, format!("{code}: task={task}"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.15
#[test]
fn control_checks_refuse_planted_faults() {
    // Arm target missing, or not depending on its branch.
    refused(
        |v| task_mut(v, "fork")["branch"]["arms"][0]["target_task_id"] = "nope".into(),
        BRANCH_ARM_UNKNOWN,
        "fork",
    );
    refused(
        |v| task_mut(v, "x")["depends_on"] = serde_json::json!(["start"]),
        BRANCH_ARM_UNKNOWN,
        "fork",
    );
    refused(
        |v| task_mut(v, "route")["branch"]["default_arm"] = "ok".into(),
        BRANCH_ARM_UNKNOWN,
        "route",
    );
    // An exclusive branch needs a default arm or an exhaustive mark.
    let mut exhaustive = control_json();
    {
        let branch = task_mut(&mut exhaustive, "route")["branch"]
            .as_object_mut()
            .unwrap();
        branch.remove("default_arm");
        branch.insert("exhaustive".into(), true.into());
        task_mut(&mut exhaustive, "route")["branch"]["arms"]
            .as_array_mut()
            .unwrap()
            .push(serde_json::json!({"target_task_id": "review"}));
    }
    assert!(plan_explicit_tasks(&serde_json::from_value(exhaustive).unwrap()).is_ok());
    refused(
        |v| {
            let branch = task_mut(v, "route")["branch"].as_object_mut().unwrap();
            branch.remove("default_arm");
            branch["arms"]
                .as_array_mut()
                .unwrap()
                .push(serde_json::json!({"target_task_id": "review"}));
        },
        BRANCH_NO_DEFAULT,
        "route",
    );
    // A parallel branch needs exactly one join; a join must wait on every arm.
    refused(
        |v| {
            task_mut(v, "merge").as_object_mut().unwrap().remove("join");
        },
        BRANCH_JOIN_UNMATCHED,
        "fork",
    );
    refused(
        |v| task_mut(v, "merge")["join"]["branch_task_id"] = "start".into(),
        BRANCH_JOIN_UNMATCHED,
        "fork",
    );
    refused(
        |v| {
            task_mut(v, "merge")["depends_on"] = serde_json::json!(["x"]);
            task_mut(v, "final")["depends_on"] = serde_json::json!(["ok", "review", "y"]);
        },
        BRANCH_JOIN_UNMATCHED,
        "merge",
    );
    // The approval timeout lies in [60, 2,592,000] seconds.
    for bad in [0u64, 59, 2_592_001] {
        refused(
            |v| task_mut(v, "review")["approval"]["timeout_s"] = bad.into(),
            APPROVAL_TIMEOUT_OUT_OF_RANGE,
            "review",
        );
    }
    for good in [60u64, 2_592_000] {
        let p = control_proposal(|v| task_mut(v, "review")["approval"]["timeout_s"] = good.into());
        assert!(plan_explicit_tasks(&p).is_ok());
    }
    // A condition reads only a direct dependency; `in` takes an array.
    refused(
        |v| {
            task_mut(v, "route")["branch"]["arms"][0]["condition"]["ref"] =
                "steps.start.output".into()
        },
        "BINDING_NOT_DEPENDENCY",
        "route",
    );
    refused(
        |v| task_mut(v, "route")["branch"]["arms"][0]["condition"]["op"] = "in".into(),
        CONTROL_STEP_INVALID,
        "route",
    );
    // The plan stays acyclic.
    let err = plan_explicit_tasks(&control_proposal(|v| {
        task_mut(v, "start")["depends_on"] = serde_json::json!(["final"]);
    }))
    .unwrap_err();
    assert!(err.starts_with("PLAN_CYCLE"), "{err}");
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.17
#[test]
fn control_fields_change_the_digest() {
    let base = plan_explicit_tasks(&control_proposal(|_| {})).unwrap();
    assert_eq!(
        base.plan_digest,
        plan_plan_digest_again(),
        "the digest is stable"
    );
    type Edit = fn(&mut serde_json::Value);
    let edits: [(&str, Edit); 6] = [
        ("timeout", |v| {
            task_mut(v, "review")["approval"]["timeout_s"] = 3601.into()
        }),
        ("role", |v| {
            task_mut(v, "review")["approval"]["approver_role"] = "owner".into()
        }),
        ("iri", |v| {
            task_mut(v, "decide")["decision"]["decision_iri"] = "urn:decision:other".into()
        }),
        ("default", |v| {
            let branch = task_mut(v, "route")["branch"].as_object_mut().unwrap();
            branch.insert("exhaustive".into(), true.into());
        }),
        ("input", |v| {
            task_mut(v, "decide")["decision"]["inputs"]
                .as_array_mut()
                .unwrap()
                .push("steps.merge.output.other".into())
        }),
        ("value", |v| {
            task_mut(v, "route")["branch"]["arms"][0]["condition"]["value"] = "reject".into()
        }),
    ];
    let mut digests = BTreeSet::from([base.plan_digest.clone()]);
    for (name, edit) in edits {
        let plan = plan_explicit_tasks(&control_proposal(edit)).unwrap();
        assert!(
            digests.insert(plan.plan_digest),
            "{name} left the digest unchanged"
        );
    }
    // Reference text is canonical: leading zeros in an index do not matter.
    let a = control_proposal(|v| {
        task_mut(v, "route")["branch"]["arms"][0]["condition"]["ref"] =
            "steps.decide.output.items.07".into()
    });
    let b = control_proposal(|v| {
        task_mut(v, "route")["branch"]["arms"][0]["condition"]["ref"] =
            "steps.decide.output.items.7".into()
    });
    assert_eq!(
        plan_explicit_tasks(&a).unwrap().plan_digest,
        plan_explicit_tasks(&b).unwrap().plan_digest
    );
    // The canonical schema describes the step kind.
    assert!(task_plan_feature_schema()
        .names()
        .iter()
        .any(|n| n == "task_step_kind"));
}

fn plan_plan_digest_again() -> String {
    plan_explicit_tasks(&control_proposal(|_| {}))
        .unwrap()
        .plan_digest
}

fn specialists(scores: &[(&str, i64)]) -> BoundedVec<SpecialistScore, 64> {
    BoundedVec::new(
        scores
            .iter()
            .map(|(id, micros)| SpecialistScore {
                specialist_id: id.to_string(),
                // Q32 of micros / 1e6.
                score_q32: ((i128::from(*micros) << 32) / 1_000_000) as i64,
            })
            .collect(),
    )
    .unwrap()
}

fn subtask(
    id: &str,
    deps: &[&str],
    schema: Option<&str>,
    scores: &[(&str, i64)],
) -> DecomposeSubtask {
    DecomposeSubtask {
        id: id.into(),
        text: format!("Handle {id} with cited evidence"),
        depends_on: BoundedVec::new(deps.iter().map(|d| d.to_string()).collect()).unwrap(),
        answer_schema: schema.map(str::to_string),
        specialists: specialists(scores),
    }
}

fn facts(output: &str, subtasks: Vec<DecomposeSubtask>) -> DecomposeFacts {
    DecomposeFacts {
        output_task_id: output.into(),
        subtasks: BoundedVec::new(subtasks).unwrap(),
    }
}

fn knobs() -> DecomposeKnobs {
    DecomposeKnobs::from_policy(
        &medulla_decision_statistical_types::decision::policy::DecisionPolicy::engine_default(),
    )
}

// spec: MEDULLA-DECISION-ENGINE-R134.3
#[test]
fn independent_subtasks_yield_no_edges_and_operator() {
    let voting = facts(
        "out",
        vec![
            subtask("a", &[], Some("verdict"), &[("spec-x", 900_000)]),
            subtask("b", &[], Some("verdict"), &[("spec-x", 800_000)]),
            subtask("out", &["a", "b"], None, &[("spec-y", 500_000)]),
        ],
    );
    let proposal = decompose_task(&voting, &knobs()).unwrap();
    let plan = plan_explicit_tasks(&proposal).unwrap();
    let by_id = |id: &str| plan.tasks.iter().find(|t| t.task_id == id).unwrap();
    // No edge between the two independent subtasks, and no independence flag.
    assert!(by_id("a").depends_on.is_empty() && by_id("b").depends_on.is_empty());
    assert_eq!(by_id("out").depends_on.as_slice(), ["a", "b"]);
    assert_eq!(independent_count(&proposal), 2);
    assert_eq!(
        by_id("out").aggregation,
        Some(TaskPlanAggregation {
            op: AggregationOp::MajorityVote,
            reducer_id: None
        })
    );
    assert_eq!((plan.max_concurrency, plan.max_steps), (2, 3));
    // Differing or missing schemas fall back to concat.
    for schemas in [(Some("verdict"), Some("score")), (Some("verdict"), None)] {
        let mixed = facts(
            "out",
            vec![
                subtask("a", &[], schemas.0, &[("spec-x", 900_000)]),
                subtask("b", &[], schemas.1, &[("spec-x", 900_000)]),
                subtask("out", &["a", "b"], None, &[("spec-y", 500_000)]),
            ],
        );
        let plan = plan_explicit_tasks(&decompose_task(&mixed, &knobs()).unwrap()).unwrap();
        assert_eq!(
            plan.tasks
                .iter()
                .find(|t| t.task_id == "out")
                .unwrap()
                .aggregation
                .as_ref()
                .map(|a| a.op),
            Some(AggregationOp::Concat)
        );
    }
}

// spec: MEDULLA-DECISION-ENGINE-R134.3
#[test]
fn independence_is_the_empty_dependency_closure() {
    let chain = facts(
        "out",
        vec![
            subtask("a", &[], None, &[("s", 900_000)]),
            subtask("b", &["a"], None, &[("s", 900_000)]),
            subtask("c", &["b"], None, &[("s", 900_000)]),
            subtask("out", &["c"], None, &[("s", 900_000)]),
        ],
    );
    let proposal = decompose_task(&chain, &knobs()).unwrap();
    assert_eq!(independent_count(&proposal), 1);
    assert_eq!(proposal.max_concurrency, 1);
    assert_eq!(proposal.max_steps, 4);
    let wide: Vec<DecomposeSubtask> = (0..12)
        .map(|n| subtask(&format!("w{n:02}"), &[], None, &[("s", 900_000)]))
        .collect();
    let deps: Vec<String> = (0..12).map(|n| format!("w{n:02}")).collect();
    let mut all = wide;
    all.push(subtask(
        "out",
        &deps.iter().map(String::as_str).collect::<Vec<_>>(),
        None,
        &[("s", 900_000)],
    ));
    let proposal = decompose_task(&facts("out", all.clone()), &knobs()).unwrap();
    assert_eq!(independent_count(&proposal), 12);
    assert_eq!(proposal.max_concurrency, 12);
    // The policy caps the places; the topology question gets the count.
    let mut tight = knobs();
    tight.limits.max_concurrency = 8;
    let capped = decompose_task(&facts("out", all), &tight).unwrap();
    assert_eq!(capped.max_concurrency, 8);
    let requirements = topology_requirements(
        medulla_agent_graph_types::agent_fixtures::topology::requirements(1),
        &proposal,
    );
    assert_eq!(requirements.subtasks, 12);
}

// spec: MEDULLA-DECISION-ENGINE-R134.3
#[test]
fn specialists_route_by_score_ties_and_the_floor_knob() {
    let f = facts(
        "out",
        vec![
            subtask(
                "a",
                &[],
                None,
                &[("zed", 700_000), ("alpha", 700_000), ("low", 100_000)],
            ),
            subtask("out", &["a"], None, &[("only", 300_000)]),
        ],
    );
    let plan = plan_explicit_tasks(&decompose_task(&f, &knobs()).unwrap()).unwrap();
    let assignee = |id: &str| {
        plan.tasks
            .iter()
            .find(|t| t.task_id == id)
            .unwrap()
            .assignee
            .clone()
    };
    // The tie goes to the lowest id, and a score below the floor never wins.
    assert_eq!(assignee("a").as_deref(), Some("alpha"));
    assert_eq!(assignee("out").as_deref(), Some("only"));
    // A pinned knob raises the floor: `only` (0.3) no longer qualifies.
    let mut policy =
        medulla_decision_statistical_types::decision::policy::DecisionPolicy::engine_default();
    policy.knobs.insert(
        medulla_decision_statistical_types::decision::knob_families::task_plan::SPECIALIST_MIN_SCORE.knob_name(),
        medulla_decision_statistical_types::decision::knobs::KnobValue::DecimalMicros(500_000),
    );
    assert_eq!(
        decompose_task(&f, &DecomposeKnobs::from_policy(&policy)).unwrap_err(),
        "NO_SPECIALIST_FOR_SUBTASK: out"
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.3
#[test]
fn a_subtask_without_a_specialist_names_the_first_such_id() {
    let f = facts(
        "out",
        vec![
            subtask("m", &[], None, &[]),
            subtask("b", &[], None, &[("x", 50_000)]),
            subtask("out", &["b", "m"], None, &[("x", 900_000)]),
        ],
    );
    assert_eq!(
        decompose_task(&f, &knobs()).unwrap_err(),
        "NO_SPECIALIST_FOR_SUBTASK: b"
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.3
#[test]
fn a_decomposition_cycle_is_left_to_the_shipped_cycle_check() {
    let f = facts(
        "b",
        vec![
            subtask("a", &["b"], None, &[("x", 900_000)]),
            subtask("b", &["a"], None, &[("x", 900_000)]),
        ],
    );
    let proposal = decompose_task(&f, &knobs()).unwrap();
    assert!(plan_explicit_tasks(&proposal)
        .unwrap_err()
        .starts_with("PLAN_CYCLE"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.101
#[test]
fn final_artifact_is_covered_by_the_digest_and_validated() {
    let base = plan_explicit_tasks(&proposal()).unwrap();
    let mut declared = proposal();
    declared.final_artifact = Some(FinalArtifactDecl {
        schema_id: "report".into(),
        schema_version: 1,
        kind: "markdown".into(),
    });
    let with = plan_explicit_tasks(&declared).unwrap();
    assert_ne!(base.plan_digest, with.plan_digest);
    assert_eq!(with.final_artifact, declared.final_artifact);
    // A plan without the field serialises exactly as before.
    assert!(!serde_json::to_string(&proposal())
        .unwrap()
        .contains("final_artifact"));
    for edit in [
        (|d: &mut FinalArtifactDecl| d.schema_version = 0) as fn(&mut FinalArtifactDecl),
        |d| d.kind = " ".into(),
        |d| d.schema_id = String::new(),
    ] {
        let mut bad = declared.clone();
        edit(bad.final_artifact.as_mut().unwrap());
        assert!(plan_explicit_tasks(&bad)
            .unwrap_err()
            .starts_with("invalid_final_artifact"));
    }
}

fn foreach_spec(source: &str, max_items: u32) -> TaskPlanForeach {
    TaskPlanForeach {
        source: ForeachSource {
            reference: source.into(),
        },
        max_items,
    }
}

/// `a` produces an array; `b` maps one call over its items.
fn foreach_plan(max_items: u32) -> TaskPlanProposal {
    let mut proposal = mixed(serde_json::json!({
        "number": reference("item.number"),
        "position": reference("item_index"),
        "label": "fixed",
    }));
    let mut tasks = proposal.tasks.as_slice().to_vec();
    tasks[1].foreach = Some(foreach_spec("steps.a.output.items", max_items));
    proposal.tasks = BoundedVec::new(tasks).unwrap();
    proposal
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.19
#[test]
fn foreach_round_trips_and_digest_covers_it() {
    let proposal = foreach_plan(3);
    let wire = serde_json::to_value(&proposal).unwrap();
    assert_eq!(
        wire["tasks"][1]["foreach"],
        serde_json::json!({ "source": { "$ref": "steps.a.output.items" }, "max_items": 3 })
    );
    assert!(
        wire["tasks"][0].get("foreach").is_none(),
        "a plain step keeps its form"
    );
    assert_eq!(
        serde_json::from_value::<TaskPlanProposal>(wire).unwrap(),
        proposal
    );
    let plan = plan_explicit_tasks(&proposal).unwrap();
    let step = &plan.tasks.as_slice()[1];
    assert_eq!(step.foreach, proposal.tasks.as_slice()[1].foreach);
    // Item references stay in the arguments, are no binding and add no edge.
    assert_eq!(
        step.call.as_ref().unwrap().arguments["number"],
        reference("item.number")
    );
    assert_eq!(
        step.call.as_ref().unwrap().arguments["position"],
        reference("item_index")
    );
    assert!(task_bindings(step).is_empty());
    assert_eq!(step.depends_on.as_slice(), ["a"]);
    assert_eq!(
        serde_json::from_value::<TaskPlan>(serde_json::to_value(&plan).unwrap()).unwrap(),
        plan
    );
    // The plan digest covers `foreach`: a changed bound, a changed source and no foreach all
    // digest differently, and one source written two ways digests the same.
    let digest = |p: &TaskPlanProposal| plan_explicit_tasks(p).unwrap().plan_digest;
    assert_ne!(digest(&foreach_plan(3)), digest(&foreach_plan(4)));
    let mut elsewhere = foreach_plan(3);
    let mut tasks = elsewhere.tasks.as_slice().to_vec();
    tasks[1].foreach = Some(foreach_spec("steps.a.output.rows", 3));
    elsewhere.tasks = BoundedVec::new(tasks).unwrap();
    assert_ne!(digest(&foreach_plan(3)), digest(&elsewhere));
    let mut padded = foreach_plan(3);
    let mut tasks = padded.tasks.as_slice().to_vec();
    tasks[1].foreach = Some(foreach_spec(" steps.a.output.items ", 3));
    padded.tasks = BoundedVec::new(tasks).unwrap();
    assert_eq!(digest(&foreach_plan(3)), digest(&padded));
    // An unknown field of the foreach object is refused.
    let mut unknown = serde_json::to_value(foreach_plan(3)).unwrap();
    unknown["tasks"][1]["foreach"]["limit"] = serde_json::json!(1);
    assert!(serde_json::from_value::<TaskPlanProposal>(unknown).is_err());
}

fn foreach_refusal(proposal: TaskPlanProposal) -> String {
    plan_explicit_tasks(&proposal).unwrap_err()
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.20
#[test]
fn refuses_each_foreach_defect() {
    // foreach_without_call: the task has foreach and no call.
    let mut no_call = foreach_plan(3);
    let mut tasks = no_call.tasks.as_slice().to_vec();
    tasks[1].call = None;
    no_call.tasks = BoundedVec::new(tasks).unwrap();
    assert_eq!(
        foreach_refusal(no_call),
        "FOREACH_WITHOUT_CALL: task=b pointer=/foreach"
    );

    // foreach_source_invalid: not a binding, or not in the direct depends_on.
    let set_source = |source: &str| {
        let mut p = foreach_plan(3);
        let mut tasks = p.tasks.as_slice().to_vec();
        tasks[1].foreach = Some(foreach_spec(source, 3));
        p.tasks = BoundedVec::new(tasks).unwrap();
        p
    };
    assert_eq!(
        foreach_refusal(set_source("not a reference")),
        "FOREACH_SOURCE_INVALID: task=b pointer=/foreach/source"
    );
    assert_eq!(
        foreach_refusal(set_source("steps.b.output.items")),
        "FOREACH_SOURCE_INVALID: task=b pointer=/foreach/source"
    );
    assert_eq!(
        foreach_refusal(set_source("steps.zz.output")),
        "FOREACH_SOURCE_INVALID: task=b pointer=/foreach/source"
    );
    let mut not_direct = foreach_plan(3);
    let mut tasks = not_direct.tasks.as_slice().to_vec();
    tasks.push(task("c", &[]));
    tasks[0].depends_on = BoundedVec::new(vec!["c".into()]).unwrap();
    tasks[1].foreach = Some(foreach_spec("steps.c.output.items", 3));
    not_direct.tasks = BoundedVec::new(tasks).unwrap();
    not_direct.max_steps = 3;
    assert_eq!(
        foreach_refusal(not_direct),
        "FOREACH_SOURCE_INVALID: task=b pointer=/foreach/source"
    );

    // foreach_bounds: max_items outside 1 to 256, and each count of R134.111.19.
    for bad in [0, MAX_FOREACH_ITEMS + 1] {
        assert_eq!(
            foreach_refusal(foreach_plan(bad)),
            "FOREACH_BOUNDS: task=b pointer=/foreach/max_items"
        );
    }
    assert!(plan_explicit_tasks(&foreach_plan(1)).is_ok());
    assert!(plan_explicit_tasks(&foreach_plan(MAX_FOREACH_ITEMS)).is_ok());
    // Forty foreach steps of 256 expand to 10,240 calls, past the default of 10,000.
    let wide = |count: usize| {
        let mut tasks = vec![task("a", &[])];
        let ids: Vec<String> = (0..count).map(|i| format!("f{i}")).collect();
        for id in &ids {
            tasks.push(TaskPlanTask {
                foreach: Some(foreach_spec("steps.a.output.items", MAX_FOREACH_ITEMS)),
                ..tool(id, &["a"], serde_json::json!({ "n": reference("item.n") }))
            });
        }
        tasks.push(task(
            "out",
            &ids.iter().map(String::as_str).collect::<Vec<_>>(),
        ));
        TaskPlanProposal {
            output_task_id: "out".into(),
            max_concurrency: 8,
            max_steps: 64,
            final_artifact: None,
            tasks: BoundedVec::new(tasks).unwrap(),
        }
    };
    assert!(plan_explicit_tasks(&wide(39)).is_ok());
    assert!(foreach_refusal(wide(40)).starts_with("FOREACH_BOUNDS: task="));
    let tight = PlanLimits {
        max_expanded_calls: 1_024,
        ..PlanLimits::default()
    };
    assert!(plan_tasks_within(&wide(4), &tight).is_ok());
    assert!(plan_tasks_within(&wide(5), &tight)
        .unwrap_err()
        .starts_with("FOREACH_BOUNDS: task=f4 pointer=/foreach"));

    // item_ref_outside_foreach: `item.` or `item_index` in a task without foreach.
    for arguments in [
        serde_json::json!({ "n": reference("item.number") }),
        serde_json::json!({ "n": { "deep": [reference("item_index")] } }),
    ] {
        let error = foreach_refusal(mixed(arguments));
        assert!(
            error.starts_with("ITEM_REF_OUTSIDE_FOREACH: task=b pointer=/n"),
            "{error}"
        );
    }

    // foreach_nested: the source reads another foreach step's expanded output.
    let mut nested = foreach_plan(3);
    let mut tasks = nested.tasks.as_slice().to_vec();
    tasks.push(TaskPlanTask {
        foreach: Some(foreach_spec("steps.b.output.rows", 2)),
        ..tool("c", &["b"], serde_json::json!({ "n": reference("item.n") }))
    });
    nested.tasks = BoundedVec::new(tasks).unwrap();
    nested.output_task_id = "c".into();
    nested.max_steps = 3;
    assert_eq!(
        foreach_refusal(nested),
        "FOREACH_NESTED: task=c pointer=/foreach/source"
    );
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.23
#[test]
fn the_start_order_is_the_longest_way_first_and_the_digest_covers_it() {
    let mut plan = plan_explicit_tasks(&proposal()).unwrap();
    let bare = plan.clone();
    attach_run_settings(&mut plan, Vec::new()).unwrap();
    let order = plan
        .start_order
        .clone()
        .expect("a served plan has an order");
    assert_eq!(
        order.basis,
        medulla_method_contract::start_order::StepLengthBasis::EqualLengths
    );
    let ids: Vec<&str> = order.ranks.iter().map(|r| r.step_id.as_str()).collect();
    assert_eq!(ids, ["b", "a", "c", "join"]);
    assert_ne!(plan.plan_digest, bare.plan_digest);
    assert_eq!(plan.plan_digest, compute_plan_digest(&plan));
    assert_eq!(without_derived(&plan), bare);

    let mut turned = plan.clone();
    turned.start_order.as_mut().unwrap().ranks.swap(0, 1);
    assert_ne!(compute_plan_digest(&turned), plan.plan_digest);
    // The declared order of the steps changes neither the ranks nor the digest.
    let mut reversed = proposal();
    let mut tasks = reversed.tasks.as_slice().to_vec();
    tasks.reverse();
    reversed.tasks = BoundedVec::new(tasks).unwrap();
    let mut other = plan_explicit_tasks(&reversed).unwrap();
    attach_run_settings(&mut other, Vec::new()).unwrap();
    assert_eq!(other.plan_digest, plan.plan_digest);
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.25
#[test]
fn a_step_states_its_wish_and_the_digest_covers_the_level() {
    use medulla_method_contract::reasoning::{ReasoningWish, SettingReason, StepReasoning};
    let wish = StepReasoning {
        wish: ReasoningWish::Most,
        model_profile: Some("large".into()),
    };
    let with = |change: &dyn Fn(&mut TaskPlanTask)| {
        let mut proposal = proposal();
        let mut tasks = proposal.tasks.as_slice().to_vec();
        change(&mut tasks[1]);
        proposal.tasks = BoundedVec::new(tasks).unwrap();
        plan_explicit_tasks(&proposal)
    };
    let bare = plan_explicit_tasks(&proposal()).unwrap();
    let mut plan = with(&|task| task.reasoning = Some(wish.clone())).unwrap();
    assert_ne!(plan.input_digest, bare.input_digest);
    let level = |value: &str| {
        vec![StepSetting {
            task_id: "c".into(),
            setting: ReasoningSetting {
                wish: Some(ReasoningWish::Most),
                value: Some(value.into()),
                reason: SettingReason::AsWished,
            },
        }]
    };
    attach_run_settings(&mut plan, level("high")).unwrap();
    let mut lower = plan.clone();
    attach_run_settings(&mut lower, level("low")).unwrap();
    assert_ne!(plan.plan_digest, lower.plan_digest);
    let text = serde_json::to_string(&plan).unwrap();
    assert_eq!(serde_json::from_str::<TaskPlan>(&text).unwrap(), plan);

    // A step that no model runs has no reasoning, and an exact wish names its value.
    let refused = with(&|task| {
        task.reasoning = Some(wish.clone());
        task.call = tool("c", &["b"], serde_json::json!({})).call;
    })
    .unwrap_err();
    assert!(refused.starts_with(STEP_KIND_CONFLICT), "{refused}");
    let refused = with(&|task| {
        task.reasoning = Some(StepReasoning {
            wish: ReasoningWish::Exact {
                value: String::new(),
            },
            model_profile: None,
        });
    })
    .unwrap_err();
    assert!(refused.starts_with("REASONING_VALUE_UNKNOWN"), "{refused}");
}

fn agent(digest: &str) -> StepAgent {
    StepAgent {
        agent_id: "reader".into(),
        version: "1.0.0".into(),
        definition_digest: digest.into(),
    }
}

fn wide_plan(count: usize) -> TaskPlanProposal {
    let ids: Vec<String> = (0..count - 1).map(|i| format!("t{i:05}")).collect();
    let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
    let mut tasks: Vec<TaskPlanTask> = ids.iter().map(|id| task(id, &[])).collect();
    tasks.push(task("out", &ids));
    TaskPlanProposal {
        tasks: BoundedVec::new(tasks).unwrap(),
        output_task_id: "out".into(),
        max_concurrency: 256,
        max_steps: count as u16,
        final_artifact: None,
    }
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.27
#[test]
fn the_bounds_are_values_of_the_policy_and_the_plan_says_which() {
    use medulla_decision_statistical_types::decision::knob_families::task_plan as knobs;
    use medulla_decision_statistical_types::decision::knobs::KnobValue;
    let mut policy =
        medulla_decision_statistical_types::decision::policy::DecisionPolicy::engine_default();
    assert_eq!(PlanLimits::from_policy(&policy), PlanLimits::default());
    let plan = plan_explicit_tasks(&wide_plan(1_000)).unwrap();
    assert_eq!((plan.total_tasks, plan.max_concurrency), (1_000, 256));
    assert_eq!(plan.limits, Some(PlanLimits::default()));
    let refused = plan_explicit_tasks(&wide_plan(1_001)).unwrap_err();
    assert!(
        refused.starts_with("PLAN_BOUNDS: 1001 tasks")
            && refused.contains("allows 1000 (task_plan.max_tasks)"),
        "{refused}"
    );

    policy
        .knobs
        .insert(knobs::MAX_TASKS.knob_name(), KnobValue::Integer(3));
    let tight = PlanLimits::from_policy(&policy);
    assert!(plan_tasks_within(&proposal(), &tight)
        .unwrap_err()
        .contains("allows 3 (task_plan.max_tasks)"));
    policy
        .knobs
        .insert(knobs::MAX_TASKS.knob_name(), KnobValue::Integer(10_000));
    let large = PlanLimits::from_policy(&policy);
    let more = plan_tasks_within(&wide_plan(1_001), &large).unwrap();
    assert_eq!(more.limits, Some(large));
    // The same plan under other bounds has another policy digest and another plan digest.
    let held = plan_tasks_within(&proposal(), &large).unwrap();
    let usual = plan_explicit_tasks(&proposal()).unwrap();
    assert_ne!(held.policy_digest, usual.policy_digest);
    assert_ne!(held.plan_digest, usual.plan_digest);
    // Bounds that no policy can state are refused, wherever a plan comes from.
    let beyond = PlanLimits {
        max_tasks: 10_001,
        ..large
    };
    assert!(plan_tasks_within(&proposal(), &beyond)
        .unwrap_err()
        .starts_with("PLAN_BOUNDS"));
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.27
#[test]
fn a_plan_of_the_largest_size_is_ordered_without_copies_of_its_ways() {
    let count = 10_000;
    let limits = PlanLimits {
        max_tasks: count as u16,
        ..PlanLimits::default()
    };
    let chain = TaskPlanProposal {
        tasks: BoundedVec::new(
            (0..count)
                .map(|i| TaskPlanTask {
                    duration_ms: Some(1),
                    priority_weight: Some(1),
                    ..if i == 0 {
                        task("t00000", &[])
                    } else {
                        task(&format!("t{i:05}"), &[&format!("t{:05}", i - 1)])
                    }
                })
                .collect(),
        )
        .unwrap(),
        output_task_id: format!("t{:05}", count - 1),
        max_concurrency: 1,
        max_steps: count as u16,
        final_artifact: None,
    };
    let mut plan = plan_tasks_within(&chain, &limits).unwrap();
    attach_run_settings(&mut plan, Vec::new()).unwrap();
    attach_critical_chain(&mut plan, &CriticalPathKnobs { weight_scale: 1 }).unwrap();
    let held = plan.critical_chain.unwrap();
    assert_eq!(held.critical_chain_step_ids.len(), count);
    assert_eq!(held.total_weight_units, count as u64);
}

// spec: MEDULLA-DECISION-ENGINE-R134.111.26
#[test]
fn the_agent_of_a_step_and_whether_it_changes_something_are_in_the_digest() {
    let with = |change: &dyn Fn(&mut TaskPlanTask)| {
        let mut input = proposal();
        let mut tasks = input.tasks.as_slice().to_vec();
        change(&mut tasks[0]);
        input.tasks = BoundedVec::new(tasks).unwrap();
        plan_explicit_tasks(&input)
    };
    let digests: std::collections::BTreeSet<String> = [
        with(&|_| ()),
        with(&|task| task.agent = Some(agent("d1"))),
        with(&|task| task.agent = Some(agent("d2"))),
        with(&|task| task.changes = Some(true)),
        with(&|task| task.changes = Some(false)),
    ]
    .into_iter()
    .map(|plan| plan.unwrap().plan_digest)
    .collect();
    assert_eq!(digests.len(), 5);
    for broken in [
        StepAgent {
            agent_id: " ".into(),
            ..agent("d1")
        },
        StepAgent {
            version: String::new(),
            ..agent("d1")
        },
        agent(""),
    ] {
        assert!(with(&|task| task.agent = Some(broken.clone()))
            .unwrap_err()
            .starts_with("PLAN_AGENT_INVALID: "));
    }
    // No model runs a tool step.
    let refused = with(&|task| {
        *task = TaskPlanTask {
            agent: Some(agent("d1")),
            ..tool(&task.task_id, &[], serde_json::json!({}))
        }
    });
    assert!(refused.unwrap_err().starts_with("STEP_KIND_CONFLICT: "));
}
