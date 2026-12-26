//! The records of persons in a commit that stores its rows as they are staged
//! (MEDULLA-IDENTITY-R023.18).
//!
//! `compile_methods` admits the methods of a batch, but the internal commit stores the rows it
//! staged itself, and the batch is only its receipt. So it admits the write set here before it
//! stages it, and judges the staged rows before it compiles the receipt.

use std::collections::HashMap;

use medulla_graph_core::graph::GraphCore;
use medulla_protocol_types::protocol::Method;
use medulla_row_guards::authority_guard::changes_person_record;

use super::identity_metadata::{
    admit, is_record_of, is_unadmitted, properties_blob, MetadataCaller, MetadataRefusal,
};

/// Admit the typed records of `methods` that still lack their stamps. A finished record, and a
/// stored one that is written again with the same stamps, stay as they are.
pub fn admit_unfinished(
    core: &GraphCore,
    methods: Vec<Method>,
    caller: &MetadataCaller<'_>,
) -> Result<Vec<Method>, MetadataRefusal> {
    let mut out = Vec::with_capacity(methods.len());
    for method in methods {
        if lacks_stamps(core, &method) {
            out.extend(admit(method, caller)?);
        } else {
            out.push(method);
        }
    }
    Ok(out)
}

fn lacks_stamps(core: &GraphCore, method: &Method) -> bool {
    let (Method::AddNode { node_id, .. }
    | Method::CreateNodeIfAbsent { node_id, .. }
    | Method::TxnAddNode { node_id, .. }) = method
    else {
        return false;
    };
    let Some(blob) = properties_blob(method) else {
        return false;
    };
    medulla_types::msgpack::decode_property_object(blob).is_ok_and(|row| is_unadmitted(&row))
        && changes_person_record(core.get_node_properties(node_id).as_deref(), blob)
}

/// Refuse a staged row that makes or changes a record of a person, unless the record carries the
/// finished stamps of `writer`. `None` stands for a write set whose rows were judged when they
/// were staged: there any finished record passes. A row that is no record any more is not judged
/// here: the row rules refuse a caller that takes the label away before its write set is staged.
pub fn refuse_unfinished(
    base: &medulla_graph_core::graph::GraphSnapshot,
    operations: &[Method],
    writer: Option<&MetadataCaller<'_>>,
) -> Result<(), String> {
    let written: Vec<(&str, &[u8])> = operations
        .iter()
        .filter_map(|operation| match operation {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => Some((node_id.as_str(), properties_msgpack.as_slice())),
            _ => None,
        })
        .filter(|(_, blob)| changes_person_record(None, blob))
        .collect();
    if written.is_empty() {
        return Ok(());
    }
    let stored: HashMap<&str, &[u8]> = base
        .nodes
        .iter()
        .map(|(id, blob)| (id.as_str(), blob.as_slice()))
        .collect();
    for (id, blob) in written {
        if !changes_person_record(stored.get(id).copied(), blob) {
            continue;
        }
        let finished = medulla_types::msgpack::decode_property_object(blob).is_ok_and(|row| {
            !is_unadmitted(&row)
                && writer.is_none_or(|writer| {
                    writer
                        .principal
                        .is_some_and(|principal| is_record_of(&row, principal, writer.tenant))
                })
        });
        if !finished {
            return Err(format!(
                "ACCESS_DENIED: node '{id}' is a record of a person without the stamps of its writer"
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mutation_batch::identity_metadata::principal_persistence_id;
    use serde_json::{json, Value};

    const TENANT: &str = "acme";

    fn add(id: &str, row: &Value) -> Method {
        Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(row).unwrap(),
        }
    }

    fn preference(owner: &str) -> Value {
        json!({
            "type": "Preference", "key": "theme", "value": "dark",
            "share": "private", "owner": owner
        })
    }

    fn row(method: &Method) -> Value {
        medulla_types::msgpack::decode_property_value(properties_blob(method).unwrap()).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R023.18
    #[test]
    fn a_commit_of_staged_rows_stores_only_finished_records_of_its_writer() {
        let core = GraphCore::new();
        let bob = principal_persistence_id("usr:bob");
        let writer = MetadataCaller {
            principal: Some(&bob),
            tenant: TENANT,
        };
        let raw = add("p", &preference("usr:alice"));
        let base = core.snapshot();
        for judged in [None, Some(&writer)] {
            let refused = refuse_unfinished(&base, std::slice::from_ref(&raw), judged).unwrap_err();
            assert!(refused.starts_with("ACCESS_DENIED"), "{refused}");
        }

        let admitted = admit_unfinished(&core, vec![raw.clone()], &writer).unwrap();
        assert_eq!(row(&admitted[0])["owner"], json!(bob));
        assert_eq!(refuse_unfinished(&base, &admitted, Some(&writer)), Ok(()));
        // Admitted again, it is the same record.
        let again = admit_unfinished(&core, admitted.clone(), &writer).unwrap();
        assert_eq!(row(&again[0]), row(&admitted[0]));

        // The finished record of somebody else passes only where the rows were judged before.
        let alice = principal_persistence_id("usr:alice");
        let of_alice = MetadataCaller {
            principal: Some(&alice),
            tenant: TENANT,
        };
        let foreign = admit_unfinished(&core, vec![raw], &of_alice).unwrap();
        assert!(refuse_unfinished(&base, &foreign, Some(&writer)).is_err());
        assert_eq!(refuse_unfinished(&base, &foreign, None), Ok(()));

        // A stored record that is written again with its stamps stays the record it was.
        let Method::AddNode {
            properties_msgpack, ..
        } = &foreign[0]
        else {
            unreachable!("a node write stays a node write");
        };
        core.add_node("p".into(), properties_msgpack.clone());
        let mut noted = row(&foreign[0]);
        noted["remark"] = json!("seen");
        let noted = vec![add("p", &noted)];
        assert_eq!(
            refuse_unfinished(&core.snapshot(), &noted, Some(&writer)),
            Ok(())
        );
        let kept = admit_unfinished(&core, noted.clone(), &writer).unwrap();
        assert_eq!(row(&kept[0]), row(&noted[0]));
    }
}
