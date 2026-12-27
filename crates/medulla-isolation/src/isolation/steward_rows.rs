//! The stewardship row rule (MEDULLA-TYPED-PACKS-R805.3).
//!
//! A verified principal who owns or stewards a dataset by the stewardship store (a
//! `cat:StewardshipAssignment` node of the asset scope) may read that dataset node, and may
//! write the approval fields of it, even when the node is private to someone else. The rule is
//! narrow: it covers exactly the node ids the principal's own assignments name, and the only
//! fields it lets the principal write are the share keys an approval sets. The principal's own
//! verified context does the read and the write, so the attribution and the audit name it.

use std::collections::BTreeSet;

use medulla_catalog_source_types::stewardship::ASSIGNMENT_LABEL;
use medulla_catalog_source_types::stewardship::{
    StewardRole, StewardshipAssignment, StewardshipScope,
};

use super::share::{GRANTS_KEY, GRANT_RIGHTS_KEY, SHARED_SCOPE_KEY};

/// The fields an approval writes onto a dataset node, and the only ones a steward's elevated
/// access may change.
pub const APPROVAL_FIELDS: [&str; 3] = [SHARED_SCOPE_KEY, GRANTS_KEY, GRANT_RIGHTS_KEY];

/// Whether the stored property blob is a stewardship assignment node. A cheap byte probe keeps
/// every other node from paying a decode.
fn assignment_of(blob: &[u8]) -> Option<StewardshipAssignment> {
    let label = ASSIGNMENT_LABEL.as_bytes();
    if !blob.windows(label.len()).any(|window| window == label) {
        return None;
    }
    let properties = medulla_types::msgpack::decode_property_object(blob).ok()?;
    if properties.get("type").and_then(serde_json::Value::as_str) != Some(ASSIGNMENT_LABEL) {
        return None;
    }
    StewardshipAssignment::from_properties(&properties)
}

/// The dataset node ids `agent_id` owns or stewards, from the property blobs of a graph's
/// nodes.
pub fn stewarded_assets<'a>(
    agent_id: &str,
    blobs: impl IntoIterator<Item = &'a [u8]>,
) -> BTreeSet<String> {
    blobs
        .into_iter()
        .filter_map(assignment_of)
        .filter(|assignment| {
            assignment.principal == agent_id
                && matches!(assignment.role, StewardRole::Owner | StewardRole::Steward)
        })
        .filter_map(|assignment| match assignment.scope {
            StewardshipScope::Asset(id) => Some(id),
            StewardshipScope::Domain(_) | StewardshipScope::ConceptScheme(_) => None,
        })
        .collect()
}

/// Whether every field a write sets is an approval field.
pub fn writes_only_approval_fields<'a>(fields: impl IntoIterator<Item = &'a str>) -> bool {
    fields
        .into_iter()
        .all(|field| APPROVAL_FIELDS.contains(&field))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assignment(principal: &str, role: &str, kind: &str, id: &str) -> Vec<u8> {
        rmp_serde::to_vec_named(&serde_json::json!({
            "type": ASSIGNMENT_LABEL,
            "scope_kind": kind,
            "scope_id": id,
            "role": role,
            "principal": principal,
        }))
        .expect("encode")
    }

    // spec: MEDULLA-TYPED-PACKS-R805.3
    #[test]
    fn only_the_principals_own_asset_owner_and_steward_assignments_count() {
        let blobs = [
            assignment("usr:s", "steward", "asset", "ds-d"),
            assignment("usr:s", "owner", "asset", "ds-o"),
            assignment("usr:s", "custodian", "asset", "ds-c"),
            assignment("usr:s", "steward", "domain", "ds-dom"),
            assignment("usr:other", "steward", "asset", "ds-e"),
            rmp_serde::to_vec_named(&serde_json::json!({"type": "Dataset"})).unwrap(),
        ];
        let found = stewarded_assets("usr:s", blobs.iter().map(Vec::as_slice));
        assert_eq!(
            found.into_iter().collect::<Vec<_>>(),
            vec!["ds-d".to_string(), "ds-o".to_string()]
        );
    }

    // spec: MEDULLA-TYPED-PACKS-R805.3
    #[test]
    fn a_write_of_any_other_field_is_not_an_approval() {
        assert!(writes_only_approval_fields(["_shared_scope", "_grants"]));
        assert!(!writes_only_approval_fields(["_shared_scope", "name"]));
        assert!(!writes_only_approval_fields(["_owner_id"]));
    }
}
