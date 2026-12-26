//! Native row authority that generic graph-row writers may not touch.
//!
//! Two facts are maintained ONLY by the native WorkItem kernel:
//!
//! * a `ControlLease` row (graph-os MEDULLA-2) -- its grant, timing and lifecycle.
//!   A generic writer could otherwise re-activate a revoked lease, extend its
//!   expiry, or plant a forged one -- an `ActionApproval` row (graph-os
//!   MEDULLA-5), which is filed and decided only as an `action.approval` lease, and
//!   a canonical `Gap` row (EH-348), written only by the work-market methods;
//! * the kernel-owned fields of a WorkItem row -- `row_revision` (the `version`
//!   the typed reads project) and the provenance references a terminal commit
//!   binds (`outcome_ref`, `outcome_digest`, `trace_ref`, `tool_call_refs`,
//!   graph-os MEDULLA-3). A lease's own fields are covered by the first rule.
//!
//! * a policy-evolution record row (EH-346) -- written only by the kernel's
//!   `PolicyEvolutionStore` once `PolicyEvolution` admitted it.
//!
//! This guard runs beside `work_item_capability::validate_generic_method` in
//! the generic row applier, so every generic node write -- single, batched or
//! create-if-absent -- is checked in the same durable transaction it commits in.

use medulla_decision_outcome_types::{
    policy_evolution::is_policy_evolution_row, policy_evolution::PolicyRefusal,
};
use medulla_work_types_orchestration::work_item_read::NATIVE_WORK_ITEM_ROW_KEYS;

use super::*;

type NodeRows<'a> = ScopedOwnerTableMut<'a, (&'static str, &'static str), &'static [u8]>;
type NodeMap = serde_json::Map<String, serde_json::Value>;

const LEASE_AUTHORITY: &str =
    "ACCESS_DENIED: native record authority required for a ControlLease, ActionApproval or Gap row";

/// Node labels whose rows only a native authority writes: `ControlLease`
/// (graph-os MEDULLA-2), `ActionApproval` (graph-os MEDULLA-5 -- approvals are filed
/// and decided as `action.approval` control leases, never as generic nodes)
/// and `Gap` (EH-348 -- the canonical Gap is upserted, transitioned, settled
/// and priced only by the work-market methods, which keep it paired with its
/// WorkItem).
/// Matched on every field EG's label index reads (`type`, `node_type`,
/// `label`, `labels[]`), so no spelling of the label slips past.
const NATIVE_ONLY_LABELS: [&str; 5] = [
    "ChildInputAdmission",
    "ControlLease",
    "ActionApproval",
    "Gap",
    "ConversationHead",
];
const NATIVE_KEY_AUTHORITY: &str =
    "ACCESS_DENIED: native WorkItem authority required for a kernel-owned row field";

/// Refuse a generic node write that would create, change or remove native
/// row authority.
pub fn refuse_generic_native_row_write(
    graph: &str,
    method: &Method,
    nodes: &NodeRows<'_>,
    crypto: DurableCrypto<'_>,
) -> Result<(), String> {
    let guard = RowGuard {
        graph,
        nodes,
        crypto,
    };
    match method {
        Method::AddNode {
            node_id,
            properties_msgpack,
        }
        | Method::CreateNodeIfAbsent {
            node_id,
            properties_msgpack,
        } => guard.write(node_id, properties_msgpack),
        Method::CompareAndSetNodeFields {
            node_id,
            updates_msgpack,
            ..
        } => guard.write(node_id, updates_msgpack),
        Method::RemoveNode { node_id } => guard.existing(node_id),
        Method::BatchUpdate { operations_msgpack } => guard.batch(operations_msgpack),
        _ => Ok(()),
    }
}

/// Refuse a terminal receipt that is more than a receipt of its kind. The worker supplies the
/// content and no other write rule judges it, so it names no other class and no other tenant
/// than the item's, and carries no field that the engine or the row rules own
/// (MEDULLA-IDENTITY-R763.2).
pub(super) fn refuse_forged_receipt(
    receipt: &medulla_result_types::outcome_bundle::ReceiptNode,
    tenant: &str,
) -> Result<(), String> {
    use medulla_result_types::outcome_bundle::ReceiptNodeKind;
    let row = decode_durable::<NodeMap>(&receipt.properties_msgpack)?;
    let class = match receipt.kind {
        ReceiptNodeKind::RunTrace => "RunTrace",
        ReceiptNodeKind::ToolCall => "ToolCall",
        ReceiptNodeKind::OutcomeEvaluation => "OutcomeEvaluation",
        ReceiptNodeKind::ModelRequest => "ModelRequest",
        ReceiptNodeKind::RecursiveTraceNode => "RecursiveTraceNode",
    };
    let refuse = |key: &str| {
        Err(format!(
            "INVALID_ARGUMENT: receipt node '{}' may not carry this '{key}'",
            receipt.node_id
        ))
    };
    for key in ["type", "node_type", "label"] {
        if row.get(key).is_some_and(|value| value != class) {
            return refuse(key);
        }
    }
    let own_labels = |value: &serde_json::Value| {
        value
            .as_array()
            .is_some_and(|labels| labels.iter().all(|label| label == class))
    };
    if row.get("labels").is_some_and(|value| !own_labels(value)) {
        return refuse("labels");
    }
    let tenant_key = medulla_types::tenant_identity::NODE_TENANT_PROPERTY;
    if row.get(tenant_key).is_some_and(|value| value != tenant) {
        return refuse(tenant_key);
    }
    if let Some(key) = medulla_row_guards::authority_guard::row_rule_key(&row) {
        return refuse(key);
    }
    if let Some(key) = NATIVE_WORK_ITEM_ROW_KEYS
        .iter()
        .find(|key| row.contains_key(**key))
    {
        return refuse(key);
    }
    if has_reserved_run_binding(&row) {
        return Err(NATIVE_KEY_AUTHORITY.to_string());
    }
    refuse_policy_row(Some(&row))?;
    refuse_kept_id(receipt)
}

/// A receipt is a new row, and its worker chooses the id: it takes no id an operation of the
/// engine keeps, such as the one of a work item or of a landing policy
/// (MEDULLA-IDENTITY-R760.24).
fn refuse_kept_id(
    receipt: &medulla_result_types::outcome_bundle::ReceiptNode,
) -> Result<(), String> {
    use medulla_row_guards::{authority_guard, state_guard};
    struct NoRow;
    impl medulla_row_guards::sealed_guard::StoredNodeRows for NoRow {
        fn stored(&self, _: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(None)
        }
    }
    let write = Method::AddNode {
        node_id: receipt.node_id.clone(),
        properties_msgpack: receipt.properties_msgpack.clone(),
    };
    let nobody = authority_guard::WriteCaller {
        agent_id: "",
        principal: None,
        privileged: false,
        steward_may_change: &|_, _| false,
        own_metadata: &|_| false,
    };
    authority_guard::refuse_authority_forgery(&write, &NoRow, nobody)?;
    state_guard::refuse_moved_state([&write], &NoRow, Default::default()).map(drop)
}

struct RowGuard<'g, 't> {
    pub graph: &'g str,
    pub nodes: &'g NodeRows<'t>,
    pub crypto: DurableCrypto<'g>,
}

impl RowGuard<'_, '_> {
    /// A write of `incoming` properties onto `node_id`.
    fn write(&self, node_id: &str, incoming: &[u8]) -> Result<(), String> {
        let stored = self.stored(node_id)?;
        refuse_stored_lease(stored.as_ref())?;
        // Legacy opaque node payloads are legal and carry no native fields.
        let Ok(incoming) = decode_durable::<NodeMap>(incoming) else {
            return Ok(());
        };
        if carries_native_only_label(&incoming) {
            return Err(LEASE_AUTHORITY.to_string());
        }
        refuse_policy_row(Some(&incoming))?;
        // Reserve this key even before a row is labelled WorkItem; otherwise
        // a caller could plant it on a plain row and relabel that row later.
        if has_reserved_run_binding(&incoming)
            || (is_work_item_row(&incoming)
                && stored
                    .as_ref()
                    .is_some_and(|row| row.contains_key("pending_call_lease_ref")))
        {
            return Err(NATIVE_KEY_AUTHORITY.to_string());
        }
        let native_row = stored.as_ref().is_some_and(is_work_item_row);
        let owned = NATIVE_WORK_ITEM_ROW_KEYS
            .iter()
            .any(|key| incoming.contains_key(*key));
        if native_row && owned {
            return Err(NATIVE_KEY_AUTHORITY.to_string());
        }
        Ok(())
    }

    /// Any generic removal of a row that is already a control lease.
    fn existing(&self, node_id: &str) -> Result<(), String> {
        refuse_stored_lease(self.stored(node_id)?.as_ref())
    }

    /// The stored row, when it decodes as a property map.
    fn stored(&self, node_id: &str) -> Result<Option<NodeMap>, String> {
        let Some(value) = self.nodes.get((self.graph, node_id))? else {
            return Ok(None);
        };
        let row = self
            .crypto
            .unseal_node(self.graph, node_id, value.value())?;
        Ok(decode_durable::<NodeMap>(&row).ok())
    }

    fn batch(&self, operations_msgpack: &[u8]) -> Result<(), String> {
        use medulla_work_item_records::redb_store::work_item_capability::batch_node_touches;
        use medulla_work_item_records::redb_store::work_item_capability::NodeTouch;
        for touch in batch_node_touches(operations_msgpack)? {
            match touch {
                NodeTouch::Write {
                    id,
                    properties_msgpack,
                } => self.write(&id, &properties_msgpack)?,
                NodeTouch::Remove { id } => self.existing(&id)?,
            }
        }
        Ok(())
    }
}

fn refuse_stored_lease(stored: Option<&NodeMap>) -> Result<(), String> {
    if stored.is_some_and(|row| {
        row.contains_key(medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH)
            || row.contains_key(
                medulla_work_types_orchestration::run_completion::RUN_COMPLETION_DIGEST,
            )
            || row.contains_key("run_owner_binding")
            || row.contains_key(
                medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST,
            )
    }) {
        return Err(NATIVE_KEY_AUTHORITY.to_string());
    }
    if stored.is_some_and(carries_native_only_label) {
        return Err(LEASE_AUTHORITY.to_string());
    }
    refuse_policy_row(stored)
}

/// EH-346: a policy-evolution record row is written only by the kernel's
/// `PolicyEvolutionStore`, after `PolicyEvolution` admitted it.
fn refuse_policy_row(row: Option<&NodeMap>) -> Result<(), String> {
    if row.is_some_and(is_policy_evolution_row) {
        return Err(PolicyRefusal::NativeAuthorityRequired.to_string());
    }
    Ok(())
}

/// Whether a row carries a label only a native authority may write.
fn carries_native_only_label(row: &NodeMap) -> bool {
    let scalar = ["type", "node_type", "label"]
        .iter()
        .filter_map(|key| row.get(*key).and_then(serde_json::Value::as_str));
    let listed = row
        .get("labels")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(serde_json::Value::as_str);
    scalar
        .chain(listed)
        .any(|label| NATIVE_ONLY_LABELS.contains(&label))
}

fn is_work_item_row(row: &NodeMap) -> bool {
    row.get("node_type").and_then(serde_json::Value::as_str) == Some("WorkItem")
}

#[cfg(test)]
mod tests {
    use super::super::test_shard::{check_guard as check, open, with_node_rows, GRAPH};
    use super::*;

    fn msgpack(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R760.24
    #[test]
    fn a_receipt_takes_no_id_the_engine_keeps() {
        use medulla_result_types::outcome_bundle::{ReceiptNode, ReceiptNodeKind};
        let judge = |node_id: &str| {
            let receipt = ReceiptNode {
                node_id: node_id.into(),
                kind: ReceiptNodeKind::RunTrace,
                delegation_id: String::new(),
                work_item_id: String::new(),
                run_id: String::new(),
                fence_token: 1,
                result_ref: None,
                outbox_id: String::new(),
                payload_ref: String::new(),
                payload_digest: String::new(),
                properties_msgpack: msgpack(serde_json::json!({"type": "RunTrace"})),
            };
            refuse_forged_receipt(&receipt, "tenant-a")
        };
        judge("rt:root").unwrap();
        for kept in ["work-item:1", "landing_policy:repo:main", "projectmode:1"] {
            let refused = judge(kept).unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED"), "{kept}: {refused}");
        }
    }

    /// A replica goes on past an entry only when it knows the refusal by its first words, so the
    /// texts here and the list of the replica change together.
    // spec: MEDULLA-IDENTITY-R760.8, MEDULLA-IDENTITY-R779.2
    #[test]
    fn a_replica_knows_every_refusal_of_a_native_row_and_a_caller_its_code() {
        for refusal in [LEASE_AUTHORITY, NATIVE_KEY_AUTHORITY] {
            assert!(refusal.starts_with("ACCESS_DENIED: "), "{refusal}");
            assert!(
                medulla_mutation_types::governance_record::is_row_rule_refusal(refusal),
                "{refusal}"
            );
        }
    }

    #[test]
    fn generic_writers_cannot_forge_change_or_remove_native_row_authority() {
        let temp = open("row-guard");
        let mut lease = serde_json::Map::new();
        lease.insert("node_type".into(), "ControlLease".into());
        lease.insert("status".into(), "revoked".into());
        with_node_rows(&temp.shard, "seed", |nodes, transitions| {
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                "lease-1",
                &mut lease,
                DurableCrypto::none(),
            )
        });

        let reactivate = Method::CompareAndSetNodeFields {
            node_id: "lease-1".into(),
            conditions_msgpack: msgpack(serde_json::json!({})),
            updates_msgpack: msgpack(serde_json::json!({"status": "active"})),
        };
        assert!(check(&temp.shard, "cas", reactivate).is_err());
        let remove = Method::RemoveNode {
            node_id: "lease-1".into(),
        };
        assert!(check(&temp.shard, "remove", remove).is_err());
        let forge = Method::CreateNodeIfAbsent {
            node_id: "lease-2".into(),
            properties_msgpack: msgpack(serde_json::json!({"node_type": "ControlLease"})),
        };
        assert!(check(&temp.shard, "forge", forge).is_err());
        let mut work_item = serde_json::Map::new();
        work_item.insert("node_type".into(), "WorkItem".into());
        with_node_rows(&temp.shard, "seed-item", |nodes, transitions| {
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                "wi-1",
                &mut work_item,
                DurableCrypto::none(),
            )
        });
        let rewind = Method::CompareAndSetNodeFields {
            node_id: "wi-1".into(),
            conditions_msgpack: msgpack(serde_json::json!({})),
            updates_msgpack: msgpack(serde_json::json!({"row_revision": 1})),
        };
        assert!(check(&temp.shard, "rewind", rewind).is_err());
        let repoint = Method::CompareAndSetNodeFields {
            node_id: "wi-1".into(),
            conditions_msgpack: msgpack(serde_json::json!({})),
            updates_msgpack: msgpack(serde_json::json!({"outcome_ref": "forged"})),
        };
        assert!(check(&temp.shard, "repoint", repoint).is_err());

        let approval = Method::AddNode {
            node_id: "action_approval:1".into(),
            properties_msgpack: msgpack(serde_json::json!({"labels": ["ActionApproval"]})),
        };
        assert!(check(&temp.shard, "approval", approval).is_err());
        let approved = Method::CreateNodeIfAbsent {
            node_id: "action_approval:2".into(),
            properties_msgpack: msgpack(
                serde_json::json!({"node_type": "ActionApproval", "status": "approved"}),
            ),
        };
        assert!(check(&temp.shard, "approved", approved).is_err());

        let gap = Method::AddNode {
            node_id: "gap:failure:x".into(),
            properties_msgpack: msgpack(serde_json::json!({"type": "Gap", "status": "resolved"})),
        };
        assert!(check(&temp.shard, "gap", gap).is_err());

        let ordinary = Method::AddNode {
            node_id: "plain".into(),
            properties_msgpack: msgpack(serde_json::json!({"name": "a document"})),
        };
        check(&temp.shard, "ordinary", ordinary).unwrap();
    }
    // spec: MEDULLA-DURABLE-KERNEL-R028.4
    #[test]
    fn run_owner_binding_survives_generic_removal_and_opaque_replacement() {
        let temp = open("run-owner-guard");
        with_node_rows(&temp.shard, "seed-run", |nodes, transitions| {
            let mut props = serde_json::json!({"node_type": "WorkItem", "run_owner_binding": {"run_id": "run"}}).as_object().unwrap().clone();
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                "run-work-item",
                &mut props,
                DurableCrypto::none(),
            )
        });
        assert!(check(
            &temp.shard,
            "remove-run",
            Method::RemoveNode {
                node_id: "run-work-item".into()
            }
        )
        .is_err());
        assert!(check(
            &temp.shard,
            "opaque-run",
            Method::AddNode {
                node_id: "run-work-item".into(),
                properties_msgpack: vec![0xc1]
            }
        )
        .is_err());
        assert!(check(
            &temp.shard,
            "forge-run",
            Method::AddNode {
                node_id: "plain".into(),
                properties_msgpack: msgpack(serde_json::json!({"run_owner_binding": {}}))
            }
        )
        .is_err());
        let operations = serde_json::json!([{"op": "remove_node", "id": "run-work-item"}]);
        assert!(check(
            &temp.shard,
            "batch-remove-run",
            Method::BatchUpdate {
                operations_msgpack: rmp_serde::to_vec_named(&operations).unwrap(),
            }
        )
        .is_err());
    }
    // spec: MEDULLA-DURABLE-KERNEL-R028.4.1
    #[test]
    fn run_admission_snapshot_cannot_be_planted_or_removed() {
        let temp = open("run-admission-guard");
        for (index, properties) in [
            serde_json::json!({"run_admission_request": {}}),
            serde_json::json!({"node_type":"WorkItem", "run_admission_request": {}}),
        ]
        .into_iter()
        .enumerate()
        {
            assert!(check(
                &temp.shard,
                &format!("plant-{index}"),
                Method::AddNode {
                    node_id: "plain".into(),
                    properties_msgpack: msgpack(properties),
                }
            )
            .is_err());
        }
        for (index, method) in [
            Method::CreateNodeIfAbsent {
                node_id: "plain".into(),
                properties_msgpack: msgpack(serde_json::json!({"run_admission_request": {}})),
            },
            Method::CompareAndSetNodeFields {
                node_id: "plain".into(),
                conditions_msgpack: msgpack(serde_json::json!({})),
                updates_msgpack: msgpack(serde_json::json!({"run_admission_request": {}})),
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(check(&temp.shard, &format!("plant-variant-{index}"), method).is_err());
        }
        with_node_rows(&temp.shard, "seed-snapshot", |nodes, transitions| {
            let mut props = serde_json::json!({"run_admission_request":{}})
                .as_object()
                .unwrap()
                .clone();
            write_work_item_props(
                nodes,
                transitions,
                GRAPH,
                "plain",
                &mut props,
                DurableCrypto::none(),
            )
        });
        for (index, method) in [
            Method::RemoveNode {
                node_id: "plain".into(),
            },
            Method::AddNode {
                node_id: "plain".into(),
                properties_msgpack: vec![0xc1],
            },
            Method::AddNode {
                node_id: "plain".into(),
                properties_msgpack: msgpack(serde_json::json!({"node_type":"WorkItem"})),
            },
        ]
        .into_iter()
        .enumerate()
        {
            assert!(check(&temp.shard, &format!("replace-{index}"), method).is_err());
        }
    }
}

#[cfg(test)]
mod completion_tests {
    use super::super::test_shard::{check_guard, open};
    use super::*;
    #[test]
    fn ordinary_completion_bindings_cannot_be_planted_on_unlabelled_rows() {
        let temp = open("completion-guard");
        for key in [
            medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH,
            medulla_work_types_orchestration::run_completion::RUN_COMPLETION_DIGEST,
        ] {
            let properties = serde_json::json!({key: "forged"});
            let method = Method::AddNode {
                node_id: "forged".into(),
                properties_msgpack: rmp_serde::to_vec_named(&properties).unwrap(),
            };
            assert!(check_guard(&temp.shard, key, method).is_err());
        }
    }
}

/// Reserve native bindings even on rows not yet labelled WorkItem.
fn has_reserved_run_binding(row: &NodeMap) -> bool {
    [
        medulla_work_types_orchestration::run_completion::RUN_COMPLETION_BATCH,
        medulla_work_types_orchestration::run_completion::RUN_COMPLETION_DIGEST,
        "current_plan",
        "run_owner_binding",
        medulla_work_types_orchestration::work_item_read::RUN_ADMISSION_REQUEST,
        "pending_call_lease_ref",
        medulla_work_types_orchestration::work_item_read::WORK_ITEM_SUBMITTER,
    ]
    .iter()
    .any(|key| row.contains_key(*key))
}
