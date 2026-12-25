//! Property-based query-surface proofs (CONCEPT:MEDULLA-KG.compute.medulla-188). A constrained proptest
//! generator emits RANDOM but VALID UQL pipelines (the generator only assembles
//! grammatically legal op sequences), and we assert the invariants a unified query
//! engine must never violate:
//!
//!  * **no panic / no inconsistent state** — every generated valid UQL parses AND
//!    executes to a well-formed `RowSet` (unique ids);
//!  * **determinism / snapshot isolation** — the SAME plan over the SAME immutable
//!    snapshot yields the byte-identical `RowSet` across repeated executions (reads are
//!    a pure function of the snapshot — the read-side of snapshot isolation);
//!  * **`LIMIT` after `RANK` is a stable prefix** — `[… Rank, Limit k]` is exactly the
//!    first `k` rows of `[… Rank]`;
//!  * **`FILTER` and `AS OF` commute** — both only drop rows, so `[Filter, AsOf]` and
//!    `[AsOf, Filter]` agree as sets;
//!  * **an empty intermediate stays empty** — a random plan answers what a simple reference
//!    answers, with and without a row filter.

use crate::common;

use common::*;
use medulla_exec::exec::execute;
use medulla_exec_incremental::exec::PlanCtx;
use medulla_query_types::wire::{Op, Plan, Pred};
use proptest::prelude::*;

// ── a constrained generator of VALID UQL pipeline text ───────────────────────

fn label_strategy() -> impl Strategy<Value = &'static str> {
    prop_oneof![Just("Doc"), Just("Tool"), Just("NoSuchLabel")]
}

/// One legal pipeline stage rendered to UQL text. Every arm is grammatically valid on
/// its own, so any concatenation with `|>` is a valid pipeline.
fn stage_strategy() -> impl Strategy<Value = String> {
    prop_oneof![
        // TRAVERSE with a well-formed hop range (max ≥ min, enforced by construction).
        (0usize..3, 0usize..3)
            .prop_map(|(min, d)| { format!("TRAVERSE -[:CITES]->{{{},{}}}", min, min + d) }),
        // RANK with an inline 4-component literal vector. Components are kept
        // NON-NEGATIVE: the UQL RANK-vector parser rejects a leading `-` (a real surface
        // limitation — the builder/wire accept negatives; tracked as MEDULLA-404 in
        // docs/north_star.md), so a negative here would make the generated UQL invalid.
        (0.0f64..2.0, 0.0f64..2.0, 0.0f64..2.0, 0.0f64..2.0)
            .prop_map(|(a, b, c, d)| format!("RANK BY ~[{a:.4},{b:.4},{c:.4},{d:.4}]")),
        // Graph-native rerankers.
        Just("RERANK MENTIONS".to_string()),
        Just("RERANK NODE_DISTANCE FROM d1".to_string()),
        (0.0f64..1.0, 1usize..6).prop_map(|(l, k)| format!("RERANK MMR {l:.3} {k}")),
        // A later-stage relational filter.
        (2000i64..2030).prop_map(|y| format!("WHERE year > {y}")),
        (2000i64..2030).prop_map(|y| format!("WHERE year < {y}")),
        // Time context ops.
        (0u64..2_000_000_000).prop_map(|ts| format!("AS OF @{ts}")),
        (1u64..7200).prop_map(|s| format!("WINDOW {s}")),
        // LIMIT. A row count is drawn from 1 upward: these pipelines are all valid, and a
        // ranked step asked for zero rows is refused (MEDULLA-FEDERATED-QUERY-R039), which
        // `a_ranked_step_asked_for_zero_rows_is_refused` checks on its own.
        (1usize..20).prop_map(|k| format!("LIMIT {k}")),
    ]
}

fn pipeline_strategy() -> impl Strategy<Value = String> {
    (
        label_strategy(),
        prop::collection::vec(stage_strategy(), 0..6),
    )
        .prop_map(|(label, stages)| {
            let mut q = format!("MATCH (:{label})");
            for s in stages {
                q.push_str(" |> ");
                q.push_str(&s);
            }
            q
        })
}

// spec: MEDULLA-FEDERATED-QUERY-R039
/// MEDULLA-FEDERATED-QUERY-R039: a ranked step asked for zero rows is refused, not answered
/// with an empty set.
#[test]
fn a_ranked_step_asked_for_zero_rows_is_refused() {
    let (view, semantic) = build_docs();
    let plan =
        medulla_uql::parse("MATCH (:Doc) |> RANK BY ~[0.1000,0.2000,0.3000,0.4000] |> LIMIT 0")
            .expect("valid UQL");
    let ctx = PlanCtx::new(&view, &semantic);
    let refused = execute(&plan, &ctx).expect_err("RANK then LIMIT 0 must be refused");
    assert!(refused.starts_with("RETRIEVAL_K_INVALID"), "{refused}");
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    /// Any generated VALID UQL parses, executes without panic/error, and its `RowSet`
    /// has unique ids — the closed algebra never lands in an inconsistent state.
    #[test]
    fn valid_uql_parses_executes_and_is_wellformed(q in pipeline_strategy()) {
        let (view, semantic) = build_docs();
        let plan = medulla_uql::parse(&q).expect("generated UQL must be valid");
        let ctx = PlanCtx::new(&view, &semantic);
        let rs = execute(&plan, &ctx).expect("a valid plan must execute without error");
        let ids = rs.ids();
        let uniq: std::collections::HashSet<&String> = ids.iter().collect();
        prop_assert_eq!(uniq.len(), ids.len(), "RowSet ids must be unique");
    }

    /// Determinism / snapshot-isolation: the same plan over the same immutable snapshot
    /// yields the byte-identical RowSet on repeated execution. Reads are a pure function
    /// of the snapshot.
    #[test]
    fn execution_is_deterministic(q in pipeline_strategy()) {
        let (view, semantic) = build_docs();
        let plan = medulla_uql::parse(&q).expect("valid UQL");
        let ctx = PlanCtx::new(&view, &semantic);
        let a = execute(&plan, &ctx).unwrap();
        let b = execute(&plan, &ctx).unwrap();
        prop_assert_eq!(stable_rows(&a), stable_rows(&b), "same plan → same RowSet");
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(48))]

    /// `LIMIT` after `RANK` is a stable prefix: `[Scan, Rank, Limit k]` equals the first
    /// `k` rows of `[Scan, Rank]`. The optimizer/executor must never reorder or reshuffle
    /// a ranked result under a trailing LIMIT.
    #[test]
    fn limit_after_rank_is_stable_prefix(
        k in 0usize..8,
        qa in -2.0f64..2.0, qb in -2.0f64..2.0, qc in -2.0f64..2.0, qd in -2.0f64..2.0,
    ) {
        let (view, semantic) = build_docs();
        let ctx = PlanCtx::new(&view, &semantic);
        let q = vec![qa as f32, qb as f32, qc as f32, qd as f32];

        let ranked = execute(
            &Plan::new(vec![Op::Scan { label: "Doc".into() }, Op::Rank { query: q.clone() }]),
            &ctx,
        ).unwrap();
        let limited = execute(
            &Plan::new(vec![
                Op::Scan { label: "Doc".into() },
                Op::Rank { query: q },
                Op::Limit { k },
            ]),
            &ctx,
        );
        if k == 0 {
            // MEDULLA-FEDERATED-QUERY-R039: a ranked step asked for k = 0 rows is refused.
            let refused = limited.expect_err("RANK then LIMIT 0 must be refused");
            prop_assert!(refused.starts_with("RETRIEVAL_K_INVALID"), "{}", refused);
            return Ok(());
        }
        let limited = limited.unwrap();

        let expected: Vec<String> = ranked.ids().into_iter().take(k).collect();
        prop_assert_eq!(limited.ids(), expected, "LIMIT k must be the first k ranked rows");
    }

    /// `FILTER` and `AS OF` commute: both only drop rows, so either order yields the SAME
    /// set, also when the first of them leaves nothing.
    #[test]
    fn filter_and_asof_commute(ts in 0u64..400, level in 0i64..12) {
        let (view, semantic) = build_events();
        let ctx = PlanCtx::new(&view, &semantic);
        let filter = Op::Filter { preds: vec![Pred::GtNum { prop: "level".into(), n: level as f64 }] };
        let asof = Op::AsOf { ts: ts as f64, axis: Default::default() };

        let fa = execute(
            &Plan::new(vec![Op::Scan { label: "Event".into() }, filter.clone(), asof.clone()]),
            &ctx,
        ).unwrap();
        let af = execute(
            &Plan::new(vec![Op::Scan { label: "Event".into() }, asof, filter]),
            &ctx,
        ).unwrap();

        prop_assert_eq!(ids_sorted(&fa), ids_sorted(&af), "FILTER and AS OF commute");
    }
}

/// The filter keeps nothing, so nothing is left for `AS OF`, in either order: a stage behind
/// another one narrows and never reads the graph again. The bare `AS OF` is the source.
// spec: MEDULLA-FEDERATED-QUERY-R022
#[test]
fn an_empty_intermediate_stays_empty() {
    let (view, semantic) = build_events();
    let ctx = PlanCtx::new(&view, &semantic);
    let scan = || Op::Scan {
        label: "Event".into(),
    };
    // level > 9 removes ALL events (max level is 9).
    let filter = Op::Filter {
        preds: vec![Pred::GtNum {
            prop: "level".into(),
            n: 9.0,
        }],
    };
    let asof = Op::AsOf {
        ts: 100.0,
        axis: Default::default(),
    };
    let run = |ops: Vec<Op>| execute(&Plan::new(ops), &ctx).unwrap();
    assert_eq!(ids_sorted(&run(vec![asof.clone()])), ["e1"]);
    assert!(run(vec![scan(), filter.clone(), asof.clone()]).is_empty());
    assert!(run(vec![scan(), asof, filter]).is_empty());
}

// ── Lane B: serial ≡ parallel driver equivalence (CONCEPT:MEDULLA-KG.query.parallel-runtime) ──
//
// The physical runtime is a PURE refactor: the rayon-morsel, memory-accounted, spilling
// `ParallelDriver` must produce the BYTE-IDENTICAL `RowSet` the Lane-0 `SerialDriver` does,
// for every valid plan. This proptest runs BOTH drivers over the SAME generated plan +
// snapshot and asserts identical `(id, score-bits)` rows in order. The parallel config is
// pinned to `threads: 4` (real multi-worker morsel batching of the row-parallel `AS OF`
// leg) AND `spill_bytes: Some(1)` (every intermediate exceeds the 1-byte budget → the spill
// disk round-trip fires on EACH stage) — so the equivalence holds under BOTH the morsel and
// the spill legs at once. Only compiled with `--features par-runtime`.
#[cfg(feature = "par-runtime")]
proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn serial_and_parallel_drivers_agree(q in pipeline_strategy()) {
        use medulla_exec::{exec::Driver, runtime::ParallelDriver, runtime::RuntimeConfig, exec::SerialDriver};

        let (view, semantic) = build_docs();
        let plan = medulla_uql::parse(&q).expect("valid UQL");
        let ctx = PlanCtx::new(&view, &semantic);

        // `plan_optimize` is identity in this tier, so routing the raw ops through each
        // driver isolates the DRIVER as the only variable.
        let serial = SerialDriver.run(&plan.ops, &ctx);
        let cfg = RuntimeConfig { threads: 4, spill_bytes: Some(1) };
        let parallel = ParallelDriver::new(cfg).run(&plan.ops, &ctx);
        let (serial, parallel) = match (serial, parallel) {
            (Ok(serial), Ok(parallel)) => (serial, parallel),
            (Err(serial), Err(parallel)) => {
                // MEDULLA-FEDERATED-QUERY-R039: a ranked step asked for k = 0 rows is refused,
                // and both drivers refuse it with the same code and text.
                prop_assert!(
                    serial.starts_with("RETRIEVAL_K_INVALID") && asks_zero_k(&q),
                    "a valid pipeline may only be refused for k = 0: {}: {}", serial, q
                );
                prop_assert_eq!(serial, parallel, "both drivers must refuse alike\n  UQL: {}", q);
                return Ok(());
            }
            (serial, parallel) => {
                prop_assert!(false, "the drivers must agree on refusal: serial {:?}, parallel {:?}\n  UQL: {}", serial.map(|_| ()), parallel.map(|_| ()), q);
                return Ok(());
            }
        };

        prop_assert_eq!(
            stable_rows(&serial),
            stable_rows(&parallel),
            "serial and parallel drivers must yield the byte-identical RowSet\n  UQL: {}", q
        );
    }
}

// ── random plans against a simple reference: the rows a plan answers ─────────────────

/// One node of the reference graph.
struct Item {
    id: &'static str,
    label: &'static str,
    region: &'static str,
    year: i64,
    from: u64,
    /// A text that is a number in every row but one of each region.
    zip: &'static str,
}

const fn item(
    id: &'static str,
    label: &'static str,
    region: &'static str,
    year: i64,
    from: u64,
    zip: &'static str,
) -> Item {
    Item {
        id,
        label,
        region,
        year,
        from,
        zip,
    }
}

/// In id order, which is the order of a scan. `XAlone` holds only rows a region filter hides.
const ITEMS: [Item; 7] = [
    item("n0", "X", "eu", 6, 0, "5"),
    item("n1", "X", "us", 2, 0, "hidden"),
    item("n2", "X", "eu", 4, 50, "7"),
    item("n3", "XAlone", "us", 5, 0, "8"),
    item("n4", "XAlone", "us", 1, 50, "hidden"),
    item("n5", "Y", "eu", 3, 50, "open"),
    item("n6", "Y", "us", 0, 0, "9"),
];

fn build_items(
    held: impl Fn(&Item) -> bool,
) -> (
    medulla_graph_core::graph::GraphView,
    medulla_semantic_index::semantic::SemanticStore,
) {
    let core = medulla_graph_core::graph::GraphCore::new();
    for item in ITEMS.iter().filter(|item| held(item)) {
        let row = serde_json::json!({
            "type": item.label, "region": item.region, "year": item.year,
            "valid_from": item.from, "zip": item.zip,
        });
        let mut row = row;
        if item.region == "us" {
            // A column no permitted row has, and one whose type only a hidden row widens.
            row["hidden_only"] = "hidden".into();
            row["level"] = "hidden".into();
        } else {
            row["level"] = item.year.into();
        }
        core.add_node(item.id.into(), blob(row));
    }
    let semantic = medulla_semantic_index::semantic::SemanticStore::new();
    (core.analysis_snapshot(), semantic)
}

fn by_year(descending: bool) -> Op {
    Op::Order {
        keys: vec![medulla_query_types::wire::OrderKey {
            field: "year".into(),
            descending,
        }],
    }
}

fn scan_step() -> impl Strategy<Value = Op> {
    prop_oneof![
        prop_oneof![Just("X"), Just("XAlone"), Just("Y"), Just("NoSuchLabel")].prop_map(|label| {
            Op::Scan {
                label: label.into(),
            }
        }),
        Just(Op::ScanAll {}),
    ]
}

fn narrowing_step() -> impl Strategy<Value = Op> {
    prop_oneof![
        (-1i64..8).prop_map(|n| Op::Filter {
            preds: vec![Pred::GtNum {
                prop: "year".into(),
                n: n as f64,
            }],
        }),
        prop_oneof![Just("eu"), Just("us"), Just("nowhere")].prop_map(|value| Op::Filter {
            preds: vec![Pred::Eq {
                prop: "region".into(),
                value: value.into(),
            }],
        }),
        (
            prop_oneof![Just("zip"), Just("level"), Just("hidden_only")],
            0i64..8
        )
            .prop_map(|(prop, n)| Op::Filter {
                preds: vec![Pred::GtNum {
                    prop: prop.into(),
                    n: n as f64,
                }],
            }),
        (0u64..80).prop_map(|ts| Op::AsOf {
            ts: ts as f64,
            axis: Default::default(),
        }),
    ]
}

/// A plan of any first step and up to six more. A first step that is no scan reads the graph in
/// no promised order, so an `ORDER BY` follows it.
fn plan_strategy() -> impl Strategy<Value = Vec<Op>> {
    let head = prop_oneof![
        3 => scan_step().prop_map(|op| vec![op]),
        1 => narrowing_step().prop_map(|op| vec![op, by_year(false)]),
    ];
    let step = prop_oneof![
        1 => scan_step(),
        4 => narrowing_step(),
        1 => (0usize..4).prop_map(|k| Op::Limit { k }),
        1 => (0u64..4).prop_map(|n| Op::Skip { n }),
        1 => any::<bool>().prop_map(by_year),
        1 => Just(Op::Project { channels: vec!["year".into()] }),
    ];
    (head, prop::collection::vec(step, 0..7)).prop_map(|(mut ops, more)| {
        ops.extend(more);
        ops
    })
}

/// The ids `ops` answer over a graph that holds only the items `held` admits.
fn reference(ops: &[Op], held: impl Fn(&Item) -> bool) -> Vec<String> {
    let all = || -> Vec<&Item> { ITEMS.iter().filter(|item| held(item)).collect() };
    let mut rows: Option<Vec<&Item>> = None;
    for op in ops {
        let given = rows.unwrap_or_else(all);
        rows = Some(match op {
            Op::Scan { label } => all().into_iter().filter(|i| i.label == label).collect(),
            Op::ScanAll {} => all(),
            Op::Filter { preds } => given
                .into_iter()
                .filter(|item| {
                    preds.iter().all(|pred| match pred {
                        Pred::GtNum { n, .. } => item.year as f64 > *n,
                        Pred::Eq { value, .. } => item.region == value,
                        other => panic!("no reference for {other:?}"),
                    })
                })
                .collect(),
            Op::AsOf { ts, .. } => given.into_iter().filter(|i| i.from as f64 <= *ts).collect(),
            Op::Limit { k } => given.into_iter().take(*k).collect(),
            Op::Skip { n } => given.into_iter().skip(*n as usize).collect(),
            Op::Order { keys } => {
                let mut sorted = given;
                sorted.sort_by_key(|i| if keys[0].descending { -i.year } else { i.year });
                sorted
            }
            Op::Project { .. } => given,
            other => panic!("no reference for {other:?}"),
        });
    }
    let rows = rows.unwrap_or_default();
    rows.into_iter().map(|item| item.id.to_string()).collect()
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(512))]

    // spec: MEDULLA-FEDERATED-QUERY-R022, MEDULLA-FEDERATED-QUERY-R706.13
    /// Every plan answers what the reference answers, in every executor: once a step leaves
    /// nothing, only a new scan makes rows. Under a row filter the answer is the one of a graph
    /// that holds the permitted rows alone.
    #[test]
    fn a_plan_answers_what_the_reference_answers(ops in plan_strategy()) {
        use medulla_exec_incremental::policy_mask::{PolicySet, RowFilterPolicy};
        let (view, semantic) = build_items(|_| true);
        let ctx = PlanCtx::new(&view, &semantic);
        // A condition that compares a text with a number may refuse, which the reference does not.
        let refusable = ops.iter().any(|op| matches!(op, Op::Filter { preds } if preds.iter()
            .any(|p| matches!(p, Pred::GtNum { prop, .. } if prop != "year"))));
        if !refusable {
            let want = reference(&ops, |_| true);
            let plan = Plan::new(ops.clone());
            prop_assert_eq!(&execute(&plan, &ctx).unwrap().ids(), &want);
            let serial = medulla_exec::exec::SerialDriver;
            let folded = medulla_exec::exec::Driver::run(&serial, &ops, &ctx).unwrap();
            prop_assert_eq!(&folded.ids(), &want);
            let dag = medulla_exec_incremental::dag::PlanDag::from(plan);
            let by_dag = medulla_exec::dag_exec::execute_dag(&dag, &ctx).unwrap();
            prop_assert_eq!(&by_dag.ids(), &want);
        }

        // `AS OF`, and a filter behind a cut of the rows, are refused under a policy, so the
        // governed plan goes without them.
        let mut cut = false;
        let mut governed: Vec<Op> = Vec::new();
        for op in ops {
            cut |= matches!(op, Op::Limit { .. } | Op::Skip { .. } | Op::Order { .. });
            if !matches!(op, Op::AsOf { .. }) && !(cut && matches!(op, Op::Filter { .. })) {
                governed.push(op);
            }
        }
        if matches!(governed.first(), None | Some(Op::Order { .. })) {
            governed.insert(0, Op::ScanAll {});
        }
        let policies = PolicySet {
            row_filters: vec![RowFilterPolicy {
                tag: "region.eu".into(),
                predicate: "region = 'eu'".into(),
            }],
            ..PolicySet::default()
        };
        let ctx = PlanCtx::new(&view, &semantic).with_policies(&policies);
        let plan = Plan::new(governed.clone());
        let got = execute(&plan, &ctx).map(|rows| rows.ids());
        if !refusable {
            prop_assert_eq!(&got, &Ok(reference(&governed, |item| item.region == "eu")));
        }
        // Rows and refusals are the ones of a graph that never held the hidden rows.
        let (view, semantic) = build_items(|item| item.region == "eu");
        let alone = execute(&plan, &PlanCtx::new(&view, &semantic)).map(|rows| rows.ids());
        prop_assert_eq!(got.is_err(), alone.is_err());
        prop_assert_eq!(got.ok(), alone.ok());
    }
}

/// A graph of `open` and `hidden` rows of the label and `others` of another one, half of them open.
/// `zip` is a number as a text in the open rows and none in the hidden ones.
fn sized_items(
    open: usize,
    hidden: usize,
    others: usize,
) -> [medulla_graph_core::graph::GraphView; 2] {
    let (all, permitted) = (
        medulla_graph_core::graph::GraphCore::new(),
        medulla_graph_core::graph::GraphCore::new(),
    );
    let mut add = |id: String, label: &str, is_open: bool, at: usize| {
        let (region, zip) = if is_open {
            ("eu", (at % 10).to_string())
        } else {
            ("us", "hidden".into())
        };
        let row =
            serde_json::json!({ "type": label, "region": region, "zip": zip, "year": at % 10 });
        if is_open {
            permitted.add_node(id.clone(), blob(row.clone()));
        }
        all.add_node(id, blob(row));
    };
    (0..open).for_each(|at| add(format!("open{at}"), "Z", true, at));
    (0..hidden).for_each(|at| add(format!("hidden{at}"), "Z", false, at));
    (0..others).for_each(|at| add(format!("other{at}"), "Other", at % 2 == 0, at));
    [all.analysis_snapshot(), permitted.analysis_snapshot()]
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
/// The run may reorder what is left of a plan when a count is far from its estimate. Sizes and
/// shares of the label make it do so; under a row filter answer and refusal stay those of the
/// permitted rows alone, whatever the order would have been.
#[test]
fn no_size_of_the_hidden_rows_changes_an_answer() {
    use medulla_exec::cost::{Cardinality, ModalityCardinality, PlanStats};
    use medulla_exec::optimizer::reoptimize_remaining;
    use medulla_exec_incremental::policy_mask::{PolicySet, RowFilterPolicy};
    use proptest::test_runner::{Config, TestRunner};
    let condition = |prop: &str, n: i64| Pred::GtNum {
        prop: prop.into(),
        n: n as f64,
    };
    // The label fills the graph nearly, or an eighth of it, or the hidden rows outnumber the rest.
    let sizes = prop_oneof![
        (40usize..80, 0usize..80, 0usize..4),
        (2usize..8, 1usize..8, 60usize..120),
        (1usize..4, 60usize..120, 0usize..8),
    ];
    let conditions = prop::collection::vec(
        (
            prop_oneof![Just("zip"), Just("year"), Just("region")],
            0i64..10,
        ),
        2..5,
    );
    let policies = PolicySet {
        row_filters: vec![RowFilterPolicy {
            tag: "region.eu".into(),
            predicate: "region = 'eu'".into(),
        }],
        ..PolicySet::default()
    };
    let reordered = std::cell::Cell::new(0);
    let mut runner = TestRunner::new(Config::with_cases(192));
    let checked = runner.run(
        &(sizes, conditions),
        |((open, hidden, others), conditions)| {
            let [all, permitted] = sized_items(open, hidden, others);
            let semantic = medulla_semantic_index::semantic::SemanticStore::new();
            let mut ops = vec![Op::Scan { label: "Z".into() }];
            ops.extend(conditions.iter().map(|(prop, n)| Op::Filter {
                preds: vec![match *prop {
                    "region" => Pred::Eq {
                        prop: "region".into(),
                        value: "eu".into(),
                    },
                    prop => condition(prop, *n),
                }],
            }));
            let ctx = PlanCtx::new(&all, &semantic);
            let card = ModalityCardinality::new(PlanStats::collect(&ctx));
            let estimate = card.rows_out(&ops[0], 0.0, &ctx);
            let counted = (open + hidden) as f64;
            if reoptimize_remaining(&ops[1..], estimate, counted, &card, &ctx) != ops[1..] {
                reordered.set(reordered.get() + 1);
            }
            let plan = Plan::new(ops);
            let ids = |answer: Result<medulla_exec_incremental::rowset::RowSet, String>| {
                answer.map(|rows| ids_sorted(&rows)).ok()
            };
            let governed = ids(execute(&plan, &ctx.clone().with_policies(&policies)));
            let alone = ids(execute(&plan, &PlanCtx::new(&permitted, &semantic)));
            prop_assert!(governed.is_some(), "a hidden row refused {plan:?}");
            prop_assert_eq!(governed, alone);
            Ok(())
        },
    );
    checked.unwrap();
    assert!(reordered.get() > 0, "no plan was one the run reorders");
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
/// A condition meets the rows its step was given, above any number of them: a text that is no
/// number refuses the comparison only where it stands in one of those rows.
#[test]
fn a_condition_meets_only_the_rows_it_is_given() {
    let core = medulla_graph_core::graph::GraphCore::new();
    for at in 0..3_000 {
        let row = serde_json::json!({ "type": "Open", "zip": "7", "at": at });
        core.add_node(format!("open{at}"), blob(row));
    }
    let row = serde_json::json!({ "type": "Other", "zip": "told-by-no-error" });
    core.add_node("other".into(), blob(row));
    let semantic = medulla_semantic_index::semantic::SemanticStore::new();
    let view = core.analysis_snapshot();
    let ctx = PlanCtx::new(&view, &semantic);
    let above = Op::Filter {
        preds: vec![Pred::GtNum {
            prop: "zip".into(),
            n: 5.0,
        }],
    };
    let scan = |label: &str| Op::Scan {
        label: label.into(),
    };
    let open = execute(&Plan::new(vec![scan("Open"), above.clone()]), &ctx).unwrap();
    assert_eq!(open.len(), 3_000);
    let refused = execute(&Plan::new(vec![scan("Other"), above]), &ctx).unwrap_err();
    assert!(refused.contains("told-by-no-error"), "{refused}");
}

// spec: MEDULLA-FEDERATED-QUERY-R022
/// Every operator of the plan language behind a step that left nothing: only one that opens a
/// source of its own may answer rows. An operator added later that does needs a reason here.
#[test]
fn only_a_source_makes_rows_behind_an_empty_step() {
    use medulla_query_types::wire::{uql_sample_op, OpKind};
    let (view, semantic) = build_items(|_| true);
    let ctx = PlanCtx::new(&view, &semantic);
    let nothing = Op::Scan {
        label: "NoSuchLabel".into(),
    };
    let mut made = Vec::new();
    for kind in OpKind::all() {
        let ops = vec![nothing.clone(), uql_sample_op(kind)];
        if execute(&Plan::new(ops), &ctx).is_ok_and(|rows| !rows.is_empty()) {
            made.push(kind.name());
        }
    }
    assert_eq!(made, ["ScanAll"]);
    // The operators that read the graph as the first step, each with an argument that finds rows.
    let first_steps = [
        Op::Filter { preds: Vec::new() },
        Op::AsOf {
            ts: 60.0,
            axis: Default::default(),
        },
        Op::BeliefAsOf { ts: 60.0 },
        Op::ExplainBelief {
            node_id: "n0".into(),
        },
        Op::FuseRrf {
            branches: vec![vec![Op::AsOf {
                ts: 60.0,
                axis: Default::default(),
            }]],
            k: 60.0,
        },
    ];
    for op in first_steps {
        let alone = execute(&Plan::new(vec![op.clone()]), &ctx).unwrap();
        assert!(!alone.is_empty(), "{op:?}");
        let behind = execute(&Plan::new(vec![nothing.clone(), op.clone()]), &ctx).unwrap();
        assert!(behind.is_empty(), "{op:?}: {:?}", behind.ids());
    }
}
