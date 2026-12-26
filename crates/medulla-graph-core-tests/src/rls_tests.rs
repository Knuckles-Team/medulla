//! White-box tests of `medulla_graph_row_rules::rls`.

use medulla_graph_row_rules::rls::*;

#[cfg(feature = "security")]
mod named_readers_tests {
    use super::*;
    use serde_json::{json, Value};

    fn read(row: Value) -> RowVisibility {
        row_visibility(&rmp_serde::to_vec_named(&row).unwrap())
    }

    // spec: MEDULLA-IDENTITY-R760.15
    #[test]
    fn a_row_that_names_its_readers_is_open_to_nobody_else() {
        for scope in [
            json!(null),
            json!("org"),
            json!("commons"),
            json!("private"),
        ] {
            for names in [json!(["a", "b"]), json!("a, b")] {
                let mut row = json!({"_owner_id": "owner", "_grants": names});
                if !scope.is_null() {
                    row["_shared_scope"] = scope.clone();
                }
                let seen = read(row);
                assert!(!seen.public, "{scope} {names}");
                assert_eq!(seen.grants, ["a", "b"], "{scope} {names}");
            }
        }
    }

    // spec: MEDULLA-IDENTITY-R760.15
    #[test]
    fn a_list_without_a_readable_name_is_a_list() {
        for stored in [
            json!([]),
            json!(""),
            json!(["a", 1]),
            json!({"a": 1}),
            json!(7),
        ] {
            let seen = read(json!({
                "_owner_id": "owner", "_shared_scope": "org", "_grants": stored
            }));
            assert!(!seen.public && seen.grants.is_empty(), "{stored}");
        }
        let open = json!({"_owner_id": "owner", "_shared_scope": "org", "_grants": null});
        assert!(read(open).public);
    }

    // spec: MEDULLA-IDENTITY-R760.15
    #[test]
    fn a_stated_visibility_of_an_owned_row_stands() {
        let row = json!({"_owner_id": "owner", "_visibility": "public", "_grants": ["a"]});
        assert!(read(row).public);
        let unowned = json!({"_visibility": "public", "_grants": ["a"]});
        assert!(!read(unowned).public);
    }
}

mod required_markings_tests {
    use super::*;
    use serde_json::json;

    // spec: MEDULLA-IDENTITY-R944
    #[test]
    fn both_keys_count_and_an_unreadable_value_closes_the_row() {
        let read =
            |value: serde_json::Value| required_markings(&rmp_serde::to_vec_named(&value).unwrap());
        let names =
            |of: &[&str]| RequiredMarkings::Names(of.iter().map(|name| name.to_string()).collect());
        assert_eq!(read(json!({"name": "x"})), names(&[]));
        assert_eq!(read(json!({"_markings": []})), names(&[]));
        assert_eq!(
            read(json!({"_markings": ["pii"], "source_access_markings": ["pii", "salary"]})),
            names(&["pii", "salary"])
        );
        for bad in [
            json!("pii"),
            json!(null),
            json!([1]),
            json!(["pii", ""]),
            json!({"a": 1}),
        ] {
            assert_eq!(
                read(json!({"_markings": bad})),
                RequiredMarkings::Unreadable
            );
            assert_eq!(
                read(json!({"_markings": ["pii"], "source_access_markings": bad})),
                RequiredMarkings::Unreadable
            );
        }
        // The key as a value of another property is no marking.
        assert_eq!(read(json!({"name": "_markings"})), names(&[]));
    }
}
