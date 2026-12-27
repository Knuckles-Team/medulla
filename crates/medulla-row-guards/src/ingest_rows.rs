//! The rows an ingest writes, and who may write them again (MEDULLA-IDENTITY-R944).
//!
//! An ingest names no owner. A record and a source group therefore name the identity that first
//! brought them in, and only that identity or `System` sends them again. The other rows of an
//! ingest belong to no single source, as an entity two sources mention: any ingest may replace them, and they are known by the ids the engine gives them.

use serde_json::{Map, Value};

use crate::protocol::Method;
use crate::sealed_guard::{decode_row, StoredNodeRows};
use medulla_graph_core::rls::BROUGHT_IN_BY_KEY;

type Row = Map<String, Value>;

/// The ids of the rows that name who brought them in: records, the position of a stream
/// (MEDULLA-INGEST-WORKER-R936), bookmarks, papers, groups, ontology proposals and the threads
/// and messages of a transcript.
const NAMED: [&str; 8] = [
    "source:",
    "source-live-set:",
    "source_group:",
    "bookmark:",
    "paper:",
    "ontology_proposal:",
    "transcript-message:",
    "transcript-thread:",
];

/// The ids of the rows every ingest may replace: an id is a digest over the tenant and the parts
/// of the row, or an id the engine checked. A record of an action is not among them: it is
/// written once, and another content under its key is refused.
const SHARED: [&str; 16] = [
    "candidate_claim:",
    "chunk_facts:",
    "fact_entity:",
    "fact_pair:",
    "fact_provenance:",
    "knowledge_atom:",
    "lsh-bucket:",
    "media-tag:",
    "rejected_candidate:",
    "skill-compilation:",
    "skill-directory:",
    CONTAINER,
    "source-enum-run:",
    "source-ingest:",
    "source-reconcile-plan:",
    "source-relationship:",
];

/// The ids of the containers of a source: its databases, spaces and folders.
const CONTAINER: &str = "source-container:";

/// The ids of what the enrichment of a document derived from it, before the id of the document. An
/// ingest that gives the document a marking removes them.
const DERIVED: [&str; 4] = ["chunk:", "enrichment:", "processed-document:", "section:"];

/// Whether `row` was derived from a document an ingest brought in.
fn is_derived(id: &str, row: &Row) -> bool {
    let Some(document) = row.get("document_id").and_then(Value::as_str) else {
        return false;
    };
    document.starts_with("source:")
        && DERIVED.iter().any(|prefix| {
            id.strip_prefix(prefix)
                .and_then(|rest| rest.strip_prefix(document))
                .is_some_and(|rest| rest.starts_with(':'))
        })
}

/// The property every ingested record carries: its id at the source.
const SOURCE_RECORD_ID: &str = medulla_types::ontology_iri!("core#sourceRecordId");

fn ownerless(row: &Row) -> bool {
    row.get("_owner_id").or(row.get("_owner")).is_none()
}

fn bringer(row: &Row) -> Option<&str> {
    medulla_graph_core::rls::bringer(|key| row.get(key))
}

/// The same of a stored row.
pub fn brought_in_by(stored: &[u8]) -> Option<String> {
    bringer(&decode_row(stored)?).map(str::to_owned)
}

/// Whether every ingest may replace the stored row `id`. The caller has asked that the row has
/// no owner, no marking and no access of a source, and is of the caller's tenant.
pub fn is_shared_by_ingests(id: &str, stored: &[u8]) -> bool {
    if SHARED.iter().any(|prefix| id.starts_with(prefix)) {
        return true;
    }
    let Some(row) = decode_row(stored) else {
        return false;
    };
    // The id of a derived text is the digest of the file and the text, without a prefix.
    if row.get("type").and_then(Value::as_str) == Some("MediaDerivation") {
        return id.len() == 64 && id.bytes().all(|byte| byte.is_ascii_hexdigit());
    }
    if is_derived(id, &row) {
        return true;
    }
    // A record an earlier version stored names nobody yet, and a paper that is only cited so far
    // was brought in by nobody. A group without a name opens records, so it is not shared.
    !row.contains_key(BROUGHT_IN_BY_KEY)
        && (id.starts_with("source:")
            || (id.starts_with("bookmark:") && row.contains_key(SOURCE_RECORD_ID))
            || (id.starts_with("paper:") && (is_stub(&row) || row.contains_key(SOURCE_RECORD_ID))))
}

fn is_stub(row: &Row) -> bool {
    row.get("stub").and_then(Value::as_bool) == Some(true)
}

/// The property that holds the description of a record that a review approved
/// (MEDULLA-TYPED-PACKS-R801.7).
pub const APPROVED_DESCRIPTION: &str = "approved_description";
/// The property that holds what the source says beside an approved description.
pub const SOURCE_DESCRIPTION: &str = "source_description";

/// Keep the approved description of the stored row `before` in the `row` a source sends anew.
/// The text of the source stands beside it.
fn keep_approved_description(before: &Row, row: &mut Row) {
    let Some(approved) = before.get(APPROVED_DESCRIPTION) else {
        return;
    };
    if let Some(sent) = row.insert("description".into(), approved.clone()) {
        row.insert(SOURCE_DESCRIPTION.into(), sent);
    }
    row.insert(APPROVED_DESCRIPTION.into(), approved.clone());
}

/// `methods` of an ingest by `agent`, with the name of who first brought each record in. A
/// record that is replaced keeps its name, whom the administrator shared it with, and the
/// description a review approved.
pub fn name_who_brought_in(
    rows: &dyn StoredNodeRows,
    agent: &str,
    methods: &mut [Method],
) -> Result<(), String> {
    for method in methods {
        let (id, blob, whole) = match method {
            Method::AddNode {
                node_id,
                properties_msgpack,
            } => (node_id, properties_msgpack, true),
            Method::CompareAndSetNodeFields {
                node_id,
                updates_msgpack,
                ..
            } => (node_id, updates_msgpack, false),
            _ => continue,
        };
        let named = NAMED.iter().any(|prefix| id.starts_with(prefix));
        if !named && !(whole && id.starts_with(CONTAINER)) {
            continue;
        }
        let mut row = decode_row(blob).ok_or("INVALID_ARGUMENT: an ingested row is no map")?;
        let stored = match rows.stored(id)? {
            Some(stored) => decode_row(&stored),
            None => None,
        };
        // Whoever owns the row, a review approved its description.
        if let Some(stored) = stored.as_ref().filter(|_| whole) {
            keep_approved_description(stored, &mut row);
        }
        if !named {
            *blob = encoded(&row)?;
            continue;
        }
        let before = stored.filter(ownerless).unwrap_or_default();
        let named = bringer(&before);
        if whole {
            if id.starts_with("paper:") && is_stub(&row) {
                continue;
            }
            for key in ["_shared_scope", "_grants", "_grant_rights"] {
                if let Some(kept) = before.get(key) {
                    row.insert(key.into(), kept.clone());
                }
            }
        } else if named.is_some() {
            continue;
        }
        row.insert(BROUGHT_IN_BY_KEY.into(), named.unwrap_or(agent).into());
        *blob = encoded(&row)?;
    }
    Ok(())
}

fn encoded(row: &Row) -> Result<Vec<u8>, String> {
    rmp_serde::to_vec_named(row).map_err(|error| format!("INVALID_ARGUMENT: ingested row: {error}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Rows(Vec<(&'static str, Value)>);

    impl StoredNodeRows for Rows {
        fn stored(&self, node_id: &str) -> Result<Option<Vec<u8>>, String> {
            let found = self.0.iter().find(|(id, _)| *id == node_id);
            Ok(found.map(|(_, row)| rmp_serde::to_vec_named(row).unwrap()))
        }
    }

    fn sent(rows: &Rows, id: &str, row: Value) -> Row {
        let mut methods = [Method::AddNode {
            node_id: id.into(),
            properties_msgpack: rmp_serde::to_vec_named(&row).unwrap(),
        }];
        name_who_brought_in(rows, "alice", &mut methods).unwrap();
        let [Method::AddNode {
            properties_msgpack, ..
        }] = &methods
        else {
            panic!("one method")
        };
        decode_row(properties_msgpack).unwrap()
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn a_record_keeps_the_name_and_the_share_it_has_and_a_planted_row_gives_none() {
        let rows = Rows(vec![
            (
                "source:old",
                serde_json::json!({BROUGHT_IN_BY_KEY: "bob", "_shared_scope": "org"}),
            ),
            (
                "source:planted",
                serde_json::json!({
                    BROUGHT_IN_BY_KEY: "mallory", "_owner_id": "mallory", "_shared_scope": "org"
                }),
            ),
        ]);
        let claims = || serde_json::json!({BROUGHT_IN_BY_KEY: "carol"});
        let old = sent(&rows, "source:old", claims());
        assert_eq!(old[BROUGHT_IN_BY_KEY], "bob");
        assert_eq!(old["_shared_scope"], "org");
        for id in [
            "source:planted",
            "source:new",
            "source_group:new",
            "bookmark:new",
            "ontology_proposal:new",
            "transcript-thread:new",
        ] {
            let mut claims = claims();
            claims["stub"] = true.into();
            let row = sent(&rows, id, claims);
            assert_eq!(row[BROUGHT_IN_BY_KEY], "alice", "{id}");
            assert!(!row.contains_key("_shared_scope"), "{id}");
        }
        assert!(!sent(&rows, "paper:x", serde_json::json!({"stub": true}))
            .contains_key(BROUGHT_IN_BY_KEY));
        assert!(!sent(&rows, "fact_pair:x", serde_json::json!({})).contains_key(BROUGHT_IN_BY_KEY));
    }

    // spec: MEDULLA-TYPED-PACKS-R801.7
    #[test]
    fn a_record_sent_anew_keeps_its_approved_description() {
        let rows = Rows(vec![
            (
                "source:1",
                serde_json::json!({
                    "description": "approved", APPROVED_DESCRIPTION: "approved",
                    SOURCE_DESCRIPTION: "old", "name": "old"
                }),
            ),
            ("source:2", serde_json::json!({"description": "old"})),
            (
                "source-container:1",
                serde_json::json!({APPROVED_DESCRIPTION: "approved"}),
            ),
            (
                "source:owned",
                serde_json::json!({APPROVED_DESCRIPTION: "approved", "_owner_id": "bob"}),
            ),
        ]);
        let anew = || serde_json::json!({"description": "new", "name": "new"});
        let row = sent(&rows, "source:1", anew());
        assert_eq!(row["description"], "approved");
        assert_eq!(row[SOURCE_DESCRIPTION], "new");
        assert_eq!(row["name"], "new");
        for id in ["source-container:1", "source:owned"] {
            let row = sent(&rows, id, anew());
            assert_eq!(row["description"], "approved", "{id}");
            assert_eq!(row[SOURCE_DESCRIPTION], "new", "{id}");
        }
        // A source that says nothing leaves the approved text alone.
        let row = sent(&rows, "source:1", serde_json::json!({"name": "new"}));
        assert_eq!(row["description"], "approved");
        assert!(!row.contains_key(SOURCE_DESCRIPTION));
        assert_eq!(sent(&rows, "source:2", anew())["description"], "new");
    }

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn an_ingest_replaces_only_the_rows_of_the_closed_list() {
        let shared = |id: &str, row: Value| {
            is_shared_by_ingests(id, &rmp_serde::to_vec_named(&row).unwrap())
        };
        let none = || serde_json::json!({"type": "Tool"});
        assert!(shared("source-enum-run:1", none()) && shared("source:nameless", none()));
        assert!(shared(
            "bookmark:1",
            serde_json::json!({SOURCE_RECORD_ID: "1"})
        ));
        assert!(shared("paper:1", serde_json::json!({"stub": true})));
        let of = |document: &str| serde_json::json!({"document_id": document});
        assert!(shared("chunk:source:1:ab:0", of("source:1")));
        assert!(!shared("chunk:source:1:ab:0", of("source:2")));
        assert!(!shared("chunk:note:ab:0", of("note")));
        for id in [
            "tool:x",
            "bookmark:1",
            "paper:1",
            "source_group:1",
            "source-live-set:1",
            "ontology_proposal:1",
            "policycandidate:repo:1",
            "chunk:1",
            "action:1",
            "transcript-thread:1",
            "note",
        ] {
            assert!(!shared(id, none()), "{id}");
        }
        assert!(!shared(
            "source:1",
            serde_json::json!({BROUGHT_IN_BY_KEY: "bob"})
        ));
    }
}
