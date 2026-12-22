//! Generic writers may not forge a node that confers authority (MEDULLA-IDENTITY-R760.4).
//!
//! Three kinds of stored row are read as access: a `cat:StewardshipAssignment` node (the
//! stewardship row rule turns it into read access to the asset it names), a `TenantParent` node
//! (it lets one tenant read the shared rows of another) and the row keys `_owner_id`,
//! `_shared_scope` and `_grants` of any node. A write that creates, changes or
//! removes an assignment, or changes those keys on a stored row, is judged here against the
//! CURRENT stored rows, at the same chokepoint and in the same places as the sealed-row guard.
//! It is allowed only for the owner of the asset the assignment names (the stored
//! `_owner_id` of that asset), for the owner of the row whose keys change, and for a caller
//! that holds the governance admin capability or is `System`. A tenant link has no such owner:
//! only an administrator or `System` writes one. Creating any other new row is not a
//! change to an existing one, so a new row may carry any keys.

use std::borrow::Cow;
use std::collections::BTreeSet;

use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_graph_core::graph::props_carry_label;

use crate::kernel::dispatch_support::{marked_row_work, MarkedRowWork};
use crate::protocol::Method;
use crate::sealed_guard::{created_row, decode_row, node_writes, row_after, StoredNodeRows};

/// The row keys whose change is a change of access.
pub const ACCESS_KEYS: [&str; 3] = ["_owner_id", "_shared_scope", "_grants"];

/// The property of a source record that names the identity which first brought it in. Only the
/// ingest writes it, and it opens the row to no reader (MEDULLA-IDENTITY-R944).
pub const BROUGHT_IN_BY_KEY: &str = "_brought_in_by";

/// The first key of `row` that decides who sees or owns a row: its owner, sharing, tenant of
/// the owner, markings and source access, and the notices the read rules themselves write. A
/// row whose content a worker supplies carries none of them (MEDULLA-IDENTITY-R763.2).
pub fn row_rule_key(row: &serde_json::Map<String, serde_json::Value>) -> Option<&str> {
    use medulla_graph_core::rls;
    #[cfg(feature = "security")]
    const SHARING: &[&str] = &[
        rls::RLS_OWNER_KEY,
        rls::RLS_OWNER_ID_KEY,
        rls::RLS_VISIBILITY_KEY,
        rls::RLS_GRANTS_KEY,
        rls::RLS_SHARED_SCOPE_KEY,
    ];
    #[cfg(not(feature = "security"))]
    const SHARING: &[&str] = &ACCESS_KEYS;
    const OTHERS: &[&str] = &[
        "owner",
        "owner_tenant",
        "share_scope",
        BROUGHT_IN_BY_KEY,
        rls::RLS_SCHEMA_KEY,
        rls::MARKINGS_KEY,
        rls::SOURCE_ACCESS_MARKINGS_KEY,
        rls::SOURCE_ACCESS_PUBLIC_KEY,
        rls::SOURCE_ACCESS_READ_ROLES_KEY,
        rls::SOURCE_CLASSIFICATION_KEY,
        rls::SOURCE_ACL_SYNCED_KEY,
        rls::REDACTED_KEY,
        rls::MISSING_MARKINGS_KEY,
        rls::MARKINGS_UNREADABLE_KEY,
    ];
    row.keys()
        .map(String::as_str)
        .find(|key| SHARING.contains(key) || OTHERS.contains(key))
}

/// The label of a link between two tenants, which widens what the first one reads.
pub const TENANT_PARENT_LABEL: &str = "TenantParent";

/// `method` as the rules here judge it: a create that leaves a stored row alone is the write of
/// its row when the graph holds none, and no write otherwise.
fn as_written<'a>(
    method: &'a Method,
    rows: &dyn StoredNodeRows,
) -> Result<Option<Cow<'a, Method>>, String> {
    let Method::CreateNodeIfAbsent {
        node_id,
        properties_msgpack,
    } = method
    else {
        return Ok(Some(Cow::Borrowed(method)));
    };
    Ok(rows.stored(node_id)?.is_none().then(|| {
        Cow::Owned(Method::AddNode {
            node_id: node_id.clone(),
            properties_msgpack: properties_msgpack.clone(),
        })
    }))
}

/// Who is writing, as the commit chokepoint knows it.
#[derive(Clone, Copy)]
pub struct WriteCaller<'a> {
    /// The verified agent id.
    pub agent_id: &'a str,
    /// The caller is `System` or holds the governance admin capability.
    pub privileged: bool,
    /// Whether the caller stewards the node and the changed access keys are only the fields
    /// an approval sets (MEDULLA-IDENTITY-R760.2). Consulted only when the owner rule refuses.
    pub steward_may_change: &'a dyn Fn(&str, &[&str]) -> bool,
}

/// Refuse a generic node write that forges an authority-conferring row.
pub fn refuse_authority_forgery(
    method: &Method,
    rows: &dyn StoredNodeRows,
    caller: WriteCaller<'_>,
) -> Result<(), String> {
    if caller.privileged {
        return Ok(());
    }
    let Some(method) = as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        let stored = rows.stored(write.node_id())?;
        let current = stored.as_deref().and_then(decode_row);
        let after = match stored.as_deref() {
            Some(stored) => row_after(stored, current.clone(), &write),
            None => created_row(&write),
        };
        let denied = |why: &str| {
            Err(format!(
                "ACCESS_DENIED: node '{}' confers authority: {why}",
                write.node_id()
            ))
        };
        if [&current, &after]
            .into_iter()
            .flatten()
            .any(|row| props_carry_label(row, TENANT_PARENT_LABEL))
        {
            return denied("only an administrator writes a link between tenants");
        }
        // The members of a source group read what a source closed to the group.
        if write
            .node_id()
            .starts_with(medulla_graph_core::rls::SOURCE_GROUP_NODE_PREFIX)
            && marked_row_work() != Some(MarkedRowWork::SourceSync)
        {
            return denied("only the ingest of a source writes a source group");
        }
        if names_another_bringer(current.as_ref(), after.as_ref(), caller.agent_id) {
            return denied("only the ingest of a source names who brought a record in");
        }
        let assets = assignment_assets([current.as_ref(), after.as_ref()]);
        if !assets.is_empty() {
            for asset in assets {
                if !owns(rows, &asset, caller.agent_id)? {
                    return denied("only the owner of the named asset may write it");
                }
            }
            continue;
        }
        if stored.is_none() {
            continue;
        }
        let changed: Vec<&str> = ACCESS_KEYS
            .iter()
            .copied()
            .filter(|key| {
                current.as_ref().and_then(|row| row.get(*key))
                    != after.as_ref().and_then(|row| row.get(*key))
            })
            .collect();
        if !changed.is_empty()
            && owner_of(current.as_ref()) != Some(caller.agent_id)
            && !(caller.steward_may_change)(write.node_id(), &changed)
        {
            return denied("only its owner may change its access keys");
        }
    }
    Ok(())
}

/// Refuse a create that names an owner or a tenant other than its writer's
/// (MEDULLA-IDENTITY-R760.6). The engine stamps both on create, so a value the caller supplied
/// that differs from the verified writer's would plant a node under someone else's ownership
/// or in another tenant. The writer's owner is the verified agent id; the tenant compares by
/// canonical identity, so the raw tenant id and its opaque scope are one tenant. A privileged
/// caller (`System` or holding the admin capability) is not judged.
pub fn refuse_forged_stamps(
    method: &Method,
    rows: &dyn StoredNodeRows,
    agent_id: &str,
    tenant_scope: &str,
    privileged: bool,
) -> Result<(), String> {
    if privileged {
        return Ok(());
    }
    let Some(method) = as_written(method, rows)? else {
        return Ok(());
    };
    for write in node_writes(&method)? {
        if rows.stored(write.node_id())?.is_some() {
            continue;
        }
        let Some(row) = created_row(&write) else {
            continue;
        };
        let forged = |what: &str| {
            Err(format!(
                "ACCESS_DENIED: node '{}' names {what} other than its writer's",
                write.node_id()
            ))
        };
        if row
            .get("_owner_id")
            .and_then(|value| value.as_str())
            .is_some_and(|owner| owner != agent_id)
        {
            return forged("an owner");
        }
        if row
            .get(medulla_types::tenant_identity::NODE_TENANT_PROPERTY)
            .and_then(|value| value.as_str())
            .is_some_and(|tenant| {
                !medulla_types::tenant_identity::same_tenant(tenant, tenant_scope)
            })
        {
            return forged("a tenant");
        }
    }
    Ok(())
}

type Row = serde_json::Map<String, serde_json::Value>;

/// Whether a write changes who brought a record in. The ingest alone names it, itself and only
/// on a record that names nobody yet. A removal of the row changes nothing here.
fn names_another_bringer(current: Option<&Row>, after: Option<&Row>, agent_id: &str) -> bool {
    let Some(after) = after else {
        return false;
    };
    let named = current.and_then(|row| row.get(BROUGHT_IN_BY_KEY));
    let written = after.get(BROUGHT_IN_BY_KEY);
    let ingest = marked_row_work() == Some(MarkedRowWork::SourceSync)
        && named.is_none()
        && written.and_then(|by| by.as_str()) == Some(agent_id);
    named != written && !ingest
}

/// The asset ids named by the assignment rows among `rows`, empty when none is an assignment.
fn assignment_assets(rows: [Option<&Row>; 2]) -> BTreeSet<String> {
    rows.into_iter()
        .flatten()
        .filter(|row| props_carry_label(row, ASSIGNMENT_LABEL))
        .map(|row| {
            row.get("scope_id")
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        })
        .collect()
}

fn owner_of(row: Option<&Row>) -> Option<&str> {
    row?.get("_owner_id")?.as_str()
}

fn owns(rows: &dyn StoredNodeRows, asset: &str, agent_id: &str) -> Result<bool, String> {
    let Some(blob) = rows.stored(asset)? else {
        return Ok(false);
    };
    Ok(owner_of(decode_row(&blob).as_ref()) == Some(agent_id))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rows(Vec<(&'static str, Vec<u8>)>);

    impl StoredNodeRows for Rows {
        fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
            Ok(self
                .0
                .iter()
                .find(|(id, _)| *id == node_id)
                .map(|(_, b)| b.clone()))
        }
    }

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn assignment(principal: &str) -> Vec<u8> {
        blob(serde_json::json!({
            "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "ds",
            "role": "steward", "principal": principal, "_owner_id": "owner"
        }))
    }

    fn rows() -> Rows {
        Rows(vec![
            (
                "ds",
                blob(serde_json::json!({"_owner_id": "owner", "_shared_scope": "private"})),
            ),
            ("assign", assignment("alice")),
        ])
    }

    fn caller(agent_id: &str, privileged: bool) -> WriteCaller<'_> {
        WriteCaller {
            agent_id,
            privileged,
            steward_may_change: &|_, _| false,
        }
    }

    fn replace_assignment(principal: &str) -> Method {
        Method::AddNode {
            node_id: "assign".into(),
            properties_msgpack: assignment(principal),
        }
    }

    // spec: MEDULLA-IDENTITY-R944
    #[tokio::test]
    async fn only_an_ingest_names_who_brought_a_record_in_and_only_itself() {
        use crate::kernel::dispatch_support::with_marked_row_work;
        let rows = Rows(vec![
            ("bobs", blob(serde_json::json!({BROUGHT_IN_BY_KEY: "bob"}))),
            ("open", blob(serde_json::json!({"_owner_id": "alice"}))),
        ]);
        let admits = |node: &str, row: serde_json::Value| {
            let method = Method::AddNode {
                node_id: node.into(),
                properties_msgpack: blob(row),
            };
            refuse_authority_forgery(&method, &rows, caller("alice", false)).is_ok()
        };
        let by = |name: &str| serde_json::json!({BROUGHT_IN_BY_KEY: name, "_owner_id": "alice"});
        assert!(!admits(
            "source_group:eng",
            serde_json::json!({"_owner_id": "alice"})
        ));
        for node in ["new", "open"] {
            assert!(
                !admits(node, by("alice")) && !admits(node, by("bob")),
                "{node}"
            );
        }
        assert!(!admits("bobs", serde_json::json!({"text": "x"})));
        assert!(admits(
            "bobs",
            serde_json::json!({BROUGHT_IN_BY_KEY: "bob", "text": "x"})
        ));
        with_marked_row_work(MarkedRowWork::SourceSync, async {
            assert!(admits("source_group:eng", by("alice")));
            assert!(admits("new", by("alice")) && admits("open", by("alice")));
            assert!(!admits("new", by("bob")) && !admits("bobs", by("alice")));
        })
        .await;
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_non_owner_cannot_forge_a_stewardship_assignment_and_the_owner_can() {
        let forged = replace_assignment("mallory");
        let refusal = refuse_authority_forgery(&forged, &rows(), caller("mallory", false));
        assert!(refusal.unwrap_err().starts_with("ACCESS_DENIED"));
        let create = Method::AddNode {
            node_id: "fresh".into(),
            properties_msgpack: assignment("mallory"),
        };
        assert!(refuse_authority_forgery(&create, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&create, &rows(), caller("owner", false)).unwrap();
        let remove = Method::RemoveNode {
            node_id: "assign".into(),
        };
        assert!(refuse_authority_forgery(&remove, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&forged, &rows(), caller("owner", false)).unwrap();
        refuse_authority_forgery(&forged, &rows(), caller("root", true)).unwrap();
        // The owner ruling (2026-12-06) keeps the guard over Owner-role assignments too: an
        // assignment that confers asset ownership (and stamps the asset's `_owner_id`) is
        // written by no one but the named asset's owner or a governance admin.
        let confer = Method::AddNode {
            node_id: "confer".into(),
            properties_msgpack: blob(serde_json::json!({
                "type": ASSIGNMENT_LABEL, "scope_kind": "asset", "scope_id": "ds",
                "role": "owner", "principal": "sam"
            })),
        };
        assert!(refuse_authority_forgery(&confer, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&confer, &rows(), caller("owner", false)).unwrap();
        refuse_authority_forgery(&confer, &rows(), caller("root", true)).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn a_row_that_gives_access_is_judged_under_every_label_key_and_create() {
        let labelled = |label: &str| {
            [
                serde_json::json!({"type": label}),
                serde_json::json!({"node_type": label}),
                serde_json::json!({"label": label}),
                serde_json::json!({"labels": [label]}),
            ]
        };
        for row in labelled(TENANT_PARENT_LABEL)
            .into_iter()
            .chain(labelled(ASSIGNMENT_LABEL))
        {
            let mut row = row;
            row["scope_id"] = serde_json::json!("ds");
            for method in [
                Method::AddNode {
                    node_id: "fresh".into(),
                    properties_msgpack: blob(row.clone()),
                },
                Method::CreateNodeIfAbsent {
                    node_id: "fresh".into(),
                    properties_msgpack: blob(row.clone()),
                },
            ] {
                let judge = |who| refuse_authority_forgery(&method, &rows(), who);
                let refused = judge(caller("mallory", false)).unwrap_err();
                assert!(refused.starts_with("ACCESS_DENIED"), "{row}: {refused}");
                judge(caller("root", true)).unwrap();
            }
        }
        let foreign = Method::CreateNodeIfAbsent {
            node_id: "fresh".into(),
            properties_msgpack: blob(serde_json::json!({"_owner_id": "owner"})),
        };
        assert!(refuse_forged_stamps(&foreign, &rows(), "mallory", "t", false).is_err());
        let taken = Method::CreateNodeIfAbsent {
            node_id: "ds".into(),
            properties_msgpack: blob(serde_json::json!({"type": TENANT_PARENT_LABEL})),
        };
        refuse_authority_forgery(&taken, &rows(), caller("mallory", false)).unwrap();
    }

    // spec: MEDULLA-IDENTITY-R760.4
    #[test]
    fn only_the_owner_changes_the_access_keys_of_a_stored_row() {
        let widen = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"_grants": ["mallory"]})),
        };
        assert!(refuse_authority_forgery(&widen, &rows(), caller("mallory", false)).is_err());
        refuse_authority_forgery(&widen, &rows(), caller("owner", false)).unwrap();
        let other = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"name": "x"})),
        };
        refuse_authority_forgery(&other, &rows(), caller("mallory", false)).unwrap();
        let steward = WriteCaller {
            agent_id: "sam",
            privileged: false,
            steward_may_change: &|node, keys| node == "ds" && keys == ["_grants"],
        };
        refuse_authority_forgery(&widen, &rows(), steward).unwrap();
        let take = Method::CompareAndSetNodeFields {
            node_id: "ds".into(),
            conditions_msgpack: Vec::new(),
            updates_msgpack: blob(serde_json::json!({"_owner_id": "sam"})),
        };
        assert!(refuse_authority_forgery(&take, &rows(), steward).is_err());
    }
}
