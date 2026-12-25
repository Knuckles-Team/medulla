//! L2 — tag-based column masking + row filters: the ONE plan rewrite — all four
//! mask methods, one exempt principal and one row filter
//! (MEDULLA-FEDERATED-QUERY-R706.2).

use medulla_exec_incremental::policy_mask::{
    apply_policies, MaskMethod, MaskPolicy, PolicySet, PrincipalRef, RowFilterPolicy,
};
use medulla_query_types::wire::{AppliedPolicy, PolicyKind};
use medulla_query_types::wire::{Op, Plan, Pred};

/// A canonical plan: source, a tenant filter, then the projection under test.
fn plan_with_projection(channels: &[&str]) -> Plan {
    Plan::new(vec![
        Op::Scan {
            label: "Person".into(),
        },
        Op::Filter {
            preds: vec![Pred::Eq {
                prop: "tenant".into(),
                value: "acme".into(),
            }],
        },
        Op::Project {
            channels: channels.iter().map(|c| c.to_string()).collect(),
        },
    ])
}

/// Four mask methods on four tags, one extra tag exempt for `role:dpo`, and one
/// row filter.
fn policy_set() -> PolicySet {
    PolicySet {
        masks: vec![
            MaskPolicy {
                tag: "pii.email".into(),
                principals_exempt: Vec::new(),
                method: MaskMethod::Null,
            },
            MaskPolicy {
                tag: "pii.ssn".into(),
                principals_exempt: Vec::new(),
                method: MaskMethod::Hash,
            },
            MaskPolicy {
                tag: "pii.dob".into(),
                principals_exempt: Vec::new(),
                method: MaskMethod::Partial,
            },
            MaskPolicy {
                tag: "pii.home".into(),
                principals_exempt: Vec::new(),
                method: MaskMethod::Redact,
            },
            MaskPolicy {
                tag: "pii.notes".into(),
                principals_exempt: vec!["role:dpo".into()],
                method: MaskMethod::Redact,
            },
        ],
        row_filters: vec![RowFilterPolicy {
            tag: "region.eu".into(),
            predicate: "region = 'eu'".into(),
        }],
        ..PolicySet::default()
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.1
#[test]
fn policies_round_trip() {
    let set = policy_set();
    let json = serde_json::to_string(&set).unwrap();
    assert_eq!(serde_json::from_str::<PolicySet>(&json).unwrap(), set);
}

// spec: MEDULLA-FEDERATED-QUERY-R706.2
#[test]
fn masks_and_filters_rewrite_the_plan() {
    let mut plan = plan_with_projection(&[
        "pii.email",
        "pii.ssn",
        "pii.dob",
        "pii.home",
        "pii.notes",
        "plain",
    ]);
    let set = policy_set();
    let principal = PrincipalRef::from("role:dpo");
    let applied = apply_policies(&mut plan, &set, &principal);

    // The evidence records: one per applied mask + one per row filter — and no
    // masked value rides on a record.
    let masks: Vec<&AppliedPolicy> = applied
        .iter()
        .filter(|a| a.kind == PolicyKind::Mask)
        .collect();
    assert_eq!(
        masks.len(),
        4,
        "the exempt principal's column is not masked"
    );
    assert!(applied
        .iter()
        .any(|a| a.kind == PolicyKind::RowFilter && a.tag == "region.eu"));

    // All four methods land as mask expressions; the exempt column and the
    // untagged column stand raw.
    let channels = match &plan.ops[2] {
        Op::Project { channels } => channels.clone(),
        _ => panic!("projection lost"),
    };
    assert_eq!(
        channels,
        vec![
            "NULL",
            "SHA256(pii.ssn)",
            "MASK_PARTIAL(pii.dob)",
            "'[REDACTED]'",
            "pii.notes",
            "plain",
        ]
    );

    // The row filter is no step of the plan: the executor judges it on the rows of a source.
    assert_eq!(plan.ops.len(), 3);
}

/// Three open and three hidden rows of each label the sample operators name.
fn rows() -> medulla_graph_core::graph::GraphView {
    let core = medulla_graph_core::graph::GraphCore::new();
    for at in 0..12 {
        let region = ["eu", "us"][at % 2];
        let label = ["Doc", "Event"][at / 2 % 2];
        let row = serde_json::json!({
            "type": label, "region": region, "year": 2025, "valid_from": 0,
        });
        core.add_node(
            format!("{region}{at}"),
            rmp_serde::to_vec_named(&row).unwrap(),
        );
    }
    core.analysis_snapshot()
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn every_source_of_a_plan_is_filtered_wherever_it_stands() {
    use medulla_exec::exec::{Driver, SerialDriver};
    use medulla_exec_incremental::exec::PlanCtx;
    use medulla_query_types::wire::{uql_sample_op, OpKind};
    let mut set = policy_set();
    set.masks.clear();
    let (view, semantic) = (rows(), Default::default());
    let ctx = PlanCtx::new(&view, &semantic).with_policies(&set);
    let mut admitted = Vec::new();
    for kind in OpKind::all() {
        let ops = vec![Op::ScanAll {}, uql_sample_op(kind), Op::ScanAll {}];
        if set.check_plan(&Plan::new(ops.clone()), "agent").is_ok() {
            admitted.push(kind.name());
        }
        // Each prefix, whether the plan is admitted or not: an op that answers, answers open rows.
        for ops in [&ops[1..2], &ops[..2], &ops[..]] {
            let answered = SerialDriver.run(ops, &ctx).map(|rows| rows.ids());
            let ids = answered.unwrap_or_default();
            assert!(
                ids.iter().all(|id| id.starts_with("eu")),
                "{ops:?}: {ids:?}"
            );
        }
    }
    // Each of these passes on rows it is given, or is a scan. Another one needs a reason here.
    admitted.sort_unstable();
    assert_eq!(
        admitted,
        [
            "Filter",
            "Limit",
            "Order",
            "Project",
            "RequireNonEmpty",
            "Scan",
            "ScanAll",
            "Skip"
        ]
    );
}

/// The ids `ops` answer under the one row filter `predicate`, or the refusal.
fn filtered(
    view: &medulla_graph_core::graph::GraphView,
    predicate: &str,
    ops: Vec<Op>,
    nodes: Option<usize>,
) -> Result<Vec<String>, String> {
    let mut set = policy_set();
    set.masks.clear();
    set.row_filters[0].predicate = predicate.into();
    let semantic = Default::default();
    let budget = medulla_exec_incremental::budget::Budget {
        max_interactive_nodes: nodes,
        ..Default::default()
    };
    let ctx = medulla_exec_incremental::exec::PlanCtx::new(view, &semantic)
        .with_policies(&set)
        .with_budget(budget);
    medulla_exec::exec::execute(&Plan::new(ops), &ctx).map(|rows| rows.ids())
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn the_node_budget_counts_no_hidden_row() {
    // Six of the twelve rows are open: five scans of them meet a budget of thirty, six do not.
    let scans = |count: usize| vec![Op::ScanAll {}; count];
    let run = |count| filtered(&rows(), "region = 'eu'", scans(count), Some(30));
    assert_eq!(run(5).unwrap().len(), 6);
    assert!(run(6).unwrap_err().starts_with("QUERY_BUDGET_EXCEEDED"));
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn a_row_filter_reads_the_id_of_the_node_and_whole_numbers() {
    let core = medulla_graph_core::graph::GraphCore::new();
    for (id, named, serial) in [
        ("open", "x", 9_007_199_254_740_993_u64),
        ("closed", "open", 9_007_199_254_740_992),
    ] {
        let row = serde_json::json!({ "type": "Doc", "id": named, "serial": serial });
        core.add_node(id.into(), rmp_serde::to_vec_named(&row).unwrap());
    }
    let view = core.analysis_snapshot();
    for predicate in [
        "id = 'open'",
        "\"id\" = 'open'",
        "id <> 'closed'",
        "serial = 9007199254740993",
        "serial > 9007199254740992",
    ] {
        for first in [Op::ScanAll {}, Op::Filter { preds: Vec::new() }] {
            let ids = filtered(&view, predicate, vec![first], None).unwrap();
            assert_eq!(ids, ["open"], "{predicate}");
        }
    }
    // A filter that is no condition on a row keeps none.
    for predicate in ["id LIKE 'o%'", "id <> \"closed\""] {
        let ids = filtered(&view, predicate, vec![Op::ScanAll {}], None).unwrap();
        assert!(ids.is_empty(), "{predicate}");
    }
    // A name in another case is another column, which no row has.
    let ids = filtered(&view, "ID = 'open'", vec![Op::ScanAll {}], None).unwrap();
    assert!(ids.is_empty());
}
