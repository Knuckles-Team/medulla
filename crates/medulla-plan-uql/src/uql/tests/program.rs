//! Statements (UQL-11): version pragma, EXPLAIN/PROFILE, LET/FROM/JOIN DAGs.

use medulla_exec_incremental::dag::JoinKind;
use medulla_method_contract::contract::UqlCode;
use medulla_query_types::wire::Op;
use medulla_uql::print::{dag_to_uql, statement_to_uql};
use medulla_uql::{parse, parse_statement, Body, DagNode, Mode, Params};

fn stmt(src: &str) -> medulla_uql::Statement {
    parse_statement(src, &Params::new()).unwrap()
}

#[test]
fn version_pragma_and_modes() {
    let s = stmt("UQL 1; EXPLAIN MATCH (:Doc) |> LIMIT 2");
    assert_eq!((s.version, s.mode), (1, Mode::Explain));
    assert_eq!(stmt("PROFILE MATCH ()").mode, Mode::Profile);
    // `EXPLAIN BELIEF` is the epistemic stage, not the EXPLAIN mode.
    let belief = parse_statement("EXPLAIN BELIEF 'c1'", &Params::new());
    if cfg!(feature = "epistemic") {
        assert_eq!(belief.unwrap().mode, Mode::Run);
    } else {
        assert_eq!(belief.unwrap_err().code, UqlCode::FeatureNotInBuild);
    }
    let v2 = parse_statement("UQL 2; MATCH ()", &Params::new()).unwrap_err();
    assert_eq!(v2.code, UqlCode::UnsupportedVersion);
    assert_eq!(
        parse("EXPLAIN MATCH ()").unwrap_err().code,
        UqlCode::StatementNotPipeline
    );
}

// spec: MEDULLA-FEDERATED-QUERY-R044
#[cfg(feature = "federation")]
#[test]
fn federation_budget_hint_is_typed_and_cannot_disappear_in_pipeline_parse() {
    use medulla_exec_incremental::budget::FederationBudget;
    let text =
        "PROFILE FEDERATION BUDGET (REQUESTS=2, ROWS=9, BIND_KEYS=3, WALL_MS=40) FOREIGN 'safe'";
    let parsed = stmt(text);
    assert_eq!(
        parsed.federation_budget,
        Some(FederationBudget {
            max_requests: 2,
            max_rows: 9,
            max_bind_keys: 3,
            max_wall_ms: 40,
            max_scan_bytes: u64::MAX,
        })
    );
    assert_eq!(stmt(&statement_to_uql(&parsed).unwrap()), parsed);
    assert_eq!(parse(text).unwrap_err().code, UqlCode::StatementNotPipeline);
    let repeated = parse_statement(
        "PROFILE FEDERATION BUDGET (ROWS=1, ROWS=2) FOREIGN 'safe'",
        &Params::new(),
    )
    .unwrap_err();
    assert_eq!(repeated.code, UqlCode::UnexpectedToken);
    let bad = parse_statement(
        "PROFILE FEDERATION BUDGET (ROWS=-1) FOREIGN 'safe'",
        &Params::new(),
    )
    .unwrap_err();
    assert_eq!(bad.code, UqlCode::ExpectedInteger);
}

#[test]
fn let_from_join_builds_a_dag_in_first_reference_order() {
    let s = stmt(
        "LET docs = MATCH (:Doc) WHERE year > 2020;\n\
         LET cited = FROM docs |> TRAVERSE -[:CITES]->;\n\
         JOIN docs, cited |> LIMIT 5",
    );
    let Body::Dag(nodes) = s.body else {
        panic!("expected a DAG")
    };
    assert_eq!(nodes.len(), 4);
    assert_eq!(nodes[0].inputs, Vec::<usize>::new());
    assert_eq!(nodes[1].inputs, vec![0]);
    assert!(matches!(nodes[2].op, Op::Traverse { .. }));
    assert_eq!(nodes[2].inputs, vec![1]);
    assert_eq!(
        nodes[3],
        DagNode {
            op: Op::Limit { k: 5 },
            inputs: vec![1, 2],
            join: JoinKind::Inner,
            labels: vec!["docs".to_string(), "cited".to_string()],
            aliases: Vec::new(),
        }
    );
    // … and the printer reproduces the program exactly.
    let text = dag_to_uql(&nodes).unwrap();
    assert_eq!(stmt(&text).body, Body::Dag(nodes));
}

#[test]
fn binding_errors_are_typed() {
    let unknown = parse_statement("FROM nope |> LIMIT 1", &Params::new()).unwrap_err();
    assert_eq!(unknown.code, UqlCode::UnknownBinding);
    let dup = parse_statement("LET a = MATCH (); LET a = MATCH (); FROM a", &Params::new());
    assert_eq!(dup.unwrap_err().code, UqlCode::DuplicateBinding);
    let unused = parse_statement("LET a = MATCH (); MATCH (:X)", &Params::new());
    assert_eq!(unused.unwrap_err().code, UqlCode::UnusedBinding);
    let join_needs_stage = parse_statement(
        "LET a = MATCH (); LET b = MATCH (); JOIN a, b",
        &Params::new(),
    );
    assert_eq!(join_needs_stage.unwrap_err().code, UqlCode::UnexpectedToken);
}

#[cfg(feature = "text")]
#[test]
fn fuse_inlines_named_bindings_as_branches() {
    let s = stmt("LET v = RANK BY ~[1, 0]; LET t = TEXT 'q'; MATCH (:Doc) |> FUSE (v, t)");
    let Body::Pipeline(plan) = &s.body else {
        panic!("FUSE-only bindings keep the program linear")
    };
    assert_eq!(
        plan.ops[1],
        Op::FuseRrf {
            branches: vec![
                vec![Op::Rank {
                    query: vec![1.0, 0.0]
                }],
                vec![Op::RankText { query: "q".into() }]
            ],
            k: 0.0
        }
    );
    assert_eq!(
        medulla_uql::print::statement_to_uql(&s).map(|t| stmt(&t).body),
        Ok(s.body.clone())
    );
}

#[test]
fn a_transform_at_the_head_warns() {
    let s = stmt("LIMIT 5");
    assert_eq!(s.warnings.len(), 1);
    assert!(stmt("MATCH () |> LIMIT 5").warnings.is_empty());
}

/// `WITH PROOF` / `WITH KNOWLEDGE` (EH-448/EH-450): parsed once each, printed back
/// canonically, and never a plain pipeline.
#[test]
fn row_annotations_parse_print_and_are_not_plain_pipelines() {
    let s = stmt("MATCH (:Doc) |> LIMIT 3 WITH PROOF, KNOWLEDGE (year, `node type`)");
    assert!(s.annotations.proof);
    assert_eq!(
        s.annotations.knowledge,
        Some(vec!["year".to_string(), "node type".to_string()])
    );
    let printed = statement_to_uql(&s).unwrap();
    assert_eq!(stmt(&printed), s, "{printed}");
    assert_eq!(
        stmt("MATCH () WITH KNOWLEDGE").annotations.knowledge,
        Some(vec![])
    );
    assert_eq!(
        parse("MATCH () WITH PROOF").unwrap_err().code,
        UqlCode::StatementNotPipeline
    );
    let twice = parse_statement("MATCH () WITH PROOF, PROOF", &Params::new()).unwrap_err();
    assert!(twice.msg.contains("already"), "{}", twice.msg);
    let unknown = parse_statement("MATCH () WITH NOTHING", &Params::new()).unwrap_err();
    assert!(unknown.expected.contains(&"`PROOF`".to_string()));
}

// spec: MEDULLA-FEDERATED-QUERY-R758.1
// spec: MEDULLA-FEDERATED-QUERY-R758.2
#[test]
fn join_heads_carry_their_kind_and_the_binding_names() {
    for (head, kind) in [
        ("JOIN", JoinKind::Inner),
        ("LEFT JOIN", JoinKind::Left),
        ("ANTI JOIN", JoinKind::Anti),
    ] {
        let s = stmt(&format!(
            "LET a = MATCH (:X); LET b = MATCH (:Y); {head} a, b |> LIMIT 5"
        ));
        let Body::Dag(nodes) = s.body else {
            panic!("expected a DAG")
        };
        let join = nodes.last().expect("the join node is the sink");
        assert_eq!(join.join, kind, "{head}");
        assert_eq!(join.labels, vec!["a".to_string(), "b".to_string()]);
        let text = dag_to_uql(&nodes).unwrap();
        assert_eq!(stmt(&text).body, Body::Dag(nodes), "{head}: {text}");
    }
    let lone = parse_statement("LET a = MATCH (:X); LEFT a, a |> LIMIT 1", &Params::new());
    assert_eq!(lone.unwrap_err().code, UqlCode::UnexpectedToken);
}

// spec: MEDULLA-FEDERATED-QUERY-R758.3
#[cfg(feature = "federation")]
#[test]
fn a_return_alias_names_the_cell_one_join_input_supplied() {
    let s = stmt(
        "LET s0 = FOREIGN SCAN 'gitlab'; LET s1 = FOREIGN SCAN 'github'; \
         JOIN s0, s1 |> RETURN s0.headCommit AS gitlabHead, s1.headCommit AS githubHead \
         |> LIMIT 5",
    );
    let Body::Dag(nodes) = s.body else {
        panic!("expected a DAG")
    };
    let returned = nodes
        .iter()
        .find(|node| !node.aliases.is_empty())
        .expect("the RETURN node carries the aliases");
    assert_eq!(returned.aliases.len(), 2);
    assert_eq!(returned.aliases[0].binding, "s0");
    assert_eq!(returned.aliases[0].source_cell, "gitlab.headCommit");
    assert_eq!(returned.aliases[1].source_cell, "github.headCommit");
    assert_eq!(returned.aliases[1].name, "githubHead");
    let dag = medulla_uql::to_plan_dag(&nodes);
    let executed = dag
        .nodes
        .iter()
        .find(|node| !node.aliases.is_empty())
        .expect("the executor node carries the resolved aliases");
    assert_eq!(
        executed.aliases,
        vec![
            ("gitlab.headCommit".to_string(), "gitlabHead".to_string()),
            ("github.headCommit".to_string(), "githubHead".to_string()),
        ]
    );
    let text = dag_to_uql(&nodes).unwrap();
    assert_eq!(stmt(&text).body, Body::Dag(nodes), "{text}");
}

// spec: MEDULLA-FEDERATED-QUERY-R758.3
#[cfg(feature = "federation")]
#[test]
fn a_return_alias_outside_a_join_of_scanned_sources_is_refused() {
    for src in [
        // The binding is not an input of the join.
        "LET s0 = FOREIGN SCAN 'a'; LET s1 = FOREIGN SCAN 'b'; \
         JOIN s0, s1 |> RETURN s2.x AS y",
        // No join starts the pipeline.
        "FOREIGN SCAN 'a' |> RETURN s0.x AS y",
        // The binding is not one scan of a registered source.
        "LET s0 = MATCH (:X); LET s1 = FOREIGN SCAN 'b'; JOIN s0, s1 |> RETURN s0.x AS y",
    ] {
        let error = parse_statement(src, &Params::new()).unwrap_err();
        assert_eq!(error.code, UqlCode::UnknownBinding, "{src}");
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R758.3
// `to_plan_dag` is the `query` feature's lowering of a DAG to the executor's plan.
#[cfg(feature = "query")]
#[test]
fn a_return_alias_names_the_derived_column_of_a_join_side() {
    for (head, column, derived) in [
        ("LEFT JOIN", "present", "present_b"),
        ("ANTI JOIN", "missing", "missing_b"),
    ] {
        let s = stmt(&format!(
            "LET a = MATCH (:X); LET b = MATCH (:Y); {head} a, b |> RETURN b.{column} AS flag"
        ));
        let Body::Dag(nodes) = s.body else {
            panic!("expected a DAG")
        };
        let returned = nodes.last().expect("the RETURN node is the sink");
        assert_eq!(returned.aliases[0].source_cell, derived, "{head}");
        let dag = medulla_uql::to_plan_dag(&nodes);
        assert_eq!(
            dag.nodes.last().unwrap().aliases,
            vec![(derived.to_string(), "flag".to_string())]
        );
        let text = dag_to_uql(&nodes).unwrap();
        assert_eq!(stmt(&text).body, Body::Dag(nodes), "{head}: {text}");
    }
    // The first input is the row's own side, and an inner join has no derived column.
    for src in [
        "LET a = MATCH (:X); LET b = MATCH (:Y); LEFT JOIN a, b |> RETURN a.present AS flag",
        "LET a = MATCH (:X); LET b = MATCH (:Y); ANTI JOIN a, b |> RETURN a.missing AS flag",
    ] {
        let error = parse_statement(src, &Params::new()).unwrap_err();
        assert_eq!(error.code, UqlCode::UnknownBinding, "{src}");
    }
}
