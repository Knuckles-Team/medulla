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
