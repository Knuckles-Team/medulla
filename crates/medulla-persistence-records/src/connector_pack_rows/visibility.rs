//! The readiness gate of a connector's pack (PB1, pack design §7.2 alternative 2).
//!
//! An import commits its component revisions at once, but a pack that carries
//! ontologies or shapes is not USABLE until its graph projection has applied:
//! a reader must see either the previous pack with its projection or the new
//! pack with its projection, never new components next to the old schema. The
//! head therefore carries `visible_record_id` beside `record_id`, and every
//! pack-owned component (`mcp:<connector>/...`) is visible to search and to
//! new pins exactly while its connector's head is visible
//! (`visible_record_id == record_id`). The flip happens in the projection's
//! own Agent Library commit, so visibility and the projected graph version are
//! one fact.
//!
//! One kind of failure does not hide a pack: its schema is too large for the
//! graph or takes too many steps to check ([`SCHEMA_OVER_BOUND_CODES`]). Such
//! a pack passed every check of the import, so its components are usable; only
//! what needs the schema (attach, mappings, typed queries) keeps refusing,
//! because `visible_record_id` does not move.
//!
//! Existing pins keep resolving (history is never hidden); only NEW pins and
//! search are gated, which is the design's "connector is dark during its
//! projection window".

use medulla_catalog_types::connector_pack::{PackProjectionState, PACK_COMPONENT_ID_PREFIX};

use super::ConnectorPackHeadRow;

/// Refusal code for a new pin on a pack component whose projection has not
/// applied yet.
pub(crate) const PACK_REVISION_NOT_VISIBLE: &str = "PACK_REVISION_NOT_VISIBLE";

/// The projection failures that say that the schema is over a bound
/// (MEDULLA-TYPED-PACKS-R009). The bound is judged first, so they say nothing about the
/// content of the schema: it can hold a contradiction nobody has looked for. Every other
/// failure keeps the pack hidden: a storage fault is retried, and the rest is a refusal.
pub(crate) const SCHEMA_OVER_BOUND_CODES: [&str; 3] = [
    "ATTACH_PACK_SCHEMA_TOO_LARGE",
    "SCHEMA_SOURCES_TOO_LARGE",
    "VALIDATION_BUDGET_EXCEEDED",
];

/// Whether the projection failed for the size of the schema alone.
fn lacks_only_its_schema(projection: &PackProjectionState) -> bool {
    matches!(projection, PackProjectionState::Failed { code, .. }
        if SCHEMA_OVER_BOUND_CODES.contains(&code.as_str()))
}

/// The connector a pack-owned component id belongs to, or `None` for a
/// component no pack owns.
pub(crate) fn pack_connector(component_id: &str) -> Option<&str> {
    component_id
        .strip_prefix(PACK_COMPONENT_ID_PREFIX)
        .and_then(|rest| rest.split_once('/'))
        .map(|(connector, _)| connector)
}

/// Whether `component_id` is visible, given a lookup of its connector's
/// encoded head row. A component no pack owns is always visible; a pack
/// component with no head is not (only the import path writes `mcp:` ids, so
/// it can only be a row that predates its head).
///
/// A head that no longer decodes (written under a retired row shape) is also
/// not visible: the pack cannot be shown as usable until a fresh import
/// replaces the head (MEDULLA-TYPED-PACKS-R041.2). Visibility is a question
/// about ONE pack's components, so one connector's undecodable head must not
/// fail a component search or a pin over every other component; the
/// connector's own `Status` read still refuses with the typed
/// `PACK_RECORD_UNDECODABLE` code, which is where an operator learns of it.
pub(crate) fn pack_component_visible(
    component_id: &str,
    head: impl FnOnce(&str) -> Result<Option<Vec<u8>>, String>,
) -> Result<bool, String> {
    let Some(connector) = pack_connector(component_id) else {
        return Ok(true);
    };
    let Some(bytes) = head(connector)? else {
        return Ok(false);
    };
    let Ok(row) = super::decode_stored::<ConnectorPackHeadRow>(&bytes, "connector pack head")
    else {
        return Ok(false);
    };
    // An import writes the receipt anew, so its projection state is that of this head.
    Ok(
        row.head.visible_record_id.as_deref() == Some(row.head.record_id.as_str())
            || lacks_only_its_schema(&row.receipt.projection),
    )
}

#[cfg(test)]
pub mod tests {
    use super::*;

    #[test]
    fn only_mcp_ids_name_a_connector() {
        assert_eq!(pack_connector("mcp:demo/tool/search"), Some("demo"));
        assert_eq!(pack_connector("mcp:demo"), None);
        assert_eq!(pack_connector("agent:demo/tool"), None);
    }

    #[test]
    fn a_native_component_is_always_visible_and_a_headless_pack_one_is_not() {
        assert!(pack_component_visible("prompt:native", |_| unreachable!()).unwrap());
        assert!(!pack_component_visible("mcp:demo/tool/a", |_| Ok(None)).unwrap());
    }

    // spec: MEDULLA-TYPED-PACKS-R009
    #[test]
    fn only_a_schema_over_its_bound_leaves_the_components_visible() {
        let failed = |code: &str| PackProjectionState::Failed {
            code: code.to_string(),
            detail: None,
        };
        for code in SCHEMA_OVER_BOUND_CODES {
            assert!(lacks_only_its_schema(&failed(code)), "{code}");
        }
        for code in [
            "ONTOLOGY_INCONSISTENT",
            "ONTOLOGY_INVALID",
            "SHAPES_INVALID",
            "ATTACH_PACK_SCHEMA_INVALID",
            "ATTACH_PACK_SCHEMA_AMBIGUOUS",
            "PROMPT_UNBOUND",
            "ACCESS_DENIED",
            "BODY_MISSING",
            "PACK_PROJECTION_FAILED",
            "PACK_PROJECTION_STORE_BUSY",
            "PACK_PROJECTION_BLOB_UNAVAILABLE",
            "PACK_PROJECTION_GRANT_FAILED",
        ] {
            assert!(!lacks_only_its_schema(&failed(code)), "{code}");
        }
        assert!(!lacks_only_its_schema(&PackProjectionState::Pending));
    }

    // spec: MEDULLA-TYPED-PACKS-R041.1
    #[test]
    fn a_pack_component_with_an_undecodable_head_is_not_visible_and_does_not_fail() {
        let foreign = rmp_serde::to_vec_named(&std::collections::BTreeMap::from([(
            "retired_shape_field",
            1u8,
        )]))
        .unwrap();
        let visible =
            pack_component_visible("mcp:demo/tool/a", |_| Ok(Some(foreign.clone()))).unwrap();
        assert!(!visible);
        // A native component is unaffected and never consults the head.
        assert!(pack_component_visible("prompt:native", |_| unreachable!()).unwrap());
    }
}
