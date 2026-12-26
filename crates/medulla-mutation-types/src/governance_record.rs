//! Governance record kinds: rows whose truth is that the host's own process wrote them
//! (MEDULLA-IDENTITY-R760.8).
//!
//! An approval receipt, an order confirmation, a re-authentication, a spent mark, an approval
//! rule, a rule seed marker, a playbook run, a server registration, a reservation of a wallet
//! effect, a governance rule and a query policy are stored as ordinary graph nodes, so every generic node
//! writer can reach them. A caller that could create or change one would forge the decision it stands for: a ready receipt, a rule
//! naming a role the caller holds. They are therefore a closed, typed list. A row belongs to
//! a kind by what it IS: its `type`, `node_type`, `label` or one of its `labels`, or its node
//! id prefix. Free text never classifies a row. Only a registered System identity writes one;
//! the commit chokepoint judges every path against this list.

use serde_json::{Map, Value};

use crate::sealed_record::SEALED_RECORD_CLASSES;

/// One governance record kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GovernanceKind {
    /// The row label (`type`, `node_type`, `label` or an entry of `labels`).
    pub label: &'static str,
    /// The node id prefix every record of the kind carries, when the kind has one. A kind
    /// without one is recognised by its label alone.
    pub id_prefix: Option<&'static str>,
}

/// The governance record kinds. To govern a kind, add it here.
pub const GOVERNANCE_RECORD_KINDS: &[GovernanceKind] = &[
    GovernanceKind {
        label: "ApprovalReceipt",
        id_prefix: Some("approval-receipt:"),
    },
    GovernanceKind {
        label: "OrderConfirmation",
        id_prefix: Some("order-confirmation:"),
    },
    GovernanceKind {
        label: "ApprovalReauth",
        id_prefix: Some("approval-reauth:"),
    },
    GovernanceKind {
        label: "ApprovalSpend",
        id_prefix: Some("approval-spent:"),
    },
    GovernanceKind {
        label: "ApprovalRuleSeed",
        id_prefix: Some("approval-rule-seeded:"),
    },
    GovernanceKind {
        label: "ApprovalRule",
        id_prefix: Some("approval-rule:"),
    },
    GovernanceKind {
        label: "PlaybookRun",
        id_prefix: Some("playbook-run:"),
    },
    GovernanceKind {
        label: "FleetServerRegistration",
        id_prefix: Some("fleet-server:"),
    },
    GovernanceKind {
        label: "FleetServerRegistrationEvent",
        id_prefix: Some("fleet-server-event:"),
    },
    GovernanceKind {
        label: "WalletEffectReservation",
        id_prefix: Some("wallet-effect:"),
    },
    GovernanceKind {
        label: "governance_rule",
        id_prefix: None,
    },
    GovernanceKind {
        label: "QueryPolicy",
        id_prefix: None,
    },
];

/// What one commit may write besides ordinary rows: governance records, and the state of a record
/// past its machine.
///
/// The engine sets it from the verified identity of the writer and carries it beside the
/// commit. No request can state it, and a commit that does not carry it is refused.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RecordWrites {
    governance: bool,
    states: StateWrites,
    authors: bool,
}

/// Who answers for the states of the records one commit writes (MEDULLA-IDENTITY-R760.24).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum StateWrites {
    /// Nobody: a write that moves a state is refused.
    #[default]
    Judged,
    /// The operation of the record, which applied an event to its machine.
    ByMachine,
    /// The content was judged when it was first written: a restored image, the entry of a log.
    AsStored,
}

impl RecordWrites {
    /// The commit writes neither.
    pub const REFUSED: Self = Self {
        governance: false,
        states: StateWrites::Judged,
        authors: false,
    };
    /// The System identity, or the owner of a store that has no callers, writes the commit.
    pub const ADMITTED: Self = Self {
        governance: true,
        states: StateWrites::Judged,
        authors: false,
    };
    /// The store writes again what it has judged before.
    pub const AS_STORED: Self = Self {
        governance: true,
        states: StateWrites::AsStored,
        authors: true,
    };

    /// The verdict for a writer that is, or is not, the System identity.
    pub fn of_system(system: bool) -> Self {
        if system {
            Self::ADMITTED
        } else {
            Self::REFUSED
        }
    }

    /// The same commit with somebody who answers for the states it writes.
    pub fn with_states(self, states: StateWrites) -> Self {
        Self { states, ..self }
    }

    /// The same commit of an operation that names, or does not name, the author of a memory from
    /// the verified request (MEDULLA-DECISION-ENGINE-R651.14).
    pub fn with_authors(self, authors: bool) -> Self {
        Self { authors, ..self }
    }

    /// Whether the commit names the author of a memory.
    pub fn authors(self) -> bool {
        self.authors
    }

    /// Whether the commit may write governance records.
    pub fn admitted(self) -> bool {
        self.governance
    }

    /// Who answers for the states of the records it writes.
    pub fn states(self) -> StateWrites {
        self.states
    }
}

/// The kind a node id belongs to, by its prefix.
///
/// The id is read the way an RDF subject is stored, so an id written as an IRI in angle
/// brackets (`<approval-rule:t:op>`) is the same id, and the prefix is compared without
/// regard to case. Both widen what is governed; neither narrows it.
pub fn governance_kind_of_id(node_id: &str) -> Option<&'static GovernanceKind> {
    let bare = node_id.trim().trim_start_matches('<');
    GOVERNANCE_RECORD_KINDS.iter().find(|kind| {
        kind.id_prefix.is_some_and(|prefix| {
            bare.get(..prefix.len())
                .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
        })
    })
}

/// Whether a label value names `label`: the label itself, or an IRI or a prefixed name whose
/// local name is the label, compared without regard to case or surrounding whitespace.
///
/// The label index and the approval gate read a label exactly (`type`, `node_type`, `label`
/// or an entry of `labels`). An RDF load folds `rdf:type <iri>` into `type` as the whole
/// IRI, which the readers do not accept today; the guard still recognises it, so a reader
/// that later resolves a local name finds no record the guard did not already govern.
pub fn label_names(value: &str, label: &str) -> bool {
    let trimmed = value.trim().trim_start_matches('<').trim_end_matches('>');
    let local = trimmed.rsplit(['#', '/', ':']).next().unwrap_or(trimmed);
    local.trim().eq_ignore_ascii_case(label)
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
            .find(|kind| label_names(label, kind.label))
    })
}

/// The refusal a governance write gets, naming the kind.
pub fn governance_refusal(kind: &GovernanceKind, node_id: &str) -> String {
    format!(
        "POLICY_DENIED: {} record '{node_id}' is written only by the System identity; a person \
         or an agent changes one through the operation that owns it",
        kind.label
    )
}

/// How a refusal of a row rule starts, for the rules that read only the entry and the node rows
/// of its own transaction: no clock, no setting and no memory of the replica. In this order: a
/// sealed record (two), an approved entity link, a native-only row (a control lease, a Gap), the
/// fields the kernel owns on a WorkItem row (three) and a policy-evolution row. A refusal by the
/// claim marker of a WorkItem is not here: a replica that joined by a snapshot may lack it.
const ROW_RULE_REFUSALS: [&str; 8] = [
    "INVALID_ARGUMENT: sealed record row '",
    "CONFLICT: sealed record row '",
    "LINK_NOT_APPROVABLE: ",
    "ACCESS_DENIED: native record authority required",
    "ACCESS_DENIED: native WorkItem authority required for a kernel-owned row field",
    "ACCESS_DENIED: native WorkItem authority required for active lease fields",
    "ACCESS_DENIED: native WorkItem authority required for protected field '",
    "POLICY_NATIVE_AUTHORITY_REQUIRED",
];

/// Whether a replicated apply that failed with `error` refused the entry by a row rule. Every
/// replica refuses it alike, so the entry is spent without an effect. Any other failure may be
/// one replica's own (its disk, its key), and going on past it would let the replicas diverge.
/// Only the start of the text counts, because the names in it are chosen by the writer.
pub fn is_row_rule_refusal(error: &str) -> bool {
    let of_a_record = GOVERNANCE_RECORD_KINDS.iter().any(|kind| {
        error
            .strip_prefix("POLICY_DENIED: ")
            .and_then(|rest| rest.strip_prefix(kind.label))
            .is_some_and(|rest| rest.starts_with(" record '"))
    });
    // A sealed class may put its own code before the rule.
    let of_a_sealed_class = SEALED_RECORD_CLASSES
        .iter()
        .filter_map(|class| class.overwrite_code)
        .any(|code| error.starts_with(&format!("CONFLICT: {code}: sealed record row '")));
    of_a_record || of_a_sealed_class || ROW_RULE_REFUSALS.iter().any(|rule| error.starts_with(rule))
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
        let refusal = governance_refusal(&GOVERNANCE_RECORD_KINDS[0], "approval-receipt:x");
        for refused in [
            refusal.as_str(),
            "CONFLICT: sealed record row 'x' is create-only",
            "CONFLICT: RELEASE_SEALED: sealed record row 'x' is create-only",
            "ACCESS_DENIED: native record authority required for a Gap row",
        ] {
            assert!(is_row_rule_refusal(refused), "{refused}");
        }
        for failed in [
            "durable commit failed: no space left",
            "CONFLICT: expected graph version 3",
            "ACCESS_DENIED: tenant quota",
            "no space left for 'native record authority required'",
            "ACCESS_DENIED: native WorkItem authority required for generic removal",
            "",
        ] {
            assert!(!is_row_rule_refusal(failed), "{failed}");
        }
    }
}
