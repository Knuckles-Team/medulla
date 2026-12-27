//! What the count of triple terms refuses in each syntax, and what it does not count.

use crate::mapping::{parse_nquads, parse_ntriples, parse_trig, parse_turtle};

fn nested(levels: usize) -> String {
    format!(
        "<urn:s> <urn:p> {}<urn:o>{} .",
        "<<( <urn:s> <urn:p> ".repeat(levels),
        " )>>".repeat(levels)
    )
}

// spec: MEDULLA-FEDERATED-QUERY-R769.9
#[test]
fn triple_terms_nest_up_to_the_limit_in_every_syntax() {
    assert_eq!(parse_turtle(&nested(64)).unwrap().len(), 1);
    for levels in [65, 100_000] {
        let deep = nested(levels);
        for refused in [
            parse_turtle(&deep).unwrap_err(),
            parse_ntriples(&deep).unwrap_err(),
            parse_nquads(&deep).unwrap_err(),
            parse_trig(&deep).unwrap_err(),
        ] {
            assert!(refused.starts_with("QUERY_TOO_COMPLEX: "), "{refused}");
        }
    }
}

// spec: MEDULLA-FEDERATED-QUERY-R769.9
#[test]
fn what_a_string_a_comment_or_a_name_holds_counts_nothing() {
    let many = "<<( ".repeat(100);
    for doc in [
        format!("<urn:s> <urn:p> \"{many}\\\"{many}\" ."),
        format!("<urn:s> <urn:p> '''{many}'{many}''' ."),
        format!("# {many}\n<urn:s#x> <urn:p> 1 . # {many}"),
        format!(
            "{}<urn:s> <urn:p> 1 .",
            format!("{}\n", nested(3)).repeat(40)
        ),
    ] {
        assert!(parse_turtle(&doc).is_ok(), "{doc}");
    }
    let hidden = format!("<urn:s> <urn:p> \"a\\\\\" , 'b' .\n{}", nested(65));
    assert!(parse_turtle(&hidden).is_err());
}
