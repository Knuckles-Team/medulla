//! Generic edge writers may not write an `owl:sameAs` edge (MEDULLA-UNIFIED-DATA-PLANE-R030.4).
//!
//! `ApproveEntityLink` is the only writer of an edge whose property blob names the relation
//! `owl:sameAs`, because it alone checks that the pair is a `Match` and stamps `approved_by`.
//! It writes through `GraphCore::add_edge`, not through a [`Method`], so this guard, which
//! judges only generic edge writers, never sees it. It is called where a generic write is
//! admitted: the server's commit gateway, and the durable row applier inside the write
//! transaction, so staged, batch and replicated edges are judged too.

use crate::protocol::Method;

/// The relation name only `ApproveEntityLink` may write.
const SAME_AS: &str = "owl:sameAs";

/// The refusal of a generic `owl:sameAs` write.
const LINK_NOT_APPROVABLE: &str =
    "LINK_NOT_APPROVABLE: an owl:sameAs edge is written only by ApproveEntityLink";

/// Whether an edge property blob names the relation `owl:sameAs`. The relation is read the
/// way the graph core reads it: the first present of `relationship`, `type` and `label`.
fn is_same_as(properties_msgpack: &[u8]) -> bool {
    let Ok(properties) = medulla_types::msgpack::decode_property_object(properties_msgpack) else {
        return false;
    };
    ["relationship", "type", "label"]
        .iter()
        .find_map(|key| properties.get(*key).and_then(|value| value.as_str()))
        == Some(SAME_AS)
}

/// The served method whose staged commit rows ARE the approval's own `owl:sameAs` edge
/// (MEDULLA-UNIFIED-DATA-PLANE-R030.3/R030.4): `handle_approve` writes through
/// `GraphCore::add_edge`, and the staged commit path re-expresses that write as row
/// operations on the way to the durable store. Those rows are the approval's own write
/// and not a generic writer's, so the commit channel names this origin method to the
/// durable row applier, which judges every other origin exactly as a direct write is.
pub const APPROVAL_ORIGIN_METHOD: &str = "ApproveEntityLink";

/// The static origin a published commit's stored origin name stands for. The guard reads an
/// origin only to compare it with [`APPROVAL_ORIGIN_METHOD`], so a replayed commit keeps its
/// approval origin and every other name means what it meant live: not the approval.
pub fn stored_approval_origin(name: Option<&str>) -> Option<&'static str> {
    (name == Some(APPROVAL_ORIGIN_METHOD)).then_some(APPROVAL_ORIGIN_METHOD)
}

/// The origin method of a staged commit when the commit is the approval's own: `Some`
/// only for `Method::ApproveEntityLink`. Every other method, and a commit whose origin
/// is unknown, carries `None`.
pub fn approval_origin(method: &Method) -> Option<&'static str> {
    if matches!(method, Method::ApproveEntityLink { .. }) {
        Some(APPROVAL_ORIGIN_METHOD)
    } else {
        None
    }
}

/// Refuse a generic `owl:sameAs` write among the row operations of a staged commit
/// whose origin method is known. The rows of an `ApproveEntityLink` commit are the
/// approval's own edge; every other origin is judged exactly as a direct write is.
pub fn refuse_unapproved_same_as_write_from(
    method: &Method,
    origin: Option<&str>,
) -> Result<(), String> {
    if origin == Some(APPROVAL_ORIGIN_METHOD) {
        return Ok(());
    }
    refuse_unapproved_same_as_write(method)
}

/// Refuse a generic edge write that carries an `owl:sameAs` edge: `AddEdge`, `TxnAddEdge`
/// and every `AddEdge` of a `BatchUpdate`. Every other method and edge passes.
pub fn refuse_unapproved_same_as_write(method: &Method) -> Result<(), String> {
    let same_as = match method {
        Method::AddEdge {
            properties_msgpack, ..
        }
        | Method::TxnAddEdge {
            properties_msgpack, ..
        } => is_same_as(properties_msgpack),
        Method::BatchUpdate { operations_msgpack } => {
            use crate::algorithms::BatchOperation;

            crate::algorithms::decode_batch_operations(operations_msgpack)?
                .iter()
                .any(|operation| match operation {
                    BatchOperation::AddEdge {
                        properties_msgpack, ..
                    } => is_same_as(properties_msgpack),
                    _ => false,
                })
        }
        _ => false,
    };
    if same_as {
        Err(LINK_NOT_APPROVABLE.to_string())
    } else {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn msgpack(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn add_edge(relationship: &str) -> Method {
        Method::AddEdge {
            source_id: "a".into(),
            target_id: "b".into(),
            properties_msgpack: msgpack(serde_json::json!({"relationship": relationship})),
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.4
    #[test]
    fn a_replayed_commit_keeps_only_the_approval_origin() {
        let stored = String::from(APPROVAL_ORIGIN_METHOD);
        assert_eq!(
            stored_approval_origin(Some(&stored)),
            Some(APPROVAL_ORIGIN_METHOD)
        );
        assert_eq!(stored_approval_origin(Some("CypherQuery")), None);
        assert_eq!(stored_approval_origin(None), None);
        let edge = add_edge("owl:sameAs");
        assert!(
            refuse_unapproved_same_as_write_from(&edge, stored_approval_origin(Some(&stored)))
                .is_ok()
        );
        assert!(refuse_unapproved_same_as_write_from(
            &edge,
            stored_approval_origin(Some("CypherQuery"))
        )
        .is_err());
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.4
    #[test]
    fn owl_same_as_edges_are_refused_on_every_generic_edge_writer() {
        let refused = [
            add_edge("owl:sameAs"),
            Method::TxnAddEdge {
                txn_id: "t".into(),
                source_id: "a".into(),
                target_id: "b".into(),
                properties_msgpack: msgpack(serde_json::json!({"relationship": "owl:sameAs"})),
                graph: None,
            },
            Method::BatchUpdate {
                operations_msgpack: msgpack(serde_json::json!([
                    {"op": "add_edge", "source": "a", "target": "b",
                     "properties": {"relationship": "owl:sameAs"}},
                ])),
            },
        ];
        for method in &refused {
            let error = refuse_unapproved_same_as_write(method).unwrap_err();
            assert!(error.starts_with("LINK_NOT_APPROVABLE"), "{method:?}");
        }
        let passing = [
            add_edge("knows"),
            Method::BatchUpdate {
                operations_msgpack: msgpack(serde_json::json!([
                    {"op": "add_edge", "source": "a", "target": "b",
                     "properties": {"relationship": "knows"}},
                    {"op": "add_node", "id": "n", "properties": {"relationship": "owl:sameAs"}},
                ])),
            },
            Method::NodeCount,
        ];
        for method in &passing {
            assert_eq!(
                refuse_unapproved_same_as_write(method),
                Ok(()),
                "{method:?}"
            );
        }
    }

    // spec: MEDULLA-UNIFIED-DATA-PLANE-R030.4
    #[test]
    fn the_staged_rows_of_an_approval_are_the_approvers_own_edge() {
        use medulla_catalog_source_types::entity_link_proposal::AttachedApplication;
        use medulla_catalog_source_types::entity_link_proposal::EntityRef;

        let approval = Method::ApproveEntityLink {
            left: EntityRef {
                application: AttachedApplication::new("gramps").unwrap(),
                entity_id: "p1".into(),
            },
            right: EntityRef {
                application: AttachedApplication::new("gramps").unwrap(),
                entity_id: "p2".into(),
            },
        };
        assert_eq!(
            approval_origin(&approval),
            Some(APPROVAL_ORIGIN_METHOD),
            "{approval:?}"
        );
        assert!(approval_origin(&Method::NodeCount).is_none());

        // The approval's own staged edge row is not judged as a generic write...
        let edge = add_edge("owl:sameAs");
        assert_eq!(
            refuse_unapproved_same_as_write_from(&edge, Some(APPROVAL_ORIGIN_METHOD)),
            Ok(())
        );
        // ...but every other origin, and an unknown one, is judged exactly as a
        // direct write is.
        assert!(refuse_unapproved_same_as_write_from(&edge, Some("AddTriples")).is_err());
        assert!(refuse_unapproved_same_as_write_from(&edge, None).is_err());
        assert_eq!(
            refuse_unapproved_same_as_write_from(&add_edge("knows"), None),
            Ok(())
        );
    }
}
