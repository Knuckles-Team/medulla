//! White-box tests of `medulla_graph_row_rules::jsonpath`.

use medulla_graph_row_rules::jsonpath::*;

mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn eg084_parse_dotted_indexed_wildcard_paths() {
        assert_eq!(parse_path("$"), Some(vec![]));
        assert_eq!(
            parse_path("$.a.b"),
            Some(vec![Segment::Key("a".into()), Segment::Key("b".into())])
        );
        assert_eq!(
            parse_path("$.a[0]"),
            Some(vec![Segment::Key("a".into()), Segment::Index(0)])
        );
        assert_eq!(
            parse_path("$.a[*]"),
            Some(vec![Segment::Key("a".into()), Segment::Wildcard])
        );
        assert_eq!(
            parse_path("$.a.*"),
            Some(vec![Segment::Key("a".into()), Segment::Wildcard])
        );
        // leading `$` optional + quoted key with a dot in it
        assert_eq!(parse_path("a"), Some(vec![Segment::Key("a".into())]));
        assert_eq!(
            parse_path("$['a.b']"),
            Some(vec![Segment::Key("a.b".into())])
        );
    }

    #[test]
    fn eg084_parse_rejects_malformed() {
        assert_eq!(parse_path("$.a["), None);
        assert_eq!(parse_path("$.a[x]"), None);
        assert_eq!(parse_path("$..a"), None);
    }

    #[test]
    fn eg084_eval_deep_and_indexed() {
        let doc = json!({"a": {"b": 7}, "xs": [10, 20, 30]});
        assert_eq!(eval_path(&doc, "$.a.b"), vec![&json!(7)]);
        assert_eq!(eval_path(&doc, "$.xs[1]"), vec![&json!(20)]);
        assert!(eval_path(&doc, "$.a.missing").is_empty());
    }

    #[test]
    fn eg084_eval_wildcard_fans_out() {
        let doc = json!({"tags": ["x", "y", "z"], "m": {"p": 1, "q": 2}});
        let got = eval_path(&doc, "$.tags[*]");
        assert_eq!(got.len(), 3);
        let got_obj = eval_path(&doc, "$.m.*");
        assert_eq!(got_obj.len(), 2);
    }

    #[test]
    fn eg084_path_exists_and_eq() {
        let doc = json!({"user": {"age": 30, "name": "ada"}});
        assert!(path_exists(&doc, "$.user.age"));
        assert!(!path_exists(&doc, "$.user.email"));
        // direct + ->>-style string coercion
        assert!(path_eq(&doc, "$.user.age", &json!(30)));
        assert!(path_eq(&doc, "$.user.age", &json!("30")));
        assert!(path_eq(&doc, "$.user.name", &json!("ada")));
        assert!(!path_eq(&doc, "$.user.name", &json!("bob")));
    }

    #[test]
    fn eg084_json_containment_semantics() {
        // object ⊇ object
        assert!(json_contains(
            &json!({"k": "v", "n": 1}),
            &json!({"k": "v"})
        ));
        assert!(!json_contains(&json!({"k": "v"}), &json!({"k": "x"})));
        // array ⊇ array + array ⊇ scalar
        assert!(json_contains(&json!([1, 2, 3]), &json!([2, 3])));
        assert!(json_contains(&json!([1, 2, 3]), &json!(2)));
        assert!(!json_contains(&json!([1, 2, 3]), &json!(9)));
        // nested object containment at the root
        let doc = json!({"meta": {"lang": "rust", "year": 2024}});
        assert!(path_contains(&doc, "$", &json!({"meta": {"lang": "rust"}})));
        assert!(!path_contains(&doc, "$", &json!({"meta": {"lang": "go"}})));
    }
}
