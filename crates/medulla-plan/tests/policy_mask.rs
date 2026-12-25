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
    let channels = match &plan.ops[3] {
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

    // The row filter stands next to the source, before the (tenant) filter of the plan.
    for (at, column, wanted) in [(1, "region", "eu"), (2, "tenant", "acme")] {
        let Op::Filter { preds } = &plan.ops[at] else {
            panic!("filter lost")
        };
        assert!(
            matches!(preds.as_slice(), [Pred::Eq { prop, value }] if prop == column && value == wanted)
        );
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R706.13
#[test]
fn every_source_of_a_plan_is_filtered_wherever_it_stands() {
    use medulla_query_types::wire::{uql_sample_op, OpKind};
    let mut set = policy_set();
    set.masks.clear();
    let scan = || uql_sample_op(OpKind::Scan);
    let mut admitted = Vec::new();
    for kind in OpKind::all() {
        let mut plan = Plan::new(vec![scan(), uql_sample_op(kind), scan()]);
        let refused = set.check_plan(&plan, "agent").is_err();
        apply_policies(&mut plan, &set, &PrincipalRef::from("agent"));
        let of_policy = |op: &Op| {
            matches!(op, Op::Filter { preds }
                if matches!(preds.as_slice(), [Pred::Eq { prop, .. }] if prop == "region"))
        };
        // The scan before and the scan behind are both filtered at once.
        assert!(of_policy(&plan.ops[1]), "{}", kind.name());
        assert!(of_policy(plan.ops.last().unwrap()), "{}", kind.name());
        if !refused {
            admitted.push(kind.name());
        }
        let filtered = of_policy(&plan.ops[3]);
        let source = matches!(kind, OpKind::Scan | OpKind::ScanAll);
        assert!(filtered || (!source && !refused), "{}", kind.name());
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
