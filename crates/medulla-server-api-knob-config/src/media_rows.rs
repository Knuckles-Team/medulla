//! The rows of the media runtime are written by the media runtime only
//! (MEDULLA-IDENTITY-R760.10).
//!
//! A served media record is a graph row whose payload the runtime seals with a key of its own. No
//! other writer can make such a payload, so a row written over it would take the records of a whole
//! partition away. That holds for `System` and administrators too.

use medulla_capabilities::rows::{method_rows, RowsOf};
use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;

/// The start of the id of every media row.
#[cfg(feature = "security")]
const PREFIX: &str = medulla_kernel::crypto::SERVED_MODALITY_ROW_PREFIX;

/// Whether `id` is the id of a media row. An engine built without the media runtime has none.
pub fn is_media_row(id: &str) -> bool {
    #[cfg(feature = "security")]
    {
        id.starts_with(PREFIX)
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = id;
        false
    }
}

/// Whether `payload` has the framing the media runtime gives its rows.
fn is_sealed(payload: &[u8]) -> bool {
    #[cfg(feature = "security")]
    {
        medulla_kernel::crypto::is_sealed(payload)
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = payload;
        false
    }
}

/// The refusal. It follows from the id alone and tells nothing of the graph.
fn reserved(id: &str) -> String {
    format!("INVALID_ARGUMENT: node id '{id}' is reserved for media records")
}

/// Whether the encoded operations of a batch may name a media row. A string stands in the encoding
/// as it is, so a batch without the prefix is not decoded for this question.
fn may_name_one(payload: &[u8]) -> bool {
    #[cfg(feature = "security")]
    {
        payload
            .windows(PREFIX.len())
            .any(|window| window == PREFIX.as_bytes())
    }
    #[cfg(not(feature = "security"))]
    {
        let _ = payload;
        false
    }
}

/// Refuse a write that names a media row: as the row it writes or removes, as an end of an edge or
/// as the owner of a vector.
pub fn refuse_named_media_rows(method: &Method) -> Result<(), String> {
    if let Method::BatchUpdate { operations_msgpack } = method {
        if !may_name_one(operations_msgpack) {
            return Ok(());
        }
    }
    // A payload that does not decode is refused by the write itself.
    let Ok(RowsOf::Known(rows)) = method_rows(method) else {
        return Ok(());
    };
    let named = [
        &rows.reads,
        &rows.changes,
        &rows.deletes,
        &rows.creates,
        &rows.embeddings,
    ];
    let media = named.into_iter().flatten().find(|id| is_media_row(id));
    match media {
        Some(id) => Err(reserved(id)),
        None => Ok(()),
    }
}

/// Refuse the row difference `operations` of a write by anyone but the media runtime when it
/// changes or removes a media row of `stored`, adds one the runtime did not seal or adds an edge to
/// one. The image of
/// a graph that holds media records may so be imported into a graph that holds none of them.
pub fn refuse_changed_media_rows(stored: &GraphCore, operations: &[Method]) -> Result<(), String> {
    for operation in operations {
        let (id, admitted) = match operation {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } if is_media_row(node_id) => (
                node_id,
                !stored.has_node(node_id) && is_sealed(properties_msgpack),
            ),
            Method::RemoveNode { node_id } | Method::AddEmbedding { node_id, .. }
                if is_media_row(node_id) =>
            {
                (node_id, false)
            }
            // No edge belongs to a media record, so an end that is one is refused.
            Method::AddEdge {
                source_id,
                target_id,
                ..
            } => match [source_id, target_id]
                .into_iter()
                .find(|end| is_media_row(end))
            {
                Some(end) => (end, false),
                None => continue,
            },
            _ => continue,
        };
        if !admitted {
            return Err(reserved(id));
        }
    }
    Ok(())
}

#[cfg(all(test, feature = "security"))]
mod tests {
    use super::*;
    use serde_json::json;

    fn blob(value: serde_json::Value) -> Vec<u8> {
        rmp_serde::to_vec_named(&value).unwrap()
    }

    fn sealed() -> Vec<u8> {
        let bytes = medulla_kernel::crypto::ValueCipher::from_key_material(b"media").seal(b"state");
        assert!(is_sealed(&bytes));
        bytes
    }

    fn put(id: &str, payload: Vec<u8>) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: payload,
        }
    }

    // spec: MEDULLA-IDENTITY-R760.10
    #[test]
    fn no_request_names_a_media_row() {
        let media = format!("{PREFIX}document_a");
        let batch = |operation: serde_json::Value| Method::BatchUpdate {
            operations_msgpack: blob(json!([operation])),
        };
        let edge = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({})),
        };
        for method in [
            put(&media, sealed()),
            Method::CreateNodeIfAbsent {
                node_id: media.clone(),
                properties_msgpack: sealed(),
            },
            Method::RemoveNode {
                node_id: media.clone(),
            },
            edge("a", &media),
            edge(&media, "a"),
            batch(json!({"op": "add_node", "id": media, "properties": {}})),
            batch(json!({"op": "remove_node", "id": media})),
        ] {
            let refused = refuse_named_media_rows(&method);
            assert_eq!(refused, Err(reserved(&media)), "{method:?}");
        }
        for method in [
            put("a", blob(json!({"text": media}))),
            edge("a", "b"),
            batch(json!({"op": "add_node", "id": "a", "properties": {"text": media}})),
        ] {
            assert_eq!(refuse_named_media_rows(&method), Ok(()), "{method:?}");
        }
    }

    // spec: MEDULLA-IDENTITY-R760.10
    #[test]
    fn an_import_adds_a_sealed_media_row_and_changes_none() {
        let media = format!("{PREFIX}document_a");
        let core = GraphCore::new();
        let judge = |core: &GraphCore, operation| refuse_changed_media_rows(core, &[operation]);
        let refused = Err(reserved(&media));
        let plain = blob(json!({"text": "x"}));
        assert_eq!(judge(&core, put(&media, sealed())), Ok(()));
        assert_eq!(judge(&core, put(&media, plain.clone())), refused);
        core.add_node(media.clone(), sealed());
        assert_eq!(judge(&core, put(&media, sealed())), refused);
        let removal = Method::RemoveNode {
            node_id: media.clone(),
        };
        assert_eq!(judge(&core, removal), refused);
        let edge = |source: &str, target: &str| Method::AddEdge {
            source_id: source.into(),
            target_id: target.into(),
            properties_msgpack: blob(json!({})),
        };
        assert_eq!(judge(&core, edge("a", &media)), refused);
        assert_eq!(judge(&core, edge(&media, "a")), refused);
        assert_eq!(judge(&core, edge("a", "b")), Ok(()));
        assert_eq!(judge(&core, put("a", plain)), Ok(()));
    }
}
