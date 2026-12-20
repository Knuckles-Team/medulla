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
///
/// The id is read the way an RDF subject is stored, so an id written as an IRI in angle
/// brackets (`<approval-rule:t:op>`) is the same id, and the prefix is compared without
/// regard to case. Both widen what is governed; neither narrows it.
pub fn governance_kind_of_id(node_id: &str) -> Option<&'static GovernanceKind> {
    let bare = node_id.trim().trim_start_matches('<');
    GOVERNANCE_RECORD_KINDS.iter().find(|kind| {
        bare.get(..kind.id_prefix.len())
            .is_some_and(|head| head.eq_ignore_ascii_case(kind.id_prefix))
    })
}

/// Whether a label value names `kind`: the label itself, or an IRI or a prefixed name whose
/// local name is the label, compared without regard to case or surrounding whitespace.
///
/// The label index and the approval gate read a label exactly (`type`, `node_type`, `label`
/// or an entry of `labels`). An RDF load folds `rdf:type <iri>` into `type` as the whole
/// IRI, which the readers do not accept today; the guard still recognises it, so a reader
/// that later resolves a local name finds no record the guard did not already govern.
fn label_names_kind(value: &str, kind: &GovernanceKind) -> bool {
    let trimmed = value.trim().trim_start_matches('<').trim_end_matches('>');
    let local = trimmed.rsplit(['#', '/', ':']).next().unwrap_or(trimmed);
    local.trim().eq_ignore_ascii_case(kind.label)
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
            .find(|kind| label_names_kind(label, kind))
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
        // A reader that resolves a local name, a different case or stray whitespace finds
        // nothing the guard did not govern first.
        for label in [
            "http://example.org/schema#ApprovalRule",
            "urn:x:ApprovalRule",
            "<http://example.org/ApprovalRule>",
            "approvalrule",
            "  ApprovalRule\t",
            "ns:PlaybookRun",
        ] {
            assert!(
                governance_kind_of_row(&row(serde_json::json!({"type": label}))).is_some(),
                "{label}"
            );
        }
        assert!(
            governance_kind_of_row(&row(serde_json::json!({"labels": [" approvalreceipt "]})))
                .is_some()
        );
        assert!(governance_kind_of_id("<approval-rule:t:op>").is_some());
        assert!(governance_kind_of_id("APPROVAL-SPENT:x").is_some());
        // A different word is not a kind, and a node id that merely contains a prefix is not.
        assert!(
            governance_kind_of_row(&row(serde_json::json!({"type": "ApprovalRules"}))).is_none()
        );
        assert!(governance_kind_of_row(&row(
            serde_json::json!({"type": "http://x/NotApprovalRule"})
        ))
        .is_none());
        // Free text that merely mentions a kind classifies nothing.
        assert!(governance_kind_of_row(&row(
            serde_json::json!({"note": "ApprovalRule", "type": "Note"})
        ))
        .is_none());
        assert!(governance_kind_of_id("notes:approval-rule:1").is_none());
    }
}
