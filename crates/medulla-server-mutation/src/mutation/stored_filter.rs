//! A row filter is judged when its query policy is stored (MEDULLA-FEDERATED-QUERY-R706.13).
//!
//! One that cannot be read would hide every row, and one with a misspelled name would show every
//! row under `IS NULL`. Whoever stores the policy hears of it then; its readers never could.

use std::collections::BTreeSet;

use medulla_graph_core::graph::{node_carries_label, GraphCore};
use medulla_row_guards::state_guard::WrittenFilters;
use medulla_sql_lang::sql::governed_read::condition;

/// The refusal of a filter that names a column nothing in its graph knows.
const NAME_UNKNOWN: &str = "POLICY_NAME_UNKNOWN";
/// How many rows are read for a name. A name that none of them has is declared in the schema.
const ROWS_READ: usize = 20_000;
/// The rows a policy is made of. They say nothing about the columns of the others.
const POLICY_ROWS: [&str; 3] = ["QueryPolicy", "Marking", "ClassificationClaim"];

/// Refuse a row filter of `written` that is no condition on one row, or names a column that no row
/// and no schema of `core` knows. A graph without rows has nothing to compare a name with.
pub(super) fn refuse_unusable_filters(
    core: &GraphCore,
    written: &WrittenFilters,
) -> Result<(), String> {
    for (policy, filter) in written {
        let condition = condition(filter)
            .map_err(|why| format!("INVALID_ARGUMENT: query policy '{policy}': {why}"))?;
        let mut columns = Vec::new();
        condition.columns(&mut columns);
        if let Some(Unknown {
            column,
            nearest,
            rows,
        }) = unknown(core, &columns)
        {
            return Err(format!(
                "{NAME_UNKNOWN}: query policy '{policy}' names the column '{column}', which none of \
                 the {rows} stored rows read and no schema of the graph knows; the nearest name is \
                 '{nearest}'. At most {ROWS_READ} rows are read, and none of the same write. Declare \
                 a column of other rows as a property in the schema of the graph first"
            ));
        }
    }
    Ok(())
}

/// A column nothing knows, the nearest name something does, and how many rows were asked.
struct Unknown {
    column: String,
    nearest: String,
    rows: usize,
}

/// The first of `columns` that `core` does not know.
fn unknown(core: &GraphCore, columns: &[&str]) -> Option<Unknown> {
    let mut known = BTreeSet::from(["id".to_owned()]);
    let missing = |known: &BTreeSet<String>| {
        let mut columns = columns.iter();
        columns.find(|column| !known.contains(**column)).copied()
    };
    let mut rows = 0;
    for id in core.node_ids() {
        missing(&known)?;
        let Some(row) = core.get_node_properties(&id) else {
            continue;
        };
        let Ok(row) = medulla_types::msgpack::decode_property_value(&row) else {
            continue;
        };
        if POLICY_ROWS
            .iter()
            .any(|label| node_carries_label(&row, label))
        {
            continue;
        }
        known.extend(
            row.as_object()
                .into_iter()
                .flatten()
                .map(|(key, _)| key.clone()),
        );
        rows += 1;
        if rows == ROWS_READ {
            break;
        }
    }
    if rows == 0 {
        return None;
    }
    missing(&known)?;
    #[cfg(feature = "shacl")]
    known.extend(declared(core));
    let column = missing(&known)?;
    let nearest = known.iter().min_by_key(|name| distance(column, name));
    Some(Unknown {
        column: column.to_owned(),
        nearest: nearest.cloned().unwrap_or_default(),
        rows,
    })
}

/// The names of the properties the schema of `core` declares, in its ontology or its shapes.
#[cfg(feature = "shacl")]
fn declared(core: &GraphCore) -> BTreeSet<String> {
    let sources = core.schema_sources();
    let Ok(schema) = medulla_server_api::schema_compose::compose_installed(&sources) else {
        return BTreeSet::new();
    };
    let local = |term: String| {
        let term = term.trim_start_matches('<').trim_end_matches('>');
        term.rsplit(['#', '/']).next().map(str::to_owned)
    };
    let ontology = schema.ontology().iter().filter_map(|triple| {
        let states_a_property = match local(triple.predicate.to_string())?.as_str() {
            "domain" | "range" | "subPropertyOf" => true,
            "type" => local(triple.object.to_string())?.ends_with("Property"),
            _ => false,
        };
        states_a_property.then(|| local(triple.subject.to_string()))?
    });
    let shapes = schema.shapes().iter().filter_map(|triple| {
        let names = local(triple.predicate.to_string())? == "path";
        names.then(|| local(triple.object.to_string()))?
    });
    ontology.chain(shapes).collect()
}

/// How many letters differ between two names, whatever their case; one in another case is nearest.
fn distance(left: &str, right: &str) -> usize {
    let [left, right] = [left, right].map(|name| name.to_lowercase().chars().collect::<Vec<_>>());
    let mut row: Vec<usize> = (0..=right.len()).collect();
    for (at, from) in left.iter().enumerate() {
        let mut diagonal = std::mem::replace(&mut row[0], at + 1);
        for (to, letter) in right.iter().enumerate() {
            let replaced = diagonal + usize::from(from != letter);
            diagonal = row[to + 1];
            row[to + 1] = replaced.min(diagonal + 1).min(row[to] + 1);
        }
    }
    row[right.len()]
}

#[cfg(test)]
mod tests {
    use super::GraphCore;
    use crate::mutation::refuse_moved_states;
    use medulla_protocol_types::protocol::Method;
    use serde_json::{json, Value};

    fn judged(core: &GraphCore, methods: &[Method]) -> Result<(), String> {
        refuse_moved_states(core, core, methods)
    }

    fn store(core: &GraphCore, predicate: &str) -> Result<(), String> {
        let policy = json!({
            "type": "QueryPolicy", "kind": "row_filter", "tag": "t", "predicate": predicate,
        });
        let add = Method::AddNode {
            node_id: "policy".into(),
            properties_msgpack: blob(&policy),
        };
        judged(core, &[add])
    }

    fn blob(row: &Value) -> Vec<u8> {
        rmp_serde::to_vec_named(row).unwrap()
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_filter_is_stored_only_when_it_can_be_read_and_names_known_columns() {
        let core = GraphCore::new();
        core.add_node("marking:t".into(), blob(&json!({"type": "Marking"})));
        // Nothing to compare a name with.
        store(&core, "tenantid IS NULL").unwrap();
        for unreadable in ["", "lower(region) = 'eu'", "region = \"eu\""] {
            let refused = store(&core, unreadable).unwrap_err();
            assert!(refused.starts_with("INVALID_ARGUMENT: "), "{refused}");
        }
        core.add_node("a".into(), blob(&json!({"type": "Doc", "tenantId": "x"})));
        store(&core, "tenantId IS NULL AND id <> 'b' AND type = 'Doc'").unwrap();
        let refused = store(&core, "tenantId = 'x' OR tenantid IS NULL").unwrap_err();
        assert!(refused.starts_with("POLICY_NAME_UNKNOWN: "), "{refused}");
        assert!(refused.contains("'tenantid'") && refused.contains("is 'tenantId'"));
        // The core ontology declares this one, though no row has it yet.
        #[cfg(feature = "shacl")]
        store(&core, "mediaFileSizeBytes > 5").unwrap();
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_change_of_a_stored_policy_is_judged_as_it_stands_after_it() {
        let core = GraphCore::new();
        core.add_node("a".into(), blob(&json!({"type": "Doc", "region": "eu"})));
        let policy = json!({
            "type": "QueryPolicy", "kind": "row_filter", "tag": "t", "predicate": "region = 'eu'",
        });
        core.add_node("policy".into(), blob(&policy));
        let change = |predicate: &str| Method::CompareAndSetNodeFields {
            node_id: "policy".into(),
            conditions_msgpack: blob(&json!({})),
            updates_msgpack: blob(&json!({ "predicate": predicate })),
        };
        judged(&core, &[change("region = 'us'")]).unwrap();
        let refused = judged(&core, &[change("regoin = 'us'")]).unwrap_err();
        assert!(refused.contains("is 'region'"), "{refused}");
    }

    // spec: MEDULLA-FEDERATED-QUERY-R706.13
    #[test]
    fn a_filter_made_by_several_writes_is_judged_as_the_last_one_leaves_it() {
        let core = GraphCore::new();
        core.add_node("a".into(), blob(&json!({"type": "Doc", "region": "eu"})));
        let mask = json!({"type": "QueryPolicy", "kind": "mask", "predicate": "regoin IS NULL"});
        core.add_node("policy".into(), blob(&mask));
        let set = |updates: Value| Method::CompareAndSetNodeFields {
            node_id: "policy".into(),
            conditions_msgpack: blob(&json!({})),
            updates_msgpack: blob(&updates),
        };
        let turn = || set(json!({"kind": "row_filter"}));
        let note = || set(json!({"note": "seen"}));
        for writes in [vec![turn()], vec![note(), turn(), note()]] {
            let refused = judged(&core, &writes).unwrap_err();
            assert!(refused.starts_with("POLICY_NAME_UNKNOWN: "), "{refused}");
            assert!(refused.contains("the 1 stored rows read"), "{refused}");
            assert!(refused.contains("as a property in the schema"), "{refused}");
        }
        judged(&core, &[turn(), set(json!({"predicate": "region = 'eu'"}))]).unwrap();
        let gone = Method::RemoveNode {
            node_id: "policy".into(),
        };
        judged(&core, &[turn(), gone]).unwrap();
        // A write that says nothing of the filter is no change of it.
        core.add_node(
            "policy".into(),
            blob(&json!({
                "type": "QueryPolicy", "kind": "row_filter", "predicate": "regoin IS NULL",
            })),
        );
        judged(&core, &[note()]).unwrap();
    }
}
