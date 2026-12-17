//! Governance record kinds: rows whose truth is that the host's own process wrote them
//! (MEDULLA-IDENTITY-R760.8).
//!
//! An approval receipt, an order confirmation, a re-authentication, a spent mark, an approval
//! rule, a rule seed marker and a playbook run are stored as ordinary graph nodes, so every
//! generic node writer can reach them. A caller that could create or change one would forge
//! the approval it stands for: a ready receipt, a rule naming a role the caller holds. They
//! are therefore a closed, typed list. A row belongs to a kind by what it IS: its `type`,
//! `node_type`, `label` or one of its `labels`, or its node id prefix. Free text never
//! classifies a row. Only a registered System identity writes one; the commit chokepoint
//! judges every path against this list.

use serde_json::{Map, Value};

/// One governance record kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GovernanceKind {
    /// The row label (`type`, `node_type`, `label` or an entry of `labels`).
    pub label: &'static str,
    /// The node id prefix every record of the kind carries.
    pub id_prefix: &'static str,
}

/// The governance record kinds. To govern a kind, add it here.
pub const GOVERNANCE_RECORD_KINDS: &[GovernanceKind] = &[
    GovernanceKind {
        label: "ApprovalReceipt",
        id_prefix: "approval-receipt:",
    },
    GovernanceKind {
        label: "OrderConfirmation",
        id_prefix: "order-confirmation:",
    },
    GovernanceKind {
        label: "ApprovalReauth",
        id_prefix: "approval-reauth:",
    },
    GovernanceKind {
        label: "ApprovalSpend",
        id_prefix: "approval-spent:",
    },
    GovernanceKind {
        label: "ApprovalRuleSeed",
        id_prefix: "approval-rule-seeded:",
    },
    GovernanceKind {
        label: "ApprovalRule",
        id_prefix: "approval-rule:",
    },
    GovernanceKind {
        label: "PlaybookRun",
        id_prefix: "playbook-run:",
    },
];

/// The kind a node id belongs to, by its prefix.
pub fn governance_kind_of_id(node_id: &str) -> Option<&'static GovernanceKind> {
    GOVERNANCE_RECORD_KINDS
        .iter()
        .find(|kind| node_id.starts_with(kind.id_prefix))
}

/// The kind a row belongs to, by any label field the label index reads.
pub fn governance_kind_of_row(row: &Map<String, Value>) -> Option<&'static GovernanceKind> {
    let scalar = ["type", "node_type", "label"]
        .iter()
        .filter_map(|key| row.get(*key).and_then(Value::as_str));
    let listed = row
        .get("labels")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str);
    scalar.chain(listed).find_map(|label| {
        GOVERNANCE_RECORD_KINDS
            .iter()
            .find(|kind| kind.label == label)
    })
}

/// The refusal a governance write gets, naming the kind.
pub fn governance_refusal(kind: &GovernanceKind, node_id: &str) -> String {
    format!(
        "POLICY_DENIED: {} record '{node_id}' is written only by the System identity; \
         a person or an agent changes one through the operation that owns it",
        kind.label
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(value: serde_json::Value) -> Map<String, Value> {
        value.as_object().unwrap().clone()
    }

    // spec: MEDULLA-IDENTITY-R760.8
    #[test]
    fn a_row_is_a_governance_record_by_id_or_by_any_label_field_and_never_by_text() {
        for label in ["type", "node_type", "label"] {
            assert!(
                governance_kind_of_row(&row(serde_json::json!({label: "ApprovalRule"}))).is_some()
            );
        }
        assert_eq!(
            governance_kind_of_row(&row(serde_json::json!({"labels": ["x", "PlaybookRun"]})))
                .unwrap()
                .label,
            "PlaybookRun"
        );
        assert_eq!(
            governance_kind_of_id("approval-rule:default:t:op")
                .unwrap()
                .label,
            "ApprovalRule"
        );
        assert_eq!(
            governance_kind_of_id("approval-rule-seeded:t:op")
                .unwrap()
                .label,
            "ApprovalRuleSeed"
        );
        // Free text that merely mentions a kind classifies nothing.
        assert!(governance_kind_of_row(&row(
            serde_json::json!({"note": "ApprovalRule", "type": "Note"})
        ))
        .is_none());
        assert!(governance_kind_of_id("notes:approval-rule:1").is_none());
    }
}
